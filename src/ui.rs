use crate::{
    Update,
    agent::{Preview, RuntimeInfo, source_text},
    console::Console,
    harness::{Job, Output},
    markdown,
    sessions::{Message, Session, Sessions},
    settings::{Backend, Settings},
};
use eframe::egui::*;
use std::{
    env, fs,
    path::PathBuf,
    sync::mpsc::{Receiver, Sender},
    time::{Duration, Instant},
};

pub(crate) const GREEN: Color32 = Color32::from_rgb(0, 124, 98);
const MINT: Color32 = Color32::from_rgb(224, 245, 237);
pub(crate) const PAPER: Color32 = Color32::from_rgb(245, 248, 249);
pub(crate) const GRAY: Color32 = Color32::from_rgb(99, 111, 129);
const INK: Color32 = Color32::from_rgb(29, 38, 52);
const LINE: Color32 = Color32::from_rgb(228, 232, 237);
const RED: Color32 = Color32::from_rgb(179, 56, 42);
const HOVER: Color32 = Color32::from_rgb(232, 239, 243);
const PRESSED: Color32 = Color32::from_rgb(211, 232, 226);
const ROW_HEIGHT: f32 = 38.;
const NAV_HEIGHT: f32 = 36.;

pub(crate) fn heading(text: &str) -> RichText {
    RichText::new(text)
        .family(markdown::bold_family())
        .size(20.)
        .color(INK)
}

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

fn mark(ui: &mut Ui, logo: &TextureHandle, size: f32) {
    ui.image((logo.id(), Vec2::splat(size)));
}

const TOOL_HINT: &str = "模型可根据上下文联网搜索，执行命令前由你确认";

impl Message {
    fn show(&self, ui: &mut Ui, logo: &TextureHandle) {
        if self.role == "你" {
            ui.with_layout(Layout::top_down(Align::Max), |ui| {
                Frame::new()
                    .fill(MINT)
                    .inner_margin(Margin::symmetric(16, 10))
                    .corner_radius(CornerRadius {
                        ne: 5,
                        ..CornerRadius::same(16)
                    })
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
            ui.add_space(8.);
            return;
        }
        let color = if self.error { RED } else { INK };
        ui.horizontal(|ui| {
            mark(ui, logo, 28.);
            ui.label(
                RichText::new(&self.role)
                    .size(15.)
                    .family(markdown::bold_family())
                    .color(color),
            );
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
                        RichText::new(format!("{} 条搜索结果", self.sources.len()))
                            .small()
                            .color(GRAY),
                    );
                });
            }
        });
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
                    if self.role == "智能助手" && !self.error {
                        markdown::show(ui, &self.text);
                        return;
                    }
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
                    });
            header
                .header_response
                .on_hover_cursor(CursorIcon::PointingHand);
        }
        if self.rejected {
            ui.colored_label(GRAY, "已拒绝 · 未执行");
        }
        ui.add_space(12.);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Chat,
    Console,
    Settings,
}
pub struct App {
    logo: TextureHandle,
    console: Console,
    page: Page,
    jobs: Sender<Job>,
    events: Receiver<Update>,
    saved: Settings,
    draft_settings: Settings,
    settings_status: Option<Result<String, String>>,
    confirming_restart: bool,
    configuring: bool,
    sessions: Sessions,
    view_id: u64,
    rename: Option<(usize, String)>,
    deleting: Option<usize>,
    save_at: Option<Instant>,
    save_error: Option<String>,
    away_from_end: bool,
    jump_to_end: bool,
    pending: Option<Preview>,
    busy: Option<&'static str>,
    running: bool,
    runtime: Option<RuntimeInfo>,
    setup: bool,
    local_model: bool,
    show_proxy: bool,
    progress: String,
    startup: bool,
    focus: bool,
}

impl App {
    pub fn new(ctx: &Context, settings: Settings, logo: ColorImage) -> anyhow::Result<Self> {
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
        for (name, file) in [("segoe-bold", "segoeuib.ttf"), ("yahei-bold", "msyhbd.ttc")] {
            fonts.font_data.insert(
                name.into(),
                FontData::from_owned(fs::read(dir.join(file))?).into(),
            );
        }
        let mut bold = vec!["segoe-bold".into(), "yahei-bold".into()];
        bold.extend_from_slice(&fonts.families[&FontFamily::Proportional]);
        fonts.families.insert(markdown::bold_family(), bold);
        ctx.set_fonts(fonts);
        ctx.set_theme(Theme::Light);
        ctx.style_mut(|s| {
            s.spacing.item_spacing = vec2(8., 8.);
            s.spacing.button_padding = vec2(12., 6.);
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
            s.text_styles
                .insert(TextStyle::Body, FontId::proportional(15.));
            s.text_styles
                .insert(TextStyle::Button, FontId::proportional(14.));
        });
        let setup = settings.check_model().is_err();
        let (jobs, events) = crate::worker(ctx.clone(), settings.clone());
        let mut app = Self {
            logo: ctx.load_texture("qwen-logo", logo, TextureOptions::LINEAR),
            console: Console::default(),
            page: Page::Chat,
            jobs,
            events,
            saved: settings.clone(),
            local_model: !settings.model_path.is_empty(),
            show_proxy: false,
            draft_settings: settings,
            settings_status: None,
            confirming_restart: false,
            configuring: false,
            sessions: Sessions::load()?,
            view_id: 0,
            rename: None,
            deleting: None,
            save_at: None,
            save_error: None,
            away_from_end: false,
            jump_to_end: true,
            pending: None,
            busy: None,
            running: false,
            runtime: None,
            setup,
            progress: String::new(),
            startup: false,
            focus: true,
        };
        if !setup {
            app.start(Job::Ready, "正在连接本地模型");
        }
        Ok(app)
    }
    fn start(&mut self, job: Job, status: &'static str) {
        self.startup = matches!(job, Job::Ready | Job::Install(_));
        self.progress.clear();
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
            self.sessions
                .current_mut()
                .messages
                .push(Message::new("错误", "后台已停止，请重新启动。"));
        }
    }
    fn submit(&mut self) {
        if self.busy.is_some() || self.pending.is_some() {
            return;
        }
        let text = std::mem::take(&mut self.sessions.current_mut().draft);
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        self.jump_to_end = true;
        let history = self.sessions.current_mut().submit(text);
        self.save_at = Some(Instant::now());
        self.start(Job::Submit(history), "正在生成回复");
    }
    fn receive(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            let messages = &mut self.sessions.current_mut().messages;
            match event {
                Update::Progress(text) => self.progress = text,
                Update::Queries(queries) => {
                    self.busy = Some(if queries.len() == 2 {
                        "正在并行检索 Bing"
                    } else {
                        "正在检索 Bing"
                    });
                    messages.last_mut().unwrap().queries.extend(queries);
                }
                Update::Sources(sources, warnings) => {
                    self.busy = Some("模型正在处理搜索结果");
                    let message = messages.last_mut().unwrap();
                    message.sources.extend(sources);
                    message.notices.extend(warnings);
                }
                Update::Delta(s) => messages.last_mut().unwrap().text.push_str(&s),
                Update::Done(result, secs) => {
                    let startup = std::mem::take(&mut self.startup);
                    self.progress.clear();
                    let configuring = std::mem::take(&mut self.configuring);
                    self.running = false;
                    self.busy = None;
                    self.focus = true;
                    match result {
                        Ok(Output::Installed(settings, info)) => {
                            self.saved = settings.clone();
                            self.draft_settings = settings;
                            self.runtime = Some(info);
                            self.setup = false;
                            self.settings_status = None;
                            self.page = Page::Chat;
                            continue;
                        }
                        Ok(Output::Ready(info)) => {
                            self.runtime = Some(info);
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
                        Err(e) => {
                            if startup {
                                self.runtime = None;
                                if !self.setup {
                                    self.local_model = !self.draft_settings.model_path.is_empty();
                                }
                                self.setup = true;
                                self.settings_status = Some(Err(format!("{e:#}")));
                                continue;
                            }
                            if configuring {
                                self.settings_status = Some(Err(format!("{e:#}")));
                                continue;
                            }
                            if messages.last().is_none_or(|m| m.time.is_some()) {
                                messages.push(Message::new("连接失败", ""));
                            }
                            let m = messages.last_mut().unwrap();
                            m.error = true;
                            m.text.push_str(&format!("\n{e:#}"));
                        }
                        Ok(Output::Review(cmd)) => {
                            messages.last_mut().unwrap().role = "PowerShell".into();
                            messages.last_mut().unwrap().text = cmd.text().into();
                            self.pending = Some(cmd);
                        }
                        Ok(Output::Text(s)) => messages.last_mut().unwrap().text = s,
                        Ok(Output::Streamed) => {}
                    }
                    messages.last_mut().unwrap().time = Some(secs);
                    self.save_at = Some(Instant::now());
                }
            }
        }
    }
    fn session_changed(&mut self) {
        self.rename = None;
        self.deleting = None;
        self.view_id += 1;
        self.focus = true;
        self.jump_to_end = true;
        self.away_from_end = false;
        self.save_at = Some(Instant::now());
    }
    fn session_panel(&mut self, ui: &mut Ui) {
        ui.set_width(ui.available_width());
        let idle = self.pending.is_none() && self.busy.is_none();
        ui.add_enabled_ui(idle, |ui| {
            if primary_sized(
                ui,
                true,
                "\u{e710}   新建会话",
                vec2(ui.available_width(), ROW_HEIGHT),
            )
            .clicked()
            {
                self.sessions.create();
                self.session_changed();
            }
            ui.add_space(12.);
            ui.horizontal(|ui| {
                ui.add_space(4.);
                ui.label(RichText::new("历史会话").small().color(GRAY));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(self.sessions.items.len().to_string())
                            .small()
                            .color(GRAY),
                    );
                });
            });
            ui.spacing_mut().item_spacing.y = 4.;
            let mut selected = None;
            let mut remove = None;
            let mut renamed = None;
            ScrollArea::vertical()
                .id_salt("sessions")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (i, session) in self.sessions.items.iter().enumerate() {
                        let active = self.sessions.active == i;
                        ui.push_id(i, |ui| {
                            let row = Rect::from_min_size(
                                ui.next_widget_position(),
                                vec2(ui.available_width(), ROW_HEIGHT),
                            );
                            let hovered = ui.rect_contains_pointer(row);
                            let tint = if active { GREEN } else { GRAY };
                            ui.painter().rect_filled(
                                row,
                                10.,
                                if active {
                                    MINT
                                } else if hovered {
                                    HOVER
                                } else {
                                    PAPER
                                },
                            );
                            ui.horizontal(|ui| {
                                ui.set_height(ROW_HEIGHT);
                                ui.spacing_mut().item_spacing.x = 0.;
                                let (rect, response) = ui.allocate_exact_size(
                                    vec2(ui.available_width() - 34., ROW_HEIGHT),
                                    Sense::click(),
                                );
                                ui.painter().text(
                                    rect.left_center() + vec2(18., 0.),
                                    Align2::CENTER_CENTER,
                                    if session.draft.is_empty() {
                                        "\u{e8bd}"
                                    } else {
                                        "\u{e70f}"
                                    },
                                    FontId::proportional(15.),
                                    tint,
                                );
                                let mut job = text::LayoutJob::simple_singleline(
                                    session.name().to_owned(),
                                    FontId::proportional(14.),
                                    if active { GREEN } else { INK },
                                );
                                job.wrap =
                                    text::TextWrapping::truncate_at_width(rect.width() - 34.);
                                let galley = ui.painter().layout_job(job);
                                ui.painter().galley(
                                    rect.left_center() + vec2(33., -galley.size().y / 2.),
                                    galley,
                                    INK,
                                );
                                if response
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(session.name())
                                    .clicked()
                                {
                                    selected = Some(i);
                                }
                                ui.scope(|ui| {
                                    ui.spacing_mut().button_padding.x = 8.;
                                    ui.menu_button(RichText::new("\u{e712}").color(tint), |ui| {
                                        ui.spacing_mut().item_spacing = vec2(8., 5.);
                                        ui.set_min_width(108.);
                                        if ui.button("重命名").clicked() {
                                            self.deleting = None;
                                            self.rename = Some((i, session.name().into()));
                                            ui.close_menu();
                                        }
                                        if ui.button(RichText::new("删除").color(RED)).clicked() {
                                            self.rename = None;
                                            self.deleting = Some(i);
                                            ui.close_menu();
                                        }
                                    })
                                    .response
                                    .on_hover_text("会话操作");
                                });
                            });
                            if self.deleting == Some(i) {
                                ui.colored_label(RED, "永久删除此会话？");
                                ui.horizontal(|ui| {
                                    if ui.button("取消").clicked() {
                                        self.deleting = None;
                                    }
                                    if ui.button(RichText::new("确认删除").color(RED)).clicked()
                                    {
                                        remove = Some(i);
                                    }
                                });
                            } else if let Some((index, title)) = &mut self.rename
                                && *index == i
                            {
                                let input = ui.add(
                                    TextEdit::singleline(title)
                                        .char_limit(56)
                                        .desired_width(f32::INFINITY),
                                );
                                let enter =
                                    input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                                let name = title.trim().to_owned();
                                ui.horizontal(|ui| {
                                    if ui.button("取消").clicked() {
                                        self.rename = None;
                                    }
                                    if !name.is_empty() && (ui.button("保存").clicked() || enter)
                                    {
                                        renamed = Some((i, name));
                                    }
                                });
                            }
                        });
                    }
                });
            if let Some(index) = selected {
                self.sessions.active = index;
                self.session_changed();
            }
            if let Some((index, name)) = renamed {
                self.sessions.items[index].title = name;
                self.rename = None;
                self.save_at = Some(Instant::now());
            }
            if let Some(index) = remove {
                let active = index == self.sessions.active;
                self.sessions.delete(index);
                self.deleting = None;
                self.save_at = Some(Instant::now());
                if active {
                    self.session_changed();
                }
            }
        });
    }
    fn setup_page(&mut self, ui: &mut Ui) {
        let compact = ui.ctx().screen_rect().height() < 630.;
        let pad = if compact { 20 } else { 32 };
        Frame::new()
            .fill(Color32::WHITE)
            .stroke(Stroke::new(1., LINE))
            .corner_radius(22)
            .inner_margin(Margin::symmetric(32, pad))
            .shadow(Shadow {
                offset: [0, 6],
                blur: 24,
                spread: 0,
                color: Color32::from_black_alpha(12),
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(12., 8.);
                ui.vertical_centered(|ui| {
                    mark(ui, &self.logo, if compact { 40. } else { 56. });
                    ui.label(heading("准备本地模型").size(if compact { 23. } else { 26. }));
                    ui.label(
                        RichText::new("选择模型来源，助手会自动安装缺少的运行组件。").color(GRAY),
                    );
                });
                ui.add_space(if compact { 4. } else { 14. });
                ui.add_enabled_ui(self.busy.is_none(), |ui| self.setup_options(ui));
                self.setup_action(ui);
            });
    }
    fn setup_options(&mut self, ui: &mut Ui) {
        ui.columns(2, |cols| {
            if setup_choice(
                &mut cols[0],
                !self.local_model,
                "\u{e896}",
                "自动下载",
                "Qwen3 8B  ·  4.61 GB",
            ) {
                self.local_model = false;
                self.settings_status = None;
            }
            if setup_choice(
                &mut cols[1],
                self.local_model,
                "\u{e838}",
                "使用本地模型",
                "选择已有的 GGUF 文件",
            ) {
                self.local_model = true;
                self.settings_status = None;
            }
        });
        if self.local_model {
            ui.horizontal(|ui| {
                setup_field(
                    ui,
                    &mut self.draft_settings.model_path,
                    "填写 GGUF 文件的完整路径",
                    ui.available_width() - 98.,
                );
                if ui.add_sized([84., 38.], Button::new("浏览…")).clicked() {
                    select_model(&mut self.draft_settings, &mut self.settings_status);
                }
            });
        }
        ui.horizontal(|ui| {
            let arrow = if self.show_proxy {
                "\u{e70e}"
            } else {
                "\u{e70d}"
            };
            let proxy = if self.draft_settings.download_proxy.trim().is_empty() {
                "直连"
            } else {
                "已配置"
            };
            if quiet(
                ui,
                true,
                RichText::new(format!("下载代理 · {proxy}   {arrow}"))
                    .size(14.)
                    .color(GRAY),
                vec2(0., 30.),
            )
            .clicked()
            {
                self.show_proxy = !self.show_proxy;
            }
            if !self.local_model {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new("镜像自动测速  ·  SHA-256 校验")
                            .size(13.)
                            .color(GRAY),
                    )
                    .on_hover_text(
                        "比较 Hugging Face 和 HF-Mirror 的实际下载速度，优先使用较快的来源。",
                    );
                });
            }
        });
        if self.show_proxy {
            setup_field(
                ui,
                &mut self.draft_settings.download_proxy,
                "HTTP(S) 代理地址，留空直连",
                ui.available_width(),
            );
        }
    }
    fn setup_action(&mut self, ui: &mut Ui) {
        if let Some(status) = self.busy {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label(if self.progress.is_empty() {
                    status
                } else {
                    &self.progress
                });
            });
        } else {
            if let Some(Err(error)) = &self.settings_status {
                ui.colored_label(RED, error);
            }
            let label = if self.local_model {
                "使用本地模型并启动"
            } else {
                "自动安装并启动"
            };
            let valid = !self.local_model
                || !self
                    .draft_settings
                    .model_path
                    .trim()
                    .trim_matches('"')
                    .trim()
                    .is_empty();
            let start = ui
                .vertical_centered(|ui| {
                    primary_sized(ui, valid, label, vec2(ui.available_width(), 44.))
                })
                .inner;
            if start.clicked() {
                self.settings_status = None;
                let mut settings = self.draft_settings.clone();
                if !self.local_model {
                    settings.model_path.clear();
                }
                settings.trim_fields();
                self.start(Job::Install(settings), "正在准备运行环境");
            }
        }
    }
    fn settings_page(&mut self, ui: &mut Ui) {
        let idle = self.busy.is_none() && self.pending.is_none();
        ui.set_width(ui.available_width());
        ui.label(heading("模型与联网设置"));
        ui.add_space(4.);
        if let Some(info) = &self.runtime {
            runtime_card(ui, info, &self.saved);
            ui.add_space(6.);
        }
        ui.add_enabled_ui(idle && !self.confirming_restart, |ui| {
            ui.spacing_mut().button_padding.y = 3.;
            ui.spacing_mut().item_spacing.y = 6.;
            ui.visuals_mut().selection.bg_fill = GREEN;
            let s = &mut self.draft_settings;
            model_fields(ui, s, &mut self.settings_status, self.runtime.as_ref());
            settings_card(
                ui,
                "推理参数",
                "用于智能助手的模型请求。",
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
        ui.collapsing("运行环境与配置文件", |ui| {
            for (label, path) in [
                ("下次启动引擎", crate::install::engine(self.saved.backend)),
                ("PowerShell", crate::install::powershell()),
                ("设置文件", Settings::path()),
            ] {
                match path {
                    Ok(path) => path_row(ui, label, &path.to_string_lossy()),
                    Err(e) => {
                        ui.colored_label(RED, format!("{label}：{e:#}"));
                    }
                }
            }
        });
    }
    fn settings_actions(&mut self, ui: &mut Ui) {
        let idle = self.busy.is_none() && self.pending.is_none();
        let dirty = self.saved != self.draft_settings;
        if self.confirming_restart {
            ui.colored_label(RED, "重启会中断其他客户端正在使用的本机 8080 模型服务。");
            if self.saved.model_path.is_empty()
                && self.saved.model().is_ok_and(|path| !path.exists())
            {
                ui.label("默认模型不存在。确认后将先自动下载并校验 Qwen3 8B（4.61 GB）。");
            }
            ui.horizontal(|ui| {
                if ui.button("取消").clicked() {
                    self.confirming_restart = false;
                }
                if primary(ui, idle && !dirty, "确认重启模型").clicked_by(PointerButton::Primary)
                {
                    self.confirming_restart = false;
                    self.settings_status = None;
                    self.runtime = None;
                    self.start(Job::Restart, "重启模型中…");
                }
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                if primary(ui, idle && dirty, "保存设置").clicked() {
                    self.draft_settings.trim_fields();
                    if self.setup {
                        self.local_model = !self.draft_settings.model_path.is_empty();
                    }
                    self.settings_status = None;
                    self.start(Job::Save(self.draft_settings.clone()), "正在保存…");
                }
                if action(ui, idle && !dirty && !self.setup, Button::new("重启模型"))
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
        let hint = "输入消息，或描述要完成的任务…";
        let mut send = false;
        let mut focused = false;
        let composer = Frame::new()
            .fill(Color32::WHITE)
            .shadow(epaint::Shadow {
                offset: [0, 4],
                blur: 22,
                spread: 0,
                color: Color32::from_rgba_unmultiplied(22, 58, 55, 18),
            })
            .stroke(Stroke::new(1., Color32::from_rgb(207, 217, 220)))
            .corner_radius(18)
            .inner_margin(Margin::symmetric(16, 12))
            .show(ui, |ui| {
                let w = ui.available_width();
                let draft = &mut self.sessions.current_mut().draft;
                ScrollArea::vertical()
                    .id_salt("input")
                    .max_height(90.)
                    .show(ui, |ui| {
                        ui.set_width(w);
                        let response = ui.add(
                            TextEdit::multiline(draft)
                                .id_salt(("draft", self.view_id))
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
                        if response.changed() {
                            self.save_at = Some(Instant::now() + Duration::from_millis(600));
                        }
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
                    ui.set_height(NAV_HEIGHT);
                    if let Some(status) = self.busy {
                        ui.spinner();
                        ui.label(RichText::new(status).small().color(GRAY));
                    } else if self.pending.is_some() {
                        ui.colored_label(RED, "请核对上方命令");
                    } else {
                        Frame::new()
                            .fill(PAPER)
                            .corner_radius(8)
                            .inner_margin(Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.label(RichText::new("\u{e950}   本地模型").size(14.).color(INK))
                                    .on_hover_text("llama.cpp  ·  本地模型");
                            });
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        send |= primary(
                            ui,
                            self.busy.is_none()
                                && self.pending.is_none()
                                && !draft.trim().is_empty(),
                            "发送  \u{e724}",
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
        if send {
            self.submit()
        }
    }
    fn conversation(&mut self, ui: &mut Ui) {
        ui.set_width(ui.available_width());
        if self.sessions.current().messages.is_empty() {
            let compact = ui.available_height() < 380.;
            ui.add_space(
                ((ui.available_height() - if compact { 198. } else { 278. }) * 0.47).max(0.),
            );
            ui.vertical_centered(|ui| {
                if !compact {
                    mark(ui, &self.logo, 60.);
                    ui.add_space(6.);
                }
                ui.label(
                    RichText::new("今天想做什么？")
                        .size(if compact { 22. } else { 25. })
                        .family(markdown::bold_family()),
                );
                ui.label(RichText::new(TOOL_HINT).size(14.).color(GRAY))
                    .on_hover_text(if self.saved.proxy.is_empty() {
                        "搜索：直连（不使用代理）".into()
                    } else {
                        format!("搜索代理：{}", self.saved.proxy)
                    });
                ui.add_space(if compact { 8. } else { 16. });
                ui.spacing_mut().item_spacing.x = 12.;
                let examples = [
                    (
                        "本机操作",
                        "列出桌面文件",
                        "\u{e756}",
                        Color32::from_rgb(56, 105, 186),
                    ),
                    (
                        "联网搜索",
                        "查找 PowerShell 7 安装指南",
                        "\u{e774}",
                        Color32::from_rgb(124, 85, 184),
                    ),
                    ("日常问答", "如何整理下载目录？", "\u{e8bd}", GREEN),
                ];
                let width = ui.available_width().min(704.);
                ui.allocate_ui_with_layout(
                    vec2(width, 100.),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        let card_width = (width - 2. * ui.spacing().item_spacing.x) / 3.;
                        for (title, example, glyph, tint) in examples {
                            let (rect, response) =
                                ui.allocate_exact_size(vec2(card_width, 100.), Sense::click());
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
                                14.,
                                if response.is_pointer_button_down_on() {
                                    PRESSED
                                } else if emphasized {
                                    Color32::WHITE.lerp_to_gamma(tint, 0.08)
                                } else {
                                    Color32::WHITE.lerp_to_gamma(tint, 0.035)
                                },
                                Stroke::new(
                                    1.,
                                    if emphasized {
                                        tint
                                    } else {
                                        Color32::WHITE.lerp_to_gamma(tint, 0.16)
                                    },
                                ),
                                StrokeKind::Inside,
                            );
                            let icon = rect.min + vec2(28., 28.);
                            p.rect_filled(
                                Rect::from_center_size(icon, Vec2::splat(28.)),
                                8.,
                                Color32::WHITE.lerp_to_gamma(tint, 0.12),
                            );
                            p.text(
                                rect.min + vec2(50., 28.),
                                Align2::LEFT_CENTER,
                                title,
                                FontId::new(14., markdown::bold_family()),
                                tint,
                            );
                            p.text(
                                icon,
                                Align2::CENTER_CENTER,
                                glyph,
                                FontId::proportional(16.),
                                tint,
                            );
                            p.text(
                                rect.right_top() + vec2(-21., 28.),
                                Align2::CENTER_CENTER,
                                "\u{e74a}",
                                FontId::proportional(13.),
                                if emphasized { tint } else { GRAY },
                            );
                            let text = p.layout(
                                example.into(),
                                FontId::proportional(14.),
                                GRAY,
                                card_width - 28.,
                            );
                            p.galley(rect.min + vec2(14., 52.), text, GRAY);
                            if response
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text("填入输入框，不会自动发送")
                                .clicked()
                            {
                                self.sessions.current_mut().draft = example.into();
                                self.save_at = Some(Instant::now());
                                self.focus = true;
                            }
                        }
                    },
                );
            });
        }
        let jump = std::mem::take(&mut self.jump_to_end);
        for (index, m) in self.sessions.current().messages.iter().enumerate() {
            ui.push_id(index, |ui| m.show(ui, &self.logo));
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
                            self.sessions
                                .current_mut()
                                .messages
                                .last_mut()
                                .unwrap()
                                .rejected = true;
                            self.save_at = Some(Instant::now());
                            self.jump_to_end = true;
                            self.focus = true;
                        } else if primary(ui, true, "仅执行这一次")
                            .clicked_by(PointerButton::Primary)
                        {
                            let cmd = self.pending.take().unwrap();
                            self.sessions
                                .current_mut()
                                .messages
                                .push(Message::new("执行结果", ""));
                            self.save_at = Some(Instant::now());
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

fn setup_choice(ui: &mut Ui, selected: bool, icon: &str, title: &str, detail: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 84.), Sense::click());
    let hover = response.hovered() || response.has_focus();
    let painter = ui.painter();
    let fill = if selected {
        Color32::from_rgb(239, 250, 246)
    } else if hover {
        PAPER
    } else {
        Color32::WHITE
    };
    let stroke = if selected || hover { GREEN } else { LINE };
    painter.rect(
        rect,
        14,
        fill,
        Stroke::new(if selected { 1.6 } else { 1. }, stroke),
        StrokeKind::Inside,
    );
    let center = rect.left_center() + vec2(34., 0.);
    painter.circle_filled(center, 20., if selected { MINT } else { PAPER });
    painter.text(
        center,
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional(21.),
        if selected { GREEN } else { GRAY },
    );
    painter.text(
        center + vec2(32., -12.),
        Align2::LEFT_CENTER,
        title,
        FontId::new(16., markdown::bold_family()),
        INK,
    );
    painter.text(
        center + vec2(32., 13.),
        Align2::LEFT_CENTER,
        detail,
        FontId::proportional(13.),
        GRAY,
    );
    let dot = rect.right_top() + vec2(-20., 21.);
    painter.circle_stroke(
        dot,
        7.,
        Stroke::new(
            1.4,
            if selected {
                GREEN
            } else {
                Color32::from_rgb(185, 195, 203)
            },
        ),
    );
    if selected {
        painter.circle_filled(dot, 4., GREEN);
    }
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::RadioButton, ui.is_enabled(), selected, title)
    });
    response.clicked()
}

fn setup_field(ui: &mut Ui, value: &mut String, hint: &str, width: f32) {
    let field = Frame::new()
        .fill(Color32::WHITE)
        .stroke(Stroke::new(1., LINE))
        .inner_margin(Margin::symmetric(12, 9))
        .corner_radius(9)
        .show(ui, |ui| {
            ui.add(
                TextEdit::singleline(value)
                    .frame(false)
                    .desired_width(width - 26.)
                    .hint_text(RichText::new(hint).color(GRAY)),
            )
        });
    field_outline(ui, field.response.rect, 9, field.inner.has_focus());
}

fn pick_model() -> anyhow::Result<Option<String>> {
    use winapi::um::{commdlg::*, winuser::GetActiveWindow};
    let mut buffer = vec![0u16; 32768];
    let filter = crate::wide("GGUF (*.gguf)\0*.gguf\0");
    // The dialog borrows both UTF-16 buffers for this synchronous call.
    let mut dialog: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    dialog.hwndOwner = unsafe { GetActiveWindow() };
    dialog.lpstrFilter = filter.as_ptr();
    dialog.lpstrFile = buffer.as_mut_ptr();
    dialog.nMaxFile = buffer.len() as u32;
    dialog.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        let error = unsafe { CommDlgExtendedError() };
        anyhow::ensure!(error == 0, "无法打开模型选择窗口（{error}）");
        return Ok(None);
    }
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Ok(Some(String::from_utf16(&buffer[..end])?))
}

fn select_model(s: &mut Settings, status: &mut Option<Result<String, String>>) {
    match pick_model() {
        Ok(Some(path)) => {
            s.model_path = path;
            *status = None;
        }
        Ok(None) => {}
        Err(e) => *status = Some(Err(format!("{e:#}"))),
    }
}

fn path_row(ui: &mut Ui, label: &str, path: &str) {
    ui.horizontal_top(|ui| {
        ui.add_sized(
            [94., 24.],
            Label::new(RichText::new(label).size(14.).color(GRAY)),
        );
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if quiet(
                ui,
                true,
                RichText::new("\u{e8c8}").color(GREEN).size(16.),
                vec2(32., 24.),
            )
            .on_hover_text("复制完整路径")
            .clicked()
            {
                copy_text(ui.ctx(), path.to_owned());
            }
            ui.vertical(|ui| {
                ui.add_space(2.);
                ui.add(
                    Label::new(RichText::new(path).size(14.).color(INK))
                        .wrap()
                        .selectable(true),
                );
            });
        });
    });
}

fn runtime_card(ui: &mut Ui, info: &RuntimeInfo, saved: &Settings) {
    let mut values = vec![];
    if let Some(device) = &info.device {
        values.push(if device == "none" {
            "CPU".to_owned()
        } else {
            device.clone()
        });
    }
    if let Some(quant) = &info.quantization {
        values.push(quant.clone());
    }
    values.push(format!("上下文 {}", info.context));
    if let Some(threads) = info.threads {
        values.push(format!("{threads} 线程"));
    }
    if let Some(layers) = info.gpu_layers {
        values.push(format!("GPU 层参数 {layers}"));
    }
    Frame::new()
        .fill(Color32::from_rgb(239, 250, 246))
        .corner_radius(14)
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(heading("当前运行").size(15.).color(GREEN));
                ui.label(RichText::new(values.join("  ·  ")).size(14.).color(INK));
            });
            ui.add_space(4.);
            path_row(ui, "模型文件", &info.model);
            path_row(ui, "推理引擎", &info.engine);
            if let Ok(path) = saved.model() {
                let changed = path != std::path::Path::new(&info.model);
                let layers = if saved.backend == Backend::Cpu {
                    0
                } else {
                    saved.gpu_layers
                };
                if changed
                    || saved.context != info.context
                    || info.threads.is_some_and(|n| n != saved.threads)
                    || info.gpu_layers.is_some_and(|n| n != layers)
                    || info
                        .device
                        .as_deref()
                        .is_some_and(|d| d != saved.backend.device())
                {
                    ui.separator();
                    ui.label(
                        RichText::new("已保存的启动设置与当前运行不同，重启模型后生效。")
                            .color(GREEN)
                            .size(14.),
                    );
                    if changed {
                        path_row(ui, "下次启动模型", &path.to_string_lossy());
                    }
                }
            }
        });
}

fn model_fields(
    ui: &mut Ui,
    s: &mut Settings,
    status: &mut Option<Result<String, String>>,
    runtime: Option<&RuntimeInfo>,
) {
    settings_card(
        ui,
        "模型来源",
        "保存后重启模型即可切换，不移动或删除现有文件。",
        |ui| {
            let auto = s.model_path.is_empty();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if auto {
                        "自动查找默认模型"
                    } else {
                        "自定义 GGUF"
                    })
                    .color(GREEN)
                    .size(14.),
                );
                if !auto && ui.link("切回默认模型").clicked() {
                    s.model_path.clear();
                }
            });
            ui.horizontal(|ui| {
                setup_field(
                    ui,
                    &mut s.model_path,
                    "输入 GGUF 文件的完整路径，留空使用默认模型",
                    ui.available_width() - 98.,
                );
                if ui.add_sized([84., 38.], Button::new("浏览…")).clicked() {
                    select_model(s, status);
                }
            });
            if s.model_path.is_empty() {
                match s.model() {
                    Ok(path)
                        if runtime.is_none_or(|info| path != std::path::Path::new(&info.model)) =>
                    {
                        path_row(ui, "默认路径", &path.to_string_lossy())
                    }
                    Ok(_) => {}
                    Err(e) => {
                        ui.colored_label(RED, format!("{e:#}"));
                    }
                }
            }
            ui.label(
                RichText::new("下载代理（可选，仅用于安装，留空直连）")
                    .small()
                    .color(GRAY),
            );
            setup_field(
                ui,
                &mut s.download_proxy,
                "直连（不使用代理）",
                ui.available_width(),
            );
        },
    );
}

fn settings_card(ui: &mut Ui, title: &str, hint: &str, fields: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(PAPER)
        .inner_margin(14)
        .corner_radius(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(title)
                    .family(markdown::bold_family())
                    .size(15.),
            );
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
    primary_sized(ui, enabled, text, vec2(88., NAV_HEIGHT))
}
fn primary_sized(ui: &mut Ui, enabled: bool, text: &str, size: Vec2) -> Response {
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.inactive.weak_bg_fill = GREEN;
        widgets.hovered.weak_bg_fill = Color32::from_rgb(0, 113, 87);
        widgets.active.weak_bg_fill = Color32::from_rgb(0, 91, 71);
        action(
            ui,
            enabled,
            Button::new(RichText::new(text).color(Color32::WHITE))
                .min_size(size)
                .corner_radius(10),
        )
    })
    .inner
}
impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.receive();
        let closing = ctx.input(|i| i.viewport().close_requested());
        if closing || self.save_at.is_some_and(|at| at <= Instant::now()) {
            self.save_at = None;
            self.save_error = self
                .sessions
                .save()
                .err()
                .map(|e| format!("会话保存失败：{e:#}"));
        }
        if closing && (self.running || self.save_error.is_some()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        if let Some(error) = &self.save_error {
            TopBottomPanel::top("session_error").show(ctx, |ui| {
                ui.colored_label(RED, error);
                ui.horizontal(|ui| {
                    if ui.button("重试保存").clicked() {
                        self.save_at = Some(Instant::now());
                        ctx.request_repaint();
                    }
                    if !self.running && ui.button("放弃未保存的更改并退出").clicked() {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                });
            });
        }
        let panel = Frame::new()
            .fill(Color32::WHITE)
            .inner_margin(Margin::symmetric(24, 18));
        TopBottomPanel::top("workspace")
            .frame(
                Frame::new()
                    .fill(Color32::WHITE)
                    .inner_margin(Margin::symmetric(18, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let wide = ctx.screen_rect().width() >= 900.;
                    if wide {
                        ui.allocate_ui_with_layout(
                            vec2(204., NAV_HEIGHT),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                mark(ui, &self.logo, 34.);
                                ui.label(
                                    RichText::new("Qwen 轻助手")
                                        .family(markdown::bold_family())
                                        .size(17.),
                                );
                            },
                        );
                        ui.add_space(
                            (ui.max_rect().left() + 228. - ui.next_widget_position().x).max(0.),
                        );
                    }
                    for (page, title) in [
                        (Page::Chat, "\u{e945}   智能助手"),
                        (Page::Console, "\u{e756}   运行控制台"),
                        (Page::Settings, "\u{e713}   设置"),
                    ] {
                        let active = self.page == page;
                        let label =
                            RichText::new(title)
                                .size(14.)
                                .color(if active { GREEN } else { GRAY });
                        let tab = ui
                            .scope(|ui| {
                                ui.visuals_mut().widgets.inactive.weak_bg_fill =
                                    if active { MINT } else { Color32::TRANSPARENT };
                                ui.add(
                                    Button::new(label)
                                        .min_size(vec2(80., NAV_HEIGHT))
                                        .corner_radius(10),
                                )
                            })
                            .inner;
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
                                self.busy.is_none() && self.pending.is_none() && !self.setup,
                                RichText::new(if self.runtime.is_some() {
                                    "●  在线  \u{e72c}"
                                } else {
                                    "○ 未连接  \u{e72c}"
                                })
                                .size(14.)
                                .color(if self.runtime.is_some() { GREEN } else { GRAY }),
                                vec2(94., 34.),
                            )
                            .on_hover_text("重新连接 127.0.0.1:8080")
                            .clicked()
                            {
                                self.runtime = None;
                                self.start(Job::Ready, "正在连接本地模型");
                            }
                            if !self.setup
                                && quiet(
                                    ui,
                                    self.busy.is_none() && self.pending.is_none(),
                                    RichText::new("\u{e74d}   清空对话").size(14.).color(GRAY),
                                    vec2(96., 34.),
                                )
                                .on_hover_text("只清空当前会话的消息和草稿")
                                .clicked()
                            {
                                *self.sessions.current_mut() = Session::default();
                                self.session_changed();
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
        if !(self.progress.is_empty() || self.setup && self.page == Page::Chat) {
            TopBottomPanel::bottom("installation").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spinner();
                    ui.label(&self.progress);
                });
            });
        }
        if self.setup && self.page == Page::Chat {
            CentralPanel::default()
                .frame(panel.fill(PAPER))
                .show(ctx, |ui| {
                    let extra = if self.local_model { 48. } else { 0. }
                        + if self.show_proxy { 48. } else { 0. };
                    let card_height = if ctx.screen_rect().height() < 630. {
                        334.
                    } else {
                        388.
                    };
                    let top = ((ui.available_height() - card_height - extra) / 2.).max(0.);
                    ScrollArea::vertical().show(ui, |ui| {
                        ui.add_space(top);
                        let inset = ((ui.available_width() - 646.) / 2.).max(0.);
                        centered(ui, inset, |ui| self.setup_page(ui));
                    });
                });
            return;
        }
        if self.page == Page::Settings {
            TopBottomPanel::bottom("settings-actions")
                .frame(
                    Frame::new()
                        .fill(Color32::WHITE)
                        .inner_margin(Margin::symmetric(24, 10))
                        .stroke(Stroke::new(1., LINE)),
                )
                .show(ctx, |ui| self.settings_actions(ui));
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
        SidePanel::left("history")
            .resizable(false)
            .exact_width(if ctx.screen_rect().width() < 900. {
                184.
            } else {
                228.
            })
            .frame(
                Frame::new()
                    .fill(PAPER)
                    .inner_margin(Margin::symmetric(12, 16)),
            )
            .show(ctx, |ui| self.session_panel(ui));
        let inset =
            ((ctx.available_rect().width() - 812.) / 2.).max(if ctx.screen_rect().width() < 900. {
                20.
            } else {
                32.
            });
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
                        .id_salt(("conversation", self.view_id))
                        .animated(!self.jump_to_end)
                        .stick_to_bottom(self.busy.is_some() || self.jump_to_end)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.push_id(self.view_id, |ui| self.conversation(ui))
                        });
                    let remaining =
                        scroll.content_size.y - scroll.inner_rect.height() - scroll.state.offset.y;
                    let away = remaining > 24.;
                    if self.away_from_end != away {
                        self.away_from_end = away;
                        ctx.request_repaint();
                    }
                });
            });
        if let Some(at) = self.save_at {
            ctx.request_repaint_after(at.saturating_duration_since(Instant::now()));
        }
    }
}

fn centered(ui: &mut Ui, inset: f32, content: impl FnOnce(&mut Ui)) {
    let rect = ui.available_rect_before_wrap().shrink2(vec2(inset, 0.));
    ui.scope_builder(UiBuilder::new().max_rect(rect), content);
}
