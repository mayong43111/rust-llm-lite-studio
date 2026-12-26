use crate::engine::Engine;
use crate::{hub, install, settings};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tauri::State;

pub(crate) static LIBRARY_LOCK: Mutex<()> = Mutex::new(());

#[derive(Default)]
pub struct ImageDownload(Mutex<Option<Arc<AtomicBool>>>);

#[tauri::command]
pub fn pause_image_download(state: State<'_, ImageDownload>) -> Result<(), String> {
    let guard = state.0.lock().map_err(|_| "下载状态不可用")?;
    guard
        .as_ref()
        .ok_or("没有正在下载的绘图组件")?
        .store(true, Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub async fn download_image_bundle(
    directory: String,
    options: NetworkOptions,
    progress: tauri::ipc::Channel<String>,
    state: State<'_, ImageDownload>,
) -> Result<(), String> {
    let settings = network_settings(&options)?;
    let stop = Arc::new(AtomicBool::new(false));
    {
        let mut guard = state.0.lock().map_err(|_| "下载状态不可用")?;
        if guard.is_some() {
            return Err("绘图组件正在下载。".into());
        }
        *guard = Some(stop.clone());
    }
    let result = tauri::async_runtime::spawn_blocking(move || {
        install::image_bundle(
            &settings,
            std::path::Path::new(&directory),
            &|text| {
                let _ = progress.send(text);
            },
            &stop,
        )
        .map_err(|e| format!("{e:#}"))
    })
    .await;
    *state.0.lock().map_err(|_| "下载状态不可用")? = None;
    result.map_err(|e| format!("绘图组件下载任务失败：{e}"))?
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NetworkOptions {
    #[serde(default)]
    engine: Engine,
    model_proxy: String,
    proxy_mode: String,
    route: String,
    mirrors: String,
    model_directory: String,
}

fn network_settings(options: &NetworkOptions) -> Result<settings::Settings, String> {
    let proxy_mode = match options.proxy_mode.as_str() {
        "全部直连" => hub::ProxyMode::Direct,
        "仅元数据" => hub::ProxyMode::Metadata,
        "全部使用代理" => hub::ProxyMode::All,
        "自动尝试" => hub::ProxyMode::Auto,
        _ => return Err("模型代理策略无效。".into()),
    };
    let route = match options.route.as_str() {
        "自动选择" => hub::Route::Auto,
        "仅官方" => hub::Route::Official,
        "仅镜像" => hub::Route::Mirrors,
        "仅自定义" => hub::Route::Custom,
        _ => return Err("模型访问线路无效。".into()),
    };
    let mut settings = settings::Settings::default();
    settings.engine = options.engine;
    settings.network = hub::Network {
        route,
        proxy_mode,
        mirrors: options
            .mirrors
            .split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
    };
    settings.download_proxy = options.model_proxy.trim().to_owned();
    settings.model_dir = options.model_directory.trim().to_owned();
    settings.validate().map_err(|error| format!("{error:#}"))?;
    settings
        .validate_directories()
        .map_err(|error| format!("{error:#}"))?;
    Ok(settings)
}

fn provider(value: &str) -> Result<hub::Provider, String> {
    match value {
        "Hugging Face" => Ok(hub::Provider::HuggingFace),
        "ModelScope" => Ok(hub::Provider::ModelScope),
        _ => Err("模型来源无效。".into()),
    }
}

#[tauri::command]
pub async fn discover_models(
    source: String,
    query: String,
    options: NetworkOptions,
) -> Result<(hub::Catalog, String), String> {
    let source = provider(&source)?;
    let settings = network_settings(&options)?;
    tauri::async_runtime::spawn_blocking(move || {
        hub::discover(&settings, source, &query).map_err(|error| format!("{error:#}"))
    })
    .await
    .map_err(|error| format!("模型搜索任务失败：{error}"))?
}

#[tauri::command]
pub async fn test_model_routes(options: NetworkOptions) -> Result<String, String> {
    let settings = network_settings(&options)?;
    tauri::async_runtime::spawn_blocking(move || hub::test_routes(&settings))
        .await
        .map_err(|error| format!("线路测试失败：{error}"))
}

#[tauri::command]
pub async fn download_engine(backend: String, options: NetworkOptions) -> Result<String, String> {
    if options.engine != Engine::Llama {
        return Err("Strata 请使用本机安装的运行环境。".into());
    }
    let settings = network_settings(&options)?;
    let backend = match backend.as_str() {
        "CPU" => settings::Backend::Cpu,
        #[cfg(target_arch = "aarch64")]
        "OpenCL" => settings::Backend::OpenCL,
        #[cfg(target_arch = "x86_64")]
        "Vulkan" => settings::Backend::Vulkan,
        _ => return Err("此系统不支持所选引擎，请选择 CPU 或当前平台支持的后端。".into()),
    };
    tauri::async_runtime::spawn_blocking(move || {
        install::install_engine_only(&settings, backend, &|_| {})
            .map(|path| path.to_string_lossy().into_owned())
            .map_err(|error| format!("{error:#}"))
    })
    .await
    .map_err(|error| format!("引擎下载任务失败：{error}"))?
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Task {
    id: String,
    plan: hub::Plan,
    options: NetworkOptions,
    state: String,
    message: String,
}

#[derive(Default)]
struct Inner {
    loaded: bool,
    tasks: Vec<Task>,
    active: Option<(String, Arc<AtomicBool>)>,
    worker: bool,
    error: String,
}

#[derive(Default)]
pub struct Downloads {
    inner: Arc<Mutex<Inner>>,
}

fn path() -> Result<std::path::PathBuf, String> {
    Ok(settings::base()
        .map_err(|error| format!("{error:#}"))?
        .join("Rust")
        .join("lite-downloads.json"))
}

fn persist(inner: &Inner) -> Result<(), String> {
    settings::save_json(path()?, &inner.tasks)
        .map_err(|error| format!("保存下载任务失败：{error:#}"))
}

fn load(inner: &mut Inner) -> Result<(), String> {
    load_from(inner, &path()?)
}

fn load_from(inner: &mut Inner, path: &std::path::Path) -> Result<(), String> {
    if inner.loaded {
        return Ok(());
    }
    let mut tasks: Vec<Task> = match fs::read(path) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|error| format!("读取下载任务失败：{error}"))?
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(format!("读取下载任务失败：{error}")),
    };
    for task in &mut tasks {
        task.plan
            .validate()
            .map_err(|error| format!("下载任务无效：{error:#}"))?;
        if task.state == "cancelling" {
            task.state = "cancelled".into();
            task.message = "已取消，断点文件保留。".into();
        } else if matches!(task.state.as_str(), "queued" | "running" | "pausing") {
            task.state = "paused".into();
            task.message = "应用退出，等待手动继续。".into();
        }
    }
    inner.tasks = tasks;
    inner.loaded = true;
    Ok(())
}

fn save_or_report(inner: &mut Inner) {
    if let Err(error) = persist(inner) {
        inner.error = error;
    }
}

fn launch_worker(manager: Arc<Mutex<Inner>>) {
    std::thread::spawn(move || {
        loop {
            let task = {
                let Ok(mut inner) = manager.lock() else {
                    return;
                };
                let Some(index) = inner.tasks.iter().position(|task| task.state == "queued") else {
                    inner.worker = false;
                    return;
                };
                let stop = Arc::new(AtomicBool::new(false));
                inner.tasks[index].state = "running".into();
                inner.tasks[index].message = "正在准备下载…".into();
                let task = inner.tasks[index].clone();
                inner.active = Some((task.id.clone(), stop.clone()));
                save_or_report(&mut inner);
                (task, stop)
            };
            let report_manager = manager.clone();
            let id = task.0.id.clone();
            let result = network_settings(&task.0.options).and_then(|settings| {
                install::install_plan(
                    &settings,
                    &task.0.plan,
                    &|message| {
                        if let Ok(mut inner) = report_manager.lock()
                            && let Some(task) = inner.tasks.iter_mut().find(|task| task.id == id)
                        {
                            task.message = message;
                        }
                    },
                    &task.1,
                )
                .map_err(|error| format!("{error:#}"))?;
                let _guard = LIBRARY_LOCK.lock().map_err(|_| "模型库状态不可用。")?;
                let mut library =
                    hub::Library::load().map_err(|error| format!("读取模型库失败：{error:#}"))?;
                let model = task.0.plan.model();
                library
                    .hidden
                    .retain(|path| !hub::removal::same(path, &model));
                library
                    .installed
                    .retain(|plan| !hub::removal::same(&plan.model(), &model));
                library.installed.push(task.0.plan.clone());
                library
                    .save()
                    .map_err(|error| format!("模型已下载，但保存模型库失败：{error:#}"))?;
                Ok(())
            });
            let Ok(mut inner) = manager.lock() else {
                return;
            };
            if let Some(item) = inner.tasks.iter_mut().find(|item| item.id == task.0.id) {
                match result {
                    Ok(()) => {
                        item.state = "completed".into();
                        item.message = "下载完成并通过校验。".into();
                    }
                    Err(_) if task.1.load(Ordering::Relaxed) => {
                        item.state = if item.state == "cancelling" {
                            "cancelled"
                        } else {
                            "paused"
                        }
                        .into();
                        item.message = "已停止，已下载的断点文件保留。".into();
                    }
                    Err(error) => {
                        item.state = "error".into();
                        item.message = error;
                    }
                }
            }
            inner.active = None;
            save_or_report(&mut inner);
        }
    });
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalPreview {
    description: String,
    hide_only: bool,
}

fn removal(
    path: &str,
    directory: &str,
    backend: &crate::backend::Backend,
    downloads: &Downloads,
    expected: Option<&str>,
) -> Result<RemovalPreview, String> {
    let path = fs::canonicalize(path).map_err(|error| format!("无法读取模型：{error}"))?;
    let engine = if Engine::Strata.accepts(&path) {
        Engine::Strata
    } else {
        Engine::Llama
    };
    if !path.is_file() || !engine.accepts(&path) {
        return Err("请选择有效的本地主模型。".into());
    }
    let models = crate::runtime::list_models(directory.to_owned(), engine)?;
    let transition = backend.transition()?;
    let active = transition.model_path()?;
    let mut tasks = downloads.inner.lock().map_err(|_| "下载状态不可用。")?;
    load(&mut tasks)?;
    let _guard = LIBRARY_LOCK.lock().map_err(|_| "模型库状态不可用。")?;
    let mut library = hub::Library::load().map_err(|error| format!("读取模型库失败：{error:#}"))?;
    let persisted_pending = library.pending.clone();
    library.pending.extend(
        tasks
            .tasks
            .iter()
            .filter(|task| task.state != "completed")
            .map(|task| task.plan.clone()),
    );
    let settings = settings::Settings {
        model_dir: directory.to_owned(),
        ..Default::default()
    };
    let models: Vec<_> = models.into_iter().map(|model| model.path.into()).collect();
    let mut removal =
        hub::removal::Removal::preview(&library, &path, &settings, &models, active.as_deref())
            .map_err(|error| format!("{error:#}"))?;
    removal.keep_projector();
    let preview = RemovalPreview {
        description: removal.description(),
        hide_only: removal.hide_only(),
    };
    if let Some(expected) = expected {
        if preview.description != expected {
            return Err("模型文件或相关任务已变化，请重新确认。".into());
        }
        removal
            .apply(&mut library)
            .map_err(|error| format!("{error:#}"))?;
        library.pending = persisted_pending;
        library
            .save()
            .map_err(|error| format!("保存模型库失败：{error:#}"))?;
    }
    Ok(preview)
}

#[tauri::command]
pub fn preview_model_removal(
    path: String,
    directory: String,
    backend: State<'_, crate::backend::Backend>,
    downloads: State<'_, Downloads>,
) -> Result<RemovalPreview, String> {
    removal(&path, &directory, &backend, &downloads, None)
}

#[tauri::command]
pub fn remove_model(
    path: String,
    directory: String,
    expected: String,
    backend: State<'_, crate::backend::Backend>,
    downloads: State<'_, Downloads>,
) -> Result<RemovalPreview, String> {
    removal(&path, &directory, &backend, &downloads, Some(&expected))
}

fn ensure_worker(inner: &mut Inner, manager: Arc<Mutex<Inner>>) {
    if !inner.worker {
        inner.worker = true;
        launch_worker(manager);
    }
}

#[tauri::command]
pub fn download_tasks(
    engine: Engine,
    downloads: State<'_, Downloads>,
) -> Result<(Vec<Task>, String), String> {
    let mut inner = downloads.inner.lock().map_err(|_| "下载状态不可用。")?;
    load(&mut inner)?;
    Ok((
        inner
            .tasks
            .iter()
            .filter(|task| task.options.engine == engine)
            .cloned()
            .collect(),
        inner.error.clone(),
    ))
}

#[tauri::command]
pub fn enqueue_download(
    id: String,
    repo: hub::Repo,
    variant: usize,
    projector: Option<usize>,
    options: NetworkOptions,
    downloads: State<'_, Downloads>,
) -> Result<(), String> {
    if id.is_empty() || id.len() > 128 {
        return Err("下载任务标识无效。".into());
    }
    let settings = network_settings(&options)?;
    let mut files = repo.variants.get(variant).ok_or("模型版本无效。")?.clone();
    if let Some(index) = projector {
        files.push(repo.projectors.get(index).ok_or("视觉组件无效。")?.clone());
    }
    let plan = hub::Plan {
        provider: repo.provider,
        id: repo.id,
        revision: repo.revision,
        root: settings
            .general_dir()
            .map_err(|error| format!("{error:#}"))?,
        files,
    };
    plan.validate().map_err(|error| format!("{error:#}"))?;
    if !options.engine.accepts(&plan.model())
        || (options.engine == Engine::Strata && projector.is_some())
    {
        return Err("下载内容与当前引擎不匹配，请重新搜索。".into());
    }
    let mut inner = downloads.inner.lock().map_err(|_| "下载状态不可用。")?;
    load(&mut inner)?;
    if inner.tasks.iter().any(|task| {
        task.id == id
            || (task.plan.dir() == plan.dir()
                && task.plan.files[0].name == plan.files[0].name
                && !matches!(task.state.as_str(), "completed" | "cancelled"))
    }) {
        return Err("该模型已有下载任务。".into());
    }
    inner.tasks.push(Task {
        id,
        plan,
        options,
        state: "queued".into(),
        message: "等待下载。".into(),
    });
    if let Err(error) = persist(&inner) {
        inner.tasks.pop();
        return Err(error);
    }
    ensure_worker(&mut inner, downloads.inner.clone());
    Ok(())
}

#[tauri::command]
pub fn control_download(
    id: String,
    action: String,
    options: NetworkOptions,
    downloads: State<'_, Downloads>,
) -> Result<(), String> {
    let settings = network_settings(&options)?;
    drop(settings);
    let mut inner = downloads.inner.lock().map_err(|_| "下载状态不可用。")?;
    load(&mut inner)?;
    let index = inner
        .tasks
        .iter()
        .position(|task| task.id == id)
        .ok_or("下载任务不存在。")?;
    let state = inner.tasks[index].state.as_str();
    if inner.tasks[index].options.engine != options.engine {
        return Err("请切换到该下载任务所属的引擎。".into());
    }
    if action == "resume" && !options.engine.accepts(&inner.tasks[index].plan.model()) {
        return Err("旧任务不是当前引擎支持的主模型，请重新搜索并下载。".into());
    }
    match action.as_str() {
        "pause" | "cancel" if state == "running" => {
            if let Some((active, stop)) = &inner.active {
                if active == &id {
                    stop.store(true, Ordering::Relaxed);
                }
            }
            inner.tasks[index].state = if action == "pause" {
                "pausing"
            } else {
                "cancelling"
            }
            .into();
            inner.tasks[index].message = "正在停止下载…".into();
        }
        "pause" | "cancel" if state == "queued" || state == "paused" || state == "error" => {
            inner.tasks[index].state = if action == "pause" {
                "paused"
            } else {
                "cancelled"
            }
            .into();
        }
        "resume" if state == "paused" || state == "error" || state == "cancelled" => {
            inner.tasks[index].options = options;
            inner.tasks[index].state = "queued".into();
            inner.tasks[index].message = "等待下载。".into();
        }
        "remove" if matches!(state, "paused" | "error" | "cancelled" | "completed") => {
            inner.tasks.remove(index);
        }
        _ => return Err("当前任务状态不支持此操作。".into()),
    }
    persist(&inner)?;
    if action == "resume" {
        ensure_worker(&mut inner, downloads.inner.clone());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options() -> NetworkOptions {
        NetworkOptions {
            engine: Engine::Llama,
            model_proxy: String::new(),
            proxy_mode: "全部直连".into(),
            route: "自动选择".into(),
            mirrors: String::new(),
            model_directory: String::new(),
        }
    }

    #[test]
    fn rejects_invalid_network_configuration() {
        let mut options = options();
        options.route = "仅自定义".into();
        assert!(network_settings(&options).is_err());
        options.route = "自动选择".into();
        options.model_proxy = "http://user:secret@localhost:8080".into();
        assert!(network_settings(&options).is_err());
        options.model_proxy = "http://127.0.0.1:8080".into();
        assert!(network_settings(&options).is_ok());
    }

    #[test]
    fn interrupted_downloads_resume_only_after_user_action() {
        let dir = tempfile::tempdir().unwrap();
        let plan = hub::Plan {
            provider: hub::Provider::HuggingFace,
            id: "owner/repo".into(),
            revision: "a".repeat(40),
            root: dir.path().to_owned(),
            files: vec![hub::File {
                name: "model.gguf".into(),
                size: 4,
                hash: "b".repeat(64),
            }],
        };
        let task = |state: &str| Task {
            id: state.into(),
            plan: plan.clone(),
            options: options(),
            state: state.into(),
            message: String::new(),
        };
        let path = dir.path().join("tasks.json");
        fs::write(
            &path,
            serde_json::to_vec(&vec![
                task("running"),
                task("cancelling"),
                task("completed"),
            ])
            .unwrap(),
        )
        .unwrap();
        let mut inner = Inner::default();
        load_from(&mut inner, &path).unwrap();
        assert_eq!(
            inner
                .tasks
                .iter()
                .map(|task| task.state.as_str())
                .collect::<Vec<_>>(),
            vec!["paused", "cancelled", "completed"]
        );
        assert!(inner.active.is_none());
    }
}
