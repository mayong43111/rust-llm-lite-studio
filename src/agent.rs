use crate::{
    install,
    settings::{Backend, Settings, base},
};
use anyhow::{Context, Result, bail, ensure};
use futures_util::{AsyncBufReadExt, AsyncReadExt, TryStreamExt};
use reqwest::{Client, Proxy, Url, redirect::Policy};
use serde_json::{Value, json};
use std::{
    net::{Ipv4Addr, TcpListener},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    time::Duration,
};

fn with_local_port<T>(mut start: impl FnMut(u16) -> Result<Option<T>>) -> Result<T> {
    let mut last = String::new();
    for _ in 0..5 {
        let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) {
            Ok(listener) => listener,
            Err(e) => {
                last = e.to_string();
                continue;
            }
        };
        let port = listener.local_addr()?.port();
        // llama-server must bind its own socket; retry if another process wins the race.
        drop(listener);
        if let Some(value) = start(port)? {
            return Ok(value);
        }
        last = format!("端口 {port} 被占用");
    }
    bail!("尝试 5 次仍无法分配本地模型端口：{last}")
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Source {
    pub title: String,
    pub url: Url,
    pub snippet: String,
}

pub fn source_text(results: &[Source]) -> String {
    results
        .iter()
        .enumerate()
        .map(|(i, s)| format!("[{}] {}\n{}\n{}", i + 1, s.title, s.url, s.snippet))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn parse_results(xml: &str) -> Result<Vec<Source>> {
    let doc = roxmltree::Document::parse(xml).context("Bing 未返回有效 RSS")?;
    let mut results = Vec::new();
    for item in doc.descendants().filter(|node| node.has_tag_name("item")) {
        let field = |name: &str| {
            item.children()
                .find(|n| n.has_tag_name(name))
                .and_then(|n| n.text())
                .unwrap_or("")
                .trim()
        };
        let Ok(url) = Url::parse(field("link")) else {
            continue;
        };
        if !matches!(url.scheme(), "https" | "http")
            || !url.username().is_empty()
            || url.password().is_some()
            || field("title").is_empty()
        {
            continue;
        }
        let snippet: String = field("description").chars().take(240).collect();
        results.push(Source {
            title: field("title").to_owned(),
            url,
            snippet,
        });
        if results.len() == 10 {
            break;
        }
    }
    ensure!(!results.is_empty(), "没有找到可用的搜索结果，请更换关键词");
    Ok(results)
}

pub struct TurnIo {
    runtime: tokio::runtime::Runtime,
    stop: async_channel::Receiver<()>,
}

impl TurnIo {
    pub fn new(stop: async_channel::Receiver<()>) -> Result<Self> {
        Ok(Self {
            runtime: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?,
            stop,
        })
    }

    fn wait<T>(&self, task: impl Future<Output = Result<T>>) -> Result<T> {
        self.runtime.block_on(futures_lite::future::or(
            async {
                let _ = self.stop.recv().await;
                bail!("已停止生成")
            },
            task,
        ))
    }
}

async fn search(client: &Client, query: &str) -> Result<Vec<Source>> {
    let response = client
        .get("https://www.bing.com/search")
        .query(&[("format", "rss"), ("q", query)])
        .send()
        .await
        .context("无法访问 Bing，请检查搜索代理")?
        .error_for_status()?;
    let mut xml = String::new();
    response
        .bytes_stream()
        .map_err(std::io::Error::other)
        .into_async_read()
        .take(1_000_000)
        .read_to_string(&mut xml)
        .await?;
    parse_results(&xml)
}

fn merge_results(groups: Vec<Vec<Source>>) -> Vec<Source> {
    let mut groups: Vec<_> = groups.into_iter().map(Vec::into_iter).collect();
    let mut merged: Vec<Source> = Vec::new();
    // Interleave ranks so one query cannot crowd out the other.
    while groups.iter().any(|group| group.len() > 0) {
        for source in groups.iter_mut().filter_map(Iterator::next) {
            if merged.iter().any(|previous| {
                previous.url.as_str().split('#').next() == source.url.as_str().split('#').next()
                    || previous.title.eq_ignore_ascii_case(&source.title)
            }) {
                continue;
            }
            merged.push(source);
            if merged.len() == 5 {
                return merged;
            }
        }
    }
    merged
}

fn search_client(proxy: &str) -> Result<Client> {
    let mut builder = Client::builder().no_proxy();
    if !proxy.trim().is_empty() {
        builder = builder.proxy(Proxy::all(proxy.trim())?);
    }
    Ok(builder
        .timeout(Duration::from_secs(20))
        .redirect(Policy::none())
        .build()?)
}

pub fn search_all(
    io: &TurnIo,
    proxy: &str,
    queries: &[String],
) -> Result<(Vec<Source>, Vec<String>)> {
    ensure!((1..=2).contains(&queries.len()), "需要一至两组搜索词");
    let client = search_client(proxy)?;
    let mut groups = Vec::new();
    let mut warnings = Vec::new();
    let results = io.wait(async {
        Ok(futures_util::future::join_all(queries.iter().map(|q| search(&client, q))).await)
    })?;
    for (query, result) in queries.iter().zip(results) {
        match result {
            Ok(results) => groups.push(results),
            Err(e) => warnings.push(format!("「{query}」检索失败：{e:#}")),
        }
    }
    Ok((merge_results(groups), warnings))
}

fn local() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(120))
        .build()?)
}

fn runtime(path: std::path::PathBuf) -> Result<Command> {
    let mut command = Command::new(path);
    let exe = std::env::current_exe()?;
    let dir = exe.parent().context("无法定位应用目录")?;
    if dir.join("msvcp140.dll").is_file() {
        let old = std::env::var_os("PATH").context("无法读取 PATH")?;
        command.env(
            "PATH",
            std::env::join_paths(
                std::iter::once(dir.to_owned()).chain(std::env::split_paths(&old)),
            )?,
        );
    }
    Ok(command)
}
fn powershell() -> Result<Command> {
    let mut ps = runtime(install::powershell()?)?;
    ps.creation_flags(winapi::um::winbase::CREATE_NO_WINDOW)
        .args(["-NoLogo", "-NoProfile", "-NonInteractive"]);
    Ok(ps)
}

fn worker(action: &str, text: &str, settings: Option<&Settings>) -> Result<String> {
    let mut ps = powershell()?;
    if let Some(settings) = settings {
        ps.env("QWEN_ENGINE", install::engine(settings.backend)?)
            .env("QWEN_MODEL", settings.model()?);
    }
    let out = ps
        .env("NO_COLOR", "1")
        .env("QWEN_ACTION", action)
        .env("QWEN_INPUT", text)
        .args(["-Command", include_str!("worker.ps1")])
        .output()
        .context("无法启动 PowerShell 7")?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    ensure!(out.status.success(), "PowerShell 失败：{stderr}{stdout}");
    Ok(format!("{stdout}{stderr}").trim().to_owned())
}

#[derive(serde::Deserialize)]
pub struct RuntimeInfo {
    pub port: u16,
    pub vision: bool,
    pub projector: Option<String>,
    pub model: String,
    pub engine: String,
    pub quantization: Option<String>,
    pub context: u32,
    pub device: Option<String>,
    pub threads: Option<u32>,
    pub gpu_layers: Option<u32>,
}

pub fn restart(settings: &Settings, previous: &Settings) -> Result<RuntimeInfo> {
    worker("Restart", "", Some(previous))?;
    ready(settings)
}

pub fn ready(settings: &Settings) -> Result<RuntimeInfo> {
    let output = worker("Ready", "", Some(settings)).context("本地模型启动检查失败")?;
    if output != "QWEN_START_REQUIRED" {
        return serde_json::from_str(&output).context("读取模型运行参数失败");
    }
    let log = crate::console::create_log().context("无法创建模型控制台日志")?;
    let model = settings.check_model()?;
    let library = crate::hub::Library::load()?;
    let profile = library.profile(&model);
    let threads = profile.and_then(|p| p.threads).unwrap_or(settings.threads);
    let context = profile.and_then(|p| p.context).unwrap_or(settings.context);
    let layers = if settings.backend == Backend::Cpu {
        0
    } else {
        profile
            .and_then(|p| p.layers)
            .unwrap_or(settings.gpu_layers)
    };
    let client = local()?;
    let projector = if library.overrides_vision(&model) {
        library.projector(&model)
    } else {
        settings.vision_component()?.map(|(p, _)| p)
    };
    with_local_port(|port| {
        let mut server = runtime(install::engine(settings.backend)?)?;
        if let Some(projector) = &projector
            && projector.is_file()
        {
            server
                .arg("--mmproj")
                .arg(projector)
                .args(["--image-max-tokens", "1024"]);
        }
        if library.find(&model).is_none()
            && (settings.model_path.is_empty()
                || crate::settings::Model::ALL.iter().any(|id| {
                    model
                        .file_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case(id.weight().file))
                }))
        {
            server.args(["--reasoning", "off", "--spec-type", "ngram-simple"]);
        }
        let mut child = server
            .args(["--port", &port.to_string()])
            .arg("-m")
            .arg(&model)
            .args([
                "--offline",
                "--host",
                "127.0.0.1",
                "-np",
                "1",
                "-c",
                &context.to_string(),
                "-t",
                &threads.to_string(),
                "-dev",
                settings.backend.device(),
                "-ngl",
                &layers.to_string(),
                "-fa",
                "on",
                "-ctk",
                "f16",
                "-ctv",
                "f16",
            ])
            .current_dir(base()?)
            .creation_flags(winapi::um::winbase::CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log.try_clone()?)
            .spawn()
            .context("启动 llama-server 失败")?;
        let result = (|| -> Result<Option<RuntimeInfo>> {
            // A cold OpenCL kernel cache can take more than 90 seconds with a vision encoder.
            for _ in 0..180 {
                if let Some(status) = child.try_wait()? {
                    if TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_err() {
                        return Ok(None);
                    }
                    bail!("模型进程已退出：{status}，请检查模型、运行库和推理后端")
                }
                if client
                    .get(format!("http://127.0.0.1:{port}/health"))
                    .timeout(Duration::from_secs(2))
                    .send()
                    .is_ok_and(|r| r.status().is_success())
                {
                    let output =
                        worker("Ready", &format!("{}:{port}", child.id()), Some(settings))?;
                    if output == "QWEN_PORT_BUSY" || output == "QWEN_START_REQUIRED" {
                        return Ok(None);
                    }
                    return Ok(Some(
                        serde_json::from_str(&output).context("读取模型运行参数失败")?,
                    ));
                }
                std::thread::sleep(Duration::from_secs(1));
            }
            bail!("模型启动超时，请检查端口 {port} 和模型进程。")
        })();
        if !matches!(result, Ok(Some(_))) && child.try_wait()?.is_none() {
            child.kill()?;
            child.wait()?;
        }
        result
    })
}

#[derive(Debug)]
pub enum Turn {
    Text(String),
    Search {
        id: String,
        arguments: String,
        queries: Vec<String>,
    },
    Shell(String),
}

async fn read_turn(
    reader: impl futures_util::AsyncBufRead + Unpin,
    mut delta: impl FnMut(&str, Option<f64>),
) -> Result<Turn> {
    let mut text = String::new();
    let (mut id, mut name, mut arguments) = (String::new(), String::new(), String::new());
    let mut tool = false;
    let mut finished = false;
    let mut lines = reader.lines();
    while let Some(line) = lines.try_next().await? {
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        if data.trim() == "[DONE]" {
            if tool {
                ensure!(finished && !id.is_empty(), "工具调用未完整结束，未执行");
                return match name.as_str() {
                    "web_search" => Ok(Turn::Search {
                        queries: parse_queries(&arguments)?,
                        id,
                        arguments,
                    }),
                    "shell" => {
                        #[derive(serde::Deserialize)]
                        #[serde(deny_unknown_fields)]
                        struct ShellArgs {
                            command: String,
                        }
                        Ok(Turn::Shell(
                            serde_json::from_str::<ShellArgs>(&arguments)
                                .context("命令参数无效，未执行")?
                                .command,
                        ))
                    }
                    _ => bail!("不支持的工具：{name}，未执行"),
                };
            }
            ensure!(!text.trim().is_empty(), "模型未返回文字");
            return Ok(Turn::Text(text));
        }
        let chunk: Value = serde_json::from_str(data)?;
        if let Some(error) = chunk.get("error") {
            bail!("模型错误：{error}")
        }
        let choice = &chunk["choices"][0];
        if let Some(calls) = choice["delta"]["tool_calls"]
            .as_array()
            .filter(|c| !c.is_empty())
        {
            ensure!(
                !finished && calls.len() == 1 && calls[0]["index"] == 0,
                "每次只允许一个完整工具调用，未执行"
            );
            let call = &calls[0];
            tool = true;
            if let Some(value) = call["id"].as_str() {
                ensure!(id.is_empty() || value == id, "工具调用 ID 不一致，未执行");
                id = value.to_owned();
            }
            if let Some(value) = call["function"]["name"].as_str() {
                name.push_str(value);
            }
            if let Some(value) = call["function"]["arguments"].as_str() {
                arguments.push_str(value);
            }
        }
        let rate = chunk["timings"]["predicted_per_second"]
            .as_f64()
            .filter(|v| *v > 0.0);
        let token = choice["delta"]["content"].as_str().unwrap_or_default();
        if !token.is_empty() || rate.is_some() {
            text.push_str(token);
            delta(token, rate);
        }
        match choice["finish_reason"].as_str() {
            None => {}
            Some("stop") if !tool => {}
            Some("tool_calls") if tool => finished = true,
            Some("length") => bail!("模型输出达到回复上限，内容不完整。可在设置中提高回复上限。"),
            Some(reason) => bail!("模型响应异常终止：{reason}，未执行工具"),
        }
    }
    bail!("模型响应提前中断")
}

fn fit_context(
    body: &mut Value,
    capacity: u64,
    mut count: impl FnMut(&Value) -> Result<u64>,
) -> Result<()> {
    let limit = body["max_tokens"].as_u64().context("缺少回复上限")?;
    let messages = body["messages"].as_array().context("缺少对话")?;
    let last = messages
        .iter()
        .rposition(|m| m["role"] == "user")
        .context("缺少当前问题")?;
    let budget = capacity.saturating_sub(limit);
    if count(body)? <= budget {
        return Ok(());
    }
    let original = body["messages"].take();
    let all = original.as_array().unwrap();
    let (mut low, mut high) = (1, last / 2 + 1);
    while low < high {
        let mid = (low + high) / 2;
        body["messages"] = Value::Array(all[mid * 2..].to_vec());
        if count(body)? <= budget {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    ensure!(
        low <= last / 2,
        "当前问题、工具结果和回复上限超出模型上下文，请缩短输入或调整设置"
    );
    body["messages"] = Value::Array(all[low * 2..].to_vec());
    Ok(())
}

fn request(
    io: &TurnIo,
    mut body: Value,
    settings: &Settings,
    port: u16,
) -> Result<reqwest::RequestBuilder> {
    let api = format!("http://127.0.0.1:{port}");
    let client = Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(120))
        .build()?;
    let json_request = |request: reqwest::RequestBuilder| -> Result<Value> {
        io.wait(async { Ok(request.send().await?.error_for_status()?.json().await?) })
    };
    let props = json_request(client.get(format!("{api}/props")))?;
    let expected = settings.model()?;
    ensure!(
        props["model_path"]
            .as_str()
            .is_some_and(|s| std::path::Path::new(s) == expected),
        "端口 {port} 不是预期的本地模型，请核对模型路径并重启模型"
    );
    let capacity = props["default_generation_settings"]["n_ctx"]
        .as_u64()
        .context("无法读取运行中模型的上下文长度")?;
    fit_context(&mut body, capacity, |input| {
        let mut template_input = input.clone();
        let mut images = 0;
        for message in template_input["messages"]
            .as_array_mut()
            .context("缺少消息")?
        {
            if let Some(parts) = message["content"].as_array() {
                images += parts.iter().filter(|p| p["type"] == "image_url").count() as u64;
                message["content"] = json!(
                    parts
                        .iter()
                        .filter_map(|p| p["text"].as_str())
                        .collect::<String>()
                );
            }
        }
        ensure!(
            images == 0 || props["modalities"]["vision"] == true,
            "当前模型未加载视觉组件"
        );
        let template = json_request(
            client
                .post(format!("{api}/apply-template"))
                .json(&template_input),
        )?;
        let prompt = template["prompt"].as_str().context("模型模板缺少 prompt")?;
        let tokens = json_request(
            client
                .post(format!("{api}/tokenize"))
                .json(&json!({"content":prompt,"add_special":true,"parse_special":true})),
        )?;
        Ok(tokens["tokens"]
            .as_array()
            .context("无法计算上下文长度")?
            .len() as u64
            + images * 1056)
    })
    .context("计算对话上下文失败")?;
    Ok(client
        .post(format!("{api}/v1/chat/completions"))
        .json(&body))
}

pub fn auto(
    io: &TurnIo,
    messages: &[Value],
    remaining: usize,
    settings: &Settings,
    port: u16,
    delta: impl FnMut(&str, Option<f64>),
) -> Result<Turn> {
    let mut body = json!({
        "messages":messages,"stream":true,"timings_per_token":true,
        "temperature":settings.temperature,"top_p":settings.top_p,"max_tokens":settings.max_tokens
    });
    if remaining > 0 {
        body["tool_choice"] = json!("auto");
        body["parallel_tool_calls"] = json!(false);
        body["tools"] = json!([
            {"type":"function","function":{"name":"web_search","description":"Bing 网页搜索，返回标题、链接和摘要。","parameters":query_schema(remaining.min(2))}},
            {"type":"function","function":{"name":"shell","description":"提交单行 Windows PowerShell 7 命令供用户审批。","parameters":{"type":"object","properties":{"command":{"type":"string"}},"required":["command"],"additionalProperties":false}}}
        ]);
    }
    let request = request(io, body, settings, port)?;
    io.wait(async {
        let response = request.send().await?.error_for_status()?;
        let stream = response
            .bytes_stream()
            .map_err(std::io::Error::other)
            .into_async_read();
        read_turn(futures_util::io::BufReader::new(stream), delta).await
    })
}

fn query_schema(max: usize) -> Value {
    json!({"type":"object","properties":{"queries":{"type":"array","minItems":1,"maxItems":max,"items":{"type":"string","maxLength":120}}},
        "required":["queries"],"additionalProperties":false})
}

fn parse_queries(raw: &str) -> Result<Vec<String>> {
    let plan: Value = serde_json::from_str(raw).context("模型生成的搜索词格式有误")?;
    ensure!(
        plan.as_object().is_some_and(|o| o.len() == 1),
        "搜索参数无效"
    );
    let list = plan["queries"].as_array().context("模型未提供搜索词")?;
    ensure!(!list.is_empty(), "请补充具体搜索主题");
    ensure!((1..=2).contains(&list.len()), "搜索词组数量无效");
    let mut queries: Vec<String> = Vec::new();
    for item in list {
        let q = item.as_str().context("搜索词必须为文字")?.trim();
        ensure!(
            (1..=120).contains(&q.chars().count()) && !q.chars().any(char::is_control),
            "搜索词为空、过长或含控制字符"
        );
        let q = q.split_whitespace().collect::<Vec<_>>().join(" ");
        if !queries.iter().any(|v| v.eq_ignore_ascii_case(&q)) {
            queries.push(q);
        }
    }
    Ok(queries)
}

#[derive(Debug)]
pub struct Preview(String);

impl Preview {
    pub fn text(&self) -> &str {
        &self.0
    }

    fn validate(text: &str) -> Result<Self> {
        let cmd = text.trim();
        ensure!(!cmd.is_empty() && cmd.chars().count() <= 500 &&
            !cmd.chars().any(|c| c.is_control() || matches!(c,'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}')) &&
            !cmd.ends_with(['?', '？']) && !cmd.contains("```"),
            "需要一条完整、可见的单行命令，未执行：\n{cmd}");
        Ok(Self(cmd.to_string()))
    }

    pub fn checked(answer: &str) -> Result<Self> {
        let preview = Self::validate(answer)?;
        // Parse as data before showing the command. Never evaluate the draft here.
        let check = powershell()?.env("QWEN_CHECK",preview.text()).args(["-Command",
            "$e=$null; $ast=[System.Management.Automation.Language.Parser]::ParseInput($env:QWEN_CHECK,[ref]$null,[ref]$e); if($e.Count -or !$ast.EndBlock.Statements.Count){exit 1}"])
            .output()?;
        ensure!(
            check.status.success(),
            "PowerShell 语法检查失败，未执行：\n{answer}"
        );
        Ok(preview)
    }

    pub fn run_approved(self) -> Result<String> {
        worker("Run", &self.0, None)
    }
}

#[cfg(test)]
mod tests {
    use futures_lite::future::block_on;
    #[test]
    fn stop_disconnects_an_idle_stream_before_the_next_token() -> Result<()> {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let url = format!("http://{}/", listener.local_addr()?);
        let server = std::thread::spawn(move || -> Result<()> {
            let (mut socket, _) = listener.accept()?;
            socket.set_read_timeout(Some(Duration::from_secs(4)))?;
            let mut headers = BufReader::new(&socket).lines();
            while !headers.next().context("missing headers")??.is_empty() {}
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n")?;
            assert_eq!(socket.read(&mut [0])?, 0);
            Ok(())
        });
        let (tx, rx) = async_channel::bounded(1);
        let io = TurnIo::new(rx)?;
        let result = io.wait(async {
            let response = Client::builder()
                .no_proxy()
                .build()?
                .get(url)
                .send()
                .await?;
            let stream = response
                .bytes_stream()
                .map_err(std::io::Error::other)
                .into_async_read();
            read_turn(futures_util::io::BufReader::new(stream), |text, _| {
                assert_eq!(text, "partial");
                tx.close();
            })
            .await
        });
        assert_eq!(result.unwrap_err().to_string(), "已停止生成");
        drop(io);
        server.join().unwrap()
    }
    #[test]
    fn retries_only_port_conflicts() {
        let mut calls = 0;
        let port = super::with_local_port(|port| {
            calls += 1;
            assert_ne!(port, 0);
            Ok((calls == 5).then_some(port))
        })
        .unwrap();
        assert_ne!(port, 0);
        assert_eq!(calls, 5);
        calls = 0;
        assert!(
            super::with_local_port::<()>(|_| {
                calls += 1;
                Ok(None)
            })
            .is_err()
        );
        assert_eq!(calls, 5);
        calls = 0;
        assert!(
            super::with_local_port::<()>(|_| {
                calls += 1;
                anyhow::bail!("engine error")
            })
            .is_err()
        );
        assert_eq!(calls, 1);
    }
    #[test]
    fn context_keeps_newest_complete_pairs_and_current_tool_call() {
        let mut body = json!({"max_tokens":2,"messages":[
            {"role":"user","content":"1"},{"role":"assistant"},
            {"role":"user","content":"2"},{"role":"assistant"},
            {"role":"user","content":"3"},{"role":"assistant"},
            {"role":"user","content":"4"},{"role":"assistant"},{"role":"tool"}
        ]});
        let count = |body: &Value| Ok(body["messages"].as_array().unwrap().len() as u64);
        fit_context(&mut body, 11, count).unwrap();
        assert_eq!(body["messages"][0]["content"], "1");
        fit_context(&mut body, 8, count).unwrap();
        assert_eq!(body["messages"][0]["content"], "3");
        assert_eq!(body["messages"][4]["role"], "tool");
        assert!(fit_context(&mut body, 4, count).is_err());
    }

    #[test]
    fn empty_proxy_connects_directly_and_explicit_proxy_receives_request() {
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
        };
        let (_tx, rx) = async_channel::bounded(1);
        let io = TurnIo::new(rx).unwrap();
        for proxy in ["", "  ", "explicit"] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/", listener.local_addr().unwrap());
            let (address, target, prefix) = if proxy == "explicit" {
                (
                    url.as_str(),
                    "http://example.invalid/",
                    "GET http://example.invalid/ ",
                )
            } else {
                (proxy, url.as_str(), "GET / ")
            };
            let client = super::search_client(address).unwrap();
            let server = std::thread::spawn(move || {
                let (mut socket, _) = listener.accept().unwrap();
                let mut lines = BufReader::new(&socket).lines();
                assert!(lines.next().unwrap().unwrap().starts_with(prefix));
                while !lines.next().unwrap().unwrap().is_empty() {}
                socket
                    .write_all(b"HTTP/1.1 204 No Content\r\n\r\n")
                    .unwrap();
            });
            assert_eq!(
                io.wait(async { Ok(client.get(target).send().await?.status()) })
                    .unwrap(),
                204
            );
            server.join().unwrap();
        }
    }

    use super::*;

    #[test]
    fn allow_only_single_visible_command() {
        for s in ["", "a\nb", "a\u{202e}b", "请指定文件？", "```ps\nls\n```"] {
            assert!(Preview::validate(s).is_err());
        }
        assert_eq!(
            Preview::validate("Get-Item '文件 1'").unwrap().text(),
            "Get-Item '文件 1'"
        );
    }

    #[test]
    fn stream_rejects_partial_commands() {
        let s = "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n";
        assert!(block_on(read_turn(s.as_bytes(), |_, _| {})).is_err());
        let mut live = String::new();
        let full = block_on(read_turn(
            format!("{s}data: [DONE]\n").as_bytes(),
            |v, _| live.push_str(v),
        ))
        .unwrap();
        assert_eq!(live, "你好");
        assert!(matches!(full,Turn::Text(text) if text==live));
    }

    #[test]
    fn stream_reports_server_speed_without_counting_chunks() {
        let data = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}],\"timings\":{\"predicted_per_second\":0}}\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"！\"}}],\"timings\":{\"predicted_per_second\":9.61}}\n",
            "data: {\"choices\":[],\"timings\":{\"predicted_per_second\":9.78}}\n",
            "data: [DONE]\n"
        );
        let mut rates = Vec::new();
        let reply = block_on(read_turn(data.as_bytes(), |_, rate| rates.push(rate))).unwrap();
        assert!(matches!(reply,Turn::Text(s) if s=="你好！"));
        assert_eq!(rates, [None, Some(9.61), Some(9.78)]);
    }
    #[test]
    fn streamed_function_requires_complete_single_call() {
        let first = r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"abc","function":{"name":"web_search","arguments":"{\"queries\":"}}]}}]}"#;
        let second = r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"[\"EVE Online\"]}"}}]}}]}"#;
        let end = r#"data: {"choices":[{"finish_reason":"tool_calls","delta":{}}]}"#;
        let stream = format!("{first}\n{second}\n{end}\ndata: [DONE]\n");
        let read = |s: &str| {
            block_on(read_turn(s.as_bytes(), |_, _| {
                panic!("工具参数不能进入正文")
            }))
        };
        assert!(
            matches!(read(&stream),Ok(Turn::Search{id,queries,..}) if id=="abc" && queries==["EVE Online"])
        );
        for invalid in [
            stream.replace(end, ""),
            stream.replace("[DONE]", ""),
            stream.replace("web_search", "unknown"),
            stream.replace("tool_calls\",\"delta", "length\",\"delta"),
            stream.replace("\"index\":0", "\"index\":1"),
            stream.replace(second, ""),
        ] {
            assert!(read(&invalid).is_err());
        }
    }

    #[test]
    fn query_plan_limits_and_normalizes_outbound_terms() {
        assert_eq!(
            parse_queries(r#"{"queries":[" Rust  Windows ","rust windows"]}"#).unwrap(),
            ["Rust Windows"]
        );
        for invalid in [
            r#"{"queries":[""]}"#,
            r#"{"queries":["a","b","c"]}"#,
            r#"{"queries":["a\nb"]}"#,
            "raw question",
        ] {
            assert!(parse_queries(invalid).is_err());
        }
    }

    #[test]
    fn interleaves_results_and_ignores_duplicate_anchors() {
        let source = |title: &str, path: &str| Source {
            title: title.into(),
            url: Url::parse(&format!("https://example.org/{path}")).unwrap(),
            snippet: String::new(),
        };
        let merged = merge_results(vec![
            vec![source("A", "a"), source("B", "b"), source("C", "c")],
            vec![
                source("D", "d"),
                source("copy", "a#top"),
                source("b", "alt"),
                source("E", "e"),
                source("F", "f"),
            ],
        ]);
        assert_eq!(
            merged.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(),
            ["A", "D", "B", "C", "E"]
        );
    }

    #[test]
    fn sources_only_include_web_links() {
        let xml = "<rss><channel><item><title>A</title><link>file:///test</link></item><item><title>B &amp; C</title><link>https://example.org/</link><description>摘要</description></item></channel></rss>";
        assert_eq!(
            source_text(&parse_results(xml).unwrap()),
            "[1] B & C\nhttps://example.org/\n摘要"
        );
    }
}
