//! 图形界面的状态只保留当前会话已显示的条目。模型请求通过本机固定应用服务发送。
use crate::protocol::{self, Client, Emitter, Event, Paths, command_word as field, valid};
use crate::voice::Voice;
use eframe::egui;
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Default, Deserialize, Serialize, Clone)]
#[serde(default)]
pub struct Preferences {
    pub theme: String,
    pub model: String,
    pub effort: String,
    pub speed: String,
    pub folded: bool,
    pub width: f32,
    pub voice: String,
    pub collapsed: HashSet<String>,
    pub expanded: HashSet<String>,
    pub pinned: Vec<String>,
}
impl Preferences {
    fn local(file: &Path) -> Option<Self> {
        if !file.parent().is_some_and(crate::legacy::safe_dir)
            || !protocol::simple_file(file)
            || file.metadata().ok()?.len() > 64_000
        {
            return None;
        }
        use std::io::Read;
        let mut bytes = Vec::new();
        fs::File::open(file)
            .ok()?
            .take(64_001)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > 64_000 {
            return None;
        }
        serde_json::from_slice(&bytes).ok()
    }
    pub fn load(paths: &Paths) -> Self {
        let dir = paths.store.join("custom-ui");
        let file = dir.join("rust-ui.json");
        if let Some(current) = Self::local(&file) {
            return current;
        }
        if let Some(migrated) = crate::legacy::migrate(&dir) {
            migrated.write(paths, true);
            return Self::local(&file).unwrap_or(migrated);
        }
        Self {
            width: 282.,
            theme: "system".into(),
            voice: "stream".into(),
            ..Default::default()
        }
    }
    pub fn save(&self, paths: &Paths) {
        self.write(paths, false);
    }
    fn write(&self, paths: &Paths, initial: bool) {
        let dir = paths.store.join("custom-ui");
        if !dir
            .ancestors()
            .find(|p| p.symlink_metadata().is_ok())
            .is_some_and(crate::legacy::safe_dir)
            || fs::create_dir_all(&dir).is_err()
            || !crate::legacy::safe_dir(&dir)
        {
            return;
        }
        let Ok(data) = serde_json::to_vec(self) else {
            return;
        };
        if data.len() > 64_000 {
            return;
        }
        let file = dir.join("rust-ui.json");
        if file.exists() && !protocol::simple_file(&file) {
            return;
        }
        let tmp = dir.join(format!("prefs-{}.tmp", uuid::Uuid::new_v4().simple()));
        let Ok(mut out) = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp)
        else {
            return;
        };
        let ok = out.write_all(&data).is_ok() && out.flush().is_ok();
        drop(out);
        let committed = ok
            && if initial {
                // 不使用覆盖标记：两次启动并发迁移时，只有最先完成的偏好会落盘。
                use std::os::windows::ffi::OsStrExt;
                let wide = |p: &Path| {
                    p.as_os_str()
                        .encode_wide()
                        .chain(Some(0))
                        .collect::<Vec<u16>>()
                };
                let source = wide(&tmp);
                let target = wide(&file);
                unsafe {
                    windows_sys::Win32::Storage::FileSystem::MoveFileExW(
                        source.as_ptr(),
                        target.as_ptr(),
                        0,
                    ) != 0
                }
            } else {
                fs::rename(&tmp, &file).is_ok()
            };
        if !committed {
            let _ = fs::remove_file(tmp);
        }
    }
}

#[derive(Default, Clone)]
pub struct Choice {
    pub model: String,
    pub effort: String,
    pub speed: String,
    pub access: String,
}
#[derive(Default, Clone)]
pub struct Draft {
    pub text: String,
    pub files: Vec<PathBuf>,
}
#[derive(Default, Clone, PartialEq)]
pub struct Target {
    pub id: String,
    pub cwd: String,
    pub project: String,
}
impl Target {
    pub fn key(&self) -> String {
        if !self.id.is_empty() {
            self.id.clone()
        } else {
            format!("new:{}", self.cwd)
        }
    }
}
#[derive(Clone, Default)]
pub struct Topic {
    pub target: Target,
    pub title: String,
    pub provider: String,
    pub recency: i64,
    pub branch: String,
}
#[derive(Clone, Default)]
pub struct Project {
    pub name: String,
    pub roots: Vec<String>,
    pub id: String,
}
#[derive(Default, Clone)]
pub struct Profile {
    pub name: String,
    pub plan: String,
    pub cloud: bool,
    pub provider: String,
    pub quota: Vec<Allowance>,
}
#[derive(Default, Clone)]
pub struct Allowance {
    pub remain: f64,
    pub minutes: i64,
    pub reset: i64,
}
#[derive(Clone, Default)]
pub struct Model {
    pub slug: String,
    pub label: String,
    pub efforts: Vec<String>,
    pub default: String,
    pub speeds: Vec<String>,
    pub default_speed: String,
}
#[derive(Default)]
pub struct Message {
    pub images: Vec<PathBuf>,
    pub detail: Option<crate::timeline::Detail>,
    pub formatted: std::cell::OnceCell<crate::markdown::Document>,
    pub height: std::cell::Cell<(f32, f32)>,
    pub id: String,
    pub kind: String,
    pub title: String,
    pub text: String,
    pub pending: bool,
}
#[derive(Clone)]
pub struct Request {
    pub msg: V,
    pub answers: HashMap<String, String>,
}
#[derive(Default, Clone)]
pub struct Extension {
    pub name: String,
    pub note: String,
    pub enabled: bool,
    pub installed: bool,
}

#[derive(Clone, PartialEq, Default)]
pub enum Modal {
    #[default]
    Closed,
    Search(bool),
    Settings,
    Quota,
    Plugins(bool),
    Rename(String),
    Model,
    Access,
    FullAccess,
    Folder,
    ProjectRoots,
    Close,
    Rollback,
    Archive(String),
    Resume(String),
}

#[derive(Clone)]
pub struct Submission {
    pub target: Target,
    pub options: Choice,
    pub draft: Draft,
    pub params: V,
    pub origin: String,
}
pub struct CloudRequest {
    kind: &'static str,
    generation: u64,
    config: V,
}
pub enum Job {
    Init,
    Config,
    Providers,
    Profile,
    Quota(bool),
    Cloud(Box<CloudRequest>, u8),
    Models(String),
    Threads(bool, bool),
    Search(bool),
    Projects,
    Panel(bool),
    AddProject(PathBuf),
    Read(String, bool),
    Timeline(crate::timeline::Query),
    Retire(String),
    Resolve(String),
    Rename(String, String),
    Archive(String, bool),
    Policy(String),
    ConfigForSend,
    Unsubscribed(V),
    Opened(V),
    Sending,
    Steering,
    Stopping,
    Voice(u64, usize),
}
pub struct Pending {
    pub job: Job,
    pub at: Instant,
}
pub struct Studio {
    pub paths: Paths,
    pub ctx: egui::Context,
    pub sender: Emitter,
    pub events: mpsc::Receiver<Event>,
    pub engine: Client,
    pub online: bool,
    pub timeline: crate::timeline::Timeline,
    pub seq: u64,
    pub pending: HashMap<u64, Pending>,
    pub preferences: Preferences,
    pub selected: Target,
    pub draft: Draft,
    pub options: Choice,
    pub custom_full: bool,
    pub choices: HashMap<String, Choice>,
    pub drafts: HashMap<String, Draft>,
    pub rows: Vec<Topic>,
    pub hits: Vec<Topic>,
    pub query: String,
    pub searching: bool,
    pub renaming: String,
    pub projects: Vec<Project>,
    pub models: Vec<Model>,
    pub extensions: Vec<Extension>,
    pub extension_search: String,
    pub list_cursor: String,
    pub history_cursor: String,
    pub messages: Vec<Message>,
    pub loading: bool,
    pub settings: V,
    pub account: V,
    pub providers: V,
    pub profile: Profile,
    pub modal: Modal,
    pub approvals: VecDeque<Request>,
    pub inflight: Option<Box<Submission>>,
    pub active: HashMap<String, String>,
    pub submitted: HashSet<String>,
    pub plan: String,
    pub loaded: HashMap<String, V>,
    pub token_usage: String,
    pub focus: bool,
    pub scroll: bool,
    pub vcs_open: bool,
    pub vcs: String,
    pub error: String,
    pub toast: Option<(String, Instant)>,
    pub need_save: Option<Instant>,
    pub refresh_at: Option<Instant>,
    pub navigation: Vec<Target>,
    pub index: usize,
    pub quitting: bool,
    pub voice: Voice,
    pub initializing: Option<String>,
    pub last_focus: bool,
    pub last_refresh: Instant,
    pub last_allowance: Option<Instant>,
    cloud_generation: u64,
    pub last_launch: Option<Instant>,
    pub update_text: String,
    pub busy_update: bool,
    pub composing: bool,
    pub model_filter: String,
    pub effort_once: String,
}

pub fn text(s: &str, max: usize) -> String {
    let end = s.char_indices().nth(max).map_or(s.len(), |x| x.0);
    s[..end].to_owned()
}
pub fn tail(s: &str, max: usize) -> String {
    s[s.ceil_char_boundary(s.len().saturating_sub(max))..].to_owned()
}
pub fn basename(s: &str) -> String {
    Path::new(s)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string()
}
pub fn tier(s: &str) -> &str {
    match s {
        "fast" => "priority",
        "" | "standard" => "default",
        v => v,
    }
}
fn folder_ok(dir: &str) -> bool {
    !dir.is_empty() && Path::new(dir).is_absolute() && Path::new(dir).is_dir()
}

impl Topic {
    pub fn from(v: &V) -> Option<Topic> {
        let id = field(v, "id");
        if !valid(id) || v["source"].is_object() || v["canAcceptDirectInput"] == false {
            return None;
        }
        let title = [field(v, "name"), field(v, "preview")]
            .into_iter()
            .find(|s| !s.trim().is_empty())
            .unwrap_or("新对话");
        Some(Topic {
            target: Target {
                id: id.into(),
                cwd: field(v, "cwd").into(),
                project: field(v, "projectId").into(),
            },
            title: text(title, 170).replace(['\n', '\r'], " "),
            provider: field(v, "modelProvider").into(),
            recency: v["recencyAt"]
                .as_i64()
                .or(v["updatedAt"].as_i64())
                .unwrap_or_default(),
            branch: field(&v["gitInfo"], "branch").into(),
        })
    }
}
impl Model {
    pub fn from(v: &V) -> Option<Self> {
        let slug = field(v, "model");
        if slug.is_empty() {
            return None;
        }
        let label = field(v, "displayName");
        let efforts = v["supportedReasoningEfforts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e["reasoningEffort"].as_str().map(str::to_string))
            .collect();
        let mut speeds = vec!["default".to_owned()];
        for key in ["serviceTiers", "additionalSpeedTiers"] {
            for x in v[key].as_array().into_iter().flatten() {
                let speed = tier(x.as_str().unwrap_or_else(|| field(x, "id")));
                if matches!(speed, "priority" | "ultrafast") && !speeds.iter().any(|s| s == speed) {
                    speeds.push(speed.to_owned());
                }
            }
        }
        Some(Self {
            slug: slug.into(),
            label: if label.is_empty() { slug } else { label }.to_owned(),
            efforts,
            default: field(v, "defaultReasoningEffort").to_owned(),
            speeds,
            default_speed: tier(field(v, "defaultServiceTier")).to_owned(),
        })
    }
}
impl Message {
    pub fn from(v: &V, pending: bool) -> Option<Self> {
        let id = field(v, "id").to_owned();
        let kind = field(v, "type");
        let mut title = String::new();
        let message = match kind {
            "userMessage" => v["content"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|x| match field(x, "type") {
                    "text" | "inputText" | "input_text" => field(x, "text").to_owned(),
                    "skill" => format!("{} ", field(x, "name")),
                    _ => format!(
                        "〔{}〕",
                        x["name"]
                            .as_str()
                            .map(str::to_owned)
                            .or_else(|| x["path"].as_str().map(basename))
                            .filter(|s| !s.is_empty())
                            .unwrap_or("附件".into())
                    ),
                })
                .collect::<Vec<_>>()
                .join("\n"),
            "agentMessage" | "plan" => field(v, "text").to_owned(),
            "commandExecution" => {
                let code = v["exitCode"].as_i64();
                title = if pending {
                    "正在运行命令".into()
                } else if let Some(code) = code.filter(|x| *x != 0) {
                    format!("命令退出码 {code}")
                } else {
                    "已运行命令".into()
                };
                format!(
                    "{}\n\n{}",
                    text(field(v, "command"), 4096),
                    tail(field(v, "aggregatedOutput"), 16000)
                )
            }
            "fileChange" => {
                title = format!("文件更改 · {}", v["changes"].as_array().map_or(0, Vec::len));
                let mut body = String::new();
                for x in v["changes"].as_array().into_iter().flatten() {
                    body.push_str(field(x, "path"));
                    body.push('\n');
                    body.push_str(&text(field(x, "diff"), 64000));
                    body.push('\n');
                    if body.len() > 192000 {
                        break;
                    }
                }
                body
            }
            "mcpToolCall" | "dynamicToolCall" => {
                title = [field(v, "server"), field(v, "namespace"), field(v, "tool")]
                    .into_iter()
                    .filter(|x| !x.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                if pending {
                    "正在调用工具"
                } else if v["success"] == false {
                    "工具执行失败"
                } else {
                    "调用已结束"
                }
                .into()
            }
            "webSearch" => {
                title = "搜索网页".into();
                v["query"]
                    .as_str()
                    .unwrap_or_else(|| field(&v["action"], "query"))
                    .to_owned()
            }
            "collabAgentToolCall" => {
                title = format!("子代理 · {}", field(v, "tool"));
                field(v, "status").to_owned()
            }
            "imageGeneration" | "imageView" => {
                title = "图片".into();
                v["savedPath"]
                    .as_str()
                    .unwrap_or_else(|| field(v, "path"))
                    .to_owned()
            }
            "contextCompaction" => {
                title = "已压缩上下文".into();
                String::new()
            }
            _ => return None,
        };
        Some(Self {
            id,
            kind: kind.to_owned(),
            title,
            images: if kind == "userMessage" {
                v["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|v| v["type"] == "localImage")
                    .filter_map(|v| v["path"].as_str().map(PathBuf::from))
                    .take(12)
                    .collect()
            } else {
                Vec::new()
            },
            text: message,
            pending,
            ..Default::default()
        })
    }
}

pub fn input(draft: &Draft) -> Result<V, &'static str> {
    let mut items = Vec::new();
    for p in &draft.files {
        if !p.is_absolute() || !p.is_file() {
            return Err("附件位置已变化，请重新选择文件。");
        }
        let ext = p
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        items.push(match ext.as_str(){
            "jpg"|"jpeg"|"png"|"webp"|"gif"=>json!({"type":"localImage","path":p}),
            "wav"|"mp3"|"ogg"|"m4a"|"flac"=>json!({"type":"localAudio","path":p}),
            _=>json!({"type":"mention","path":p,"name":p.file_name().unwrap_or_default().to_string_lossy()})
        });
    }
    if !draft.text.trim().is_empty() {
        items.push(json!({"type":"text","text":draft.text.trim(),"text_elements":[]}));
    }
    if items.is_empty() {
        return Err("请输入消息或添加文件。");
    }
    Ok(V::Array(items))
}

impl Studio {
    pub fn new(ctx: egui::Context, paths: Paths, initial: Option<String>) -> Self {
        Self::create(ctx, paths, initial, Client::launch)
    }
    pub(crate) fn create(
        ctx: egui::Context,
        paths: Paths,
        initial: Option<String>,
        connect: fn(Paths, Emitter) -> Client,
    ) -> Self {
        let (tx, events) = mpsc::sync_channel(512);
        let sender = Emitter {
            tx,
            ctx: ctx.clone(),
        };
        let preferences = Preferences::load(&paths);
        let engine = connect(paths.clone(), sender.clone());
        let mut app = Self {
            paths,
            ctx,
            sender,
            events,
            engine,
            preferences,
            initializing: initial,
            online: false,
            timeline: Default::default(),
            seq: 0,
            pending: HashMap::new(),
            selected: Target::default(),
            draft: Draft::default(),
            options: Choice::default(),
            custom_full: false,
            choices: HashMap::new(),
            drafts: HashMap::new(),
            rows: vec![],
            hits: vec![],
            query: String::new(),
            searching: false,
            renaming: String::new(),
            projects: vec![],
            models: vec![],
            extensions: vec![],
            extension_search: String::new(),
            list_cursor: String::new(),
            history_cursor: String::new(),
            messages: vec![],
            loading: false,
            settings: V::Null,
            account: V::Null,
            providers: V::Null,
            profile: Profile::default(),
            modal: Modal::Closed,
            approvals: VecDeque::new(),
            inflight: None,
            active: HashMap::new(),
            submitted: HashSet::new(),
            plan: String::new(),
            loaded: HashMap::new(),
            token_usage: String::new(),
            focus: true,
            scroll: true,
            vcs_open: false,
            vcs: String::new(),
            error: String::new(),
            toast: None,
            need_save: None,
            refresh_at: None,
            navigation: vec![Target::default()],
            index: 0,
            quitting: false,
            voice: Voice::default(),
            last_focus: true,
            last_refresh: Instant::now(),
            last_allowance: None,
            cloud_generation: 0,
            last_launch: None,
            update_text: String::new(),
            busy_update: false,
            composing: false,
            model_filter: String::new(),
            effort_once: String::new(),
        };
        app.apply_theme();
        app.handshake();
        app
    }
    fn handshake(&mut self) {
        self.rpc("initialize",json!({"clientInfo":{"name":"codex_studio_local","title":"Codex Studio","version":"0.177.4"},"capabilities":{"experimentalApi":true}}),Job::Init);
    }
    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now() + Duration::from_secs(4)));
        self.ctx.request_repaint_after(Duration::from_secs(4));
    }
    pub fn save(&mut self) {
        self.need_save = Some(Instant::now() + Duration::from_millis(350));
        self.ctx.request_repaint_after(Duration::from_millis(400));
    }
    pub fn rpc(&mut self, method: &str, params: V, job: Job) {
        self.seq += 1;
        if let Err(e) = self
            .engine
            .write(json!({"method":method,"id":self.seq,"params":params}))
        {
            self.failed(job, e.into());
            return;
        }
        self.pending.insert(
            self.seq,
            Pending {
                job,
                at: Instant::now(),
            },
        );
        self.ctx.request_repaint_after(Duration::from_secs(46));
    }
    pub fn refresh(&mut self) {
        if !self.online {
            self.engine.stop();
            let (tx, events) = mpsc::sync_channel(512);
            self.sender = Emitter {
                tx,
                ctx: self.ctx.clone(),
            };
            self.events = events;
            self.pending.clear();
            self.loaded.clear();
            self.active.clear();
            self.approvals.clear();
            self.engine = Client::launch(self.paths.clone(), self.sender.clone());
            self.error.clear();
            self.handshake();
            return;
        }
        self.last_refresh = Instant::now();
        self.list(false);
        self.rpc("project/list", json!({"limit":100}), Job::Projects);
    }
    fn filter(&self, archived: bool) -> V {
        json!({"archived":archived,"limit":80,"sortKey":"updated_at","modelProviders":[],"useStateDbOnly":true,
            "sourceKinds":["cli","appServer","vscode","unknown"]})
    }
    pub fn list(&mut self, more: bool) {
        if self
            .pending
            .values()
            .any(|x| matches!(x.job, Job::Threads(..)))
        {
            return;
        }
        let mut args = self.filter(false);
        if more && !self.list_cursor.is_empty() {
            args["cursor"] = json!(self.list_cursor);
        }
        self.rpc(
            "thread/list",
            args,
            Job::Threads(more, self.rows.is_empty()),
        );
    }
    pub fn search(&mut self, archives: bool) {
        if !self.online || self.searching {
            return;
        }
        self.searching = true;
        let mut args = self.filter(archives);
        if !self.query.trim().is_empty() {
            args["searchTerm"] = json!(text(self.query.trim(), 200));
        }
        self.hits.clear();
        self.rpc("thread/list", args, Job::Search(archives));
    }
    pub fn open_panel(&mut self, skills: bool) {
        self.modal = Modal::Plugins(skills);
        self.extension_search.clear();
        self.extensions.clear();
        let params = if self.selected.cwd.is_empty() {
            json!({})
        } else {
            json!({"cwds":[self.selected.cwd]})
        };
        self.rpc(
            if skills { "skills/list" } else { "plugin/list" },
            params,
            Job::Panel(skills),
        );
    }
    pub fn preview_policy(&mut self) {
        self.custom_full = self.settings["customFull"] == true;
        if !self.selected.cwd.is_empty() && self.online {
            self.rpc(
                "config/read",
                json!({"cwd":self.selected.cwd}),
                Job::Policy(self.selected.cwd.clone()),
            );
        }
    }
    pub fn current(&self) -> Option<&Topic> {
        self.rows.iter().find(|t| t.target.id == self.selected.id)
    }
    pub fn current_model(&self) -> Option<&Model> {
        self.models.iter().find(|m| m.slug == self.options.model)
    }
    pub fn current_provider(&self) -> String {
        self.current()
            .map(|t| t.provider.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.profile.provider.clone())
    }
    pub fn cloud(&self) -> bool {
        self.profile.cloud && self.current_provider() == "openai"
    }
    pub fn reload_profile(&mut self) {
        self.rpc("account/read", json!({"refreshToken":false}), Job::Profile);
        self.rpc("modelProvider/list", json!({}), Job::Providers);
    }
    fn profile_changed(&mut self) {
        let old = self.profile.cloud;
        self.profile.cloud = protocol::cloud(&self.account, &self.settings, &self.providers)
            && !self.settings.is_null()
            && !self.providers.is_null();
        self.profile.name = field(&self.account, "name").to_owned();
        self.profile.plan = field(&self.account, "planType").to_owned();
        if self.profile.name.is_empty() {
            self.profile.name = if self.account["type"] == "apiKey" {
                "API".into()
            } else {
                field(&self.account, "email")
                    .split('@')
                    .next()
                    .unwrap_or("")
                    .into()
            };
        }
        self.profile.provider = self.settings["model_provider"]
            .as_str()
            .or(self.providers["defaultProviderId"].as_str())
            .unwrap_or("openai")
            .to_owned();
        if !self.profile.cloud {
            self.profile.quota.clear();
        }
        if self.cloud() && !old {
            self.limits(false);
        }
    }
    // 每次真正打开 dot 或读取额度前重取账号和供应商元信息。
    // 中途切换会话或账号将使未完成的请求失效，不保存认证材料或接口地址。
    fn cloud_action(&mut self, kind: &'static str) {
        if !self.online || !self.cloud() {
            return;
        }
        let query = CloudRequest {
            kind,
            generation: self.cloud_generation,
            config: V::Null,
        };
        self.rpc(
            "account/read",
            json!({"refreshToken":false}),
            Job::Cloud(Box::new(query), 0),
        );
    }
    fn finish_cloud(&mut self, mut req: Box<CloudRequest>, stage: u8, value: V) {
        if req.generation != self.cloud_generation || !self.cloud() {
            return;
        }
        match stage {
            0 if value["account"]["type"] == "chatgpt" => {
                self.rpc("config/read", json!({}), Job::Cloud(req, 1));
            }
            1 if value["config"].is_object() => {
                let c = &value["config"];
                req.config = json!({"model_provider":c["model_provider"],"openai_base_url":if field(c,"openai_base_url").is_empty(){""}else{"custom"}});
                self.rpc("modelProvider/list", json!({}), Job::Cloud(req, 2));
            }
            2 if value["data"].is_array()
                && protocol::cloud(&json!({"type":"chatgpt"}), &req.config, &value) =>
            {
                match req.kind {
                    "quota" | "quota-view" => self.rpc(
                        "account/rateLimits/read",
                        json!({"excludeResetCreditDetails":true}),
                        Job::Quota(req.kind == "quota-view"),
                    ),
                    "--dot" => match self.paths.launch("--dot", None) {
                        Ok(()) => self.toast("已请求打开 dot。"),
                        Err(e) => self.toast(e),
                    },
                    "--dot-web" => self
                        .ctx
                        .open_url(egui::OpenUrl::new_tab("https://chatgpt.com/dots")),
                    _ => (),
                }
            }
            _ => {
                self.profile.cloud = false;
                self.profile.quota.clear();
                self.toast("当前账号或供应商不支持此功能。");
            }
        }
    }
    pub fn limits(&mut self, open: bool) {
        if !self.cloud() {
            return;
        }
        if open {
            self.modal = Modal::Quota;
        }
        if !self.pending.values().any(|p| {
            matches!(&p.job, Job::Quota(_))
                || matches!(&p.job,Job::Cloud(q,_) if q.kind.starts_with("quota"))
        }) {
            self.last_allowance = Some(Instant::now());
            self.cloud_action(if open { "quota-view" } else { "quota" });
        }
    }
    fn receive_limits(&mut self, value: &V) {
        if !self.profile.cloud {
            return;
        }
        let windows = if value["rateLimitsByLimitId"]["codex"].is_object() {
            &value["rateLimitsByLimitId"]["codex"]
        } else {
            &value["rateLimits"]
        };
        if !windows.is_object() || windows["limitId"].as_str().is_some_and(|s| s != "codex") {
            return;
        }
        let values: Vec<_> = ["primary", "secondary"]
            .into_iter()
            .filter_map(|key| {
                let x = &windows[key];
                Some(Allowance {
                    remain: (100. - x["usedPercent"].as_f64()?).clamp(0., 100.),
                    minutes: x["windowDurationMins"].as_i64().unwrap_or(0),
                    reset: x["resetsAt"].as_i64().unwrap_or(0),
                })
            })
            .collect();
        if !values.is_empty() {
            self.profile.quota = values;
        }
    }
    pub fn models(&mut self) {
        let provider = self.current_provider();
        if self
            .pending
            .values()
            .any(|p| matches!(&p.job,Job::Models(t) if *t==provider))
        {
            return;
        }
        let mut args = json!({"limit":100,"includeHidden":false});
        if !provider.is_empty() {
            args["modelProvider"] = json!(provider);
        }
        self.rpc("model/list", args, Job::Models(provider));
    }
    pub fn normalize(&mut self) {
        let Some(row) = self.current_model().cloned() else {
            return;
        };
        if !row.efforts.contains(&self.options.effort) {
            self.options.effort = if row.efforts.contains(&row.default) {
                row.default
            } else {
                row.efforts.first().cloned().unwrap_or_default()
            };
        }
        if self.options.effort != "persistent" && !self.options.effort.is_empty() {
            self.effort_once = self.options.effort.clone();
        }
        if !row.speeds.contains(&self.options.speed) {
            self.options.speed = "default".into();
        }
    }
    pub fn remember_model(&mut self) {
        self.normalize();
        self.preferences.model = self.options.model.clone();
        self.preferences.effort = self.options.effort.clone();
        self.preferences.speed = self.options.speed.clone();
        self.save();
    }
    pub fn add_project(&mut self, path: PathBuf) {
        if !path.is_dir() || !path.is_absolute() {
            self.toast("请选择有效项目目录。");
            return;
        }
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        self.rpc("project/create",json!({"name":name,"roots":[{"path":path}],"idempotencyKey":uuid::Uuid::new_v4().to_string()}),Job::AddProject(path));
    }
    fn upsert(&mut self, topic: Topic) {
        let id = &topic.target.id;
        if let Some(slot) = self.rows.iter_mut().find(|row| row.target.id == *id) {
            *slot = topic;
        } else {
            self.rows.insert(0, topic);
        }
    }
    pub fn navigate(&mut self, by: isize) {
        let next = self.index.saturating_add_signed(by);
        if next < self.navigation.len() && next != self.index {
            self.index = next;
            self.select(self.navigation[next].clone(), false);
        }
    }
    pub fn select(&mut self, next: Target, record: bool) {
        if self.voice.active() {
            self.cancel_voice();
        }
        if record && self.selected != next {
            self.navigation.truncate(self.index + 1);
            self.navigation.push(next.clone());
            if self.navigation.len() > 100 {
                self.navigation.remove(0);
            }
            self.index = self.navigation.len() - 1;
        }
        let previous = self.current_provider();
        if self.draft.files.is_empty() && self.draft.text.is_empty() {
            self.drafts.remove(&self.selected.key());
        } else {
            self.drafts
                .insert(self.selected.key(), std::mem::take(&mut self.draft));
        }
        if !self.selected.id.is_empty() {
            self.choices
                .insert(self.selected.key(), self.options.clone());
        }
        self.cloud_generation = self.cloud_generation.wrapping_add(1);
        self.selected = next;
        self.preview_policy();
        self.draft = self.drafts.remove(&self.selected.key()).unwrap_or_default();
        self.options = self
            .choices
            .get(&self.selected.key())
            .cloned()
            .unwrap_or_else(|| Choice {
                model: if self.preferences.model.is_empty() {
                    self.options.model.clone()
                } else {
                    self.preferences.model.clone()
                },
                effort: if self.preferences.effort.is_empty() {
                    self.options.effort.clone()
                } else {
                    self.preferences.effort.clone()
                },
                speed: if self.preferences.speed.is_empty() {
                    self.options.speed.clone()
                } else {
                    self.preferences.speed.clone()
                },
                access: String::new(),
            });
        self.timeline.invalidate();
        self.history_cursor.clear();
        self.messages.clear();
        self.plan.clear();
        self.vcs.clear();
        self.token_usage.clear();
        self.modal = Modal::Closed;
        self.focus = true;
        self.scroll = true;
        self.error.clear();
        self.loading = false;
        if previous != self.current_provider() {
            self.models.clear();
            self.models();
        }
        self.normalize();
        if !self.selected.id.is_empty() {
            self.load_history(false);
        }
        if self.vcs_open {
            self.git();
        }
    }
    pub fn load_history(&mut self, more: bool) {
        if self.timeline.native {
            self.begin_page(more);
            return;
        }
        if !self.online || self.loading || self.selected.id.is_empty() {
            return;
        }
        self.loading = true;
        let cursor = if more && !self.history_cursor.is_empty() {
            json!(self.history_cursor)
        } else {
            V::Null
        };
        self.rpc("thread/turns/list",json!({"threadId":self.selected.id,"sortDirection":"desc","limit":10,"itemsView":"full","cursor":cursor}),Job::Read(self.selected.id.clone(),more));
    }
    pub fn attachments(&mut self, list: Vec<PathBuf>) {
        for p in list {
            if self.draft.files.len() >= 16 {
                self.toast("每条消息最多添加 16 个文件。");
                break;
            }
            if p.is_file() && p.is_absolute() && !self.draft.files.contains(&p) {
                self.draft.files.push(p);
            }
        }
    }
    pub fn working(&self) -> bool {
        self.active.contains_key(&self.selected.id)
    }
    pub fn stop(&mut self) {
        if let Some(turn) = self.active.get(&self.selected.id) {
            self.rpc(
                "turn/interrupt",
                json!({"threadId":self.selected.id,"turnId":turn}),
                Job::Stopping,
            );
        }
    }
    fn post(&mut self, mut d: Submission) -> Result<(), &'static str> {
        if !self.online {
            return Err("请先连接本机服务。");
        }
        if d.target.id.is_empty() {
            if d.target.cwd.is_empty() {
                d.target.cwd = self.paths.folder()?.to_string_lossy().into_owned();
            }
            if !folder_ok(&d.target.cwd) {
                return Err("原工作目录不可用，请重新选择。");
            }
        }
        let args = input(&d.draft)?;
        let mut params = json!({"input":args});
        if !d.options.model.is_empty() {
            params["model"] = json!(d.options.model);
        }
        if !d.options.effort.is_empty() {
            let row = self.current_model();
            if row.is_some_and(|m| !m.efforts.is_empty() && !m.efforts.contains(&d.options.effort))
            {
                return Err("当前模型不支持所选推理强度。");
            }
            params["effort"] = json!(d.options.effort);
        }
        if !d.options.speed.is_empty() {
            let speed = tier(&d.options.speed);
            if speed != "default"
                && !self
                    .current_model()
                    .is_some_and(|m| m.speeds.contains(&speed.to_string()))
            {
                return Err("所选加速档位当前不可用。");
            }
            params["serviceTierForTurn"] = json!(speed);
        }
        self.error.clear();
        let id = d.target.id.clone();
        if let Some(turn) = self.active.get(&id) {
            let request = json!({"threadId":id,"expectedTurnId":turn,"input":params["input"]});
            self.inflight = Some(Box::new(d));
            self.rpc("turn/steer", request, Job::Steering);
        } else {
            d.params = params;
            let config = if !d.target.cwd.is_empty() {
                json!({"cwd":d.target.cwd})
            } else {
                json!({})
            };
            let access = d.options.access.clone();
            self.inflight = Some(Box::new(d));
            if access.is_empty() {
                self.rpc("config/read", config, Job::ConfigForSend);
            } else {
                self.open_for_send(protocol::policy(&access, &V::Null)?, false);
            }
        }
        Ok(())
    }
    pub fn submit(&mut self) {
        if self.inflight.is_some() || self.voice.active() {
            return;
        }
        if self.draft.text.trim().is_empty() && self.draft.files.is_empty() {
            if self.working() {
                self.stop();
            }
            return;
        }
        self.timeline.sent();
        let send = Submission {
            target: self.selected.clone(),
            options: self.options.clone(),
            draft: self.draft.clone(),
            params: V::Null,
            origin: self.selected.key(),
        };
        if let Err(e) = self.post(send) {
            self.error = e.into();
            self.inflight = None;
        }
        self.focus = true;
        self.scroll = true;
    }

    fn open_for_send(&mut self, policy: V, unsubscribed: bool) {
        let Some(send) = self.inflight.as_ref() else {
            return;
        };
        let id = &send.target.id;
        if !id.is_empty() && !unsubscribed {
            if let Some(previous) = self.loaded.get(id) {
                if previous == &policy {
                    self.send_turn(id.to_string());
                    return;
                }
                self.rpc(
                    "thread/unsubscribe",
                    json!({"threadId":id}),
                    Job::Unsubscribed(policy),
                );
                return;
            }
        }
        let fresh = id.is_empty();
        let mut params = policy.clone();
        if fresh {
            params["cwd"] = json!(send.target.cwd);
            params["historyMode"] = json!("paginated");
            if self
                .projects
                .iter()
                .any(|p| p.id == send.target.project && p.roots.contains(&send.target.cwd))
            {
                params["projectId"] = json!(send.target.project);
            }
        } else {
            params["threadId"] = json!(id);
            params["excludeTurns"] = json!(true);
        }
        if !send.options.model.is_empty() {
            params["model"] = json!(send.options.model);
        }
        self.rpc(
            if fresh {
                "thread/start"
            } else {
                "thread/resume"
            },
            params,
            Job::Opened(policy),
        );
    }
    fn send_turn(&mut self, id: String) {
        let Some(send) = self.inflight.as_mut() else {
            return;
        };
        send.params["threadId"] = json!(id);
        let params = send.params.take();
        self.submitted.insert(id.clone());
        self.timeline.in_transit = Some(Instant::now());
        self.timeline.accepted = Some(id.clone());
        self.rpc("turn/start", params, Job::Sending);
    }

    pub fn answer(&mut self, yes: bool) {
        if let Some(mut q) = self.approvals.pop_front() {
            let id = q.msg["id"].clone();
            let result = protocol::decide(&q.msg, yes, &mut q.answers);
            if self.engine.write(json!({"id":id,"result":result})).is_err() {
                self.error = "批准结果未能送达，请重新连接。".into();
            }
        }
    }
    fn merge(&mut self, message: Message) {
        if !message.id.is_empty()
            && let Some(old) = self.messages.iter_mut().rev().find(|t| t.id == message.id)
        {
            *old = message;
        } else {
            self.messages.push(message);
        }
    }
    fn failed(&mut self, job: Job, why: String) {
        match job {
            Job::Init => {
                self.online = false;
                self.engine.stop();
                self.error = why;
            }
            Job::Timeline(q) => self.failed_page(q, why),
            Job::Retire(id) => {
                // 取消订阅失败不把该线程误当作已连接，下一次发送将重新核对策略。
                self.timeline.pulse.remove(&id);
            }
            Job::Read(id, _) => {
                if id == self.selected.id {
                    self.loading = false;
                    self.error = why;
                }
            }
            Job::Cloud(q, _) if q.kind == "quota" => (),
            Job::Policy(_) | Job::Quota(false) => (),
            Job::Profile | Job::Providers => {
                self.profile.cloud = false;
                self.profile.quota.clear();
            }
            Job::Voice(id, _) => {
                if id == self.voice.generation && self.voice.active() {
                    self.cancel_voice();
                    self.toast("听写来源检查未通过。");
                }
            }
            Job::Search(_) => {
                self.searching = false;
                self.toast(why);
            }
            Job::Models(ref provider) if self.current_provider() != *provider => (),
            Job::ConfigForSend
            | Job::Unsubscribed(_)
            | Job::Opened(_)
            | Job::Sending
            | Job::Steering => {
                if let Some(d) = self.inflight.take() {
                    if !self.active.contains_key(&d.target.id) {
                        self.submitted.remove(&d.target.id);
                    }
                }
                self.error = why;
            }
            Job::Resolve(_) => self.toast("无法找到所选会话，请在左侧重新选择。"),
            _ => self.toast(why),
        }
    }
    fn finished_send(&mut self) {
        if let Some(sub) = self.inflight.take() {
            if self.selected.key() == sub.origin {
                if self.draft.text == sub.draft.text && self.draft.files == sub.draft.files {
                    self.draft = Draft::default();
                }
                if self.selected.id != sub.target.id {
                    self.selected = sub.target.clone();
                    self.navigation.truncate(self.index + 1);
                    self.navigation.push(sub.target.clone());
                    self.index = self.navigation.len() - 1;
                }
            } else if self
                .drafts
                .get(&sub.origin)
                .is_some_and(|d| d.text == sub.draft.text && d.files == sub.draft.files)
            {
                self.drafts.remove(&sub.origin);
            }
        }
        self.focus = true;
        self.scroll = true;
    }

    fn finished(&mut self, job: Job, mut value: V) {
        match job {
            Job::Init => {
                let norm = |s: &str| {
                    s.trim_start_matches(r"\\?\")
                        .trim_end_matches(['\\', '/'])
                        .replace('/', r"\")
                        .to_lowercase()
                };
                if !field(&value, "userAgent").contains("/0.177.4 ")
                    || norm(field(&value, "codexHome")) != norm(&self.paths.home.to_string_lossy())
                {
                    self.failed(Job::Init, "引擎版本或共享配置目录与启动信息不符。".into());
                    return;
                }
                if self
                    .engine
                    .write(json!({"method":"initialized","params":{}}))
                    .is_err()
                {
                    self.failed(Job::Init, "无法确认引擎启动状态。".into());
                    return;
                }
                self.online = true;
                self.error.clear();
                self.refresh();
                self.rpc("config/read", json!({}), Job::Config);
                self.reload_profile();
            }
            Job::Policy(cwd) => {
                if self.selected.cwd == cwd {
                    self.custom_full = protocol::privileged(&value["config"]);
                }
            }
            Job::Config => {
                let cfg = &value["config"];
                // 不保留完整配置和服务地址，窗口只消费展示所需元数据。
                self.settings = json!({"customFull":protocol::privileged(cfg),"model_provider":cfg["model_provider"],"model":cfg["model"],"model_reasoning_effort":cfg["model_reasoning_effort"],
                    "service_tier":cfg["service_tier"],"openai_base_url":if field(cfg,"openai_base_url").is_empty(){""}else{"custom"}});
                self.preview_policy();
                if self.options.model.is_empty() {
                    let fallback = |s: &String, key: &str| {
                        if !s.is_empty() {
                            s.clone()
                        } else {
                            field(cfg, key).into()
                        }
                    };
                    self.options.model = fallback(&self.preferences.model, "model");
                    self.options.effort =
                        fallback(&self.preferences.effort, "model_reasoning_effort");
                    self.options.speed =
                        tier(&fallback(&self.preferences.speed, "service_tier")).into();
                    self.normalize();
                }
                self.profile_changed();
                self.models();
            }
            Job::Profile => {
                let a = &value["account"];
                let name = a["name"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| field(a, "email").split('@').next().unwrap_or(""));
                self.account = json!({"name":name,"type":a["type"],"planType":a["planType"]});
                self.profile_changed();
            }
            Job::Providers => {
                self.providers = json!({"defaultProviderId":value["defaultProviderId"],"data":value["data"].as_array().into_iter().flatten().map(|p|
                    json!({"id":p["id"],"settings":{"type":p["settings"]["type"]}})).collect::<Vec<_>>()});
                self.profile_changed();
            }
            Job::Cloud(query, stage) => self.finish_cloud(query, stage, value),
            Job::Quota(_) => self.receive_limits(&value),
            Job::Models(provider) => {
                if provider != self.current_provider() {
                    self.models();
                    return;
                }
                let rows = value["data"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                self.models = rows.iter().filter_map(Model::from).collect();
                if self.current_model().is_none()
                    && let Some(m) = rows
                        .iter()
                        .find(|v| v["isDefault"] == true)
                        .or_else(|| rows.first())
                {
                    self.options.model = field(m, "model").to_owned();
                    self.options.effort = field(m, "defaultReasoningEffort").to_owned();
                    self.options.speed = tier(field(m, "defaultServiceTier")).into();
                }
                self.normalize();
            }
            Job::Threads(more, initial) => {
                let items: Vec<_> = value["data"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Topic::from)
                    .collect();
                if more {
                    for topic in items {
                        if !self.rows.iter().any(|r| r.target.id == topic.target.id) {
                            self.rows.push(topic);
                        }
                    }
                } else {
                    let preserve = self
                        .rows
                        .iter()
                        .filter(|r| {
                            self.active.contains_key(&r.target.id)
                                || r.target.id == self.selected.id
                        })
                        .filter(|r| !items.iter().any(|n| n.target.id == r.target.id))
                        .cloned()
                        .collect::<Vec<_>>();
                    self.rows = items;
                    self.rows.extend(preserve);
                }
                self.list_cursor = field(&value, "nextCursor").to_owned();
                if initial && let Some(id) = self.initializing.take() {
                    if let Some(item) = self.rows.iter().find(|r| r.target.id == id) {
                        self.select(item.target.clone(), true);
                    } else if valid(&id) {
                        self.rpc(
                            "thread/read",
                            json!({"threadId":id,"includeTurns":false}),
                            Job::Resolve(id),
                        );
                    }
                }
            }
            Job::Resolve(id) => {
                if let Some(t) = Topic::from(&value["thread"]).filter(|t| t.target.id == id) {
                    let target = t.target.clone();
                    self.upsert(t);
                    self.select(target, true);
                }
            }
            Job::Search(archive) => {
                self.searching = false;
                if self.modal == Modal::Search(archive) {
                    self.hits = value["data"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Topic::from)
                        .collect();
                }
            }
            Job::Projects => {
                self.projects = value["data"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| {
                        let id = field(v, "id");
                        if id.is_empty() {
                            return None;
                        }
                        let roots = v["roots"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|e| e["path"].as_str().map(str::to_owned))
                            .collect();
                        Some(Project {
                            id: id.into(),
                            roots,
                            name: field(v, "name").into(),
                        })
                    })
                    .collect();
            }
            Job::AddProject(cwd) => {
                let id = field(&value["project"], "id").to_string();
                self.rpc("project/list", json!({"limit":100}), Job::Projects);
                self.select(
                    Target {
                        cwd: cwd.to_string_lossy().into_owned(),
                        project: id,
                        ..Default::default()
                    },
                    true,
                );
            }
            Job::Timeline(q) => self.received_page(q, value),
            Job::Retire(id) => {
                self.timeline.pulse.remove(&id);
            }
            Job::Read(id, more) => {
                if id != self.selected.id {
                    return;
                }
                self.loading = false;
                self.history_cursor = field(&value, "nextCursor").to_owned();
                let mut initial = Vec::new();
                if let Some(turns) = value["data"].as_array_mut() {
                    for turn in turns.iter().rev() {
                        for item in turn["items"].as_array().into_iter().flatten() {
                            if let Some(m) = Message::from(item, false) {
                                initial.push(m);
                            }
                        }
                        if !turn["error"].is_null() {
                            initial.push(Message {
                                kind: "error".into(),
                                text: "这一轮没有完成。".into(),
                                ..Default::default()
                            });
                        }
                    }
                }
                let supplied = self
                    .messages
                    .iter()
                    .map(|m| m.id.as_str())
                    .filter(|s| !s.is_empty())
                    .collect::<HashSet<_>>();
                initial.retain(|m| !supplied.contains(m.id.as_str()));
                initial.append(&mut self.messages);
                self.messages = initial;
                if !more {
                    self.scroll = true;
                }
            }
            Job::Panel(skills) => {
                if self.modal != Modal::Plugins(skills) {
                    return;
                }
                self.extensions.clear();
                let key = if skills { "data" } else { "marketplaces" };
                for marketplace in value[key].as_array().into_iter().flatten() {
                    for row in marketplace[if skills { "skills" } else { "plugins" }]
                        .as_array()
                        .into_iter()
                        .flatten()
                    {
                        let name = row["name"].as_str().unwrap_or_else(|| field(row, "id"));
                        if name.is_empty() || skills && row["enabled"] != true {
                            continue;
                        }
                        let desc = row["shortDescription"]
                            .as_str()
                            .or(row["interface"]["shortDescription"].as_str())
                            .unwrap_or_else(|| field(row, "description"));
                        self.extensions.push(Extension {
                            name: name.into(),
                            note: text(desc, 420),
                            enabled: row["enabled"] == true,
                            installed: row["installed"] == true,
                        });
                    }
                }
            }
            Job::Rename(id, title) => {
                if let Some(row) = self.rows.iter_mut().find(|r| r.target.id == id) {
                    row.title = title;
                }
                self.modal = Modal::Closed;
                self.toast("已重命名。");
            }
            Job::Archive(id, archived) => {
                self.loaded.remove(&id);
                if archived {
                    self.rows.retain(|t| t.target.id != id);
                    self.preferences.pinned.retain(|x| x != &id);
                    self.save();
                    if self.selected.id == id {
                        self.select(Target::default(), true);
                    }
                } else if let Some(row) = self.hits.iter().find(|r| r.target.id == id).cloned() {
                    self.upsert(row.clone());
                    self.select(row.target, true);
                }
                self.modal = Modal::Closed;
                self.refresh();
            }
            Job::ConfigForSend => match protocol::policy("", &value["config"]) {
                Ok(p) => self.open_for_send(p, false),
                Err(e) => self.failed(Job::ConfigForSend, e.into()),
            },
            Job::Unsubscribed(policy) => {
                if let Some(d) = &self.inflight {
                    self.loaded.remove(&d.target.id);
                }
                self.open_for_send(policy, true);
            }
            Job::Opened(policy) => {
                let Some(thread) = Topic::from(&value["thread"]) else {
                    self.failed(Job::Opened(policy), "引擎未返回可继续的主会话。".into());
                    return;
                };
                let id = thread.target.id.clone();
                if !self
                    .inflight
                    .as_ref()
                    .is_some_and(|d| d.target.id.is_empty() || d.target.id == id)
                {
                    self.failed(Job::Opened(policy), "引擎返回的会话不匹配。".into());
                    return;
                }
                if let Err(message) = protocol::verify_policy(&value, &policy) {
                    self.rpc("thread/unsubscribe", json!({"threadId":id}), Job::Stopping);
                    self.failed(Job::Opened(policy), message.into());
                    return;
                }
                self.loaded.insert(id.clone(), policy);
                if let Some(d) = self.inflight.as_mut() {
                    d.target = thread.target.clone();
                    if self.selected.key() == d.origin {
                        self.selected = d.target.clone();
                        d.origin = self.selected.key();
                        if self.navigation.get(self.index) != Some(&self.selected) {
                            self.navigation.truncate(self.index + 1);
                            self.navigation.push(self.selected.clone());
                            self.index = self.navigation.len() - 1;
                        }
                    }
                }
                self.upsert(thread);
                self.send_turn(id);
            }
            Job::Sending => {
                if let Some(start) = self.timeline.in_transit.take() {
                    self.timeline.mark(
                        codex_studio_runtime::performance::Mark::Accepted,
                        start.elapsed(),
                    );
                }
                if let Some(d) = self.inflight.as_ref()
                    && value["turn"]["status"] == "inProgress"
                {
                    self.active
                        .insert(d.target.id.clone(), field(&value["turn"], "id").to_owned());
                }
                self.finished_send();
            }
            Job::Steering => {
                self.finished_send();
                self.toast("已补充到这轮任务。");
            }
            Job::Stopping => (),
            Job::Voice(id, index) => self.got_voice(id, index, value),
        }
    }

    fn message(&mut self, mut m: V) {
        if !m["id"].is_null() {
            if m["method"].is_string() {
                let method = field(&m, "method");
                if method == "item/tool/call"
                    && m["params"]["tool"] == "live_compact_context"
                    && m["params"]["namespace"].is_null()
                {
                    self.archive_request(m);
                    return;
                }
                if matches!(
                    method,
                    "item/commandExecution/requestApproval"
                        | "item/fileChange/requestApproval"
                        | "item/permissions/requestApproval"
                        | "item/tool/requestUserInput"
                        | "mcpServer/elicitation/request"
                ) {
                    self.cancel_voice();
                    self.approvals.push_back(Request {
                        msg: m,
                        answers: HashMap::new(),
                    });
                } else {
                    let response = if matches!(method, "execCommandApproval" | "applyPatchApproval")
                    {
                        json!({"id":m["id"],"result":{"decision":"denied"}})
                    } else {
                        json!({"id":m["id"],"error":{"code":-32601,"message":"此操作需要在原版界面中处理。"}})
                    };
                    let _ = self.engine.write(response);
                }
            } else if let Some(seq) = m["id"].as_u64()
                && let Some(task) = self.pending.remove(&seq)
            {
                if !m["error"].is_null() {
                    let msg = safe_message(field(&m["error"], "message"));
                    self.failed(task.job, msg);
                } else {
                    self.finished(task.job, m["result"].take());
                }
            }
            return;
        }
        let method = field(&m, "method");
        let p = &m["params"];
        let id = field(p, "threadId");
        match method {
            "account/updated" => {
                self.cloud_generation = self.cloud_generation.wrapping_add(1);
                self.last_allowance = None;
                self.cancel_voice();
                self.profile = Profile::default();
                self.account = V::Null;
                self.providers = V::Null;
                self.reload_profile();
                self.rpc("config/read", json!({}), Job::Config);
            }
            "account/rateLimits/updated" => {
                self.last_allowance = Some(Instant::now());
                self.receive_limits(p)
            }
            "serverRequest/resolved" => self.approvals.retain(|q| q.msg["id"] != p["requestId"]),
            "thread/closed" => {
                self.loaded.remove(id);
                self.timeline.pulse.remove(id);
            }
            "thread/started" => {
                if let Some(t) = Topic::from(&p["thread"]) {
                    self.upsert(t);
                }
            }
            "thread/name/updated" => {
                if let Some(t) = self.rows.iter_mut().find(|t| t.target.id == id) {
                    if let Some(name) = p["threadName"].as_str().or(p["name"].as_str()) {
                        t.title = text(name, 180);
                    }
                }
            }
            "turn/started" if !id.is_empty() && self.submitted.contains(id) => {
                self.active
                    .insert(id.into(), field(&p["turn"], "id").into());
                if id == self.selected.id {
                    self.plan.clear();
                }
            }
            "turn/completed" => {
                if self
                    .active
                    .get(id)
                    .is_some_and(|t| t == field(&p["turn"], "id"))
                {
                    self.active.remove(id);
                    self.submitted.remove(id);
                }
                if id == self.selected.id {
                    self.plan.clear();
                    if !p["turn"]["error"].is_null() {
                        self.error = safe_message(field(&p["turn"]["error"], "message"));
                    }
                    if p["turn"]["status"] == "interrupted" {
                        self.toast("已停止。");
                    }
                    if self.vcs_open {
                        self.git();
                    }
                }
                self.refresh_at = Some(Instant::now() + Duration::from_secs(2));
                self.ctx.request_repaint_after(Duration::from_millis(2050));
            }
            _ if id.is_empty() || id != self.selected.id => (),
            "turn/plan/updated" => {
                self.plan = p["plan"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|r| r["status"] == "inProgress")
                    .map(|r| text(field(r, "step"), 180))
                    .unwrap_or_default();
            }
            "thread/tokenUsage/updated" => {
                let info = &p["tokenUsage"];
                if let Some(count) = info["last"]["totalTokens"].as_f64() {
                    self.token_usage =
                        if let Some(w) = info["modelContextWindow"].as_f64().filter(|n| *n > 0.) {
                            format!("{:.0}% 上下文", 100. * count / w)
                        } else {
                            format!("{count:.0} Token")
                        };
                }
            }
            "item/started" | "item/completed" => {
                if field(&p["item"], "type") == "agentMessage"
                    && !field(&p["item"], "text").is_empty()
                {
                    self.timeline.first_text(id);
                }
                if let Some(it) = Message::from(&p["item"], method == "item/started") {
                    self.merge(it);
                }
            }
            "item/agentMessage/delta" | "item/plan/delta" | "item/commandExecution/outputDelta" => {
                let key = field(p, "itemId");
                let delta = field(p, "delta");
                if method == "item/agentMessage/delta" && !delta.is_empty() {
                    self.timeline.first_text(id)
                }
                let cmd = method.ends_with("outputDelta");
                if let Some(it) = self.messages.iter_mut().rev().find(|r| r.id == key) {
                    it.formatted.take();
                    it.height.set((0., 0.));
                    it.text.push_str(delta);
                    if cmd && it.text.len() > 24000 {
                        it.text = tail(&it.text, 16000);
                    }
                } else if !cmd {
                    self.messages.push(Message {
                        id: key.into(),
                        text: delta.to_owned(),
                        kind: if method.contains("/plan/") {
                            "plan"
                        } else {
                            "agentMessage"
                        }
                        .into(),
                        pending: true,
                        ..Default::default()
                    });
                }
            }
            "error" if p["willRetry"] != true => {
                self.error = safe_message(field(&p["error"], "message"))
            }
            _ => (),
        }
    }
    fn archive_request(&mut self, q: V) {
        let id = field(&q["params"], "threadId");
        if !valid(id) || !self.submitted.contains(id) {
            let _=self.engine.write(json!({"id":q["id"],"result":{"success":false,"contentItems":[{"type":"inputText","text":"该会话未由当前窗口发起归档操作。"}]}}));
            return;
        }
        let paths = self.paths.clone();
        let out = self.sender.clone();
        let tid = id.to_owned();
        std::thread::spawn(move || {
            let result = crate::jobs::archive(&paths, &tid, &q["params"]["arguments"]);
            let success = result.as_ref().is_ok_and(|v| v["success"] == true);
            let text = result
                .ok()
                .and_then(|x| x["archive"].as_str().map(str::to_owned))
                .unwrap_or_else(|| "本机归档未能完成，已保留旧记录。".into());
            out.fire(Event::Archive(json!({"id":q["id"],"result":{"success":success,"contentItems":[{"type":"inputText","text":text}]}})));
        });
    }
    pub fn git(&mut self) {
        let cwd = self.selected.cwd.clone();
        if !folder_ok(&cwd) {
            self.vcs = "请选择有效的项目文件夹。".into();
            return;
        }
        self.vcs = "读取 Git 变更…".into();
        let out = self.sender.clone();
        std::thread::spawn(move || {
            let data = crate::jobs::git(&cwd);
            out.fire(Event::Git(cwd, data));
        });
    }
    pub fn launch(&mut self, which: &str) {
        if self
            .last_launch
            .is_some_and(|t| t.elapsed().as_millis() < 1400)
        {
            return;
        }
        self.last_launch = Some(Instant::now());
        if matches!(which, "--dot" | "--dot-web") {
            if !self.cloud() {
                self.toast("当前供应商不支持 dot。");
                return;
            }
            self.cloud_action(if which == "--dot" {
                "--dot"
            } else {
                "--dot-web"
            });
            return;
        }
        let id = if which == "--official" {
            Some(self.selected.id.as_str())
        } else {
            None
        };
        match self.paths.launch(which, id) {
            Ok(()) => self.toast("已请求打开应用。"),
            Err(e) => self.toast(e),
        }
    }
    pub fn show_settings(&mut self) {
        self.modal = Modal::Settings;
        if self.update_text.is_empty()
            && protocol::simple_file(&self.paths.app.join("StudioRuntime.exe"))
        {
            self.update_gui("info");
        }
    }
    pub fn update_gui(&mut self, kind: &'static str) {
        if self.busy_update {
            return;
        }
        self.busy_update = true;
        self.update_text = "正在核对原版界面…".into();
        let out = self.sender.clone();
        let paths = self.paths.clone();
        std::thread::spawn(move || {
            out.fire(Event::Version(crate::jobs::update(&paths, kind)));
        });
    }
    pub fn pump(&mut self) {
        let clock = Instant::now();
        let mut changed = false;
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Offline(reason) => {
                    self.online = false;
                    self.pending.clear();
                    self.approvals.clear();
                    self.active.clear();
                    self.timeline.invalidate();
                    self.timeline.pulse.clear();
                    self.loaded.clear();
                    self.inflight = None;
                    self.submitted.clear();
                    self.loading = false;
                    self.searching = false;
                    self.cancel_voice();
                    self.error = reason.into();
                }
                Event::Board(pulse) => self.timeline.pulse(pulse),
                Event::Pipe(data) => self.message(data),
                Event::Archive(result) => {
                    let _ = self.engine.write(result);
                }
                Event::Voice(id, data) => self.voice_event(id, data),
                Event::Git(cwd, display) => {
                    if self.selected.cwd == cwd {
                        self.vcs = display;
                    }
                }
                Event::Version(info) => {
                    self.update_text = info;
                    self.busy_update = false;
                }
            }
            changed = true;
            if clock.elapsed() > Duration::from_millis(7) {
                if self.timeline.native {
                    crate::native_wake();
                }
                self.ctx.request_repaint();
                break;
            }
        }
        self.timeline.dirty |= changed;
        self.idle_cleanup(clock);
        if changed && self.scroll {
            self.ctx.request_repaint();
        }
        let now = Instant::now();
        if self.toast.as_ref().is_some_and(|t| now >= t.1) {
            self.timeline.dirty = true;
            self.toast = None;
        }
        if self.need_save.is_some_and(|t| now >= t) {
            self.preferences.save(&self.paths);
            self.need_save = None;
        }
        if self.refresh_at.is_some_and(|t| now >= t) && self.online {
            self.refresh_at = None;
            self.list(false);
            self.limits(false);
        }
        let expired = self
            .pending
            .iter()
            .filter(|(_, t)| t.at.elapsed() > Duration::from_secs(45))
            .map(|(k, _)| *k)
            .collect::<Vec<_>>();
        for key in expired {
            if let Some(t) = self.pending.remove(&key) {
                self.timeline.dirty = true;
                self.failed(t.job, "本机请求超时，请核对会话状态再重试。".into());
            }
        }
    }
}
pub fn safe_message(msg: &str) -> String {
    let lower = msg.to_ascii_lowercase();
    if [
        "sk-",
        "bearer ",
        "token",
        "password",
        "authorization",
        "github_pat_",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        return "引擎返回了包含私有信息的错误，详细内容已隐藏。".into();
    }
    if msg.is_empty() {
        "请求未完成，请检查当前模型和设置。".into()
    } else if msg
        .chars()
        .next()
        .is_some_and(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
    {
        text(msg, 340)
    } else {
        format!("引擎返回错误，{}", text(msg, 340))
    }
}
impl Drop for Studio {
    fn drop(&mut self) {
        self.cancel_voice();
        if self.need_save.is_some() {
            self.preferences.save(&self.paths);
        }
        self.engine.stop();
    }
}

#[cfg(test)]
mod cloud_tests {
    use super::*;

    #[test]
    fn dot_web_requires_a_fresh_subscription_route() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = crate::tests::mock(ctx.clone(), dir.path());
        let providers = json!({"defaultProviderId":"openai","data":[{"id":"openai","settings":{"type":"openai"}}]});
        let action = |generation: u64, config: V| {
            Box::new(CloudRequest {
                kind: "--dot-web",
                generation,
                config,
            })
        };
        let mut check = |stage: u8, generation: u64, config: V, result: V| {
            let output = ctx.run(egui::RawInput::default(), |_| {
                app.finish_cloud(action(generation, config.clone()), stage, result.clone())
            });
            output.platform_output.commands.iter().any(|cmd|matches!(cmd,egui::OutputCommand::OpenUrl(url) if url.url=="https://chatgpt.com/dots"))
        };
        // 不启动浏览器；只验证发给后端绘制层的动作。
        assert!(!check(2, 9, json!({}), providers.clone()));
        assert!(check(2, 0, json!({}), providers.clone()));
        assert!(!check(2, 0, json!({"model_provider":"other"}), providers));
        assert!(!app.cloud());
        app.profile.cloud = true;
        app.finish_cloud(action(0, V::Null), 0, json!({"account":{"type":"apiKey"}}));
        assert!(!app.cloud());
    }
}
