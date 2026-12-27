//! 列表只读 SQLite 任务索引及匿名计数。用户请求一条笔记后才解析对应历史。
use crate::notes::{self, Reader, Snapshot, clean};
use crate::safe::{self, Result};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use studio_archive::crypto::VaultKey;
use uuid::Uuid;

const READ: &str = "本机会话索引暂不可读。";
const HISTORY: &str = "历史文件不可读，也没有可用的本机快照。原会话未改变。";
const SELECT: &str = "未找到唯一的本机会话。请刷新任务列表再选择。";
const CACHED: &str = "当前 Windows 登录无法打开原有本机笔记。";
const LIMIT: usize = 80 * 1024 * 1024;
const DDL: &str = "CREATE TABLE IF NOT EXISTS studio_checkpoints(thread TEXT PRIMARY KEY,stamp INTEGER NOT NULL,body BLOB NOT NULL)";
pub(crate) fn sid(raw: &str) -> String {
    Uuid::new_v5(
        &Uuid::NAMESPACE_OID,
        format!("studio1/thread/{raw}").as_bytes(),
    )
    .simple()
    .to_string()
}
pub(crate) fn valid(raw: &str) -> bool {
    raw.len() == 36
        && Uuid::parse_str(raw).is_ok_and(|v| v.hyphenated().to_string().eq_ignore_ascii_case(raw))
}

pub(crate) struct Record {
    pub id: String,
    pub tid: String,
    pub title: String,
    pub file: PathBuf,
    pub cwd: PathBuf,
    pub updated: u64,
}
fn records(sqlite: &Path) -> Result<Vec<Record>> {
    let file = sqlite.join("state_5.sqlite");
    safe::guard(sqlite)?;
    if safe::regular(&file)?.is_none() {
        return Ok(Vec::new());
    }
    let db = safe::open_db(&file, false)?;
    let cols = db
        .prepare("PRAGMA table_info(threads)")
        .map_err(|_| READ)?
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|_| READ)?
        .collect::<rusqlite::Result<HashSet<_>>>()
        .map_err(|_| READ)?;
    if !cols.contains("id") || !cols.contains("rollout_path") {
        return Err("会话索引缺少必要字段。");
    }
    let mut spawned = HashSet::new();
    if db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='thread_spawn_edges' AND type='table')",[],|r|r.get::<_,bool>(0)).map_err(|_|READ)?{
        let mut edges=db.prepare("SELECT child_thread_id FROM thread_spawn_edges WHERE parent_thread_id IS NOT NULL").map_err(|_|READ)?;
        for id in edges.query_map([],|r|r.get::<_,String>(0)).map_err(|_|READ)?{spawned.insert(id.map_err(|_|READ)?);}
    }
    // 插入 SQL 的列名完全来自固定清单，兼容尚未包含 name、attached_thread_parent_id 的索引。
    let fields = [
        "source",
        "updated_at",
        "cwd",
        "title",
        "name",
        "archived",
        "attached_thread_parent_id",
    ]
    .map(|f| if cols.contains(f) { f } else { "NULL" })
    .join(",");
    let mut stmt = db
        .prepare(&format!(
            "SELECT id,rollout_path,{fields} FROM threads WHERE rollout_path IS NOT NULL"
        ))
        .map_err(|_| READ)?;
    let mut rows = stmt.query([]).map_err(|_| READ)?;
    let mut result = Vec::new();
    while let Some(row) = rows.next().map_err(|_| READ)? {
        let value = |n: usize| row.get::<_, String>(n).unwrap_or_default();
        let id = value(0);
        let path = value(1);
        if !valid(&id)
            || path.is_empty()
            || spawned.contains(&id)
            || row.get::<_, i64>(7).unwrap_or(0) != 0
            || !value(8).is_empty()
        {
            continue;
        }
        let source = value(2).to_ascii_lowercase();
        if source.contains("subagent") || source.contains("internal") {
            continue;
        }
        let cwd = PathBuf::from(value(4));
        let name = value(6);
        let title = value(5);
        let display = if !name.is_empty() {
            name
        } else if !title.is_empty() {
            title
        } else {
            cwd.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("未命名")
                .to_string()
        };
        result.push(Record {
            tid: sid(&id),
            id,
            file: PathBuf::from(path),
            cwd,
            title: display,
            updated: row
                .get::<_, i64>(3)
                .unwrap_or_default()
                .max(0)
                .saturating_mul(1000) as u64,
        });
    }
    result.sort_by_key(|r| std::cmp::Reverse(r.updated));
    Ok(result)
}

pub(crate) fn select(sqlite: &Path, args: &Value) -> Result<Record> {
    let id = args["thread"].as_str().ok_or(SELECT)?;
    if !(8..=32).contains(&id.len())
        || !id
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    {
        return Err(SELECT);
    }
    let mut candidates = records(sqlite)?
        .into_iter()
        .filter(|r| r.tid.starts_with(id));
    let item = candidates.next().ok_or(SELECT)?;
    if candidates.next().is_some() {
        return Err(SELECT);
    }
    Ok(item)
}

#[derive(Deserialize)]
struct Stamp<'a> {
    v: u32,
    at: u64,
    thread: &'a str,
    role: &'a str,
    kind: &'a str,
    input: u64,
    #[serde(default)]
    incomplete: bool,
}
fn latest(dir: &Path, targets: &[Record], days: u64, now: u64) -> HashMap<String, (u64, u64)> {
    let mut latest = HashMap::new();
    let dir = dir.join("usage-v1");
    if targets.is_empty() || safe::guard(&dir).is_err() {
        return latest;
    }
    let Ok(files) = fs::read_dir(&dir) else {
        return latest;
    };
    let min = now.saturating_sub(days * 86400000);
    let desired: HashSet<&str> = targets.iter().map(|r| r.tid.as_str()).collect();
    let mut valid = Vec::new();
    for item in files.flatten() {
        let name = item.file_name().to_string_lossy().to_string();
        if !name.is_ascii()
            || name.len() != 55
            || !name.starts_with("usage-")
            || !name.ends_with(".jsonl")
            || !studio_archive::util::valid_sig(&name[17..49])
        {
            continue;
        }
        let Ok(day) = chrono::NaiveDate::parse_from_str(&name[6..16], "%Y-%m-%d") else {
            continue;
        };
        let Some(next) = day
            .succ_opt()
            .and_then(|d| d.and_hms_opt(0, 0, 0))
            .and_then(|d| d.and_local_timezone(chrono::Local).latest())
        else {
            continue;
        };
        if next.timestamp_millis() as u64 >= min {
            valid.push((day, item.path()));
        }
    }
    valid.sort_by_key(|(day, _)| std::cmp::Reverse(*day));
    let mut current_day = None;
    for (day, p) in valid {
        if current_day.is_some_and(|d| d != day) && latest.len() == desired.len() {
            break;
        }
        current_day = Some(day);
        let Ok(file) = safe::open_file(&p) else {
            continue;
        };
        let _ = stream_lines(file, 512 * 1024, |line| {
            let Some(line) = line else { return Ok(()) };
            let Ok(x) = serde_json::from_slice::<Stamp<'_>>(line) else {
                return Ok(());
            };
            if x.v != 1
                || x.role != "main"
                || x.at < min
                || x.at > now
                || x.kind == "background"
                || !desired.contains(x.thread)
            {
                return Ok(());
            }
            if latest.get(x.thread).is_none_or(|&(at, _)| x.at > at) {
                let input = if x.kind == "sample" && !x.incomplete {
                    x.input
                } else {
                    0
                };
                latest.insert(x.thread.to_owned(), (x.at, input));
            }
            Ok(())
        });
    }
    latest
}

fn hint(input: u64, at: u64, cfg: &Value, now: u64) -> Value {
    let minutes = now.saturating_sub(at) / 60000;
    let large = input
        >= cfg["resumeMinTokens"]
            .as_u64()
            .filter(|n| (1000..=10000000).contains(n))
            .unwrap_or(160000);
    let idle = minutes
        >= cfg["resumeIdleMinutes"]
            .as_u64()
            .filter(|n| (1..=43200).contains(n))
            .unwrap_or(180);
    json!({"minutes":minutes,"large":large,"idle":idle,"suggestLight":large&&idle,"expensive":large&&idle,"input":input,"at":at})
}
pub(crate) fn tasks(root: &Path, sqlite: &Path, context: &Path, args: &Value) -> Result<Value> {
    let cfg = safe::config(root)?;
    let enabled = cfg["checkpointResume"] != false;
    let text = args["search"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let mut rows = records(sqlite)?;
    if !text.is_empty() {
        rows.retain(|r| {
            r.tid[..12].contains(&text) || clean(&r.title, 102).to_lowercase().contains(&text)
        });
    }
    let size = rows.len();
    let total = size.div_ceil(12);
    let index = (args["page"].as_u64().unwrap_or(0) as usize).min(total.saturating_sub(1));
    let page = &rows[index * 12..size.min(index * 12 + 12)];
    let now = safe::time();
    let data = if enabled && cfg["usageStats"] != false {
        latest(
            context,
            page,
            cfg["usageRetentionDays"]
                .as_u64()
                .unwrap_or(60)
                .clamp(1, 365),
            now,
        )
    } else {
        HashMap::new()
    };
    let items: Vec<_> = page
        .iter()
        .map(|r| {
            let mut v = json!({"thread":r.tid[..12],"time":r.updated,"title":clean(&r.title,102)});
            if let Some(&(at, input)) = data.get(&r.tid)
                && input > 0
                && r.updated <= at + 300000
                && r.updated <= now
            {
                v["hint"] = hint(input, at.max(r.updated), &cfg, now);
            }
            v
        })
        .collect();
    Ok(
        json!({"items":items,"enabled":enabled,"size":size,"index":index,"total":total,"allowance":null}),
    )
}

fn stream_lines(
    reader: impl Read,
    limit: usize,
    mut visit: impl FnMut(Option<&[u8]>) -> Result<()>,
) -> Result<()> {
    let mut input = BufReader::with_capacity(256 * 1024, reader);
    let mut partial = Vec::new();
    let mut skip = false;
    loop {
        let data = input.fill_buf().map_err(|_| HISTORY)?;
        if data.is_empty() {
            break;
        }
        let n = data.len();
        let mut start = 0;
        for part in data.split_inclusive(|b| *b == b'\n') {
            let last = part.ends_with(b"\n");
            let chunk = if last { &part[..part.len() - 1] } else { part };
            if !skip {
                if partial.len() + chunk.len() > limit {
                    skip = true;
                    partial.clear();
                } else if last && partial.is_empty() {
                    visit(Some(chunk))?;
                } else {
                    partial.extend_from_slice(chunk);
                }
            }
            if last {
                if skip {
                    visit(None)?;
                } else if !partial.is_empty() {
                    visit(Some(&partial))?;
                }
                if partial.capacity() > 1024 * 1024 {
                    partial = Vec::new();
                } else {
                    partial.clear();
                }
                skip = false;
            }
            start += part.len();
        }
        debug_assert_eq!(n, start);
        input.consume(n);
    }
    if skip {
        visit(None)?;
    } else if !partial.is_empty() {
        visit(Some(&partial))?;
    }
    Ok(())
}

fn history(home: &Path, record: &Record, layout: bool) -> Result<Snapshot> {
    let home = home.canonicalize().map_err(|_| HISTORY)?;
    let mut roots = Vec::new();
    for d in ["sessions", "archived_sessions"] {
        let p = home.join(d);
        if safe::guard(&p).is_ok()
            && let Ok(root) = p.canonicalize()
        {
            roots.push(root);
        }
    }
    let mut names = vec![record.file.clone()];
    let file = record.file.to_string_lossy();
    if let Some(plain) = file.strip_suffix(".jsonl.zst") {
        names.push(PathBuf::from(format!("{plain}.jsonl")));
    } else if file.ends_with(".jsonl") {
        names.push(safe::with_suffix(&record.file, ".zst"));
    } else {
        return Err(HISTORY);
    }
    for _ in 0..2 {
        for path in &names {
            if !safe::local(path) || !path.parent().is_some_and(|p| safe::guard(p).is_ok()) {
                continue;
            }
            let Ok(resolved) = path.canonicalize() else {
                continue;
            };
            if !roots.iter().any(|root| resolved.starts_with(root)) {
                continue;
            }
            let Ok(file) = safe::open_file(&resolved) else {
                continue;
            };
            let input: Box<dyn Read> = if resolved.extension().is_some_and(|e| e == "zst") {
                let Ok(mut reader) = zstd::Decoder::new(file) else {
                    continue;
                };
                if reader.window_log_max(27).is_err() {
                    continue;
                }
                Box::new(reader)
            } else {
                Box::new(file)
            };
            let mut reader = Reader::new(&record.tid, layout);
            let ok = stream_lines(input, LIMIT, |line| {
                if let Some(raw) = line {
                    reader.accept(raw, &record.id, &record.cwd)?;
                } else {
                    reader.snapshot.invalid += 1;
                }
                Ok(())
            });
            if ok.is_ok() && reader.readable && reader.snapshot.state.at > 0 {
                return Ok(reader.snapshot);
            }
        }
    }
    Err(HISTORY)
}

fn store(context: &Path, record: &Record, data: Option<&Snapshot>) -> Result<Option<Snapshot>> {
    safe::directory(context)?;
    let key = VaultKey::open(context).map_err(|_| CACHED)?;
    let db = safe::open_db(&context.join("history.sqlite"), true)?;
    db.execute_batch(DDL).map_err(|_| CACHED)?;
    let aad = format!("checkpoint/{}", record.tid);
    if let Some(snapshot) = data {
        let blob = key.pack(snapshot, &aad).map_err(|_| CACHED)?;
        let tx = db.unchecked_transaction().map_err(|_| CACHED)?;
        tx.execute("INSERT INTO studio_checkpoints(thread,stamp,body) VALUES(?,?,?) ON CONFLICT(thread) DO UPDATE SET stamp=excluded.stamp,body=excluded.body WHERE excluded.stamp>=studio_checkpoints.stamp",rusqlite::params![record.tid,snapshot.state.at as i64,blob]).map_err(|_|CACHED)?;
        tx.execute("DELETE FROM studio_checkpoints WHERE thread NOT IN (SELECT thread FROM studio_checkpoints ORDER BY stamp DESC LIMIT 100)",[]).map_err(|_|CACHED)?;
        tx.commit().map_err(|_| CACHED)?;
        Ok(None)
    } else {
        let blob = db
            .query_row(
                "SELECT body FROM studio_checkpoints WHERE thread=? AND length(body)<=?",
                rusqlite::params![record.tid, 1024 * 1024],
                |row| row.get::<_, Vec<u8>>(0),
            )
            .optional()
            .map_err(|_| CACHED)?
            .ok_or(HISTORY)?;
        let mut snapshot: Snapshot = key.unpack(&blob, &aad).map_err(|_| CACHED)?;
        if snapshot.state.thread != record.tid
            || snapshot
                .last_confirmed
                .as_ref()
                .is_some_and(|prev| prev.thread != record.tid)
        {
            return Err(CACHED);
        }
        snapshot.cached = true;
        Ok(Some(snapshot))
    }
}

pub(crate) fn preview(
    root: &Path,
    home: &Path,
    context: &Path,
    record: &Record,
    args: &Value,
    layout: bool,
) -> Result<Value> {
    let cfg = safe::config(root)?;
    if cfg["checkpointResume"] == false {
        return Err("精简续接已关闭，仍可完整打开原会话。");
    }
    let (snapshot, persisted) = match history(home, record, layout) {
        Ok(data) => {
            let saved = store(context, record, Some(&data)).is_ok();
            (data, saved)
        }
        Err(_) => (store(context, record, None)?.ok_or(HISTORY)?, true),
    };
    let previous = snapshot.state.interrupted && snapshot.last_confirmed.is_some();
    let confirmed = args["confirmed"] == true;
    if confirmed && !previous {
        return Err("没有可用的上次完整记录。");
    }
    let note = notes::render(&snapshot, confirmed)?;
    let digest = safe::hash(format!("{}\0{note}", record.tid));
    let mut v = hint(snapshot.state.input, snapshot.state.at, &cfg, safe::time());
    v["thread"] = json!(record.tid[..12]);
    v["noteBytes"] = json!(note.len());
    v["note"] = json!(note);
    v["digest"] = json!(digest);
    v["previous"] = json!(previous);
    v["confirmed"] = json!(confirmed);
    v["interrupted"] = json!(snapshot.state.interrupted);
    v["cached"] = json!(snapshot.cached);
    v["persisted"] = json!(persisted);
    v["allowance"] = Value::Null;
    if layout {
        notes::preview_layout(&snapshot, confirmed, &note, &mut v);
    }
    Ok(v)
}
