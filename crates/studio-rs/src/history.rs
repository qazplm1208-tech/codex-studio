//! 用量库的原始数据只读，不从累计事件推断逐条用量。读流按行过滤，避免展开历史附件与工具正文。
use crate::{
    App, Res, V, digest, guard, hex_id, json, key, mkdir, normalized, now, ordinary, plain, string,
};
use chrono::{DateTime, Duration, Local, NaiveDate, TimeZone};
use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const LIMIT: usize = 80 * 1024 * 1024;
const CACHE_LIMIT: usize = 16 * 1024 * 1024;
const CAP: i64 = 96 * 1024 * 1024;
#[derive(Deserialize, Serialize, Debug, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum ReviewKind {
    Change,
    Scope,
    Progress,
    Appeal,
    #[serde(other)]
    Unknown,
}
// 旧记录可以缺少父键，损坏的关联也不应让已上报的用量消失。
fn read_parent<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<String>, D::Error> {
    Ok(match V::deserialize(de)? {
        V::String(id) if hex_id(&id, 32, 32) => Some(id),
        _ => None,
    })
}
#[derive(Deserialize, Serialize, Default, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub v: u8,
    pub at: i64,
    pub thread: String,
    pub turn: String,
    pub root: String,
    pub response: String,
    pub role: String,
    pub kind: String,
    // 只认引擎的固定审查分类。旧版记录和普通子代理不靠名字猜测来源。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_kind: Option<ReviewKind>,
    #[serde(default, skip_serializing, deserialize_with = "read_parent")]
    pub parent_thread: Option<String>,
    pub client: String,
    pub build: String,
    pub model: String,
    pub effort: String,
    pub tier: String,
    pub template: String,
    pub input: u64,
    pub cached: u64,
    // 旧记录没有此标记，沿用已有数值。只有原始响应明确缺字段才单列未知量。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_reported: Option<bool>,
    pub output: u64,
    pub reasoning: u64,
    pub total: u64,
    pub write: u64,
    #[serde(default)]
    pub incomplete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache: Option<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quota: Option<Box<RawValue>>,
}
impl Row {
    pub fn missing_read(&self) -> bool {
        self.input > 0 && self.cached == 0 && self.cache_reported == Some(false)
    }
    pub fn missed(&self) -> Option<u64> {
        (!self.missing_read()).then(|| self.input.saturating_sub(self.cached))
    }
    pub fn valid(&self) -> bool {
        self.v == 1
            && self.at > 0
            && [&self.thread, &self.turn, &self.response]
                .iter()
                .all(|id| hex_id(id, 32, 32))
            && matches!(self.role.as_str(), "main" | "agent" | "internal")
            && matches!(
                self.kind.as_str(),
                "sample" | "compact" | "background" | "historical"
            )
            && [
                self.input,
                self.output,
                self.cached,
                self.write,
                self.reasoning,
                self.total,
            ]
            .iter()
            .all(|&n| n < 1 << 44)
            && self.cached <= self.input
    }
    pub fn raw(data: &Option<Box<RawValue>>) -> V {
        data.as_deref()
            .and_then(|v| serde_json::from_str(v.get()).ok())
            .unwrap_or_default()
    }
    pub fn native(&self) -> bool {
        self.client != "shared"
    }
    pub fn sane(&mut self) {
        if !hex_id(&self.root, 32, 32) {
            self.root = self.turn.clone()
        }
        for s in [
            &mut self.build,
            &mut self.effort,
            &mut self.tier,
            &mut self.template,
        ] {
            if !valid_name(s) {
                *s = "unknown".into()
            }
        }
        if !valid_model(&self.model) {
            self.model = redact_model(&self.model)
        }
    }
}
pub fn valid_name(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 76
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
pub fn valid_build(v: &str) -> bool {
    fn number(s: &str) -> bool {
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
    }
    let release = |s: &str| {
        s.strip_prefix('c')
            .is_some_and(|r| !r.starts_with('0') && number(r))
    };
    matches!(v, "history" | "upstream")
        || release(v)
        || v.split_once('-').is_some_and(|(a, b)| {
            a.split('.').count() == 3 && a.split('.').all(number) && release(b)
        })
}
pub fn valid_model(v: &str) -> bool {
    valid_name(v)
        && ["gpt-", "codex-", "o1", "o3", "o4"]
            .iter()
            .any(|p| v.starts_with(p))
}
fn redact_model(v: &str) -> String {
    if valid_model(v) {
        return v.into();
    }
    format!("custom-{}", &key("model", v)[..10])
}
pub fn valid_tier(v: &str) -> bool {
    matches!(
        v,
        "default" | "standard" | "priority" | "fast" | "auto" | "flex" | "ultrafast" | "scale"
    )
}
fn label(x: &V) -> String {
    let s = string(x);
    if valid_name(s) {
        s.into()
    } else {
        "unknown".into()
    }
}
fn tier(v: &V) -> String {
    match v.as_str() {
        Some("priority" | "fast") => "priority".into(),
        Some("standard" | "default" | "auto") | None => "default".into(),
        _ => label(v),
    }
}
pub fn day(at: i64) -> String {
    Local
        .timestamp_millis_opt(at)
        .single()
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}
pub fn local_time(at: i64) -> String {
    Local
        .timestamp_millis_opt(at)
        .single()
        .map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_default()
}
pub fn midnight(date: NaiveDate) -> Res<i64> {
    date.and_hms_opt(0, 0, 0)
        .and_then(|d| Local.from_local_datetime(&d).earliest())
        .map(|a| a.timestamp_millis())
        .ok_or("本地日期无效。".into())
}
#[derive(Debug)]
pub struct Range {
    pub start: i64,
    pub end: i64,
    pub from: String,
    pub to: String,
    pub build: String,
    pub thread: String,
    pub family: bool,
    pub mode: String,
    pub detail: String,
    pub page: usize,
    pub index: bool,
    pub study: bool,
}
impl Range {
    pub fn read(q: &V) -> Res<Self> {
        let parse = |key: &str| -> Res<NaiveDate> {
            let v = string(&q[key]);
            let d = NaiveDate::parse_from_str(v, "%Y-%m-%d").map_err(|_| "日期需为年-月-日。")?;
            if d.format("%Y-%m-%d").to_string() != v {
                return Err("日期格式需要包含两位月份和日期。".into());
            }
            Ok(d)
        };
        let today = Local::now().date_naive();
        let to = if q.get("to").is_some() {
            parse("to")?
        } else if q["period"] == "yesterday" {
            today - Duration::days(1)
        } else {
            today
        };
        let days = match string(&q["period"]) {
            "" | "today" | "yesterday" => q["days"].as_i64().unwrap_or(1),
            "week" => 7,
            "month" => 30,
            "custom" => {
                if !q["from"].is_string() || !q["to"].is_string() {
                    return Err("自定义区间需要提供起止日期。".into());
                }
                1
            }
            _ => return Err("未知的统计区间。".into()),
        };
        if !(1..=365).contains(&days) {
            return Err("查询天数需在 1 到 365 天之间。".into());
        }
        let from = if q.get("from").is_some() {
            parse("from")?
        } else {
            to - Duration::days(days - 1)
        };
        if !(0..365).contains(&(to - from).num_days()) {
            return Err("开始日期须早于或等于结束日期，最多 365 天。".into());
        }
        let start = midnight(from)?;
        let end = midnight(to + Duration::days(1))?;
        let thread = string(&q["thread"]).to_owned();
        if !thread.is_empty() && !hex_id(&thread, 8, 32) {
            return Err("请选择有效的匿名会话编号。".into());
        }
        let build = string(&q["build"]).to_owned();
        if !build.is_empty() && !valid_build(&build) {
            return Err("版本筛选无效。".into());
        }
        let mode = match string(&q["mode"]) {
            "" | "merged" => "merged",
            "native" => "native",
            "history" => "history",
            _ => return Err("统计来源无效。".into()),
        }
        .to_owned();
        Ok(Self {
            start,
            end,
            from: day(start),
            to: day(end - 1),
            thread,
            build,
            mode,
            family: q["family"] == true,
            detail: string(&q["detail"]).into(),
            page: q["page"].as_u64().unwrap_or(0).min(30000) as usize,
            index: q["noIndex"] != true,
            study: q["study"] == true,
        })
    }
    pub fn fits(&self, at: i64) -> bool {
        self.start <= at && at < self.end
    }
    pub fn version(&self, row: &Row) -> bool {
        match self.build.as_str() {
            "" => true,
            "history" => !row.native(),
            "upstream" => !row.native() && row.template == "upstream",
            s => {
                row.native()
                    && (row.build == s
                        || (s.starts_with('c')
                            && row.build.strip_suffix(s).is_some_and(|v| v.ends_with('-'))))
            }
        }
    }
}
#[derive(Default)]
pub struct Errors {
    pub malformed: u64,
    pub unreadable: u64,
}
// 限制单行内存。长行首部若能确定与计量无关，后面的正文不复制到分配区。
pub(crate) fn lines<F: FnMut(&[u8])>(
    file: &Path,
    history: bool,
    study: bool,
    mut consume: F,
) -> std::io::Result<u64> {
    let f = File::open(file)?;
    let reader: Box<dyn Read> = if file.extension().is_some_and(|e| e == "zst") {
        let mut z = zstd::stream::read::Decoder::new(f)?;
        z.window_log_max(27)?;
        Box::new(z)
    } else {
        Box::new(f)
    };
    let mut reader = BufReader::with_capacity(256 * 1024, reader);
    let mut rest = Vec::new();
    let mut ignore = false;
    let mut bad = 0;
    let max = if history { LIMIT } else { 2 * 1024 * 1024 };
    let mut first = true;
    loop {
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            break;
        }
        let mut pos = 0;
        while pos < buf.len() {
            let next = memchr::memchr(b'\n', &buf[pos..]).map(|i| i + pos);
            let end = next.unwrap_or(buf.len());
            let part = &buf[pos..end];
            if !ignore {
                if rest.len() + part.len() > max {
                    bad += 1;
                    ignore = true;
                    rest.clear();
                } else if rest.is_empty() && next.is_some() {
                    if !part.is_empty() && (first || !history || relevant(part, study)) {
                        consume(part);
                        first = false;
                    }
                } else {
                    rest.extend_from_slice(part);
                    if !first && history && rest.len() > 512 && !relevant(&rest[..512], study) {
                        ignore = true;
                        rest.clear();
                    }
                    if next.is_some() && !ignore {
                        if !rest.is_empty() {
                            consume(&rest);
                            first = false;
                        }
                        rest.clear()
                    }
                }
            }
            if next.is_some() {
                ignore = false
            }
            pos = end + 1;
        }
        let len = buf.len();
        reader.consume(len);
    }
    if !ignore && !rest.is_empty() {
        consume(&rest)
    }
    Ok(bad)
}
// 仅在明确识别出上游固定的结构化行头后才略过正文。任意键顺序、空格或转义一律回到解析器。
fn canonical(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let tail = if let Some(t) = line.strip_prefix(b"{\"timestamp\":\"") {
        let i = memchr::memchr(b'"', t)?;
        if t[..i].contains(&b'\\') {
            return None;
        }
        // 新版顺序记录在时间戳与类型之间插入 ordinal。仅处理完整十进制序号；
        // 字段改序、嵌套同名键、转义或额外空白都交给常规解析器，不靠子串猜测。
        if let Some(tail) = t[i..].strip_prefix(b"\",\"ordinal\":") {
            let n = tail
                .iter()
                .take(21)
                .take_while(|v| v.is_ascii_digit())
                .count();
            if n == 0 || n > 20 || n > 1 && tail[0] == b'0' {
                return None;
            }
            tail[n..].strip_prefix(b",\"type\":\"")?
        } else {
            t[i..].strip_prefix(b"\",\"type\":\"")?
        }
    } else {
        line.strip_prefix(b"{\"type\":\"")?
    };
    let i = memchr::memchr(b'"', tail)?;
    if tail[..i].contains(&b'\\') {
        return None;
    }
    Some((&tail[..i], &tail[i + 1..]))
}
fn relevant(line: &[u8], study: bool) -> bool {
    let Some((kind, tail)) = canonical(line) else {
        return true;
    };
    match kind {
        b"event_msg" => {
            let Some(p) = tail.strip_prefix(b",\"payload\":") else {
                return true;
            };
            let Some((key, _)) = canonical(p) else {
                return true;
            };
            matches!(
                key,
                b"token_count" | b"thread_settings_applied" | b"task_started"
            )
        }
        b"response_item" => study,
        b"session_meta"
        | b"turn_context"
        | b"compacted"
        | b"token_usage_record"
        | b"world_state" => true,
        _ => false,
    }
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Fields<'a> {
    #[serde(borrow)]
    id: Option<&'a str>,
    #[serde(borrow)]
    compaction_response_id: Option<&'a str>,
    #[serde(borrow)]
    state: Option<ModelState<'a>>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct ModelState<'a> {
    #[serde(borrow)]
    model: Option<&'a RawValue>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Thumb<'a> {
    #[serde(borrow)]
    timestamp: Option<&'a str>,
    #[serde(borrow, rename = "type")]
    kind: &'a str,
    #[serde(borrow)]
    payload: Option<Fields<'a>>,
}
fn entry(line: &[u8], study: bool) -> serde_json::Result<V> {
    let header = canonical(line);
    if header.is_none_or(|(k, _)| matches!(k, b"session_meta" | b"compacted" | b"world_state")) {
        // 会话元数据和压缩事件可能包含完整工具定义、历史和附件；计量只需要几个标识。
        if let Ok(l) = serde_json::from_slice::<Thumb<'_>>(line) {
            let p = l.payload.unwrap_or_default();
            let payload = match l.kind {
                "session_meta" => json!({"id":p.id}),
                "compacted" => json!({"compaction_response_id":p.compaction_response_id}),
                "world_state" => {
                    let model = p
                        .state
                        .and_then(|s| s.model)
                        .and_then(|raw| serde_json::from_str::<V>(raw.get()).ok());
                    json!({"state":{"model":model}})
                }
                "turn_context" | "token_usage_record" | "event_msg" => {
                    return serde_json::from_slice(line);
                }
                "response_item" if study => return serde_json::from_slice(line),
                _ => return Ok(V::Null),
            };
            return Ok(json!({"type":l.kind,"timestamp":l.timestamp,"payload":payload}));
        }
    }
    serde_json::from_slice(line)
}
pub fn usage_files(ctx: &App, start: i64, end: i64) -> Vec<PathBuf> {
    let dir = ctx.live().join("usage-v1");
    if !ordinary(&ctx.live()) || !ordinary(&dir) {
        return vec![];
    }
    let mut out = Vec::new();
    if let Ok(files) = fs::read_dir(dir) {
        for entry in files.flatten() {
            let n = entry.file_name();
            let s = n.to_string_lossy();
            if s.len() != 55
                || !s.is_ascii()
                || !s.starts_with("usage-")
                || !s.ends_with(".jsonl")
                || &s[16..17] != "-"
                || !hex_id(&s[17..49], 32, 32)
            {
                continue;
            }
            let Some(dt) = NaiveDate::parse_from_str(&s[6..16], "%Y-%m-%d")
                .ok()
                .and_then(|d| midnight(d).ok())
            else {
                continue;
            };
            if dt < start - 86400000 || dt >= end + 86400000 || !plain(&entry.path()) {
                continue;
            }
            out.push(entry.path())
        }
    }
    out.sort();
    out
}
pub fn native(ctx: &App, start: i64, end: i64, mut take: impl FnMut(Row)) -> Errors {
    let mut errors = Errors::default();
    for f in usage_files(ctx, start, end) {
        match lines(&f, false, false, |line| {
            if line.iter().all(u8::is_ascii_whitespace) {
                return;
            }
            let Ok(mut r) = serde_json::from_slice::<Row>(line) else {
                errors.malformed += 1;
                return;
            };
            if r.at < start || r.at >= end {
                return;
            }
            if !r.valid() {
                errors.malformed += 1;
                return;
            }
            r.sane();
            take(r)
        }) {
            Ok(bad) => errors.malformed += bad,
            Err(_) => errors.unreadable += 1,
        }
    }
    errors
}
pub fn open_ro(file: &Path) -> Res<Connection> {
    if !plain(file) {
        return Err("没有可读的本机会话索引。".into());
    }
    let con = Connection::open_with_flags(
        file,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|_| "打开只读索引失败。")?;
    con.execute_batch("PRAGMA query_only=ON;PRAGMA trusted_schema=OFF;PRAGMA busy_timeout=1200;")
        .map_err(|_| "只读索引初始化失败。")?;
    Ok(con)
}
pub struct Thread {
    pub id: String,
    pub key: String,
    pub file: PathBuf,
    pub role: String,
    pub created: i64,
    pub updated: i64,
}
#[derive(Default)]
pub struct Catalog {
    pub rows: Vec<Thread>,
    pub parents: HashMap<String, String>,
    pub aliases: HashMap<String, String>,
    roots: Vec<PathBuf>,
}
impl Catalog {
    pub fn load(ctx: &App) -> Res<Self> {
        let conn = open_ro(&ctx.sqlite.join("state_5.sqlite"))?;
        let db_err = |_| "无法读取本机会话列表。".to_string();
        let have: HashSet<String> = conn
            .prepare("PRAGMA table_info(threads)")
            .map_err(db_err)?
            .query_map([], |r| r.get(1))
            .map_err(db_err)?
            .flatten()
            .collect();
        if !have.contains("id") || !have.contains("rollout_path") {
            return Err("会话索引缺少必要字段。".into());
        }
        let mut parents = HashMap::new();
        if let Ok(mut statement) =
            conn.prepare("SELECT parent_thread_id,child_thread_id FROM thread_spawn_edges")
            && let Ok(edges) =
                statement.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        {
            for (p, c) in edges.flatten() {
                if p != c {
                    parents.insert(key("thread", &c), key("thread", &p));
                }
            }
        }
        let mut aliases = HashMap::new();
        let mut rows = vec![];
        let cols = [
            "id",
            "rollout_path",
            "source",
            "created_at",
            "updated_at",
            "attached_thread_parent_id",
        ]
        .map(|n| if have.contains(n) { n } else { "NULL" });
        let mut stmt = conn
            .prepare(&format!("SELECT {} FROM threads", cols.join(",")))
            .map_err(db_err)?;
        let entries = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, i64>(3).unwrap_or(0),
                    r.get::<_, i64>(4).unwrap_or(0),
                    r.get::<_, String>(5).ok(),
                ))
            })
            .map_err(db_err)?;
        for row in entries {
            let (id, path, source, created, updated, parent) = row.map_err(db_err)?;
            let tid = key("thread", &id);
            if !parents.contains_key(&tid) {
                let parent = parent.or_else(|| {
                    serde_json::from_str::<V>(&source)
                        .ok()?
                        .pointer("/subagent/thread_spawn/parent_thread_id")?
                        .as_str()
                        .map(str::to_owned)
                });
                if let Some(p) = parent
                    && p != id
                    && !p.is_empty()
                {
                    parents.insert(tid.clone(), key("thread", &p));
                }
            }
            let role =
                if parents.contains_key(&tid) || source.to_ascii_lowercase().contains("subagent") {
                    "agent"
                } else if source.to_ascii_lowercase().contains("internal") {
                    "internal"
                } else {
                    "main"
                };
            aliases.insert(
                digest(format!("studio-history-v1\n{id}"))[..32].to_owned(),
                tid.clone(),
            );
            rows.push(Thread {
                id,
                key: tid,
                file: PathBuf::from(path),
                role: role.into(),
                created,
                updated,
            });
        }
        let roots = ["sessions", "archived_sessions"]
            .iter()
            .map(|s| ctx.home.join(s))
            .filter(|x| ordinary(x))
            .filter_map(|x| x.canonicalize().ok())
            .collect();
        Ok(Self {
            rows,
            parents,
            aliases,
            roots,
        })
    }
    pub fn resolve(&self, id: &str) -> Res<String> {
        if id.is_empty() {
            return Ok(String::new());
        }
        let mut found = HashSet::new();
        for r in &self.rows {
            if r.key.starts_with(id) {
                found.insert(&r.key);
            }
        }
        for (alias, k) in &self.aliases {
            if alias.starts_with(id) {
                found.insert(k);
            }
        }
        if found.len() > 1 {
            return Err("会话前缀不唯一，请输入更长的编号。".into());
        }
        Ok(found
            .into_iter()
            .next()
            .cloned()
            .unwrap_or_else(|| id.into()))
    }
    pub fn paths(&self, t: &Thread) -> Vec<PathBuf> {
        if !t.file.is_absolute() {
            return vec![];
        }
        let mut x = t.file.clone();
        let compressed = x.extension().is_some_and(|e| e == "zst");
        if compressed {
            x.set_extension("");
        }
        if x.extension().is_none_or(|e| e != "jsonl") {
            return vec![];
        }
        let alt = x.with_extension("jsonl.zst");
        let candidates = if compressed { [alt, x] } else { [x, alt] };
        candidates
            .into_iter()
            .filter(|f| {
                plain(f)
                    && f.canonicalize()
                        .is_ok_and(|p| self.roots.iter().any(|r| p.starts_with(r)))
            })
            .collect()
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Limit {
    pub at: i64,
    pub label: String,
    pub mode: String,
    pub minutes: i64,
    pub used: f64,
    pub reset: Option<i64>,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Batch {
    pub items: Vec<Row>,
    pub limits: Vec<Limit>,
    pub bad: u64,
    pub study: HashMap<String, (u64, u64)>,
}
fn dates(value: &V) -> Option<i64> {
    let ts = value["timestamp"].as_str()?;
    Some(DateTime::parse_from_rfc3339(ts).ok()?.timestamp_millis())
}
fn scan(src: &Path, t: &Thread, opt: &Range) -> Option<Batch> {
    let mut readable = false;
    let mut header = false;
    let mut valid = true;
    let mut data = Batch::default();
    let mut meta = HashMap::<String, (String, String, String)>::new();
    let mut compact = HashSet::new();
    let mut template = "other";
    let mut effort = String::from("unknown");
    let mut service = effort.clone();
    let mut last = String::new();
    let mut limits = HashMap::new();
    let bad = lines(src, true, opt.study, |line| {
        if !valid {
            return;
        }
        let line = line.trim_ascii();
        if line.is_empty() {
            return;
        }
        let line = line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(line);
        if line.first() == Some(&b'{') && line.last() == Some(&b'}') {
            readable = true
        }
        if !relevant(line, opt.study) {
            return;
        }
        let Ok(entry) = entry(line, opt.study) else {
            data.bad += 1;
            return;
        };
        if entry.is_null() {
            return;
        }
        let p = &entry["payload"];
        let kind = string(&entry["type"]);
        if kind == "session_meta" {
            if !header && let Some(id) = p["id"].as_str() {
                header = true;
                valid = id == t.id
            }
            return;
        }
        let Some(at) = dates(&entry) else {
            data.bad += 1;
            return;
        };
        if at >= opt.end {
            return;
        }
        match kind {
            "world_state" => {
                let model = &p["state"]["model"];
                // 历史事件携带的是指令指纹。自定义模型保留 c7 的两级匿名编号，保证跨版本分组合并。
                if let Some(s) = model["instructions"].as_str() {
                    template = match s {
                        "cb99fb31391617fa07b43aa0f928b5d1416b1381"
                        | "4b1ce7945a8b0cc984a79d9be1ddca0a190bd090" => "upstream",
                        "d7688c2ffe8b568d166fd51858d924d6b8250ae7" => "v1",
                        "c0b13825e3b62aed86dfbe7ebdae4d566744ad70" => "v2",
                        "83c31ddd027f64e0496d12b847dafb52e5d1e452" => "v3",
                        _ => "other",
                    }
                } else if model.is_string() {
                    template = "other"
                }
            }
            "turn_context" => {
                last = string(&p["turn_id"]).into();
                effort = label(p.get("effort").unwrap_or(&p["reasoning_effort"]));
                if p.get("service_tier").is_some() {
                    service = tier(&p["service_tier"])
                }
                if !last.is_empty() {
                    let r = meta.entry(last.clone()).or_default();
                    r.0 = effort.clone();
                    r.1 = service.clone();
                    if let Some(s) = p["root_turn_id"].as_str() {
                        r.2 = s.to_owned()
                    }
                }
            }
            "event_msg" => match string(&p["type"]) {
                "task_started" => {
                    if let Some(id) = p["turn_id"].as_str() {
                        last = id.to_owned();
                        meta.insert(
                            last.clone(),
                            (
                                effort.clone(),
                                service.clone(),
                                string(&p["root_turn_id"]).to_owned(),
                            ),
                        );
                    }
                }
                "thread_settings_applied" if p["thread_id"].is_null() || p["thread_id"] == t.id => {
                    let s = &p["thread_settings"];
                    if s.get("service_tier").is_some() {
                        service = tier(&s["service_tier"])
                    }
                    if s["reasoning_effort"].is_string() {
                        effort = label(&s["reasoning_effort"])
                    }
                    if let Some(v) = meta.get_mut(&last) {
                        v.0 = effort.clone();
                        v.1 = service.clone()
                    }
                }
                "token_count" if at >= opt.start => {
                    let snap = &p["rate_limits"];
                    for mode in ["primary", "secondary"] {
                        let w = &snap[mode];
                        let Some(used) = w["used_percent"].as_f64().filter(|v| *v >= 0.0) else {
                            continue;
                        };
                        let Some(minutes) = w["window_minutes"].as_i64().filter(|v| *v > 0) else {
                            continue;
                        };
                        let reset = w["resets_at"]
                            .as_i64()
                            .filter(|n| *n > 0 && *n < 30000000000)
                            .map(|n| n * 1000);
                        let label = match string(&snap["limit_id"]) {
                            "" => "默认".into(),
                            v @ ("codex" | "codex_bengalfox" | "codex-other" | "codex_review") => {
                                v.into()
                            }
                            other => format!("分组-{}", &key("limit", other)[..7]),
                        };
                        let k = (label.clone(), mode, minutes, reset, used.to_bits());
                        if limits.get(&k).is_none_or(|s: &Limit| s.at < at) {
                            limits.insert(
                                k,
                                Limit {
                                    at,
                                    label,
                                    mode: mode.into(),
                                    minutes,
                                    used,
                                    reset,
                                },
                            );
                        }
                    }
                }
                _ => (),
            },
            "compacted" => {
                if let Some(id) = p["compaction_response_id"].as_str() {
                    compact.insert(key("response", id));
                }
            }
            "response_item" if opt.study && at >= opt.start => {
                let mut add = |typ: &str, size: usize| {
                    let ent = data.study.entry(typ.to_owned()).or_default();
                    ent.0 += 1;
                    ent.1 += size as u64;
                };
                if p["type"] == "additional_tools" {
                    add("工具定义", p["tools"].to_string().len())
                } else if p["role"] == "developer"
                    && let Some(types) =
                        p["internal_chat_message_metadata_passthrough"]["content_item_kinds"]
                            .as_array()
                {
                    for (i, k) in types.iter().enumerate() {
                        if let Some(text) = p["content"][i]["text"].as_str() {
                            let name = match string(k) {
                                "host_skills.instructions" => "技能目录",
                                "tools.deferred_namespaces" => "延迟工具目录",
                                "tools.incremental_update" => "增量工具说明",
                                "model.base_instructions" => "基础指令",
                                "model.instructions" => "模型切换与指令更新",
                                "persistent_mode.instructions" => "持久模式说明",
                                "persistent_mode.turn_budget" => "持久模式预算",
                                "current_time.reminder" => "时间提醒",
                                "exec.command_sessions" => "命令会话状态",
                                "memories.instructions" => "记忆索引",
                                "permissions.instructions" => "权限说明",
                                "multi_agent.role_instructions" => "代理角色说明",
                                "multi_agent.mode_instructions" => "代理模式说明",
                                _ => "其他开发者片段",
                            };
                            add(name, text.len())
                        }
                    }
                }
            }
            "token_usage_record" if at >= opt.start && p["thread_id"] == t.id => {
                let u = &p["usage"];
                let turn = string(&p["turn_id"]);
                let rid = string(&p["response_id"]);
                let (Some(input), Some(cached), Some(output), Some(total)) = (
                    u["input_tokens"].as_u64(),
                    u["cached_input_tokens"].as_u64(),
                    u["output_tokens"].as_u64(),
                    u["total_tokens"].as_u64(),
                ) else {
                    data.bad += 1;
                    return;
                };
                if turn.is_empty() || rid.is_empty() {
                    data.bad += 1;
                    return;
                }
                let m = meta.get(turn);
                let root = p["root_turn_id"]
                    .as_str()
                    .or_else(|| m.map(|v| v.2.as_str()))
                    .filter(|x| !x.is_empty())
                    .unwrap_or(turn);
                let row = Row {
                    v: 1,
                    at,
                    thread: t.key.clone(),
                    client: "shared".into(),
                    build: "history".into(),
                    kind: "sample".into(),
                    template: template.into(),
                    role: t.role.clone(),
                    model: redact_model(&redact_model(string(&p["model"]))),
                    turn: key("turn", turn),
                    response: key("response", rid),
                    root: key("root", root),
                    effort: m.map_or(&effort, |x| &x.0).clone(),
                    tier: p
                        .get("service_tier")
                        .map(tier)
                        .unwrap_or_else(|| m.map_or(&service, |x| &x.1).clone()),
                    input,
                    cached,
                    write: u["cache_write_input_tokens"].as_u64().unwrap_or(0),
                    output,
                    reasoning: u["reasoning_output_tokens"].as_u64().unwrap_or(0),
                    total,
                    ..Row::default()
                };
                if row.valid() {
                    data.items.push(row)
                } else {
                    data.bad += 1
                }
            }
            _ => (),
        }
    })
    .ok()?;
    if !valid || !readable {
        return None;
    }
    for x in &mut data.items {
        if compact.contains(&x.response) {
            x.kind = "historical".into()
        }
    }
    data.limits = limits.into_values().collect();
    data.limits.sort_by_key(|q| q.at);
    data.bad += bad;
    Some(data)
}
#[derive(Default, Clone, Copy)]
pub struct Hits {
    pub hit: u64,
    pub read: u64,
    pub saved: u64,
    pub errors: u64,
    pub skip: u64,
}
impl Hits {
    pub fn json(self) -> V {
        json!({"命中":self.hit,"重读":self.read,"写入":self.saved,"回退":self.errors,"跳过":self.skip})
    }
}
pub struct Index {
    db: Connection,
    old: i64,
    pub count: Hits,
}
fn cache_dir(ctx: &App) -> PathBuf {
    ctx.live().join("query-cache")
}
fn index_path(dir: &Path, name: &str) -> Res<PathBuf> {
    guard(dir)?;
    for ext in ["", "-shm", "-wal", "-journal"] {
        let f = dir.join(format!("{name}{ext}"));
        if f.exists() && !plain(&f) {
            return Err("索引路径包含链接。".into());
        }
    }
    Ok(dir.join(name))
}
pub fn clear(ctx: &App) -> Res<V> {
    let dir = cache_dir(ctx);
    let mut cleared = 0;
    for (name, tab) in [
        ("counts-v2.sqlite", "archive"),
        ("counts-rust-v2.sqlite", "history"),
    ] {
        let p = index_path(&dir, name)?;
        if !p.exists() {
            continue;
        }
        let db = Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|_| "无法打开统计索引。")?;
        db.execute_batch("PRAGMA trusted_schema=OFF;PRAGMA busy_timeout=500;")
            .map_err(|_| "无法访问索引。")?;
        cleared += db
            .execute(&format!("DELETE FROM {tab}"), [])
            .map_err(|_| "索引清理失败。")?;
        let _ = db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);PRAGMA incremental_vacuum;");
    }
    Ok(json!({"cleared":cleared}))
}
fn stamp(file: &Path, t: &Thread) -> Option<String> {
    let m = file.symlink_metadata().ok()?;
    if !m.is_file() || m.len() == 0 {
        return None;
    }
    use std::os::windows::fs::MetadataExt;
    let when = |v: std::io::Result<std::time::SystemTime>| {
        v.ok()?
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|x| x.as_nanos())
    };
    let chg = file_change(file)?;
    Some(digest(format!(
        "{}:{}:{}:{}:{}:{}:{}",
        normalized(file),
        m.len(),
        when(m.modified())?,
        when(m.created())?,
        m.file_attributes(),
        t.role,
        chg
    )))
}
// NTFS 允许写回原修改时间。再核对卷、文件标识、变更时间和硬链接数，避免替换或别名污染。
pub fn file_change(path: &Path) -> Option<String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::*;
    let f = File::open(path).ok()?;
    let mut basic = FILE_BASIC_INFO::default();
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let h = f.as_raw_handle();
    unsafe {
        if GetFileInformationByHandleEx(
            h,
            FileBasicInfo,
            (&mut basic as *mut FILE_BASIC_INFO).cast(),
            std::mem::size_of::<FILE_BASIC_INFO>() as u32,
        ) == 0
            || GetFileInformationByHandle(h, &mut info) == 0
            || info.nNumberOfLinks != 1
        {
            return None;
        }
    }
    Some(format!(
        "{}:{}:{}:{}",
        info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow, basic.ChangeTime
    ))
}
impl Index {
    pub fn open(ctx: &App, r: &Range, conf: &V) -> Option<Self> {
        if !r.index || r.study || conf["usageStats"] != true || conf["historyIndex"] == false {
            return None;
        }
        let dir = cache_dir(ctx);
        mkdir(&dir).ok()?;
        let p = index_path(&dir, "counts-rust-v2.sqlite").ok()?;
        if p.exists() && file_change(&p).is_none() {
            return None;
        }
        let db = Connection::open(p).ok()?;
        db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA busy_timeout=140; PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;PRAGMA cache_size=-2048;PRAGMA temp_store=MEMORY;
      CREATE TABLE IF NOT EXISTS history(tid TEXT PRIMARY KEY,stamp TEXT NOT NULL,start INTEGER NOT NULL,stop INTEGER NOT NULL,stamp_time INTEGER NOT NULL,n INTEGER NOT NULL,sha TEXT NOT NULL,body BLOB NOT NULL) WITHOUT ROWID;").ok()?;
        let days = conf["usageRetentionDays"].as_i64().unwrap_or(7).clamp(1, 7);
        Some(Self {
            db,
            old: now() - days * 86400000,
            count: Hits::default(),
        })
    }
    fn find(&mut self, t: &Thread, r: &Range, sig: &str) -> Option<Batch> {
        let mut stmt=self.db.prepare_cached("SELECT sha,body FROM history WHERE tid=? AND stamp=? AND start<=? AND stop>=? AND stamp_time>=? AND n<=? AND length(body)=n").ok()?;
        let (h, buf): (String, Vec<u8>) = stmt
            .query_row(
                params![t.key, sig, r.start, r.end, self.old, CACHE_LIMIT as i64],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .ok()?;
        let use_cache = || -> Option<Batch> {
            if digest(&buf) != h {
                return None;
            }
            let raw = zstd::bulk::decompress(&buf, CACHE_LIMIT).ok()?;
            let mut data: Batch = serde_json::from_slice(&raw).ok()?;
            if data.bad != 0
                || !data.study.is_empty()
                || data.items.len() > 48000
                || data.limits.len() > 32000
            {
                return None;
            }
            if data.items.iter().any(|x| {
                !x.valid()
                    || x.native()
                    || x.thread != t.key
                    || x.role != t.role
                    || x.cache.is_some()
                    || x.route.is_some()
                    || x.quota.is_some()
                    || !matches!(x.kind.as_str(), "sample" | "historical")
                    || !valid_name(&x.effort)
                    || !valid_name(&x.tier)
                    || !valid_name(&x.model)
                    || x.build != "history"
            }) {
                return None;
            }
            if data.limits.iter().any(|v| {
                v.label.len() > 32
                    || v.minutes <= 0
                    || v.used < 0.0
                    || !v.used.is_finite()
                    || !matches!(v.mode.as_str(), "primary" | "secondary")
            }) {
                return None;
            }
            data.items.retain(|x| r.fits(x.at));
            data.limits.retain(|x| r.fits(x.at));
            Some(data)
        };
        let batch = use_cache();
        if batch.is_none() {
            self.count.errors += 1
        }
        batch
    }
    fn save(&mut self, t: &Thread, r: &Range, sig: &str, d: &Batch) {
        if d.bad > 0 || d.items.len() > 48000 || d.limits.len() > 32000 {
            self.count.skip += 1;
            return;
        }
        let Ok(raw) = serde_json::to_vec(d) else {
            return;
        };
        if raw.len() > CACHE_LIMIT {
            self.count.skip += 1;
            return;
        }
        let Ok(pack) = zstd::bulk::compress(&raw, 1) else {
            return;
        };
        if self.db.execute("INSERT OR REPLACE INTO history(tid,stamp,start,stop,stamp_time,n,sha,body)VALUES(?,?,?,?,?,?,?,?)",
      params![t.key,sig,r.start,r.end,now(),pack.len() as i64,digest(&pack),pack]).is_ok(){self.count.saved+=1}else{self.count.errors+=1}
    }
    pub fn tidy(&mut self) {
        let _ = self
            .db
            .execute("DELETE FROM history WHERE stamp_time<?", [self.old]);
        let _=self.db.execute("DELETE FROM history WHERE tid IN(SELECT tid FROM (SELECT tid,row_number() OVER(ORDER BY stamp_time DESC,tid) AS k,sum(n) OVER(ORDER BY stamp_time DESC,tid) AS used FROM history) WHERE k>4096 OR used>?)",[CAP]);
    }
}
pub fn historical(
    catalog: &Catalog,
    record: &Thread,
    range: &Range,
    index: &mut Option<Index>,
) -> Option<(Batch, bool)> {
    let enabled = index.is_some();
    guarded_history(
        catalog,
        record,
        range,
        &std::sync::Mutex::new(index),
        enabled,
    )
}

fn guarded_history(
    catalog: &Catalog,
    record: &Thread,
    range: &Range,
    index: &std::sync::Mutex<&mut Option<Index>>,
    use_index: bool,
) -> Option<(Batch, bool)> {
    let mut tried = HashSet::new();
    for _ in 0..2 {
        let paths = catalog.paths(record);
        let unique = paths.len() == 1;
        for p in paths {
            if !tried.insert(p.clone()) {
                continue;
            }
            let zst = p.extension().is_some_and(|x| x == "zst");
            let stamp_before = if use_index && unique {
                stamp(&p, record)
            } else {
                None
            };
            if let Some(db) = index.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                if let Some(sig) = &stamp_before {
                    if let Some(d) = db.find(record, range, sig)
                        && stamp(&p, record).as_ref() == Some(sig)
                    {
                        db.count.hit += 1;
                        return Some((d, zst));
                    }
                    db.count.read += 1;
                } else {
                    db.count.skip += 1
                }
            }
            if let Some(d) = scan(&p, record, range) {
                if let Some(sig) = stamp_before
                    && stamp(&p, record).as_ref() == Some(&sig)
                    && let Some(db) = index.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
                {
                    db.save(record, range, &sig, &d)
                }
                return Some((d, zst));
            }
        }
    }
    None
}

// 只有历史文件扫描可以并行。索引仍使用单个连接，按原目录顺序交给汇总器。
// 额外读取线程不常驻，零容量通道不积压已解压的历史。内存紧张或小查询走原串行路径。
fn parallel_history(records: usize) -> bool {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    if records < 4 || std::thread::available_parallelism().map_or(true, |n| n.get() < 4) {
        return false;
    }
    let mut mem = MEMORYSTATUSEX::default();
    mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    unsafe { GlobalMemoryStatusEx(&mut mem) != 0 && mem.ullAvailPhys > 3 * 1024 * 1024 * 1024 }
}
pub fn walk(
    catalog: &Catalog,
    rows: &[&Thread],
    range: &Range,
    index: &mut Option<Index>,
    mut consume: impl FnMut(&Thread, Option<(Batch, bool)>),
) {
    if !parallel_history(rows.len()) {
        for t in rows {
            consume(t, historical(catalog, t, range, index))
        }
        return;
    }
    let enabled = index.is_some();
    let connection = std::sync::Mutex::new(index);
    std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::sync_channel(0);
        let load = |t: &Thread| guarded_history(catalog, t, range, &connection, enabled);
        let job = std::thread::Builder::new()
            .name("studio-history-reader".to_owned())
            .spawn_scoped(scope, move || {
                for t in rows.iter().skip(1).step_by(2) {
                    if tx.send(load(t)).is_err() {
                        break;
                    }
                }
            });
        for pair in rows.chunks(2) {
            consume(pair[0], load(pair[0]));
            if let Some(t) = pair.get(1) {
                let next = if job.is_ok() {
                    rx.recv().unwrap_or_else(|_| load(t))
                } else {
                    load(t)
                };
                consume(t, next)
            }
        }
    });
}

// 仅在界面明确选择“显示本机标题”后调用。先匹配匿名前缀，再按 ID 查询至多五个短标题。
// 不读取聊天正文，不写入计量、历史加速缓存或导出报表。重名或旧索引缺列时显示编号。
pub(crate) fn display_titles(ctx: &App, prefixes: &[&str]) -> Option<HashMap<String, String>> {
    if prefixes.is_empty() || prefixes.len() > 5 || !prefixes.iter().all(|s| hex_id(s, 12, 12)) {
        return None;
    }
    let db = open_ro(&ctx.sqlite.join("state_5.sqlite")).ok()?;
    let cols: HashSet<String> = db
        .prepare("PRAGMA table_info(threads)")
        .ok()?
        .query_map([], |r| r.get(1))
        .ok()?
        .flatten()
        .collect();
    let title = match (cols.contains("name"), cols.contains("title")) {
        (true, true) => "COALESCE(NULLIF(name,''),title)",
        (true, false) => "name",
        (false, true) => "title",
        _ => return None,
    };
    let mut found = HashMap::<String, Option<String>>::new();
    let mut ids = db
        .prepare("SELECT id FROM threads WHERE length(id) BETWEEN 1 AND 128")
        .ok()?;
    for value in ids.query_map([], |r| r.get::<_, String>(0)).ok()? {
        let id = value.ok()?;
        let id_hash = key("thread", &id);
        let prefix = &id_hash[..12];
        if prefixes.contains(&prefix) {
            found
                .entry(prefix.to_owned())
                .and_modify(|k| *k = None)
                .or_insert(Some(id));
        }
    }
    let mut query = db
        .prepare(&format!(
            "SELECT substr({title},1,60) FROM threads WHERE id=?"
        ))
        .ok()?;
    let mut result = HashMap::new();
    for (p, id) in found {
        let Some(id) = id else { continue };
        let Ok(value) = query.query_row([id], |r| r.get::<_, String>(0)) else {
            continue;
        };
        let visible: String = value
            .chars()
            .filter(|c| {
                !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
            .collect();
        if !visible.trim().is_empty() {
            result.insert(p, visible.trim().to_owned());
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reordered_history() {
        let content = "测".repeat(750);
        let v = json!({"extra":content,"timestamp":"2026-12-18T00:00:00Z","payload":{"type":"token_count","data":content},"type":"event_msg"});
        let raw = v.to_string();
        assert!(relevant(&raw.as_bytes()[..512], false));
        assert_eq!(entry(raw.as_bytes(), false).unwrap(), v);
        let row = format!(
            r#"{{"timestamp":"t","type":"event_msg","payload":{{"other":"{}","type":"token_count"}}}}"#,
            content
        );
        assert!(relevant(row.as_bytes(), false));
        let line = br#"{"timestamp":"t","type":"response_item","payload":{"type":"message"}}"#;
        assert!(!relevant(line, false));
        assert!(relevant(line, true));
        let meta = format!(
            r#"{{"type":"session_meta","payload":{{"id":"known","other":"{}"}}}}"#,
            content
        );
        let m = entry(meta.as_bytes(), false).unwrap();
        assert_eq!(m["payload"]["id"], "known");
        assert!(m.to_string().len() < 150)
    }
}

#[cfg(test)]
mod ordinal_tests {
    use super::*;
    #[test]
    fn numbered_lines_do_not_scan_irrelevant_contents() {
        for order in [None, Some(0u64), Some(12345), Some(u64::MAX)] {
            let field = order
                .map(|i| format!(r#","ordinal":{i}"#))
                .unwrap_or_default();
            let event = |kind: &str, inner: &str| {
                format!(
                    r#"{{"timestamp":"2026-12-24T00:00:00Z"{field},"type":"{kind}","payload":{{"type":"{inner}"}}}}"#
                )
            };
            let skip = event("response_item", "function_call_output");
            assert!(!relevant(skip.as_bytes(), false));
            assert!(relevant(skip.as_bytes(), true));
            assert!(!relevant(
                event("event_msg", "agent_message").as_bytes(),
                false
            ));
            for key in ["token_count", "thread_settings_applied", "task_started"] {
                assert!(relevant(event("event_msg", key).as_bytes(), false))
            }
            for k in [
                "token_usage_record",
                "session_meta",
                "turn_context",
                "compacted",
                "world_state",
            ] {
                assert!(relevant(event(k, "message").as_bytes(), false));
            }
        }
        for malformed in ["001", "1.2", "-1", "null", r#""2""#, "0,\"extra\":0"] {
            let line = format!(
                r#"{{"timestamp":"t","ordinal":{malformed},"type":"event_msg","payload":{{"type":"message"}}}}"#
            );
            assert!(canonical(line.as_bytes()).is_none());
        }
    }
    #[test]
    fn preserve_order_and_missing_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let rows = (0..15)
            .map(|i| {
                let p = root.join(format!("row-{i}.jsonl"));
                let id = format!("session-{i}");
                if i % 5 != 0 {
                    let row = serde_json::json!({"type":"session_meta","payload":{"id":id}});
                    std::fs::write(&p, format!("{row}\n")).unwrap();
                }
                Thread {
                    id: id.clone(),
                    key: crate::key("thread", &id),
                    file: p,
                    role: "main".into(),
                    created: 0,
                    updated: 0,
                }
            })
            .collect();
        let catalog = Catalog {
            rows,
            roots: vec![root],
            ..Default::default()
        };
        let range = Range::read(&serde_json::json!({"period":"today"})).unwrap();
        let records = catalog.rows.iter().collect::<Vec<_>>();
        let mut order = vec![];
        walk(&catalog, &records, &range, &mut None, |t, v| {
            order.push((t.id.clone(), v.is_some()))
        });
        assert_eq!(
            order,
            (0..15)
                .map(|i| (format!("session-{i}"), i % 5 != 0))
                .collect::<Vec<_>>()
        );
    }
}
