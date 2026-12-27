//! 用旧版的原版窗口和真正的交互安装包验证“等待、取消、退出后继续”。
//! 只允许 tests/rust-install.ps1 创建的临时便携目录；不操作交互桌面或已有应用。
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env,
    ffi::OsStr,
    fs,
    os::windows::{
        ffi::OsStrExt,
        fs::MetadataExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr::null,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{JobObjects::*, StationsAndDesktops::*, Threading::*},
    UI::{Controls::TDM_CLICK_BUTTON, WindowsAndMessaging::*},
};

const VERSION: &str = env!("CARGO_PKG_VERSION");
fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}
fn file(path: &Path) -> Vec<u8> {
    let m = path.symlink_metadata().unwrap();
    assert!(m.is_file() && m.file_attributes() & 1024 == 0 && m.len() <= 8_000_000);
    fs::read(path).unwrap()
}
fn version(root: &Path) -> String {
    let value: Value =
        serde_json::from_slice(&file(&root.join(".codex-studio-install.json"))).unwrap();
    assert_eq!(value["portable"], true);
    assert_eq!(value["product"], "CodexStudio.Windows.x64.01774");
    assert_eq!(Path::new(value["root"].as_str().unwrap()), root);
    value["version"].as_str().unwrap().to_owned()
}
struct Desk(HDESK, String);
impl Desk {
    fn create() -> Self {
        let name = format!("studio-exit-{}", uuid::Uuid::new_v4().simple());
        let desk = unsafe {
            CreateDesktopW(
                wide(&name).as_ptr(),
                null(),
                null(),
                0,
                DESKTOP_READOBJECTS
                    | DESKTOP_WRITEOBJECTS
                    | DESKTOP_ENUMERATE
                    | DESKTOP_CREATEWINDOW,
                null(),
            )
        };
        assert!(!desk.is_null());
        Self(desk, name)
    }
}
impl Drop for Desk {
    fn drop(&mut self) {
        unsafe {
            CloseDesktop(self.0);
        }
    }
}
struct Child {
    job: OwnedHandle,
    process: OwnedHandle,
    pid: u32,
}
fn owned(h: HANDLE) -> OwnedHandle {
    assert!(!h.is_null() && h != INVALID_HANDLE_VALUE);
    unsafe { OwnedHandle::from_raw_handle(h) }
}
impl Child {
    fn launch(
        desk: &Desk,
        program: &Path,
        args: &str,
        dir: &Path,
        env: &BTreeMap<String, String>,
    ) -> Self {
        let block = env
            .iter()
            .flat_map(|(k, v)| wide(format!("{k}={v}")))
            .chain([0])
            .collect::<Vec<_>>();
        let mut name = wide(&desk.1);
        let mut si = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: name.as_mut_ptr(),
            ..Default::default()
        };
        si.dwFlags = STARTF_USESHOWWINDOW;
        si.wShowWindow = SW_SHOWNOACTIVATE as u16;
        let mut pi = PROCESS_INFORMATION::default();
        let mut line = wide(format!("\"{}\" {args}", program.display()));
        unsafe {
            let job = owned(CreateJobObjectW(null(), null()));
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            assert_ne!(
                SetInformationJobObject(
                    job.as_raw_handle(),
                    JobObjectExtendedLimitInformation,
                    std::ptr::from_ref(&limits).cast(),
                    size_of_val(&limits) as u32
                ),
                0
            );
            assert_ne!(
                CreateProcessW(
                    wide(program).as_ptr(),
                    line.as_mut_ptr(),
                    null(),
                    null(),
                    0,
                    CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
                    block.as_ptr().cast(),
                    wide(dir).as_ptr(),
                    &si,
                    &mut pi
                ),
                0
            );
            let process = owned(pi.hProcess);
            let thread = owned(pi.hThread);
            if AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) == 0
                || ResumeThread(thread.as_raw_handle()) == u32::MAX
            {
                TerminateProcess(process.as_raw_handle(), 1);
                panic!("无法建立隔离作业");
            }
            Self {
                job,
                process,
                pid: pi.dwProcessId,
            }
        }
    }
    fn active(&self) -> bool {
        unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) == WAIT_TIMEOUT }
    }
    fn result(&self, seconds: u32) -> u32 {
        let mut code = 0;
        unsafe {
            assert_eq!(
                WaitForSingleObject(self.process.as_raw_handle(), 1000 * seconds),
                WAIT_OBJECT_0
            );
            assert_ne!(
                GetExitCodeProcess(self.process.as_raw_handle(), &mut code),
                0
            );
        }
        code
    }
    fn window(&self, desk: &Desk, title: Option<&str>) -> Option<HWND> {
        struct Task<'a> {
            pid: u32,
            title: Option<&'a str>,
            window: Option<HWND>,
        }
        unsafe extern "system" fn collect(w: HWND, param: LPARAM) -> i32 {
            let data = unsafe { &mut *(param as *mut Task<'_>) };
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(w, &mut pid);
            }
            if pid != data.pid || unsafe { IsWindowVisible(w) } == 0 {
                return 1;
            }
            if let Some(title) = data.title {
                let mut buffer = [0u16; 128];
                let n = unsafe { GetWindowTextW(w, buffer.as_mut_ptr(), 128) }.max(0) as usize;
                if String::from_utf16_lossy(&buffer[..n]) != title {
                    return 1;
                }
            }
            data.window = Some(w);
            0
        }
        let mut state = Task {
            pid: self.pid,
            title,
            window: None,
        };
        unsafe {
            EnumDesktopWindows(
                desk.0,
                Some(collect),
                std::ptr::from_mut(&mut state) as LPARAM,
            );
        }
        state.window
    }
    fn press(&self, desk: &Desk, button: usize) {
        let hwnd = self
            .window(desk, Some("Codex Studio 安装向导"))
            .expect("测试向导不存在");
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
            assert_eq!(pid, self.pid);
            assert_ne!(PostMessageW(hwnd, TDM_CLICK_BUTTON as u32, button, 0), 0);
        }
    }
}
fn until(seconds: u64, mut test: impl FnMut() -> bool, reason: &str) {
    let start = Instant::now();
    while !test() {
        assert!(start.elapsed() < Duration::from_secs(seconds), "{reason}");
        thread::sleep(Duration::from_millis(120))
    }
}
fn waiting(temp: &Path) -> bool {
    fs::read_dir(temp).unwrap().flatten().any(|item| {
        if !item
            .file_name()
            .to_string_lossy()
            .starts_with("CodexStudio-Setup-")
        {
            return false;
        }
        let path = item.path().join("setup-result.ini");
        let Ok(m) = path.symlink_metadata() else {
            return false;
        };
        if !m.is_file() || m.len() > 16384 {
            return false;
        }
        let Ok(raw) = fs::read(path) else {
            return false;
        };
        let v: Vec<_> = raw
            .chunks_exact(2)
            .map(|x| u16::from_le_bytes([x[0], x[1]]))
            .collect();
        String::from_utf16_lossy(&v).contains("正在等待退出")
    })
}

#[test]
#[ignore = "仅由 rust-install.ps1 在独立桌面和已核验的便携试装目录执行。"]
fn exit_then_update() {
    let root = PathBuf::from(env::var_os("STUDIO_QA_PORTABLE_ROOT").unwrap());
    let installer = PathBuf::from(env::var_os("STUDIO_QA_UPDATE_EXE").unwrap());
    let parent = root.parent().unwrap();
    let name = parent.file_name().unwrap().to_str().unwrap();
    assert!(root.is_absolute() && root.file_name() == Some(OsStr::new("Codex Studio")));
    assert!(
        name.strip_prefix("rolltest-")
            .is_some_and(|t| t.len() == 12 && t.bytes().all(|b| b.is_ascii_hexdigit()))
    );
    assert_eq!(file(&parent.join("trial-only.txt")), name.as_bytes());
    assert!(root.ancestors().all(|p| {
        p.symlink_metadata()
            .is_ok_and(|m| m.is_dir() && m.file_attributes() & 1024 == 0)
    }));
    assert!(installer.is_absolute() && !installer.starts_with(&root));
    assert_eq!(
        installer.file_name().unwrap().to_str().unwrap(),
        format!("Codex-Studio-Setup-{VERSION}-x64.exe")
    );
    let mut setup = fs::File::open(&installer).unwrap();
    assert!(setup.metadata().unwrap().len() < 1 << 30);
    let mut hash = Sha256::new();
    std::io::copy(&mut setup, &mut hash).unwrap();
    assert_eq!(
        format!("{:x}", hash.finalize()),
        env::var("STUDIO_QA_UPDATE_HASH").unwrap()
    );
    let previous = version(&root);
    assert_ne!(previous, VERSION);
    let profile = parent.join("isolated-user");
    let local = profile.join("AppData/Local");
    let temp = profile.join("Temp");
    let home = profile.join("home");
    let mut env = BTreeMap::new();
    for key in [
        "SystemRoot",
        "WINDIR",
        "SystemDrive",
        "ComSpec",
        "PATHEXT",
        "PATH",
        "PROGRAMDATA",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "PROGRAMW6432",
        "COMMONPROGRAMFILES",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
    ] {
        if let Ok(v) = std::env::var(key) {
            env.insert(key.to_owned(), v);
        }
    }
    for (key, path) in [
        ("TEMP", &temp),
        ("TMP", &temp),
        ("LOCALAPPDATA", &local),
        ("USERPROFILE", &profile),
        ("APPDATA", &profile.join("Roaming")),
        ("CODEX_HOME", &home),
        ("CODEX_SQLITE_HOME", &home),
    ] {
        assert!(path.is_dir() && path.symlink_metadata().unwrap().file_attributes() & 1024 == 0);
        env.insert(key.to_owned(), path.display().to_string());
    }
    let gui = profile.join("exit-case");
    fs::create_dir(&gui).unwrap();
    let ui = gui.join("ui");
    fs::create_dir(&ui).unwrap();
    let mut app = env.clone();
    for key in ["CODEX_HOME", "CODEX_SQLITE_HOME"] {
        app.insert(key.into(), gui.display().to_string());
    }
    app.insert(
        "CODEX_ELECTRON_USER_DATA_PATH".into(),
        ui.display().to_string(),
    );
    let native = root.join("engine/bin/codex-studio-native.exe");
    for key in ["CODEX_CLI_PATH", "CODEX_APP_RUNTIME_CLI_PATH"] {
        app.insert(key.into(), native.display().to_string());
    }
    app.insert("CODEX_APP_SERVER_USE_LOCAL_DAEMON".into(), "0".into());
    app.insert("NO_PROXY".into(), "127.0.0.1,localhost".into());
    fs::write(gui.join("config.toml"),"check_for_update_on_startup=false\n[analytics]\nenabled=false\n[features]\nplugins=false\n").unwrap();
    let desk = Desk::create();
    let client = Child::launch(
        &desk,
        &root.join("app/ChatGPT.exe"),
        &format!(
            "\"--user-data-dir={}\" --no-first-run --disable-background-networking --proxy-server=http://127.0.0.1:9",
            ui.display()
        ),
        &root.join("app"),
        &app,
    );
    until(
        35,
        || client.active() && client.window(&desk, None).is_some(),
        "临时客户端未创建窗口",
    );
    let args = format!("/PORTABLE \"/D={}\"", root.display());
    let begin = || {
        let setup = Child::launch(&desk, &installer, &args, parent, &env);
        until(
            15,
            || setup.window(&desk, Some("Codex Studio 安装向导")).is_some(),
            "未出现更新确认",
        );
        setup.press(&desk, 101);
        until(25, || waiting(&temp), "安装器没有进入等待");
        thread::sleep(Duration::from_millis(750));
        assert!(client.active() && setup.active() && waiting(&temp));
        assert_eq!(version(&root), previous);
        setup
    };
    let first = begin();
    first.press(&desk, 2);
    assert_eq!(first.result(15), 1602);
    assert!(client.active() && !waiting(&temp));
    assert_eq!(version(&root), previous);
    println!("等待中取消通过：旧版窗口存活，旧版登记未变，未切换程序。");
    let second = begin();
    let window = client.window(&desk, None).unwrap();
    unsafe {
        PostMessageW(window, WM_CLOSE, 0, 0);
    }
    thread::sleep(Duration::from_millis(800));
    // 托盘驻留时，仅结束本测试创建且持有句柄的旧客户端作业，模拟前端连同插件一起退出。
    // 安装向导在另一个作业中，检测真实进程退出后应自动完成，不再点击更新。
    unsafe {
        TerminateJobObject(client.job.as_raw_handle(), 0);
    }
    client.result(10);
    assert!(second.active());
    println!("已退出原版客户端及其作业，独立安装向导仍存活。");
    until(
        420,
        || {
            assert!(second.active(), "向导随客户端退出");
            let p = root.join(".codex-studio-install.json");
            fs::read(p)
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .is_some_and(|v| v["version"] == VERSION)
        },
        "退出后未自动切换版本",
    );
    until(
        30,
        || {
            second
                .window(&desk, Some("Codex Studio 安装向导"))
                .is_some()
                && !fs::read_dir(&temp).unwrap().flatten().any(|f| {
                    f.file_name()
                        .to_string_lossy()
                        .starts_with("CodexStudio-Setup-")
                })
        },
        "没有收到独立向导的成功页",
    );
    thread::sleep(Duration::from_millis(500));
    second.press(&desk, 2);
    assert_eq!(second.result(15), 0);
    assert_eq!(version(&root), VERSION);
    println!("真实交互更新通过：{previous} → {VERSION}，退出后没有重复点击安装。");
}
