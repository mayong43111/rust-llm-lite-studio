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
pub async fn connect_local(
    port: u16,
    backend: State<'_, Backend>,
    runtime: State<'_, crate::runtime::Runtime>,
) -> Result<Connection, String> {
    let connection = connect(port, &backend).await?;
    runtime.clear_suspended()?;
    Ok(connection)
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

#[cfg(test)]
pub(crate) async fn run_chat(
    request_id: String,
    messages: Vec<Message>,
    on_delta: Channel<String>,
    options: InferenceOptions,
    backend: &Backend,
) -> Result<&'static str, String> {
    let channel = Channel::new(move |message| {
        if let tauri::ipc::InvokeResponseBody::Json(data) = message {
            let event: serde_json::Value = serde_json::from_str(&data).unwrap();
            match event["type"].as_str() {
                Some("delta") => on_delta.send(event["text"].as_str().unwrap().to_owned())?,
                Some("usage") => {}
                _ => panic!("Unexpected tool request in chat test: {event}"),
            }
        }
        Ok(())
    });
    agent::run_agent(
        request_id,
        messages,
        options,
        channel,
        backend,
        None,
        crate::browser::DEFAULT_READ_CHARS,
    )
    .await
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
        .map_err(|error| format!("读取服务响应失败：{error}"))?
    {
        if body.len().saturating_add(chunk.len()) > limit {
            return Err("服务响应数据过大。".into());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::agent::AgentDecoder as StreamDecoder;
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::time::Instant;
    use tauri::ipc::InvokeResponseBody;

    #[derive(Clone, Copy, PartialEq)]
    pub(super) enum MockMode {
        Reply,
        ChangedModel,
        Slow,
        Error,
        Vision,
    }

    pub(super) fn mock_service(
        mode: MockMode,
    ) -> (u16, std::thread::JoinHandle<Vec<serde_json::Value>>) {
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
                        let body = format!(
                            "{event}data: {{\"choices\":[{{\"finish_reason\":\"stop\"}}]}}\n\ndata: [DONE]\n\n"
                        );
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
            "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n".as_bytes();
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
        let mut decoder = StreamDecoder::default();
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
