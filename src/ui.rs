mod catalog;
mod chat;
mod preferences;

use crate::{
    Update,
    agent::{Preview, RuntimeInfo, source_text},
    attachment::{Attachment, LIMIT},
    console::{self, Console},
    harness::{Job, Output},
    sessions::{Message, Session, Sessions},
    settings::{Backend, Model, Settings, local_models},
};
use gpui_kit::{
    assets::IconName as Glyph,
    component::{
        button::*,
        dialog::DialogButtonProps,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        scroll::{ScrollableElement, ScrollbarAxis, ScrollbarMode},
        text::TextView,
        *,
    },
    prelude::*,
    *,
};
use preferences::Fields;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::Duration,
};

const INK: u32 = 0x1b3031;
const MUTED: u32 = 0x657478;
const JADE: u32 = 0x007b64;
const TINT: u32 = 0xe2f4ed;
const LINE: u32 = 0xe0e8e6;
const PAPER: u32 = 0xf6f9f8;
const WHITE: u32 = 0xffffff;
const RED: u32 = 0xaf382f;
const CHAT: &str =
    "M6 4H18Q21 4 21 7V15Q21 18 18 18H10L4 21V18Q3 17 3 15V7Q3 4 6 4ZM8 9H16M8 13H13";
const CUBE: &str = "M12 2L22 7.5V16.5L12 22L2 16.5V7.5ZM2 7.5L12 13L22 7.5M12 13V22M7 5L17 10";
const TERMINAL: &str =
    "M4 5H20Q22 5 22 7V18Q22 20 20 20H4Q2 20 2 18V7Q2 5 4 5ZM6 9L9 12L6 15M12 15H17";
const SLIDERS: &str =
    "M3 5H8M12 5H21M3 12H14M18 12H21M3 19H6M10 19H21M8 3H12V7H8ZM14 10H18V14H14ZM6 17H10V21H6Z";

fn symbol(path: &str, color: u32) -> Svg {
    let data = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24"><path d="{path}" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
    );
    svg()
        .data(data.as_bytes())
        .size(px(17.))
        .text_color(rgb(color))
}
fn row() -> Div {
    div().flex().items_center().gap_2()
}
fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn strong() -> Div {
    div().font_weight(FontWeight::SEMIBOLD)
}
fn note() -> Div {
    div().text_size(px(13.)).text_color(rgb(MUTED))
}
fn badge(text: &'static str, active: bool) -> Div {
    note()
        .flex_shrink_0()
        .px_2()
        .py_1()
        .rounded_md()
        .bg(rgb(if active { TINT } else { PAPER }))
        .text_color(rgb(if active { JADE } else { MUTED }))
        .child(text)
}
fn card() -> Div {
    col()
        .flex_shrink_0()
        .gap_3()
        .p_4()
        .rounded_xl()
        .bg(rgb(WHITE))
        .border_1()
        .border_color(rgb(LINE))
}
fn button(id: impl Into<ElementId>, enabled: bool) -> Button {
    Button::new(id)
        .disabled(!enabled)
        .when(enabled, |b| b.cursor_pointer())
}
fn buttons(label: &'static str) -> DialogButtonProps {
    DialogButtonProps::default()
        .show_cancel(true)
        .cancel_text("取消")
        .ok_text(label)
}
fn dialog_title(icon: &str, title: &'static str, color: u32) -> Div {
    row()
        .gap_3()
        .pb_2()
        .child(
            row()
                .size_9()
                .rounded_lg()
                .justify_center()
                .bg(rgb(if color == RED { 0xffeeeb } else { TINT }))
                .child(symbol(icon, color)),
        )
        .child(
            strong()
                .text_size(px(18.))
                .text_color(rgb(INK))
                .child(title),
        )
}
fn dialog_path(path: String) -> Div {
    col()
        .rounded_lg()
        .bg(rgb(PAPER))
        .p_3()
        .gap_1()
        .child(
            strong().text_size(px(14.)).text_color(rgb(INK)).child(
                Path::new(&path)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            ),
        )
        .child(
            note()
                .max_h(px(104.))
                .overflow_y_scrollbar()
                .child(label::Label::new(path).selectable(true)),
        )
}
fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn field(value: &str, hint: &'static str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .default_value(value.to_owned())
            .placeholder(hint)
    })
}

#[derive(PartialEq, Clone, Copy)]
enum Page {
    Chat,
    Models,
    Discover,
    Downloads,
    Console,
    Settings,
}
#[derive(Clone, Copy, PartialEq)]
enum Section {
    Runtime,
    Inference,
    Network,
}

struct Studio {
    logo: Arc<Image>,
    page: Page,
    section: Section,
    jobs: mpsc::Sender<Job>,
    busy: Option<&'static str>,
    turn: bool,
    stop: Option<async_channel::Sender<()>>,
    stopping: bool,
    progress: String,
    error: Option<String>,
    notice: Option<String>,
    runtime: Option<RuntimeInfo>,
    setup: bool,
    saved: Settings,
    fields: Fields,
    hub: catalog::Hub,
    installed: Vec<PathBuf>,
    scan_task: Option<Task<()>>,
    local_only: bool,
    sessions: Sessions,
    save_task: Option<Task<()>>,
    save_error: Option<String>,
    input: Entity<TextareaState>,
    pending: Option<Preview>,
    scroll: ScrollHandle,
    session_menu: Option<usize>,
    sources: Option<usize>,
    console: Console,
    log_scroll: ScrollHandle,
    filter: Entity<InputState>,
}

impl Studio {
    fn new(
        settings: Settings,
        sessions: Sessions,
        logo: Arc<Image>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let setup = settings.check_model().is_err();
        let (jobs, events) = crate::worker(settings.clone());
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 5)
                .submit_on_enter(true)
                .placeholder("输入消息，或粘贴、拖入图片…")
                .default_value(sessions.current().draft.clone())
        });
        cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
                InputEvent::Change => {
                    let text = input.read(cx).value().to_string();
                    if this.sessions.current().draft != text {
                        this.sessions.current_mut().draft = text;
                        this.defer_save(cx);
                    }
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
        let filter = field("", "筛选日志，例如 OpenCL、eval time", window, cx);
        cx.subscribe(&filter, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(event) = events.recv().await {
                if view
                    .update_in(cx, |this, window, cx| this.receive(event, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                if view
                    .update(cx, |this, cx| {
                        if this.page == Page::Console
                            && !this.console.paused
                            && this.console.refresh()
                        {
                            this.log_scroll.scroll_to_bottom();
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.observe_keystrokes(|this, event, _, cx| {
            if event.keystroke.key == "escape" && this.page == Page::Chat {
                this.reject(cx);
            }
        })
        .detach();
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            weak.update(cx, |this, cx| {
                if this.busy.is_some() {
                    this.error = Some("请等待当前任务完成后再退出。".into());
                    cx.notify();
                    return false;
                }
                this.persist(cx);
                this.save_error.is_none()
            })
            .unwrap_or(true)
        });
        let (hub, error) = catalog::Hub::new(window, cx);
        let mut this = Self {
            logo,
            jobs,
            setup,
            page: if setup { Page::Models } else { Page::Chat },
            section: Section::Runtime,
            busy: None,
            turn: false,
            stop: None,
            stopping: false,
            progress: String::new(),
            error,
            notice: None,
            runtime: None,
            fields: Fields::new(&settings, window, cx),
            hub,
            saved: settings,
            installed: vec![],
            scan_task: None,
            local_only: false,
            sessions,
            save_task: None,
            save_error: None,
            input,
            pending: None,
            scroll: ScrollHandle::new(),
            session_menu: None,
            sources: None,
            console: Console::default(),
            log_scroll: ScrollHandle::new(),
            filter,
        };
        this.scroll.scroll_to_bottom();
        this.scan(cx);
        if !setup {
            this.start(Job::Ready, "正在连接本地模型", cx);
        }
        this
    }
    fn idle(&self) -> bool {
        self.busy.is_none() && self.pending.is_none()
    }
    fn vision(&self) -> bool {
        self.runtime.as_ref().is_some_and(|r| r.vision)
    }
    fn scan(&mut self, cx: &mut Context<Self>) {
        let settings = self.fields.directories(&self.saved, cx);
        let current = self.runtime.as_ref().map(|r| r.model.clone());
        let work = cx
            .background_executor()
            .spawn(async move { local_models(&settings, current.as_deref()) });
        self.scan_task = Some(cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |this, cx| {
                match result {
                    Ok(paths) => this.installed = paths,
                    Err(e) => this.error = Some(format!("读取模型目录失败：{e:#}")),
                }
                cx.notify();
            });
        }));
    }
    fn navigate(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = if self.setup && page == Page::Chat {
            Page::Models
        } else {
            page
        };
        self.session_menu = None;
        self.notice = None;
        if self.page == Page::Models {
            self.scan(cx);
        }
        if page == Page::Chat {
            self.scroll.scroll_to_bottom();
        }
        cx.notify();
    }
    fn persist(&mut self, cx: &mut Context<Self>) {
        self.save_error = self
            .sessions
            .save()
            .err()
            .map(|e| format!("会话保存失败：{e:#}"));
        cx.notify();
    }
    fn defer_save(&mut self, cx: &mut Context<Self>) {
        self.save_task = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(600))
                .await;
            let _ = view.update(cx, |this, cx| this.persist(cx));
        }));
    }
    fn copy(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.notice = Some("已复制".into());
        cx.notify();
    }
    fn start(&mut self, job: Job, label: &'static str, cx: &mut Context<Self>) {
        if !self.idle() {
            return;
        }
        self.error = None;
        self.notice = None;
        self.progress.clear();
        self.turn = matches!(job, Job::Submit(..) | Job::Run(_));
        if self.jobs.send(job).is_err() {
            self.stop = None;
            self.error = Some("后台已停止，请重新启动。".into());
        } else {
            self.busy = Some(label);
        }
        cx.notify();
    }
    fn receive(&mut self, event: Update, window: &mut Window, cx: &mut Context<Self>) {
        if self.stopping && !matches!(event, Update::Done(..)) {
            return;
        }
        let last = self.sessions.current_mut().messages.last_mut();
        match event {
            Update::Restarting => {
                self.runtime = None;
                self.progress = "正在重启本地模型…".into();
            }
            Update::Progress(s) => self.progress = s,
            Update::Queries(q) => {
                self.busy = Some("正在联网搜索");
                let msg = last.expect("active turn");
                msg.queries.extend(q);
                msg.tokens_per_second = None;
            }
            Update::Sources(s, w) => {
                self.busy = Some("正在整理搜索结果");
                let msg = last.expect("active turn");
                msg.sources.extend(s);
                msg.notices.extend(w);
            }
            Update::Delta(text, rate) => {
                let msg = last.expect("active turn");
                if !text.is_empty() {
                    msg.timestamp.get_or_insert_with(Message::local_time);
                }
                msg.text.push_str(&text);
                if let Some(rate) = rate {
                    msg.tokens_per_second = Some(rate);
                }
            }
            Update::Done(result, secs) => {
                self.stop = None;
                let stopped = std::mem::take(&mut self.stopping);
                self.busy = None;
                self.progress.clear();
                if self.turn {
                    let msg = last.expect("active turn");
                    match result {
                        _ if stopped => {
                            msg.stopped = true;
                            msg.notices.push("已停止生成".into());
                        }
                        Ok(Output::Review(cmd)) => {
                            msg.role = "PowerShell".into();
                            msg.text = cmd.text().into();
                            self.pending = Some(cmd);
                            self.page = Page::Chat;
                        }
                        Ok(Output::Streamed) => {}
                        Ok(Output::Text(text)) => msg.text = text,
                        Err(e) => {
                            msg.error = true;
                            if msg.role == "智能助手" {
                                msg.notices.push(format!("{e:#}"));
                            } else {
                                msg.text.push_str(&format!("\n{e:#}"));
                            }
                        }
                        _ => unreachable!("turn output"),
                    }
                    msg.timestamp.get_or_insert_with(Message::local_time);
                    msg.time = Some(secs);
                    self.persist(cx);
                } else {
                    match result {
                        Ok(Output::Ready(info)) => {
                            self.runtime = Some(info);
                            self.setup = false;
                            self.scan(cx);
                        }
                        Ok(Output::Installed(s, info)) => {
                            self.runtime = Some(info);
                            self.fields.switched(&self.saved, &s, window, cx);
                            self.saved = *s;
                            self.setup = false;
                            self.navigate(Page::Chat, cx);
                            self.scan(cx);
                        }
                        Ok(Output::Saved {
                            settings,
                            directories_only,
                        }) => {
                            self.saved = settings;
                            if directories_only {
                                self.notice = Some("目录已保存，已启动的模型不受影响。".into());
                            } else {
                                self.fields = Fields::new(&self.saved, window, cx);
                                self.notice = Some("设置已保存，启动参数在重启模型后生效。".into());
                            }
                            self.scan(cx);
                        }
                        Err(e) => {
                            if self.runtime.is_none() {
                                self.navigate(Page::Models, cx);
                            }
                            self.error = Some(format!("{e:#}"));
                        }
                        _ => unreachable!("configuration output"),
                    }
                }
            }
        }
        if self.turn && (self.pending.is_some() || !self.away()) {
            self.scroll.scroll_to_bottom();
        }
        cx.notify();
    }
    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let mut side = col()
            .w(px(212.))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(PAPER))
            .border_r_1()
            .border_color(rgb(LINE))
            .p_4()
            .gap_2()
            .child(
                row()
                    .h(px(48.))
                    .gap_3()
                    .pl_1()
                    .child(img(self.logo.clone()).size(px(34.)))
                    .child(strong().text_size(px(17.)).child("Lite Studio")),
            )
            .child(
                button("new", self.idle() && !self.setup)
                    .primary()
                    .icon(Glyph::Plus)
                    .label("新建对话")
                    .w_full()
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.idle() {
                            this.sessions.create();
                            this.session_changed(window, cx);
                        }
                    })),
            );
        for (page, icon, title) in [
            (Page::Chat, CHAT, "对话"),
            (Page::Models, CUBE, "模型管理"),
            (Page::Console, TERMINAL, "运行控制台"),
            (Page::Settings, SLIDERS, "设置"),
        ] {
            let active = page == self.page
                || (page == Page::Models && matches!(self.page, Page::Discover | Page::Downloads));
            side = side.child(
                row()
                    .id(title)
                    .flex_shrink_0()
                    .h(px(38.))
                    .px_3()
                    .gap_3()
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(rgb(if active { TINT } else { PAPER }))
                    .text_color(rgb(if active { JADE } else { MUTED }))
                    .hover(|s| s.bg(rgb(0xe7efed)))
                    .child(symbol(icon, if active { JADE } else { MUTED }))
                    .child(strong().child(title))
                    .on_click(cx.listener(move |this, _, _, cx| this.navigate(page, cx))),
            );
        }
        side.child(self.history(cx)).child(
            row()
                .pt_3()
                .border_t_1()
                .border_color(rgb(LINE))
                .child(badge(
                    if self.runtime.is_some() {
                        "●  本地在线"
                    } else {
                        "○  未连接"
                    },
                    self.runtime.is_some(),
                ))
                .child(
                    button("connect", self.idle() && !self.setup)
                        .small()
                        .ghost()
                        .label("重连")
                        .on_click(
                            cx.listener(|this, _, _, cx| {
                                this.start(Job::Ready, "正在重新连接", cx)
                            }),
                        ),
                ),
        )
    }
    fn log_page(&self, cx: &mut Context<Self>) -> Div {
        let query = self.filter.read(cx).value().trim().to_lowercase();
        let lines: Vec<_> = self
            .console
            .text
            .lines()
            .filter(|l| query.is_empty() || l.to_lowercase().contains(&query))
            .collect();
        let text = lines.join("\n");
        let mut body = col()
            .id("log")
            .flex_1()
            .min_h_0()
            .overflow_scroll()
            .track_scroll(&self.log_scroll)
            .rounded_lg()
            .bg(rgb(0x17212b))
            .p_3()
            .text_color(rgb(0xd3e1ed))
            .font_family("Consolas")
            .text_size(px(13.));
        if lines.is_empty() {
            body = body.child(
                self.console
                    .error
                    .clone()
                    .unwrap_or_else(|| "没有匹配的日志".into()),
            );
        }
        for line in lines {
            body = body.child(
                div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_color(rgb(console::log_color(line).unwrap_or(0xd3e1ed)))
                    .child(line.to_owned()),
            );
        }
        col()
            .flex_1()
            .h_full()
            .p_6()
            .gap_4()
            .child(
                row()
                    .child(strong().text_xl().child("运行控制台"))
                    .child(note().child("最近 64 KiB"))
                    .when_some(console::generation_rate(&self.console.text), |el, r| {
                        el.child(note().child(format!("{r:.2} tokens/s")))
                    }),
            )
            .child(
                row()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.filter).cleanable(true)),
                    )
                    .child(
                        button("pause", true)
                            .label(if self.console.paused {
                                "继续刷新"
                            } else {
                                "暂停刷新"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.console.paused = !this.console.paused;
                                cx.notify();
                            })),
                    )
                    .child(
                        button("copy-log", !text.is_empty())
                            .label("复制结果")
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.copy(text.clone(), cx)),
                            ),
                    ),
            )
            .child(
                col()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(body)
                    .scrollbar(&self.log_scroll, ScrollbarAxis::Both),
            )
    }
}

impl Render for Studio {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match self.page {
            Page::Chat => self.chat(cx),
            Page::Models => self.models(cx),
            Page::Discover | Page::Downloads => self.catalog(cx),
            Page::Settings => self.preferences(cx),
            Page::Console => self.log_page(cx),
        };
        let mut main = col().flex_1().h_full();
        if let Some(error) = &self.save_error {
            main = main.child(
                row()
                    .px_4()
                    .py_2()
                    .child(note().flex_1().text_color(rgb(RED)).child(error.clone()))
                    .child(
                        button("retry", true)
                            .label("重试保存")
                            .on_click(cx.listener(|this, _, _, cx| this.persist(cx))),
                    ),
            );
        }
        if let Some(text) = self.error.as_ref().or(self.notice.as_ref()) {
            main = main.child(
                row()
                    .px_4()
                    .py_2()
                    .bg(rgb(PAPER))
                    .child(
                        div()
                            .id("alert")
                            .flex_1()
                            .max_h(px(96.))
                            .overflow_y_scrollbar()
                            .child(
                                note()
                                    .text_color(rgb(if self.error.is_some() { RED } else { JADE }))
                                    .child(text.clone()),
                            ),
                    )
                    .child(
                        button("dismiss", true)
                            .ghost()
                            .label("关闭")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.error = None;
                                this.notice = None;
                                cx.notify();
                            })),
                    ),
            );
        }
        if let Some(status) = self.busy
            && (self.page != Page::Chat || !self.turn)
        {
            main = main.child(
                note()
                    .bg(rgb(TINT))
                    .text_color(rgb(JADE))
                    .px_5()
                    .py_2()
                    .child(if self.progress.is_empty() {
                        format!("{status}…")
                    } else {
                        self.progress.clone()
                    }),
            );
        } else if self.pending.is_some() && self.page != Page::Chat {
            main = main.child(
                button("review", true)
                    .label("有一条 PowerShell 命令等待审批，返回对话")
                    .on_click(cx.listener(|this, _, _, cx| this.navigate(Page::Chat, cx))),
            );
        }
        row()
            .size_full()
            .gap_0()
            .bg(rgb(WHITE))
            .text_color(rgb(INK))
            .text_size(px(15.))
            .font_family("Microsoft YaHei UI")
            .child(self.sidebar(cx))
            .child(main.child(page))
    }
}

pub fn run(settings: Settings, sessions: Sessions, png: Vec<u8>) -> anyhow::Result<()> {
    let logo = Arc::new(Image::from_bytes(ImageFormat::Png, png));
    let (tx, rx) = mpsc::channel();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            Theme::change(ThemeMode::Light, None, cx);
            Theme::set_scrollbar_mode(ScrollbarMode::Always, cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1080.), px(740.)),
                    cx,
                ))),
                window_min_size: Some(size(px(760.), px(540.))),
                titlebar: Some(TitlebarOptions {
                    title: Some(crate::TITLE.into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let task = gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| Studio::new(settings, sessions, logo, window, cx))
            });
            cx.spawn(async move |cx| {
                if let Err(e) = task.await {
                    let _ = tx.send(e.to_string());
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
    if let Ok(error) = rx.try_recv() {
        anyhow::bail!("启动界面失败：{error}");
    }
    Ok(())
}
