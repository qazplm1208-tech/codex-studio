//! B22：一个临时目录对应一个短命的所有者。它只接受保活管道，不接受路径、PID 或旧目录清单。
//! 宿主被强制结束时不会执行 Drop；管道随之关闭，所有者仍能等待自己的 Edge 作业退出。
use super::pipe;
use crate::{Res, guard, hex_id, id, plain};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::{Child, Command, Stdio};
use std::ptr::null_mut;
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_SHARING_VIOLATION, HANDLE,
};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::{
    JobObjects::TerminateJobObject,
    Threading::{CREATE_NO_WINDOW, GetCurrentProcess, WaitForSingleObject},
};

const START: &[u8; 4] = b"B22\n";
const FAILED: &str = "无法建立本次独立浏览器的临时目录保护。";
const PRESERVE: &str = "无法确认本次目录已安全释放，已保留未回收的内容。";

pub(super) enum Profile {
    Legacy(tempfile::TempDir),
    Guarded(PathBuf, Child),
}
impl Profile {
    pub(super) fn path(&self) -> &Path {
        match self {
            Self::Legacy(dir) => dir.path(),
            Self::Guarded(dir, _) => dir,
        }
    }
    pub(super) fn open(reclaim: bool) -> Res<(Self, OwnedHandle)> {
        if !reclaim {
            let dir = tempfile::Builder::new()
                .prefix("StudioWeb-")
                .tempdir()
                .map_err(|_| "无法创建隔离浏览器临时目录。")?;
            return Ok((Self::Legacy(dir), pipe::new_job()?));
        }
        let exe = std::env::current_exe().map_err(|_| FAILED)?;
        #[cfg(test)]
        let exe = super::tests::web_owner_runtime(&exe);
        if !plain(&exe) {
            return Err(FAILED.into());
        }
        let temp = std::env::temp_dir();
        let mut cmd = Command::new(exe);
        cmd.arg("--studio-web-owner")
            .env_clear()
            .env("TEMP", &temp)
            .env("TMP", &temp)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        for key in ["SystemRoot", "WINDIR", "SystemDrive"] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        let mut child = cmd.spawn().map_err(|_| FAILED)?;
        let mut reply = [0; 40];
        child
            .stdin
            .as_mut()
            .ok_or(FAILED)?
            .write_all(START)
            .map_err(|_| FAILED)?;
        child
            .stdout
            .take()
            .ok_or(FAILED)?
            .read_exact(&mut reply)
            .map_err(|_| FAILED)?;
        let token = std::str::from_utf8(&reply[..32]).map_err(|_| FAILED)?;
        if !hex_id(token, 32, 32) {
            return Err(FAILED.into());
        }
        // 只复制本次子进程刚创建的匿名作业，不借用任何已有的进程或命名作业。
        let remote = u64::from_le_bytes(reply[32..].try_into().unwrap());
        let mut job = null_mut();
        unsafe {
            if DuplicateHandle(
                child.as_raw_handle(),
                remote as HANDLE,
                GetCurrentProcess(),
                &mut job,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            ) == 0
            {
                return Err(FAILED.into());
            }
            Ok((
                Self::Guarded(folder(token), child),
                OwnedHandle::from_raw_handle(job),
            ))
        }
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        if let Self::Guarded(_, child) = self {
            drop(child.stdin.take());
            // 正常 close 等待收尾；慢盘不能无限阻塞宿主，也不能强杀仍在核对目录的所有者。
            unsafe { WaitForSingleObject(child.as_raw_handle(), 3000) };
        }
    }
}

fn folder(token: &str) -> PathBuf {
    std::env::temp_dir().join(format!("StudioWeb-B22-{token}"))
}
pub fn own_profile() -> Res<()> {
    let mut input = io::stdin().lock();
    let mut request = [0; 4];
    if unsafe { GetFileType(input.as_raw_handle()) } != FILE_TYPE_PIPE
        || input.read_exact(&mut request).is_err()
        || &request != START
    {
        return Err(FAILED.into());
    }
    let job = pipe::new_job()?;
    let token = id();
    let root = folder(&token);
    let disk = matches!(root.components().next(),
        Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)));
    if !disk || !root.is_absolute() || root.components().any(|c| c == Component::ParentDir) {
        return Err(FAILED.into());
    }
    guard(&root)?;
    let mut owned = Vec::new();
    let mut prepare = || -> io::Result<()> {
        let entries = ["edge", "p", "tmp"].map(|n| root.join(n));
        for path in std::iter::once(root.clone()).chain(entries) {
            fs::create_dir(&path)?;
            let (pin, identity) = open(&path, true, false)?;
            owned.push((path, identity, pin));
        }
        let mut out = io::stdout().lock();
        out.write_all(token.as_bytes())?;
        out.write_all(&(job.as_raw_handle() as u64).to_le_bytes())?;
        out.flush()
    };
    // 创建途中或握手返回前断开，也只对已经成功创建并固定身份的目录收尾。
    let ready = prepare().is_ok();
    if ready && !matches!(input.read(&mut [0]), Ok(0)) {
        return Err(PRESERVE.into());
    }
    if !pipe::idle(&job, Duration::ZERO) {
        unsafe { TerminateJobObject(job.as_raw_handle(), 1) };
        if !pipe::idle(&job, Duration::from_secs(2)) {
            return Err(PRESERVE.into());
        }
    }
    if !owned.is_empty() {
        let ids: Vec<_> = owned.into_iter().map(|(path, id, _)| (path, id)).collect();
        release(&root, &ids).map_err(|_| PRESERVE)?;
    }
    if ready { Ok(()) } else { Err(FAILED.into()) }
}

type Identity = (u32, u32, u32);

// 运行时不共享删除，防止根和三个入口被换走；回收前重开并核对卷号与文件编号。
// 只按句柄删除。整棵树检查通过以前不删除任何一项，遇到链接、其他入口或占用则保留。
fn open(path: &Path, dir: bool, deleting: bool) -> io::Result<(File, Identity)> {
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | if deleting { DELETE } else { FILE_LIST_DIRECTORY })
        .share_mode(if !deleting {
            FILE_SHARE_READ | FILE_SHARE_WRITE
        } else if dir {
            FILE_SHARE_READ
        } else {
            0
        })
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_READONLY) != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != dir
        || info.nNumberOfLinks != 1
        || info.dwVolumeSerialNumber == 0
        || info.nFileIndexHigh | info.nFileIndexLow == 0
    {
        return Err(io::Error::other(PRESERVE));
    }
    Ok((
        file,
        (info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow),
    ))
}
fn plan(
    path: &Path,
    dir: bool,
    depth: usize,
    ids: &[(PathBuf, Identity)],
    pending: &mut Vec<File>,
) -> io::Result<()> {
    if depth > 64 || pending.len() >= 16_384 {
        return Err(io::Error::other(PRESERVE));
    }
    let (file, current) = open(path, dir, true)?;
    if depth < 2 && !ids.iter().any(|(p, id)| p == path && *id == current) {
        return Err(io::Error::other(PRESERVE));
    }
    if dir {
        let mut count = 0;
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            // 拒绝会被 Win32 规范化成其他路径的文件名。
            if entry.file_name().to_string_lossy().ends_with(['.', ' ']) {
                return Err(io::Error::other(PRESERVE));
            }
            plan(
                &entry.path(),
                entry.file_type()?.is_dir(),
                depth + 1,
                ids,
                pending,
            )?;
            count += 1;
        }
        if depth == 0 && count + 1 != ids.len() {
            return Err(io::Error::other(PRESERVE));
        }
    }
    pending.push(file);
    Ok(())
}
fn release(root: &Path, ids: &[(PathBuf, Identity)]) -> io::Result<()> {
    for delay in [0, 40, 120, 320] {
        std::thread::sleep(Duration::from_millis(delay));
        guard(root).map_err(io::Error::other)?;
        let mut pending = Vec::new();
        match plan(root, true, 0, ids, &mut pending) {
            Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) => continue,
            result => result?,
        }
        let info = FILE_DISPOSITION_INFO { DeleteFile: true };
        for file in pending {
            if unsafe {
                SetFileInformationByHandle(
                    file.as_raw_handle(),
                    FileDispositionInfo,
                    (&info as *const FILE_DISPOSITION_INFO).cast(),
                    size_of_val(&info) as u32,
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        return Ok(());
    }
    Err(io::Error::other(PRESERVE))
}
