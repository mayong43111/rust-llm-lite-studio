use super::{Backend, JobProcess, Runtime, append_log, capture, stop_owned};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    fs,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};
use tauri::{State, ipc::Channel};

const MIB: u64 = 1024 * 1024;

#[tauri::command]
pub fn image_log(runtime: State<'_, Runtime>) -> Result<String, String> {
    let mut log = runtime.image_log.lock().map_err(|_| "绘图日志不可用。")?;
    Ok(String::from_utf8_lossy(log.make_contiguous()).into_owned())
}

fn report(runtime: &Runtime, progress: &Channel<String>, text: &str) {
    append_log(&runtime.image_log, format!("[Lite] {text}\n").as_bytes());
    let _ = progress.send(text.to_owned());
}

fn engine_dir() -> Result<PathBuf, String> {
    let base = match crate::settings::portable_root().map_err(|e| e.to_string())? {
        Some(root) => root,
        None => crate::settings::base().map_err(|e| e.to_string())?,
    };
    Ok(base.join(r"runtime\sd"))
}

#[tauri::command]
pub fn image_defaults() -> Result<(String, Vec<String>, bool), String> {
    let root = engine_dir()?;
    let directory = match fs::read_to_string(root.join("models.txt")) {
        Ok(path) => path.trim().to_owned(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => crate::settings::Settings::default()
            .general_dir()
            .map_err(|e| e.to_string())?
            .join("qwen-image-2.1")
            .display()
            .to_string(),
        Err(e) => return Err(format!("读取绘图目录失败：{e}")),
    };
    Ok((
        directory,
        crate::install::IMAGE_FILES
            .iter()
            .map(|(name, _, _)| name.replace('/', "\\"))
            .collect(),
        root.join("sd-server.exe").is_file() || root.join("sd-cli.exe").is_file(),
    ))
}

#[derive(serde::Deserialize, Default)]
pub struct Components {
    model: String,
    encoder: String,
    vae: String,
    lora: String,
}

fn component(path: PathBuf) -> Result<(PathBuf, u64), String> {
    if !path.is_absolute()
        || path.to_string_lossy().contains(['"', '\0'])
        || !path.extension().is_some_and(|ext| {
            ext.eq_ignore_ascii_case("safetensors") || ext.eq_ignore_ascii_case("gguf")
        })
    {
        return Err(format!("绘图组件路径无效：{}", path.display()));
    }
    let meta = path
        .metadata()
        .map_err(|e| format!("无法读取 {}：{e}", path.display()))?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(format!("无效的权重文件：{}", path.display()));
    }
    Ok((path, meta.len()))
}

fn free_vram() -> Option<u64> {
    let exe = PathBuf::from(std::env::var_os("SystemRoot")?).join(r"System32\nvidia-smi.exe");
    let output = Command::new(exe)
        .args([
            "--query-gpu=memory.free",
            "--format=csv,noheader,nounits",
            "-i",
            "0",
        ])
        .creation_flags(0x08000000)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()?.trim().parse().ok()
}

fn needs_swap(vram: Option<u64>, ram: u64, weights: u64) -> bool {
    let gpu = vram.unwrap_or(0) * MIB;
    gpu < 4096 * MIB || ram < 3072 * MIB + weights.saturating_sub(gpu.saturating_sub(1536 * MIB))
}

struct ImageJob {
    exe: PathBuf,
    args: String,
    weights: u64,
    prompt: String,
    images: Vec<String>,
    lora: Option<String>,
    steps: u32,
    size: u32,
}

const OFFLOAD: &str = " --offload-to-cpu --max-vram -1";

impl ImageJob {
    fn prepare(
        directory: String,
        components: Components,
        prompt: &str,
        images: Vec<String>,
        steps: u32,
        size: u32,
    ) -> Result<Self, String> {
        if prompt.trim().is_empty()
            || images.len() > 3
            || !(1..=60).contains(&steps)
            || !(256..=1024).contains(&size)
            || size % 32 != 0
        {
            return Err("请输入绘图指令，最多使用三张参考图，并检查尺寸和步数。".into());
        }
        let root = engine_dir()?;
        let exe = if root.join("sd-server.exe").is_file() {
            root.join("sd-server.exe")
        } else {
            root.join("sd-cli.exe")
        };
        if !exe.is_file() {
            return Err(format!("请安装独立绘图引擎：{}", exe.display()));
        }
        let models = if directory.trim().is_empty() {
            image_defaults()?.0
        } else {
            directory
        };
        let models = PathBuf::from(models.trim());
        if !models.is_absolute() || models.to_string_lossy().contains(['"', '\0']) {
            return Err("绘图模型目录必须是本机绝对路径。".into());
        }
        let mut args = String::from("--mmap");
        let mut weights = 0;
        for ((flag, custom), (file, _, _)) in [
            ("--diffusion-model", components.model),
            ("--llm", components.encoder),
            ("--vae", components.vae),
        ]
        .into_iter()
        .zip(crate::install::IMAGE_FILES)
        {
            let (path, size) = component(if custom.trim().is_empty() {
                models.join(file.replace('/', "\\"))
            } else {
                PathBuf::from(custom.trim())
            })?;
            weights += size;
            args.push_str(&format!(" {flag} \"{}\"", path.display()));
        }
        if prompt.to_ascii_lowercase().contains("<lora:") {
            return Err("请在绘图模型管理中选择一个 LoRA，不要在描述中添加 LoRA 标签。".into());
        }
        let mut lora = None;
        if !components.lora.trim().is_empty() {
            let (path, size) = component(PathBuf::from(components.lora.trim()))?;
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or("LoRA 文件名无效")?;
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("safetensors"))
                || name.contains(['<', '>', ':'])
            {
                return Err("请选择一个有效的 LoRA safetensors 文件。".into());
            }
            args.push_str(&format!(
                " --lora-model-dir \"{}\"",
                path.parent().ok_or("LoRA 目录无效")?.display()
            ));
            lora = Some(
                path.file_name()
                    .ok_or("LoRA 文件名无效")?
                    .to_string_lossy()
                    .into_owned(),
            );
            weights += size;
        }
        for image in &images {
            let data = image
                .strip_prefix("data:image/jpeg;base64,")
                .or_else(|| image.strip_prefix("data:image/png;base64,"))
                .ok_or("参考图格式错误。")?;
            if data.is_empty() || data.len() > 8 * 1024 * 1024 || STANDARD.decode(data).is_err() {
                return Err("参考图过大或损坏。".into());
            }
        }
        Ok(Self {
            exe,
            args,
            weights,
            prompt: prompt.to_owned(),
            images,
            lora,
            size,
            steps,
        })
    }

    async fn run_cli(mut self, runtime: &Runtime) -> Result<Option<String>, String> {
        self.args.push_str(&format!(" --prompt-file prompt.txt -o result.png --sampling-method euler --cfg-scale 6 --steps {} -W {} -H {} --vae-tiling", self.steps, self.size, self.size));
        if let Some(file) = self.lora {
            let name = std::path::Path::new(&file)
                .file_stem()
                .ok_or("LoRA 文件名无效")?;
            self.prompt
                .push_str(&format!(" <lora:{}:1.0>", name.to_string_lossy()));
        }
        let dir = tempfile::tempdir().map_err(|e| format!("创建绘图目录失败：{e}"))?;
        fs::write(dir.path().join("prompt.txt"), self.prompt)
            .map_err(|e| format!("写入提示词失败：{e}"))?;
        for (i, image) in self.images.iter().enumerate() {
            let (ext, data) = if let Some(data) = image.strip_prefix("data:image/jpeg;base64,") {
                ("jpg", data)
            } else if let Some(data) = image.strip_prefix("data:image/png;base64,") {
                ("png", data)
            } else {
                return Err("参考图格式错误。".into());
            };
            let bytes = STANDARD
                .decode(data)
                .map_err(|e| format!("参考图损坏：{e}"))?;
            let name = format!("ref{i}.{ext}");
            fs::write(dir.path().join(&name), bytes).map_err(|e| format!("写入参考图失败：{e}"))?;
            self.args.push_str(&format!(" -r {name}"));
        }
        let (job, output) = JobProcess::spawn(&self.exe, &self.args, dir.path())?;
        capture(output, runtime.image_log.clone());
        let code = loop {
            if runtime
                .image_request
                .lock()
                .map_err(|_| "绘图状态不可用")?
                .is_none()
            {
                job.stop()?;
                return Ok(None);
            }
            if let Some(code) = job.try_wait()? {
                break code;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        };
        let result = fs::read(dir.path().join("result.png"));
        if code != 0 || result.is_err() {
            let mut log = runtime.image_log.lock().map_err(|_| "绘图日志不可用")?;
            let text = String::from_utf8_lossy(log.make_contiguous());
            let tail = text.lines().rev().take(6).collect::<Vec<_>>();
            return Err(format!(
                "绘图失败（退出码 {code}）：{}",
                tail.into_iter().rev().collect::<Vec<_>>().join("\n")
            ));
        }

        let bytes = result.map_err(|e| e.to_string())?;
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err("绘图引擎未输出有效 PNG。".into());
        }
        Ok(Some(format!(
            "data:image/png;base64,{}",
            STANDARD.encode(bytes)
        )))
    }
}

pub(super) struct Server {
    process: JobProcess,
    _dir: tempfile::TempDir,
    args: String,
    url: String,
    key: String,
    client: reqwest::Client,
}

pub(super) fn release_server(runtime: &Runtime) -> Result<(), String> {
    if let Some(server) = runtime
        .image_server
        .lock()
        .map_err(|_| "绘图服务状态不可用")?
        .take()
    {
        server.process.stop()?;
        append_log(&runtime.image_log, b"[Lite] sd-server stopped\n");
    }
    Ok(())
}

impl Server {
    fn launch(job: &ImageJob, runtime: &Runtime, offload: bool) -> Result<Self, String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).map_err(|e| format!("无法初始化绘图服务：{e}"))?;
        let key = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(secret);
        fs::write(dir.path().join("api-key"), &key).map_err(|e| e.to_string())?;
        let addr = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .and_then(|listener| listener.local_addr())
            .map_err(|e| e.to_string())?;
        let args = format!(
            "{}{} --listen-ip 127.0.0.1 --listen-port {} --api-key-file api-key --no-media-view --completed-ttl-seconds 30 --weight-residency-ttl 300",
            job.args,
            if offload { OFFLOAD } else { "" },
            addr.port()
        );
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| e.to_string())?;
        let (process, output) = JobProcess::spawn(&job.exe, &args, dir.path())?;
        capture(output, runtime.image_log.clone());
        Ok(Self {
            process,
            _dir: dir,
            args: job.args.clone(),
            url: format!("http://{addr}/sdcpp/v1"),
            key,
            client,
        })
    }

    async fn generate(&self, job: &ImageJob, runtime: &Runtime) -> Result<String, String> {
        let start = Instant::now();
        loop {
            if let Some(code) = self.process.try_wait()? {
                return Err(format!("绘图服务已退出（{code}），请查看绘图日志。"));
            }
            match self
                .client
                .get(format!("{}/capabilities", self.url))
                .bearer_auth(&self.key)
                .send()
                .await
            {
                Ok(response) if response.status().is_success() => break,
                Ok(response) if response.status().as_u16() == 503 => (),
                Ok(response) => {
                    return Err(format!("绘图服务不可用：{}", response.status()));
                }
                Err(e) if e.is_connect() => (),
                Err(e) => return Err(format!("连接绘图服务失败：{e}")),
            }
            if start.elapsed() > Duration::from_secs(90) {
                return Err("绘图服务启动超时。".into());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        let mut body = json!({
            "prompt": job.prompt, "ref_images": job.images, "width": job.size, "height": job.size,
            "seed": -1, "output_format": "png", "vae_tiling_params":{"enabled":true},
            "sample_params":{"sample_method":"euler","sample_steps":job.steps,"guidance":{"txt_cfg":6.0}}
        });
        if let Some(file) = &job.lora {
            body["lora"] = json!([{"path":file,"multiplier":1.0}]);
        }
        let response = self
            .client
            .post(format!("{}/img_gen", self.url))
            .bearer_auth(&self.key)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("提交绘图失败：{e}"))?;
        let status = response.status();
        let data: Value = response
            .json()
            .await
            .map_err(|e| format!("绘图任务响应无效：{e}"))?;
        if !status.is_success() {
            return Err(format!("绘图任务被拒绝：{status} {}", data["error"]));
        }
        let id = data["id"]
            .as_str()
            .filter(|id| {
                !id.is_empty()
                    && id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            })
            .ok_or("绘图服务未返回有效任务编号")?;
        let url = format!("{}/jobs/{id}", self.url);
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let state: Value = self
                .client
                .get(&url)
                .bearer_auth(&self.key)
                .send()
                .await
                .and_then(|r| r.error_for_status())
                .map_err(|e| format!("读取绘图进度失败：{e}"))?
                .json()
                .await
                .map_err(|e| format!("绘图响应无效：{e}"))?;
            match state["status"].as_str() {
                Some("queued" | "generating" | "running") => continue,
                Some("completed") => {
                    let data = state["result"]["images"][0]["b64_json"]
                        .as_str()
                        .filter(|s| s.starts_with("iVBORw0KGgo"))
                        .ok_or("绘图服务未返回 PNG 图片")?;
                    return Ok(format!("data:image/png;base64,{data}"));
                }
                _ => {
                    let error = format!("绘图任务 {}：{}", state["status"], state["error"]);
                    append_log(&runtime.image_log, error.as_bytes());
                    return Err(error);
                }
            }
        }
    }
}

async fn run(
    mut job: ImageJob,
    runtime: &Runtime,
    progress: &Channel<String>,
    cached: Option<Server>,
    offload: bool,
) -> Result<Option<String>, String> {
    if offload && cached.is_none() {
        report(
            runtime,
            progress,
            "Qwen Image 2.1 · 分批加载权重，显存与内存协同推理…",
        );
    }
    if job.exe.ends_with("sd-cli.exe") {
        if offload {
            job.args.push_str(OFFLOAD);
        }
        return job.run_cli(runtime).await;
    }
    let server = match cached {
        Some(server) => {
            report(runtime, progress, "复用常驻绘图服务…");
            server
        }
        None => {
            report(runtime, progress, "启动本地绘图服务…");
            Server::launch(&job, runtime, offload)?
        }
    };
    let cancelled = async {
        loop {
            if runtime
                .image_request
                .lock()
                .map_err(|_| "绘图状态不可用")?
                .is_none()
            {
                return Ok::<_, String>(());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    };
    let result = tokio::select! {
        stopped = cancelled => { stopped?; None },
        result = server.generate(&job, runtime) => Some(result),
    };
    match result {
        Some(Ok(data)) => {
            *runtime
                .image_server
                .lock()
                .map_err(|_| "绘图服务状态不可用")? = Some(server);
            Ok(Some(data))
        }
        other => {
            server.process.stop()?;
            other.transpose()
        }
    }
}
#[tauri::command]
pub fn stop_image(runtime: State<'_, Runtime>, request_id: String) -> Result<bool, String> {
    let mut request = runtime.image_request.lock().map_err(|_| "绘图状态不可用")?;
    Ok(request.take_if(|id| *id == request_id).is_some())
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageOptions {
    request_id: String,
    directory: String,
    components: Components,
    prompt: String,
    images: Vec<String>,
    steps: u32,
    size: u32,
}

#[derive(serde::Serialize)]
pub struct ImageResult {
    image: Option<String>,
    timing: String,
}

#[tauri::command]
pub async fn generate_image(
    options: ImageOptions,
    progress: Channel<String>,
    runtime: State<'_, Runtime>,
    backend: State<'_, Backend>,
) -> Result<ImageResult, String> {
    let result = render(options, progress, &runtime, &backend).await;
    let status = match &result {
        Ok(done) => format!(
            "{} · {}",
            if done.image.is_some() {
                "绘图完成"
            } else {
                "已取消"
            },
            done.timing
        ),
        Err(error) => format!("绘图失败：{error}"),
    };
    append_log(
        &runtime.image_log,
        format!("\n[Lite] {status}\n").as_bytes(),
    );
    result
}

async fn render(
    options: ImageOptions,
    progress: Channel<String>,
    runtime: &Runtime,
    backend: &Backend,
) -> Result<ImageResult, String> {
    let transition = backend.transition()?;
    append_log(
        &runtime.image_log,
        format!(
            "\n[Lite] Qwen Image 2.1 · {} × {} · {} 步 · {} 张参考图\n",
            options.size,
            options.size,
            options.steps,
            options.images.len()
        )
        .as_bytes(),
    );
    let job = ImageJob::prepare(
        options.directory,
        options.components,
        &options.prompt,
        options.images,
        options.steps,
        options.size,
    )?;
    let mut cached = runtime
        .image_server
        .lock()
        .map_err(|_| "绘图服务状态不可用")?
        .take();
    if let Some(server) = &cached
        && (server.args != job.args
            || job.exe.ends_with("sd-cli.exe")
            || server.process.try_wait()?.is_some())
        && let Some(old) = cached.take()
    {
        old.process.stop()?;
    }
    let (_, ram) = crate::hub::memory().map_err(|e| format!("读取内存失败：{e}"))?;
    let mut swapped = false;
    let started = Instant::now();
    let vram = free_vram();
    let gpu = vram
        .map(|v| format!("{v} MiB"))
        .unwrap_or_else(|| "未知".into());
    append_log(
        &runtime.image_log,
        format!(
            "[Lite] 空闲显存 {gpu} · 空闲内存 {} MiB · 权重 {} MiB\n",
            ram / MIB,
            job.weights / MIB
        )
        .as_bytes(),
    );
    if cached.is_none() && transition.model_path()?.is_some() && needs_swap(vram, ram, job.weights)
    {
        let options = runtime
            .child
            .lock()
            .map_err(|_| "模型进程状态不可用")?
            .as_ref()
            .map(|(_, options)| options.clone())
            .ok_or("资源不足，无法自动停止外部服务。请先手动释放资源。")?;
        report(runtime, &progress, "正在释放聊天模型占用的显存和内存…");
        stop_owned(runtime)?;
        transition.clear()?;
        *runtime.suspended.lock().map_err(|_| "暂停状态不可用")? = Some(options);
        swapped = true;
    }
    let free = if swapped { free_vram() } else { vram };
    let offload = free.is_none_or(|v| v * MIB < job.weights + 2048 * MIB);
    *runtime.image_request.lock().map_err(|_| "绘图状态不可用")? = Some(options.request_id);
    let released = started.elapsed();
    let result = run(job, runtime, &progress, cached, offload).await;
    let rendered = started.elapsed();
    *runtime.image_request.lock().map_err(|_| "绘图状态不可用")? = None;
    Ok(ImageResult {
        image: result?,
        timing: if swapped {
            format!(
                "释放 {:.1}s · 绘图 {:.1}s",
                released.as_secs_f32(),
                (rendered - released).as_secs_f32(),
            )
        } else {
            format!("绘图 {:.1}s", rendered.as_secs_f32())
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "loads Qwen4 and Qwen Image 2.1 on the local GPU"]
    async fn real_image_swap() {
        let runtime = Runtime::default();
        let backend = Backend::default();
        let options = super::super::StartOptions {
            engine: crate::engine::Engine::Strata,
            model_path: std::env::var("LITE_TEST_MODEL").unwrap(),
            projector_path: std::env::var("LITE_TEST_VISION").unwrap(),
            engine_path: String::new(),
            backend: "CPU".into(),
            context: 4096,
            threads: 4,
            layers: 0,
        };
        let model = fs::canonicalize(&options.model_path).unwrap();
        let start = Instant::now();
        super::super::start_managed(options, &runtime, &backend)
            .await
            .unwrap();
        eprintln!("Initial chat ready: {:?}", start.elapsed());
        let prompt_start = Instant::now();
        let prompt = crate::backend::agent::write_image_prompt(
            &backend,
            "test-prompt",
            "蓝天下的高山湖泊，湖面倒映着雪山与松林，风景摄影",
            &[],
        )
        .await
        .unwrap()
        .unwrap();
        eprintln!("Agent: {:?} {prompt}", prompt_start.elapsed());
        let progress = Channel::new(|message| {
            if let tauri::ipc::InvokeResponseBody::Json(json) = message {
                eprintln!("{json}");
            }
            Ok(())
        });
        let result = render(
            ImageOptions {
                request_id: "test-image-swap".into(),
                directory: String::new(),
                components: Components::default(),
                prompt,
                images: vec![],
                steps: 24,
                size: 512,
            },
            progress,
            &runtime,
            &backend,
        )
        .await
        .unwrap();
        eprintln!("{}", result.timing);
        assert!(
            runtime.suspended.lock().unwrap().is_some()
                || backend
                    .transition()
                    .unwrap()
                    .model_path()
                    .unwrap()
                    .is_some()
        );
        let image = result.image.unwrap();
        let bytes = STANDARD
            .decode(image.strip_prefix("data:image/png;base64,").unwrap())
            .unwrap();
        assert_eq!(&bytes[16..24], &[0, 0, 2, 0, 0, 0, 2, 0]);
        if let Ok(output) = std::env::var("LITE_TEST_IMAGE_OUTPUT") {
            fs::write(output, bytes).unwrap();
        }
        if runtime.image_server.lock().unwrap().is_some() {
            let edited = render(
                ImageOptions {
                    request_id: "test-edit".into(),
                    directory: String::new(),
                    components: Components::default(),
                    prompt: "Change the sky to orange sunset, preserve the lake".into(),
                    images: vec![image],
                    steps: 4,
                    size: 512,
                },
                Channel::new(|_| Ok(())),
                &runtime,
                &backend,
            )
            .await
            .unwrap();
            eprintln!("Edit: {}", edited.timing);
            assert!(edited.image.is_some());
            let log = runtime.image_log.lock().unwrap().make_contiguous().to_vec();
            assert!(String::from_utf8_lossy(&log).contains("复用常驻绘图服务"));
        }
        if backend
            .transition()
            .unwrap()
            .model_path()
            .unwrap()
            .is_none()
        {
            let start = Instant::now();
            let resumed = super::super::resume_managed(&runtime, &backend)
                .await
                .unwrap();
            eprintln!("Resumed: {:?}", start.elapsed());
            if std::env::var_os("LITE_TEST_VISION").is_some() {
                assert!(resumed.vision);
            }
            let prompt = crate::backend::agent::write_image_prompt(
                &backend,
                "test-resumed",
                "蓝天白云",
                &[],
            )
            .await
            .unwrap()
            .unwrap();
            eprintln!("Resumed agent: {:?} {prompt}", start.elapsed());
            assert!(!prompt.is_empty());
        }
        let current = backend.transition().unwrap().model_path().unwrap().unwrap();
        assert_eq!(fs::canonicalize(current).unwrap(), model);
        stop_owned(&runtime).unwrap();
    }

    #[test]
    fn swap_accounts_for_offloaded_weights_and_runtime_headroom() {
        let weights = 16500 * MIB;
        assert!(needs_swap(Some(500), 24000 * MIB, weights));
        assert!(needs_swap(Some(6000), 4000 * MIB, weights));
        assert!(!needs_swap(Some(6000), 20000 * MIB, weights));
        assert!(!needs_swap(Some(20000), 4000 * MIB, weights));
        assert!(needs_swap(None, 24000 * MIB, weights));
    }
}
