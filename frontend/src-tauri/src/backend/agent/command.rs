use base64::{engine::general_purpose::STANDARD, Engine};
use std::{
    ffi::OsStr,
    fs::File,
    io::Read,
    mem::{size_of, zeroed},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use winapi::{
    shared::minwindef::{FALSE, TRUE},
    um::{
        handleapi::SetHandleInformation,
        jobapi2::{AssignProcessToJobObject, CreateJobObjectW, SetInformationJobObject},
        minwinbase::SECURITY_ATTRIBUTES,
        processthreadsapi::{
            CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
            InitializeProcThreadAttributeList, ResumeThread, TerminateProcess,
            UpdateProcThreadAttribute,
        },
        winbase::{
            CREATE_NO_WINDOW, CREATE_SUSPENDED, EXTENDED_STARTUPINFO_PRESENT, HANDLE_FLAG_INHERIT,
            STARTF_USESTDHANDLES, STARTUPINFOEXW,
        },
        winnt::{
            JobObjectExtendedLimitInformation, HANDLE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        },
    },
};

const OUTPUT_LIMIT: usize = 64 * 1024;
const TIME_LIMIT: Duration = Duration::from_secs(60);
const PROC_THREAD_ATTRIBUTE_HANDLE_LIST: usize = 0x0002_0002;

fn last_error(context: &str) -> String {
    format!("{context}：{}", std::io::Error::last_os_error())
}
fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}
fn handle(raw: HANDLE, context: &str) -> Result<OwnedHandle, String> {
    if raw.is_null() || raw == winapi::um::handleapi::INVALID_HANDLE_VALUE {
        return Err(last_error(context));
    }
    // The returned Windows handle is newly owned by this process.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw.cast()) })
}
fn raw(handle: &OwnedHandle) -> HANDLE {
    handle.as_raw_handle().cast()
}

fn pipe() -> Result<(OwnedHandle, OwnedHandle), String> {
    let mut read = null_mut();
    let mut write = null_mut();
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: TRUE,
    };
    if unsafe { winapi::um::namedpipeapi::CreatePipe(&mut read, &mut write, &mut attributes, 0) }
        == FALSE
    {
        return Err(last_error("创建命令管道失败"));
    }
    Ok((
        handle(read, "创建命令管道失败")?,
        handle(write, "创建命令管道失败")?,
    ))
}

struct Attributes {
    _memory: Vec<usize>,
    list: *mut winapi::um::processthreadsapi::PROC_THREAD_ATTRIBUTE_LIST,
}
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.list) };
    }
}
impl Attributes {
    fn new(handles: &mut [HANDLE]) -> Result<Self, String> {
        let mut bytes = 0usize;
        unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut bytes) };
        if bytes == 0 {
            return Err(last_error("初始化命令句柄列表失败"));
        }
        let mut memory = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let list = memory.as_mut_ptr().cast();
        if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut bytes) } == FALSE {
            return Err(last_error("初始化命令句柄列表失败"));
        }
        let attributes = Self {
            _memory: memory,
            list,
        };
        if unsafe {
            UpdateProcThreadAttribute(
                attributes.list,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                handles.as_mut_ptr().cast(),
                std::mem::size_of_val(handles),
                null_mut(),
                null_mut(),
            )
        } == FALSE
        {
            return Err(last_error("配置命令句柄失败"));
        }
        Ok(attributes)
    }
}

pub(crate) struct JobProcess {
    job: OwnedHandle,
    process: OwnedHandle,
}
impl JobProcess {
    fn start(command: &str, directory: &Path) -> Result<(Self, File), String> {
        let system = std::env::var_os("SystemRoot").ok_or("无法找到 Windows 系统目录。")?;
        let executable =
            PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        if !executable.is_file() {
            return Err("未找到系统 PowerShell。".into());
        }
        let script =
            format!("[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new();\n{command}");
        let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let args = format!(
            "-NoLogo -NoProfile -NonInteractive -EncodedCommand {}",
            STANDARD.encode(bytes)
        );
        Self::spawn(&executable, &args, directory)
    }

    pub(crate) fn spawn(
        executable: &Path,
        args: &str,
        directory: &Path,
    ) -> Result<(Self, File), String> {
        let (output_read, output_write) = pipe()?;
        let (input_read, input_write) = pipe()?;
        if unsafe { SetHandleInformation(raw(&output_read), HANDLE_FLAG_INHERIT, 0) } == FALSE {
            return Err(last_error("配置命令管道失败"));
        }
        drop(input_write);
        let job = handle(
            unsafe { CreateJobObjectW(null_mut(), null()) },
            "创建命令进程组失败",
        )?;
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if unsafe {
            SetInformationJobObject(
                raw(&job),
                JobObjectExtendedLimitInformation,
                (&mut limits as *mut JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        } == FALSE
        {
            return Err(last_error("配置命令进程组失败"));
        }
        let mut inherited = [raw(&input_read), raw(&output_write)];
        let attributes = Attributes::new(&mut inherited)?;
        let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = raw(&input_read);
        startup.StartupInfo.hStdOutput = raw(&output_write);
        startup.StartupInfo.hStdError = raw(&output_write);
        startup.lpAttributeList = attributes.list;
        let line = format!("\"{}\" {args}", executable.display());
        let mut line = wide(OsStr::new(&line));
        let exe = wide(executable.as_os_str());
        let cwd = wide(directory.as_os_str());
        let mut info = unsafe { zeroed() };
        if unsafe {
            CreateProcessW(
                exe.as_ptr(),
                line.as_mut_ptr(),
                null_mut(),
                null_mut(),
                TRUE,
                CREATE_NO_WINDOW | CREATE_SUSPENDED | EXTENDED_STARTUPINFO_PRESENT,
                null_mut(),
                cwd.as_ptr(),
                &mut startup.StartupInfo,
                &mut info,
            )
        } == FALSE
        {
            return Err(last_error(&format!("启动 {} 失败", executable.display())));
        }
        let process = handle(info.hProcess, "获取命令进程失败")?;
        let thread = handle(info.hThread, "获取命令线程失败")?;
        if unsafe { AssignProcessToJobObject(raw(&job), raw(&process)) } == FALSE {
            unsafe { TerminateProcess(raw(&process), 1) };
            return Err(last_error("无法安全管理命令进程"));
        }
        if unsafe { ResumeThread(raw(&thread)) } == u32::MAX {
            return Err(last_error("启动命令线程失败"));
        }
        drop(output_write);
        drop(input_read);
        drop(thread);
        Ok((Self { job, process }, File::from(output_read)))
    }

    pub(crate) fn try_wait(&self) -> Result<Option<u32>, String> {
        match unsafe { winapi::um::synchapi::WaitForSingleObject(raw(&self.process), 0) } {
            0 => {
                let mut code = 0;
                if unsafe { GetExitCodeProcess(raw(&self.process), &mut code) } == FALSE {
                    return Err(last_error("读取命令状态失败"));
                }
                Ok(Some(code))
            }
            258 => Ok(None),
            _ => Err(last_error("等待命令进程失败")),
        }
    }

    pub(crate) fn stop(self) -> Result<(), String> {
        drop(self.job);
        match unsafe { winapi::um::synchapi::WaitForSingleObject(raw(&self.process), 5000) } {
            0 => Ok(()),
            258 => Err("等待模型进程退出超时。".into()),
            _ => Err(last_error("等待模型进程退出失败")),
        }
    }
}

pub(super) async fn run(command: &str, directory: &Path) -> Result<String, String> {
    let current =
        std::fs::canonicalize(directory).map_err(|error| format!("工作目录已不可用：{error}"))?;
    if !current.is_dir() {
        return Err("工作目录不是文件夹。".into());
    }
    let (process, mut output) = JobProcess::start(command, &current)?;
    let (sender, receiver) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let result = (|| -> Result<(Vec<u8>, bool), String> {
            let mut stored = Vec::new();
            let mut buffer = [0; 8192];
            let mut truncated = false;
            loop {
                let count = output
                    .read(&mut buffer)
                    .map_err(|error| format!("读取命令输出失败：{error}"))?;
                if count == 0 {
                    break;
                }
                let keep = count.min(OUTPUT_LIMIT.saturating_sub(stored.len()));
                stored.extend_from_slice(&buffer[..keep]);
                truncated |= keep < count;
            }
            Ok((stored, truncated))
        })();
        let _ = sender.send(result);
    });
    let start = Instant::now();
    let exit_code = loop {
        if let Some(code) = process.try_wait()? {
            break code;
        }
        if start.elapsed() >= TIME_LIMIT {
            return Err("命令超过 60 秒，已停止进程组。".into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    drop(process);
    let (bytes, truncated) = tokio::time::timeout(Duration::from_secs(3), receiver)
        .await
        .map_err(|_| "读取命令输出超时。")?
        .map_err(|_| "读取命令输出任务已结束。")??;
    let output = format!(
        "退出码：{exit_code}\n{}{}",
        String::from_utf8_lossy(&bytes),
        if truncated { "\n[输出已截断]" } else { "" }
    );
    if exit_code == 0 {
        Ok(output)
    } else {
        Err(output)
    }
}
