use crate::{
    Update,
    agent::{Preview, Source, source_text},
    console::Console,
    harness::{Job, Mode, Output},
    settings::{Backend, Settings},
};
use eframe::egui::*;
use std::{
    env, fs,
    path::PathBuf,
    sync::mpsc::{Receiver, Sender},
    time::{Duration, Instant},
};

pub(crate) const GREEN: Color32 = Color32::from_rgb(0, 132, 101);
const MINT: Color32 = Color32::from_rgb(222, 245, 236);
const PAPER: Color32 = Color32::from_rgb(246, 248, 250);
pub(crate) const GRAY: Color32 = Color32::from_rgb(99, 111, 129);
const INK: Color32 = Color32::from_rgb(29, 38, 52);
const LINE: Color32 = Color32::from_rgb(228, 232, 237);
const RED: Color32 = Color32::from_rgb(179, 56, 42);
const HOVER: Color32 = Color32::from_rgb(232, 239, 243);
const PRESSED: Color32 = Color32::from_rgb(211, 232, 226);

pub(crate) fn copy_text(ctx: &Context, text: String) {
    ctx.copy_text(text);
    let duration = Duration::from_millis(1500);
    ctx.data_mut(|data| data.insert_temp(Id::new("copy-feedback"), Instant::now() + duration));
    ctx.request_repaint();
    ctx.request_repaint_after(duration);
}

pub(crate) fn action(ui: &mut Ui, enabled: bool, button: Button<'_>) -> Response {
    let r = ui.add_enabled(enabled, button);
    if !r.enabled() && r.contains_pointer() {
        ui.ctx().set_cursor_icon(CursorIcon::NotAllowed);
    }
    r
}

pub(crate) fn quiet(ui: &mut Ui, enabled: bool, label: RichText, size: Vec2) -> Response {
    ui.scope(|ui| {
        ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        ui.spacing_mut().button_padding = vec2(6., 4.);
        action(ui, enabled, Button::new(label).min_size(size))
    })
    .inner
}

pub(crate) fn field_outline(ui: &Ui, rect: Rect, radius: u8, focused: bool) {
    if focused || ui.rect_contains_pointer(rect) {
        let stroke = if focused {
            Stroke::new(1.4, GREEN)
        } else {
            Stroke::new(1., Color32::from_rgb(150, 177, 174))
        };
        ui.painter()
            .rect_stroke(rect, radius, stroke, StrokeKind::Inside);
    }
}

fn mark(ui: &mut Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, size * 0.31, GREEN);
    for (x, y, r) in [(0.45, 0.54, 0.33), (0.74, 0.26, 0.12)] {
        let center = rect.min + vec2(x, y) * size;
        for axis in [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y] {
            let tip = axis * r * size;
            let side = tip.rot90() * 0.34;
            p.add(Shape::convex_polygon(
                vec![center + tip, center + side, center - side],
                Color32::WHITE,
                Stroke::NONE,
            ));
        }
    }
}

fn mode_icon(mode: Mode) -> &'static str {
    match mode {
        Mode::Auto => "\u{e945}",
        Mode::Chat => "\u{e8bd}",
        Mode::Shell => "\u{e756}",
        Mode::Search => "\u{e774}",
    }
}

fn mode_hint(mode: Mode) -> &'static str {
    match mode {
        Mode::Auto => "输入“搜索 …”或在句末加 web search，执行命令前由你确认",
        Mode::Chat => "仅在本机处理，保留最近两轮对话",
        Mode::Shell => "输入需求或以 > 开头的命令，核对预览后再执行",
        Mode::Search => "本地提炼关键词，检索 Bing，再根据摘要回答",
    }
}

struct Message {
    role: &'static str,
    text: String,
    time: Option<f32>,
    error: bool,
    sources: Vec<Source>,
    queries: Vec<String>,
    notices: Vec<String>,
    rejected: bool,
}
impl Message {
    fn new(role: &'static str, text: impl Into<String>) -> Self {
        Self {
            role,
            text: text.into(),
            time: None,
            error: false,
            sources: vec![],
            queries: vec![],
            notices: vec![],
            rejected: false,
        }
    }
    fn show(&self, ui: &mut Ui, can_summarize: bool) -> bool {
        if self.role == "你" {
            ui.with_layout(Layout::top_down(Align::Max), |ui| {
                Frame::new()
                    .fill(MINT)
                    .inner_margin(Margin::symmetric(16, 12))
                    .corner_radius(15)
                    .show(ui, |ui| {
                        ui.set_max_width(ui.available_width() * 0.8);
                        ui.add(
                            Label::new(RichText::new(&self.text).size(16.))
                                .wrap()
                                .selectable(true),
                        )
                        .context_menu(|ui| {
                            if ui.button("复制").clicked() {
                                copy_text(ui.ctx(), self.text.clone());
                                ui.close_menu();
                            }
                        });
                    });
            });
            ui.add_space(12.);
            return false;
        }
        let color = if self.error { RED } else { INK };
        let mut summarize = false;
        ui.horizontal(|ui| {
            mark(ui, 24.);
            ui.label(RichText::new(self.role).size(15.).strong().color(color));
            if let Some(t) = self.time {
                ui.label(RichText::new(format!("{t:.1} 秒")).small().color(GRAY));
            }
            if !self.text.is_empty()
                && quiet(
                    ui,
                    true,
                    RichText::new("\u{e8c8}").color(GRAY),
                    Vec2::splat(30.),
                )
                .on_hover_text("复制整条回复")
                .clicked()
            {
                let text = if self.sources.is_empty() {
                    self.text.clone()
                } else {
                    format!("{}\n\n{}", self.text, source_text(&self.sources))
                };
                copy_text(ui.ctx(), text);
            }
            if !self.sources.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} 个来源  ·  基于摘要", self.sources.len()))
                            .small()
                            .color(GRAY),
                    );
                });
            }
        });
        if self.role == Mode::Search.name() && self.time.is_none() && self.text.is_empty() {
            let stage = if self.queries.is_empty() {
                0
            } else if self.sources.is_empty() {
                1
            } else {
                2
            };
            ui.horizontal(|ui| {
                for (i, label) in ["理解问题", "检索与去重", "生成回答"].iter().enumerate()
                {
                    if i > 0 {
                        ui.label(RichText::new("›").color(GRAY));
                    }
                    if i == stage {
                        ui.add(Spinner::new().size(13.).color(GREEN));
                    }
                    let prefix = if i < stage { "\u{e73e} " } else { "" };
                    ui.label(
                        RichText::new(format!("{prefix}{label}"))
                            .size(14.)
                            .color(if i <= stage { GREEN } else { GRAY }),
                    );
                }
            });
        }
        if !self.queries.is_empty() {
            Frame::new()
                .fill(PAPER)
                .inner_margin(Margin::symmetric(12, 8))
                .corner_radius(10)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.;
                    for query in &self.queries {
                        ui.add(
                            Label::new(
                                RichText::new(format!("\u{e721}   {query}"))
                                    .size(14.)
                                    .color(GRAY),
                            )
                            .wrap()
                            .selectable(true),
                        );
                    }
                });
        }
        if !self.text.is_empty() {
            let shell = self.role == "PowerShell" || self.role == "执行结果";
            let fill = if shell { PAPER } else { Color32::WHITE };
            Frame::new()
                .corner_radius(12)
                .inner_margin(if shell { 14 } else { 4 })
                .fill(fill)
                .show(ui, |ui| {
                    let mut text = RichText::new(&self.text).size(16.);
                    if shell {
                        text = text.monospace().size(14.)
                    }
                    if self.error {
                        text = text.color(RED)
                    }
                    ui.add(Label::new(text).wrap().selectable(true));
                });
        }
        for notice in &self.notices {
            ui.label(
                RichText::new(notice)
                    .small()
                    .color(Color32::from_rgb(155, 86, 15)),
            );
        }
        if !self.sources.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for (index, source) in self.sources.iter().enumerate() {
                    let tag = format!("[{}]", index + 1);
                    if self.text.contains(&tag) {
                        let host = source.url.host_str().unwrap_or(source.url.as_str());
                        ui.hyperlink_to(
                            RichText::new(format!("{tag} {host}"))
                                .size(13.)
                                .color(GREEN),
                            source.url.as_str(),
                        )
                        .on_hover_text(format!("{}\n{}", source.title, source.url));
                    }
                }
            });
            let header =
                CollapsingHeader::new(RichText::new("查看来源与原始摘要").color(GREEN).size(14.))
                    .default_open(self.error)
                    .show(ui, |ui| {
                        for (i, source) in self.sources.iter().enumerate() {
                            Frame::new()
                                .fill(PAPER)
                                .inner_margin(12)
                                .corner_radius(10)
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.add(
                                        Label::new(
                                            RichText::new(format!(
                                                "[{}]   {}",
                                                i + 1,
                                                source.title
                                            ))
                                            .strong(),
                                        )
                                        .wrap()
                                        .selectable(true),
                                    );
                                    ui.hyperlink_to(
                                        RichText::new(format!(
                                            "\u{e8a7}  {}",
                                            source.url.host_str().unwrap_or(source.url.as_str())
                                        ))
                                        .size(14.)
                                        .color(GREEN),
                                        source.url.as_str(),
                                    )
                                    .on_hover_text(source.url.as_str());
                                    ui.add(
                                        Label::new(RichText::new(&source.snippet).color(GRAY))
                                            .wrap()
                                            .selectable(true),
                                    );
                                });
                        }
                        summarize =
                            action(ui, can_summarize, Button::new("单独概括这组摘要")).clicked();
                    });
            header
                .header_response
                .on_hover_cursor(CursorIcon::PointingHand);
        }
        if self.rejected {
            ui.colored_label(GRAY, "已拒绝 · 未执行");
        }
        ui.add_space(14.);
        summarize
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Chat,
    Console,
    Settings,
}
pub struct App {
    console: Console,
    page: Page,
    jobs: Sender<Job>,
    events: Receiver<Update>,
    saved: Settings,
    draft_settings: Settings,
    settings_status: Option<Result<String, String>>,
    confirming_restart: bool,
    configuring: bool,
    mode: Mode,
    drafts: [String; 4],
    messages: Vec<Message>,
    away_from_end: bool,
    jump_to_end: bool,
    pending: Option<Preview>,
    busy: Option<&'static str>,
    running: bool,
    online: bool,
    focus: bool,
}

impl App {
    pub fn new(ctx: &Context, settings: Settings) -> anyhow::Result<Self> {
        let mut fonts = FontDefinitions::default();
        let dir = PathBuf::from(env::var("WINDIR")?).join("Fonts");
        for (name, file) in [
            ("yahei", "msyh.ttc"),
            ("icons", "segmdl2.ttf"),
            ("segoe", "segoeui.ttf"),
        ] {
            fonts.font_data.insert(
                name.into(),
                FontData::from_owned(fs::read(dir.join(file))?).into(),
            );
            if name == "segoe" {
                fonts
                    .families
                    .get_mut(&FontFamily::Proportional)
                    .unwrap()
                    .insert(0, name.into());
            } else {
                for family in [FontFamily::Proportional, FontFamily::Monospace] {
                    fonts.families.get_mut(&family).unwrap().insert(
                        if family == FontFamily::Monospace {
                            1
                        } else {
                            0
                        },
                        name.into(),
                    );
                }
            }
        }
        ctx.set_fonts(fonts);
        ctx.set_theme(Theme::Light);
        ctx.style_mut(|s| {
            s.spacing.item_spacing = vec2(10., 8.);
            s.spacing.button_padding = vec2(12., 7.);
            s.visuals.override_text_color = Some(INK);
            s.visuals.interact_cursor = Some(CursorIcon::PointingHand);
            s.interaction.selectable_labels = false;
            s.interaction.tooltip_delay = 0.35;
            s.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1., LINE);
            s.visuals.widgets.inactive.weak_bg_fill = PAPER;
            s.visuals.widgets.hovered.weak_bg_fill = HOVER;
            s.visuals.widgets.active.weak_bg_fill = PRESSED;
            for w in [
                &mut s.visuals.widgets.inactive,
                &mut s.visuals.widgets.hovered,
                &mut s.visuals.widgets.active,
            ] {
                w.corner_radius = CornerRadius::same(8);
                w.bg_stroke = Stroke::NONE;
                w.expansion = 0.;
            }
            s.visuals.hyperlink_color = GREEN;
            s.text_styles
                .insert(TextStyle::Small, FontId::proportional(13.));
            s.text_styles
                .insert(TextStyle::Monospace, FontId::monospace(13.));
            s.visuals.selection.bg_fill = Color32::from_rgb(159, 220, 201);
            for t in [TextStyle::Body, TextStyle::Button] {
                s.text_styles.insert(t, FontId::proportional(15.));
            }
        });
        let (jobs, events) = crate::worker(ctx.clone(), settings.clone());
        let mut app = Self {
            console: Console::default(),
            page: Page::Chat,
            jobs,
            events,
            saved: settings.clone(),
            draft_settings: settings,
            settings_status: None,
            confirming_restart: false,
            configuring: false,
            mode: Mode::Auto,
            drafts: Default::default(),
            messages: vec![],
            away_from_end: false,
            jump_to_end: false,
            pending: None,
            busy: None,
            running: false,
            online: false,
            focus: true,
        };
        app.start(Job::Ready, "正在连接本地模型");
        Ok(app)
    }
    fn start(&mut self, job: Job, status: &'static str) {
        self.configuring = matches!(job, Job::Save(_) | Job::Restart);
        self.running = matches!(job, Job::Run(_) | Job::Restart | Job::Save(_));
        self.busy = Some(status);
        if self.jobs.send(job).is_err() {
            self.running = false;
            self.busy = None;
            if std::mem::take(&mut self.configuring) {
                self.settings_status = Some(Err("后台已停止，请重新启动。".into()));
                return;
            }
            self.messages
                .push(Message::new("错误", "后台已停止，请重新启动。"));
        }
    }
    fn submit(&mut self) {
        if self.busy.is_some() || self.pending.is_some() {
            return;
        }
        let text = std::mem::take(&mut self.drafts[self.mode as usize]);
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let (mode, request) = self.mode.route(text);
        self.jump_to_end = true;
        self.messages.push(Message::new("你", text));
        self.messages.push(Message::new(mode.name(), ""));
        self.start(
            Job::Submit(mode, request.into()),
            match mode {
                Mode::Shell => "正在准备命令",
                Mode::Search => "正在本地提炼搜索词",
                _ => "正在生成回复",
            },
        );
    }
    fn receive(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Update::Queries(queries) => {
                    self.busy = Some(if queries.len() == 2 {
                        "正在并行检索 Bing"
                    } else {
                        "正在检索 Bing"
                    });
                    self.messages.last_mut().unwrap().queries = queries;
                }
                Update::Sources(sources, warnings) => {
                    self.busy = Some("正在对照摘要回答");
                    let message = self.messages.last_mut().unwrap();
                    message.sources = sources;
                    message.notices = warnings;
                }
                Update::Notice(text) => self.messages.last_mut().unwrap().notices.push(text),
                Update::Delta(s) => self.messages.last_mut().unwrap().text.push_str(&s),
                Update::Done(result, secs) => {
                    let configuring = std::mem::take(&mut self.configuring);
                    self.running = false;
                    self.busy = None;
                    self.focus = true;
                    match result {
                        Ok(Output::Ready) => {
                            self.online = true;
                            if configuring {
                                self.settings_status = Some(Ok("模型已按保存的参数启动".into()));
                            }
                            continue;
                        }
                        Ok(Output::Saved(settings)) => {
                            self.saved = settings;
                            self.settings_status = Some(Ok(
                                "已保存。推理和代理设置立即生效，启动参数需重启模型。".into(),
                            ));
                            continue;
                        }
                        Ok(Output::Cleared) => {
                            self.messages.clear();
                            self.drafts = Default::default();
                            self.away_from_end = false;
                            self.jump_to_end = false;
                            continue;
                        }
                        Err(e) => {
                            if configuring {
                                self.settings_status = Some(Err(format!("{e:#}")));
                                continue;
                            }
                            if self.messages.last().is_none_or(|m| m.time.is_some()) {
                                self.messages.push(Message::new("连接失败", ""));
                            }
                            let m = self.messages.last_mut().unwrap();
                            m.error = true;
                            m.text.push_str(&format!("\n{e:#}"));
                        }
                        Ok(Output::Review(cmd)) => {
                            self.messages.last_mut().unwrap().text = cmd.text().into();
                            self.pending = Some(cmd);
                        }
                        Ok(Output::Text(s)) => self.messages.last_mut().unwrap().text = s,
                        Ok(Output::Streamed) => {}
                    }
                    self.messages.last_mut().unwrap().time = Some(secs);
                }
            }
        }
    }
    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(6.);
        ui.horizontal(|ui| {
            ui.add_space(4.);
            mark(ui, 34.);
            ui.label(RichText::new("Qwen 轻助手").size(18.).strong());
        });
        ui.add_space(28.);
        ui.add_enabled_ui(self.busy.is_none() && self.pending.is_none(), |ui| {
            ui.label(RichText::new("   助手").color(GRAY).small());
            ui.spacing_mut().item_spacing.y = 5.;
            for mode in Mode::ALL {
                let active = self.page == Page::Chat && mode == self.mode;
                let (rect, res) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 44.), Sense::click());
                let painter = ui.painter();
                if !res.enabled() && res.contains_pointer() {
                    ui.ctx().set_cursor_icon(CursorIcon::NotAllowed);
                }
                if active || res.hovered() || res.has_focus() || res.is_pointer_button_down_on() {
                    painter.rect_filled(
                        rect,
                        10.,
                        if res.is_pointer_button_down_on() {
                            PRESSED
                        } else if active {
                            MINT
                        } else {
                            HOVER
                        },
                    );
                }
                if res.has_focus() || (active && res.hovered()) {
                    painter.rect_stroke(rect, 10., Stroke::new(1., GREEN), StrokeKind::Inside);
                }
                painter.text(
                    rect.left_center() + vec2(23., 0.),
                    Align2::CENTER_CENTER,
                    mode_icon(mode),
                    FontId::proportional(17.),
                    if active { GREEN } else { GRAY },
                );
                painter.text(
                    rect.left_center() + vec2(46., 0.),
                    Align2::LEFT_CENTER,
                    mode.name(),
                    FontId::proportional(15.),
                    if active { GREEN } else { INK },
                );
                if res
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(mode_hint(mode))
                    .clicked()
                {
                    self.mode = mode;
                    self.page = Page::Chat;
                    self.confirming_restart = false;
                    self.focus = true;
                }
            }
        });
        ui.add_space((ui.available_height() - 76.).max(0.));
        Frame::new()
            .fill(Color32::WHITE)
            .inner_margin(12)
            .corner_radius(12)
            .stroke(Stroke::new(1., LINE))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Qwen3 8B").strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if quiet(
                                ui,
                                self.busy.is_none() && self.pending.is_none(),
                                RichText::new("\u{e72c}").color(GRAY),
                                Vec2::splat(30.),
                            )
                            .on_hover_text("重新连接 127.0.0.1:8080")
                            .clicked()
                            {
                                self.online = false;
                                self.start(Job::Ready, "正在连接本地模型");
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.colored_label(
                            if self.online { GREEN } else { GRAY },
                            if self.online {
                                "● 在线"
                            } else {
                                "○ 未连接"
                            },
                        );
                        ui.label(RichText::new("llama.cpp").small().color(GRAY));
                    });
                });
            });
    }
    fn settings_page(&mut self, ui: &mut Ui) {
        let idle = self.busy.is_none() && self.pending.is_none();
        ui.set_width(ui.available_width());
        ui.label(RichText::new("模型与联网设置").size(21.).strong());
        ui.add_space(4.);
        ui.add_enabled_ui(idle && !self.confirming_restart, |ui| {
            ui.spacing_mut().button_padding.y = 3.;
            ui.spacing_mut().item_spacing.y = 6.;
            ui.visuals_mut().selection.bg_fill = GREEN;
            let s = &mut self.draft_settings;
            settings_card(
                ui,
                "推理参数",
                "用于对话和搜索回答。命令生成、关键词提炼保持确定性。",
                |ui| {
                    setting_slider(
                        ui,
                        "温度",
                        Slider::new(&mut s.temperature, 0.0..=2.0).fixed_decimals(2),
                    );
                    setting_slider(
                        ui,
                        "Top P",
                        Slider::new(&mut s.top_p, 0.01..=1.0).fixed_decimals(2),
                    );
                    setting_slider(
                        ui,
                        "回复上限",
                        Slider::new(&mut s.max_tokens, 64..=4096).suffix(" tokens"),
                    );
                },
            );
            settings_card(
                ui,
                "llama.cpp 启动参数",
                "重启模型后生效。GPU 模式下 99 表示尽量全部卸载。",
                |ui| {
                    ui.horizontal(|ui| {
                        ui.add_sized([84., 24.], Label::new("推理后端"));
                        ui.selectable_value(&mut s.backend, Backend::Cpu, "CPU");
                        #[cfg(target_arch = "aarch64")]
                        ui.selectable_value(&mut s.backend, Backend::OpenCL, "OpenCL");
                        #[cfg(target_arch = "x86_64")]
                        ui.selectable_value(&mut s.backend, Backend::Vulkan, "Vulkan");
                    });
                    setting_slider(
                        ui,
                        "上下文",
                        Slider::new(&mut s.context, 4096..=32768)
                            .step_by(1024.)
                            .suffix(" tokens"),
                    );
                    setting_slider(ui, "CPU 线程", Slider::new(&mut s.threads, 1..=12));
                    ui.add_enabled_ui(s.backend != Backend::Cpu, |ui| {
                        setting_slider(ui, "GPU 层数", Slider::new(&mut s.gpu_layers, 0..=99));
                    });
                },
            );
            settings_card(
                ui,
                "网页搜索代理",
                "留空直连，不使用系统代理。指定代理后，连接失败不会回退直连。",
                |ui| {
                    let field = Frame::new()
                        .fill(Color32::WHITE)
                        .inner_margin(9)
                        .corner_radius(8)
                        .show(ui, |ui| {
                            ui.add(
                                TextEdit::singleline(&mut s.proxy)
                                    .desired_width(f32::INFINITY)
                                    .frame(false)
                                    .hint_text("直连（不使用代理）"),
                            )
                        });
                    field_outline(ui, field.response.rect, 8, field.inner.has_focus());
                },
            );
        });
        let dirty = self.saved != self.draft_settings;
        if self.confirming_restart {
            ui.colored_label(RED, "重启会中断其他客户端正在使用的本机 8080 模型服务。");
            ui.horizontal(|ui| {
                if ui.button("取消").clicked() {
                    self.confirming_restart = false;
                }
                if primary(ui, idle && !dirty, "确认重启模型").clicked_by(PointerButton::Primary)
                {
                    self.confirming_restart = false;
                    self.settings_status = None;
                    self.online = false;
                    self.start(Job::Restart, "重启模型中…");
                }
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                if primary(ui, idle && dirty, "保存设置").clicked() {
                    self.draft_settings.proxy = self.draft_settings.proxy.trim().to_owned();
                    self.settings_status = None;
                    self.start(Job::Save(self.draft_settings.clone()), "正在保存…");
                }
                if action(ui, idle && !dirty, Button::new("重启模型"))
                    .on_disabled_hover_text("请先保存设置或等待任务完成")
                    .clicked()
                {
                    self.confirming_restart = true;
                }
                if action(ui, idle && dirty, Button::new("撤销修改")).clicked() {
                    self.draft_settings = self.saved.clone();
                    self.settings_status = None;
                }
                if action(ui, idle, Button::new("恢复默认")).clicked() {
                    self.draft_settings = Settings::default();
                    self.settings_status = None;
                }
            });
        }
        if let Some(status) = self.busy {
            ui.colored_label(GRAY, status);
            return;
        }
        match &self.settings_status {
            Some(Err(err)) => {
                ui.colored_label(RED, err);
            }
            _ if dirty => {
                ui.colored_label(GRAY, "有未保存的修改");
            }
            Some(Ok(status)) => {
                ui.colored_label(GREEN, status);
            }
            None => {}
        }
    }
    fn composer(&mut self, ui: &mut Ui) {
        let idle = self.busy.is_none() && self.pending.is_none();
        let follow_up = idle
            && self.mode == Mode::Auto
            && self.messages.last().is_some_and(|m| !m.sources.is_empty());
        let mut switch_search = false;
        let hint = match self.mode {
            Mode::Auto => "输入消息，或描述你想完成的操作…",
            Mode::Shell => "描述操作，或输入 > 加单行命令",
            Mode::Chat => "向本地模型提问…",
            Mode::Search => "直接提问或接着上次搜索追问，关键词将发往 Bing…",
        };
        let mut send = false;
        let mut focused = false;
        let composer = Frame::new()
            .fill(Color32::WHITE)
            .shadow(epaint::Shadow {
                offset: [0, 3],
                blur: 16,
                spread: 0,
                color: Color32::from_black_alpha(13),
            })
            .stroke(Stroke::new(1., Color32::from_rgb(207, 217, 220)))
            .corner_radius(18)
            .inner_margin(Margin::symmetric(16, 12))
            .show(ui, |ui| {
                let w = ui.available_width();
                let draft = &mut self.drafts[self.mode as usize];
                ScrollArea::vertical()
                    .id_salt("input")
                    .max_height(90.)
                    .show(ui, |ui| {
                        ui.set_width(w);
                        let response = ui.add(
                            TextEdit::multiline(draft)
                                .id_salt(self.mode as usize)
                                .hint_text(
                                    RichText::new(hint).color(Color32::from_rgb(130, 141, 155)),
                                )
                                .frame(false)
                                .font(FontId::proportional(16.))
                                .desired_rows(2)
                                .desired_width(w)
                                .char_limit(2400)
                                .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)),
                        );
                        if self.focus && idle {
                            response.request_focus();
                            self.focus = false
                        }
                        focused = response.has_focus();
                        if response.has_focus() && idle {
                            send = ui.input_mut(|i| {
                                !i.events.iter().any(|e| matches!(e, Event::Ime(_)))
                                    && i.consume_key(Modifiers::NONE, Key::Enter)
                            });
                        }
                    });
                ui.horizontal(|ui| {
                    ui.set_height(34.);
                    if let Some(status) = self.busy {
                        ui.spinner();
                        ui.label(RichText::new(status).small().color(GRAY));
                    } else if self.pending.is_some() {
                        ui.colored_label(RED, "请核对上方命令");
                    } else {
                        ui.label(
                            RichText::new(format!(
                                "{}  {}",
                                mode_icon(self.mode),
                                self.mode.name()
                            ))
                            .size(14.)
                            .color(GREEN),
                        )
                        .on_hover_text(mode_hint(self.mode));
                    }
                    let label = match self.mode {
                        Mode::Shell => "预览",
                        Mode::Search => "搜索",
                        _ => "发送",
                    };
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        send |= primary(
                            ui,
                            self.busy.is_none()
                                && self.pending.is_none()
                                && !draft.trim().is_empty(),
                            &format!("{label}  \u{e724}"),
                        )
                        .on_disabled_hover_text(if idle {
                            "请先输入内容"
                        } else {
                            "请等待当前任务完成"
                        })
                        .clicked();
                        if self.away_from_end {
                            let text = if self.pending.is_some() {
                                "查看审批"
                            } else {
                                "回到最新"
                            };
                            if quiet(
                                ui,
                                true,
                                RichText::new(format!("\u{e74b}  {text}"))
                                    .size(14.)
                                    .color(GREEN),
                                vec2(100., 30.),
                            )
                            .clicked()
                            {
                                self.jump_to_end = true;
                            }
                        } else if follow_up {
                            switch_search = quiet(
                                ui,
                                true,
                                RichText::new("\u{e774}  继续追问").size(14.).color(GREEN),
                                vec2(108., 30.),
                            )
                            .on_hover_text("切换到网页搜索，参考上一次搜索问题。不会自动发送。")
                            .clicked();
                        } else if ui.available_width() > 208. && idle {
                            ui.label(
                                RichText::new("Enter 发送  ·  Shift + Enter 换行")
                                    .small()
                                    .color(GRAY),
                            );
                        }
                    });
                });
            });
        field_outline(ui, composer.response.rect, 18, focused);
        if switch_search {
            self.mode = Mode::Search;
            self.focus = true;
            ui.ctx().request_repaint();
        } else if send {
            self.submit()
        }
    }
    fn conversation(&mut self, ui: &mut Ui) {
        ui.set_width(ui.available_width());
        if self.messages.is_empty() {
            let compact = ui.available_height() < 380.;
            ui.add_space(
                ((ui.available_height() - if compact { 190. } else { 252. }) * 0.43).max(0.),
            );
            ui.vertical_centered(|ui| {
                if !compact {
                    mark(ui, 54.);
                    ui.add_space(6.);
                }
                let title = match self.mode {
                    Mode::Auto => "今天想做什么？",
                    Mode::Chat => "有什么想聊的？",
                    Mode::Shell => "需要执行什么操作？",
                    Mode::Search => "想查找什么内容？",
                };
                ui.label(
                    RichText::new(title)
                        .size(if compact { 23. } else { 27. })
                        .strong(),
                );
                ui.label(RichText::new(mode_hint(self.mode)).size(14.).color(GRAY))
                    .on_hover_text(if self.saved.proxy.is_empty() {
                        "搜索：直连（不使用代理）".into()
                    } else {
                        format!("搜索代理：{}", self.saved.proxy)
                    });
                ui.add_space(if compact { 8. } else { 20. });
                let examples = match self.mode {
                    Mode::Auto => [
                        "列出桌面文件",
                        "搜索 Windows 怎么安装 PowerShell 7？",
                        "如何整理下载目录？",
                    ],
                    Mode::Chat => [
                        "帮我写一封简短的会议邀请",
                        "解释一下 OpenCL",
                        "如何学习 Rust？",
                    ],
                    Mode::Shell => ["列出桌面文件", "查看内存占用前五的进程", "> Get-Date"],
                    Mode::Search => [
                        "Rust 官方中文教程在哪？",
                        "Windows 怎么安装 PowerShell 7？",
                        "ESP32 开发需要哪些工具？",
                    ],
                };
                let width = ui.available_width().min(680.);
                ui.allocate_ui_with_layout(
                    vec2(width, 98.),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        let card_width = (width - 2. * ui.spacing().item_spacing.x) / 3.;
                        for example in examples {
                            let (mode, _) = self.mode.route(example);
                            let tint = match mode {
                                Mode::Shell => Color32::from_rgb(56, 105, 186),
                                Mode::Search => Color32::from_rgb(124, 85, 184),
                                _ => GREEN,
                            };
                            let (rect, response) =
                                ui.allocate_exact_size(vec2(card_width, 98.), Sense::click());
                            let emphasized = response.hovered() || response.has_focus();
                            let progress =
                                ui.ctx()
                                    .animate_bool_with_time(response.id, emphasized, 0.12);
                            let rect = rect.translate(vec2(
                                0.,
                                if response.is_pointer_button_down_on() {
                                    1.
                                } else {
                                    -2. * progress
                                },
                            ));
                            let p = ui.painter();
                            p.rect(
                                rect,
                                13.,
                                if response.is_pointer_button_down_on() {
                                    PRESSED
                                } else if emphasized {
                                    PAPER
                                } else {
                                    Color32::WHITE
                                },
                                Stroke::new(1., if emphasized { tint } else { LINE }),
                                StrokeKind::Inside,
                            );
                            let icon = rect.min + vec2(28., 27.);
                            p.rect_filled(
                                Rect::from_center_size(icon, Vec2::splat(30.)),
                                9.,
                                tint.gamma_multiply(0.1),
                            );
                            p.text(
                                icon,
                                Align2::CENTER_CENTER,
                                mode_icon(mode),
                                FontId::proportional(16.),
                                tint,
                            );
                            p.text(
                                rect.right_top() + vec2(-21., 24.),
                                Align2::CENTER_CENTER,
                                "\u{e74a}",
                                FontId::proportional(13.),
                                if emphasized { tint } else { GRAY },
                            );
                            let text = p.layout(
                                example.into(),
                                FontId::proportional(14.),
                                INK,
                                card_width - 26.,
                            );
                            p.galley(rect.min + vec2(13., 51.), text, INK);
                            if response
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text("填入输入框，不会自动发送")
                                .clicked()
                            {
                                self.drafts[self.mode as usize] = example.into();
                                self.focus = true;
                            }
                        }
                    },
                );
            });
        }
        // A summary added by a button below is first laid out on the next frame.
        let jump = std::mem::take(&mut self.jump_to_end);
        let mut summary = None;
        for (index, m) in self.messages.iter().enumerate() {
            let response = ui.push_id(index, |ui| {
                m.show(ui, self.busy.is_none() && self.pending.is_none())
            });
            if response.inner {
                summary = Some(m.text.clone());
            }
        }
        if let Some(text) = summary {
            self.messages.push(Message::new("本地摘要", ""));
            self.start(Job::Summary(text), "正在本地总结");
            self.jump_to_end = true;
        }
        if self.pending.is_some() {
            Frame::new()
                .fill(Color32::from_rgb(255, 249, 238))
                .inner_margin(16)
                .corner_radius(12)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new("确认执行上面的 PowerShell 命令？")
                            .strong()
                            .color(Color32::from_rgb(143, 78, 16)),
                    );
                    ui.label(format!(
                        "工作目录：{}  ·  当前用户权限",
                        env::var("USERPROFILE").unwrap_or_default()
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("拒绝  (Esc)").clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            self.pending = None;
                            self.messages.last_mut().unwrap().rejected = true;
                            self.jump_to_end = true;
                            self.focus = true;
                        } else if primary(ui, true, "仅执行这一次")
                            .clicked_by(PointerButton::Primary)
                        {
                            let cmd = self.pending.take().unwrap();
                            self.messages.push(Message::new("执行结果", ""));
                            self.jump_to_end = true;
                            self.start(Job::Run(cmd), "PowerShell 正在执行，请等待完成");
                        }
                    });
                });
        }
        if jump {
            ui.scroll_to_cursor(Some(Align::BOTTOM));
        }
        if self.jump_to_end {
            ui.ctx().request_repaint();
        }
    }
}

fn settings_card(ui: &mut Ui, title: &str, hint: &str, fields: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(PAPER)
        .inner_margin(14)
        .corner_radius(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).strong());
            ui.label(RichText::new(hint).small().color(GRAY));
            fields(ui);
        });
}
fn setting_slider(ui: &mut Ui, name: &str, slider: Slider<'_>) {
    ui.horizontal(|ui| {
        ui.add_sized([84., 24.], Label::new(name));
        ui.spacing_mut().slider_width = (ui.available_width() - 132.).clamp(120., 460.);
        ui.add(slider.trailing_fill(true));
    });
}
fn primary(ui: &mut Ui, enabled: bool, text: &str) -> Response {
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.inactive.weak_bg_fill = GREEN;
        widgets.hovered.weak_bg_fill = Color32::from_rgb(0, 113, 87);
        widgets.active.weak_bg_fill = Color32::from_rgb(0, 91, 71);
        action(
            ui,
            enabled,
            Button::new(RichText::new(text).color(Color32::WHITE))
                .min_size(vec2(86., 34.))
                .corner_radius(10),
        )
    })
    .inner
}
impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.receive();
        if self.running && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        SidePanel::left("nav")
            .resizable(false)
            .exact_width(if ctx.screen_rect().width() < 900. {
                184.
            } else {
                216.
            })
            .frame(
                Frame::new()
                    .fill(PAPER)
                    .inner_margin(Margin::symmetric(12, 16)),
            )
            .show(ctx, |ui| self.sidebar(ui));
        let inset =
            ((ctx.available_rect().width() - 840.) / 2.).max(if ctx.screen_rect().width() < 900. {
                20.
            } else {
                36.
            });
        let panel = Frame::new()
            .fill(Color32::WHITE)
            .inner_margin(Margin::symmetric(24, 18));
        TopBottomPanel::top("workspace")
            .frame(
                Frame::new()
                    .fill(Color32::WHITE)
                    .inner_margin(Margin::symmetric(22, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for (page, title) in [
                        (Page::Chat, "\u{e8bd}   对话"),
                        (Page::Console, "\u{e756}   运行控制台"),
                        (Page::Settings, "\u{e713}   设置"),
                    ] {
                        let active = self.page == page;
                        let label =
                            RichText::new(title)
                                .size(15.)
                                .color(if active { GREEN } else { GRAY });
                        let tab = quiet(ui, true, label, vec2(80., 38.));
                        if active {
                            let center = tab.rect.center_bottom() + vec2(0., 6.);
                            ui.painter().rect_filled(
                                Rect::from_center_size(center, vec2(tab.rect.width() - 22., 3.)),
                                2.,
                                GREEN,
                            );
                        }
                        if tab.clicked() {
                            self.page = page;
                            self.confirming_restart = false;
                            self.focus = page == Page::Chat;
                        }
                    }
                    if ctx
                        .data(|data| data.get_temp::<Instant>(Id::new("copy-feedback")))
                        .is_some_and(|until| Instant::now() < until)
                    {
                        ui.label(RichText::new("\u{e73e}  已复制").small().color(GREEN));
                    }
                    if self.page == Page::Chat {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if quiet(
                                ui,
                                self.busy.is_none() && self.pending.is_none(),
                                RichText::new("\u{e74d}   清空对话").size(14.).color(GRAY),
                                vec2(96., 34.),
                            )
                            .on_hover_text("清空所有消息、搜索结果和草稿")
                            .clicked()
                            {
                                self.start(Job::Clear, "正在清空");
                            }
                        });
                    } else {
                        if self.pending.is_some() {
                            if ui.button("返回审批").clicked() {
                                self.page = Page::Chat;
                                self.jump_to_end = true;
                            }
                        } else if let Some(status) = self.busy {
                            ui.spinner();
                            ui.label(status);
                        }
                    }
                });
            });
        if self.page == Page::Settings {
            CentralPanel::default().frame(panel).show(ctx, |ui| {
                ScrollArea::vertical()
                    .id_salt("settings")
                    .show(ui, |ui| self.settings_page(ui));
            });
            return;
        }
        if self.page == Page::Console {
            CentralPanel::default()
                .frame(panel)
                .show(ctx, |ui| self.console.show(ui));
            return;
        }
        TopBottomPanel::bottom("compose")
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(Color32::WHITE)
                    .inner_margin(Margin::symmetric(0, 20)),
            )
            .show(ctx, |ui| centered(ui, inset, |ui| self.composer(ui)));
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(Color32::WHITE)
                    .inner_margin(Margin::symmetric(0, 12)),
            )
            .show(ctx, |ui| {
                centered(ui, inset, |ui| {
                    // Follow streaming output, but don't jump to the last card when sources expand.
                    let scroll = ScrollArea::vertical()
                        .id_salt("conversation")
                        .animated(!self.jump_to_end)
                        .stick_to_bottom(self.busy.is_some() || self.jump_to_end)
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.conversation(ui));
                    let remaining =
                        scroll.content_size.y - scroll.inner_rect.height() - scroll.state.offset.y;
                    let away = remaining > 24.;
                    if self.away_from_end != away {
                        self.away_from_end = away;
                        ctx.request_repaint();
                    }
                });
            });
    }
}

fn centered(ui: &mut Ui, inset: f32, content: impl FnOnce(&mut Ui)) {
    let rect = ui.available_rect_before_wrap().shrink2(vec2(inset, 0.));
    ui.scope_builder(UiBuilder::new().max_rect(rect), content);
}
