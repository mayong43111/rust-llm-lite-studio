use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

pub fn base() -> Result<PathBuf> {
    Ok(PathBuf::from(env::var("LOCALAPPDATA")?).join(r"Programs\LiteAssistant"))
}

pub fn portable_root() -> Result<Option<PathBuf>> {
    let exe = env::current_exe()?;
    let root = exe.parent().context("无法确定应用目录")?;
    Ok(root
        .join(r"runtime\portable.flag")
        .try_exists()?
        .then(|| root.to_owned()))
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Model {
    #[default]
    Qwen3,
    Qwen35,
    Qwen3VL,
}

pub struct Weight {
    pub label: &'static str,
    pub file: &'static str,
    pub repo: &'static str,
    pub revision: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

impl Model {
    pub fn projector(self) -> Option<&'static Weight> {
        match self {
            Self::Qwen3 => None,
            Self::Qwen35 => Some(&Weight {
                label: "Qwen3.5 9B 视觉组件",
                file: "mmproj-F16.gguf",
                repo: "unsloth/Qwen3.5-9B-GGUF",
                revision: "3885219b6810b007914f3a7950a8d1b469d598a5",
                size: 918_166_080,
                sha256: "f70dc3509053962b0d0d3ee8a7eacebf5d60aa560cad78254ae8698516ae029f",
            }),
            Self::Qwen3VL => Some(&Weight {
                label: "Qwen3-VL 8B 视觉组件",
                file: "mmproj-Qwen3VL-8B-Instruct-Q8_0.gguf",
                repo: "Qwen/Qwen3-VL-8B-Instruct-GGUF",
                revision: "f982a07559d4a2f6c8744d840bf6fccab30eea96",
                size: 752_289_728,
                sha256: "c6ba85508d82f42590e6eb77d5340369ab6fecf107a7561d809523d8aa5f3bfd",
            }),
        }
    }
    pub const ALL: [Self; 3] = [Self::Qwen3, Self::Qwen35, Self::Qwen3VL];
    pub fn weight(self) -> &'static Weight {
        match self {
            Self::Qwen3 => &Weight {
                label: "Qwen3 8B · Q4_0",
                file: "Qwen3-8B-q4_0.gguf",
                repo: "Mungert/Qwen3-8B-GGUF",
                revision: "4efb09e6cf66d8529674c1112363121b90ab7d1e",
                size: 4_614_305_248,
                sha256: "a6bc75d3adf4fc9b0b2b4810bbc2f523dbe961a0d92d3d4c5344242e7757cb1b",
            },
            Self::Qwen35 => &Weight {
                label: "Qwen3.5 9B · Q4_0",
                file: "Qwen3.5-9B-Q4_0.gguf",
                repo: "unsloth/Qwen3.5-9B-GGUF",
                revision: "3885219b6810b007914f3a7950a8d1b469d598a5",
                size: 5_379_417_312,
                sha256: "17670346b4260ddcb0173965145155885024f3c9a4a24389a3370751edbcde24",
            },
            Self::Qwen3VL => &Weight {
                label: "Qwen3-VL 8B Instruct · Q4_K_M",
                file: "Qwen3VL-8B-Instruct-Q4_K_M.gguf",
                repo: "Qwen/Qwen3-VL-8B-Instruct-GGUF",
                revision: "f982a07559d4a2f6c8744d840bf6fccab30eea96",
                size: 5_027_784_800,
                sha256: "67d1659bfe71b89d50b45a4ad1a9e5b997e5bb16ce5da66a6a6167abd569e9e2",
            },
        }
    }
    pub fn description(self) -> String {
        format!(
            "{}  ·  {:.2} GB",
            self.weight().label,
            self.weight().size as f64 / 1e9
        )
    }
}

fn lmstudio_models() -> Result<PathBuf> {
    Ok(PathBuf::from(env::var("USERPROFILE")?).join(r".lmstudio\models"))
}

fn is_weight(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gguf"))
        && path.file_name().is_some_and(|name| {
            !name
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("mmproj")
                && crate::hub::shard(&name.to_string_lossy()).is_none_or(|(_, i, _)| i == 1)
        })
}

fn scan_models(dir: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    use std::os::windows::fs::MetadataExt;
    if !dir.try_exists()? {
        return Ok(());
    }
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in
            fs::read_dir(&dir).with_context(|| format!("无法读取模型目录 {}", dir.display()))?
        {
            let entry = entry?;
            let kind = entry.file_type()?;
            let path = entry.path();
            if kind.is_dir() {
                // A Windows junction may lead outside the model library or back to an ancestor.
                if entry.metadata()?.file_attributes()
                    & winapi::um::winnt::FILE_ATTRIBUTE_REPARSE_POINT
                    == 0
                {
                    pending.push(path);
                }
            } else if kind.is_file()
                && is_weight(&path)
                && !path.with_extension("gguf.aria2").try_exists()?
            {
                paths.push(path);
            }
        }
    }
    Ok(())
}

pub fn local_models(saved: &Settings, current: Option<&str>) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    let mut roots = vec![
        base()?.join("models"),
        lmstudio_models()?,
        saved.general_dir()?,
    ];
    for id in saved.model_dirs.keys() {
        roots.push(saved.download_dir(*id)?);
    }
    roots.sort();
    roots.dedup();
    for root in roots {
        scan_models(&root, &mut paths)?;
    }
    let library = crate::hub::Library::load()?;
    paths.extend(
        library
            .profiles
            .keys()
            .filter(|p| is_weight(p) && p.is_file() && !p.with_extension("gguf.aria2").exists())
            .cloned(),
    );
    paths.extend(
        library
            .installed
            .iter()
            .map(crate::hub::Plan::model)
            .filter(|p| p.is_file() && !p.with_extension("gguf.aria2").exists()),
    );
    for name in current.into_iter().chain([saved.model_path.as_str()]) {
        let path = Path::new(name);
        if is_weight(path) && path.is_file() && !path.with_extension("gguf.aria2").try_exists()? {
            paths.push(PathBuf::from(name));
        }
    }
    paths.sort_by_cached_key(|p| p.to_string_lossy().to_lowercase());
    paths.retain(|p| !library.hidden(p));
    paths.dedup_by(|a, b| a.as_os_str().eq_ignore_ascii_case(b.as_os_str()));
    paths.sort_by_cached_key(|p| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
    });
    Ok(paths)
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
pub enum Backend {
    #[cfg(target_arch = "aarch64")]
    #[default]
    OpenCL,
    #[cfg_attr(target_arch = "x86_64", default)]
    Cpu,
    #[cfg(target_arch = "x86_64")]
    Vulkan,
}

impl Backend {
    pub fn device(self) -> &'static str {
        match self {
            Self::Cpu => "none",
            #[cfg(target_arch = "aarch64")]
            Self::OpenCL => "GPUOpenCL",
            #[cfg(target_arch = "x86_64")]
            Self::Vulkan => "Vulkan0",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    #[serde(default)]
    pub engine: crate::engine::Engine,
    #[serde(default)]
    pub network: crate::hub::Network,
    #[serde(default)]
    pub backend: Backend,
    #[serde(default)]
    pub model_path: String,
    #[serde(default)]
    pub model_dir: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub model_dirs: BTreeMap<Model, String>,
    #[serde(default)]
    pub model_id: Model,
    #[serde(default)]
    pub download_proxy: String,
    pub temperature: f32,
    pub top_p: f32,
    pub max_tokens: u32,
    pub context: u32,
    pub threads: u32,
    pub gpu_layers: u32,
    pub proxy: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            engine: Default::default(),
            network: Default::default(),
            backend: Backend::default(),
            model_path: String::new(),
            model_dir: String::new(),
            model_dirs: BTreeMap::new(),
            model_id: Model::default(),
            download_proxy: String::new(),
            temperature: 0.,
            top_p: 0.95,
            max_tokens: 512,
            context: 16384,
            threads: 6,
            gpu_layers: 99,
            proxy: String::new(),
        }
    }
}

impl Settings {
    pub fn trim_fields(&mut self) {
        self.proxy = self.proxy.trim().to_owned();
        self.model_path = self.model_path.trim().trim_matches('"').to_owned();
        self.model_dir = self.model_dir.trim().trim_matches('"').to_owned();
        self.model_dirs.retain(|_, dir| {
            *dir = dir.trim().trim_matches('"').to_owned();
            !dir.is_empty()
        });
        self.download_proxy = self.download_proxy.trim().to_owned();
    }
    pub(crate) fn path() -> Result<PathBuf> {
        let name = if cfg!(target_arch = "x86_64") {
            "settings-x64.json"
        } else {
            "settings.json"
        };
        Ok(base()?.join("Rust").join(name))
    }

    fn checked_dir(value: &str) -> Result<PathBuf> {
        let dir = PathBuf::from(value.trim().trim_matches('"'));
        ensure!(
            dir.is_absolute() && (!dir.try_exists()? || dir.is_dir()),
            "请指定有效的模型下载目录（绝对路径）"
        );
        Ok(dir)
    }
    pub fn general_dir(&self) -> Result<PathBuf> {
        if self.model_dir.trim().is_empty() {
            match portable_root()? {
                Some(root) => Ok(root.join("models")),
                None => Ok(base()?.join("models")),
            }
        } else {
            Self::checked_dir(&self.model_dir)
        }
    }
    pub fn download_dir(&self, id: Model) -> Result<PathBuf> {
        match self.model_dirs.get(&id) {
            Some(dir) if !dir.trim().is_empty() => Self::checked_dir(dir),
            _ => self.general_dir(),
        }
    }

    pub fn preset_path(&self, id: Model) -> Result<PathBuf> {
        self.resolve_preset(id, None)
    }

    pub fn resolve_preset(&self, id: Model, library: Option<&[PathBuf]>) -> Result<PathBuf> {
        let file = id.weight().file;
        let dir = self.download_dir(id)?;
        let managed = dir.join(file);
        if managed.is_file() && !managed.with_extension("gguf.aria2").try_exists()? {
            return Ok(managed);
        }
        let mut scanned = Vec::new();
        let paths = if let Some(paths) = library {
            paths
        } else {
            scan_models(&dir, &mut scanned)?;
            scanned.sort_by_cached_key(|p| p.to_string_lossy().to_lowercase());
            &scanned
        };
        if let Some(path) = paths.iter().find(|p| {
            p.starts_with(&dir)
                && p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(file))
                && !crate::hub::managed_path(p)
        }) {
            return Ok(path.clone());
        }
        if self.model_dirs.contains_key(&id) || !self.model_dir.trim().is_empty() {
            return Ok(managed);
        }
        let existing = match id {
            Model::Qwen3 => lmstudio_models()?.join(r"Mungert\Qwen3-8B-GGUF"),
            Model::Qwen35 => base()?.join(r"models\Qwen3.5-9B"),
            Model::Qwen3VL => base()?.join(r"models\Qwen3-VL-8B"),
        }
        .join(file);
        Ok(
            if existing.is_file() && !existing.with_extension("gguf.aria2").try_exists()? {
                existing
            } else {
                managed
            },
        )
    }

    pub fn model(&self) -> Result<PathBuf> {
        if !self.model_path.is_empty() {
            return Ok(PathBuf::from(&self.model_path));
        }
        self.preset_path(self.model_id)
    }

    pub fn vision_component(&self) -> Result<Option<(PathBuf, &'static Weight)>> {
        let model = self.model()?;
        let Some(id) = Model::ALL.into_iter().find(|m| {
            model
                .file_name()
                .is_some_and(|f| f.eq_ignore_ascii_case(m.weight().file))
        }) else {
            return Ok(None);
        };
        let Some(weight) = id.projector() else {
            return Ok(None);
        };
        let adjacent = model.with_file_name(weight.file);
        let cached = base()?
            .join("models")
            .join(match id {
                Model::Qwen35 => "Qwen3.5-9B",
                Model::Qwen3VL => "Qwen3-VL-8B",
                Model::Qwen3 => unreachable!(),
            })
            .join(weight.file);
        for path in [&adjacent, &cached] {
            if path.is_file() && !path.with_extension("gguf.aria2").try_exists()? {
                return Ok(Some((path.clone(), weight)));
            }
        }
        let dir = self
            .download_dir(id)?
            .join("vision")
            .join(id.weight().file.trim_end_matches(".gguf"));
        Ok(Some((dir.join(weight.file), weight)))
    }

    pub fn check_model(&self) -> Result<PathBuf> {
        use std::io::Read;
        let path = self.model()?;
        ensure!(
            path.is_absolute() && is_weight(&path),
            "请填写 GGUF 文件的完整绝对路径"
        );
        ensure!(
            !path.with_extension("gguf.aria2").try_exists()?,
            "该模型尚未下载完成"
        );
        let mut file =
            fs::File::open(&path).with_context(|| format!("无法打开模型：{}", path.display()))?;
        let mut magic = [0; 4];
        file.read_exact(&mut magic).context("GGUF 文件不完整")?;
        ensure!(
            magic == *b"GGUF",
            "不是有效的 GGUF 文件：{}",
            path.display()
        );
        if self.model_path.is_empty() {
            ensure!(
                file.metadata()?.len() == self.model_id.weight().size,
                "模型文件大小不正确，请移走损坏文件后重试"
            );
        }
        Ok(path)
    }

    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            (0.0..=2.).contains(&self.temperature) && (0.01..=1.).contains(&self.top_p),
            "温度或 Top P 超出范围"
        );
        ensure!(
            (64..=65536).contains(&self.max_tokens)
                && (4096..=1048576).contains(&self.context)
                && self.max_tokens < self.context,
            "回复上限必须小于上下文长度"
        );
        ensure!(
            (1..=Self::thread_limit()).contains(&self.threads) && self.gpu_layers <= 999,
            "线程数或 GPU 层数超出范围"
        );
        self.network.validate()?;
        Self::validate_proxy(&self.download_proxy).context("下载代理无效")?;
        Self::validate_proxy(&self.proxy)
    }
    pub fn thread_limit() -> u32 {
        std::thread::available_parallelism().map_or(12, |n| n.get().max(12) as u32)
    }
    pub fn validate_directories(&self) -> Result<()> {
        self.general_dir()?;
        for id in self.model_dirs.keys() {
            self.download_dir(*id)
                .with_context(|| format!("{} 的目录无效", id.weight().label))?;
        }
        Ok(())
    }
    fn validate_proxy(proxy: &str) -> Result<()> {
        if proxy.trim().is_empty() {
            return Ok(());
        }
        let url = reqwest::Url::parse(proxy.trim()).context("代理地址格式错误")?;
        ensure!(
            matches!(url.scheme(), "http" | "https")
                && url.has_host()
                && url.username().is_empty()
                && url.password().is_none()
                && url.path() == "/"
                && url.query().is_none()
                && url.fragment().is_none()
                && url.port() != Some(0),
            "请输入不带凭据或路径的 HTTP(S) 代理地址"
        );
        Ok(())
    }

    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        let mut settings: Self = match fs::read(&path) {
            Ok(raw) => serde_json::from_slice(&raw)
                .with_context(|| format!("无法解析 {}", path.display()))?,
            Err(e) if e.kind() == ErrorKind::NotFound => Self::default(),
            Err(e) => return Err(e.into()),
        };
        let mut args = env::args().skip(1);
        match args.next().as_deref() {
            None => {}
            Some("--proxy") if args.len() == 1 => {
                settings.proxy = args.next().context("缺少代理地址")?
            }
            _ => bail!("用法：qwen-lite.exe [--proxy <HTTP(S) 代理地址>]"),
        }
        settings.trim_fields();
        settings
            .validate()
            .with_context(|| format!("配置无效：{}", path.display()))?;
        Ok(settings)
    }

    pub fn save(&self) -> Result<()> {
        self.validate()?;
        self.validate_directories()?;
        if !self.model_path.is_empty() {
            self.check_model()?;
        }
        save_json(Self::path()?, self)
    }
}

pub(crate) fn save_json(path: PathBuf, value: &impl Serialize) -> Result<()> {
    fs::create_dir_all(path.parent().context("配置目录无效")?)?;
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, serde_json::to_vec_pretty(value)?)?;
    fs::rename(temp, &path).with_context(|| format!("无法保存 {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_first_shard_is_selectable_and_catalog_does_not_replace_presets() -> Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root
            .path()
            .join(r"Hugging Face\org\model")
            .join("a".repeat(40));
        fs::create_dir_all(&dir)?;
        for name in [
            "large-00001-of-00002.gguf",
            "large-00002-of-00002.GGUF",
            Model::Qwen35.weight().file,
        ] {
            fs::write(dir.join(name), b"GGUF")?;
        }
        let mut paths = vec![];
        scan_models(root.path(), &mut paths)?;
        assert_eq!(paths.len(), 2);
        let s = Settings {
            model_dir: root.path().display().to_string(),
            context: 131072,
            max_tokens: 16384,
            gpu_layers: 180,
            ..Default::default()
        };
        s.validate()?;
        assert_eq!(
            s.resolve_preset(Model::Qwen35, Some(&paths))?,
            root.path().join(Model::Qwen35.weight().file)
        );
        Ok(())
    }
    #[test]
    fn independent_model_directories_inherit_and_scan_recursively() -> Result<()> {
        let root = tempfile::tempdir()?;
        let common = root.path().join("通用");
        let nested = common.join(r"vendor\family\model\weights");
        let separate = root.path().join("9B custom");
        fs::create_dir_all(&nested)?;
        fs::create_dir_all(&separate)?;
        let other = nested.join("other.gguf");
        let inherited = nested.join(Model::Qwen35.weight().file);
        fs::write(&inherited, b"GGUF")?;
        let weight = separate.join(Model::Qwen35.weight().file);
        fs::write(&other, b"GGUF")?;
        fs::write(&weight, b"GGUF")?;
        let mut s = Settings {
            model_dir: common.display().to_string(),
            ..Settings::default()
        };
        s.model_dirs
            .insert(Model::Qwen35, separate.display().to_string());
        let mut s: Settings = serde_json::from_slice(&serde_json::to_vec(&s)?)?;
        assert_eq!(s.preset_path(Model::Qwen35)?, weight);
        assert_eq!(
            s.preset_path(Model::Qwen3)?,
            common.join(Model::Qwen3.weight().file)
        );
        let found = local_models(&s, weight.to_str())?;
        assert!(found.contains(&other));
        assert_eq!(found.iter().filter(|path| **path == weight).count(), 1);
        s.model_dirs.insert(Model::Qwen35, "relative".into());
        assert!(s.validate_directories().is_err());
        s.model_dirs.insert(Model::Qwen35, "  ".into());
        s.trim_fields();
        assert_eq!(s.download_dir(Model::Qwen35)?, common);
        assert_eq!(s.preset_path(Model::Qwen35)?, inherited);
        assert_eq!(s.resolve_preset(Model::Qwen35, Some(&found))?, inherited);
        Ok(())
    }
    #[test]
    fn custom_weight_selects_only_its_matching_vision_component() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut settings = Settings {
            model_path: dir
                .path()
                .join(Model::Qwen35.weight().file)
                .display()
                .to_string(),
            ..Settings::default()
        };
        let projector = dir.path().join("mmproj-F16.gguf");
        fs::write(&projector, b"GGUF")?;
        let (path, meta) = settings.vision_component()?.unwrap();
        assert_eq!(path, projector);
        assert_eq!(meta.repo, Model::Qwen35.weight().repo);
        fs::write(projector.with_extension("gguf.aria2"), b"incomplete")?;
        assert_ne!(settings.vision_component()?.unwrap().0, projector);
        settings.model_path = dir.path().join("other.gguf").display().to_string();
        settings.model_id = Model::Qwen35;
        assert!(settings.vision_component()?.is_none());
        Ok(())
    }
    #[test]
    fn catalog_uses_selected_folder_and_custom_file_has_priority() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut s: Settings = serde_json::from_str(
            r#"{"temperature":0,"top_p":0.95,"max_tokens":512,"context":16384,"threads":6,"gpu_layers":99,"proxy":""}"#,
        )?;
        assert_eq!(s.model_id, Model::Qwen3);
        s.model_dir = dir.path().join("模型 files").display().to_string();
        for id in Model::ALL {
            s.model_id = id;
            let loaded: Settings = serde_json::from_value(serde_json::to_value(&s)?)?;
            assert_eq!(
                loaded.model()?,
                dir.path().join("模型 files").join(id.weight().file)
            );
        }
        s.model_dir = "relative".into();
        assert!(s.model().is_err());
        let custom = dir.path().join("custom.gguf");
        s.model_path = custom.display().to_string();
        assert_eq!(s.model()?, custom);
        Ok(())
    }
    #[test]
    fn discover_nested_models_without_projectors_or_partial_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let nested = dir.path().join(r"vendor\model");
        fs::create_dir_all(&nested)?;
        for name in [
            "model.gguf",
            "mmproj-F16.gguf",
            "partial.gguf",
            "partial.gguf.aria2",
            "download.part",
        ] {
            fs::write(nested.join(name), b"GGUF")?;
        }
        let mut paths = vec![];
        scan_models(dir.path(), &mut paths)?;
        assert_eq!(paths, [nested.join("model.gguf")]);
        for name in ["mmproj-F16.gguf", "partial.gguf"] {
            let s = Settings {
                model_path: nested.join(name).display().to_string(),
                ..Settings::default()
            };
            assert!(s.check_model().is_err());
        }
        Ok(())
    }
    #[test]
    fn explicit_model_never_falls_back() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("我的 模型.gguf");
        let mut settings = Settings {
            model_path: format!(" \"{}\" ", path.display()),
            ..Settings::default()
        };
        settings.trim_fields();
        assert!(settings.check_model().is_err());
        fs::write(&path, b"html")?;
        assert!(settings.check_model().is_err());
        fs::write(&path, b"GGUFheader")?;
        assert_eq!(settings.check_model()?, path);
        Ok(())
    }
    #[test]
    fn reject_invalid_settings_before_saving() {
        let mut s = Settings::default();
        assert!(s.validate().is_ok());
        s.proxy = "   ".into();
        assert!(s.validate().is_ok());
        for proxy in [
            "http://name@localhost:80",
            "http://localhost/path",
            "ftp://example.org",
            "http://localhost:0",
        ] {
            s.proxy = proxy.into();
            assert!(s.validate().is_err());
        }
        let invalid = Settings {
            max_tokens: 4096,
            context: 4096,
            ..Settings::default()
        };
        assert!(invalid.validate().is_err());
    }
}
