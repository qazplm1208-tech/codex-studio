//! 耗时操作都在后台线程运行。传入的程序名和命令参数固定，界面无法执行任意脚本。
use crate::app::{safe_message, tail};
use crate::protocol::{Paths, local, simple_file};
use serde_json::{Value as V, json};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

fn run(
    mut cmd: Command,
    input: Option<&[u8]>,
    max: usize,
    timeout: Duration,
) -> Result<Vec<u8>, &'static str> {
    let mut p = cmd
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "本机辅助程序无法启动。")?;
    let reader = p.stdout.take().ok_or("读取辅助程序输出失败。")?;
    let out = thread::spawn(move || {
        let mut result = Vec::new();
        reader
            .take((max + 1) as u64)
            .read_to_end(&mut result)
            .map(|_| result)
    });
    if let Some(data) = input {
        if p.stdin
            .take()
            .is_none_or(|mut w| w.write_all(data).is_err())
        {
            let _ = p.kill();
            let _ = p.wait();
            return Err("无法提交本机操作。");
        }
    }
    let start = Instant::now();
    loop {
        match p.try_wait() {
            Ok(Some(status)) => {
                let bytes = out
                    .join()
                    .ok()
                    .and_then(|x| x.ok())
                    .filter(|b| b.len() <= max)
                    .ok_or("本机结果过大，请在原版窗口查看。")?;
                if status.success() || serde_json::from_slice::<V>(&bytes).is_ok() {
                    return Ok(bytes);
                }
                return Err("本机辅助程序处理失败。");
            }
            Ok(None) if start.elapsed() < timeout => thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = p.kill();
                let _ = p.wait();
                return Err("本机操作时间过长，已停止等待。");
            }
        }
    }
}

pub fn archive(paths: &Paths, id: &str, args: &V) -> Result<V, &'static str> {
    let exe = paths.app.join("StudioArchive.exe");
    if !simple_file(&exe) || !args.is_object() {
        return Err("本机归档无法使用。");
    }
    let mut request = serde_json::to_vec(&json!({"type":"archive","thread":id,"arguments":args}))
        .map_err(|_| "归档请求不正确。")?;
    if request.len() > 1024 * 1024 {
        return Err("归档请求过大。");
    }
    request.push(b'\n');
    let mut cmd = local(&exe);
    cmd.env_clear()
        .current_dir(&paths.app)
        .env("CODEX_STUDIO_LC_HOME", &paths.context);
    for key in ["SystemRoot", "USERPROFILE", "LOCALAPPDATA", "TEMP", "TMP"] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    let bytes = run(
        cmd,
        Some(&request),
        8 * 1024 * 1024,
        Duration::from_secs(12),
    )?;
    serde_json::from_slice(&bytes).map_err(|_| "归档服务未返回有效数据。")
}
pub fn update(paths: &Paths, mode: &str) -> String {
    if !matches!(mode, "verify" | "info" | "manual" | "rollback") {
        return "未知更新操作。".into();
    }
    let exe = paths.app.join("StudioRuntime.exe");
    if !simple_file(&exe) {
        return "更新组件未就绪。".into();
    }
    let mut command = local(&exe);
    command.current_dir(&paths.root).args(["gui", mode]);
    match run(command, None, 65536, Duration::from_secs(2100)) {
        Ok(data) => {
            let result = serde_json::from_slice::<V>(&data).unwrap_or_default();
            let v = if result["result"].is_object() {
                &result["result"]
            } else {
                &result
            };
            if let Some(reason) = v["error"].as_str() {
                return safe_message(reason);
            }
            let version = v["version"].as_str().unwrap_or("暂无版本信息");
            let note = v["status"].as_str().unwrap_or("已完成");
            format!("{version}  ·  {note}")
        }
        Err(e) => e.into(),
    }
}
pub fn git(cwd: &str) -> String {
    let Some(path) = std::env::var_os("ProgramFiles") else {
        return "无法找到 Git。".into();
    };
    let bin = Path::new(&path).join("Git/cmd/git.exe");
    if !simple_file(&bin) {
        return "此设备未在标准位置安装 Git。".into();
    }
    if !Path::new(cwd).is_absolute() || !Path::new(cwd).is_dir() {
        return "原工作目录不可用。".into();
    }
    let invoke = |args: &[&str]| -> Result<String, &'static str> {
        let mut command = local(&bin);
        command
            .current_dir(cwd)
            .env("GIT_TERMINAL_PROMPT", "0")
            .args([
                "--no-optional-locks",
                "-c",
                "core.quotepath=false",
                "-c",
                "core.fsmonitor=false",
            ])
            .args(args);
        let raw = run(command, None, 3 * 1024 * 1024, Duration::from_secs(9))?;
        Ok(String::from_utf8_lossy(&raw).into_owned())
    };
    let Ok(status) = invoke(&["status", "--short", "--branch"]) else {
        return "当前目录没有可读的 Git 状态。".into();
    };
    let work = invoke(&["diff", "--no-ext-diff", "--no-textconv", "--"]).unwrap_or_default();
    let index =
        invoke(&["diff", "--cached", "--no-ext-diff", "--no-textconv", "--"]).unwrap_or_default();
    format!("{status}\n{}\n{}", tail(&work, 120000), tail(&index, 80000))
}
pub fn open_dir(p: &Path) {
    let Ok(folder) = p.canonicalize() else {
        return;
    };
    let Some(root) = std::env::var_os("SystemRoot") else {
        return;
    };
    let exe = Path::new(&root).join("explorer.exe");
    if !folder.is_dir() || !simple_file(&exe) {
        return;
    }
    let folder = folder.to_string_lossy();
    let _ = Command::new(exe)
        .arg(folder.trim_start_matches(r"\\?\"))
        .spawn();
}
