//! 只允许启动本次安装的原版窗口。使用显式的两只继承句柄，不开监听端口，不连接已有实例。
use crate::{App, Res, SEPARATE, normalized, plain, wide};
use std::{
    collections::BTreeMap,
    env,
    ffi::{OsStr, OsString},
    fs::File,
    mem::size_of,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    process::Command,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation},
    Security::SECURITY_ATTRIBUTES,
    System::{Pipes::CreatePipe, Threading::*},
};

pub(super) struct Desktop {
    pub process: OwnedHandle,
    pub input: File,
    pub output: File,
}

fn pair(write: bool) -> Res<(File, OwnedHandle)> {
    let mut read_end = null_mut();
    let mut write_end = null_mut();
    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: 1,
    };
    unsafe {
        if CreatePipe(&mut read_end, &mut write_end, &sa, 65536) == 0 {
            return Err("无法分配 Studio 私有通道。".into());
        }
        let take = |h| OwnedHandle::from_raw_handle(h);
        let (user, child) = if write {
            (take(write_end), take(read_end))
        } else {
            (take(read_end), take(write_end))
        };
        if SetHandleInformation(user.as_raw_handle(), HANDLE_FLAG_INHERIT, 0) == 0 {
            return Err("未能隔离本机通道句柄。".into());
        }
        Ok((File::from(user), child))
    }
}
struct Attributes(LPPROC_THREAD_ATTRIBUTE_LIST);
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.0) }
    }
}

// 保持 launch_plan 已经设置和剔除的环境，不在子进程间共用可变的全局环境。
fn environment(cmd: &Command) -> Res<Vec<u16>> {
    let mut entries: BTreeMap<OsString, (OsString, OsString)> = BTreeMap::new();
    for (k, v) in env::vars_os() {
        entries.insert(k.to_ascii_uppercase(), (k, v));
    }
    for (k, v) in cmd.get_envs() {
        let key = k.to_ascii_uppercase();
        match v {
            Some(value) => {
                entries.insert(key, (k.to_os_string(), value.to_os_string()));
            }
            None => {
                entries.remove(&key);
            }
        }
    }
    let mut out = Vec::new();
    for (_, (k, v)) in entries {
        out.extend(k.encode_wide());
        out.push('=' as u16);
        out.extend(v.encode_wide());
        out.push(0);
    }
    if out.contains(&0) && out.len() < 1_048_576 {
        out.push(0);
        Ok(out)
    } else {
        Err("原版启动环境无效。".into())
    }
}
fn argument(s: &OsStr) -> Res<String> {
    let s = s.to_str().ok_or("原版启动参数不是有效的本机路径。")?;
    if s.contains('"') || s.ends_with('\\') || s.chars().any(char::is_control) {
        return Err("原版启动参数无效。".into());
    }
    Ok(format!("\"{s}\""))
}

pub(super) fn start(ctx: &App, cmd: &Command) -> Res<Desktop> {
    let exe = ctx.root.join("app/ChatGPT.exe");
    if !plain(&exe)
        || !exe.is_absolute()
        || normalized(Path::new(cmd.get_program())) != normalized(&exe)
        || cmd.get_current_dir() != exe.parent()
    {
        return Err("Studio 只随本安装的官方窗口启动。".into());
    }
    let profile = format!(
        "--user-data-dir={}",
        ctx.store.join("studio-official-ui").display()
    );
    if !cmd.get_args().any(|a| a == OsStr::new(&profile))
        || cmd
            .get_args()
            .any(|a| a.to_string_lossy().starts_with("--remote-debugging"))
    {
        return Err("原版窗口参数或资料目录不匹配。".into());
    }
    let (output, read_child) = pair(true)?;
    let (input, write_child) = pair(false)?;
    let handles: [HANDLE; 2] = [read_child.as_raw_handle(), write_child.as_raw_handle()];
    let mut args = vec![
        argument(exe.as_os_str())?,
        "--remote-debugging-pipe".into(),
        format!(
            "--remote-debugging-io-pipes={},{}",
            handles[0] as usize, handles[1] as usize
        ),
    ];
    for a in cmd.get_args() {
        args.push(argument(a)?)
    }
    let mut line = wide(&args.join(" "));
    if line.len() >= 32767 {
        return Err("原版窗口启动参数过长。".into());
    }
    let block = environment(cmd)?;
    let executable = wide(&exe);
    let cwd = wide(exe.parent().ok_or("原版目录无效。")?);
    unsafe {
        let mut size = 0;
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size);
        if size == 0 || size > 65536 {
            return Err("无法创建桌面启动属性。".into());
        }
        let mut words = vec![0usize; size.div_ceil(size_of::<usize>())];
        let ptr = words.as_mut_ptr().cast();
        if InitializeProcThreadAttributeList(ptr, 1, 0, &mut size) == 0 {
            return Err("无法建立桌面启动属性。".into());
        }
        let list = Attributes(ptr);
        if UpdateProcThreadAttribute(
            list.0,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            handles.as_ptr().cast(),
            size_of_val(&handles),
            null_mut(),
            null(),
        ) == 0
        {
            return Err("无法限制窗口继承的本机通道。".into());
        }
        let mut info: STARTUPINFOEXW = std::mem::zeroed();
        info.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        info.lpAttributeList = list.0;
        let mut result: PROCESS_INFORMATION = std::mem::zeroed();
        if CreateProcessW(
            executable.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            SEPARATE | EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            block.as_ptr().cast(),
            cwd.as_ptr(),
            &info.StartupInfo,
            &mut result,
        ) == 0
        {
            return Err("未能启动原版窗口。".into());
        }
        let process = OwnedHandle::from_raw_handle(result.hProcess);
        drop(OwnedHandle::from_raw_handle(result.hThread));
        Ok(Desktop {
            process,
            input,
            output,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_launch_plan_directory_and_removed_keys() {
        let mut c = Command::new("ChatGPT.exe");
        c.env("CODEX_HOME", r"C:\测试 本机")
            .env_remove("NODE_OPTIONS")
            .env_remove("Path");
        let env = String::from_utf16_lossy(&environment(&c).unwrap());
        assert!(env.ends_with("\0\0"));
        assert!(env.split('\0').any(|s| s == r"CODEX_HOME=C:\测试 本机"));
        assert!(
            !env.split('\0')
                .any(|s| s.to_ascii_uppercase().starts_with("PATH="))
        );
        assert!(!env.split('\0').any(|s| s.starts_with("NODE_OPTIONS=")));
        assert!(argument(OsStr::new("a\"b")).is_err());
        assert_eq!(
            argument(OsStr::new("路径 有空格")).unwrap(),
            "\"路径 有空格\""
        );
    }
}
