use super::*;
use tauri::Manager;

// The report reader owns a hidden WebView, not the user's interactive pane.
thread_local! {
    static READER: RefCell<Option<WebView>> = const { RefCell::new(None) };
}

struct ReaderGuard(AppHandle);

impl Drop for ReaderGuard {
    fn drop(&mut self) {
        if let Err(e) = self.0.run_on_main_thread(|| {
            READER.with(|r| r.take());
        }) {
            eprintln!("关闭日报浏览器失败：{e}");
        }
    }
}

async fn extract(app: &AppHandle, url: &str, script: String) -> Result<String, String> {
    let url = address(url)?;
    let handle = app.clone();
    let _guard = ReaderGuard(handle.clone());
    let loaded = on_ui(app, move |_| {
        let window = handle.get_webview_window("main").ok_or("找不到主窗口。")?;
        let local = std::env::var_os("LOCALAPPDATA").ok_or("无法确定本地应用目录。")?;
        let mut context = WebContext::new(Some(
            std::path::PathBuf::from(local).join(r"LiteAssistant\DailyBrowser"),
        ));
        let (tx, rx) = watch::channel(false);
        let view = proxy::browser_proxy()?
            .route()?
            .apply(WebViewBuilder::new_with_web_context(&mut context))
            .with_visible(false)
            .with_focused(false)
            .with_incognito(true)
            .with_bounds(Rect {
                position: wry::dpi::PhysicalPosition::new(0, 0).into(),
                size: wry::dpi::PhysicalSize::new(1200, 800).into(),
            })
            .with_url(url)
            .with_navigation_handler(|url| address(&url).is_ok())
            .with_download_started_handler(|_, _| false)
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_on_page_load_handler(move |event, _| {
                tx.send_replace(matches!(event, PageLoadEvent::Finished));
            })
            .build_as_child(&window)
            .map_err(display_error)?;
        READER.with(|r| r.replace(Some(view)));
        Ok(rx)
    })
    .await?;
    wait_for_page(loaded).await?;
    let (tx, mut rx) = tokio::sync::mpsc::channel(1);
    on_ui(app, move |_| {
        READER.with(|r| {
            let reader = r.borrow();
            let view = reader.as_ref().ok_or("日报浏览器已关闭。")?;
            address(&view.url().map_err(display_error)?)?;
            view.evaluate_script_with_callback(&script, move |value| {
                let _ = tx.try_send(value);
            })
            .map_err(display_error)
        })
    })
    .await?;
    let raw = tokio::time::timeout(Duration::from_secs(5), rx.recv())
        .await
        .map_err(|_| "日报页面读取超时。")?
        .ok_or("日报页面已关闭。")?;
    if raw.len() > 1024 * 1024 {
        return Err("日报网页返回数据过大。".into());
    }
    Ok(raw)
}

pub async fn list(app: &AppHandle, url: &str) -> Result<Vec<Article>, String> {
    #[derive(Deserialize)]
    struct List {
        articles: Vec<Article>,
    }
    let script = format!(
        "({})({{op:{{action:'read'}},report:true}})",
        include_str!("..\\browser.js")
    );
    let data = extract(app, url, script).await?;
    let list: List = serde_json::from_str(&data).map_err(|_| "无法读取新闻列表。")?;
    Ok(list.articles)
}
