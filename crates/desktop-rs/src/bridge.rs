//! Direct2D 窗口的真实业务适配。渲染层只接触当前选中的可见数据和应用内部操作。
use crate::{
    app::{self, Job, Modal, Studio, Target, Topic},
    jobs,
    native::api::{
        self as ui, Action, Backend, Button, Choice, Data, Prompt, Question, Row, Sheet, Wake,
    },
    protocol::{self, Paths},
    timeline::Mode,
    view,
};
use codex_studio_runtime::{App, V, flag, json, operations, performance::Mark, settings, string};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};
mod controls;
mod files;
mod pages;
#[cfg(test)]
mod tests;

enum Dialog {
    FullAccess,
    Close,
    Archive(String, bool),
    Rename(String),
    Number(String),
    Switch(String, V),
    Operation(&'static str, V),
    ConfirmVersion(&'static str),
    SwarmOptions,
    Workspace,
    Configured,
}
struct Confirmation {
    id: String,
    dialog: Dialog,
    view: Prompt,
}
enum ResultEvent {
    Files(String, Vec<PathBuf>),
    Folder(PathBuf),
    Image(String, Result<PathBuf, String>),
    Done(String),
    Error(String),
    Page {
        generation: u64,
        name: String,
        result: Result<V, String>,
    },
    Preferences(Result<V, String>),
}
pub(crate) struct Host {
    core: Studio,
    install: App,
    startup: Instant,
    config: V,
    page: String,
    dynamic: V,
    generation: u64,
    confirm: Option<Confirmation>,
    pending_setting: bool,
    native_tx: mpsc::Sender<ResultEvent>,
    native_rx: mpsc::Receiver<ResultEvent>,
    dirty: bool,
    seen_ready: bool,
    next_report: Instant,
    search: Option<(Instant, bool)>,
    theme_changed: bool,
    stats_filter: String,
    stats_view: String,
    cpu_chart: bool,
}

fn tag_topic(t: &Topic, s: &Studio) -> ui::Thread {
    let id = &t.target.id;
    ui::Thread {
        id: id.clone(),
        title: t.title.clone(),
        project: t.target.project.clone(),
        pinned: s.preferences.pinned.contains(id),
        busy: s.active.contains_key(id) || s.submitted.contains(id),
        unread: false,
    }
}

fn identity(v: &V) -> String {
    format!("server:{}", v["id"])
}
fn first_choice(v: &str, f: &str) -> String {
    if v.is_empty() { f } else { v }.to_owned()
}

impl Host {
    pub fn new(paths: Paths, initial: Option<String>, startup: Instant) -> Result<Self, String> {
        let install = App::at(paths.root.clone())?;
        let settings = install.config()?;
        let mut core = Studio::new(eframe::egui::Context::default(), paths, initial);
        core.timeline.enable(install.clone(), &settings);
        #[cfg(not(test))]
        codex_studio_runtime::mcp::start_desktop_clock(install.clone());
        let (native_tx, native_rx) = mpsc::channel();
        Ok(Self {
            core,
            install,
            startup,
            config: settings,
            page: String::new(),
            dynamic: V::Null,
            generation: 0,
            confirm: None,
            pending_setting: false,
            native_tx,
            native_rx,
            dirty: true,
            seen_ready: false,
            next_report: Instant::now(),
            search: None,
            theme_changed: true,
            stats_filter: "today".into(),
            cpu_chart: false,
            stats_view: "overview".into(),
        })
    }
    fn background(&self, f: impl FnOnce() -> ResultEvent + Send + 'static) {
        let tx = self.native_tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f());
            crate::native_wake()
        });
    }
    fn go(&mut self, page: &str) {
        self.page = page.to_owned();
        self.dynamic = V::Null;
        self.next_report = Instant::now() + Duration::from_secs(3);
        self.generation = self.generation.wrapping_add(1);
        self.dirty = true;
    }
    fn select(&mut self, id: &str) {
        if !protocol::valid(id) {
            return;
        }
        if let Some(topic) = self
            .core
            .rows
            .iter()
            .chain(&self.core.hits)
            .find(|t| t.target.id == id)
            .cloned()
        {
            if !self.core.rows.iter().any(|t| t.target.id == id) {
                self.core.rows.push(topic.clone());
            }
            self.core.select(topic.target, true);
        } else {
            self.core.rpc(
                "thread/read",
                json!({"threadId":id,"includeTurns":false}),
                Job::Resolve(id.to_string()),
            );
        }
        self.go("");
    }
    fn question(
        &mut self,
        dialog: Dialog,
        title: &str,
        detail: &str,
        accept: &str,
        questions: Vec<Question>,
    ) {
        let id = uuid::Uuid::new_v4().to_string();
        self.confirm = Some(Confirmation {
            dialog,
            id: id.clone(),
            view: Prompt {
                id,
                title: title.into(),
                detail: detail.into(),
                accept: accept.into(),
                decline: "取消".into(),
                questions,
            },
        });
        self.dirty = true;
    }
    fn sync(&mut self, d: &mut Data) {
        let s = &self.core;
        d.online = s.online;
        d.busy = s.working() || s.inflight.is_some() || s.submitted.contains(&s.selected.id);
        d.can_back = s.index > 0;
        d.can_forward = s.index + 1 < s.navigation.len();
        d.can_older = !s.history_cursor.is_empty() && !s.loading;
        d.can_more = !s.list_cursor.is_empty();
        d.loading = s.loading;
        d.listening = s.voice.active();
        d.light = s.timeline.mode == Mode::Light;
        d.cloud = s.cloud();
        d.profile = if s.profile.name.is_empty() {
            first_choice(
                &s.profile.provider,
                if s.online {
                    "本机账户"
                } else {
                    "正在连接"
                },
            )
        } else {
            s.profile.name.clone()
        };
        d.plan = s.profile.plan.clone();
        d.quota = if d.cloud {
            s.profile
                .quota
                .iter()
                .map(|v| v.remain as f32)
                .reduce(f32::min)
        } else {
            None
        };
        d.active_id.clone_from(&s.selected.id);
        d.project.clone_from(&s.selected.project);
        d.cwd.clone_from(&s.selected.cwd);
        d.branch = s.current().map(|t| t.branch.clone()).unwrap_or_default();
        d.title = s.current().map(|t| t.title.clone()).unwrap_or_default();
        d.threads = s.rows.iter().map(|t| tag_topic(t, s)).collect();
        d.threads.sort_by_key(|t| {
            s.preferences
                .pinned
                .iter()
                .position(|id| *id == t.id)
                .unwrap_or(usize::MAX)
        });
        d.projects = s
            .projects
            .iter()
            .map(|p| Choice::new(&p.id, &p.name))
            .collect();
        d.files = s
            .draft
            .files
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        if d.draft != s.draft.text {
            d.draft.clone_from(&s.draft.text);
        }
        d.models = s
            .models
            .iter()
            .map(|m| Choice::new(&m.slug, &m.label))
            .collect();
        d.model.clone_from(&s.options.model);
        d.effort.clone_from(&s.options.effort);
        d.speed.clone_from(&s.options.speed);
        d.access.clone_from(&s.options.access);
        d.efforts.clear();
        d.speeds.clear();
        if let Some(model) = s.current_model() {
            d.efforts = model
                .efforts
                .iter()
                .map(|e| Choice::new(e, view::effort_name(e)))
                .collect();
            d.speeds = model
                .speeds
                .iter()
                .map(|v| Choice::new(v, view::speed_name(v)))
                .collect();
        }
        {
            d.permissions = [
                "workspace-write",
                "auto-review",
                "danger-full-access",
                "",
                "read-only",
            ]
            .into_iter()
            .map(|k| {
                Choice::new(
                    k,
                    if k.is_empty() && s.custom_full {
                        "自定义 · 完全访问"
                    } else {
                        view::access_name(k)
                    },
                )
            })
            .collect()
        }
        d.error.clone_from(&s.error);
        d.toast = if s.voice.active() {
            s.voice.label.clone()
        } else {
            s.toast.as_ref().map(|v| v.0.clone()).unwrap_or_default()
        };
        if self.theme_changed {
            d.theme = first_choice(&s.preferences.theme, "system");
            d.folded = s.preferences.folded;
            d.rail_width = if (s.preferences.width - 282.).abs() < 0.01 {
                260.
            } else {
                s.preferences.width
            };
            self.theme_changed = false;
        }
        d.searching = s.searching;
        d.search_results = s.hits.iter().map(|t| tag_topic(t, s)).collect();
        // 只克隆发生变化的消息。逐字流式输出期间复用其余行和已布局的内容。
        d.messages.truncate(s.messages.len());
        for (i, msg) in s.messages.iter().enumerate() {
            let id = if msg.id.is_empty() {
                format!("row:{i}")
            } else {
                msg.id.clone()
            };
            let old = d.messages.get(i);
            if old.is_some_and(|v| {
                v.id == id
                    && v.kind == msg.kind
                    && v.pending == msg.pending
                    && v.title == msg.title
                    && v.text == msg.text
                    && v.expandable == msg.detail.is_some()
            }) {
                continue;
            }
            let value = ui::Message {
                id: id.clone(),
                kind: msg.kind.clone(),
                title: msg.title.clone(),
                text: msg.text.clone(),
                pending: msg.pending,
                expandable: msg.detail.is_some(),
                images: files::trusted_images(msg, &s.paths),
            };
            if i < d.messages.len() {
                d.messages[i] = value
            } else {
                d.messages.push(value)
            }
        }
        d.scroll_end |= self.core.scroll;
        self.core.scroll = false;
        d.sheet = self.sheet();
        d.prompt = self
            .server_prompt()
            .or_else(|| self.confirm.as_ref().map(|q| q.view.clone()));
    }
    fn process(&mut self, v: ResultEvent) {
        match v {
            ResultEvent::Files(owner, list) => self.attach_to_origin(owner, list),
            ResultEvent::Folder(path) => self.core.add_project(path),
            ResultEvent::Image(owner, Ok(path)) => self.attach_to_origin(owner, vec![path]),
            ResultEvent::Image(_, Err(e)) | ResultEvent::Error(e) => self.core.toast(e),
            ResultEvent::Done(msg) => {
                if !msg.is_empty() {
                    self.core.toast(msg)
                }
            }
            ResultEvent::Preferences(changed) => {
                self.pending_setting = false;
                match changed {
                    Ok(config) => {
                        self.core.timeline.configure(&config);
                        self.config = config;
                        self.core.toast("设置已保存。")
                    }
                    Err(e) => self.core.toast(e),
                }
            }
            ResultEvent::Page {
                generation,
                name,
                result,
            } => {
                if self.generation == generation && name == self.page {
                    self.dynamic = result.unwrap_or_else(|e| json!({"problem":e}));
                }
            }
        }
        self.dirty = true;
    }
}
impl Backend for Host {
    fn bind(&mut self, wake: Wake) {
        if let Some(rec) = &self.core.timeline.recorder {
            rec.set_primary_window(wake.0.clone())
        }
        let _ = crate::UI_WAKE.set(wake);
    }
    fn poll(&mut self, data: &mut Data) -> bool {
        let s = &mut self.core;
        s.pump();
        s.voice_tick();
        if s.online && !self.seen_ready {
            s.timeline.mark(Mark::Connected, self.startup.elapsed());
            self.seen_ready = true;
        }
        if !s.online {
            self.seen_ready = false;
        }
        if let Some((at, archived)) = self.search
            && Instant::now() >= at
            && !s.searching
        {
            self.search = None;
            s.search(archived);
            self.dirty = true
        }
        while let Ok(v) = self.native_rx.try_recv() {
            self.process(v)
        }
        if self.page == "performance" && Instant::now() >= self.next_report {
            self.next_report = Instant::now() + Duration::from_secs(4);
            if let Some(ctx) = &self.core.timeline.recorder {
                ctx.refresh()
            }
            self.dirty = true;
        }
        if self.dirty || self.core.timeline.dirty {
            self.dirty = false;
            self.core.timeline.dirty = false;
            self.sync(data);
            return true;
        }
        false
    }
    fn action(&mut self, action: Action, d: &mut Data) {
        match action {
            Action::FirstPaint => {
                self.core.timeline.mark(Mark::Frame, self.startup.elapsed());
                return;
            }
            Action::Edited => {
                self.core.draft.text.clone_from(&d.draft);
                return;
            }
            Action::New => {
                self.go("");
                self.core.select(Target::default(), true);
            }
            Action::Back => {
                self.go("");
                self.core.navigate(-1)
            }
            Action::Forward => {
                self.go("");
                self.core.navigate(1)
            }
            Action::More => self.core.list(true),
            Action::Older => self.core.load_history(true),
            Action::Expand(id) => self.core.expand_history(&id),
            Action::Select(id) => self.select(&id),
            Action::Project(id) => self.open_project(&id),
            Action::Pin(id) => self.pin(&id),
            Action::Archive(id) => self.confirm_archive(id, true),
            Action::Search(q) => {
                self.core.query = q;
                self.core.modal = Modal::Search(false);
                self.search = Some((Instant::now(), false));
                self.core.hits.clear();
            }
            Action::Model(id) => {
                if self.core.models.iter().any(|m| m.slug == id) {
                    self.core.options.model = id;
                    self.core.remember_model()
                }
            }
            Action::Effort(id) => {
                if self
                    .core
                    .current_model()
                    .is_some_and(|m| m.efforts.contains(&id))
                {
                    self.core.options.effort = id;
                    self.core.remember_model()
                }
            }
            Action::Speed(id) => {
                if self
                    .core
                    .current_model()
                    .is_some_and(|m| m.speeds.contains(&id))
                {
                    self.core.options.speed = id;
                    self.core.remember_model()
                }
            }
            Action::Access(value) => self.access(value),
            Action::Submit => {
                if !self.core.loading && self.core.inflight.is_none() && !self.core.voice.active() {
                    self.core.draft.text.clone_from(&d.draft);
                    if !self.core.draft.files.is_empty() || !self.core.draft.text.trim().is_empty()
                    {
                        self.core.submit();
                    }
                } else if self.core.loading {
                    self.core.toast("正在载入历史，草稿已保留。")
                }
            }
            Action::Stop => self.core.stop(),
            Action::Voice => self.core.toggle_voice(),
            Action::CancelVoice => self.core.cancel_voice(),
            Action::AddFiles => self.pick(false),
            Action::ChooseFolder => self.pick(true),
            Action::PasteImage => self.paste_image(),
            Action::OpenImage(path) => self.open_image(d, path),
            Action::DropFiles(paths) => self.core.attachments(paths),
            Action::RemoveFile(n) => {
                if n < self.core.draft.files.len() {
                    self.core.draft.files.remove(n);
                }
            }
            Action::Theme(theme) => {
                if matches!(theme.as_str(), "system" | "light" | "dark") {
                    self.core.preferences.theme = theme;
                    self.theme_changed = true;
                    self.core.save();
                }
            }
            Action::Rail { folded, width } => {
                self.core.preferences.folded = folded;
                self.core.preferences.width = width.clamp(180., 500.);
                self.core.save();
                return;
            }
            Action::Official => self.core.launch("--official"),
            Action::Dot => self.core.launch("--dot"),
            Action::Skydive => self.core.launch("--skydive"),
            Action::Git => {
                self.go("git");
                self.core.git()
            }
            Action::Settings => {
                self.go("settings");
                self.core.show_settings();
            }
            Action::Skills | Action::Plugins => {
                let skills = matches!(action, Action::Skills);
                self.go(if skills { "skills" } else { "plugins" });
                self.core.open_panel(skills)
            }
            Action::Quota => {
                self.go("quota");
                self.core.limits(true);
            }
            Action::Swarm => self.go("swarm"),
            Action::Performance => {
                self.go("performance");
                if let Some(w) = &self.core.timeline.recorder {
                    w.refresh()
                }
            }
            Action::Update => self.core.launch("--studio-maintenance"),
            Action::Command(name) => self.command(&name, d),
            Action::CloseSheet => {
                self.go("");
                self.core.modal = Modal::Closed;
                self.search = None
            }
            Action::Respond {
                id,
                accepted,
                answers,
            } => self.answer_ui(&id, accepted, answers, d),
            Action::Close => self.request_close(d),
        }
        self.dirty = true;
    }
}
