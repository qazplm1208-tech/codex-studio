//! 仅在确认后导入一条本机笔记。没有模型请求，强制拒绝意外的工具和授权调用。
use crate::{
    notes,
    safe::{self, Result},
    tasks::{self, Record},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

const START: &str = "未能启动接续服务，原会话未改动。";
const CREATE: &str = "新笔记未通过检查。原会话未改动，请先检查是否已创建新会话。";
const OPEN: &str = "无法打开原版窗口，请从会话列表选择对应任务。";
const HASH: &str = "本机服务文件未通过完整性验证。";
const IMPORT: &str = "本机接续不允许工具、外部授权或执行操作。";
struct Service {
    child: Child,
    input: Option<ChildStdin>,
    replies: mpsc::Receiver<Value>,
    sequence: u64,
}

fn subprocess(program: &Path, home: &Path, sqlite: &Path) -> Command {
    let mut c = Command::new(program);
    c.env_clear();
    for key in [
        "SystemRoot",
        "WINDIR",
        "SystemDrive",
        "PROGRAMFILES",
        "ProgramW6432",
        "PROGRAMDATA",
        "USERPROFILE",
        "USERNAME",
        "APPDATA",
        "LOCALAPPDATA",
        "TEMP",
        "TMP",
        "HOMEPATH",
        "HOMEDRIVE",
        "ComSpec",
        "PATHEXT",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
        "Path",
    ] {
        if let Some(v) = std::env::var_os(key) {
            c.env(key, v);
        }
    }
    c.env("CODEX_HOME", home)
        .env("CODEX_SQLITE_HOME", sqlite)
        .env("CODEX_APP_SERVER_USE_LOCAL_DAEMON", "0")
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    c
}
impl Drop for Service {
    fn drop(&mut self) {
        drop(self.input.take());
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(3) {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Service {
    fn launch(root: &Path, home: &Path, sqlite: &Path, context: &Path, cwd: &Path) -> Result<Self> {
        let engine = root.join("engine/bin");
        let executable = engine.join("codex-studio-app-server.exe");
        let folder = root.join("desktop/resources/app/compact");
        for p in [&engine, &folder, home, sqlite, context] {
            safe::guard(p)?;
        }
        let expected = safe::read_limit(&folder.join("server.sha256"), 256)?;
        let mut image = safe::open_file(&executable)?;
        let mut sum = Sha256::new();
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            let n = image.read(&mut buf).map_err(|_| HASH)?;
            if n == 0 {
                break;
            }
            sum.update(&buf[..n]);
        }
        if hex::encode(sum.finalize()) != std::str::from_utf8(&expected).map_err(|_| HASH)?.trim() {
            return Err(HASH);
        }
        let cli = engine.join("codex.exe");
        let mut command = subprocess(&executable, home, sqlite);
        command
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .args([
                "--listen",
                "stdio://",
                "-c",
                "features.plugins=false",
                "-c",
                "check_for_update_on_startup=false",
                "-c",
                "analytics.enabled=false",
                "-c",
                "feedback.enabled=false",
            ])
            .env("CODEX_CLI_PATH", &cli)
            .env("CODEX_APP_RUNTIME_CLI_PATH", &cli)
            .env("CODEX_STUDIO_LIVE_COMPACT", "1")
            .env("CODEX_STUDIO_LC_HOME", context)
            .env("CODEX_STUDIO_CHECKPOINT_IMPORT", "1");
        let mut child = command.spawn().map_err(|_| START)?;
        let input = child.stdin.take();
        let out = child.stdout.take();
        let (tx, replies) = mpsc::sync_channel(8);
        let mut service = Self {
            child,
            input,
            replies,
            sequence: 0,
        };
        let out = out.ok_or(START)?;
        thread::Builder::new()
            .name("studio-note-reader".into())
            .spawn(move || {
                let mut buf = BufReader::new(out);
                let mut line = Vec::new();
                const MAX: u64 = 16 * 1024 * 1024;
                loop {
                    line.clear();
                    match (&mut buf).take(MAX + 1).read_until(b'\n', &mut line) {
                        Ok(n) if n > 0 && n <= MAX as usize => (),
                        _ => return,
                    }
                    let Ok(m) = serde_json::from_slice::<Value>(&line) else {
                        continue;
                    };
                    if !m["id"].is_null() && tx.send(m).is_err() {
                        return;
                    }
                }
            })
            .map_err(|_| START)?;
        let init=service.rpc("initialize",json!({
            "clientInfo":{"name":"codex_studio_local","title":"Codex Studio","version":"0.177.4"},
            "capabilities":{"experimentalApi":true}
        }))?;
        if !init["userAgent"]
            .as_str()
            .is_some_and(|s| s.contains("/0.177.4 "))
        {
            return Err(START);
        }
        service.send(json!({"method":"initialized","params":{}}))?;
        Ok(service)
    }
    fn send(&mut self, msg: Value) -> Result<()> {
        let stream = self.input.as_mut().ok_or(START)?;
        serde_json::to_writer(&mut *stream, &msg).map_err(|_| START)?;
        stream
            .write_all(b"\n")
            .and_then(|_| stream.flush())
            .map_err(|_| START)
    }
    fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        self.sequence += 1;
        let n = self.sequence;
        self.send(json!({"id":n,"method":method,"params":params}))?;
        let limit = Instant::now() + Duration::from_secs(45);
        while let Some(span) = limit.checked_duration_since(Instant::now()) {
            let mut msg = self.replies.recv_timeout(span).map_err(|_| START)?;
            if !msg["method"].is_null() {
                self.send(json!({"id":msg["id"],"error":{"code":-32601,"message":IMPORT}}))?;
                continue;
            }
            if msg["id"] != n {
                continue;
            }
            if !msg["error"].is_null() {
                return Err(START);
            }
            return Ok(msg["result"].take());
        }
        Err(START)
    }
}
pub(crate) fn create(
    root: &Path,
    home: &Path,
    sqlite: &Path,
    context: &Path,
    rec: &Record,
    note: &str,
) -> Result<String> {
    if !note.starts_with(notes::MARKER) || note.len() > 48 * 1024 {
        return Err("请先确认本机笔记内容。");
    }
    let cwd = rec.cwd.to_string_lossy();
    let cwd = Path::new(cwd.strip_prefix(r"\\?\").unwrap_or(&cwd));
    if !safe::local(cwd) || !cwd.is_dir() {
        return Err("原工作目录当前不可用，请打开完整会话。");
    }
    let mut service = Service::launch(root, home, sqlite, context, cwd)?;
    let started = service.rpc("thread/start", json!({"cwd":cwd,"historyMode":"paginated"}))?;
    let id = started["thread"]["id"]
        .as_str()
        .filter(|v| tasks::valid(v) && *v != rec.id)
        .ok_or(CREATE)?;
    service
        .rpc(
            "thread/inject_items",
            json!({"threadId":id,"items":[{"type":"message","role":"user",
        "content":[{"type":"input_text","text":note}]}]}),
        )
        .map_err(|_| CREATE)?;
    service
        .rpc(
            "thread/name/set",
            json!({"threadId":id,"name":format!("接续 · {}",notes::clean(&rec.title,62))}),
        )
        .map_err(|_| CREATE)?;
    let verified = service
        .rpc(
            "thread/turns/list",
            json!({"threadId":id,"limit":3,"itemsView":"full","sortDirection":"desc"}),
        )
        .map_err(|_| CREATE)?;
    if !verified["data"].as_array().into_iter().flatten().any(|t| {
        t["items"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|x| x["type"] == "userMessage" && notes::text_of(&x["content"]) == note)
    }) {
        return Err(CREATE);
    }
    Ok(id.to_owned())
}
fn open(root: &Path, home: &Path, sqlite: &Path, thread: &str) -> Result<()> {
    if !tasks::valid(thread) {
        return Err("会话标识无效。");
    }
    let desktop = root.join("desktop");
    safe::guard(&desktop)?;
    let app = desktop.join("Codex Studio.exe");
    safe::regular(&app)?.ok_or(OPEN)?;
    subprocess(&app, home, sqlite)
        .current_dir(root)
        .args(["--official", &format!("--studio-thread={thread}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|_| OPEN)?;
    Ok(())
}
pub(crate) fn resolve(
    root: &Path,
    home: &Path,
    sqlite: &Path,
    context: &Path,
    args: &Value,
    copy: bool,
) -> Result<String> {
    if copy && args["accept"] != true {
        return Err("请先预览并确认精简笔记。");
    }
    let record = tasks::select(sqlite, args)?;
    if copy {
        let preview = tasks::preview(root, home, context, &record, args, false)?;
        if args["digest"] != preview["digest"] {
            return Err("原会话有新进度，请重新预览笔记。");
        }
        create(
            root,
            home,
            sqlite,
            context,
            &record,
            preview["note"].as_str().ok_or(CREATE)?,
        )
    } else {
        Ok(record.id)
    }
}
pub(crate) fn reopen(
    root: &Path,
    home: &Path,
    sqlite: &Path,
    context: &Path,
    args: &Value,
    copy: bool,
) -> Result<Value> {
    let id = resolve(root, home, sqlite, context, args, copy)?;
    // 发出启动请求不代表现有窗口已经切换。只有主框架能确认实际选中的会话。
    let requested = open(root, home, sqlite, &id).is_ok();
    if !requested && !copy {
        return Err(OPEN);
    }
    Ok(json!({"created":copy,"requested":requested,"opened":false,"thread":&tasks::sid(&id)[..12]}))
}
