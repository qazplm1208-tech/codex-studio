//! 通过两条只给本次 Edge 子进程继承的匿名管道通信。不枚举、连接或复用日常浏览器。
//! 先挂入独立作业对象再恢复主线程。父进程退出或取消时，一并回收本次浏览器进程树。
use super::profile::Profile;
use crate::{Res, V, json, plain, wide};
use std::ffi::c_void;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::mem::{size_of, zeroed};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::{JobObjects::*, Pipes::CreatePipe, Threading::*};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

pub(super) fn program() -> Option<PathBuf> {
    // MCP 宿主可能只传一个 ProgramFiles 变量。经系统已知目录定位，不搜索 PATH 或用户工作区。
    use windows_sys::Win32::UI::Shell::{
        FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, SHGetKnownFolderPath,
    };
    for id in [FOLDERID_ProgramFilesX86, FOLDERID_ProgramFiles] {
        let root = unsafe {
            let mut path = null_mut();
            let hr = SHGetKnownFolderPath(&id, 0, null_mut(), &mut path);
            if path.is_null() {
                continue;
            }
            let value = if hr >= 0 {
                windows::core::PWSTR(path).to_string().ok()
            } else {
                None
            };
            windows::Win32::System::Com::CoTaskMemFree(Some(path.cast()));
            value
        };
        if let Some(dir) = root {
            let path = PathBuf::from(dir).join(r"Microsoft\Edge\Application\msedge.exe");
            if path.is_absolute() && plain(&path) {
                return Some(path);
            }
        }
    }
    None
}
fn os(reason: &str) -> String {
    format!(
        "{reason}（Windows {}）。",
        std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
    )
}
unsafe fn own(h: HANDLE) -> OwnedHandle {
    unsafe { OwnedHandle::from_raw_handle(h) }
}
fn ends(send: bool) -> Res<(File, OwnedHandle)> {
    unsafe {
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: null_mut(),
            bInheritHandle: 1,
        };
        let (mut r, mut w) = (null_mut(), null_mut());
        if CreatePipe(&mut r, &mut w, &sa, 65536) == 0 {
            return Err(os("无法建立浏览器管道"));
        }
        let (parent, child) = if send {
            (own(w), own(r))
        } else {
            (own(r), own(w))
        };
        if SetHandleInformation(parent.as_raw_handle(), HANDLE_FLAG_INHERIT, 0) == 0 {
            return Err(os("无法限制句柄继承"));
        }
        Ok((File::from(parent), child))
    }
}
struct AttrList(LPPROC_THREAD_ATTRIBUTE_LIST);
impl Drop for AttrList {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.0) }
    }
}
fn environment(profile: &Path) -> Res<Vec<u16>> {
    // Edge 不能继承聊天目录、代理凭据或调用方的其他环境变量。浏览数据、应用缓存和临时目录分开放置。
    // 不伪造 USERPROFILE。WinINet 会在伪造的系统配置中创建由系统持有的缓存占位文件。
    let mut vars = std::collections::BTreeMap::new();
    for name in [
        "SystemRoot",
        "WINDIR",
        "SystemDrive",
        "ProgramData",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
    ] {
        if let Some(v) = std::env::var_os(name) {
            vars.insert(name.to_ascii_uppercase(), v);
        }
    }
    let root = profile.join("p");
    for (key, path) in [
        ("APPDATA", root.join("AppData\\Roaming")),
        ("LOCALAPPDATA", root.join("AppData\\Local")),
        ("TEMP", profile.join("tmp")),
        ("TMP", profile.join("tmp")),
    ] {
        std::fs::create_dir_all(&path).map_err(|_| "无法创建本次浏览器数据目录。")?;
        vars.insert(key.to_owned(), path.into_os_string());
    }
    let mut result = Vec::new();
    for (key, value) in vars {
        let mut pair = std::ffi::OsString::from(key + "=");
        pair.push(value);
        result.extend(wide(pair))
    }
    result.push(0);
    Ok(result)
}
pub(super) fn new_job() -> Res<OwnedHandle> {
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return Err(os("无法初始化浏览器作业"));
        }
        let job = own(job);
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const c_void,
            size_of_val(&info) as u32,
        ) == 0
        {
            return Err(os("无法启用浏览器退出回收"));
        }
        Ok(job)
    }
}
pub(super) fn idle(job: &OwnedHandle, wait: Duration) -> bool {
    let stop = Instant::now() + wait;
    loop {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        if unsafe {
            QueryInformationJobObject(
                job.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                size_of_val(&info) as u32,
                null_mut(),
            )
        } == 0
        {
            return false;
        }
        if info.ActiveProcesses == 0 {
            return true;
        }
        if Instant::now() >= stop {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn start(
    exe: &Path,
    profile: &Path,
    handles: [HANDLE; 2],
    job: &OwnedHandle,
    reclaim: bool,
) -> Res<OwnedHandle> {
    let path = exe.to_str().ok_or("浏览器路径无效。")?;
    let env = environment(profile)?;
    let data_dir = profile.join("edge");
    let home = data_dir.to_str().ok_or("临时目录路径无效。")?;
    if [path, home]
        .iter()
        .any(|x| x.contains('"') || x.chars().any(char::is_control))
    {
        return Err("本机路径含非法字符。".into());
    }
    let line = format!(
        "\"{path}\" --headless=new --enable-automation --edge-skip-compat-layer-relaunch --inprivate --no-first-run --no-default-browser-check --disable-extensions --disable-background-networking --disable-sync --disable-component-update --disable-notifications --disable-default-apps --disable-background-mode --mute-audio --window-size=1280,800 --remote-debugging-pipe --remote-debugging-io-pipes={},{} \"--user-data-dir={home}\" about:blank",
        handles[0] as usize, handles[1] as usize
    );
    let mut cmd = wide(line);
    unsafe {
        let mut size = 0usize;
        let count = if reclaim { 2 } else { 1 };
        InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size);
        if size == 0 || size > 65536 {
            return Err(os("无法确定进程属性容量"));
        }
        let mut data = vec![0usize; size.div_ceil(size_of::<usize>())];
        let attrs = data.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
        if InitializeProcThreadAttributeList(attrs, count, 0, &mut size) == 0 {
            return Err(os("无法初始化进程属性"));
        }
        let _list = AttrList(attrs);
        if UpdateProcThreadAttribute(
            attrs,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            handles.as_ptr().cast(),
            size_of_val(&handles),
            null_mut(),
            null(),
        ) == 0
        {
            return Err(os("无法隔离浏览器继承的管道"));
        }
        // 新会话在创建进程时就入作业，消除宿主在创建与挂接之间退出的空档。
        let jobs = [job.as_raw_handle()];
        if reclaim
            && UpdateProcThreadAttribute(
                attrs,
                0,
                PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
                jobs.as_ptr().cast(),
                size_of_val(&jobs),
                null_mut(),
                null(),
            ) == 0
        {
            return Err(os("无法绑定浏览器作业"));
        }
        let mut startup: STARTUPINFOEXW = zeroed();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESHOWWINDOW;
        startup.StartupInfo.wShowWindow = SW_HIDE as u16;
        startup.lpAttributeList = attrs;
        let mut pi: PROCESS_INFORMATION = zeroed();
        if CreateProcessW(
            wide(exe).as_ptr(),
            cmd.as_mut_ptr(),
            null(),
            null(),
            1,
            CREATE_SUSPENDED
                | CREATE_NO_WINDOW
                | EXTENDED_STARTUPINFO_PRESENT
                | CREATE_UNICODE_ENVIRONMENT,
            env.as_ptr().cast(),
            wide(profile).as_ptr(),
            &startup.StartupInfo,
            &mut pi,
        ) == 0
        {
            return Err(os("无法启动独立 Edge"));
        }
        let process = own(pi.hProcess);
        let thread = own(pi.hThread);
        if (!reclaim && AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) == 0)
            || ResumeThread(thread.as_raw_handle()) == u32::MAX
        {
            let why = os("无法在独立作业中运行 Edge");
            TerminateProcess(process.as_raw_handle(), 1);
            return Err(why);
        }
        Ok(process)
    }
}
pub(super) struct Pipe {
    job: OwnedHandle,
    process: OwnedHandle,
    out: File,
    input: Receiver<V>,
    serial: u64,
    pub session: String,
    _profile: Profile,
}
impl Pipe {
    pub fn new(reclaim: bool) -> Res<Self> {
        let exe = program().ok_or("找不到系统安装的 Edge。不会接管现有浏览器。")?;
        let (profile, job) = Profile::open(reclaim)?;
        let (out, r) = ends(true)?;
        let (input, w) = ends(false)?;
        let process = start(
            &exe,
            profile.path(),
            [r.as_raw_handle(), w.as_raw_handle()],
            &job,
            reclaim,
        )?;
        drop(r);
        drop(w);
        let (tx, rx) = sync_channel(32);
        std::thread::spawn(move || {
            let mut reader = BufReader::new(input);
            loop {
                let mut b = vec![];
                if (&mut reader)
                    .take(4 * 1024 * 1024 + 1)
                    .read_until(0, &mut b)
                    .is_err()
                    || b.pop() != Some(0)
                {
                    break;
                }
                let Ok(v) = serde_json::from_slice::<V>(&b) else {
                    break;
                };
                if (v["id"].is_number()
                    || matches!(
                        v["method"].as_str(),
                        Some(
                            "Page.windowOpen"
                                | "Page.javascriptDialogOpening"
                                | "Page.fileChooserOpened"
                                | "Inspector.detached"
                        )
                    ))
                    && tx.send(v).is_err()
                {
                    break;
                }
            }
        });
        let mut pipe = Self {
            job,
            process,
            out,
            input: rx,
            serial: 0,
            session: String::new(),
            _profile: profile,
        };
        pipe.call("Browser.getVersion", json!({}))
            .map_err(|e| unsafe {
                WaitForSingleObject(pipe.process.as_raw_handle(), 300);
                let mut exit = 0;
                GetExitCodeProcess(pipe.process.as_raw_handle(), &mut exit);
                format!("{e}（状态 {exit}）")
            })?;
        let targets = pipe.call("Target.getTargets", json!({}))?;
        let target = targets["targetInfos"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|x| x["type"] == "page" && x["url"] == "about:blank")
            .and_then(|x| x["targetId"].as_str())
            .ok_or("未找到本次启动的空白页。")?;
        let attachment = pipe.call(
            "Target.attachToTarget",
            json!({"targetId":target,"flatten":true}),
        )?;
        pipe.session = attachment["sessionId"]
            .as_str()
            .ok_or("无法连接本次启动的空白页。")?
            .to_string();
        pipe.call("Page.enable", json!({}))?;
        pipe.call(
            "Page.setInterceptFileChooserDialog",
            json!({"enabled":true}),
        )?;
        pipe.call("Network.enable", json!({}))?;
        pipe.call(
            "Network.setBlockedURLs",
            json!({"urls":["file:*","filesystem:*","chrome:*","edge:*","devtools:*","ftp:*"]}),
        )?;
        pipe.call(
            "Emulation.setDeviceMetricsOverride",
            json!({"width":1280,"height":800,"deviceScaleFactor":1,"mobile":false}),
        )?;
        pipe.call("Page.setDownloadBehavior", json!({"behavior":"deny"}))?;
        Ok(pipe)
    }
    pub fn call(&mut self, method: &str, params: V) -> Res<V> {
        self.serial += 1;
        let mut msg = json!({"id":self.serial,"method":method,"params":params});
        if !self.session.is_empty() && !method.starts_with("Browser.") {
            msg["sessionId"] = json!(self.session)
        }
        let mut b = serde_json::to_vec(&msg).map_err(|_| "无法编码浏览器请求。")?;
        b.push(0);
        self.out.write_all(&b).map_err(|_| "浏览器连接已断开。")?;
        let end = Instant::now() + Duration::from_secs(9);
        loop {
            let v = self
                .input
                .recv_timeout(end.saturating_duration_since(Instant::now()))
                .map_err(|_| "浏览器响应超时或已退出，请重新打开页面。")?;
            if v["method"].is_string() {
                return Err("页面要求文件选择、弹窗或会话已中断，已停止后台操作。".into());
            }
            if v["id"] != self.serial {
                continue;
            }
            if v.get("error").is_some() {
                return Err(format!("浏览器未完成 {method}，请重新核对状态。"));
            }
            return Ok(v["result"].clone());
        }
    }
}
impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = self
            .out
            .write_all(b"{\"id\":0,\"method\":\"Browser.close\"}\0");
        unsafe {
            if WaitForSingleObject(self.process.as_raw_handle(), 1000) != WAIT_OBJECT_0 {
                TerminateJobObject(self.job.as_raw_handle(), 1);
                WaitForSingleObject(self.process.as_raw_handle(), 1200);
            }
            // 浏览器主进程退出时，网络和缓存子进程可能尚未释放临时配置中的文件。
            if !idle(&self.job, Duration::from_millis(950)) {
                TerminateJobObject(self.job.as_raw_handle(), 1);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "只启动带有隔离临时目录的无界面 Edge，确认双管道收发和回收。"]
    fn headless_pipe() {
        let mut client = super::Pipe::new(false).unwrap();
        let path = client._profile.path().to_owned();
        assert!(
            client.call("Page.getFrameTree", crate::json!({})).unwrap()["frameTree"]["frame"]["url"]
                == "about:blank"
        );
        drop(client);
        assert!(!path.exists());
    }
}
