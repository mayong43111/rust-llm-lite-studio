use super::{JobProcess, validate_file};
use crate::engine::{Engine, PLE_Q4, PLE_Q8};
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

impl Preset {
    fn bind(mut self, model: &Path) -> Result<Self, String> {
        if !Engine::Strata.accepts(model) || model.with_added_extension("aria2").exists() {
            return Err("不支持此 Strata 模型版本或下载尚未完成。".into());
        }
        if !self.model.canonicalize().is_ok_and(|p| p == model) {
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
        self.config["args_derived"] = self.config["args"].clone();
        self.config["model_name"] = json!(
            model
                .file_stem()
                .ok_or("模型名称无效。")?
                .to_string_lossy()
                .to_ascii_lowercase()
        );
        Ok(self)
    }

    pub fn select(model: &Path, context: u32) -> Result<Self, String> {
        let preset = presets()?
            .into_iter()
            .find(|p| p.context == context)
            .ok_or("未找到 Strata 运行环境预设，请检查本机 compact-4k.json 或 compact-8k.json。")?
            .bind(model)?;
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
        let args = format!(
            "-u -m serve.server --engine strata --config \"{}\" --port {port} --host 127.0.0.1 --offline --no-fit-max-tokens",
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
    fn reads_compact_pair_and_requires_matching_context() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("compact-8k.json");
        let model = dir.path().join("Qwen4 Compact.strata");
        let ple = dir.path().join("PLE-Q4.gguf");
        let data = serde_json::json!({
            "exe": "component:strata-q4-lite/strata-q4-lite", "cwd": dir.path(),
            "args": ["--model", model, "--ple-gguf", ple, "--max-ctx", "8192"]
        });
        fs::write(&config, data.to_string()).unwrap();
        let preset = read_preset(config.clone(), 8192).unwrap().unwrap();
        assert_eq!(preset.model, model);
        assert_eq!(preset.ple, ple);
        let downloaded = dir.path().join("Qwen4-35B-A3B-Balanced.strata");
        fs::write(&downloaded, b"STRATA\0").unwrap();
        let sidecar = dir.path().join(PLE_Q4);
        fs::write(&sidecar, b"GGUF").unwrap();
        let bound = preset.bind(&downloaded).unwrap();
        assert_eq!(bound.config["args"][1], json!(downloaded));
        assert_eq!(bound.config["args"][3], json!(sidecar));
        assert_eq!(bound.config["args_derived"], bound.config["args"]);
        let abliterated = dir.path().join("Qwen4-35B-A3B-Compact-abliterated.strata");
        fs::write(&abliterated, b"STRATA\0").unwrap();
        let bound = read_preset(config.clone(), 8192)
            .unwrap()
            .unwrap()
            .bind(&abliterated)
            .unwrap();
        assert_eq!(bound.config["args"][1], json!(abliterated));
        assert_eq!(bound.config["args"][3], json!(sidecar));
        assert_eq!(fs::read_to_string(&config).unwrap(), data.to_string());
        assert!(read_preset(config, 4096).is_err());
    }
}
