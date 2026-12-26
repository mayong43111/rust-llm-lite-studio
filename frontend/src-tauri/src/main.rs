#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backend;
mod browser;
mod catalog;
mod engine;
#[allow(dead_code)]
mod hub;
#[allow(dead_code)]
mod install;
mod runtime;
mod screenshot;
#[allow(dead_code)]
mod settings;

use tauri::Manager;

#[tauri::command]
async fn confirm_chat_action(window: tauri::Window, message: String) -> Result<bool, String> {
    use windows::Win32::UI::WindowsAndMessaging::{
        IDCANCEL, IDOK, MB_DEFBUTTON2, MB_ICONWARNING, MB_OKCANCEL, MessageBoxW,
    };
    use windows::core::{HSTRING, w};

    // An owned modal window sits above both sibling WebView2 surfaces.
    tauri::async_runtime::spawn_blocking(move || {
        let owner = window.hwnd().map_err(|e| e.to_string())?;
        match unsafe {
            MessageBoxW(
                Some(owner),
                &HSTRING::from(message),
                w!("Lite 助手"),
                MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2,
            )
        } {
            IDOK => Ok(true),
            IDCANCEL => Ok(false),
            _ => Err(windows::core::Error::from_thread().to_string()),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(target_os = "windows")]
fn fit_dimension(inner: u32, outer: u32, minimum: u32, work_area: u32) -> u32 {
    let frame = outer.saturating_sub(inner);
    inner.min(work_area.saturating_sub(frame)).max(minimum)
}

#[cfg(target_os = "windows")]
fn fit_to_work_area(
    window: &tauri::WebviewWindow,
    min_width: f64,
    min_height: f64,
) -> tauri::Result<()> {
    let monitor = match window.current_monitor()? {
        Some(monitor) => Some(monitor),
        None => window.primary_monitor()?,
    };
    let Some(monitor) = monitor else {
        eprintln!("Cannot determine the monitor work area; using the configured window size.");
        return Ok(());
    };

    let inner = window.inner_size()?;
    let outer = window.outer_size()?;
    let work = monitor.work_area();
    let minimum: tauri::PhysicalSize<u32> =
        tauri::LogicalSize::new(min_width, min_height).to_physical(monitor.scale_factor());
    let size = tauri::PhysicalSize::new(
        fit_dimension(inner.width, outer.width, minimum.width, work.size.width),
        fit_dimension(inner.height, outer.height, minimum.height, work.size.height),
    );

    if size != inner {
        window.set_size(size)?;
    }

    let outer = window.outer_size()?;
    let x = work.position.x + (work.size.width.saturating_sub(outer.width) / 2) as i32;
    let y = work.position.y + (work.size.height.saturating_sub(outer.height) / 2) as i32;
    window.set_position(tauri::PhysicalPosition::new(x, y))?;
    Ok(())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                if let Err(error) = window.unminimize() {
                    eprintln!("无法恢复窗口：{error}");
                }
                if let Err(error) = window.set_focus() {
                    eprintln!("无法激活窗口：{error}");
                }
            }
        }))
        .manage(backend::Backend::default())
        .manage(runtime::Runtime::default())
        .manage(catalog::Downloads::default())
        .manage(catalog::ImageDownload::default())
        .invoke_handler(tauri::generate_handler![
            confirm_chat_action,
            backend::agent::knowledge::knowledge_list,
            backend::agent::knowledge::knowledge_import,
            backend::agent::knowledge::knowledge_edit,
            backend::agent::knowledge::knowledge_delete,
            backend::agent::knowledge::knowledge_save_page,
            backend::agent::knowledge::knowledge_read,
            backend::agent::knowledge::knowledge_generate,
            backend::agent::knowledge::knowledge_chat,
            backend::agent::daily::daily_load,
            backend::agent::daily::daily_configure,
            backend::agent::daily::daily_delete,
            backend::agent::daily::daily_generate,
            screenshot::capture_region,
            browser::browser_layout,
            browser::browser_region,
            browser::browser_navigate,
            browser::browser_tab,
            browser::browser_expand,
            browser::browser_clear_cookies,
            browser::proxy::browser_proxy,
            browser::proxy::save_browser_proxy,
            backend::connect_local,
            backend::current_connection,
            backend::stop_chat,
            backend::agent::agent_chat,
            backend::agent::image_prompt,
            backend::agent::resolve_agent_approval,
            runtime::default_engine,
            runtime::choose_file,
            runtime::choose_directory,
            runtime::list_models,
            runtime::register_model,
            runtime::set_model_projector,
            runtime::runtime_log,
            runtime::start_model,
            runtime::stop_model,
            runtime::resume_model,
            runtime::image::generate_image,
            runtime::image::stop_image,
            runtime::image::image_defaults,
            runtime::image::image_log,
            catalog::download_image_bundle,
            catalog::pause_image_download,
            catalog::discover_models,
            catalog::test_model_routes,
            catalog::download_engine,
            catalog::preview_model_removal,
            catalog::remove_model,
            catalog::download_tasks,
            catalog::enqueue_download,
            catalog::control_download
        ])
        .setup(|app| {
            let window = app
                .get_webview_window("main")
                .ok_or("main window is missing")?;
            #[cfg(target_os = "windows")]
            {
                let config = app
                    .config()
                    .app
                    .windows
                    .iter()
                    .find(|window| window.label == "main")
                    .ok_or("main window configuration is missing")?;
                fit_to_work_area(
                    &window,
                    config.min_width.unwrap_or(0.0),
                    config.min_height.unwrap_or(0.0),
                )?;
            }
            window.show()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to run Lite Assistant");
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::fit_dimension;

    #[test]
    fn keeps_default_when_it_fits() {
        assert_eq!(fit_dimension(1000, 1016, 680, 1920), 1000);
    }

    #[test]
    fn reserves_room_for_the_window_frame() {
        assert_eq!(fit_dimension(640, 679, 500, 576), 537);
    }

    #[test]
    fn respects_the_minimum_on_an_extremely_small_work_area() {
        assert_eq!(fit_dimension(640, 679, 500, 480), 500);
    }
}
