use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{State, ipc::Channel};
use tokio::sync::oneshot;

pub(crate) mod agent;

#[derive(Default)]
pub struct Backend {
    inner: Mutex<BackendState>,
}

#[derive(Default)]
struct BackendState {
    connection: Option<LocalService>,
    active: Option<ActiveRequest>,
    transitioning: bool,
}

#[derive(Clone)]
pub(crate) struct LocalService {
    port: u16,
    model_path: String,
    vision: bool,
}

struct ActiveRequest {
    id: String,
    cancel: Option<oneshot::Sender<()>>,
    approval: Option<agent::PendingApproval>,
}

#[derive(Serialize)]
pub struct Connection {
    pub(crate) port: u16,
    pub(crate) model: String,
    pub(crate) vision: bool,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InferenceOptions {
    pub(crate) temperature: f32,
    pub(crate) top_p: f32,
    pub(crate) max_tokens: u32,
}

impl Default for InferenceOptions {
    fn default() -> Self {
        Self {
            temperature: 0.0,
            top_p: 0.95,
            max_tokens: 512,
        }
    }
}

impl InferenceOptions {
    fn validate(&self) -> Result<(), String> {
        if !self.temperature.is_finite()
            || !(0.0..=2.0).contains(&self.temperature)
            || !self.top_p.is_finite()
            || !(0.01..=1.0).contains(&self.top_p)
            || !(1..=65536).contains(&self.max_tokens)
        {
            return Err("推理参数无效。".into());
        }
        Ok(())
    }
}

pub(crate) struct Transition<'a>(&'a Backend);

impl Drop for Transition<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.0.inner.lock() {
            state.transitioning = false;
        }
    }
}

impl Backend {
    pub(crate) fn transition(&self) -> Result<Transition<'_>, String> {
        let mut state = self.inner.lock().map_err(|_| "后台状态不可用。")?;
        if state.active.is_some() || state.transitioning {
            return Err("模型正在使用或切换中，请稍后重试。".into());
        }
        state.transitioning = true;
        Ok(Transition(self))
    }
}

impl Transition<'_> {
    pub(crate) fn model_path(&self) -> Result<Option<String>, String> {
        Ok(self
            .0
            .inner
            .lock()
            .map_err(|_| "后台状态不可用。")?
            .connection
            .as_ref()
            .map(|service| service.model_path.clone()))
    }

    pub(crate) fn clear(&self) -> Result<(), String> {
        self.0
            .inner
            .lock()
            .map_err(|_| "后台状态不可用。")?
            .connection = None;
        Ok(())
    }

    pub(crate) async fn attach(
        &self,
        port: u16,
        expected_path: &std::path::Path,
    ) -> Result<Connection, String> {
        let service = inspect_service(&client()?, port).await?;
        let actual = std::fs::canonicalize(&service.model_path)
            .map_err(|error| format!("无法确认运行中的模型：{error}"))?;
        if actual != expected_path {
            return Err("模型服务返回的权重与所选模型不一致。".into());
        }
        let connection = connection_info(&service);
        self.0
            .inner
            .lock()
            .map_err(|_| "后台状态不可用。")?
            .connection = Some(service);
        Ok(connection)
    }
}

fn connection_info(service: &LocalService) -> Connection {
    let model = service
        .model_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(&service.model_path)
        .to_owned();
    Connection {
        port: service.port,
        model,
        vision: service.vision,
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub(crate) role: String,
    pub(crate) content: String,
    #[serde(default)]
    pub(crate) images: Vec<String>,
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|error| format!("无法创建本地服务客户端：{error}"))
}

#[tauri::command]
pub async fn connect_local(port: u16, backend: State<'_, Backend>) -> Result<Connection, String> {
    connect(port, &backend).await
}

#[tauri::command]
pub fn current_connection(backend: State<'_, Backend>) -> Result<Option<Connection>, String> {
    let state = backend.inner.lock().map_err(|_| "后台状态不可用。")?;
    Ok(state.connection.as_ref().map(connection_info))
}

async fn connect(port: u16, backend: &Backend) -> Result<Connection, String> {
    if port == 0 {
        return Err("请输入有效的本地服务端口。".into());
    }
    {
        let state = backend.inner.lock().map_err(|_| "后台状态不可用。")?;
        if state.active.is_some() || state.transitioning {
            return Err("正在生成回复，请先停止或等待完成。".into());
        }
    }

    let client = client()?;
    let service = inspect_service(&client, port).await?;
    let connection = connection_info(&service);

    let mut state = backend.inner.lock().map_err(|_| "后台状态不可用。")?;
    if state.active.is_some() || state.transitioning {
        return Err("正在生成回复，请先停止或等待完成。".into());
    }
    state.connection = Some(service);
    Ok(connection)
}

async fn inspect_service(client: &reqwest::Client, port: u16) -> Result<LocalService, String> {
    let base = format!("http://127.0.0.1:{port}");
    client
        .get(format!("{base}/health"))
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| format!("本地模型服务未就绪：{error}"))?;
    let response = client
        .get(format!("{base}/props"))
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| format!("无法读取本地模型信息：{error}"))?;
    let body = read_bounded(response, 1024 * 1024).await?;
    let props: serde_json::Value =
        serde_json::from_slice(&body).map_err(|error| format!("本地模型信息无效：{error}"))?;
    let model_path = props["model_path"]
        .as_str()
        .filter(|path| !path.is_empty())
        .ok_or("本地服务未返回模型路径，无法确认模型。")?
        .to_owned();
    let vision = props["modalities"]["vision"].as_bool().unwrap_or(false);
    Ok(LocalService {
        port,
        model_path,
        vision,
    })
}

fn validate_messages(messages: &[Message]) -> Result<(), String> {
    if messages.is_empty() || messages.len() > 101 || messages.len() % 2 == 0 {
        return Err("对话消息数量无效。".into());
    }
    let mut size = 0usize;
    let mut image_count = 0usize;
    for (index, message) in messages.iter().enumerate() {
        let role = if index % 2 == 0 { "user" } else { "assistant" };
        if message.role != role || (message.content.trim().is_empty() && message.images.is_empty())
        {
            return Err("对话消息顺序或内容无效。".into());
        }
        if (role != "user" && !message.images.is_empty()) || message.images.len() > 3 {
            return Err("图片附件无效。".into());
        }
        image_count += message.images.len();
        if image_count > 3 {
            return Err("对话上下文中的图片不能超过 3 张。".into());
        }
        for image in &message.images {
            let Some(data) = image.strip_prefix("data:image/jpeg;base64,") else {
                return Err("图片附件格式无效。".into());
            };
            if data.is_empty()
                || data.len() > 2 * 1024 * 1024
                || !data
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='))
            {
                return Err("图片附件过大或格式无效。".into());
            }
        }
        size = size.saturating_add(message.content.len());
        if message.content.len() > 64 * 1024 || size > 512 * 1024 {
            return Err("对话内容过长，请缩短输入或新建对话。".into());
        }
    }
    Ok(())
}

struct RequestGuard<'a> {
    backend: &'a Backend,
    id: &'a str,
}

impl Drop for RequestGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.backend.inner.lock()
            && state
                .active
                .as_ref()
                .is_some_and(|active| active.id == self.id)
        {
            state.active = None;
        }
    }
}

#[tauri::command]
pub async fn chat(
    request_id: String,
    messages: Vec<Message>,
    on_delta: Channel<String>,
    options: InferenceOptions,
    backend: State<'_, Backend>,
) -> Result<&'static str, String> {
    run_chat(request_id, messages, on_delta, options, &backend).await
}

pub(crate) async fn run_chat(
    request_id: String,
    messages: Vec<Message>,
    on_delta: Channel<String>,
    options: InferenceOptions,
    backend: &Backend,
) -> Result<&'static str, String> {
    validate_messages(&messages)?;
    options.validate()?;
    if request_id.is_empty() || request_id.len() > 128 {
        return Err("请求标识无效。".into());
    }
    let (service, mut cancelled) = {
        let mut state = backend.inner.lock().map_err(|_| "后台状态不可用。")?;
        let service = state.connection.clone().ok_or("请先连接本地模型服务。")?;
        if state.active.is_some() || state.transitioning {
            return Err("已有回复正在生成。".into());
        }
        let (cancel, receiver) = oneshot::channel();
        state.active = Some(ActiveRequest {
            id: request_id.clone(),
            cancel: Some(cancel),
            approval: None,
        });
        (service, receiver)
    };
    let _guard = RequestGuard {
        backend,
        id: &request_id,
    };
    tokio::select! {
        biased;
        _ = &mut cancelled => Ok("cancelled"),
        result = stream_reply(&service, &messages, &on_delta, &options) => {
            result?;
            Ok("completed")
        }
    }
}

#[tauri::command]
pub fn stop_chat(request_id: String, backend: State<'_, Backend>) -> Result<bool, String> {
    stop_request(&request_id, &backend)
}

fn stop_request(request_id: &str, backend: &Backend) -> Result<bool, String> {
    let mut state = backend.inner.lock().map_err(|_| "后台状态不可用。")?;
    let Some(active) = state
        .active
        .as_mut()
        .filter(|active| active.id == request_id)
    else {
        return Ok(false);
    };
    Ok(active
        .cancel
        .take()
        .is_some_and(|cancel| cancel.send(()).is_ok()))
}

async fn read_bounded(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| format!("读取本地服务响应失败：{error}"))?
    {
        if body.len().saturating_add(chunk.len()) > limit {
            return Err("本地服务响应数据过大。".into());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

async fn stream_reply(
    service: &LocalService,
    messages: &[Message],
    on_delta: &Channel<String>,
    options: &InferenceOptions,
) -> Result<(), String> {
    let client = client()?;
    let current = inspect_service(&client, service.port).await?;
    if current.model_path != service.model_path {
        return Err("本地服务的模型已变化，请重新连接后再发送。".into());
    }
    if messages.iter().any(|message| !message.images.is_empty()) && !current.vision {
        return Err("当前模型服务不支持图片，请启动图文模型并配置匹配的视觉组件。".into());
    }
    let mut payload = vec![serde_json::json!({
        "role": "system",
        "content": "你是 Lite 助手，运行在用户本机的 Windows 上，不是云端服务。当前是普通对话，没有命令执行或网页搜索工具。用户要求实际执行命令或搜索网页时，提示在输入框开启 Agent 模式后重新发送，工具需要逐次审批。不要声称已执行。"
    })];
    payload.extend(messages
        .iter()
        .map(|message| {
            if message.images.is_empty() {
                serde_json::json!({ "role": message.role, "content": message.content })
            } else {
                let mut content =
                    vec![serde_json::json!({ "type": "text", "text": message.content })];
                content.extend(message.images.iter().map(|image| {
                    serde_json::json!({
                        "type": "image_url", "image_url": { "url": image }
                    })
                }));
                serde_json::json!({ "role": message.role, "content": content })
            }
        }));
    let response = client
        .post(format!(
            "http://127.0.0.1:{}/v1/chat/completions",
            service.port
        ))
        .json(&serde_json::json!({
            "messages": payload,
            "stream": true,
            "chat_template_kwargs": { "enable_thinking": false },
            "temperature": options.temperature,
            "top_p": options.top_p,
            "max_tokens": options.max_tokens
        }))
        .send()
        .await
        .map_err(|error| format!("请求本地模型失败：{error}"))?;
    if !response.status().is_success() {
        let status = response.status();
        let details = read_bounded(response, 16 * 1024).await?;
        return Err(format!(
            "本地模型返回 {status}：{}",
            String::from_utf8_lossy(&details)
                .chars()
                .take(500)
                .collect::<String>()
        ));
    }
    let mut stream = response.bytes_stream();
    let mut decoder = StreamDecoder::default();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| format!("读取模型回复失败：{error}"))?;
        decoder.push(&chunk, |text| {
            on_delta
                .send(text.to_owned())
                .map_err(|error| format!("无法显示模型回复：{error}"))
        })?;
        if decoder.done {
            break;
        }
    }
    decoder.finish()
}

#[derive(Default)]
struct StreamDecoder {
    pending: Vec<u8>,
    done: bool,
    has_text: bool,
    text_bytes: usize,
}

impl StreamDecoder {
    fn push(
        &mut self,
        bytes: &[u8],
        mut emit: impl FnMut(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        self.pending.extend_from_slice(bytes);
        while let Some(end) = self.pending.iter().position(|byte| *byte == b'\n') {
            if end > 1024 * 1024 {
                return Err("模型回复数据过大。".into());
            }
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            let line =
                std::str::from_utf8(&line).map_err(|error| format!("模型回复编码无效：{error}"))?;
            let Some(data) = line.trim_end().strip_prefix("data:") else {
                continue;
            };
            let data = data.trim_start();
            if data == "[DONE]" {
                self.done = true;
                break;
            }
            let value: serde_json::Value =
                serde_json::from_str(data).map_err(|error| format!("模型回复格式无效：{error}"))?;
            if let Some(error) = value.get("error") {
                return Err(format!("模型错误：{error}"));
            }
            let choice = &value["choices"][0];
            if let Some(text) = choice["delta"]["content"]
                .as_str()
                .filter(|text| !text.is_empty())
            {
                self.text_bytes = self.text_bytes.saturating_add(text.len());
                if self.text_bytes > 1024 * 1024 {
                    return Err("模型回复内容过长。".into());
                }
                emit(text)?;
                self.has_text = true;
            }
            match choice["finish_reason"].as_str() {
                Some("stop") | None => {}
                Some("length") => return Err("回复达到长度上限，内容可能不完整。".into()),
                Some(reason) => return Err(format!("模型回复异常终止：{reason}")),
            }
        }
        if self.pending.len() > 1024 * 1024 {
            return Err("模型回复数据过大。".into());
        }
        Ok(())
    }

    fn finish(&self) -> Result<(), String> {
        if !self.done {
            Err("模型回复提前中断。".into())
        } else if !self.has_text {
            Err("模型未返回文字。".into())
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::time::Instant;
    use tauri::ipc::InvokeResponseBody;

    #[derive(Clone, Copy, PartialEq)]
    enum MockMode {
        Reply,
        ChangedModel,
        Slow,
        Error,
        Vision,
    }

    fn mock_service(mode: MockMode) -> (u16, std::thread::JoinHandle<Vec<serde_json::Value>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let handle = std::thread::spawn(move || {
            let mut props_count = 0;
            let mut requests = Vec::new();
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                let (mut socket, _) = match listener.accept() {
                    Ok(connection) => connection,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(error) => panic!("mock accept: {error}"),
                };
                socket.set_nonblocking(false).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut request = Vec::new();
                let mut buffer = [0; 4096];
                let header_end = loop {
                    let count = socket.read(&mut buffer).unwrap();
                    assert!(count > 0);
                    request.extend_from_slice(&buffer[..count]);
                    if let Some(position) =
                        request.windows(4).position(|bytes| bytes == b"\r\n\r\n")
                    {
                        break position + 4;
                    }
                };
                let headers = String::from_utf8_lossy(&request[..header_end]);
                let path = headers
                    .lines()
                    .next()
                    .unwrap()
                    .split_whitespace()
                    .nth(1)
                    .unwrap()
                    .to_owned();
                let length = headers
                    .lines()
                    .filter_map(|line| line.split_once(':'))
                    .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                    .map(|(_, value)| value.trim().parse::<usize>().unwrap())
                    .unwrap_or(0);
                while request.len() - header_end < length {
                    let count = socket.read(&mut buffer).unwrap();
                    assert!(count > 0);
                    request.extend_from_slice(&buffer[..count]);
                }
                if path == "/v1/chat/completions" {
                    requests.push(
                        serde_json::from_slice(&request[header_end..header_end + length]).unwrap(),
                    );
                    let event = "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n";
                    if mode == MockMode::Slow {
                        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:X}\r\n{}\r\n", event.len(), event).unwrap();
                        socket.flush().unwrap();
                        std::thread::sleep(Duration::from_secs(1));
                    } else if mode == MockMode::Error {
                        let body = "{\"error\":\"mock failure\"}";
                        write!(socket, "HTTP/1.1 503 Service Unavailable\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
                    } else {
                        let body = format!("{event}data: [DONE]\n\n");
                        write!(
                            socket,
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        )
                        .unwrap();
                    }
                    break;
                }
                let body = if path == "/health" {
                    "{}"
                } else if path == "/props" {
                    props_count += 1;
                    if mode == MockMode::ChangedModel && props_count > 1 {
                        "{\"model_path\":\"model-b.gguf\"}"
                    } else if mode == MockMode::Vision {
                        "{\"model_path\":\"model-a.gguf\",\"modalities\":{\"vision\":true}}"
                    } else {
                        "{\"model_path\":\"model-a.gguf\"}"
                    }
                } else {
                    panic!("unexpected path: {path}");
                };
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
                .unwrap();
                if mode == MockMode::ChangedModel && props_count == 2 {
                    break;
                }
            }
            requests
        });
        (port, handle)
    }

    fn channel() -> (Channel<String>, Arc<Mutex<Vec<String>>>) {
        let received = Arc::new(Mutex::new(Vec::new()));
        let target = received.clone();
        let channel = Channel::new(move |message| {
            if let InvokeResponseBody::Json(json) = message {
                target
                    .lock()
                    .unwrap()
                    .push(serde_json::from_str(&json).unwrap());
            }
            Ok(())
        });
        (channel, received)
    }

    fn message(role: &str, content: &str) -> Message {
        Message {
            role: role.into(),
            content: content.into(),
            images: vec![],
        }
    }

    #[tokio::test]
    async fn connects_and_streams_multi_turn_context() {
        let (port, server) = mock_service(MockMode::Reply);
        let backend = Backend::default();
        assert_eq!(connect(port, &backend).await.unwrap().model, "model-a.gguf");
        let (channel, received) = channel();
        let result = run_chat(
            "request".into(),
            vec![
                message("user", "一"),
                message("assistant", "二"),
                message("user", "三"),
            ],
            channel,
            InferenceOptions::default(),
            &backend,
        )
        .await;
        assert_eq!(result.unwrap(), "completed");
        assert_eq!(*received.lock().unwrap(), vec!["你好"]);
        let requests = server.join().unwrap();
        assert_eq!(
            &requests[0]["messages"].as_array().unwrap()[1..],
            &[
                serde_json::json!({"role": "user", "content": "一"}),
                serde_json::json!({"role": "assistant", "content": "二"}),
                serde_json::json!({"role": "user", "content": "三"})
            ]
        );
        assert!(backend.inner.lock().unwrap().active.is_none());
    }

    #[tokio::test]
    async fn rejects_changed_model_before_sending() {
        let (port, server) = mock_service(MockMode::ChangedModel);
        let backend = Backend::default();
        connect(port, &backend).await.unwrap();
        let (channel, _) = channel();
        assert!(
            run_chat(
                "request".into(),
                vec![message("user", "一")],
                channel,
                InferenceOptions::default(),
                &backend
            )
            .await
            .unwrap_err()
            .contains("模型已变化")
        );
        assert!(server.join().unwrap().is_empty());
        assert!(backend.inner.lock().unwrap().active.is_none());
    }

    #[tokio::test]
    async fn cancels_stream_and_cleans_up_request() {
        let (port, server) = mock_service(MockMode::Slow);
        let backend = Backend::default();
        connect(port, &backend).await.unwrap();
        let (first_channel, received) = channel();
        let reply = run_chat(
            "request".into(),
            vec![message("user", "一")],
            first_channel,
            InferenceOptions::default(),
            &backend,
        );
        let cancel = async {
            tokio::time::timeout(Duration::from_secs(2), async {
                while received.lock().unwrap().is_empty() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
            assert!(
                connect(port, &backend)
                    .await
                    .err()
                    .unwrap()
                    .contains("正在生成")
            );
            let (other_channel, _) = channel();
            assert!(
                run_chat(
                    "other".into(),
                    vec![message("user", "二")],
                    other_channel,
                    InferenceOptions::default(),
                    &backend
                )
                .await
                .unwrap_err()
                .contains("已有回复")
            );
            assert!(!stop_request("other", &backend).unwrap());
            assert!(stop_request("request", &backend).unwrap());
        };
        let (result, ()) = tokio::join!(reply, cancel);
        assert_eq!(result.unwrap(), "cancelled");
        assert_eq!(*received.lock().unwrap(), vec!["你好"]);
        assert!(backend.inner.lock().unwrap().active.is_none());
        assert_eq!(server.join().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn reports_model_http_errors_and_cleans_up() {
        let (port, server) = mock_service(MockMode::Error);
        let backend = Backend::default();
        connect(port, &backend).await.unwrap();
        let (channel, _) = channel();
        let error = run_chat(
            "request".into(),
            vec![message("user", "一")],
            channel,
            InferenceOptions::default(),
            &backend,
        )
        .await
        .unwrap_err();
        assert!(error.contains("503") && error.contains("mock failure"));
        assert!(backend.inner.lock().unwrap().active.is_none());
        assert_eq!(server.join().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn sends_images_only_to_vision_model() {
        let (port, server) = mock_service(MockMode::Vision);
        let backend = Backend::default();
        assert!(connect(port, &backend).await.unwrap().vision);
        let (channel, _) = channel();
        let mut question = message("user", "看图");
        question.images.push("data:image/jpeg;base64,AA==".into());
        assert_eq!(
            run_chat(
                "request".into(),
                vec![question],
                channel,
                InferenceOptions::default(),
                &backend
            )
            .await
            .unwrap(),
            "completed"
        );
        let requests = server.join().unwrap();
        assert_eq!(
            requests[0]["messages"][1]["content"],
            serde_json::json!([
                {"type": "text", "text": "看图"},
                {"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,AA=="}}
            ])
        );
    }

    #[test]
    fn rejects_nonlocal_image_urls_and_too_many_images() {
        let mut question = message("user", "看图");
        question.images.push("https://example.com/image.jpg".into());
        assert!(validate_messages(&[question]).is_err());
        let mut question = message("user", "看图");
        question.images = vec!["data:image/jpeg;base64,AA==".into(); 4];
        assert!(validate_messages(&[question]).is_err());
    }

    #[test]
    fn accepts_utf8_split_across_chunks() {
        let mut decoder = StreamDecoder::default();
        let bytes =
            "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\ndata: [DONE]\n".as_bytes();
        let mut text = String::new();
        for chunk in bytes.chunks(2) {
            decoder
                .push(chunk, |part| {
                    text.push_str(part);
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(text, "你好");
        assert!(decoder.finish().is_ok());
    }

    #[test]
    fn rejects_incomplete_and_truncated_streams() {
        let mut decoder = StreamDecoder::default();
        decoder
            .push(
                b"data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n",
                |_| Ok(()),
            )
            .unwrap();
        assert!(decoder.finish().is_err());
        assert!(
            decoder
                .push(
                    b"data: {\"choices\":[{\"finish_reason\":\"length\"}]}\n",
                    |_| Ok(())
                )
                .is_err()
        );
    }

    #[test]
    fn rejects_oversized_sse_line_even_when_terminated() {
        let mut decoder = StreamDecoder::default();
        let mut line = vec![b'x'; 1024 * 1024 + 1];
        line.push(b'\n');
        assert!(decoder.push(&line, |_| Ok(())).is_err());
    }

    #[test]
    fn validates_conversation_order() {
        let user = || Message {
            role: "user".into(),
            content: "问题".into(),
            images: vec![],
        };
        let assistant = || Message {
            role: "assistant".into(),
            content: "回答".into(),
            images: vec![],
        };
        assert!(validate_messages(&[user(), assistant(), user()]).is_ok());
        assert!(validate_messages(&[assistant()]).is_err());
        assert!(validate_messages(&[user(), assistant()]).is_err());
    }
}
