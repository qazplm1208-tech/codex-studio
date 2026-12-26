//! 自制窗口独立听写服务。一次只接收一个录音任务，关闭标准输入即可取消并退出。
//! 启动本程序或执行版本查询不会访问麦克风。只有通过验证的 start 指令能开始录音。
#![allow(non_snake_case)]
mod channel;
mod offline;
mod record;

use crossbeam_channel::{Receiver, TryRecvError, bounded};
use serde::Deserialize;
use serde_json::json;
use std::io::{self, BufRead, Read, Write};
use std::time::Duration;
use studio_audio::route::Route;

type Result<T> = std::result::Result<T, &'static str>;
const NEVER: Duration = Duration::from_secs(180);
const CANCELLED: &str = "本次听写已取消。";
const INVALID: &str = "听写控制参数不正确，录音未提交。";

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Command {
    Start {
        mode: String,
        route: Route,
    },
    Stop,
    Cancel,
    #[serde(skip)]
    Invalid,
}

fn commands() -> Receiver<Command> {
    let (tx, rx) = bounded(8);
    std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        loop {
            let mut line = Vec::new();
            let Ok(n) = input.by_ref().take(16385).read_until(b'\n', &mut line) else {
                break;
            };
            if n == 0 {
                break;
            }
            if n > 16384 {
                if line.last() != Some(&b'\n') && input.skip_until(b'\n').is_err() {
                    break;
                }
                if tx.send(Command::Invalid).is_err() {
                    break;
                }
                continue;
            }
            if line.last() != Some(&b'\n') {
                break;
            }
            let cmd = serde_json::from_slice(&line).unwrap_or(Command::Invalid);
            if tx.send(cmd).is_err() {
                break;
            }
        }
    });
    rx
}

fn control(rx: &Receiver<Command>) -> Result<bool> {
    let mut stop = false;
    loop {
        match rx.try_recv() {
            Ok(Command::Cancel) | Err(TryRecvError::Disconnected) => return Err(CANCELLED),
            Ok(Command::Stop) => stop = true,
            Ok(Command::Invalid) => return Err(INVALID),
            Ok(Command::Start { .. }) => return Err("前一段听写尚未结束，已停止本次录音。"),
            Err(TryRecvError::Empty) => return Ok(stop),
        }
    }
}

fn emit(kind: &str, text: &str) -> Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{}", json!({"type":kind,"text":text}))
        .and_then(|_| out.flush())
        .map_err(|_| "听写窗口已关闭。")
}

fn run() -> Result<()> {
    let rx = commands();
    while let Ok(cmd) = rx.recv() {
        let result = match cmd {
            Command::Start { mode, route } => channel::dictate(&mode, &route, &rx),
            Command::Invalid => Err(INVALID),
            Command::Cancel | Command::Stop => Err(CANCELLED),
        };
        match result {
            Ok(text) => emit("final", &text)?,
            Err(CANCELLED) => emit("cancelled", "")?,
            Err(reason) => emit("error", reason)?,
        }
    }
    Ok(())
}

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    match std::env::args_os()
        .nth(1)
        .and_then(|v| v.into_string().ok())
        .as_deref()
    {
        Some("--version") => println!("StudioVoice {}", env!("CARGO_PKG_VERSION")),
        Some("--offline-self-test") => {
            // 使用固定的内存语音样本。与默认设备和在线转写路径完全分离。
            let (_lock, rx) = bounded(1);
            match offline::listen(&rx, true) {
                Ok(s) => {
                    let _ = emit("final", &s);
                }
                Err(e) => {
                    let _ = emit("error", e);
                    std::process::exit(1)
                }
            }
        }
        Some(_) => {
            let _ = emit("error", INVALID);
            std::process::exit(2)
        }
        None => {
            let _ = run();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_forged_inputs() {
        for invalid in [
            r#"{"type":"start","mode":"stream"}"#,
            r#"{"type":"start","mode":"once","route":{"mode":"chatgpt","label":"test","binding":"test","secret":"fixture"}}"#,
            r#"{"type":"start","mode":"once","route":{"mode":"gateway","label":"test","binding":"test","endpoint":"https://invalid.example"},"audio":"text"}"#,
        ] {
            assert!(serde_json::from_str::<Command>(invalid).is_err());
        }
        assert!(matches!(
            serde_json::from_str::<Command>(r#"{"type":"stop"}"#),
            Ok(Command::Stop)
        ));
        let (tx, rx) = bounded(4);
        tx.send(Command::Stop).unwrap();
        tx.send(Command::Cancel).unwrap();
        assert_eq!(control(&rx), Err(CANCELLED));
        drop(tx);
        assert_eq!(control(&rx), Err(CANCELLED));
    }
}
