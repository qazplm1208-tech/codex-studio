//! Rust 窗口的历史投影。只读保存过的轮次，打开会话不创建运行实例。
//! 新旧引擎都保留原始游标和记录；异步应答必须属于本次选择。
use crate::app::{Job, Message, Studio};
use codex_studio_runtime::{
    App, V,
    performance::{Mark, Recorder},
    string,
};
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

#[derive(Debug, Clone)]
pub enum Detail {
    Output { turn: String, item: String },
    Older { turn: String, cursor: String },
}
#[derive(Debug)]
pub enum Kind {
    Heads { full: bool },
    Items { slot: usize, turn: String },
    Expand { anchor: String, detail: Detail },
}
#[derive(Debug)]
pub struct Query {
    epoch: u64,
    kind: Kind,
}
#[derive(Default)]
struct Batch {
    groups: Vec<Option<Vec<Message>>>,
    errors: Vec<bool>,
    cursor: String,
    remaining: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    Full,
    Light,
    #[default]
    Balanced,
}
impl Mode {
    pub fn parse(s: &str) -> Self {
        match s {
            "light" => Self::Light,
            "full" => Self::Full,
            _ => Self::Balanced,
        }
    }
    fn turns(self, older: bool) -> u32 {
        match (self, older) {
            (Self::Full, _) => 10,
            (Self::Light, false) => 2,
            (Self::Light, true) => 4,
            (_, false) => 4,
            (_, true) => 8,
        }
    }
    fn items(self) -> u32 {
        if self == Self::Light { 24 } else { 64 }
    }
}
pub struct Timeline {
    epoch: u64,
    batch: Batch,
    started: Option<Instant>,
    pub more: bool,
    pub lazy: bool,
    pub native: bool,
    pub mode: Mode,
    pub recycle: bool,
    expanding: HashSet<String>,
    pub recorder: Option<Recorder>,
    pub dirty: bool,
    idle: HashMap<String, Instant>,
    pub pulse: HashMap<String, V>,
    pub sent: Option<Instant>,
    pub in_transit: Option<Instant>,
    pub accepted: Option<String>,
    pub current_latency: Option<Duration>,
    pub text_first: bool,
}
impl Default for Timeline {
    fn default() -> Self {
        Self {
            epoch: 0,
            batch: Batch::default(),
            started: None,
            more: false,
            lazy: true,
            native: false,
            mode: Mode::Balanced,
            recycle: true,
            expanding: HashSet::new(),
            recorder: None,
            dirty: true,
            idle: HashMap::new(),
            pulse: HashMap::new(),
            sent: None,
            in_transit: None,
            accepted: None,
            current_latency: None,
            text_first: false,
        }
    }
}
impl Timeline {
    pub fn enable(&mut self, ctx: App, values: &V) {
        self.native = true;
        self.configure(values);
        self.recorder = Some(Recorder::start(ctx, values["performanceHistory"] == true));
    }
    pub fn configure(&mut self, values: &V) {
        self.lazy = values["lazyHistory"] != false;
        self.mode = Mode::parse(string(&values["performanceMode"]));
        self.recycle = values["recycleTools"] != false;
        if let Some(w) = &self.recorder {
            w.refresh()
        }
        self.dirty = true;
    }
    pub fn invalidate(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.batch = Batch::default();
        self.started = None;
        self.expanding.clear();
        self.dirty = true;
    }
    fn job(&self, kind: Kind) -> Job {
        Job::Timeline(Query {
            epoch: self.epoch,
            kind,
        })
    }
    pub fn mark(&self, what: Mark, d: Duration) {
        if let Some(w) = &self.recorder {
            w.mark(what, d)
        }
    }
    pub fn sent(&mut self) {
        self.sent = Some(Instant::now());
        self.in_transit = None;
        self.accepted = None;
        self.text_first = false;
        if let Some(w) = &self.recorder {
            w.restart_timer()
        }
    }
    pub fn first_text(&mut self, id: &str) {
        if !self.text_first
            && self.accepted.as_deref() == Some(id)
            && let Some(when) = self.sent
        {
            self.mark(Mark::FirstText, when.elapsed());
            self.text_first = true;
        }
    }
    pub fn pulse(&mut self, mut entry: V) {
        let key = string(&entry["thread"]).to_string();
        if !crate::protocol::valid(&key) || entry["version"] != 1 {
            return;
        }
        let Some(map) = entry.as_object_mut() else {
            return;
        };
        map.retain(|k, v| {
            matches!(
                k.as_str(),
                "claimed" | "revision" | "done" | "peers" | "blocked" | "requested"
            ) && v.is_u64()
                || k == "nested" && v.is_boolean()
        });
        if self.pulse.len() >= 64
            && !self.pulse.contains_key(&key)
            && let Some(k) = self.pulse.keys().next().cloned()
        {
            self.pulse.remove(&k);
        }
        self.pulse.insert(key, entry);
        self.dirty = true;
    }
}
fn rich_body(v: &V) -> String {
    match string(&v["type"]) {
        "commandExecution" => format!(
            "{}\n\n{}",
            string(&v["command"]),
            string(&v["aggregatedOutput"])
        ),
        "fileChange" => v["changes"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|e| format!("{}\n{}", string(&e["path"]), string(&e["diff"])))
            .collect::<Vec<_>>()
            .join("\n"),
        "mcpToolCall" | "dynamicToolCall" => {
            let result = if !v["result"].is_null() {
                &v["result"]
            } else if !v["contentItems"].is_null() {
                &v["contentItems"]
            } else {
                &v["error"]
            };
            if result.is_null() {
                String::new()
            } else {
                serde_json::to_string_pretty(result).unwrap_or_default()
            }
        }
        _ => String::new(),
    }
}
fn materialize(item: &V, turn: &str, deferred: bool, compact: bool) -> Option<Message> {
    let mut msg = Message::from(item, false)?;
    let pull = Detail::Output {
        turn: turn.to_owned(),
        item: msg.id.clone(),
    };
    if deferred && !msg.id.is_empty() {
        msg.detail = Some(pull);
        msg.text = if msg.kind == "commandExecution" {
            string(&item["command"]).to_owned()
        } else {
            "输出保留在历史记录中".into()
        };
    } else {
        let full = rich_body(item);
        if !full.is_empty() {
            msg.text = full;
        }
        if compact && !msg.id.is_empty() && msg.text.len() > 24 * 1024 {
            let end = msg.text.floor_char_boundary(8192);
            msg.text.truncate(end);
            msg.text.push_str("\n… 点击展开完整记录");
            msg.detail = Some(pull);
        }
    }
    Some(msg)
}
fn item_page(v: &V, turn: &str) -> Result<Vec<Message>, String> {
    let mut page = Vec::new();
    let data = v["data"].as_array().ok_or("没有收到轮次的内容页。")?;
    let cursor = string(&v["nextCursor"]);
    if !cursor.is_empty() {
        page.push(Message {
            id: format!("studio-page:{}", uuid::Uuid::new_v4()),
            kind: "historyPage".into(),
            title: "本轮还有更早的内容".into(),
            text: "点击加载本轮较早的消息和工具结果".into(),
            detail: Some(Detail::Older {
                turn: turn.into(),
                cursor: cursor.into(),
            }),
            ..Default::default()
        });
    }
    for row in data.iter().rev() {
        if row["turnId"] != turn || !row["item"].is_object() {
            return Err("历史项所属轮次不匹配。".into());
        }
        if let Some(item) = materialize(&row["item"], turn, row["outputDeferred"] == true, true) {
            page.push(item)
        }
    }
    Ok(page)
}
fn error_row() -> Message {
    Message {
        kind: "error".into(),
        text: "这一轮没有完成。".into(),
        ..Default::default()
    }
}
fn accept_new(existing: &[Message], new: &mut Vec<Message>) {
    let mut found: HashSet<String> = existing
        .iter()
        .filter(|m| !m.id.is_empty())
        .map(|m| m.id.clone())
        .collect();
    new.retain(|m| m.id.is_empty() || found.insert(m.id.clone()));
}
impl Studio {
    pub fn begin_page(&mut self, more: bool) {
        if self.loading
            || !self.online
            || self.selected.id.is_empty()
            || more && self.history_cursor.is_empty()
        {
            return;
        }
        self.loading = true;
        self.timeline.more = more;
        self.timeline.started = Some(Instant::now());
        self.ask_heads(!self.timeline.lazy);
    }
    fn ask_heads(&mut self, full: bool) {
        let cursor = if self.timeline.more {
            Some(self.history_cursor.as_str())
        } else {
            None
        };
        let p = json!({"threadId":self.selected.id,"cursor":cursor,"limit":self.timeline.mode.turns(self.timeline.more),"sortDirection":"desc","itemsView":if full{"full"}else{"notLoaded"}});
        let job = self.timeline.job(Kind::Heads { full });
        self.rpc("thread/turns/list", p, job);
    }
    fn ask_items(&mut self, turn: &str, cursor: Option<&str>, job: Job) {
        self.rpc("thread/items/list",json!({"threadId":self.selected.id,"turnId":turn,"limit":self.timeline.mode.items(),
            "cursor":cursor,"sortDirection":"desc","deferOutput":{"commandExecution":true,"mcpToolCall":true}}),job)
    }
    pub fn expand_history(&mut self, anchor: &str) {
        if !self.online || self.timeline.expanding.contains(anchor) {
            return;
        }
        let Some(detail) = self
            .messages
            .iter()
            .find(|m| m.id == anchor)
            .and_then(|m| m.detail.clone())
        else {
            return;
        };
        self.timeline.expanding.insert(anchor.into());
        let job = self.timeline.job(Kind::Expand {
            anchor: anchor.to_owned(),
            detail: detail.clone(),
        });
        match detail {
            Detail::Older { turn, cursor } => self.ask_items(&turn, Some(&cursor), job),
            Detail::Output { turn, item } => self.rpc(
                "thread/items/read",
                json!({"threadId":self.selected.id,"turnId":turn,"itemIds":[item]}),
                job,
            ),
        }
    }
    pub fn failed_page(&mut self, query: Query, why: String) {
        if query.epoch != self.timeline.epoch {
            return;
        }
        match query.kind {
            Kind::Expand { anchor, .. } => {
                self.timeline.expanding.remove(&anchor);
                self.toast(why);
            }
            Kind::Items { .. } | Kind::Heads { full: false } => {
                // 旧历史可能没有条目索引。失效整批异步响应，只退回一次同页完整接口。
                self.timeline.epoch = self.timeline.epoch.wrapping_add(1);
                self.timeline.batch = Batch::default();
                self.timeline.expanding.clear();
                self.ask_heads(true);
            }
            Kind::Heads { full: true } => {
                self.loading = false;
                self.error = why;
            }
        }
    }
    pub fn received_page(&mut self, query: Query, v: V) {
        if query.epoch != self.timeline.epoch {
            return;
        }
        let epoch = query.epoch;
        self.timeline.dirty = true;
        match query.kind {
            Kind::Heads { full } => {
                let Some(turns) = v["data"].as_array() else {
                    self.failed_page(query, "历史页返回格式错误。".into());
                    return;
                };
                let mut work = Vec::new();
                let mut batch = Batch {
                    cursor: string(&v["nextCursor"]).to_owned(),
                    ..Default::default()
                };
                for (slot, turn) in turns.iter().rev().enumerate() {
                    let tid = string(&turn["id"]);
                    batch.errors.push(!turn["error"].is_null());
                    if full {
                        let messages = turn["items"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|v| materialize(v, tid, false, false))
                            .collect();
                        batch.groups.push(Some(messages));
                    } else {
                        if tid.is_empty() {
                            self.failed_page(query, "历史轮次缺少标识。".into());
                            return;
                        }
                        work.push((slot, tid.to_owned()));
                        batch.groups.push(None);
                    }
                }
                batch.remaining = work.len();
                self.timeline.batch = batch;
                for (slot, turn) in work {
                    let job = self.timeline.job(Kind::Items {
                        slot,
                        turn: turn.clone(),
                    });
                    self.ask_items(&turn, None, job);
                }
            }
            Kind::Items { slot, turn } => match item_page(&v, &turn) {
                Ok(messages) => {
                    let b = &mut self.timeline.batch;
                    if slot >= b.groups.len() || b.groups[slot].is_some() {
                        return;
                    }
                    if let Some(rec) = &self.timeline.recorder {
                        for _ in messages.iter().filter(|m| m.detail.is_some()) {
                            rec.saved()
                        }
                    }
                    b.groups[slot] = Some(messages);
                    b.remaining = b.remaining.saturating_sub(1);
                }
                Err(e) => {
                    self.failed_page(
                        Query {
                            epoch,
                            kind: Kind::Items { slot, turn },
                        },
                        e,
                    );
                    return;
                }
            },
            Kind::Expand { anchor, detail } => {
                self.timeline.expanding.remove(&anchor);
                let Some(idx) = self.messages.iter().position(|m| m.id == anchor) else {
                    return;
                };
                match detail {
                    Detail::Older { turn, cursor } => {
                        if v["nextCursor"] == cursor {
                            self.toast("旧的翻页位置已失效，请重开会话。");
                            return;
                        }
                        match item_page(&v, &turn) {
                            Ok(mut list) => {
                                accept_new(&self.messages, &mut list);
                                self.messages.splice(idx..=idx, list);
                            }
                            Err(e) => self.toast(e),
                        }
                    }
                    Detail::Output { turn, item } => {
                        if let Some(row) = v["data"].as_array().and_then(|rows| {
                            rows.iter().find(|z| {
                                z["turnId"] == turn
                                    && z["item"]["id"] == item
                                    && z["outputDeferred"] != true
                            })
                        }) && let Some(message) = materialize(&row["item"], &turn, false, false)
                        {
                            self.messages[idx] = message;
                        } else {
                            self.toast("记录已发生变化，请重新打开会话后核对。");
                        }
                    }
                }
                return;
            }
        }
        if self.timeline.batch.remaining > 0 {
            return;
        }
        let page = std::mem::take(&mut self.timeline.batch);
        let mut messages = Vec::new();
        for (index, part) in page.groups.into_iter().enumerate() {
            messages.extend(part.unwrap_or_default());
            if page.errors[index] {
                messages.push(error_row())
            }
        }
        accept_new(&self.messages, &mut messages);
        if let Some(since) = self.timeline.started.take() {
            let elapsed = since.elapsed();
            self.timeline.current_latency = Some(elapsed);
            self.timeline.mark(Mark::History(messages.len()), elapsed);
        }
        messages.append(&mut self.messages);
        self.messages = messages;
        self.history_cursor = page.cursor;
        self.scroll |= !self.timeline.more;
        self.loading = false;
    }

    // 切走的会话先保留一个短暂的返回窗口。运行中、有提问、有未完成请求的会话永远不在此处回收。
    pub fn idle_cleanup(&mut self, clock: Instant) {
        if !self.timeline.native || !self.online {
            return;
        }
        let busy = !self.active.is_empty()
            || !self.submitted.is_empty()
            || self.inflight.is_some()
            || !self.approvals.is_empty()
            || self.voice.active()
            || self.loading
            || self.composing;
        if let Some(rec) = &self.timeline.recorder {
            rec.busy(busy)
        }
        if !self.timeline.recycle || !self.approvals.is_empty() || self.inflight.is_some() {
            self.timeline.idle.clear();
            return;
        }
        let delay = match self.timeline.mode {
            Mode::Light => 10,
            Mode::Balanced => 40,
            Mode::Full => 180,
        };
        self.timeline
            .idle
            .retain(|id, _| self.loaded.contains_key(id) && *id != self.selected.id);
        let mut ready = Vec::new();
        for id in self.loaded.keys() {
            if *id == self.selected.id
                || self.drafts.contains_key(id)
                || self.active.contains_key(id)
                || self.submitted.contains(id)
            {
                self.timeline.idle.remove(id);
                continue;
            }
            let last = *self.timeline.idle.entry(id.clone()).or_insert(clock);
            if clock.saturating_duration_since(last) >= Duration::from_secs(delay) {
                ready.push(id.clone())
            }
        }
        for id in ready {
            self.loaded.remove(&id);
            self.timeline.idle.remove(&id);
            self.rpc(
                "thread/unsubscribe",
                json!({"threadId":id}),
                Job::Retire(id),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Draft, Request, Target};
    fn chat(temp: &Path) -> Studio {
        let mut a = crate::tests::mock(eframe::egui::Context::default(), temp);
        a.timeline.native = true;
        a.online = true;
        a.selected = Target {
            id: "main".into(),
            ..Default::default()
        };
        a.messages.clear();
        a.active.clear();
        a.drafts.clear();
        a.approvals.clear();
        a.submitted.clear();
        a.inflight = None;
        a.loading = false;
        a.loaded.clear();
        a
    }
    use std::path::Path;
    fn output(id: &str, body: &str) -> V {
        json!({"type":"commandExecution","id":id,"command":"只读样例","aggregatedOutput":body,"exitCode":0})
    }
    #[test]
    fn preserving_deferred_items_and_page_anchors() {
        let data = json!({"data":[{"turnId":"r1","item":output("a",""),"outputDeferred":true},
            {"turnId":"r1","item":{"type":"agentMessage","id":"b","text":"先到的消息"}}],"nextCursor":"older"});
        let p = item_page(&data, "r1").unwrap();
        assert_eq!(p.len(), 3);
        assert!(matches!(&p[0].detail,Some(Detail::Older{cursor,..}) if cursor=="older"));
        assert_eq!(p[1].id, "b");
        assert!(matches!(&p[2].detail,Some(Detail::Output{item,..}) if item=="a"));
        assert!(item_page(&data, "wrong").is_err());
        assert_eq!(Mode::Light.turns(false), 2);
        assert!(Mode::Balanced.turns(true) > Mode::Balanced.turns(false));
    }
    #[test]
    fn reading_an_item_never_replaces_the_next_chat() {
        let dir = tempfile::tempdir().unwrap();
        let mut gui = chat(dir.path());
        let msg = materialize(&output("a", ""), "r1", true, true).unwrap();
        let job = || Query {
            epoch: 0,
            kind: Kind::Expand {
                anchor: "a".into(),
                detail: Detail::Output {
                    turn: "r1".into(),
                    item: "a".into(),
                },
            },
        };
        let full = "合成输出".repeat(15000);
        let data = json!({"data":[{"turnId":"r1","item":output("a",&full)}]});
        gui.messages.push(msg);
        gui.received_page(job(), data.clone());
        assert!(gui.messages[0].text.ends_with(&full));
        assert!(gui.messages[0].detail.is_none());
        gui.timeline.invalidate();
        gui.messages[0].text = "另一会话".into();
        gui.received_page(job(), data);
        assert_eq!(gui.messages[0].text, "另一会话");
    }
    #[test]
    fn pages_arrive_out_of_order_without_duplicate_live_items() {
        let dir = tempfile::tempdir().unwrap();
        let mut gui = chat(dir.path());
        gui.timeline.batch = Batch {
            groups: vec![None, None],
            cursor: "next".into(),
            remaining: 2,
            errors: vec![false, false],
        };
        gui.loading = true;
        gui.messages.push(Message {
            id: "live".into(),
            text: "新事件".into(),
            ..Default::default()
        });
        for (slot, id) in [(1, "live"), (0, "old")] {
            gui.received_page(Query{epoch:0,kind:Kind::Items{slot,turn:"r1".into()}},
                json!({"data":[{"turnId":"r1","item":{"id":id,"type":"agentMessage","text":"历史"}}]}));
            if slot == 1 {
                assert!(gui.loading)
            }
        }
        assert_eq!(gui.messages.len(), 2);
        assert_eq!(gui.messages[0].id, "old");
        assert_eq!(gui.messages[1].text, "新事件");
        assert!(!gui.loading);
        assert_eq!(gui.history_cursor, "next");
    }
    #[test]
    fn retire_only_inactive_and_unsubscribed_threads() {
        let dir = tempfile::tempdir().unwrap();
        let mut gui = chat(dir.path());
        let clock = Instant::now();
        gui.timeline.mode = Mode::Light;
        for id in ["main", "running", "pending", "unused", "draft"] {
            gui.loaded.insert(id.into(), json!({"sandbox":"read-only"}));
        }
        gui.active.insert("running".into(), "turn".into());
        gui.submitted.insert("pending".into());
        gui.drafts.insert(
            "draft".into(),
            Draft {
                text: "草稿".into(),
                ..Default::default()
            },
        );
        gui.idle_cleanup(clock);
        gui.idle_cleanup(clock + Duration::from_secs(9));
        assert_eq!(gui.loaded.len(), 5);
        gui.approvals.push_back(Request {
            msg: json!({}),
            answers: HashMap::new(),
        });
        gui.idle_cleanup(clock + Duration::from_secs(20));
        assert_eq!(gui.loaded.len(), 5);
        gui.approvals.clear();
        gui.idle_cleanup(clock + Duration::from_secs(21));
        gui.idle_cleanup(clock + Duration::from_secs(33));
        assert_eq!(gui.loaded.len(), 4);
        assert!(!gui.loaded.contains_key("unused"));
        gui.timeline.recycle = false;
        gui.active.clear();
        gui.submitted.clear();
        gui.idle_cleanup(clock + Duration::from_secs(90));
        gui.idle_cleanup(clock + Duration::from_secs(180));
        assert_eq!(gui.loaded.len(), 4);
    }
    #[test]
    fn pulse_only_keeps_numbers_and_flags() {
        let mut h = Timeline::default();
        h.pulse(json!({"version":1,"thread":"test","done":2,"nested":true,"text":"不应保留","topic":"不应保留","claimed":"外部输入"}));
        assert_eq!(h.pulse["test"], json!({"done":2,"nested":true}));
        h.pulse(json!({"version":1,"thread":"../elsewhere","revision":1}));
        assert_eq!(h.pulse.len(), 1);
    }
}
