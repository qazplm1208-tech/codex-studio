//! 原生维护按钮确认后可等待退出，最终交换前再次由用户确认。
//! 只回退程序目录，保留当前配置，绝不写入聊天数据库。
use crate::{
    build_version,
    fault::{Fault, IoResult, Result, check},
    files::{
        self, atomic_write, digest, encode, guard, hex, inspect_file, parent, same, small_file,
        under, wide,
    },
    install::{self, Install, rename_checked},
    manifest::{self, Installed, MARKER, ROLLBACK, ROLLBACK_BIN, SETTINGS},
    platform::{self, NamedLock},
    process, register,
};
use std::{
    fs,
    path::{Path, PathBuf},
    ptr, thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_DEFBUTTON2, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING, MB_OK, MB_YESNO,
    MessageBoxW,
};

const TICKET: &str = ".studio-rollback-wait";

fn dialog(message: &str, style: u32) -> i32 {
    unsafe {
        MessageBoxW(
            ptr::null_mut(),
            wide(message).as_ptr(),
            wide("回退上一版 Codex Studio").as_ptr(),
            style,
        )
    }
}

fn begin(path: &Path, id: &str) -> Result<bool> {
    check(hex(id, 32), 12, "回退等待编号无效。")?;
    let file = under(path, TICKET)?;
    let pending = || -> bool {
        guard(path).is_ok() && small_file(&file, 32).is_ok_and(|v| v == id.as_bytes())
    };
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(900) {
        if !pending() {
            return Ok(false);
        }
        if platform::running(path)? {
            thread::sleep(Duration::from_millis(850));
            continue;
        }
        if !pending() {
            return Ok(false);
        }
        fs::remove_file(&file).stage(26, "确认退出等待记录")?;
        return Ok(true);
    }
    if pending() {
        let _ = fs::remove_file(file);
    }
    Ok(false)
}

fn rebase(install: &Install, active: &Installed) -> Result<String> {
    let target = &install.target;
    platform::idle(target)?;
    register::check_links(target, install.portable, install.desktop)?;
    let (older, mut old) = active.previous(target)?;
    let retired = install.parent.join(format!(".cs-old-{}", files::uuid(12)));
    let meta = under(&older, MARKER)?;
    let previous_info = small_file(&meta, 8_000_000)?;
    let previous_config = manifest::read_settings(&older)?;
    let current_config = manifest::read_settings(target)?;
    let current_meta = under(target, MARKER)?;
    let current_settings = under(target, SETTINGS)?;
    let mut restored = false;
    platform::idle(target)?;
    check(
        &install.active()? == active,
        26,
        "等待期间安装版本发生变化。",
    )?;
    rename_checked(&install.parent, target, &retired)?;
    let result = (|| -> Result<()> {
        rename_checked(&install.parent, &older, target)?;
        restored = true;
        if let Some(new_settings) = &current_config {
            atomic_write(&current_settings, new_settings)?;
        }
        if old.rollback.is_some() || old.rollback_version.is_some() || old.rollback_seal.is_some() {
            old.rollback = None;
            old.rollback_seal = None;
            old.rollback_version = None;
            atomic_write(&current_meta, &encode(&old)?)?;
        }
        // 旧插件指向安装时使用的最终绝对路径，切回相同目录后保留原版协议。
        install.register(&old.version, false)
    })();
    if let Err(error) = result {
        if restored {
            atomic_write(&current_meta, &previous_info)?;
            if let Some(data) = previous_config {
                atomic_write(&current_settings, &data)?;
            } else if current_config.is_some() && inspect_file(&current_settings)?.is_some() {
                fs::remove_file(&current_settings).stage(26, "恢复原有程序配置")?;
            }
            rename_checked(&install.parent, target, &older)?;
        }
        rename_checked(&install.parent, &retired, target)?;
        install.restore_registration(&active.version, install.desktop)?;
        return Err(error);
    }
    let _ = install::forget(&retired, active);
    Ok(old.version)
}

fn launched(exe: &Path, id: Option<&str>) -> Result<()> {
    let root = exe
        .ancestors()
        .nth(4)
        .ok_or_else(|| Fault::new(12, "未找到已安装目录。"))?;
    let install = Install::new(root, None, false)?;
    check(
        same(exe, &under(&install.target, ROLLBACK)?),
        12,
        "回退助手必须从当前安装位置启动。",
    )?;
    let active = install.active()?;
    check(
        active.version == build_version()
            && active.maintenance_sha256.as_deref() == Some(digest(exe)?.as_str())
            && active
                .rollback_version
                .as_deref()
                .and_then(files::build_number)
                .is_some(),
        26,
        "还没有保留的上一个版本。",
    )?;
    if let Some(ticket) = id
        && !begin(&install.target, ticket)?
    {
        return Ok(());
    }
    let path =
        files::local_dir(&std::env::temp_dir())?.join(format!("StudioRestore-{}", files::uuid(32)));
    platform::private_dir(&path, false)?;
    let temp = path.join(ROLLBACK_BIN);
    files::copy_checked(exe, &temp, None)?;
    process::command(&temp, &path)
        .arg("--restore")
        .arg(root)
        .spawn()
        .stage(26, "启动独立回退助手")?;
    Ok(())
}

fn restore(exe: &Path, path: &str) -> Result<()> {
    let holder = parent(exe)?;
    let temp = files::local_dir(&std::env::temp_dir())?;
    check(
        same(parent(holder)?, &temp) && files::special(holder, "StudioRestore-", 32),
        26,
        "不是本次创建的回退工作区。",
    )?;
    guard(holder)?;
    let install = Install::new(&PathBuf::from(path), None, true)?;
    let mut install = install;
    install.desktop = install.had_desktop()?;
    let _lock = NamedLock::setup()?;
    let active = install.active()?;
    check(
        active.version == build_version()
            && active.maintenance_sha256.as_deref() == Some(digest(exe)?.as_str())
            && digest(&under(&install.target, ROLLBACK)?)? == digest(exe)?,
        26,
        "回退助手与已安装程序不一致。",
    )?;
    let previous = active
        .rollback_version
        .as_deref()
        .filter(|s| files::build_number(s).is_some())
        .ok_or_else(|| Fault::new(26, "本机没有保留的上一个程序版本。"))?;
    platform::idle(&install.target)?;
    let explanation = format!(
        "从 {} 回退到 {}？\r\n\r\n会核验已保留的旧程序，保留当前个人设置和聊天数据库。",
        active.version, previous
    );
    if dialog(&explanation, MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION) != IDYES {
        return Ok(());
    }
    let actual = rebase(&install, &active)?;
    dialog(
        &format!("已回退到 {actual}，下次启动时使用。"),
        MB_OK | MB_ICONINFORMATION,
    );
    Ok(())
}

pub fn main(exe: &Path, args: &[String]) -> i32 {
    let result = match args {
        [] => launched(exe, None),
        [option, id] if option == "--after-exit" => launched(exe, Some(id)),
        [option, root] if option == "--restore" => restore(exe, root),
        _ => Err(Fault::new(12, "未识别回退参数。")),
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            dialog(&e.to_string(), MB_OK | MB_ICONWARNING);
            e.code
        }
    }
}

#[cfg(test)]
pub(crate) fn trial(install: &Install, old: &Installed) -> Result<String> {
    rebase(install, old)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_ticket() {
        let root = std::env::temp_dir().join(format!("ticket-{}", files::uuid(16)));
        fs::create_dir(&root).unwrap();
        let ticket = files::uuid(32);
        assert!(!begin(&root, &ticket).unwrap());
        let path = root.join(TICKET);
        files::save_new(&path, ticket.as_bytes()).unwrap();
        assert!(!begin(&root, &files::uuid(32)).unwrap());
        assert!(begin(&root, &ticket).unwrap());
        assert!(!path.exists());
        fs::remove_dir(root).unwrap();
    }
}

#[cfg(test)]
mod isolated_upgrade {
    use super::*;

    // 仅测试构建包含这一入口。必须是测试脚本新建、带随机标记且明确为便携安装的目录。
    #[test]
    #[ignore = "只由 tests/rust-install.ps1 在本次隔离便携目录执行"]
    fn portable_switch_back() {
        let _com = process::Com::init().unwrap();
        let path = files::local_dir(&PathBuf::from(
            std::env::var_os("STUDIO_QA_PORTABLE_ROOT").unwrap(),
        ))
        .unwrap();
        let dir = parent(&path).unwrap();
        assert!(files::special(dir, "rolltest-", 12));
        let marker = files::small_file(&dir.join("trial-only.txt"), 512).unwrap();
        let marker = std::str::from_utf8(&marker).unwrap().trim();
        assert_eq!(marker, dir.file_name().unwrap().to_str().unwrap());
        let scope = Install::new(&path, Some(true), false).unwrap();
        let _lock = NamedLock::setup().unwrap();
        let active = scope.active().unwrap();
        assert!(active.portable);
        assert_eq!(active.version, build_version());
        let old = active.rollback_version.as_deref().unwrap();
        assert!(matches!(
            old,
            "0.177.4-c6"
                | "0.177.4-c7"
                | "0.177.4-c8"
                | "0.177.4-c9"
                | "0.177.4-c10"
                | "0.177.4-c11"
                | "0.177.4-c12"
                | "0.177.4-c13"
                | "0.177.4-c14"
                | "0.177.4-c15"
                | "0.177.4-c16"
                | "0.177.4-c17"
                | "0.177.4-c18"
                | "0.177.4-c20"
                | "0.177.4-c21"
                | "0.177.4-c22"
                | "0.177.4-c23"
                | "0.177.4-c24"
        ));
        let original_settings = manifest::read_settings(&path).unwrap().unwrap();
        let (prior, _) = active.previous(&path).unwrap();
        let previous_plugin = under(&prior, manifest::MCP).unwrap();
        let previous_mcp = if matches!(
            old,
            "0.177.4-c15"
                | "0.177.4-c16"
                | "0.177.4-c17"
                | "0.177.4-c18"
                | "0.177.4-c20"
                | "0.177.4-c21"
                | "0.177.4-c22"
                | "0.177.4-c23"
                | "0.177.4-c24"
        ) {
            assert!(files::meta(&previous_plugin).unwrap().is_none());
            None
        } else {
            Some(files::small_file(&previous_plugin, 32768).unwrap())
        };
        let foreign = prior.join(format!("trial-extra-{}.txt", files::uuid(16)));
        files::save_new(&foreign, b"temporary test").unwrap();
        assert!(active.previous(&path).is_err());
        assert_eq!(scope.active().unwrap(), active);
        fs::remove_file(&foreign).unwrap();
        let result = trial(&scope, &active).unwrap();
        assert_eq!(result, old);
        assert_eq!(scope.active().unwrap().version, old);
        assert_eq!(
            manifest::read_settings(&path).unwrap().unwrap(),
            original_settings
        );
        let restored = under(&path, manifest::MCP).unwrap();
        if let Some(bytes) = previous_mcp {
            assert_eq!(files::small_file(&restored, 32768).unwrap(), bytes);
        } else {
            assert!(files::meta(&restored).unwrap().is_none());
        }
        println!(
            "回退目录发生变化时拒绝切换。复原后已用正式事务逻辑切回 {result}，保留新偏好和旧版原有的插件登记状态。"
        );
    }
}
