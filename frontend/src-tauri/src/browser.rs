use serde::{Deserialize, Serialize};
use std::{cell::RefCell, rc::Rc, time::Duration};
use tauri::{AppHandle, ipc::Channel};
use tokio::sync::{oneshot, watch};
use wry::{
    NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder, WebViewExtWindows,
};

pub mod proxy;
pub mod reader;

// Keep the external page in a separate WebView2 profile, without Tauri's IPC bridge.
thread_local! {
    static PANE: RefCell<Option<Pane>> = const { RefCell::new(None) };
}

struct Pane {
    view: WebView,
    visible: bool,
    loaded: watch::Receiver<bool>,
    status: Rc<RefCell<Channel<String>>>,
}

#[derive(Deserialize)]
pub struct Bounds {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

pub(crate) fn address(raw: &str) -> Result<String, String> {
    let url = url::Url::parse(raw).map_err(|_| "请输入完整的 HTTP 或 HTTPS 网址。")?;
    if !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
        || raw.len() > 4096
        || raw.chars().any(char::is_control)
    {
        return Err("只支持不含登录凭据的 HTTP 或 HTTPS 网址。".into());
    }
    Ok(url.into())
}

fn display_error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

async fn on_ui<T: Send + 'static>(
    app: &AppHandle,
    task: impl FnOnce(&mut Option<Pane>) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = oneshot::channel();
    app.run_on_main_thread(move || {
        if !tx.is_closed() {
            let _ = tx.send(PANE.with(|pane| {
                let mut slot = pane.try_borrow_mut().map_err(|_| "浏览器正在初始化。")?;
                task(&mut slot)
            }));
        }
    })
    .map_err(display_error)?;
    rx.await.map_err(|_| "浏览器窗口已关闭。")?
}

pub async fn has_web_page(app: &AppHandle) -> Result<bool, String> {
    on_ui(app, |slot| {
        let url = visible(slot)?.view.url().map_err(display_error)?;
        Ok(url.starts_with("https://") || url.starts_with("http://"))
    })
    .await
}

async fn evaluate(app: &AppHandle, script: String) -> Result<String, String> {
    let (tx, mut rx) = tokio::sync::mpsc::channel(1);
    on_ui(app, move |slot| {
        let pane = visible(slot)?;
        if !*pane.loaded.borrow() {
            return Err("网页正在加载，请稍后重试。".into());
        }
        address(&pane.view.url().map_err(display_error)?)?;
        pane.view
            .evaluate_script_with_callback(&script, move |value| {
                let _ = tx.try_send(value);
            })
            .map_err(display_error)
    })
    .await?;
    let raw = tokio::time::timeout(Duration::from_secs(5), rx.recv())
        .await
        .map_err(|_| "网页操作超时。")?
        .ok_or("网页已关闭。")?;
    if raw.len() > 128 * 1024 {
        return Err("网页返回内容过大。".into());
    }
    Ok(raw)
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RegionAction {
    Start,
    Status,
    Parent,
    Clear,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum RegionStatus {
    Idle,
    Picking,
    Selected { tag: String, parent: bool },
}

#[tauri::command]
pub async fn browser_region(
    app: AppHandle,
    action: RegionAction,
    id: String,
) -> Result<RegionStatus, String> {
    let script = if matches!(action, RegionAction::Status) {
        let id = serde_json::json!(id);
        format!(
            "(() => {{ const r = window[Symbol.for('lite.browser.region')]; return r?.id === {id} ? r.status() : {{state:'idle'}} }})()"
        )
    } else {
        let args = serde_json::json!([action, id]);
        format!("({})(...{args})", include_str!("picker.js"))
    };
    let raw = evaluate(&app, script).await?;
    serde_json::from_str(&raw).map_err(|_| "当前网页不能选取区域，请刷新后重试。".into())
}

#[tauri::command]
pub fn browser_expand(window: tauri::WebviewWindow) -> Result<(), String> {
    if window.is_maximized().map_err(display_error)? {
        return Ok(());
    }
    let scale = window.scale_factor().map_err(display_error)?;
    let inner = window.inner_size().map_err(display_error)?;
    let desired = (1220.0 * scale) as u32;
    if inner.width >= desired {
        return Ok(());
    }
    if let Some(monitor) = window.current_monitor().map_err(display_error)? {
        let work = monitor.work_area();
        let outer = window.outer_size().map_err(display_error)?;
        let frame = outer.width.saturating_sub(inner.width);
        let width = desired.min(work.size.width.saturating_sub(frame));
        if width > inner.width {
            let mut pos = window.outer_position().map_err(display_error)?;
            pos.x = pos
                .x
                .min(work.position.x + (work.size.width - width - frame) as i32)
                .max(work.position.x);
            window.set_position(pos).map_err(display_error)?;
            window
                .set_size(tauri::PhysicalSize::new(width, inner.height))
                .map_err(display_error)?;
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn browser_layout(
    app: AppHandle,
    window: tauri::Window,
    bounds: Option<Bounds>,
    status: Channel<String>,
) -> Result<(), String> {
    on_ui(&app, move |slot| {
        let Some(b) = bounds else {
            if let Some(pane) = slot {
                pane.view
                    .evaluate_script("window[Symbol.for('lite.browser.region')]?.clear()")
                    .map_err(display_error)?;
                pane.visible = false;
                pane.view.set_visible(false).map_err(display_error)?;
            }
            return Ok(());
        };
        let rect = Rect {
            position: wry::dpi::PhysicalPosition::new(b.x, b.y).into(),
            size: wry::dpi::PhysicalSize::new(b.width, b.height).into(),
        };
        if let Some(pane) = slot {
            *pane.status.borrow_mut() = status;
            pane.view.set_bounds(rect).map_err(display_error)?;
            pane.view.set_visible(true).map_err(display_error)?;
            pane.visible = true;
            return Ok(());
        }
        let status = Rc::new(RefCell::new(status));
        let events = status.clone();
        let (tx, loaded) = watch::channel(true);
        let local = std::env::var_os("LOCALAPPDATA").ok_or("无法确定本地应用目录。")?;
        let route = proxy::browser_proxy()?.route()?;
        let directory = std::path::PathBuf::from(local).join(r"LiteAssistant\Browser");
        let mut context = WebContext::new(Some(directory));
        let view = route.apply(WebViewBuilder::new_with_web_context(&mut context))
            .with_bounds(rect)
            .with_focused(false)
            .with_incognito(true)
            .with_html(r#"<!doctype html><meta charset="utf-8"><style>
                :root{color-scheme:light dark}body{margin:0;display:grid;place-content:center;height:100vh;
                font:13px/2 "Microsoft YaHei UI",sans-serif;text-align:center;color:GrayText}
                strong{color:CanvasText;font-size:16px;font-weight:500}
                </style><strong>浏览器</strong>输入网址，或让右侧助手打开网页"#)
            .with_navigation_handler(|url| url == "about:blank" || address(&url).is_ok())
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_download_started_handler(|_, _| false)
            .with_on_page_load_handler(move |event, url| {
                tx.send_replace(matches!(event, PageLoadEvent::Finished));
                if let Err(e) = events.borrow().send(url) {
                    eprintln!("无法更新浏览器地址：{e}");
                }
            })
            .build_as_child(&window)
            .map_err(display_error)?;
        *slot = Some(Pane {
            view,
            visible: true,
            loaded,
            status,
        });
        Ok(())
    })
    .await
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
pub enum Operation {
    Open {
        url: String,
    },
    Back,
    Forward,
    Reload,
    Read {
        #[serde(default)]
        part: u32,
    },
    Click {
        id: usize,
    },
    Fill {
        id: usize,
        text: String,
    },
    Enter {
        id: usize,
    },
    Scroll {
        pixels: i32,
    },
}

fn visible(slot: &mut Option<Pane>) -> Result<&mut Pane, String> {
    slot.as_mut()
        .filter(|p| p.visible)
        .ok_or_else(|| "请先展开对话左侧的浏览器。".into())
}

fn navigate(view: &WebView, op: &Operation) -> Result<(), String> {
    match op {
        Operation::Open { url } => view.load_url(&address(url)?),
        Operation::Back if view.can_go_back().map_err(display_error)? => view.go_back(),
        Operation::Forward if view.can_go_forward().map_err(display_error)? => view.go_forward(),
        Operation::Reload => view.reload(),
        _ => return Err("没有可用的导航记录。".into()),
    }
    .map_err(display_error)
}

#[tauri::command]
pub async fn browser_navigate(app: AppHandle, op: Operation) -> Result<(), String> {
    on_ui(&app, move |slot| navigate(&visible(slot)?.view, &op)).await
}

#[derive(Deserialize, Serialize)]
struct Target {
    label: String,
    kind: String,
    href: String,
}

impl Target {
    fn submission(&self) -> bool {
        let label = self.label.to_lowercase();
        self.kind == "submit"
            || (self.kind == "button"
                && (["发送", "提交", "发布", "发表", "回复"]
                    .iter()
                    .any(|word| label.contains(word))
                    || label.split(|c: char| !c.is_ascii_alphabetic()).any(|word| {
                        matches!(word, "send" | "submit" | "publish" | "post" | "reply")
                    })))
    }
}

#[derive(Deserialize, Clone)]
pub struct Article {
    pub title: String,
    pub url: String,
    pub preview: String,
}

impl Article {
    pub async fn read(&self, app: &AppHandle) -> Result<String, String> {
        let url = address(&self.url)?;
        Operation::Open { url: url.clone() }
            .execute(app, &mut Session::default())
            .await?;
        #[derive(Deserialize)]
        struct Page {
            url: String,
            text: String,
        }
        let raw = evaluate(app, format!("({})()", include_str!("article.js"))).await?;
        let page: Page = serde_json::from_str(&raw).map_err(|_| "无法提取文章正文。")?;
        if page.url.split('#').next() != Some(url.as_str()) {
            return Err("页面发生跳转或已改变，未使用其内容。".into());
        }
        if page.text.trim().is_empty() {
            return Err("未找到可读正文，可能是视频、登录页或加载失败。".into());
        }
        Ok(page.text)
    }
}

#[derive(Default)]
pub struct Session {
    pub scope: Option<String>,
    pub articles: Vec<Article>,
    targets: Vec<Target>,
    pub page: String,
    filled: Option<(usize, String)>,
}

async fn wait_for_page(mut loaded: watch::Receiver<bool>) -> Result<(), String> {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            loaded.wait_for(|done| *done).await.map_err(display_error)?;
            // A redirect may start another navigation immediately after Finished.
            match tokio::time::timeout(Duration::from_millis(350), loaded.changed()).await {
                Err(_) => return Ok::<_, String>(()),
                Ok(change) => change.map_err(display_error)?,
            }
        }
    })
    .await
    .map_err(|_| "网页仍在加载，请稍后读取。")?
}

// Dispatch inside this WebView only. No system keyboard injection or debugging port.
async fn press_enter(app: &AppHandle, page: String) -> Result<(), String> {
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    use windows::core::{HSTRING, w};
    let (tx, mut rx) = tokio::sync::mpsc::channel(2);
    let mut loaded = on_ui(app, move |slot| {
        let pane = visible(slot)?;
        if pane.view.url().map_err(display_error)? != page || !*pane.loaded.borrow() {
            return Err("网页已变化，请重新读取。".into());
        }
        let mut loaded = pane.loaded.clone();
        loaded.borrow_and_update();
        let view = pane.view.webview();
        for event in [
            r#"{"type":"keyDown","key":"Enter","code":"Enter","windowsVirtualKeyCode":13,"text":"\r"}"#,
            r#"{"type":"keyUp","key":"Enter","code":"Enter","windowsVirtualKeyCode":13}"#,
        ] {
            let tx = tx.clone();
            let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |status, _| {
                let _ = tx.try_send(status.map_err(display_error));
                Ok(())
            }));
            unsafe {
                view.CallDevToolsProtocolMethod(w!("Input.dispatchKeyEvent"), &HSTRING::from(event), &handler)
            }.map_err(display_error)?;
        }
        Ok(loaded)
    }).await?;
    tokio::time::timeout(Duration::from_secs(5), async {
        for _ in 0..2 {
            rx.recv().await.ok_or("浏览器已关闭。")??;
        }
        Ok::<_, String>(())
    })
    .await
    .map_err(|_| "回车操作超时，请检查网页后再继续。")??;
    // Only wait for navigation to start here. Read waits for the page to finish;
    // a slow response must not prompt a second submission.
    if let Ok(change) = tokio::time::timeout(Duration::from_secs(1), loaded.changed()).await {
        change.map_err(display_error)?;
    }
    Ok(())
}

impl Operation {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let mut op: Self = serde_json::from_str(raw).map_err(|e| format!("浏览器参数无效：{e}"))?;
        match &mut op {
            Self::Open { url } => *url = address(url)?,
            Self::Fill { text, .. } if text.len() > 2048 || text.chars().any(char::is_control) => {
                return Err("只允许填写不超过 2048 字节的单行普通文本。".into());
            }
            Self::Scroll { pixels } if !(1..=4000).contains(&pixels.unsigned_abs()) => {
                return Err("滚动距离应为 1 至 4000 像素，可用负值向上滚动。".into());
            }
            _ => {}
        }
        Ok(op)
    }

    fn target<'a>(&self, session: &'a Session) -> Result<Option<&'a Target>, String> {
        match self {
            Self::Click { id } | Self::Fill { id, .. } | Self::Enter { id } => id
                .checked_sub(1)
                .and_then(|i| session.targets.get(i))
                .map(Some)
                .ok_or_else(|| "请先读取网页，再使用返回的元素编号。".into()),
            _ => Ok(None),
        }
    }

    pub fn approval(&self, session: &Session) -> Result<(String, bool), String> {
        let target = self.target(session)?;
        let confirm = matches!(self, Self::Enter { .. })
            || matches!(self, Self::Click { .. }) && target.is_some_and(Target::submission);
        let description = match self {
            Self::Open { url } => format!("打开网址：{url}"),
            Self::Back => "后退".into(),
            Self::Forward => "前进".into(),
            Self::Reload => "刷新网页".into(),
            Self::Read { part: 0 } if session.scope.is_some() => {
                "仅提取选中区域。列表会收集标题、简介和链接，分组交给本地模型（每组最多 800 字符）。".into()
            }
            Self::Read { part: 0 } => {
                "提取网页提要和可操作元素。列表会收集标题、简介和链接，分组交给本地模型（每组最多 800 字符）。".into()
            }
            Self::Read { part } => {
                if session.page.is_empty() {
                    return Err("请先读取当前网页提要。".into());
                }
                format!("读取当前网页正文第 {part} 段（最多 800 字符）。")
            }
            Self::Scroll { pixels } => format!("滚动网页：{pixels} px"),
            Self::Click { .. } if confirm => "确认发送或提交表单（可能向网站发送数据）".into(),
            Self::Click { .. } => "点击网页元素".into(),
            Self::Fill { text, .. } => format!("填写普通输入框：{text}"),
            Self::Enter { id } => {
                if !target.is_some_and(|t| t.kind == "input") {
                    return Err("请在普通输入框中按回车。".into());
                }
                match &session.filled {
                    Some((field, text)) if field == id => format!("按回车提交：{text}"),
                    _ => "按回车，可能向网站提交当前输入框和表单内容。".into(),
                }
            }
        };
        Ok((
            if let Some(t) = target {
                format!(
                    "{description}\n网页：{}\n目标：{} {}",
                    session.page, t.label, t.href
                )
            } else {
                description
            },
            confirm,
        ))
    }

    pub async fn execute(&self, app: &AppHandle, session: &mut Session) -> Result<String, String> {
        let op = self.clone();
        if matches!(
            op,
            Self::Open { .. } | Self::Back | Self::Forward | Self::Reload
        ) {
            let mut loaded = on_ui(app, move |slot| {
                let pane = visible(slot)?;
                let mut loaded = pane.loaded.clone();
                loaded.borrow_and_update();
                navigate(&pane.view, &op)?;
                Ok(loaded)
            })
            .await?;
            *session = Session::default();
            tokio::time::timeout(Duration::from_secs(15), loaded.changed())
                .await
                .map_err(|_| "网页未开始导航。")?
                .map_err(display_error)?;
            wait_for_page(loaded).await?;
            return Ok("导航结束，请使用 read 读取页面。".into());
        }
        if matches!(self, Self::Read { .. }) {
            let loaded = on_ui(app, |slot| Ok(visible(slot)?.loaded.clone())).await?;
            wait_for_page(loaded).await?;
        }
        let filled = session.filled.as_ref().and_then(|(field, text)| {
            matches!(self, Self::Enter { id } if id == field).then_some(text)
        });
        let params = serde_json::json!({"op": self, "expected": self.target(session)?, "page": session.page, "filled": filled, "scope": session.scope});
        let script = format!("({})({params})", include_str!("browser.js"));
        let raw = evaluate(app, script).await?;
        #[derive(Deserialize)]
        struct Output {
            error: Option<String>,
            result: Option<String>,
            targets: Option<Vec<Target>>,
            page: Option<String>,
            articles: Option<Vec<Article>>,
        }
        let output: Output = serde_json::from_str(&raw).map_err(|_| "网页已变化或无法读取。")?;
        if let Some(error) = output.error {
            return Err(error);
        }
        let result = output.result.ok_or("没有收到网页操作结果。")?;
        if matches!(self, Self::Read { .. }) && result.chars().count() > 800 {
            return Err("网页提取结果超过 800 字符。".into());
        }
        if matches!(self, Self::Read { part: 0 }) {
            session.filled = None;
            session.page = output.page.ok_or("网页地址缺失。")?;
            session.targets = output.targets.ok_or("网页元素缺失。")?;
            session.articles = output.articles.unwrap_or_default();
            session.articles.retain(|item| {
                !item.title.trim().is_empty()
                    && item.title.chars().count() <= 96
                    && item.preview.chars().count() <= 96
                    && address(&item.url).is_ok()
            });
        } else if let Self::Fill { id, text } = self {
            session.filled = Some((*id, text.clone()));
        } else if matches!(self, Self::Enter { .. }) {
            let page = output.page.ok_or("输入框所在网页地址缺失。")?;
            *session = Session::default();
            press_enter(app, page).await?;
            return Ok("已按回车，请使用 read 检查结果。".into());
        } else if matches!(self, Self::Click { .. }) {
            *session = Session::default();
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detail_reads_require_an_overview_and_a_valid_part() {
        let mut session = Session::default();
        let detail = Operation::parse(r#"{"action":"read","part":2}"#).unwrap();
        assert!(detail.approval(&session).is_err());
        session.page = "https://example.org/".into();
        let (description, confirm) = detail.approval(&session).unwrap();
        assert!(description.contains("第 2 段") && !confirm);
        assert!(Operation::parse(r#"{"action":"read","part":-1}"#).is_err());
    }

    #[test]
    fn region_read_explains_its_scope_before_approval() {
        let op = Operation::parse(r#"{"action":"read"}"#).unwrap();
        let mut session = Session::default();
        assert!(!op.approval(&session).unwrap().0.contains("选中区域"));
        session.scope = Some("selection".into());
        assert!(op.approval(&session).unwrap().0.contains("选中区域"));
        assert!(Operation::parse(r#"{"action":"read","scope":"page"}"#).is_err());
    }

    #[test]
    fn enter_requires_approval_and_an_input_target() {
        let mut session = Session::default();
        let op = Operation::parse(r#"{"action":"enter","id":1}"#).unwrap();
        assert!(op.approval(&session).is_err());
        session.targets.push(Target {
            label: "搜索".into(),
            kind: "input".into(),
            href: String::new(),
        });
        session.filled = Some((1, "什么是 MVR".into()));
        let (details, confirm) = op.approval(&session).unwrap();
        assert!(confirm && details.contains("什么是 MVR"));
        session.targets[0].kind = "link".into();
        assert!(op.approval(&session).is_err());
    }

    #[test]
    fn only_submissions_override_automatic_approval() {
        for (kind, label, confirm) in [
            ("link", "发布说明", false),
            ("button", "下一页", false),
            ("button", "View poster", false),
            ("button", "发送消息", true),
            ("button", "Publish", true),
            ("submit", "继续", true),
        ] {
            let session = Session {
                scope: None,
                articles: vec![],
                page: "https://example.org/".into(),
                filled: None,
                targets: vec![Target {
                    kind: kind.into(),
                    label: label.into(),
                    href: String::new(),
                }],
            };
            assert_eq!(
                Operation::Click { id: 1 }.approval(&session).unwrap().1,
                confirm
            );
            assert!(Operation::Click { id: 2 }.approval(&session).is_err());
        }
    }

    #[test]
    fn rejects_non_web_urls_and_unexpected_actions() {
        for input in [
            "file:///C:/Windows",
            "javascript:alert(1)",
            "https://user:pass@example.org",
            "tauri://localhost",
        ] {
            assert!(address(input).is_err());
        }
        assert!(Operation::parse(r#"{"action":"fill","id":1,"text":"a\nb"}"#).is_err());
        assert!(Operation::parse(r#"{"action":"click","id":1,"confirm":false}"#).is_err());
        assert!(Operation::parse(r#"{"action":"script","code":"1"}"#).is_err());
    }
}
