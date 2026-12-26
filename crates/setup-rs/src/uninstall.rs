//! 当前用户自卸载。只认程序本身所在的已登记目录，不接受命令行指定删除目标。
//! 维护锁先交接给私有暂存目录中的 Rust 同构副本；它等原映像退出后才移除登记文件。
use crate::{
    build_version,
    fault::{Fault, IoResult, Result, check},
    files::{self, digest, guard, parent, same, under, wide},
    install::Install,
    manifest::Installed,
    platform::{self, Handle, NamedLock, PendingSetup},
    process,
    register::UNINSTALL,
};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::Stdio,
    ptr,
    sync::mpsc,
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::WAIT_OBJECT_0,
    System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    },
    UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_YESNO, MessageBoxW,
    },
};

const PREFIX: &str = "CodexStudio-Remove-";
const READY: &[u8] = b"STUDIO_UNINSTALL_READY";
const PROCEED: &[u8] = b"STUDIO_UNINSTALL_CONFIRMED";

fn dialog(message: &str, style: u32) -> i32 {
    unsafe {
        MessageBoxW(
            ptr::null_mut(),
            wide(message).as_ptr(),
            wide("卸载 Codex Studio").as_ptr(),
            style,
        )
    }
}

fn owner(exe: &Path) -> Result<(Install, Installed)> {
    let user = Install::new(parent(exe)?, None, false)?;
    let item = user.active()?;
    check(
        same(&under(&user.target, UNINSTALL)?, exe)
            && item.version == build_version()
            && item.maintenance_sha256.as_deref() == Some(digest(exe)?.as_str()),
        12,
        "卸载程序和当前安装记录不一致，已保留现有内容。",
    )?;
    Ok((user, item))
}

fn start(exe: &Path, silent: bool) -> Result<()> {
    let _lock = NamedLock::setup()?;
    let (install, active) = owner(exe)?;
    platform::idle(&install.target)?;
    if !silent {
        let question = format!(
            "卸载 Codex Studio {}？\r\n\r\n程序位置：{}\r\n\r\n只移除当前副本及已核验的上一版程序。聊天、账户、个人配置、原包缓存和本地归档都会保留。",
            active.version,
            install.target.display()
        );
        if dialog(&question, MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING) != IDYES {
            return Ok(());
        }
    }
    install.check_removal(&active, true)?;
    let staging = files::local_dir(&env::temp_dir())?;
    guard(&staging)?;
    let private = staging.join(format!("{PREFIX}{}", files::uuid(32)));
    check(
        !private.starts_with(&install.target),
        12,
        "临时目录不能在待卸载目录内。",
    )?;
    platform::private_dir(&private, false)?;
    let copy = private.join(UNINSTALL);
    let request = (|| -> Result<()> {
        files::copy_checked(exe, &copy, active.maintenance_sha256.as_deref())?;
        // 留在安装目录的工作目录句柄也会阻止移除空目录。
        env::set_current_dir(&private).stage(19, "切换到临时卸载目录")?;
        let mut cmd = process::command(&copy, &staging);
        cmd.arg("--complete")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if silent {
            cmd.arg("/S");
        }
        let mut child = cmd.spawn().stage(19, "启动本次独立卸载进程")?;
        let mut answer = child
            .stdout
            .take()
            .ok_or_else(|| Fault::new(19, "无法连接独立卸载进程。"))?;
        let mut command = child
            .stdin
            .take()
            .ok_or_else(|| Fault::new(19, "未取得卸载确认通道。"))?;
        let (tx, rx) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut response = [0u8; READY.len()];
            let ok = answer.read_exact(&mut response).is_ok() && response == READY;
            let _ = tx.send(ok);
        });
        check(
            rx.recv_timeout(Duration::from_secs(35)).unwrap_or(false),
            19,
            "卸载助手未能核对原始程序，未移除当前安装。",
        )?;
        command
            .write_all(PROCEED)
            .and_then(|_| command.flush())
            .stage(19, "确认本次卸载")?;
        Ok(())
    })();
    if request.is_err() {
        let _ = env::set_current_dir(&staging);
        // 只清理本次已经核验的临时副本。绝不递归删除临时文件夹中的其他内容。
        if guard(&private).is_ok()
            && active.maintenance_sha256.as_ref() == digest(&copy).ok().as_ref()
        {
            let _ = fs::remove_file(&copy);
            let _ = fs::remove_dir(&private);
        }
    }
    request
}

fn real_parent() -> Result<(Handle, PathBuf)> {
    let mut id = 0;
    let me = std::process::id();
    platform::processes(|row| {
        if row.th32ProcessID == me {
            id = row.th32ParentProcessID;
            return true;
        }
        false
    })?;
    check(id != 0, 19, "没有找到原卸载程序。")?;
    let parent = Handle::from(
        unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                id,
            )
        },
        19,
        "核对原卸载程序",
    )?;
    let path =
        platform::process_path(parent.0).ok_or_else(|| Fault::new(19, "无法确认原卸载路径。"))?;
    Ok((parent, files::local_dir(&path)?))
}

fn complete(exe: &Path, silent: bool) -> Result<()> {
    let staging = files::local_dir(&env::temp_dir())?;
    let private = parent(exe)?;
    guard(private)?;
    check(
        same(parent(private)?, &staging) && files::special(private, PREFIX, 32),
        12,
        "此卸载进程不属于本次的专用临时目录。",
    )?;
    let pending = PendingSetup::open()?;
    let (original, path) = real_parent()?;
    let (install, active) = owner(&path)?;
    check(
        active.maintenance_sha256.as_deref() == Some(digest(exe)?.as_str()),
        12,
        "独立卸载程序与当前安装不相符。",
    )?;
    io::stdout()
        .write_all(READY)
        .and_then(|_| io::stdout().flush())
        .stage(19, "回应卸载核验")?;
    let mut confirmation = [0u8; PROCEED.len()];
    io::stdin()
        .read_exact(&mut confirmation)
        .stage(19, "读取卸载确认")?;
    check(confirmation == PROCEED, 19, "本次卸载未得到确认。")?;
    check(
        unsafe { WaitForSingleObject(original.0, 30_000) } == WAIT_OBJECT_0,
        19,
        "原卸载程序尚未退出，请关闭后重试。",
    )?;
    let _lock = pending.acquire()?;
    check(
        install.active()? == active && digest(&path)? == digest(exe)?,
        12,
        "等待退出时卸载程序或安装记录已变化。",
    )?;
    let message = install.remove()?;
    if !silent {
        dialog(&message, MB_ICONINFORMATION | MB_OK);
    }
    Ok(())
}

fn run(exe: &Path, args: &[String], silent: bool) -> Result<()> {
    let _com = process::Com::init()?;
    check(
        files::hex(option_env!("STUDIO_PAYLOAD_SHA256").unwrap_or(""), 64),
        14,
        "卸载程序未绑定正式的安装清单。",
    )?;
    if silent {
        check(
            args.last().is_some_and(|v| v.eq_ignore_ascii_case("/S")),
            12,
            "卸载参数无效。",
        )?;
    }
    let options = if silent {
        &args[..args.len() - 1]
    } else {
        args
    };
    match options {
        [] => start(exe, silent),
        [choice] if choice == "--complete" => complete(exe, silent),
        _ => Err(Fault::new(12, "只能卸载当前安装位置，静默卸载请使用 /S。")),
    }
}

pub fn main(exe: &Path, args: &[String]) -> i32 {
    let silent = args.iter().any(|s| s.eq_ignore_ascii_case("/S"));
    match run(exe, args, silent) {
        Ok(()) => 0,
        Err(e) => {
            if !silent {
                dialog(
                    &format!("{e}\r\n\r\n错误代码：{}", e.code),
                    MB_ICONWARNING | MB_OK,
                );
            }
            e.code
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        manifest::{self, MARKER},
        package::{CHANNEL, Receipt},
        register,
    };
    use std::time::Instant;

    #[test]
    #[ignore = "只对本机自建的占位目录执行，绝不运行真正安装包"]
    fn private_removal_round_trip() {
        let fixture = files::local_dir(&env::temp_dir()).unwrap();
        assert_eq!(fixture.file_name().unwrap(), "setup-lab");
        let helper = PathBuf::from(env::var_os("STUDIO_QA_UNINSTALL_EXE").unwrap());
        assert!(files::same(
            &helper,
            &fixture.join(r"target\release\StudioSetup.exe")
        ));
        assert_eq!(
            option_env!("STUDIO_PAYLOAD_SHA256").unwrap(),
            "9".repeat(64)
        );
        let base = fixture.join(format!("example-remove-{}", files::uuid(16)));
        let target = base.join(register::NAME);
        let staging = base.join("TEMP");
        let launcher = under(&target, register::DESKTOP).unwrap();
        let exe = target.join(UNINSTALL);
        platform::private_dir(&base, false).unwrap();
        platform::private_dir(&staging, false).unwrap();
        files::ensure_dir(parent(&launcher).unwrap()).unwrap();
        files::save_new(&launcher, b"placeholder only").unwrap();
        files::copy_checked(&helper, &exe, None).unwrap();
        let source = Receipt {
            version: "26.1218.6710.0".into(),
            source: CHANNEL.into(),
            sha256: "2".repeat(64),
            bytes: 10,
            etag: None,
            modified: None,
        };
        let mut install =
            Installed::register(&target, true, source, None, &base.join("unused")).unwrap();
        let extra = target.join("用户文件 请保留.txt");
        files::save_new(&extra, b"keep this").unwrap();
        let invoke = |args: &[&str]| {
            process::command(&exe, &target)
                .env("TEMP", &staging)
                .env("TMP", &staging)
                .args(args)
                .status()
                .unwrap()
                .code()
                .unwrap()
        };
        assert_eq!(invoke(&["/S", "/D=wrong"]), 12);
        assert_eq!(invoke(&["--complete", "/S"]), 12);
        let original = files::small_file(&target.join(MARKER), 8192).unwrap();
        install.files.push(
            files::label(extra.strip_prefix(&target).unwrap())
                .unwrap()
                .into(),
        );
        files::atomic_write(&target.join(MARKER), &files::encode(&install).unwrap()).unwrap();
        assert_eq!(invoke(&["/S"]), 12);
        files::atomic_write(&target.join(MARKER), &original).unwrap();
        let guard = files::unlock_read(&launcher).unwrap();
        assert_eq!(invoke(&["/S"]), 19);
        drop(guard);
        assert!(extra.is_file() && launcher.is_file());
        let lock = NamedLock::setup().unwrap();
        assert_eq!(invoke(&["/S"]), 21);
        drop(lock);
        assert_eq!(invoke(&["/S"]), 0);
        let start = Instant::now();
        while target.join(MARKER).exists() && start.elapsed() < Duration::from_secs(10) {
            thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(fs::read(&extra).unwrap(), b"keep this");
        assert!(!target.join(manifest::MARKER).exists() && !launcher.exists() && !exe.exists());
        assert_eq!(files::walk(&target).unwrap().0.len(), 1);
        println!(
            "已确认路径、清单改写、文件占用和并行安装都会阻止卸载；同构副本成功清理所有已登记文件，保留未登记内容。"
        );
        files::discard(&base, &fixture, "example-remove-", 16).unwrap();
    }
}
