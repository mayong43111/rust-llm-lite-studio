use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{env, fs, io::ErrorKind, path::PathBuf};

#[cfg(target_arch = "aarch64")]
pub const ENGINE: &str = r"llama-b13559-opencl\llama-server.exe";
#[cfg(target_arch = "x86_64")]
pub const ENGINE: &str = r"llama-x64\llama-server.exe";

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
    pub backend: Backend,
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
            backend: Backend::default(),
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
    pub(crate) fn path() -> Result<PathBuf> {
        let name = if cfg!(target_arch = "x86_64") {
            "settings-x64.json"
        } else {
            "settings.json"
        };
        Ok(PathBuf::from(env::var("LOCALAPPDATA")?)
            .join(r"Programs\Qwen3-OpenCL\Rust")
            .join(name))
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            (0.0..=2.).contains(&self.temperature) && (0.01..=1.).contains(&self.top_p),
            "温度或 Top P 超出范围"
        );
        ensure!(
            (64..=4096).contains(&self.max_tokens)
                && (4096..=32768).contains(&self.context)
                && self.max_tokens < self.context,
            "回复上限必须小于上下文长度"
        );
        ensure!(
            (1..=12).contains(&self.threads) && self.gpu_layers <= 99,
            "线程数或 GPU 层数超出范围"
        );
        if self.proxy.trim().is_empty() {
            return Ok(());
        }
        let url = reqwest::Url::parse(self.proxy.trim()).context("代理地址格式错误")?;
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
            _ => bail!("用法：qwen-lite.exe [--proxy http://127.0.0.1:20800]"),
        }
        settings.proxy = settings.proxy.trim().to_owned();
        settings
            .validate()
            .with_context(|| format!("配置无效：{}", path.display()))?;
        Ok(settings)
    }

    pub fn save(&self) -> Result<()> {
        self.validate()?;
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
