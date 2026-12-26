pub mod image;
mod strata;

use crate::backend::{Backend, Connection, agent::JobProcess};
use crate::engine::Engine;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs::{self, File},
    io::{BufReader, Read},
    net::{Ipv4Addr, TcpListener},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::State;

const LOG_LIMIT: usize = 64 * 1024;

#[derive(Default)]
pub struct Runtime {
    child: Mutex<Option<(ModelProcess, StartOptions)>>,
    suspended: Mutex<Option<StartOptions>>,
    image_server: Mutex<Option<image::Server>>,
    image_request: Mutex<Option<String>>,
    image_log: Arc<Mutex<VecDeque<u8>>>,
    log_engine: Mutex<Option<Engine>>,
    log: Arc<Mutex<VecDeque<u8>>>,
}

enum ModelProcess {
    Llama(Child),
    Strata(JobProcess, tempfile::TempPath),
}

impl ModelProcess {
    fn try_wait(&mut self) -> Result<Option<String>, String> {
        match self {
            Self::Llama(child) => child
                .try_wait()
                .map(|status| status.map(|s| s.to_string()))
                .map_err(|error| format!("检查模型进程失败：{error}")),
            Self::Strata(job, _) => Ok(job.try_wait()?.map(|code| code.to_string())),
        }
    }
}

impl Runtime {
    pub(crate) fn clear_suspended(&self) -> Result<(), String> {
        *self.suspended.lock().map_err(|_| "暂停状态不可用")? = None;
        Ok(())
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if let Err(error) = stop_owned(self) {
            eprintln!("清理模型进程失败：{error}");
        }
    }
}

struct Starting<'a> {
    runtime: &'a Runtime,
    complete: bool,
}

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        if !self.complete
            && let Err(error) = stop_owned(self.runtime)
        {
            eprintln!("清理未完成的模型启动失败：{error}");
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalModel {
    pub(crate) path: String,
    name: String,
    size: u64,
    projector_path: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartOptions {
    engine: Engine,
    engine_path: String,
    model_path: String,
    projector_path: String,
    backend: String,
    context: u32,
    threads: u32,
    layers: u32,
}

fn validate_file(path: &str, extension: &str) -> Result<PathBuf, String> {
    let path = fs::canonicalize(path).map_err(|error| format!("无法访问文件：{error}"))?;
    if !path.is_file()
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
    {
        return Err(format!("请选择有效的 {extension} 文件。"));
    }
    if extension == "gguf" {
        let mut magic = [0; 4];
        File::open(&path)
            .and_then(|mut file| file.read_exact(&mut magic))
            .map_err(|error| format!("无法读取模型文件：{error}"))?;
        if &magic != b"GGUF" {
            return Err(format!("模型文件不是有效的 {extension}。"));
        }
    }
    Ok(path)
}

fn append_log(log: &Mutex<VecDeque<u8>>, bytes: &[u8]) {
    if let Ok(mut log) = log.lock() {
        for &byte in bytes {
            if log.len() == LOG_LIMIT {
                log.pop_front();
            }
            log.push_back(byte);
        }
    }
}

fn capture(reader: impl Read + Send + 'static, log: Arc<Mutex<VecDeque<u8>>>) {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut buffer = [0; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => append_log(&log, &buffer[..count]),
                Err(error) => {
                    append_log(&log, format!("\n读取日志失败：{error}\n").as_bytes());
                    break;
                }
            }
        }
    });
}

fn stop_owned(runtime: &Runtime) -> Result<(), String> {
    let mut slot = runtime.child.lock().map_err(|_| "模型进程状态不可用。")?;
    if let Some((ModelProcess::Llama(child), _)) = slot.as_mut() {
        if child
            .try_wait()
            .map_err(|error| format!("检查模型进程失败：{error}"))?
            .is_none()
        {
            child
                .kill()
                .map_err(|error| format!("停止模型进程失败：{error}"))?;
        }
        child
            .wait()
            .map_err(|error| format!("等待模型进程退出失败：{error}"))?;
    }
    if let Some((ModelProcess::Strata(job, _config), _)) = slot.take() {
        job.stop()?;
    }
    Ok(())
}

#[tauri::command]
pub fn default_engine(backend: &str, current: &str) -> Result<String, String> {
    if let Some(root) = crate::settings::portable_root().map_err(|e| e.to_string())? {
        let dir = root.join(r"runtime\llama");
        let path = std::path::Path::new(current);
        if path.is_file() && !path.starts_with(&dir) {
            return Ok(current.to_owned());
        }
        let engine = bundled_llama(&dir, backend)?;
        return Ok(engine.to_string_lossy().into_owned());
    }
    if !current.is_empty() {
        return Ok(current.to_owned());
    }
    let local = std::env::var_os("LOCALAPPDATA").ok_or("无法确定本地应用目录。")?;
    let local = PathBuf::from(local);
    let bases = [
        local.join(r"Programs\LiteAssistant"),
        local.join(r"Programs\Qwen3-OpenCL"),
    ];
    let candidates = if cfg!(target_arch = "aarch64") {
        vec!["llama-b13559-cpu-arm64", "llama-b13559-opencl"]
    } else {
        vec!["llama-x64", "llama-b13559-vulkan-x64"]
    };
    Ok(bases
        .into_iter()
        .flat_map(|base| {
            candidates
                .iter()
                .map(move |name| base.join(name).join("llama-server.exe"))
        })
        .find(|path| path.is_file())
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default())
}

fn bundled_llama(dir: &std::path::Path, backend: &str) -> Result<PathBuf, String> {
    if !matches!(backend, "CPU" | "OpenCL" | "Vulkan") {
        return Err("未知推理后端。".into());
    }
    let engine = dir.join(backend).join("llama-server.exe");
    if !engine.is_file() {
        return Err(format!(
            "离线包未提供 {backend} 引擎，请切换到 CPU 或选择自定义引擎。"
        ));
    }
    Ok(engine)
}

#[tauri::command]
pub async fn choose_file(kind: String) -> Result<Option<String>, String> {
    let dialog = rfd::AsyncFileDialog::new();
    let dialog = match kind.as_str() {
        "model" => dialog.add_filter("GGUF", &["gguf"]),
        "strata" => dialog.add_filter("Strata", &["strata"]),
        "image" => dialog.add_filter("Qwen Image 2.1", &["safetensors", "gguf"]),
        "lora" => dialog.add_filter("LoRA", &["safetensors"]),
        "engine" => dialog.add_filter("llama-server", &["exe"]),
        _ => return Err("不支持的文件类型。".into()),
    };
    Ok(dialog
        .pick_file()
        .await
        .map(|file| file.path().to_string_lossy().into_owned()))
}

#[tauri::command]
pub async fn choose_directory() -> Option<String> {
    rfd::AsyncFileDialog::new()
        .pick_folder()
        .await
        .map(|file| file.path().to_string_lossy().into_owned())
}

fn model_file(path: &str) -> Result<PathBuf, String> {
    let path = validate_file(path, "gguf")?;
    if !Engine::Llama.accepts(&path)
        || path
            .with_extension("gguf.aria2")
            .try_exists()
            .map_err(|error| format!("无法检查下载状态：{error}"))?
    {
        return Err("请选择完整模型的主文件，而不是视觉组件、其他分片或未完成的下载。".into());
    }
    Ok(path)
}

fn register_in(library: &mut crate::hub::Library, path: PathBuf, restore: bool) -> bool {
    if !restore && library.hidden(&path) {
        return false;
    }
    if library.profile(&path).is_none() {
        library.profiles.insert(path.clone(), Default::default());
    }
    library
        .hidden
        .retain(|hidden| !crate::hub::removal::same(hidden, &path));
    true
}

#[tauri::command]
pub fn register_model(path: String, restore: bool, engine: Engine) -> Result<bool, String> {
    let path = match engine {
        Engine::Llama => model_file(&path)?,
        Engine::Strata => {
            let path = validate_file(&path, "strata")?;
            if path.with_added_extension("aria2").exists() {
                return Err("Strata 模型尚未下载完成。".into());
            }
            path
        }
    };
    let _guard = crate::catalog::LIBRARY_LOCK
        .lock()
        .map_err(|_| "模型库状态不可用。")?;
    let mut library =
        crate::hub::Library::load().map_err(|error| format!("读取模型库失败：{error:#}"))?;
    if !register_in(&mut library, path, restore) {
        return Ok(false);
    }
    library
        .save()
        .map_err(|error| format!("保存模型库失败：{error:#}"))?;
    Ok(true)
}

fn set_projector_in(library: &mut crate::hub::Library, path: PathBuf, projector: Option<PathBuf>) {
    let existing = library
        .profiles
        .keys()
        .find(|key| crate::hub::removal::same(key, &path))
        .cloned()
        .unwrap_or(path);
    let profile = library.profiles.entry(existing).or_default();
    profile.projector = projector;
    profile.text_only = false;
}

#[tauri::command]
pub fn set_model_projector(path: String, projector: String) -> Result<(), String> {
    let strata = Engine::Strata.accepts(std::path::Path::new(&path));
    let path = if strata {
        validate_file(&path, "strata")?
    } else {
        model_file(&path)?
    };
    let projector = if projector.trim().is_empty() {
        None
    } else if strata {
        Some(strata::vision_file(&projector, &path)?)
    } else {
        Some(validate_file(&projector, "gguf")?)
    };
    let _guard = crate::catalog::LIBRARY_LOCK
        .lock()
        .map_err(|_| "模型库状态不可用。")?;
    let mut library =
        crate::hub::Library::load().map_err(|error| format!("读取模型库失败：{error:#}"))?;
    set_projector_in(&mut library, path, projector);
    library
        .save()
        .map_err(|error| format!("保存模型配置失败：{error:#}"))
}

#[tauri::command]
pub fn list_models(directory: String, engine: Engine) -> Result<Vec<LocalModel>, String> {
    let mut roots = Vec::new();
    if let Some(root) = crate::settings::portable_root().map_err(|e| e.to_string())? {
        roots.push(root.join("models"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local = PathBuf::from(local);
        if engine == Engine::Llama {
            roots.push(local.join(r"Programs\Qwen3-OpenCL\models"));
        }
        roots.push(local.join(r"Programs\LiteAssistant\models"));
    }
    if engine == Engine::Llama
        && let Some(home) = std::env::var_os("USERPROFILE")
    {
        roots.push(PathBuf::from(home).join(r".lmstudio\models"));
    }
    if !directory.trim().is_empty() {
        let root = PathBuf::from(directory.trim());
        if !root.is_dir() {
            return Err("模型目录不存在或不可访问。".into());
        }
        roots.push(root);
    }
    let mut pending = roots;
    let mut paths = Vec::new();
    let mut scanned = 0usize;
    while let Some(dir) = pending.pop() {
        if !dir.exists() {
            continue;
        }
        let entries = fs::read_dir(&dir)
            .map_err(|error| format!("无法读取模型目录 {}：{error}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|error| format!("读取模型目录失败：{error}"))?;
            scanned += 1;
            if scanned > 100_000 {
                return Err("模型目录文件过多，请选择更小的目录。".into());
            }
            let kind = entry
                .file_type()
                .map_err(|error| format!("读取文件类型失败：{error}"))?;
            let path = entry.path();
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if entry
                        .metadata()
                        .map_err(|error| format!("读取目录属性失败：{error}"))?
                        .file_attributes()
                        & 0x400
                        != 0
                    {
                        continue;
                    }
                }
                pending.push(path);
            } else if kind.is_file()
                && engine.accepts(&path)
                && !path.with_added_extension("aria2").exists()
            {
                let canonical = fs::canonicalize(&path)
                    .map_err(|error| format!("读取模型路径失败：{error}"))?;
                paths.push(canonical);
            }
        }
    }
    let library =
        crate::hub::Library::load().map_err(|error| format!("读取模型库失败：{error:#}"))?;
    for path in library
        .profiles
        .keys()
        .cloned()
        .chain(library.installed.iter().map(crate::hub::Plan::model))
        .filter(|path| engine.accepts(path) && !path.with_added_extension("aria2").exists())
    {
        match fs::canonicalize(&path) {
            Ok(path) if path.is_file() => paths.push(path),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("读取模型路径失败：{error}")),
        }
    }
    if engine == Engine::Strata && strata::bundled_dir()?.is_none() {
        for preset in strata::presets()? {
            if preset.model.is_file()
                && engine.accepts(&preset.model)
                && !preset.model.with_added_extension("aria2").exists()
            {
                paths.push(validate_file(&preset.model.to_string_lossy(), "strata")?);
            }
        }
    }
    paths.sort_by_cached_key(|path| path.to_string_lossy().to_lowercase());
    paths.dedup_by(|a, b| a.as_os_str().eq_ignore_ascii_case(b.as_os_str()));
    paths.retain(|path| !library.hidden(path));
    paths
        .into_iter()
        .map(|path| {
            let size = path
                .metadata()
                .map_err(|error| format!("读取模型大小失败：{error}"))?
                .len();
            let name = path
                .file_name()
                .ok_or("模型文件缺少名称。")?
                .to_string_lossy()
                .into_owned();
            Ok(LocalModel {
                projector_path: library
                    .projector(&path)
                    .map(|p| p.to_string_lossy().into_owned()),
                path: path.to_string_lossy().into_owned(),
                name,
                size,
            })
        })
        .collect()
}

#[tauri::command]
pub fn runtime_log(runtime: State<'_, Runtime>, engine: Engine) -> Result<String, String> {
    if *runtime.log_engine.lock().map_err(|_| "模型日志不可用。")? != Some(engine) {
        return Ok(String::new());
    }
    let log = runtime.log.lock().map_err(|_| "无法读取模型日志。")?;
    Ok(String::from_utf8_lossy(&log.iter().copied().collect::<Vec<_>>()).into_owned())
}

#[tauri::command]
pub fn stop_model(runtime: State<'_, Runtime>, backend: State<'_, Backend>) -> Result<(), String> {
    let transition = backend.transition()?;
    stop_owned(&runtime)?;
    image::release_server(&runtime)?;
    runtime.clear_suspended()?;
    transition.clear()
}

#[tauri::command]
pub async fn resume_model(
    runtime: State<'_, Runtime>,
    backend: State<'_, Backend>,
) -> Result<Connection, String> {
    resume_managed(&runtime, &backend).await
}

async fn resume_managed(runtime: &Runtime, backend: &Backend) -> Result<Connection, String> {
    let transition = backend.transition()?;
    if transition.model_path()?.is_some() {
        return Err("已有聊天模型连接，未恢复旧模型。".into());
    }
    let options = runtime
        .suspended
        .lock()
        .map_err(|_| "暂停状态不可用")?
        .clone()
        .ok_or("没有待恢复的模型。")?;
    let start = std::time::Instant::now();
    let result = launch_managed(options, runtime, transition, true).await;
    let status = match &result {
        Ok(_) => "聊天模型已恢复".to_owned(),
        Err(e) => format!("恢复失败：{e}"),
    };
    append_log(
        &runtime.image_log,
        format!("[Lite] {status} · {:.1}s\n", start.elapsed().as_secs_f32()).as_bytes(),
    );
    result
}

#[tauri::command]
pub async fn start_model(
    options: StartOptions,
    runtime: State<'_, Runtime>,
    backend: State<'_, Backend>,
) -> Result<Connection, String> {
    start_managed(options, &runtime, &backend).await
}

async fn start_managed(
    options: StartOptions,
    runtime: &Runtime,
    backend: &Backend,
) -> Result<Connection, String> {
    launch_managed(options, runtime, backend.transition()?, false).await
}

async fn launch_managed(
    options: StartOptions,
    runtime: &Runtime,
    transition: crate::backend::Transition<'_>,
    resuming: bool,
) -> Result<Connection, String> {
    if !(512..=1_048_576).contains(&options.context)
        || (options.engine == Engine::Llama
            && (!(1..=256).contains(&options.threads)
                || options.layers > 999
                || !["CPU", "OpenCL", "Vulkan"].contains(&options.backend.as_str())))
    {
        return Err("引擎启动参数无效。".into());
    }
    enum Launch {
        Llama(Command),
        Strata(strata::Preset),
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .map_err(|error| format!("无法分配模型端口：{error}"))?;
    let port = listener
        .local_addr()
        .map_err(|error| format!("无法读取模型端口：{error}"))?
        .port();
    let (model, launch) = match options.engine {
        Engine::Strata => {
            let model = validate_file(&options.model_path, "strata")?;
            let mut preset =
                strata::Preset::select(&model, options.context, &options.projector_path)?;
            if resuming {
                preset.reserve_image_memory()?;
            }
            (model, Launch::Strata(preset))
        }
        Engine::Llama => {
            let model = model_file(&options.model_path)?;
            let command = llama_command(&options, &model, port)?;
            (model, Launch::Llama(command))
        }
    };
    image::release_server(runtime)?;
    stop_owned(runtime)?;
    transition.clear()?;
    runtime.log.lock().map_err(|_| "模型日志不可用。")?.clear();
    *runtime.log_engine.lock().map_err(|_| "模型日志不可用。")? = Some(options.engine);
    drop(listener);
    let child = match launch {
        Launch::Strata(preset) => {
            let (job, output, config) = preset.spawn(port)?;
            capture(output, runtime.log.clone());
            ModelProcess::Strata(job, config)
        }
        Launch::Llama(mut command) => {
            let mut child = command
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|error| format!("启动模型引擎失败：{error}"))?;
            if let Some(stdout) = child.stdout.take() {
                capture(stdout, runtime.log.clone());
            }
            if let Some(stderr) = child.stderr.take() {
                capture(stderr, runtime.log.clone());
            }
            ModelProcess::Llama(child)
        }
    };
    let attempts = if matches!(child, ModelProcess::Strata(..)) {
        300
    } else {
        180
    };
    *runtime.child.lock().map_err(|_| "模型进程状态不可用。")? = Some((child, options));
    let connection = wait_for_model(runtime, transition, port, &model, attempts).await?;
    runtime.clear_suspended()?;
    Ok(connection)
}

fn llama_command(
    options: &StartOptions,
    model: &std::path::Path,
    port: u16,
) -> Result<Command, String> {
    let mut engine_path = PathBuf::from(&options.engine_path);
    if let Some(root) = crate::settings::portable_root().map_err(|e| e.to_string())? {
        let dir = root.join(r"runtime\llama");
        if engine_path.starts_with(&dir) || options.engine_path.is_empty() {
            engine_path = bundled_llama(&dir, &options.backend)?;
        }
    }
    let engine = validate_file(&engine_path.to_string_lossy(), "exe")?;
    if !engine
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("llama-server.exe"))
    {
        return Err("请选择 llama-server.exe。".into());
    }
    let projector = if options.projector_path.trim().is_empty() {
        let library =
            crate::hub::Library::load().map_err(|error| format!("读取模型库失败：{error:#}"))?;
        library
            .projector(model)
            .map(|path| validate_file(&path.to_string_lossy(), "gguf"))
            .transpose()?
    } else {
        Some(validate_file(&options.projector_path, "gguf")?)
    };
    let mut command = Command::new(&engine);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let device = match options.backend.as_str() {
        "CPU" => "none",
        "OpenCL" => "GPUOpenCL",
        _ => "Vulkan0",
    };
    command.arg("-m").arg(model).args([
        "--offline",
        "--jinja",
        "--host",
        "127.0.0.1",
        "--port",
        &port.to_string(),
        "-np",
        "1",
        "-c",
        &options.context.to_string(),
        "-t",
        &options.threads.to_string(),
        "-dev",
        device,
        "-ngl",
        &if options.backend == "CPU" {
            0
        } else {
            options.layers
        }
        .to_string(),
    ]);
    if let Some(projector) = projector {
        command.arg("--mmproj").arg(projector);
    }
    Ok(command)
}

async fn wait_for_model(
    runtime: &Runtime,
    transition: crate::backend::Transition<'_>,
    port: u16,
    model: &std::path::Path,
    attempts: usize,
) -> Result<Connection, String> {
    let mut starting = Starting {
        runtime,
        complete: false,
    };
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(2))
        .build()
        .map_err(|error| format!("无法创建本地客户端：{error}"))?;
    let result = async {
        for _ in 0..attempts {
            {
                let mut slot = runtime.child.lock().map_err(|_| "模型进程状态不可用。")?;
                let (child, _) = slot.as_mut().ok_or("模型进程已停止。")?;
                if let Some(status) = child.try_wait()? {
                    return Err(format!("模型进程已退出：{status}，请查看运行控制台。"));
                }
            }
            if client
                .get(format!("http://127.0.0.1:{port}/health"))
                .send()
                .await
                .is_ok_and(|response| response.status().is_success())
            {
                return transition.attach(port, model).await;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        Err("模型启动超时，请查看运行控制台。".into())
    }
    .await;
    if result.is_ok() {
        starting.complete = true;
    } else {
        stop_owned(runtime)?;
        starting.complete = true;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_engine_requires_the_selected_backend() {
        let dir = tempfile::tempdir().unwrap();
        let cpu = dir.path().join("CPU");
        fs::create_dir(&cpu).unwrap();
        fs::write(cpu.join("llama-server.exe"), []).unwrap();
        assert_eq!(
            bundled_llama(dir.path(), "CPU").unwrap(),
            cpu.join("llama-server.exe")
        );
        assert!(bundled_llama(dir.path(), "Vulkan").is_err());
        assert!(bundled_llama(dir.path(), r".\CPU").is_err());
    }

    #[test]
    fn log_is_bounded_and_keeps_latest_bytes() {
        let log = Mutex::new(VecDeque::new());
        append_log(&log, &vec![b'a'; LOG_LIMIT]);
        append_log(&log, b"end");
        let log = log.lock().unwrap();
        assert_eq!(log.len(), LOG_LIMIT);
        assert_eq!(
            &log.iter().copied().collect::<Vec<_>>()[LOG_LIMIT - 3..],
            b"end"
        );
    }

    #[test]
    fn validates_engine_parameters_and_files() {
        assert!(validate_file("nonexistent.gguf", "gguf").is_err());
    }

    #[tokio::test]
    async fn mismatched_engine_never_starts_a_model() {
        let dir = tempfile::tempdir().unwrap();
        for (engine, file, required) in [
            ("llama-server", "model.strata", "gguf"),
            ("Strata", "model.gguf", "strata"),
        ] {
            let path = dir.path().join(file);
            fs::write(&path, b"GGUF").unwrap();
            let options = serde_json::from_value(serde_json::json!({
                "engine": engine, "modelPath": path, "enginePath": "", "projectorPath": "",
                "backend": "CPU", "context": 4096, "threads": 4, "layers": 0
            }))
            .unwrap();
            let runtime = Runtime::default();
            let result = start_managed(options, &runtime, &Backend::default()).await;
            assert!(matches!(result, Err(message) if message.contains(required)));
            assert!(runtime.child.lock().unwrap().is_none());
        }
    }

    #[test]
    fn registered_models_and_projectors_survive_roundtrip_and_explicit_readd() {
        let dir = tempfile::tempdir().unwrap();
        let model = dir.path().join("model.gguf");
        let projector = dir.path().join("mmproj.gguf");
        fs::write(&model, b"GGUF").unwrap();
        fs::write(&projector, b"GGUF").unwrap();
        let canonical = model.canonicalize().unwrap();
        let mut library = crate::hub::Library::default();
        assert!(register_in(&mut library, canonical.clone(), true));
        set_projector_in(&mut library, model.clone(), Some(projector.clone()));
        assert_eq!(library.profiles.len(), 1);
        let json = serde_json::to_string(&library).unwrap();
        let mut restored: crate::hub::Library = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.projector(&canonical), Some(projector));
        restored.profiles.clear();
        restored.hidden.push(model);
        assert!(!register_in(&mut restored, canonical.clone(), false));
        assert!(register_in(&mut restored, canonical.clone(), true));
        assert!(!restored.hidden(&canonical));
    }

    #[tokio::test]
    #[ignore = "loads a user-specified local model and consumes CPU and memory"]
    async fn real_model_lifecycle() {
        let engine_path = std::env::var("LITE_TEST_ENGINE").expect("LITE_TEST_ENGINE is required");
        let model_path = std::env::var("LITE_TEST_MODEL").expect("LITE_TEST_MODEL is required");
        let runtime = Runtime::default();
        let backend = Backend::default();
        let options = StartOptions {
            engine: if model_path.to_ascii_lowercase().ends_with(".strata") {
                Engine::Strata
            } else {
                Engine::Llama
            },
            engine_path,
            model_path,
            projector_path: String::new(),
            backend: "CPU".into(),
            context: std::env::var("LITE_TEST_CONTEXT")
                .map(|value| value.parse().expect("invalid LITE_TEST_CONTEXT"))
                .unwrap_or(512),
            threads: 2,
            layers: 0,
        };
        let connection = start_managed(options, &runtime, &backend)
            .await
            .unwrap_or_else(|e| {
                let log = runtime.log.lock().unwrap().make_contiguous().to_vec();
                panic!("{e}: {}", String::from_utf8_lossy(&log));
            });
        assert!(connection.port > 0);
        let output = Arc::new(Mutex::new(String::new()));
        let target = output.clone();
        let channel = tauri::ipc::Channel::new(move |message| {
            if let tauri::ipc::InvokeResponseBody::Json(json) = message {
                let part: String = serde_json::from_str(&json).unwrap();
                target.lock().unwrap().push_str(&part);
            }
            Ok(())
        });
        let messages = vec![crate::backend::Message {
            role: "user".into(),
            content: "Say hello briefly.".into(),
            images: vec![],
        }];
        let inference = crate::backend::InferenceOptions {
            temperature: 0.0,
            top_p: 0.95,
            max_tokens: 32,
        };
        let result = tokio::time::timeout(
            Duration::from_secs(180),
            crate::backend::run_chat("real-test".into(), messages, channel, inference, &backend),
        )
        .await
        .expect("inference timeout");
        assert_eq!(result.expect("streaming inference"), "completed");
        assert!(!output.lock().unwrap().trim().is_empty());
        stop_owned(&runtime).expect("stop owned test model");
        assert!(std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, connection.port)).is_err());
    }
}
