#![windows_subsystem = "windows"]
mod agent;
mod attachment;
mod console;
mod harness;
mod hub;
mod install;
mod sessions;
mod settings;
mod ui;

use anyhow::Result;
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
    Restarting,
    Progress(String),
    Queries(Vec<String>),
    Sources(Vec<agent::Source>, Vec<String>),
    Delta(String, Option<f64>),
    Done(Result<Output>, f32),
}

fn worker(settings: settings::Settings) -> (mpsc::Sender<Job>, async_channel::Receiver<Update>) {
    let (jobs, queue) = mpsc::channel();
    let (tx, rx) = async_channel::unbounded();
    thread::spawn(move || {
        let mut agent = Agent::new(settings);
        let emit = |msg| {
            let _ = tx.try_send(msg);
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
    let sessions = sessions::Sessions::load()?;
    let icon = image::load_from_memory_with_format(
        include_bytes!("..\\app.ico"),
        image::ImageFormat::Ico,
    )?;
    let mut png = std::io::Cursor::new(Vec::new());
    icon.write_to(&mut png, image::ImageFormat::Png)?;
    ui::run(settings, sessions, png.into_inner())
}
