#![windows_subsystem = "windows"]
//! 独立 x64 安装向导。引导器只接受构建时绑定的清单与安装助手。
//! 解压边界是本进程独占的新临时目录；真实安装切换交给已校验的 Rust 助手。
mod package;
mod ui;
#[path = "../../windows-update.rs"]
mod update_sync;
use std::{
    env,
    ffi::OsStr,
    fs, io,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
        mpsc::{self, Sender},
    },
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE},
    System::{
        LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories},
        Threading::{CreateEventW, CreateMutexW},
    },
    UI::Shell::{CSIDL_LOCAL_APPDATA, SHGetFolderPathW},
};
const VERSION: &str = env!("CARGO_PKG_VERSION");
const INDEX: &str = match option_env!("STUDIO_PAYLOAD_SHA256") {
    Some(n) => n,
    None => "",
};
const HOST: &str = match option_env!("STUDIO_HOST_SHA256") {
    Some(n) => n,
    None => "",
};
const CANCEL: u8 = 1;
const APPLY: u8 = 2;
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug)]
struct Failure {
    code: i32,
    text: String,
}
impl Failure {
    fn new(code: i32, text: impl Into<String>) -> Self {
        Self {
            code,
            text: text.into(),
        }
    }
    fn io(action: &'static str, e: io::Error) -> Self {
        let advice = match e.raw_os_error() {
            Some(32 | 33) => "文件正在使用，关闭其他安装向导后重试。",
            Some(112 | 39) => "磁盘空间不足，请检查临时目录和安装盘。",
            Some(5) => "当前用户无法访问此位置，请检查目录权限。",
            _ => "请检查本地目录以及安装包是否完整。",
        };
        Self::new(
            14,
            format!(
                "{action}失败（系统代码 {}）。{advice}",
                e.raw_os_error().unwrap_or_default()
            ),
        )
    }
}
impl From<&str> for Failure {
    fn from(s: &str) -> Self {
        Failure::new(14, s)
    }
}
type Result<T> = std::result::Result<T, Failure>;
fn need(b: bool, s: &str) -> Result<()> {
    if b { Ok(()) } else { Err(s.into()) }
}
fn wide(v: impl AsRef<OsStr>) -> Vec<u16> {
    v.as_ref().encode_wide().chain(Some(0)).collect()
}
fn standard() -> Result<PathBuf> {
    let mut buf = [0u16; 260];
    if unsafe {
        SHGetFolderPathW(
            std::ptr::null_mut(),
            CSIDL_LOCAL_APPDATA as i32,
            std::ptr::null_mut(),
            0,
            buf.as_mut_ptr(),
        )
    } < 0
    {
        return Err(Failure::new(12, "无法读取当前用户的本地程序目录。"));
    }
    let len = buf.iter().position(|v| *v == 0).unwrap_or_default();
    let value = String::from_utf16(&buf[..len])
        .map_err(|_| Failure::new(12, "本机程序目录不是有效的 Windows 路径。"))?;
    Ok(PathBuf::from(value).join("Programs").join("Codex Studio"))
}
#[derive(Debug, Clone)]
struct Options {
    target: PathBuf,
    portable: bool,
    desktop: bool,
    quiet: bool,
    verify: bool,
}
fn parse(args: &[String], default: &Path) -> Result<Options> {
    let mut opts = Options {
        target: default.to_path_buf(),
        portable: false,
        desktop: true,
        quiet: false,
        verify: false,
    };
    let mut explicit = false;
    for (i, k) in args.iter().enumerate() {
        match k.to_ascii_lowercase().as_str() {
            "/s" => opts.quiet = true,
            "/portable" => {
                opts.portable = true;
                opts.desktop = false
            }
            "/nodesktop" => opts.desktop = false,
            "/verify" | "--verify-only" => {
                opts.verify = true;
                opts.quiet = true
            }
            s if s.starts_with("/d=") => {
                // 旧更新器沿用 /D= 位于命令末尾的约定，路径中可能含未加引号的空格。
                let all = args[i..].join(" ");
                opts.target = PathBuf::from(&all[3..]);
                explicit = true;
                break;
            }
            _ => {
                return Err(Failure::new(
                    12,
                    "安装选项无效。可使用 /S、/NODESKTOP 或 /PORTABLE /D=完整目录。",
                ));
            }
        }
    }
    let same = opts
        .target
        .to_string_lossy()
        .eq_ignore_ascii_case(&default.to_string_lossy());
    if opts.portable == same
        || opts.portable && !explicit
        || !opts.target.is_absolute()
        || opts
            .target
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        || !opts
            .target
            .file_name()
            .is_some_and(|v| v.eq_ignore_ascii_case("Codex Studio"))
    {
        return Err(Failure::new(
            12,
            "安装位置与模式不匹配。便携副本必须指定独立的 Codex Studio 子目录。",
        ));
    }
    Ok(opts)
}
struct Lock(HANDLE);
impl Lock {
    fn acquire() -> Result<Self> {
        Self::new(wide(r"Local\CodexStudio-01774-Setup"), false)
    }
    fn new(name: Vec<u16>, wake: bool) -> Result<Self> {
        let h = unsafe {
            if wake {
                CreateEventW(std::ptr::null(), 0, 0, name.as_ptr())
            } else {
                CreateMutexW(std::ptr::null(), 0, name.as_ptr())
            }
        };
        let error = unsafe { GetLastError() };
        if h.is_null() {
            return Err(Failure::new(21, "无法获取安装互斥锁。"));
        }
        let guard = Self(h);
        if error == ERROR_ALREADY_EXISTS {
            return Err(Failure::new(
                21,
                "请等其他 Studio 安装、回退或卸载完成后再试。",
            ));
        }
        Ok(guard)
    }
}
impl Drop for Lock {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

enum Notice {
    Progress(String, Option<u32>),
    Done(Result<String>),
}
struct Job {
    tx: Option<Sender<Notice>>,
    state: Arc<AtomicU8>,
}
impl Job {
    fn progress(&self, message: &str, percent: Option<u32>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Notice::Progress(message.into(), percent));
        }
    }
    fn live(&self) -> Result<()> {
        if self.state.load(Ordering::Acquire) == CANCEL {
            return Err(Failure::new(1602, "已取消安装，未切换程序。"));
        }
        Ok(())
    }
    fn begin(&self) -> Result<()> {
        self.state
            .compare_exchange(0, APPLY, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| Failure::new(1602, "已取消安装，未切换程序。"))
    }
}
fn report(dir: &Path) -> Option<String> {
    let file = dir.join("setup-result.ini");
    let meta = fs::symlink_metadata(&file).ok()?;
    if !meta.is_file() || meta.is_symlink() || meta.len() > 16384 {
        return None;
    }
    let b = fs::read(file).ok()?;
    let raw = b.strip_prefix(&[0xff, 0xfe])?;
    let txt = String::from_utf16(
        &raw.chunks_exact(2)
            .map(|x| u16::from_le_bytes([x[0], x[1]]))
            .collect::<Vec<_>>(),
    )
    .ok()?;
    Some(
        txt.lines()
            .find_map(|s| s.strip_prefix("Text="))?
            .chars()
            .filter(|c| !c.is_control())
            .take(500)
            .collect(),
    )
}
fn invoke(dir: &Path, action: &str, o: &Options, job: &Job) -> Result<String> {
    let status = dir.join("setup-result.ini");
    if status.exists() {
        fs::remove_file(&status).map_err(|e| Failure::io("更新安装状态", e))?
    }
    let waiting = action == "ready"
        || action == "check"
            && !o.quiet
            && !o.verify
            && o.target.join(".codex-studio-install.json").is_file();
    let mut command = Command::new(dir.join("SetupHost.exe"));
    if waiting {
        command.stdin(std::process::Stdio::piped());
    }
    let mut child = command
        .current_dir(dir)
        .arg(if waiting && action == "check" {
            "check-update"
        } else {
            action
        })
        .arg(&o.target)
        .arg(if o.portable { "1" } else { "0" })
        .arg(if o.desktop { "1" } else { "0" })
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| Failure::io("启动原生安装检查", e))?;
    let mut previous = String::new();
    let code = loop {
        if waiting && job.state.load(Ordering::Acquire) == CANCEL {
            drop(child.stdin.take());
        }
        if let Some(exit) = child
            .try_wait()
            .map_err(|e| Failure::io("等待安装助手", e))?
        {
            break exit.code().unwrap_or(20);
        }
        if !o.quiet
            && let Some(now) = report(dir)
            && now != previous
        {
            job.progress(&now, None);
            previous = now;
        }
        std::thread::sleep(Duration::from_millis(if waiting {
            160
        } else if action == "check" {
            55
        } else {
            290
        }));
    };
    let text = report(dir).filter(|s| !s.is_empty()).unwrap_or_else(|| {
        if code == 0 {
            "安装操作已完成。".into()
        } else {
            "安装助手未正常结束，请检查安装目录和可用空间。".into()
        }
    });
    if code != 0 {
        return Err(Failure::new(code, text));
    }
    Ok(text)
}
fn execute(o: &Options) -> Result<()> {
    let _guard = Lock::acquire()?;
    let file = env::current_exe().map_err(|e| Failure::io("读取安装向导位置", e))?;
    if o.quiet {
        let job = Job {
            tx: None,
            state: Arc::new(AtomicU8::new(0)),
        };
        let result = package::run(&file, o, &job)?;
        println!("{result}");
        return Ok(());
    }
    if !ui::welcome(o) {
        return Err(Failure::new(1602, "已取消安装，未更改程序。"));
    }
    // 确认后才挡住同目录的新启动，取消或完成即释放；不阻止既有窗口自行退出。
    let gate = Lock::new(update_sync::channel(&o.target, "install"), true)?;
    let (tx, rx) = mpsc::channel();
    let state = Arc::new(AtomicU8::new(0));
    let request = o.clone();
    let task = Job {
        tx: Some(tx.clone()),
        state: state.clone(),
    };
    let (ready, wait) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        if wait.recv().is_err() {
            return;
        }
        let result = package::run(&file, &request, &task);
        let _ = tx.send(Notice::Done(result));
    });
    let result = ui::progress(rx, state, ready, gate.0);
    if handle.join().is_err() {
        return Err(Failure::new(20, "安装助手意外停止。"));
    }
    drop(gate);
    let message = result?;
    if ui::success(o, &message) {
        let launcher = o.target.join("desktop").join("Codex Studio.exe");
        Command::new(launcher)
            .current_dir(&o.target)
            .arg("--official")
            .spawn()
            .map_err(|_| {
                Failure::new(
                    20,
                    "已安装，但未能打开启动器。请从开始菜单重新打开 Studio。",
                )
            })?;
    }
    Ok(())
}
fn main() {
    unsafe {
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
    let args: Vec<String> = env::args_os()
        .skip(1)
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    let quiet = args.iter().any(|s| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "/s" | "/verify" | "--verify-only"
        )
    });
    // 只读验包不需要 Windows 配置文件或安装位置；此分支从不运行助手。
    let verify = args
        .iter()
        .any(|s| matches!(s.to_ascii_lowercase().as_str(), "/verify" | "--verify-only"));
    let options = if verify {
        let default = env::temp_dir().join("Codex Studio");
        parse(&args, &default).and_then(|o| {
            if o.verify {
                Ok(o)
            } else {
                Err(Failure::new(12, "只读验包参数位置不正确。"))
            }
        })
    } else {
        standard().and_then(|d| parse(&args, &d))
    };
    if let Err(e) = options.and_then(|o| execute(&o)) {
        if quiet {
            eprintln!("{}（代码 {}）", e.text, e.code)
        } else if e.code != 1602 {
            ui::error(&e)
        }
        std::process::exit(e.code)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_install_parameters() {
        let root = Path::new(r"C:\Programs\Codex Studio");
        for a in [
            vec!["/S", "/PORTABLE", r"/D=C:\测试 安装\Codex Studio"],
            vec!["/S", "/PORTABLE", r"/D=C:\测试", "安装\\Codex", "Studio"],
        ] {
            let p = parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>(), root).unwrap();
            assert!(p.quiet && p.portable && !p.desktop);
            assert_eq!(p.target, PathBuf::from(r"C:\测试 安装\Codex Studio"))
        }
        for a in [
            vec!["/PORTABLE"],
            vec![r"/D=C:\test\Codex Studio"],
            vec!["/portable", r"/D=C:\Programs\Codex Studio"],
            vec!["/x"],
        ] {
            assert!(parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>(), root).is_err());
        }
        assert!(parse(&["/VERIFY".into()], root).unwrap().verify)
    }
    #[test]
    fn cancel_before_switch() {
        let x = Job {
            tx: None,
            state: Arc::new(AtomicU8::new(CANCEL)),
        };
        assert!(x.begin().is_err());
        assert!(x.live().is_err());
        let y = Job {
            tx: None,
            state: Arc::new(AtomicU8::new(0)),
        };
        y.begin().unwrap();
        assert_eq!(y.state.load(Ordering::Acquire), APPLY);
    }
}
