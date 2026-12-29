#![windows_subsystem = "windows"]
//! 安装器、官方源助手、独立候选握手和回退程序的 Rust 入口。由发布脚本按文件名分派。
mod fault;
mod files;
mod install;
mod manifest;
mod official;
mod package;
mod platform;
mod process;
mod register;
mod rollback;
mod transport;
mod trust;
mod uninstall;

use fault::{Fault, IoResult, Result, check};
use install::Install;
use official::Mode;
use serde_json::{Value, json};
use std::{env, path::Path};

fn build_version() -> &'static str {
    option_env!("STUDIO_BUILD_VERSION").unwrap_or("0.177.4-c21")
}

fn command_origin(exe: &Path, args: &[String]) -> Result<Value> {
    let _com = process::Com::init()?;
    let response = match args {
        [cmd, path] if cmd == "inspect" => official::inspect(Path::new(path))?,
        [cmd, path] if cmd == "probe" => {
            let dir = files::local_dir(Path::new(path))?;
            let root = files::parent(&dir)?;
            check(
                files::same(
                    &files::under(root, r"desktop\resources\app\OfficialDesktop.exe")?,
                    exe,
                ),
                16,
                "候选窗口必须位于本安装的暂存目录。",
            )?;
            process::probe(&dir)?;
            return Ok(json!({"ok":true,"status":"STUDIO_OK"}));
        }
        [cmd] if cmd == "prefetch" => official::invoke(Mode::Prefetch, None, None)?,
        [cmd, dir, floor] => {
            let mode = match cmd.as_str() {
                "manual" => Mode::Manual,
                "install" => Mode::Install,
                "ready" => Mode::Ready,
                _ => return Err(Fault::new(10, "未识别官方界面操作。")),
            };
            official::invoke(
                mode,
                Some(Path::new(dir)),
                (floor != "-").then_some(floor.as_str()),
            )?
        }
        _ => return Err(Fault::new(10, "官方界面操作参数无效。")),
    };
    serde_json::to_value(response).map_err(|_| Fault::new(10, "序列化官方原包验收结果失败。"))
}

// 只在用户确认后的交互预检中等待。向导持有管道写端；取消或向导意外退出
// 都会断开管道，因此不会留下孤立的等待进程。/S 和卸载仍使用原来的快速拒绝。
fn wait_for_exit(exe: &Path, install: &Install) -> Result<()> {
    use std::{io::Read, sync::mpsc, thread, time::Duration};
    let Some(original) = install.original()? else {
        return Ok(());
    };
    let Some(mut reason) = platform::blocker(&install.target)? else {
        return Ok(());
    };
    let (tx, rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .spawn(move || {
            let _ = std::io::stdin().read(&mut [0; 1]);
            let _ = tx.send(());
        })
        .stage(13, "建立安装取消通道")?;
    let mut last = "";
    loop {
        if reason != last {
            report(
                exe,
                &format!("正在等待退出。{reason} 请保留此独立向导，退出后会自动继续；也可以取消。"),
            )?;
            last = reason;
        }
        if !matches!(
            rx.recv_timeout(Duration::from_millis(450)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            return Err(Fault::new(1602, "已取消等待，原安装保持不变。"));
        }
        let Some(next) = platform::blocker(&install.target)? else {
            break;
        };
        reason = next;
    }
    check(
        install.original()?.as_ref() == Some(&original),
        12,
        "等待期间安装记录发生变化，请重新打开向导。",
    )
}

fn command_setup(exe: &Path, args: &[String]) -> Result<String> {
    let _com = process::Com::init()?;
    check(
        files::hex(option_env!("STUDIO_PAYLOAD_SHA256").unwrap_or(""), 64),
        14,
        "安装助手尚未绑定已核验的载荷清单。",
    )?;
    let [action, path, portable, desktop] = args else {
        return Err(Fault::new(12, "安装参数不完整。"));
    };
    check(
        matches!(portable.as_str(), "0" | "1") && matches!(desktop.as_str(), "0" | "1"),
        12,
        "安装选项不合法。",
    )?;
    let install = Install::new(Path::new(path), Some(portable == "1"), desktop == "1")?;
    match action.as_str() {
        "check" | "check-update" => {
            if action == "check-update" {
                wait_for_exit(exe, &install)?;
            }
            install.check()?;
            Ok("安装位置和剩余空间检查通过。".into())
        }
        "ready" => {
            wait_for_exit(exe, &install)?;
            platform::idle(&install.target)?;
            Ok("当前目录的旧版已退出。".into())
        }
        "install" => install.install(exe),
        _ => Err(Fault::new(12, "此安装操作不受支持。")),
    }
}

fn report(exe: &Path, message: &str) -> Result<()> {
    let path = files::under(files::parent(exe)?, "setup-result.ini")?;
    let line = format!(
        "[Result]\r\nText={}\r\n",
        message.replace(['\r', '\n', '\0'], " ")
    );
    let bytes: Vec<u8> = std::iter::once(0xfeffu16)
        .chain(line.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    files::atomic_write(&path, &bytes)
}

fn execute() -> Result<i32> {
    let exe = files::local_dir(&env::current_exe().stage(12, "读取程序路径")?)?;
    let name = exe.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let args: Vec<String> = env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|_| Fault::new(12, "参数中有无效字符。"))
        })
        .collect::<Result<_>>()?;
    if name.eq_ignore_ascii_case(register::UNINSTALL) {
        return Ok(uninstall::main(&exe, &args));
    }
    if name.eq_ignore_ascii_case(manifest::ROLLBACK_BIN) {
        check(
            files::hex(option_env!("STUDIO_PAYLOAD_SHA256").unwrap_or(""), 64),
            26,
            "回退助手未经打包绑定。",
        )?;
        let _com = process::Com::init()?;
        return Ok(rollback::main(&exe, &args));
    }
    if name.eq_ignore_ascii_case("SetupHost.exe") {
        let (code, text) = match command_setup(&exe, &args) {
            Ok(message) => (0, message),
            Err(e) => {
                let msg = if e.code == 10 {
                    format!("{e} 未切换当前安装。")
                } else {
                    e.to_string()
                };
                (e.code, msg)
            }
        };
        // 切换已经完成时不能因向导状态行无法写入而把本地程序误报为未安装。
        let _ = report(&exe, &text);
        return Ok(code);
    }
    if name.eq_ignore_ascii_case("OfficialDesktop.exe")
        || name.eq_ignore_ascii_case("StudioSetup.exe")
    {
        return match command_origin(&exe, &args) {
            Ok(reply) => {
                println!("{reply}");
                Ok(0)
            }
            Err(e) => {
                let err = json!({"ok":false,"phase":e.phase,"error":e.to_string(),"code":e.status.map(|hr|format!("{hr:08X}"))});
                println!("{err}");
                Ok(if e.code == 16 { 16 } else { 10 })
            }
        };
    }
    Err(Fault::new(12, "本程序只接受由 Studio 提供的维护入口。"))
}

fn main() {
    let code = match execute() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{e}");
            e.code
        }
    };
    std::process::exit(code);
}

#[cfg(test)]
mod signature_tests {
    use super::*;
    use std::fs::File;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::PathBuf;

    #[test]
    #[ignore = "仅在显式指定已验签的本机官方样本时运行"]
    fn official_fixture() {
        let pkg = PathBuf::from(std::env::var_os("STUDIO_QA_PACKAGE").expect("缺少本机原包"));
        let held = File::options().read(true).share_mode(1).open(&pkg).unwrap();
        trust::verify(&pkg, &held, trust::Subject::Package).unwrap();
        assert!(trust::verify(&pkg, &held, trust::Subject::Component).is_err());
        println!("Windows 原包发布者和证书链验证成功。");
    }

    #[test]
    #[ignore = "仅在隔离目录的桌面组件样本上执行"]
    fn official_components() {
        let app =
            PathBuf::from(std::env::var_os("STUDIO_QA_DESKTOP").expect("请指定隔离的组件样本目录"));
        for item in ["ChatGPT.exe", r"resources\skydive\Skydive.exe"] {
            let file = app.join(item);
            let held = File::options()
                .read(true)
                .share_mode(1)
                .open(&file)
                .unwrap();
            trust::verify(&file, &held, trust::Subject::Component).unwrap();
        }
        println!("Windows 桌面签名和 Skydive 签名核验成功。");
    }
}

#[cfg(test)]
mod trial_gui;
