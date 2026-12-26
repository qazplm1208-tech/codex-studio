//! 候选握手在独立的 Windows 作业对象和独立用户目录中进行。
//! 进程先挂起，成功加入作业后才启动。异常和超时仅回收本次作业中的进程。
use crate::{
    fault::{Fault, IoResult, Result, check},
    files::{self, digest, guard, label, parent, same, small_file, under, wide},
    platform::{self, Handle},
};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::{self, File},
    io::{self, Read},
    mem::size_of,
    os::windows::{ffi::OsStrExt, io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    ptr, thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::System::{Com::*, Variant::VARIANT, Wmi::*},
    core::{BSTR, w},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{JobObjects::*, Threading::*},
};

const BASIC: &[&str] = &[
    "SystemRoot",
    "WINDIR",
    "TEMP",
    "TMP",
    "USERPROFILE",
    "LOCALAPPDATA",
    "APPDATA",
    "PROGRAMFILES",
    "ProgramData",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "SystemDrive",
    "USERNAME",
    "HOMEDRIVE",
    "HOMEPATH",
    "COMSPEC",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "PUBLIC",
    "ALLUSERSPROFILE",
];

pub struct Com;
impl Com {
    pub fn init() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .map_err(|_| Fault::new(17, "无法初始化 Windows 桌面组件。"))?;
        Ok(Self)
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn safe_env() -> BTreeMap<String, OsString> {
    let mut env = BTreeMap::new();
    for k in BASIC {
        if let Some(v) = std::env::var_os(k) {
            env.insert(k.to_ascii_uppercase(), v);
        }
    }
    if let Some(d) = std::env::var_os("SystemRoot") {
        let root = PathBuf::from(&d);
        if let Ok(path) = std::env::join_paths([
            root.join("System32"),
            root.clone(),
            root.join(r"System32\WindowsPowerShell\v1.0"),
        ]) {
            env.insert("PATH".into(), path);
        }
    }
    env
}

pub fn command(exe: &Path, cwd: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.current_dir(cwd)
        .env_clear()
        .envs(safe_env())
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

// 备份和版本探测的子进程只允许输出一条成功信息，避免未消费输出造成死锁。
pub fn output(
    mut command: Command,
    timeout: Duration,
    code: i32,
    reason: &'static str,
) -> Result<String> {
    let mut proc = command
        .stdout(Stdio::piped())
        .spawn()
        .stage(code, "运行已核验的组件")?;
    let stdout = proc.stdout.take().ok_or_else(|| Fault::new(code, reason))?;
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(65537).read_to_end(&mut bytes).ok()?;
        if bytes.len() > 65536 {
            return None;
        }
        String::from_utf8(bytes).ok()
    });
    let start = Instant::now();
    let status = loop {
        if let Some(exit) = proc.try_wait().stage(code, "等待子进程关闭")? {
            break exit;
        }
        if start.elapsed() > timeout {
            let _ = proc.kill();
            let _ = proc.wait();
            return Err(Fault::new(code, "本地组件运行超时，未切换现有程序。"));
        }
        thread::sleep(Duration::from_millis(30));
    };
    check(status.success(), code, reason)?;
    let end = Instant::now();
    while !reader.is_finished() {
        if end.elapsed() > Duration::from_secs(4) {
            return Err(Fault::new(code, reason));
        }
        thread::sleep(Duration::from_millis(20));
    }
    reader
        .join()
        .ok()
        .flatten()
        .map(|v| v.trim().to_owned())
        .ok_or_else(|| Fault::new(code, reason))
}

fn win_error(phase: &'static str) -> Fault {
    Fault::io(16, phase, io::Error::last_os_error())
}

fn profile_env(profile: &Path, native: &Path) -> Result<Vec<u16>> {
    let mut vars = safe_env();
    let home = profile.join("home");
    let ui = profile.join("ui");
    let lc = profile.join("live-compact");
    let tmp = profile.join("scratch");
    let local = profile.join("Local");
    let roaming = profile.join("Roaming");
    for folder in [&home, &ui, &lc, &tmp, &local, &roaming] {
        fs::create_dir(folder).stage(16, "准备验证目录")?;
    }
    let cfg =
        b"check_for_update_on_startup=false\n[analytics]\nenabled=false\n[features]\nplugins=false\n";
    files::save_new(&home.join("config.toml"), cfg).stage(16, "写入临时握手配置")?;
    for (key, path) in [
        ("CODEX_HOME", &home as &Path),
        ("CODEX_SQLITE_HOME", &home),
        ("USERPROFILE", profile),
        ("HOME", profile),
        ("LOCALAPPDATA", &local),
        ("APPDATA", &roaming),
        ("CODEX_CLI_PATH", native),
        ("CODEX_APP_RUNTIME_CLI_PATH", native),
        ("CODEX_ELECTRON_USER_DATA_PATH", &ui),
        ("CODEX_STUDIO_LC_HOME", &lc),
        ("TEMP", &tmp),
        ("TMP", &tmp),
    ] {
        vars.insert(key.into(), path.as_os_str().to_owned());
    }
    for (k, v) in [
        ("CODEX_APP_SERVER_USE_LOCAL_DAEMON", "0"),
        ("CODEX_STUDIO_LIVE_COMPACT", "1"),
        ("CODEX_STUDIO_DESKTOP", "1"),
    ] {
        vars.insert(k.into(), OsString::from(v));
    }
    // 旧环境中的用户目录不进入本轮候选窗口。
    vars.remove("HOMEDRIVE");
    vars.remove("HOMEPATH");
    let mut block = Vec::new();
    for (k, v) in vars {
        block.extend(k.encode_utf16());
        block.push('=' as u16);
        block.extend(v.encode_wide());
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

struct Attributes {
    slots: Vec<usize>,
}

impl Attributes {
    fn new(handles: &[HANDLE]) -> Result<Self> {
        let mut bytes = 0usize;
        unsafe {
            InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &mut bytes);
        }
        check(
            bytes > 0 && bytes < 65536,
            16,
            "无法限定验证进程的句柄继承范围。",
        )?;
        let mut slots = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let list = slots.as_mut_ptr().cast();
        if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut bytes) } == 0 {
            return Err(win_error("初始化验证进程环境"));
        }
        let attrs = Self { slots };
        if unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                handles.as_ptr().cast(),
                std::mem::size_of_val(handles),
                ptr::null_mut(),
                ptr::null(),
            )
        } == 0
        {
            return Err(win_error("限制进程可继承的句柄"));
        }
        Ok(attrs)
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe {
            DeleteProcThreadAttributeList(self.slots.as_mut_ptr().cast());
        }
    }
}

struct Probe {
    job: Handle,
    process: Handle,
}

impl Probe {
    fn launch(exe: &Path, profile: &Path, native: &Path) -> Result<Self> {
        let job = Handle::from(
            unsafe { CreateJobObjectW(ptr::null(), ptr::null()) },
            16,
            "创建独立的验证作业",
        )?;
        let mut config = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        config.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                ptr::from_ref(&config).cast(),
                size_of_val(&config) as u32,
            )
        } == 0
        {
            return Err(win_error("配置独立验证作业"));
        }
        let path = label(exe)?;
        let data = profile.join("ui");
        let args = format!(
            "\"{path}\" \"--user-data-dir={}\" --no-first-run --start-minimized",
            label(&data)?
        );
        let mut command = wide(args);
        let env = profile_env(profile, native)?;
        let stdin = profile.join("input.txt");
        files::save_new(&stdin, &[]).stage(16, "准备独立验证输入")?;
        let input = File::open(stdin).stage(16, "打开独立验证输入")?;
        let stdout = File::create_new(profile.join("client.txt")).stage(16, "准备握手记录")?;
        let stderr = File::create_new(profile.join("error.txt")).stage(16, "准备握手错误记录")?;
        let handles = [
            input.as_raw_handle(),
            stdout.as_raw_handle(),
            stderr.as_raw_handle(),
        ];
        for h in handles {
            if unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
                return Err(win_error("打开受限的握手记录"));
            }
        }
        let mut attributes = Attributes::new(&handles)?;
        let start = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: size_of::<STARTUPINFOEXW>() as u32,
                dwFlags: STARTF_USESTDHANDLES | STARTF_USESHOWWINDOW,
                wShowWindow: 0,
                hStdInput: handles[0],
                hStdOutput: handles[1],
                hStdError: handles[2],
                ..Default::default()
            },
            lpAttributeList: attributes.slots.as_mut_ptr().cast(),
        };
        let mut pi = PROCESS_INFORMATION::default();
        let flags = CREATE_NO_WINDOW
            | CREATE_SUSPENDED
            | CREATE_UNICODE_ENVIRONMENT
            | EXTENDED_STARTUPINFO_PRESENT;
        // 只传递三只本次创建的文件句柄，不继承任何用户令牌、IPC 通道或旧会话变量。
        if unsafe {
            CreateProcessW(
                wide(exe).as_ptr(),
                command.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                1,
                flags,
                env.as_ptr().cast(),
                wide(parent(exe)?).as_ptr(),
                &start.StartupInfo,
                &mut pi,
            )
        } == 0
        {
            return Err(win_error("启动隔离候选窗口"));
        }
        let process = Handle(pi.hProcess);
        let thread = Handle(pi.hThread);
        if unsafe { AssignProcessToJobObject(job.0, process.0) } == 0
            || unsafe { ResumeThread(thread.0) } == u32::MAX
        {
            let err = win_error("将临时窗口加入独立验证作业");
            unsafe {
                TerminateProcess(process.0, 1);
                WaitForSingleObject(process.0, 3000);
            }
            return Err(err);
        }
        Ok(Self { job, process })
    }

    fn connected(&self, native: &Path, exe: &Path) -> Result<bool> {
        if unsafe { WaitForSingleObject(self.process.0, 0) } != WAIT_TIMEOUT {
            return Ok(false);
        }
        if !platform::process_path(self.process.0).is_some_and(|p| same(&p, exe)) {
            return Ok(false);
        }
        platform::processes(|row| {
            if platform::named(row) != "codex-studio-native.exe" {
                return false;
            }
            // 部分桌面版本由同一个已签名的辅助进程拉起服务。逐一核对该父进程和作业身份。
            let Some(parent) = platform::query(row.th32ParentProcessID) else {
                return false;
            };
            if !platform::process_path(parent.0).is_some_and(|p| same(&p, exe)) {
                return false;
            }
            let mut parent_in_job = 0;
            if unsafe { IsProcessInJob(parent.0, self.job.0, &mut parent_in_job) } == 0
                || parent_in_job == 0
            {
                return false;
            }
            let Some(child) = platform::query(row.th32ProcessID) else {
                return false;
            };
            if !platform::process_path(child.0).is_some_and(|p| same(&p, native)) {
                return false;
            }
            let mut own = 0;
            if unsafe { IsProcessInJob(child.0, self.job.0, &mut own) } == 0 || own == 0 {
                return false;
            }
            command_is_server(row.th32ProcessID).unwrap_or(false)
        })
    }

    fn stop(self) -> Result<()> {
        // 只终止本次创建的匿名作业。无论进程名是否与当前用户窗口相同，都不遍历并强杀其它进程。
        unsafe {
            TerminateJobObject(self.job.0, 0);
        }
        let end = Instant::now();
        while end.elapsed() < Duration::from_secs(8) {
            let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            let mut n = 0;
            if unsafe {
                QueryInformationJobObject(
                    self.job.0,
                    JobObjectBasicAccountingInformation,
                    ptr::from_mut(&mut accounting).cast(),
                    size_of_val(&accounting) as u32,
                    &mut n,
                )
            } != 0
                && accounting.ActiveProcesses == 0
            {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(80));
        }
        Err(Fault::new(16, "临时窗口仍在释放文件。请稍后再试。"))
    }
}

use std::mem::size_of_val;

// 仅查询本次作业中已核对路径和父进程的专用服务。命令行不写入磁盘或日志。
fn command_is_server(pid: u32) -> windows::core::Result<bool> {
    let locator: IWbemLocator =
        unsafe { CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)? };
    let empty = BSTR::new();
    let services = unsafe {
        locator.ConnectServer(
            &BSTR::from(r"ROOT\CIMV2"),
            &empty,
            &empty,
            &empty,
            0,
            &empty,
            None,
        )?
    };
    // 按本机 WMI 的客户端约定使用当前登录用户的 Windows 身份，不提供外部凭据。
    const RPC_C_AUTHN_WINNT: u32 = 10;
    const RPC_C_AUTHZ_NONE: u32 = 0;
    unsafe {
        CoSetProxyBlanket(
            &services,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            windows::core::PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )?;
    }
    let mut row = None;
    let wql = BSTR::from(format!("Win32_Process.Handle=\"{pid}\"").as_str());
    unsafe {
        services.GetObject(
            &wql,
            WBEM_FLAG_RETURN_WBEM_COMPLETE,
            None,
            Some(&mut row),
            None,
        )?;
    }
    let Some(result) = row else {
        return Ok(false);
    };
    let mut data = VARIANT::default();
    unsafe {
        result.Get(w!("CommandLine"), 0, &mut data, None, None)?;
    }
    let line = BSTR::try_from(&data)?.to_string();
    Ok(line
        .split_whitespace()
        .any(|word| word.trim_matches('"') == "app-server"))
}

fn ready_log(text: &[u8]) -> bool {
    String::from_utf8_lossy(text).lines().any(|line| {
        let Some((_, tail)) = line.split_once("appServerVersion=0.177.4 ") else {
            return false;
        };
        let Some((_, state)) = tail.split_once("hostId=local ") else {
            return false;
        };
        state
            .split_ascii_whitespace()
            .any(|field| field == "state=connected")
    })
}

pub fn probe(dir: &Path) -> Result<()> {
    let root = parent(dir)?;
    let isolated = files::special(dir, ".studio-stage-", 16)
        || (files::special(dir, ".cs-ui-", 12) && files::special(root, ".cs-new-", 12));
    check(
        isolated && dir.is_absolute(),
        16,
        "握手只允许在独立候选目录运行。",
    )?;
    guard(dir)?;
    crate::manifest::check_candidate(dir)?;
    let native = under(root, r"engine\bin\codex-studio-native.exe")?;
    let manifest = under(root, r"desktop\resources\app\compact\native.sha256")?;
    guard(parent(&native)?)?;
    guard(parent(&manifest)?)?;
    let bytes = small_file(&manifest, 100)?;
    let expected = std::str::from_utf8(&bytes).unwrap_or("").trim();
    check(
        files::hex(expected, 64) && digest(&native)? == expected,
        16,
        "专用服务摘要与候选记录不匹配。",
    )?;
    let exe = under(dir, "ChatGPT.exe")?;
    crate::package::components(dir)?;
    let scope = files::local_root()?.join("CodexPinned-0.177.4");
    let profile = scope.join(format!("probe-{}", files::uuid(32)));
    platform::private_dir(&profile, false)?;
    let result = (|| -> Result<()> {
        let window = Probe::launch(&exe, &profile, &native)?;
        let begin = Instant::now();
        let log = profile.join("client.txt");
        let mut confirmed = false;
        while begin.elapsed() <= Duration::from_secs(28) {
            thread::sleep(Duration::from_millis(330));
            if unsafe { WaitForSingleObject(window.process.0, 0) } != WAIT_TIMEOUT {
                break;
            }
            let mut buf = Vec::new();
            if let Ok(output) = File::open(&log) {
                let _ = output.take(2048 * 1024).read_to_end(&mut buf);
            }
            if ready_log(&buf) && window.connected(&native, &exe)? {
                confirmed = true;
                break;
            }
        }
        window.stop()?;
        check(
            confirmed,
            16,
            "候选窗口未能与固定的 0.177.4 引擎建立连接，已保留当前版本。",
        )
    })();
    for _ in 0..5 {
        if files::discard(&profile, &scope, "probe-", 32).is_ok() || !profile.exists() {
            break;
        }
        thread::sleep(Duration::from_millis(240));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn connection_is_local_and_pinned() {
        assert!(ready_log(
            b"connected appServerVersion=0.177.4 user=none hostId=local ok=1 state=connected"
        ));
        assert!(!ready_log(
            b"appServerVersion=0.177.5 hostId=local state=connected"
        ));
        assert!(!ready_log(
            b"appServerVersion=0.177.4 hostId=remote state=connected"
        ));
        assert!(!ready_log(
            b"appServerVersion=0.177.4 hostId=local \n state=connected"
        ));
    }
    #[test]
    #[ignore = "只启动独立候选目录的样本，不读取本机账号"]
    fn isolated_connection() {
        let _com = Com::init().unwrap();
        let sample = PathBuf::from(std::env::var_os("STUDIO_QA_STAGE").unwrap());
        probe(&sample).unwrap();
        println!("已确认独立作业内的真实应用服务握手并释放验证进程。");
    }
}
