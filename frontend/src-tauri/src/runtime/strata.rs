use super::{JobProcess, validate_file};
use crate::engine::{PLE_Q4, PLE_Q8};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
struct Config {
    exe: String,
    cwd: PathBuf,
    args: Vec<String>,
    #[serde(flatten)]
    extra: serde_json::Map<String, Value>,
}

pub(super) struct Preset {
    config: Value,
    directory: PathBuf,
    pub model: PathBuf,
    pub ple: PathBuf,
    pub context: u32,
    bundled: bool,
}

pub(super) fn bundled_dir() -> Result<Option<PathBuf>, String> {
    Ok(crate::settings::portable_root()
        .map_err(|e| e.to_string())?
        .map(|root| root.join(r"runtime\strata"))
        .filter(|dir| dir.is_dir()))
}

fn read_preset(config: PathBuf, context: u32) -> Result<Option<Preset>, String> {
    let bytes = match fs::read(&config) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(format!(
                "无法读取 Strata 配置 {}：{error}",
                config.display()
            ));
        }
    };
    let data: Config = serde_json::from_slice(&bytes)
        .map_err(|error| format!("Strata 配置无效 {}：{error}", config.display()))?;
    if data.exe != "component:strata-q4-lite/strata-q4-lite" {
        return Ok(None);
    }
    let arg = |key: &str| {
        data.args
            .windows(2)
            .find(|pair| pair[0] == key)
            .map(|pair| pair[1].as_str())
            .ok_or_else(|| format!("Strata 配置 {} 缺少 {key}。", config.display()))
    };
    if arg("--max-ctx")? != context.to_string() {
        return Err(format!("Strata 配置 {} 上下文不匹配。", config.display()));
    }
    let model = PathBuf::from(arg("--model")?);
    let ple = PathBuf::from(arg("--ple-gguf")?);
    if !model.is_absolute() || !ple.is_absolute() || !data.cwd.is_absolute() {
        return Err("Strata 运行目录和模型文件必须使用绝对路径。".into());
    }
    let mut config = Value::Object(data.extra);
    config["args"] = json!(data.args);
    config["exe"] = json!(data.exe);
    config["cwd"] = json!(data.cwd);
    Ok(Some(Preset {
        config,
        directory: data.cwd,
        model,
        ple,
        context,
        bundled: false,
    }))
}

pub(super) fn presets() -> Result<Vec<Preset>, String> {
    let root = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("无法确定本地应用目录。")?)
        .join(r"Strata\launch");
    let mut presets = Vec::new();
    for k in [4, 8] {
        if let Some(preset) = read_preset(root.join(format!("compact-{k}k.json")), k * 1024)? {
            presets.push(preset);
        }
    }
    Ok(presets)
}

pub(super) fn vision_file(path: &str, model: &Path) -> Result<PathBuf, String> {
    let file = validate_file(path, "strata")?;
    if crate::hub::removal::same(&file, model) {
        return Err("视觉组件不能与主模型是同一文件。".into());
    }
    if file.with_added_extension("aria2").exists() {
        return Err("Strata 视觉组件尚未下载完成。".into());
    }
    Ok(file)
}

impl Preset {
    fn portable(directory: PathBuf, context: u32) -> Result<Self, String> {
        if !matches!(context, 4096 | 8192) {
            return Err("Strata 离线预设仅支持 4096 或 8192 上下文。".into());
        }
        for file in [
            "portable.py",
            r"tokenizer\tokenizer.json",
            r"components\shapes\q4_lite\engine\cuda13\strata-q4-lite.exe",
        ] {
            if !directory.join(file).is_file() {
                return Err(format!("离线包缺少 {file}，请完整解压。"));
            }
        }
        let config = json!({
            "exe": "component:strata-q4-lite/strata-q4-lite",
            "cwd": directory, "tokenizer": directory.join("tokenizer"),
            "arch": "qwen4exp_q4_lite", "model_name": "qwen4-35b-a3b-compact",
            "drafting": "off", "thinking": "off", "effort": "off",
            "gpu": 0, "gpus_asked": true, "env": {"STRATA_Q4_NO_CHUNK": "1"},
            "args": ["--model", "", "--ple-gguf", "", "--max-ctx", context.to_string(), "--kv", "int8"]
        });
        Ok(Self {
            config,
            directory,
            model: PathBuf::new(),
            ple: PathBuf::new(),
            context,
            bundled: true,
        })
    }

    fn bind(mut self, model: &Path, vision: &str) -> Result<Self, String> {
        if model.with_added_extension("aria2").exists() {
            return Err("Strata 模型尚未下载完成。".into());
        }
        if self.bundled || !self.model.canonicalize().is_ok_and(|p| p == model) {
            self.ple = [PLE_Q4, PLE_Q8]
                .into_iter()
                .map(|name| model.with_file_name(name))
                .find(|path| path.is_file())
                .ok_or("模型同目录缺少 Qwen4 PLE-Q4 或 PLE-Q8_0 组件。")?;
        }
        if self.ple.with_added_extension("aria2").exists() {
            return Err("Strata PLE 组件尚未下载完成。".into());
        }
        validate_file(&self.ple.to_string_lossy(), "gguf")
            .map_err(|e| format!("Strata PLE 组件不可用：{e}"))?;
        self.model = model.to_owned();
        let args = self.config["args"]
            .as_array_mut()
            .ok_or("Strata 参数无效。")?;
        for (flag, path) in [("--model", &self.model), ("--ple-gguf", &self.ple)] {
            let index = args
                .iter()
                .position(|item| item == flag)
                .ok_or("Strata 配置缺少权重参数。")?;
            let value = args.get_mut(index + 1).ok_or("Strata 权重参数缺少路径。")?;
            *value = json!(path);
        }
        if !vision.trim().is_empty() {
            let file = vision_file(vision, model)?;
            if let Some(index) = args.iter().position(|arg| arg == "--vision") {
                let value = args
                    .get_mut(index + 1)
                    .filter(|arg| arg.as_str().is_some_and(|s| !s.starts_with("--")))
                    .ok_or("Strata 预设的 --vision 缺少文件路径。")?;
                *value = json!(file);
            } else {
                args.extend([json!("--vision"), json!(file)]);
            }
        }
        let has_vision = args.iter().any(|arg| arg == "--vision");
        if !vision.trim().is_empty() {
            self.config["ui_vision_enabled"] = json!(true);
        }
        self.config["args_derived"] = self.config["args"].clone();
        // Strata Control uses the preset's model_name to route --vision for renamed weights.
        if !self.bundled && (!has_vision || !self.config["model_name"].is_string()) {
            self.config["model_name"] = json!(
                model
                    .file_stem()
                    .ok_or("模型名称无效。")?
                    .to_string_lossy()
                    .to_ascii_lowercase()
            );
        }
        Ok(self)
    }

    pub fn select(model: &Path, context: u32, vision: &str) -> Result<Self, String> {
        let preset = match bundled_dir()? {
            Some(dir) => Self::portable(dir, context)?,
            None => presets()?
                .into_iter()
                .find(|p| p.context == context)
                .ok_or(
                    "未找到 Strata 运行环境预设，请检查本机 compact-4k.json 或 compact-8k.json。",
                )?,
        }
        .bind(model, vision)?;
        if !preset.directory.join(r"python\python.exe").is_file()
            || !preset.directory.join(r"serve\server.py").is_file()
        {
            return Err(format!(
                "Strata 运行环境不完整：{}",
                preset.directory.display()
            ));
        }
        Ok(preset)
    }

    pub fn reserve_image_memory(&mut self) -> Result<(), String> {
        let (total, _) = crate::hub::memory().map_err(|e| format!("读取内存失败：{e}"))?;
        let args = self.config["args"]
            .as_array_mut()
            .ok_or("Strata 预设缺少参数。")?;
        // Leave the PLE table on disk rather than locking another 10.7 GiB on small hosts.
        if total <= 32 << 30
            && !args
                .iter()
                .any(|v| v == "--ram-reserve-mib" || v == "--ram-budget-mib" || v == "--ple-io")
        {
            args.extend([json!("--ram-reserve-mib"), json!((total >> 21).to_string())]);
            self.config["args_derived"] = self.config["args"].clone();
        }
        Ok(())
    }

    pub fn spawn(mut self, port: u16) -> Result<(JobProcess, File, tempfile::TempPath), String> {
        self.config["host"] = json!("127.0.0.1");
        self.config["port"] = json!(port);
        self.config["open_browser"] = json!(false);
        let file = tempfile::Builder::new()
            .suffix(".json")
            .tempfile()
            .map_err(|e| format!("创建 Strata 启动配置失败：{e}"))?;
        serde_json::to_writer(&file, &self.config)
            .map_err(|e| format!("写入 Strata 启动配置失败：{e}"))?;
        let config = file.into_temp_path();
        let entry = if self.bundled {
            "-I -B portable.py"
        } else {
            "-m serve.server"
        };
        let args = format!(
            "-u {entry} --engine strata --config \"{}\" --port {port} --host 127.0.0.1 --offline --no-fit-max-tokens",
            config.display()
        );
        let (job, output) = JobProcess::spawn(
            &self.directory.join(r"python\python.exe"),
            &args,
            &self.directory,
        )?;
        Ok((job, output, config))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_preset_uses_current_package_and_selected_weights() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("offline copy");
        let engine = root.join(r"components\shapes\q4_lite\engine\cuda13");
        fs::create_dir_all(&engine).unwrap();
        fs::create_dir(root.join("tokenizer")).unwrap();
        fs::write(root.join("portable.py"), []).unwrap();
        fs::write(engine.join("strata-q4-lite.exe"), []).unwrap();
        assert!(Preset::portable(root.clone(), 4096).is_err());
        fs::write(root.join(r"tokenizer\tokenizer.json"), []).unwrap();
        let weights = dir.path().join("my model.strata");
        fs::write(&weights, b"STRATA\0").unwrap();
        fs::write(dir.path().join(PLE_Q4), b"GGUF").unwrap();
        for context in [4096, 8192] {
            let preset = Preset::portable(root.clone(), context)
                .unwrap()
                .bind(&weights, "")
                .unwrap();
            assert_eq!(preset.config["cwd"], json!(root));
            assert_eq!(preset.config["tokenizer"], json!(root.join("tokenizer")));
            assert_eq!(preset.config["args"][1], json!(weights));
            assert_eq!(preset.config["args"][3], json!(dir.path().join(PLE_Q4)));
            assert_eq!(preset.config["args"][5], context.to_string());
        }
    }

    #[test]
    fn reads_compact_pair_and_requires_matching_context() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("compact-8k.json");
        let model = dir.path().join("Qwen4 Compact.strata");
        let ple = dir.path().join("PLE-Q4.gguf");
        let data = serde_json::json!({
            "exe": "component:strata-q4-lite/strata-q4-lite", "cwd": dir.path(),
            "model_name": "preset-name",
            "args": ["--model", model, "--ple-gguf", ple, "--max-ctx", "8192"]
        });
        fs::write(&config, data.to_string()).unwrap();
        let preset = read_preset(config.clone(), 8192).unwrap().unwrap();
        assert_eq!(preset.model, model);
        assert_eq!(preset.ple, ple);
        let downloaded = dir.path().join("custom-v3.STRATA");
        fs::write(&downloaded, b"custom format").unwrap();
        let downloaded = validate_file(&downloaded.to_string_lossy(), "strata").unwrap();
        let sidecar = downloaded.with_file_name(PLE_Q4);
        fs::write(&sidecar, b"GGUF").unwrap();
        let bound = preset.bind(&downloaded, "").unwrap();
        assert_eq!(bound.config["args"][1], json!(downloaded));
        assert_eq!(bound.config["args"][3], json!(sidecar));
        assert_eq!(bound.config["args_derived"], bound.config["args"]);
        let vision = downloaded.with_file_name("picture.strata");
        fs::write(&vision, b"STRATA\0").unwrap();
        let bound = read_preset(config.clone(), 8192)
            .unwrap()
            .unwrap()
            .bind(&downloaded, &vision.to_string_lossy())
            .unwrap();
        assert_eq!(bound.config["model_name"], "preset-name");
        assert_eq!(bound.config["args"][6], "--vision");
        assert_eq!(bound.config["args"][7], json!(vision));
        assert_eq!(bound.config["args_derived"], bound.config["args"]);
        assert!(vision_file(&downloaded.to_string_lossy(), &downloaded).is_err());
        assert_eq!(fs::read_to_string(&config).unwrap(), data.to_string());
        assert!(read_preset(config, 4096).is_err());
    }
}
