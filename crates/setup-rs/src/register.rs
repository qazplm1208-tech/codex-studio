//! 桌面与开始菜单使用 Windows ShellLink，系统卸载项只写 HKCU。
//! 只有原目标与本安装一致时，才允许替换或撤下已有入口。
use crate::{
    fault::{Fault, IoResult, Result, check},
    files::{self, folder, guard, inspect_file, parent, same, under, wide},
};
use std::{
    ffi::OsString,
    fs, io,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    ptr,
};
use windows::{
    Win32::{
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ},
        UI::{
            Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{Interface, PCWSTR},
};
use windows_sys::Win32::UI::Shell::{CSIDL_DESKTOPDIRECTORY, CSIDL_PROGRAMS};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

pub const NAME: &str = "Codex Studio";
pub const DESKTOP: &str = r"desktop\Codex Studio.exe";
pub const UNINSTALL: &str = "Uninstall.exe";
const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\CodexStudio01774";
const UPDATE_LINK: &str = "更新 Codex Studio.lnk";
const UPDATE_ARGS: &str = "--studio-maintenance update";
const OFFICIAL_LINK: &str = "原版界面（备用）.lnk";
const PREVIOUS_LINK: &str = "自制界面（备用）.lnk";
fn rust_default(version: &str) -> bool {
    version
        .strip_prefix("0.177.4-c")
        .and_then(|v| v.parse::<u32>().ok())
        .is_some_and(|n| n >= 14)
}
fn primary(version: &str) -> &'static str {
    if rust_default(version) {
        "--rust"
    } else {
        "--official"
    }
}
const LINKS: [(&str, &str); 5] = [
    ("Codex Studio.lnk", "--rust"),
    (OFFICIAL_LINK, "--official"),
    (PREVIOUS_LINK, "--custom"),
    ("Skydive.lnk", "--skydive"),
    (UPDATE_LINK, UPDATE_ARGS),
];
const LEGACY: [(&str, &str); 4] = [
    ("查看今日用量.lnk", "查看今日用量.cmd"),
    ("接续任务.lnk", "接续任务.cmd"),
    ("更新和备份.lnk", "更新和备份.cmd"),
    ("回退上一版 Studio.lnk", "StudioRollback.exe"),
];

fn error(e: windows::core::Error) -> Fault {
    Fault::new(17, "创建或核对 Windows 快捷方式失败。").with(e.code().0 as u32)
}

fn shell_link() -> Result<IShellLinkW> {
    unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.map_err(error)
}

fn points_to(file: &Path, exe: &Path) -> Result<bool> {
    let link = shell_link()?;
    let save: IPersistFile = link.cast().map_err(error)?;
    let mut buf = vec![0u16; 32768];
    // 只查看原始目标名。这里不能调用 Resolve，避免查找其它位置的同名程序。
    unsafe {
        save.Load(PCWSTR(wide(file).as_ptr()), STGM_READ)
            .map_err(error)?;
        link.GetPath(&mut buf, ptr::null_mut(), SLGP_RAWPATH.0 as u32)
            .map_err(error)?;
    }
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Ok(same(&PathBuf::from(OsString::from_wide(&buf[..n])), exe))
}

fn update_link(
    target: &Path,
    file: &Path,
    exe: &Path,
    argument: &str,
    version: &str,
    remove: bool,
) -> Result<()> {
    let dir = parent(file)?;
    guard(dir)?;
    if inspect_file(file)?.is_some() {
        if !points_to(file, exe)? {
            if remove {
                return Ok(());
            }
            return Err(Fault::new(12, "同名快捷方式属于其它程序，已保留原入口。"));
        }
        if remove {
            fs::remove_file(file).stage(17, "撤下本机快捷方式")?;
            return Ok(());
        }
    } else if remove {
        return Ok(());
    }
    files::ensure_dir(dir)?;
    let link = shell_link()?;
    let save: IPersistFile = link.cast().map_err(error)?;
    let icon = under(target, r"app\resources\icon-chatgpt.ico")?;
    let description = if argument == UPDATE_ARGS {
        wide("独立检查、下载并安装 Codex Studio 更新，不打开聊天窗口")
    } else {
        wide(format!("Codex Studio {version} · 非官方本地适配"))
    };
    unsafe {
        link.SetPath(PCWSTR(wide(exe).as_ptr())).map_err(error)?;
        link.SetArguments(PCWSTR(wide(argument).as_ptr()))
            .map_err(error)?;
        link.SetWorkingDirectory(PCWSTR(wide(parent(exe)?).as_ptr()))
            .map_err(error)?;
        link.SetIconLocation(PCWSTR(wide(&icon).as_ptr()), 0)
            .map_err(error)?;
        link.SetShowCmd(SW_SHOWNORMAL).map_err(error)?;
        link.SetDescription(PCWSTR(description.as_ptr()))
            .map_err(error)?;
        save.Save(PCWSTR(wide(file).as_ptr()), true)
            .map_err(error)?;
    }
    check(
        inspect_file(file)?.is_some() && points_to(file, exe)?,
        17,
        "保存快捷方式后回读失败。",
    )
}

pub fn desktop_link() -> Result<PathBuf> {
    Ok(folder(CSIDL_DESKTOPDIRECTORY)?.join("Codex Studio.lnk"))
}
fn update_desktop_link() -> Result<PathBuf> {
    Ok(folder(CSIDL_DESKTOPDIRECTORY)?.join(UPDATE_LINK))
}
fn supports_updater(version: &str) -> bool {
    version
        .strip_prefix("0.177.4-c")
        .and_then(|s| s.parse::<u32>().ok())
        .is_some_and(|v| v >= 8)
}
fn menu() -> Result<PathBuf> {
    Ok(folder(CSIDL_PROGRAMS)?.join(NAME))
}

fn registry_matches(target: &Path) -> Result<Option<bool>> {
    let root = RegKey::predef(HKEY_CURRENT_USER);
    match root.open_subkey(KEY) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        other => {
            let sub = other.stage(17, "读取卸载登记")?;
            let location: OsString = sub.get_value("InstallLocation").stage(17, "核对安装位置")?;
            Ok(Some(same(Path::new(&location), target)))
        }
    }
}

pub fn check_links(target: &Path, portable: bool, desktop: bool) -> Result<()> {
    if portable {
        return Ok(());
    }
    let menu = menu()?;
    let mut expected = Vec::new();
    for (link, _) in LINKS {
        expected.push((menu.join(link), DESKTOP));
    }
    for (link, old) in LEGACY {
        expected.push((menu.join(link), old));
    }
    if desktop {
        expected.push((desktop_link()?, DESKTOP));
        expected.push((update_desktop_link()?, DESKTOP));
    }
    for (link, relative) in expected {
        guard(parent(&link)?)?;
        if inspect_file(&link)?.is_some() {
            check(
                points_to(&link, &under(target, relative)?)?,
                12,
                "检测到其他程序的同名快捷方式，未更改。",
            )?;
        }
    }
    check(
        registry_matches(target)? != Some(false),
        12,
        "另有不同位置的安装记录，已停止。",
    )
}

fn links(target: &Path, dir: &Path, version: &str, remove: bool) -> Result<()> {
    let exe = under(target, DESKTOP)?;
    for (name, arg) in LINKS {
        let arg = if name == "Codex Studio.lnk" {
            primary(version)
        } else {
            arg
        };
        let obsolete = if rust_default(version) {
            name == PREVIOUS_LINK
        } else {
            name == OFFICIAL_LINK
        };
        update_link(
            target,
            &dir.join(name),
            &exe,
            arg,
            version,
            remove || obsolete || (name == UPDATE_LINK && !supports_updater(version)),
        )?;
    }
    if !same(target, dir) {
        for (name, file) in LEGACY {
            let program = under(target, file)?;
            let available = version != crate::build_version() && inspect_file(&program)?.is_some();
            update_link(
                target,
                &dir.join(name),
                &program,
                "",
                version,
                remove || !available,
            )?;
        }
    }
    Ok(())
}

pub fn local(target: &Path, version: &str) -> Result<()> {
    links(target, target, version, false)
}

pub fn register(
    target: &Path,
    portable: bool,
    desktop: bool,
    version: &str,
    remove: bool,
) -> Result<()> {
    if portable {
        return Ok(());
    }
    let root = RegKey::predef(HKEY_CURRENT_USER);
    let programs = menu()?;
    let exe = under(target, DESKTOP)?;
    if remove {
        if files::inspect_dir(&programs)? {
            links(target, &programs, version, true)?;
            if files::directory_empty(&programs)? {
                fs::remove_dir(&programs).stage(17, "移除空开始菜单目录")?;
            }
        }
        update_link(target, &desktop_link()?, &exe, "", version, true)?;
        update_link(target, &update_desktop_link()?, &exe, "", version, true)?;
        if registry_matches(target)? == Some(true) {
            root.delete_subkey(KEY).stage(17, "撤下本机卸载登记")?;
        }
        return Ok(());
    }
    check_links(target, portable, desktop)?;
    links(target, &programs, version, false)?;
    if desktop {
        update_link(
            target,
            &desktop_link()?,
            &exe,
            primary(version),
            version,
            false,
        )?;
        update_link(
            target,
            &update_desktop_link()?,
            &exe,
            UPDATE_ARGS,
            version,
            !supports_updater(version),
        )?;
    }
    let uninstall = format!("\"{}\"", files::label(&under(target, UNINSTALL)?)?);
    let quiet = format!("{uninstall} /S");
    let icon = under(target, r"app\resources\icon-chatgpt.ico")?;
    let (sub, _) = root.create_subkey(KEY).stage(17, "创建卸载登记")?;
    for (key, value) in [
        ("InstallLocation", files::label(target)?),
        ("DisplayName", "Codex Studio (x64)"),
        ("DisplayVersion", version),
        ("Publisher", "qazplm1208-tech"),
        ("DisplayIcon", files::label(&icon)?),
        (
            "URLInfoAbout",
            "https://github.com/qazplm1208-tech/codex-studio",
        ),
        ("UninstallString", &uninstall),
        ("QuietUninstallString", &quiet),
    ] {
        sub.set_value(key, &value).stage(17, "写入卸载登记")?;
    }
    sub.set_value("NoModify", &1u32).stage(17, "保存卸载设置")?;
    sub.set_value("NoRepair", &1u32).stage(17, "保存修复设置")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolated_links_no_registry() {
        let _com = crate::process::Com::init().unwrap();
        let dir = std::env::temp_dir().join(format!("links-{}", files::uuid(16)));
        fs::create_dir(&dir).unwrap();
        let root = dir.join(NAME);
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("desktop")).unwrap();
        let exe = under(&root, DESKTOP).unwrap();
        fs::write(&exe, b"fixture").unwrap();
        local(&root, crate::build_version()).unwrap();
        let current = root.join("Codex Studio.lnk");
        assert!(points_to(&current, &exe).unwrap());
        assert!(points_to(&root.join(UPDATE_LINK), &exe).unwrap());
        assert!(points_to(&root.join(OFFICIAL_LINK), &exe).unwrap());
        assert!(!root.join(PREVIOUS_LINK).exists());
        assert_eq!(primary("0.177.4-c13"), "--official");
        assert_eq!(primary(crate::build_version()), "--rust");
        local(&root, "0.177.4-c13").unwrap();
        assert!(points_to(&root.join(PREVIOUS_LINK), &exe).unwrap());
        assert!(!root.join(OFFICIAL_LINK).exists());
        local(&root, crate::build_version()).unwrap();
        assert!(supports_updater("0.177.4-c8") && !supports_updater("0.177.4-c7"));
        assert!(
            update_link(
                &root,
                &current,
                &root.join("other.exe"),
                "",
                crate::build_version(),
                false
            )
            .is_err()
        );
        update_link(
            &root,
            &current,
            &root.join("other.exe"),
            "",
            crate::build_version(),
            true,
        )
        .unwrap();
        assert!(current.is_file());
        links(&root, &root, crate::build_version(), true).unwrap();
        assert!(!current.exists() && !root.join(UPDATE_LINK).exists());
        files::discard(&dir, &std::env::temp_dir(), "links-", 16).unwrap();
    }
}
