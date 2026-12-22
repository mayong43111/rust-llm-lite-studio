use std::{
    env,
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom},
    os::windows::fs::OpenOptionsExt,
    path::PathBuf,
};

const LIMIT: u64 = 64 * 1024;

fn log_path() -> io::Result<PathBuf> {
    let base =
        env::var_os("LOCALAPPDATA").ok_or_else(|| io::Error::other("找不到 LOCALAPPDATA"))?;
    Ok(PathBuf::from(base).join(r"Programs\Qwen3-OpenCL\llama-console.log"))
}

pub fn create_log() -> io::Result<File> {
    // The shared model outlives the UI. Windows removes the file after the last handle closes.
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(winapi::um::winbase::FILE_FLAG_DELETE_ON_CLOSE)
        .open(log_path()?)
}

fn tail(mut input: impl Read + Seek, size: u64) -> io::Result<String> {
    let start = size.saturating_sub(LIMIT);
    input.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::new();
    input.take(LIMIT).read_to_end(&mut buf)?;
    let offset = if start > 0 {
        buf.iter().position(|&b| b == b'\n').map_or(0, |i| i + 1)
    } else {
        0
    };
    Ok(String::from_utf8_lossy(&buf[offset..]).replace("\r\n", "\n"))
}

pub fn generation_rate(log: &str) -> Option<f32> {
    log.lines().rev().find_map(|line| {
        let (prefix, timing) = line.split_once("eval time =")?;
        if prefix.trim_end().ends_with("prompt") {
            return None;
        }
        let (values, _) = timing.split_once(" tokens per second")?;
        values.split_whitespace().next_back()?.parse().ok()
    })
}

pub fn log_color(line: &str) -> Option<u32> {
    match line.split_whitespace().nth(1) {
        Some("E" | "F") => Some(0xff998c),
        Some("W") => Some(0xffcc6f),
        _ if line.contains("error") || line.contains("failed") => Some(0xff998c),
        _ if line.contains("eval time") || line.contains("tokens per second") => Some(0x69e6c0),
        _ => None,
    }
}

#[derive(Default)]
pub struct Console {
    signature: Option<(u64, std::time::SystemTime)>,
    pub text: String,
    pub error: Option<String>,
    pub paused: bool,
}

impl Console {
    fn read(&mut self) -> io::Result<()> {
        let file = File::open(log_path()?)?;
        let meta = file.metadata()?;
        let signature = (meta.len(), meta.created()?);
        if self.signature != Some(signature) {
            self.text = tail(file, meta.len())?;
            self.signature = Some(signature);
        }
        Ok(())
    }
    pub fn refresh(&mut self) -> bool {
        let old = self.signature;
        let error = self.read().err().map(|e| {
            self.signature = None;
            self.text.clear();
            if e.kind() == io::ErrorKind::NotFound {
                "尚未接入日志。模型可能正在启动、已退出，或由其他启动器运行。".to_owned()
            } else {
                format!("读取模型日志失败：{e}")
            }
        });
        let changed = old != self.signature || error != self.error;
        self.error = error;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn native_log_levels_take_precedence_over_message_text() {
        let warning = log_color("0.00.040.176 W srv  server_setup: security");
        let error = log_color("0.00.040.176 E srv  load_model: unavailable");
        assert!(warning.is_some() && error.is_some());
        assert_ne!(warning, error);
        assert_eq!(warning, log_color("0.00.011.100 W srv  load_model: failed"));
        assert_eq!(log_color("0.01.002.003 I srv  load_model: ready"), None);
    }

    #[test]
    fn rate_excludes_prompt_prefill() {
        let log = "eval time = 72.60 ms / 2 tokens (36.30 ms per token, 27.55 tokens per second)\nprompt eval time = 287.62 ms / 15 tokens (19.17 tokens per second)";
        assert_eq!(generation_rate(log), Some(27.55));
        assert_eq!(
            generation_rate("prompt eval time = 52.15 tokens per second"),
            None
        );
    }

    #[test]
    fn tail_skips_split_utf8_and_keeps_live_line() {
        let input = format!("{}\r\n最新输出", "旧".repeat(LIMIT as usize));
        assert_eq!(
            tail(Cursor::new(input.as_bytes()), input.len() as u64).unwrap(),
            "最新输出"
        );
    }
}
