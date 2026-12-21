#![windows_subsystem = "windows"]
mod agent;
mod console;
mod harness;
mod install;
mod markdown;
mod sessions;
mod settings;
mod ui;

use anyhow::Result;
use eframe::egui;
use harness::{Agent, Job, Output};
use std::{ptr, sync::mpsc, thread, time::Instant};
use winapi::um::{errhandlingapi::GetLastError, synchapi::CreateMutexW, winuser::*};
const TITLE: &str = "Qwen 轻助手 · Rust";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn main() {
    if let Err(e) = run() {
        unsafe {
            MessageBoxW(
                ptr::null_mut(),
                wide(&format!("{e:#}")).as_ptr(),
                wide(TITLE).as_ptr(),
                MB_ICONERROR,
            );
        }
    }
}

enum Update {
    Progress(String),
    Queries(Vec<String>),
    Sources(Vec<agent::Source>, Vec<String>),
    Delta(String),
    Done(Result<Output>, f32),
}

fn worker(
    ctx: egui::Context,
    settings: settings::Settings,
) -> (mpsc::Sender<Job>, mpsc::Receiver<Update>) {
    let (jobs, queue) = mpsc::channel();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut agent = Agent::new(settings);
        let emit = |msg| {
            if tx.send(msg).is_ok() {
                ctx.request_repaint()
            }
        };
        for job in queue {
            let start = Instant::now();
            let result = agent.execute(job, emit);
            emit(Update::Done(result, start.elapsed().as_secs_f32()));
        }
    });
    (jobs, rx)
}

fn run() -> Result<()> {
    let settings = settings::Settings::load()?;
    unsafe {
        let lock = CreateMutexW(ptr::null_mut(), 0, wide(r"Local\QwenLiteRust").as_ptr());
        if lock.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        if GetLastError() == winapi::shared::winerror::ERROR_ALREADY_EXISTS {
            let hwnd = FindWindowW(ptr::null(), wide(TITLE).as_ptr());
            if !hwnd.is_null() {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                SetForegroundWindow(hwnd);
            }
            return Ok(());
        }
    }
    let icon = image::load_from_memory_with_format(
        include_bytes!("..\\app.ico"),
        image::ImageFormat::Ico,
    )?
    .into_rgba8();
    let logo = egui::ColorImage::from_rgba_unmultiplied(
        [icon.width() as usize, icon.height() as usize],
        icon.as_raw(),
    );
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(egui::IconData {
                width: icon.width(),
                height: icon.height(),
                rgba: icon.into_raw(),
            })
            .with_inner_size([1080., 740.])
            .with_min_inner_size([760., 540.]),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(|cc| Ok(Box::new(ui::App::new(&cc.egui_ctx, settings, logo)?))),
    )
    .map_err(|e| anyhow::anyhow!("启动界面失败：{e}"))
}
