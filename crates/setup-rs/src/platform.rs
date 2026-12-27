//! Windows 本机互斥、目录权限和精确的进程路径检查。绝不按进程名终止用户程序。
use crate::{
    fault::{Fault, Result, check},
    files::{self, guard, lower, wide},
};
use std::{
    ffi::{OsString, c_void},
    io,
    mem::size_of,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    ptr,
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{
        Authorization::*, GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
        TokenUser,
    },
    Storage::FileSystem::CreateDirectoryW,
    System::{Diagnostics::ToolHelp::*, Threading::*},
};

pub struct Handle(pub HANDLE);
impl Handle {
    pub fn from(raw: HANDLE, code: i32, phase: &'static str) -> Result<Self> {
        if raw.is_null() || raw == INVALID_HANDLE_VALUE {
            return Err(Fault::io(code, phase, io::Error::last_os_error()));
        }
        Ok(Self(raw))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

struct Local(*mut c_void);
impl Drop for Local {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}

const SETUP_LOCK: &str = r"Local\CodexStudio-01774-Setup";
pub struct NamedLock(Handle);

// 父进程仍持有维护锁时，卸载工作进程先保留对同名内核对象的引用。
// 原进程退出至接管的间隙，其他安装器仍会收到 ERROR_ALREADY_EXISTS。
pub struct PendingSetup(Handle);
impl PendingSetup {
    pub fn open() -> Result<Self> {
        let handle = Handle::from(
            unsafe {
                OpenMutexW(
                    SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE,
                    0,
                    wide(SETUP_LOCK).as_ptr(),
                )
            },
            21,
            "核对卸载维护锁",
        )?;
        Ok(Self(handle))
    }
    pub fn acquire(self) -> Result<NamedLock> {
        match unsafe { WaitForSingleObject(self.0.0, 30000) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(NamedLock(self.0)),
            _ => Err(Fault::new(21, "未能接续本次卸载锁。")),
        }
    }
}
impl NamedLock {
    pub fn acquire(name: &str, timeout: u32) -> Result<Option<Self>> {
        let lock = Handle::from(
            unsafe { CreateMutexW(ptr::null(), 0, wide(name).as_ptr()) },
            21,
            "创建维护互斥量",
        )?;
        match unsafe { WaitForSingleObject(lock.0, timeout) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Some(Self(lock))),
            WAIT_TIMEOUT => Ok(None),
            _ => Err(Fault::io(21, "等待维护锁", io::Error::last_os_error())),
        }
    }

    pub fn setup() -> Result<Self> {
        // Rust 引导器与旧版安装器使用同一名称，安装、回退、卸载不能并行切换。
        let name = wide(SETUP_LOCK);
        let handle = unsafe { CreateMutexW(ptr::null(), 1, name.as_ptr()) };
        let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let handle = Handle::from(handle, 21, "检查安装锁")?;
        check(!existed, 21, "另一个安装、卸载或回退操作尚未结束。")?;
        Ok(Self(handle))
    }
}
impl Drop for NamedLock {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0.0);
        }
    }
}

fn access_error() -> Fault {
    Fault::io(18, "设置本机目录访问权限", io::Error::last_os_error())
}

fn user_sid() -> Result<String> {
    let mut raw = ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) } == 0 {
        return Err(access_error());
    }
    let token = Handle::from(raw, 18, "读取当前用户 SID")?;
    let mut needed = 0;
    unsafe {
        GetTokenInformation(token.0, TokenUser, ptr::null_mut(), 0, &mut needed);
    }
    check(
        needed >= size_of::<TOKEN_USER>() as u32 && needed < 65536,
        18,
        "无法取得当前用户的访问标识。",
    )?;
    let mut storage = vec![0usize; (needed as usize).div_ceil(size_of::<usize>())];
    let data = storage.as_mut_ptr().cast::<c_void>();
    if unsafe { GetTokenInformation(token.0, TokenUser, data, needed, &mut needed) } == 0 {
        return Err(access_error());
    }
    // 缓冲区已按指针宽度对齐，Windows 已按 TOKEN_USER 填充。
    let sid = unsafe { (*data.cast::<TOKEN_USER>()).User.Sid };
    let mut text = ptr::null_mut();
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(access_error());
    }
    let _guard = Local(text.cast());
    let mut n = 0;
    while n < 200 && unsafe { *text.add(n) } != 0 {
        n += 1;
    }
    check(n > 0 && n < 200, 18, "无法读取用户的访问标识。")?;
    String::from_utf16(unsafe { std::slice::from_raw_parts(text, n) })
        .map_err(|_| Fault::new(18, "用户访问标识无效。"))
}

// 第一次创建即限制为当前用户和 LocalSystem，避免先创建宽松目录再修改权限的时间窗口。
pub fn private_dir(path: &Path, existing_ok: bool) -> Result<()> {
    guard(path)?;
    if files::inspect_dir(path)? {
        return check(existing_ok, 12, "专用临时目录已存在。");
    }
    files::ensure_dir(files::parent(path)?)?;
    let sid = user_sid()?;
    let acl = wide(format!("O:{sid}D:P(A;OICI;FA;;;{sid})(A;OICI;FA;;;SY)"));
    let mut descriptor = ptr::null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            acl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            ptr::null_mut(),
        )
    } == 0
    {
        return Err(access_error());
    }
    let _guard = Local(descriptor);
    let attr = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    if unsafe { CreateDirectoryW(files::long_path(path).as_ptr(), &attr) } == 0 {
        return Err(access_error());
    }
    guard(path)
}

pub fn processes(mut inspect: impl FnMut(&PROCESSENTRY32W) -> bool) -> Result<bool> {
    let shot = Handle::from(
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) },
        13,
        "读取进程目录",
    )?;
    let mut row = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut more = unsafe { Process32FirstW(shot.0, &mut row) } != 0;
    while more {
        if inspect(&row) {
            return Ok(true);
        }
        more = unsafe { Process32NextW(shot.0, &mut row) } != 0;
    }
    let err = unsafe { GetLastError() };
    if err != ERROR_NO_MORE_FILES {
        return Err(Fault::io(
            13,
            "检查本机在用进程",
            io::Error::from_raw_os_error(err as i32),
        ));
    }
    Ok(false)
}

pub fn process_path(handle: HANDLE) -> Option<PathBuf> {
    let mut buf = vec![0u16; 32768];
    let mut size = buf.len() as u32;
    if unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size) } == 0 {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&buf[..size as usize])))
}

pub fn query(pid: u32) -> Option<Handle> {
    Handle::from(
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) },
        13,
        "读取本程序路径",
    )
    .ok()
}

pub fn named(row: &PROCESSENTRY32W) -> String {
    let n = row
        .szExeFile
        .iter()
        .position(|v| *v == 0)
        .unwrap_or(row.szExeFile.len());
    String::from_utf16_lossy(&row.szExeFile[..n]).to_ascii_lowercase()
}

pub fn running(target: &Path) -> Result<bool> {
    Ok(blocker(target)?.is_some())
}

// 只报告此安装目录的占用种类，不读窗口内容，不关闭进程。
pub fn blocker(target: &Path) -> Result<Option<&'static str>> {
    if !files::inspect_dir(target)? {
        return Ok(None);
    }
    let prefix = format!("{}\\", lower(target));
    let mut reason = None;
    processes(|record| {
        let name = named(record);
        if !matches!(
            name.as_str(),
            "codex studio.exe"
                | "chatgpt.exe"
                | "officialdesktop.exe"
                | "studiomemory.exe"
                | "codex-studio-native.exe"
                | "codex-studio-app-server.exe"
                | "codex.exe"
                | "skydive.exe"
                | "studio-transcribe.exe"
                | "studio-dictation-stream.exe"
                | "studioruntime.exe"
                | "studiosetup.exe"
                | "studioarchive.exe"
                | "studiodesktop.exe"
                | "studiovoice.exe"
                | "codex-code-mode-host.exe"
                | "codex-command-runner.exe"
                | "codex-windows-sandbox-service.exe"
                | "codex-windows-sandbox-setup.exe"
        ) {
            return false;
        }
        if let Some(p) = query(record.th32ProcessID)
            && let Some(file) = process_path(p.0)
        {
            if lower(&file).starts_with(&prefix) {
                reason = Some(match name.as_str() {
                    "skydive.exe" => "Skydive 还在运行。请退出 Skydive。",
                    "chatgpt.exe" | "studiodesktop.exe" => {
                        "请保存工作，然后从系统托盘彻底退出 Codex Studio。"
                    }
                    "codex studio.exe" => "请关闭旧版 Studio 的启动提示或其他检查更新窗口。",
                    _ => "Studio 的后台组件还在运行。请确认已从系统托盘退出 Studio 和 Skydive。",
                });
                // 优先提醒用户直接能关闭的程序，启动器与后台服务会自行收尾。
                return matches!(
                    name.as_str(),
                    "chatgpt.exe" | "skydive.exe" | "studiodesktop.exe"
                );
            }
        }
        false
    })?;
    Ok(reason)
}

pub fn idle(target: &Path) -> Result<()> {
    check(
        !running(target)?,
        13,
        "此目录的 Studio 仍在运行。请从托盘退出 Studio 和 Skydive 后重试。",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_session_protection() {
        let tag = format!(r"Local\StudioTests-{}", files::uuid(32));
        let held = NamedLock::acquire(&tag, 0).unwrap().unwrap();
        let t = std::thread::spawn(move || NamedLock::acquire(&tag, 0).unwrap().is_none());
        assert!(t.join().unwrap());
        drop(held);
    }

    #[test]
    fn private_fixture() {
        let box_dir = std::env::temp_dir().join(format!("private-{}", files::uuid(12)));
        private_dir(&box_dir, false).unwrap();
        assert!(private_dir(&box_dir, false).is_err());
        std::fs::remove_dir(box_dir).unwrap();
    }
}
