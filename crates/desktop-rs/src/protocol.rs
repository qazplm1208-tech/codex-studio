//! 启动固定引擎，使用带编号的标准输入输出。原版入口、临时文件和账号偏好分开处理。
use codex_studio_runtime::{App as InstallRoot, official};
use eframe::egui;
use serde_json::{Value as V, json};
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::fs::MetadataExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

type Result<T> = std::result::Result<T, &'static str>;
const START: &str = "未能启动本地引擎，请核对安装文件与共享配置。";
const READ: &str = "本地服务未返回有效响应。";
const POLICY: &str = "引擎返回的权限与所选范围不符，未发送消息。";
const LIMIT: u64 = 96 * 1024 * 1024;

#[derive(Clone)]
pub struct Paths {
    pub root: PathBuf,
    pub app: PathBuf,
    pub home: PathBuf,
    pub sqlite: PathBuf,
    pub store: PathBuf,
    pub context: PathBuf,
    pub documents: PathBuf,
}
impl Paths {
    pub fn detect() -> Result<Self> {
        let exe = std::env::current_exe().map_err(|_| START)?;
        let app = exe.parent().ok_or(START)?.to_path_buf();
        let root = app.ancestors().nth(3).ok_or(START)?.to_path_buf();
        if !app.ends_with("desktop/resources/app") {
            return Err("请通过 Codex Studio 的自制界面入口启动。");
        }
        let paths = Self::new(root)?;
        if !simple_file(&paths.app.join("compact/server.sha256")) {
            return Err("无法找到固定引擎清单。");
        }
        Ok(paths)
    }
    pub fn new(root: PathBuf) -> Result<Self> {
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(START)?);
        let profile = PathBuf::from(std::env::var_os("USERPROFILE").ok_or(START)?);
        let home = std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| profile.join(".codex"));
        let sqlite = std::env::var_os("CODEX_SQLITE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.clone());
        let store = local.join("CodexPinned-0.177.4");
        let app = root.join("desktop/resources/app");
        let context = std::env::var_os("CODEX_STUDIO_LC_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| store.join("live-compact"));
        if !root.is_absolute()
            || !home.is_absolute()
            || !sqlite.is_absolute()
            || !local.is_absolute()
            || !profile.is_absolute()
            || !context.is_absolute()
            || context.file_name() != Some(OsStr::new("live-compact"))
        {
            return Err(START);
        }
        Ok(Self {
            root,
            app,
            store,
            home,
            sqlite,
            context,
            documents: profile.join("Documents/Codex"),
        })
    }
    pub fn folder(&self) -> Result<PathBuf> {
        let path = self
            .documents
            .join(chrono::Local::now().format("%Y-%m-%d").to_string())
            .join(format!(
                "chat-{}",
                &uuid::Uuid::new_v4().simple().to_string()[..8]
            ));
        fs::create_dir_all(&path).map_err(|_| "无法创建工作目录，请手动选择项目文件夹。")?;
        Ok(path)
    }
    pub fn launch(&self, which: &str, id: Option<&str>) -> Result<()> {
        if !matches!(
            which,
            "--official" | "--dot" | "--skydive" | "--studio-maintenance"
        ) {
            return Err("未知的启动方式。");
        }
        let exe = self.root.join("desktop/Codex Studio.exe");
        if !simple_file(&exe) {
            return Err("原版窗口启动器不可用。");
        }
        let mut command = local(&exe);
        command.current_dir(&self.root).arg(which);
        if which == "--studio-maintenance" {
            command.arg("window");
        }
        if which == "--official"
            && let Some(id) = id.filter(|t| valid(t))
        {
            command.arg(format!("--studio-thread={id}"));
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .map_err(|_| "无法打开所选入口。")?;
        Ok(())
    }
}

pub fn valid(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 110
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
}
pub fn simple_file(file: &Path) -> bool {
    file.symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.file_attributes() & 0x400 == 0)
}
pub fn local(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    for key in [
        "CODEX_THREAD_ID",
        "CODEX_TURN_ID",
        "CODEX_SESSION_ID",
        "CODEX_APP_SERVER_WS_URL",
        "CODEX_APP_TOOLS_PIPE_PATH",
        "CODEX_INTERNAL_ORIGINATOR_OVERRIDE",
        "CODEX_ELECTRON_RESOURCES_PATH",
        "CODEX_ELECTRON_BUNDLED_PLUGINS_RESOURCES_PATH",
        "CODEX_TPP_LOCAL_EXECUTOR_CLI_PATH",
        "ELECTRON_RUN_AS_NODE",
        "NODE_OPTIONS",
        "NODE_PATH",
        "CODEX_STUDIO_CHECKPOINT_IMPORT",
        "CODEX_STUDIO_DESKTOP",
        "CODEX_CLI_PATH",
        "CODEX_APP_RUNTIME_CLI_PATH",
    ] {
        c.env_remove(key);
    }
    c.creation_flags(CREATE_NO_WINDOW).stderr(Stdio::null());
    c
}
fn engine(paths: &Paths) -> Result<Child> {
    let bin = paths.root.join("engine/bin");
    let exe = bin.join("codex-studio-app-server.exe");
    let cli = bin.join("codex.exe");
    if !simple_file(&exe) || !simple_file(&cli) {
        return Err(START);
    }
    // 首帧与连接线程并行。先锁住待启动的程序，再复用启动器的完整清单与版本校验。
    // 不能信任环境里“已校验”的标志，直接打开备用界面和断开后重连也需要检查。
    let pin = |file: &Path| {
        OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(file)
            .map_err(|_| START)
    };
    let _image = pin(&exe)?;
    let _cli = pin(&cli)?;
    let ctx = InstallRoot {
        root: paths.root.clone(),
        home: paths.home.clone(),
        sqlite: paths.sqlite.clone(),
        store: paths.store.clone(),
        local: paths.store.parent().ok_or(START)?.to_path_buf(),
    };
    official::verify_install(&ctx, true, false)
        .map_err(|_| "固定引擎或原生组件未通过校验，未启动对话服务。")?;
    let local_dir = paths.store.join("custom-ui");
    fs::create_dir_all(&local_dir).map_err(|_| START)?;
    let mut command = local(&exe);
    let original = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(
        [bin, paths.root.join("engine/codex-path")]
            .into_iter()
            .chain(std::env::split_paths(&original)),
    )
    .map_err(|_| START)?;
    command
        .current_dir(local_dir)
        .env("PATH", path)
        .env("CODEX_HOME", &paths.home)
        .env("CODEX_SQLITE_HOME", &paths.sqlite)
        .env("CODEX_CLI_PATH", &cli)
        .env("CODEX_APP_RUNTIME_CLI_PATH", &cli)
        .env("CODEX_APP_SERVER_USE_LOCAL_DAEMON", "0")
        .env("CODEX_STUDIO_LIVE_COMPACT", "1")
        .env("CODEX_STUDIO_DESKTOP", "1")
        .env("CODEX_STUDIO_LC_HOME", &paths.context)
        .env("CODEX_STUDIO_BOARD_EVENTS", "1")
        .stderr(Stdio::piped())
        .args(["--listen", "stdio://"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    command.spawn().map_err(|_| START)
}

pub fn command_word<'a>(value: &'a V, name: &str) -> &'a str {
    value[name].as_str().unwrap_or_default()
}
pub fn cloud(account: &V, config: &V, providers: &V) -> bool {
    let provider = config["model_provider"]
        .as_str()
        .or(providers["defaultProviderId"].as_str())
        .unwrap_or("openai");
    account["type"] == "chatgpt"
        && provider == "openai"
        && command_word(config, "openai_base_url").is_empty()
        && providers["data"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|v| v["id"] == provider)
            .is_none_or(|e| e["settings"]["type"] == "openai")
}
pub fn privileged(cfg: &V) -> bool {
    match cfg["default_permissions"]
        .as_str()
        .filter(|v| !v.is_empty())
    {
        Some(profile) => profile == ":danger-full-access",
        None => cfg["sandbox_mode"] == "danger-full-access",
    }
}
pub fn policy(value: &str, cfg: &V) -> Result<V> {
    let selected = match value {
        "workspace-write" | "read-only" | "auto-review" | "danger-full-access" => {
            let sandbox = if value == "auto-review" {
                "workspace-write"
            } else {
                value
            };
            let reviewer = if value == "auto-review" {
                "auto_review"
            } else {
                "user"
            };
            let ask = if value == "danger-full-access" {
                "never"
            } else {
                "on-request"
            };
            json!({"sandbox":sandbox,"approvalsReviewer":reviewer,"approvalPolicy":ask})
        }
        "" => {
            let mut p = json!({
                "approvalPolicy":cfg.get("approval_policy").filter(|v|!v.is_null()).cloned().unwrap_or(json!("on-request")),
                "approvalsReviewer":cfg["approvals_reviewer"].as_str().unwrap_or("user")
            });
            if let Some(t) = cfg["default_permissions"]
                .as_str()
                .filter(|x| !x.is_empty())
            {
                p["permissions"] = json!(t);
            } else if let Some(t) = cfg["sandbox_mode"].as_str().filter(|x| !x.is_empty()) {
                p["sandbox"] = json!(t);
            } else {
                p["permissions"] = json!(":workspace");
            }
            p
        }
        _ => return Err("未知权限模式。"),
    };
    Ok(selected)
}
pub fn verify_policy(actual: &V, p: &V) -> Result<()> {
    if let Some(mode) = p["sandbox"].as_str() {
        let s = match mode {
            "workspace-write" => "workspaceWrite",
            "read-only" => "readOnly",
            "danger-full-access" => "dangerFullAccess",
            _ => return Err(POLICY),
        };
        if actual["sandbox"]["type"] != s {
            return Err(POLICY);
        }
    }
    if !p["permissions"].is_null() && actual["activePermissionProfile"]["id"] != p["permissions"] {
        return Err(POLICY);
    }
    if p["approvalPolicy"] != actual["approvalPolicy"] {
        return Err(POLICY);
    }
    let auto = |v: &V| match v.as_str() {
        Some("user") => Ok(false),
        Some("auto_review" | "guardian_subagent") => Ok(true),
        _ => Err(POLICY),
    };
    if auto(&p["approvalsReviewer"])? != auto(&actual["approvalsReviewer"])? {
        return Err(POLICY);
    }
    Ok(())
}

pub fn decide(
    request: &V,
    yes: bool,
    mutable_answers: &mut std::collections::HashMap<String, String>,
) -> V {
    let p = &request["params"];
    match command_word(request, "method") {
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            json!({"decision":if yes{"accept"}else{"decline"}})
        }
        "item/permissions/requestApproval" => {
            json!({"permissions":if yes{p["permissions"].clone()}else{json!({})},"scope":"turn"})
        }
        "item/tool/requestUserInput" => {
            let mut answers = json!({});
            if yes {
                for q in p["questions"].as_array().into_iter().flatten() {
                    let Some(k) = q["id"].as_str() else { continue };
                    if let Some(answer) = mutable_answers.remove(k).filter(|v| !v.trim().is_empty())
                    {
                        answers[k] = json!({"answers":[answer.trim()]});
                    }
                }
            }
            json!({"answers":answers})
        }
        "mcpServer/elicitation/request"
            if yes && let Some(content) = form_answer(p, mutable_answers) =>
        {
            json!({"action":"accept","content":content,"_meta":null})
        }
        "mcpServer/elicitation/request" => json!({"action":"decline","content":null,"_meta":null}),
        _ => json!({"decision":"denied"}),
    }
}

pub enum Event {
    Pipe(V),
    Board(V),
    Offline(&'static str),
    Voice(u64, V),
    Git(String, String),
    Version(String),
    Archive(V),
}
#[derive(Clone)]
pub struct Emitter {
    pub tx: mpsc::SyncSender<Event>,
    pub ctx: egui::Context,
}
impl Emitter {
    pub fn fire(&self, event: Event) -> bool {
        let ok = self.tx.send(event).is_ok();
        if ok {
            self.ctx.request_repaint();
            crate::native_wake();
        }
        ok
    }
}

pub struct Client {
    pipe: Option<Sender<Vec<u8>>>,
}
impl Client {
    #[cfg(test)]
    pub fn offline(_: Paths, _: Emitter) -> Self {
        Self { pipe: None }
    }
    pub fn launch(paths: Paths, output: Emitter) -> Self {
        let (tx, rx) = mpsc::channel();
        let cmd = tx.clone();
        let worker = thread::Builder::new()
            .name("studio-local".into())
            .spawn(move || {
                if let Err(error) = run(paths, &output, cmd, rx) {
                    output.fire(Event::Offline(error));
                }
            });
        Self {
            pipe: if worker.is_ok() { Some(tx) } else { None },
        }
    }
    pub fn write(&self, msg: V) -> Result<()> {
        let mut frame = serde_json::to_vec(&msg).map_err(|_| READ)?;
        frame.push(b'\n');
        self.pipe
            .as_ref()
            .ok_or(START)?
            .send(frame)
            .map_err(|_| START)
    }
    pub fn stop(&mut self) {
        if let Some(tx) = self.pipe.take() {
            let _ = tx.send(Vec::new());
        }
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(
    paths: Paths,
    output: &Emitter,
    cmd: Sender<Vec<u8>>,
    queue: Receiver<Vec<u8>>,
) -> Result<()> {
    let mut child = engine(&paths)?;
    // 严格识别本地服务的短计数行，其余诊断丢弃。不要把 stderr 混入会话消息。
    if let Some(errors) = child.stderr.take() {
        let pulse = output.clone();
        let _ = thread::Builder::new()
            .name("studio-team".into())
            .spawn(move || {
                let mut source = BufReader::new(errors);
                let mut bytes = Vec::with_capacity(768);
                let mut skip = false;
                loop {
                    bytes.clear();
                    match (&mut source).take(4096).read_until(b'\n', &mut bytes) {
                        Ok(0) | Err(_) => break,
                        _ => (),
                    }
                    if !bytes.ends_with(b"\n") {
                        skip = true;
                        continue;
                    }
                    if skip {
                        skip = false;
                        continue;
                    }
                    if let Some(body) = bytes.strip_prefix(b"STUDIO_BOARD_V1 ")
                        && let Ok(v) = serde_json::from_slice::<V>(body)
                        && !pulse.fire(Event::Board(v))
                    {
                        break;
                    }
                }
            });
    }
    let out = child.stdout.take().ok_or(START)?;
    let mut input = child.stdin.take().ok_or(START)?;
    let stream = output.clone();
    let reader = thread::Builder::new()
        .name("studio-stream".into())
        .spawn(move || {
            let mut reader = BufReader::new(out);
            let mut data = Vec::new();
            loop {
                data.clear();
                match (&mut reader).take(LIMIT + 1).read_until(b'\n', &mut data) {
                    Ok(n) if n > 0 && n <= LIMIT as usize => (),
                    _ => break,
                }
                let Ok(frame) = serde_json::from_slice::<V>(&data) else {
                    continue;
                };
                if data.capacity() > 256 * 1024 {
                    data = Vec::new();
                }
                if !stream.fire(Event::Pipe(frame)) {
                    break;
                }
            }
            let _ = cmd.send(Vec::new());
        });
    if reader.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return Err(START);
    }
    let mut clean = false;
    while let Ok(buf) = queue.recv() {
        if buf.is_empty() {
            clean = true;
            break;
        }
        if input.write_all(&buf).and_then(|_| input.flush()).is_err() {
            break;
        }
    }
    drop(input);
    let limit = Instant::now() + Duration::from_secs(3);
    while Instant::now() < limit {
        if let Ok(Some(_)) = child.try_wait() {
            return Err(if clean {
                "本地引擎已断开，请刷新重新连接。"
            } else {
                READ
            });
        }
        thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(READ)
}

/// 仅接受可逐个向用户展示、重新验证的普通 MCP 表单。URL 授权在官方窗口处理。
pub(super) fn form_fields(p: &V) -> Option<Vec<(&str, &V, bool)>> {
    if p["mode"] == "url" || p["url"].is_string() {
        return None;
    }
    let schema = &p["requestedSchema"];
    if schema["type"] != "object" {
        return None;
    }
    let properties = schema["properties"].as_object()?;
    if properties.len() > 10 {
        return None;
    }
    let required = schema["required"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if required
        .iter()
        .any(|k| k.as_str().is_none_or(|name| !properties.contains_key(name)))
    {
        return None;
    }
    properties
        .iter()
        .map(|(key, field)| {
            if key.is_empty()
                || key.len() > 100
                || !matches!(
                    command_word(field, "type"),
                    "string" | "integer" | "number" | "boolean"
                )
                || field["enum"]
                    .as_array()
                    .is_some_and(|v| v.len() > 10 || v.iter().any(|x| !x.is_string()))
            {
                return None;
            }
            Some((key.as_str(), field, required.iter().any(|s| s == key)))
        })
        .collect()
}
pub(super) fn form_answer(p: &V, values: &std::collections::HashMap<String, String>) -> Option<V> {
    let mut output = json!({});
    for (key, field, required) in form_fields(p)? {
        let s = values.get(key).map(String::as_str).unwrap_or_default();
        if s.is_empty() && !required {
            continue;
        }
        if s.is_empty() || s.len() > 65536 {
            return None;
        }
        let v = match command_word(field, "type") {
            "boolean" => json!(s.parse::<bool>().ok()?),
            "integer" => json!(s.parse::<i64>().ok()?),
            "number" => json!(s.parse::<f64>().ok()?),
            "string" => json!(s),
            _ => return None,
        };
        if v.is_null() || field["enum"].as_array().is_some_and(|a| !a.contains(&v)) {
            return None;
        }
        if let Some(n) = v.as_f64()
            && (field["minimum"].as_f64().is_some_and(|k| n < k)
                || field["maximum"].as_f64().is_some_and(|k| n > k))
        {
            return None;
        }
        if let Some(s) = v.as_str() {
            let len = s.chars().count() as u64;
            if len < field["minLength"].as_u64().unwrap_or(0)
                || len > field["maxLength"].as_u64().unwrap_or(65536)
            {
                return None;
            }
        }
        output[key] = v;
    }
    Some(output)
}
