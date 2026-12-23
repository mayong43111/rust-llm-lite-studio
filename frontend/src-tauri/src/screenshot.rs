use std::time::{Duration, Instant};
use windows::{
    Foundation::Uri,
    System::Launcher,
    Win32::{
        Foundation::{CloseHandle, HGLOBAL, HWND},
        System::{
            DataExchange::{
                CloseClipboard, GetClipboardData, GetClipboardOwner, GetClipboardSequenceNumber,
                OpenClipboard, RegisterClipboardFormatW,
            },
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
            Threading::{
                OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
        },
        UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    },
    core::{HSTRING, PWSTR, w},
};

fn is_snipper(window: HWND) -> bool {
    let mut pid = 0;
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let result = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        if result.is_err() {
            return false;
        }
    }
    let path = String::from_utf16_lossy(&path[..len as usize]).to_ascii_lowercase();
    path.ends_with(r"\screenclippinghost.exe")
        || (path.contains(r"\microsoft.screensketch_") && path.ends_with(r"\snippingtool.exe"))
}

fn read_png(format: u32) -> Result<Vec<u8>, String> {
    // The clipboard stays open until the owner check and the copy are both complete.
    unsafe {
        let handle = GetClipboardData(format).map_err(|_| "系统截图工具未提供 PNG 图片。")?;
        let memory = HGLOBAL(handle.0);
        let size = GlobalSize(memory);
        if !(1..=20 * 1024 * 1024).contains(&size) {
            return Err("截图为空或超过 20 MiB，请缩小选区。".into());
        }
        let ptr = GlobalLock(memory);
        if ptr.is_null() {
            return Err("无法读取截图数据。".into());
        }
        let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), size).to_vec();
        let _ = GlobalUnlock(memory);
        Ok(bytes)
    }
}

fn new_capture(before: u32, format: u32) -> Result<Option<Vec<u8>>, String> {
    unsafe {
        if GetClipboardSequenceNumber() == before || OpenClipboard(None).is_err() {
            return Ok(None);
        }
        let result = if GetClipboardSequenceNumber() != before
            && GetClipboardOwner().is_ok_and(is_snipper)
        {
            read_png(format).map(Some)
        } else {
            Ok(None)
        };
        CloseClipboard().map_err(|e| e.to_string())?;
        result
    }
}

#[tauri::command]
pub async fn capture_region() -> Result<tauri::ipc::Response, String> {
    static CAPTURE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = CAPTURE.try_lock().map_err(|_| "正在截图。")?;
    let format = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    if format == 0 {
        return Err("无法注册 PNG 剪贴板格式。".into());
    }
    // Portable builds have no MSIX identity to redeem a file-access-token.
    let before = unsafe { GetClipboardSequenceNumber() };
    let uri = Uri::CreateUri(&HSTRING::from("ms-screenclip:")).map_err(|e| e.to_string())?;
    let launched = Launcher::LaunchUriAsync(&uri)
        .map_err(|e| e.to_string())?
        .await
        .map_err(|e| e.to_string())?;
    if !launched {
        return Err("无法启动 Windows 截图工具，请确认已安装。".into());
    }
    let start = Instant::now();
    let mut overlay = None;
    let mut closed = None;
    loop {
        let foreground = unsafe { GetForegroundWindow() };
        if overlay != Some(foreground.0 as usize) && is_snipper(foreground) {
            overlay = Some(foreground.0 as usize);
        }
        if let Some(window) = overlay {
            if let Some(png) = new_capture(before, format)? {
                return Ok(tauri::ipc::Response::new(png));
            }
            if window == foreground.0 as usize {
                closed = None;
            } else if closed.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(500)
            {
                return Ok(tauri::ipc::Response::new(Vec::<u8>::new()));
            }
        } else if start.elapsed() > Duration::from_secs(8) {
            return Err("未检测到 Windows 截图选区，请检查系统截图工具。".into());
        }
        if start.elapsed() > Duration::from_secs(180) {
            return Err("截图已超时，请重试。".into());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "Interactive: press Esc in the Windows snipping overlay"]
    async fn cancel_region() {
        let response = capture_region().await.unwrap();
        use tauri::ipc::{InvokeResponseBody, IpcResponse};
        assert!(
            matches!(response.body().unwrap(), InvokeResponseBody::Raw(data) if data.is_empty())
        );
    }

    #[tokio::test]
    #[ignore = "Interactive: select a non-sensitive region; replaces clipboard"]
    async fn select_region() {
        let response = capture_region().await.unwrap();
        use tauri::ipc::{InvokeResponseBody, IpcResponse};
        assert!(
            matches!(response.body().unwrap(), InvokeResponseBody::Raw(data) if data.starts_with(b"\x89PNG\r\n\x1a\n"))
        );
    }
}
