use eframe::egui::*;
use std::{
    env,
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom},
    os::windows::fs::OpenOptionsExt,
    path::PathBuf,
    time::{Duration, Instant},
};

const LIMIT: u64 = 64 * 1024;
const INTERVAL: Duration = Duration::from_millis(500);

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

fn generation_rate(log: &str) -> Option<f32> {
    log.lines().rev().find_map(|line| {
        let (prefix, timing) = line.split_once("eval time =")?;
        if prefix.trim_end().ends_with("prompt") {
            return None;
        }
        let (values, _) = timing.split_once(" tokens per second")?;
        values.split_whitespace().next_back()?.parse().ok()
    })
}

fn log_color(line: &str) -> Option<Color32> {
    match line.split_whitespace().nth(1) {
        Some("E" | "F") => Some(Color32::from_rgb(255, 153, 140)),
        Some("W") => Some(Color32::from_rgb(255, 204, 111)),
        _ if line.contains("error") || line.contains("failed") => {
            Some(Color32::from_rgb(255, 153, 140))
        }
        _ if line.contains("eval time") || line.contains("tokens per second") => {
            Some(Color32::from_rgb(105, 230, 192))
        }
        _ => None,
    }
}

#[derive(Default)]
pub struct Console {
    checked: Option<Instant>,
    signature: Option<(u64, std::time::SystemTime)>,
    text: String,
    error: Option<String>,
    filter: String,
    paused: bool,
}

impl Console {
    fn refresh(&mut self) -> io::Result<()> {
        let file = File::open(log_path()?)?;
        let meta = file.metadata()?;
        let signature = (meta.len(), meta.created()?);
        if self.signature != Some(signature) {
            self.text = tail(file, meta.len())?;
            self.signature = Some(signature);
        }
        Ok(())
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if !self.paused {
            if self.checked.is_none_or(|t| t.elapsed() >= INTERVAL) {
                self.checked = Some(Instant::now());
                self.error = self.refresh().err().map(|e| {
                    self.signature = None;
                    self.text.clear();
                    if e.kind() == io::ErrorKind::NotFound {
                        "尚未接入日志。模型可能正在启动、已退出，或由其他启动器运行。".to_owned()
                    } else {
                        format!("读取模型日志失败：{e}")
                    }
                });
            }
            ui.ctx().request_repaint_after(INTERVAL);
        }
        use crate::ui::{GRAY, GREEN, action, field_outline, quiet};
        ui.horizontal(|ui| {
            ui.label(RichText::new("llama-server").size(20.).strong());
            ui.label(RichText::new("最近 64 KiB").small().color(GRAY));
            if let Some(rate) = generation_rate(&self.text) {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.colored_label(GREEN, format!("最近生成  {rate:.2} tokens/s"));
                });
            }
        });
        ui.add_space(6.);
        ui.horizontal(|ui| {
            let width = ui.available_width() - 204.;
            let search = Frame::new()
                .fill(Color32::from_rgb(245, 247, 250))
                .corner_radius(9)
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.label(RichText::new("\u{e721}").color(GRAY));
                    ui.add(
                        TextEdit::singleline(&mut self.filter)
                            .frame(false)
                            .hint_text(
                                RichText::new("筛选日志，如 OpenCL、eval time")
                                    .size(14.)
                                    .color(GRAY),
                            )
                            .desired_width(width - 48.),
                    )
                    .has_focus()
                });
            field_outline(ui, search.response.rect, 9, search.inner);
            if ui
                .button(if self.paused {
                    "继续刷新"
                } else {
                    "暂停刷新"
                })
                .clicked()
            {
                self.paused = !self.paused;
                self.checked = None;
                ui.ctx().request_repaint();
            }
            if action(ui, !self.filter.is_empty(), Button::new("清除筛选")).clicked() {
                self.filter.clear()
            }
        });
        let query = self.filter.trim().to_lowercase();
        let lines: Vec<_> = self
            .text
            .lines()
            .filter(|line| query.is_empty() || line.to_lowercase().contains(&query))
            .collect();
        ui.horizontal_wrapped(|ui| {
            if let Some(err) = &self.error {
                ui.colored_label(Color32::from_rgb(171, 75, 25), err);
            } else {
                ui.label(
                    RichText::new(if self.paused {
                        "已暂停显示 · 推理仍在运行"
                    } else {
                        "●  实时输出"
                    })
                    .small()
                    .color(if self.paused { GRAY } else { GREEN }),
                );
            }
            if self.error.is_some() {
                return;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if quiet(
                    ui,
                    !lines.is_empty(),
                    RichText::new("\u{e8c8}  复制当前结果")
                        .size(14.)
                        .color(GRAY),
                    vec2(116., 30.),
                )
                .clicked()
                {
                    crate::ui::copy_text(ui.ctx(), lines.join("\n"));
                }
            });
        });
        Frame::new()
            .fill(Color32::from_rgb(23, 31, 42))
            .inner_margin(12)
            .corner_radius(10)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.visuals_mut().override_text_color = Some(Color32::from_rgb(207, 221, 233));
                let height = ui.text_style_height(&TextStyle::Monospace);
                ui.spacing_mut().item_spacing.y = 3.;
                if self.error.is_some() {
                    ui.monospace("未连接到日志");
                } else if lines.is_empty() {
                    ui.monospace(if query.is_empty() {
                        "等待模型输出…"
                    } else {
                        "没有匹配的日志"
                    });
                } else {
                    ScrollArea::both()
                        .id_salt("server-log")
                        .stick_to_bottom(true)
                        .auto_shrink([false, false])
                        .show_rows(ui, height, lines.len(), |ui, rows| {
                            for line in &lines[rows] {
                                let mut text = RichText::new(*line).monospace();
                                if let Some(color) = log_color(line) {
                                    text = text.color(color)
                                }
                                ui.add(Label::new(text).extend().selectable(true));
                            }
                        });
                }
            });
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
        let log = "eval time = 72.60 ms / 2 tokens (36.30 ms per token, 27.55 tokens per second)\nprompt eval time = 287.62 ms / 15 tokens (19.17 ms per token, 52.15 tokens per second)";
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
