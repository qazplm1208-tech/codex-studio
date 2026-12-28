//! 随桌面应用存活的本地时钟。被动检查不联网。主动请求由界面授权、额度保护和数据库租约共同约束。
use crate::{
    App, Res, V, digest, flag,
    history::{self, valid_model, valid_tier},
    id, json, key, millis, mkdir, normalized, now, plain,
    routes::{self, DAY},
    string,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::Duration,
};
// 单个桌面宿主只启动一个维护时钟。跨进程仍通过原有本机租约排重。
pub fn start_desktop_clock(ctx: App) {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(move || {
        let _ = std::thread::Builder::new()
            .name("studio-maintenance".into())
            .spawn(move || {
                std::thread::sleep(Duration::from_millis(9500));
                let mut seen = false;
                loop {
                    release_view();
                    let _ = periodic(&ctx, now());
                    let _ = crate::memory::tick(&ctx, &mut seen);
                    std::thread::sleep(Duration::from_secs(60));
                }
            });
    });
}

const REV: &str = "studio-tasks-v2";
const MIN: i64 = 60000;
const MESSAGE: &str = "路由存储暂时不可用。";
pub fn watch(s: &V) -> bool {
    flag(&s["usageStats"]) && flag(&s["routeMonitor"])
}
fn checked_path(ctx: &App, dir: &Path) -> Res<PathBuf> {
    let name = format!("{}.sqlite", &digest(normalized(&ctx.home))[..24]);
    for ext in ["", "-wal", "-shm", "-journal"] {
        let f = dir.join(format!("{name}{ext}"));
        if f.exists() && (!plain(&f) || history::file_change(&f).is_none()) {
            return Err("路由记录路径异常。".into());
        }
    }
    Ok(dir.join(name))
}
fn db(ctx: &App) -> Res<Connection> {
    let dir = ctx.live().join("routing-v1");
    mkdir(&dir)?;
    let conn = Connection::open(checked_path(ctx, &dir)?).map_err(|_| MESSAGE)?;
    conn.execute_batch("PRAGMA trusted_schema=OFF;PRAGMA busy_timeout=800;PRAGMA journal_mode=WAL;PRAGMA synchronous=NORMAL;
 CREATE TABLE IF NOT EXISTS marks(k TEXT PRIMARY KEY,v TEXT NOT NULL) WITHOUT ROWID;
 CREATE TABLE IF NOT EXISTS samples(id TEXT PRIMARY KEY,at INTEGER NOT NULL,scheduled INTEGER NOT NULL,model TEXT NOT NULL,effort TEXT NOT NULL,seed INTEGER NOT NULL,version TEXT NOT NULL,reply TEXT) WITHOUT ROWID;
 CREATE INDEX IF NOT EXISTS samples_date ON samples(at);").map_err(|_|MESSAGE)?;
    Ok(conn)
}
fn get(c: &Connection, k: &str) -> V {
    c.query_row(
        "SELECT v FROM marks WHERE k=? AND length(v)<8192",
        [k],
        |r| r.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
    .and_then(|s| serde_json::from_str(&s).ok())
    .unwrap_or(V::Null)
}
fn set(c: &Connection, k: &str, v: &V) -> Res<()> {
    c.execute(
        "INSERT OR REPLACE INTO marks(k,v) VALUES(?,?)",
        params![k, v.to_string()],
    )
    .map(|_| ())
    .map_err(|_| MESSAGE.into())
}
fn tx<T>(ctx: &App, op: impl FnOnce(&Connection) -> Res<T>) -> Res<T> {
    let mut c = db(ctx)?;
    let txn = c
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| MESSAGE)?;
    let r = op(&txn)?;
    txn.commit().map_err(|_| MESSAGE)?;
    Ok(r)
}
pub fn mark(ctx: &App, k: &str) -> V {
    if !ctx.live().join("routing-v1").is_dir() {
        return V::Null;
    }
    db(ctx).ok().map(|c| get(&c, k)).unwrap_or_default()
}
// 只读取已有路由库。区分确实没有数据和无法判定，不能把查询失败当作没有计划。
fn settings_db(ctx: &App) -> Res<Option<Connection>> {
    let dir = ctx.live().join("routing-v1");
    if !dir.try_exists().map_err(|_| MESSAGE)? {
        return Ok(None);
    }
    crate::guard(&dir)?;
    let path = checked_path(ctx, &dir)?;
    if !path.try_exists().map_err(|_| MESSAGE)? {
        return Ok(None);
    }
    let conn = history::open_ro(&path)?;
    conn.busy_timeout(Duration::ZERO).map_err(|_| MESSAGE)?;
    Ok(Some(conn))
}
/// 设置页只显示上次整理记录。库被占用时不等锁，下次读页再取。
pub(crate) fn settings_memory(ctx: &App) -> V {
    settings_db(ctx)
        .ok()
        .flatten()
        .map(|c| get(&c, "memoryLast"))
        .unwrap_or_default()
}
pub fn replace_mark(ctx: &App, k: &str, apply: impl FnOnce(&V) -> Option<V>) -> Res<bool> {
    tx(ctx, |db| {
        let old = get(db, k);
        if let Some(x) = apply(&old) {
            set(db, k, &x)?;
            return Ok(true);
        }
        Ok(false)
    })
}
fn trim(c: &Connection, s: &V, time: i64) -> Res<()> {
    let days = millis(&s["usageRetentionDays"]).clamp(1, 365);
    c.execute(
        "UPDATE samples SET reply=? WHERE reply IS NULL AND at<=?",
        params![r#"{"ok":false,"reason":"interrupted"}"#, time - 3 * MIN],
    )
    .map_err(|_| MESSAGE)?;
    c.execute("DELETE FROM samples WHERE at<?", [time - days * DAY])
        .map_err(|_| MESSAGE)?;
    c.execute("DELETE FROM samples WHERE id IN(SELECT id FROM samples ORDER BY at DESC LIMIT -1 OFFSET 4096)",[]).map_err(|_|MESSAGE)?;
    Ok(())
}
fn safe_notice(reason: &str) -> &'static str {
    match reason {
        "quota" => "额度保护状态变化，请刷新并重新确认。",
        "config" => "无法读取本机配置。",
        "input" => "抽测参数无效。",
        "model" => "此型号或推理强度不受支持。",
        "subscription_only" => "仅支持官方 ChatGPT 订阅通道。",
        "login" => "请先在原版窗口确认订阅登录状态。",
        "policy" => "当前策略不允许此请求。",
        "limit" => "订阅额度或服务频率受限。",
        "timeout" => "请求超时，不计为低分。",
        "transport" => "网络连接未完成，不计为低分。",
        "unsupported" => "所选模型或请求参数不可用。",
        "routing" => "无法确认订阅的工作区路由。",
        "server" => "服务暂时不可用。",
        "runtime" => "内置抽测组件无法启动。",
        "interrupted" => "抽测未完整返回，不计分。",
        "format" => "回答格式不完整，不计分。",
        "incomplete" => "没有完整响应，不计分。",
        "changed" => "选择已改变，请重新确认模型和强度。",
        _ => "本次抽测未成功。",
    }
}
fn evaluate(mut results: Vec<V>, threshold: i64) -> V {
    results.sort_by(|a, b| {
        a["left"]
            .as_f64()
            .partial_cmp(&b["left"].as_f64())
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| millis(&b["at"]).cmp(&millis(&a["at"])))
    });
    let low = threshold > 0
        && results
            .first()
            .is_some_and(|v| v["left"].as_f64().unwrap_or(101.) <= threshold as f64);
    json!({"threshold":threshold,"low":low,"blocked":threshold>0&&(results.is_empty()||low),"current":results.first(),"windows":results})
}
fn collect_quota(w: &V, at: i64, time: i64, windows: &mut HashMap<String, V>) {
    let minutes = millis(&w["minutes"]);
    let mode = string(&w["kind"]);
    let reset = w["reset"].as_i64();
    if !matches!(mode, "primary" | "secondary")
        || !(1..=527040).contains(&minutes)
        || time - at >= minutes * MIN
        || reset.is_some_and(|v| v <= time)
    {
        return;
    }
    let Some(used) = w["used"].as_f64().filter(|x| (0.0..=100.0).contains(x)) else {
        return;
    };
    let left = ((100.0 - used) * 100.).round() / 100.;
    let prev = windows.entry(format!("{mode}/{minutes}")).or_default();
    if millis(&prev["at"]) < at
        || millis(&prev["at"]) == at && prev["left"].as_f64().unwrap_or(101.) > left
    {
        *prev = json!({"at":at,"kind":mode,"minutes":minutes,"left":left,"reset":reset})
    }
}
// 只解析近期文件尾部有额度的行。目录标识为单向匿名值，不读取用户身份或凭据。
pub fn quota(ctx: &App, s: &V, time: i64) -> V {
    let floor = millis(&s["quotaFloor"]).clamp(0, 100);
    if !flag(&s["usageStats"]) {
        return evaluate(vec![], floor);
    }
    let expected = key("home", &normalized(&ctx.home));
    let mut map = HashMap::new();
    let mut files = history::usage_files(ctx, time - DAY, time + 1);
    files.sort_by_cached_key(|p| std::cmp::Reverse(p.metadata().and_then(|v| v.modified()).ok()));
    for f in files.iter().take(32) {
        let Ok(mut handle) = File::open(f) else {
            continue;
        };
        let Ok(length) = handle.metadata().map(|m| m.len()) else {
            continue;
        };
        let mut bytes = Vec::with_capacity(65536);
        if handle
            .seek(SeekFrom::Start(length.saturating_sub(65536)))
            .is_err()
            || handle.take(65536).read_to_end(&mut bytes).is_err()
        {
            continue;
        }
        for raw in bytes
            .split(|b| *b == b'\n')
            .skip(usize::from(length > 65536))
        {
            if memchr::memmem::find(raw, b"\"quota\"").is_none() {
                continue;
            }
            #[derive(serde::Deserialize)]
            struct Record {
                v: u8,
                quota: V,
            }
            let Ok(rec) = serde_json::from_slice::<Record>(raw) else {
                continue;
            };
            let q = rec.quota;
            let at = millis(&q["at"]);
            if rec.v != 1 || q["scope"] != expected || at < time - DAY || at > time + 30000 {
                continue;
            }
            if let Some(items) = q["windows"].as_array() {
                for w in items.iter().take(2) {
                    collect_quota(w, at, time, &mut map)
                }
            }
        }
    }
    evaluate(map.into_values().collect(), floor)
}
fn permits(value: &V, scheduled: bool, ack: &str) -> bool {
    !flag(&value["blocked"])
        || !scheduled
            && ack
                == if flag(&value["low"]) {
                    "low"
                } else {
                    "unknown"
                }
}
pub fn warning(v: &V) -> String {
    if !flag(&v["blocked"]) {
        return String::new();
    }
    if v["current"].is_null() {
        return "未取得有效的近期额度快照，自动抽测将暂停。".into();
    }
    format!(
        "最近的额度快照剩余 {}%，已达到 {}% 保护线，暂停自动抽测。",
        v["current"]["left"].as_f64().unwrap_or(0.),
        millis(&v["threshold"])
    )
}
fn tick_key(s: &V) -> String {
    format!(
        "{}/{}/{}",
        string(&s["probeModel"]),
        string(&s["probeEffort"]),
        millis(&s["probeEveryMinutes"])
    )
}
fn armed(s: &V, at: i64) -> V {
    json!({"key":tick_key(s),"next":at+millis(&s["probeEveryMinutes"])*MIN})
}
fn no_probe_schedule(ctx: &App) -> bool {
    match settings_db(ctx) {
        Ok(None) => true,
        Ok(Some(c)) => c
            .query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM marks WHERE k='active' AND v IS NOT 'null')",
                [],
                |row| row.get(0),
            )
            .unwrap_or(false),
        Err(_) => false,
    }
}
pub fn rearm(ctx: &App, old: &V, s: &V, at: i64) -> Res<()> {
    if [
        "autoProbe",
        "probeEveryMinutes",
        "probeModel",
        "probeEffort",
        "usageStats",
        "routeMonitor",
    ]
    .iter()
    .all(|k| s[*k] == old[*k])
    {
        return Ok(());
    }
    // 旧版本或外部修改可能留下已到期的计划。只有确认原本就没有计划才免写空值。
    if old["autoProbe"] == false && s["autoProbe"] == false && no_probe_schedule(ctx) {
        return Ok(());
    }
    let next = if watch(s) && flag(&s["autoProbe"]) {
        armed(s, at)
    } else {
        V::Null
    };
    tx(ctx, |c| set(c, "active", &next))
}
pub fn brief(ctx: &App, s: &V) -> V {
    if !watch(s) {
        return V::Null;
    }
    let m = mark(ctx, "scheduled");
    let age = now() - millis(&m["at"]);
    if !(0..=DAY).contains(&age) {
        return V::Null;
    }
    let mut out = json!({});
    for k in [
        "at",
        "known",
        "total",
        "header",
        "lower",
        "conflict",
        "mismatch",
        "tierChanged",
    ] {
        out[k] = json!(m[k].as_u64().unwrap_or(0))
    }
    out
}
fn metadata(report: &V, params: &V, time: i64, automatic: bool) -> V {
    let mut v = json!({"at":time,"range":report["range"],"role":params["role"].as_str().unwrap_or("all"),"model":params["model"],"automatic":automatic});
    for k in [
        "known",
        "total",
        "header",
        "lower",
        "conflict",
        "mismatch",
        "tierChanged",
    ] {
        v[k] = report["all"][k].clone()
    }
    v
}
fn today(time: i64) -> i64 {
    let d = chrono::DateTime::from_timestamp_millis(time)
        .unwrap_or_default()
        .with_timezone(&chrono::Local);
    history::midnight(d.date_naive()).unwrap_or(time)
}
pub fn summary(ctx: &App, s: &V, time: i64) -> Res<V> {
    let current = quota(ctx, s, time);
    let conn = db(ctx)?;
    let last = get(&conn, "scan");
    let tick = get(&conn, "scheduled");
    let activator = get(&conn, "active");
    let mut stmt=conn.prepare("SELECT at,scheduled,model,effort,seed,reply FROM samples WHERE at>=? AND version=? AND (reply IS NULL OR length(reply)<=16384) ORDER BY at DESC LIMIT 4096").map_err(|_|MESSAGE)?;
    let mut rows = stmt
        .query(params![
            time - millis(&s["usageRetentionDays"]).clamp(1, 365) * DAY,
            REV
        ])
        .map_err(|_| MESSAGE)?;
    let mut recent = vec![];
    let (
        mut count,
        mut scheduled,
        mut input,
        mut output,
        mut read,
        mut total,
        mut others,
        mut changed,
    ) = (0, 0, 0u64, 0u64, 0u64, 0u64, 0, 0);
    let day = today(time);
    let mut running = false;
    while let Some(row) = rows.next().map_err(|_| MESSAGE)? {
        let at = row.get::<_, i64>(0).unwrap_or_default();
        let automatic = row.get::<_, i64>(1).unwrap_or(0) != 0;
        let model = row.get::<_, String>(2).unwrap_or_default();
        let effort = row.get::<_, String>(3).unwrap_or_default();
        let seed = row.get::<_, u32>(4).unwrap_or(0);
        let raw = row.get::<_, String>(5).ok();
        let reply = raw
            .as_deref()
            .and_then(|v| serde_json::from_str::<V>(v).ok())
            .unwrap_or_default();
        let pending = raw.is_none() && at > time - 3 * MIN;
        running |= pending;
        if at >= day {
            count += 1;
            scheduled += i32::from(automatic);
            let part = |k: &str| {
                reply["usage"][k]
                    .as_u64()
                    .filter(|v| *v < 1 << 44)
                    .unwrap_or(0)
            };
            input += part("input");
            output += part("output");
            read += part("cached");
            total += part("total")
        }
        if s["probeModel"] != model || s["probeEffort"] != effort {
            others += 1;
            continue;
        }
        let status = if pending {
            Some("正在抽测…")
        } else if raw.is_none() {
            Some(safe_notice("interrupted"))
        } else {
            reply["reason"].as_str().map(safe_notice)
        };
        let mut v = json!({"at":at,"scheduled":automatic,"model":model,"effort":effort,"seed":seed,"ok":flag(&reply["ok"]),
     "grade":reply["grade"],"usage":reply["usage"],"route":reply["route"],"reason":status});
        if flag(&reply["ok"])
            && let Some(code) = routes::changed(&v, s)
        {
            v["changed"] = json!(code);
            changed += 1
        }
        recent.push(v);
    }
    let trend = routes::trend(&recent);
    recent.truncate(96);
    let auto = flag(&s["autoProbe"]) && watch(s);
    let next = if auto && activator["key"] == tick_key(s) {
        activator["next"].clone()
    } else {
        V::Null
    };
    let interval = millis(&s["routeIntervalMinutes"]);
    Ok(
        json!({"last":last,"allowance":current,"enabled":watch(s),"nextScan":tick["at"].as_i64().map(|v|v.saturating_add(interval*MIN)),
    "interval":interval,"model":s["probeModel"],"effort":s["probeEffort"],"lowerModel":s["lowerModel"],"scheduled":auto,
    "every":s["probeEveryMinutes"],"dailyLimit":s["probeDailyLimit"],"next":next,"running":running,
    "today":{"count":count,"scheduled":scheduled,"input":input,"read":read,"output":output,"total":total},"trend":trend,"changed":changed,
    "samples":recent,"revision":REV,"others":others}),
    )
}
// 仅保留最近一份匿名聚合，不缓存整份 JSONL。写入、重命名、时间桶翻转或时钟回拨即失效。
// 同一进程连续只读查询最多复用 3 秒；页面内切图最多 30 秒。手动检测始终走全量核对。
struct View {
    key: String,
    stamp: std::time::Instant,
    from: i64,
    until: i64,
    signature: Vec<(std::path::PathBuf, u64, String)>,
    report: V,
}
static LAST: std::sync::Mutex<Option<View>> = std::sync::Mutex::new(None);
pub fn release_view() {
    if let Ok(mut slot) = LAST.try_lock()
        && slot
            .as_ref()
            .is_some_and(|v| v.stamp.elapsed() > Duration::from_secs(4))
    {
        *slot = None
    }
}
fn identity(ctx: &App, time: i64, span: i64) -> Option<Vec<(std::path::PathBuf, u64, String)>> {
    let files = history::usage_files(ctx, time - span, time + 1);
    if files.len() > 160 {
        return None;
    }
    files
        .into_iter()
        .map(|p| {
            let size = p.metadata().ok()?.len();
            let stamp = history::file_change(&p)?;
            Some((p, size, stamp))
        })
        .collect()
}
pub fn scan(ctx: &App, args: &V, manual: bool) -> Res<V> {
    scan_for_view(ctx, args, manual, false)
}
pub fn scan_for_view(ctx: &App, args: &V, manual: bool, reuse: bool) -> Res<V> {
    let s = ctx.config()?;
    let time = now();
    if !watch(&s) {
        return Ok(json!({"status":{"enabled":false},"report":null}));
    }
    let key = digest(format!(
        "{:?}/{:?}/{:?}/{s}/{args}",
        ctx.root, ctx.store, ctx.home
    ));
    let span = routes::span(args["range"].as_str().unwrap_or("24h"))?.0;
    let signature = identity(ctx, time, span);
    let cached = if !manual && signature.is_some() {
        let slot = LAST.lock().unwrap_or_else(|e| e.into_inner());
        slot.as_ref()
            .filter(|v| {
                v.key == key
                    && v.stamp.elapsed() < Duration::from_secs(if reuse { 30 } else { 3 })
                    && time >= v.from
                    && time < v.until
                    && signature.as_ref() == Some(&v.signature)
            })
            .map(|v| (v.report.clone(), time - v.from))
    } else {
        None
    };
    let report = if let Some((mut x, shift)) = cached {
        x["now"] = json!(time);
        x["start"] = json!(time - span);
        x["all"]["at"] = json!(time - span);
        for b in x["buckets"].as_array_mut().into_iter().flatten() {
            b["at"] = json!(millis(&b["at"]) + shift)
        }
        x
    } else {
        let (value, until) = routes::inspect_until(ctx, &s, args, time, false)?;
        if manual {
            tx(ctx, |c| {
                set(c, "scan", &metadata(&value, args, time, false))
            })?
        }
        let cacheable = millis(&value["unread"]) == 0
            && signature.is_some()
            && signature == identity(ctx, time, span);
        let mut slot = LAST.lock().unwrap_or_else(|e| e.into_inner());
        *slot = if cacheable {
            signature.map(|signature| View {
                key,
                stamp: std::time::Instant::now(),
                from: time,
                until,
                signature,
                report: value.clone(),
            })
        } else {
            None
        };
        value
    };
    let mut result = json!({"status":summary(ctx,&s,time)?});
    result["report"] = report;
    Ok(result)
}

fn error(code: &str) -> V {
    json!({"ok":false,"reason":code})
}
fn sanitize(reply: V, run: &V) -> V {
    if !flag(&reply["ok"])
        || !flag(&reply["sent"])
        || reply["model"] != run["model"]
        || reply["effort"] != run["effort"]
        || reply["seed"] != run["seed"]
        || reply["revision"] != REV
    {
        let reason = string(&reply["reason"]);
        return error(if safe_notice(reason) == "本次抽测未成功。" {
            "interrupted"
        } else {
            reason
        });
    }
    let u = &reply["usage"];
    let mut usage = V::Null;
    if ["input", "output", "cached", "reasoning", "total"]
        .iter()
        .all(|k| u[*k].as_u64().is_some_and(|n| n < 1 << 44))
        && millis(&u["cached"]) <= millis(&u["input"])
    {
        usage = json!({"input":u["input"],"output":u["output"],"cached":u["cached"],"reasoning":u["reasoning"],"total":u["total"]})
    }
    let grade = reply["grade"]["blocks"]
        .as_array()
        .filter(|g| g.len() == 4 && g.iter().all(|v| v.as_u64().is_some_and(|n| n <= 2)))
        .map(|g| {
            let n = g.iter().map(millis).sum::<i64>();
            json!({"blocks":g,"correct":n,"max":8,"score":n as f64*12.5})
        });
    let mut signal = V::Null;
    let r = &reply["route"];
    if r["v"] == 1 {
        signal = json!({"v":1,"conflict":flag(&r["conflict"]),"completed":flag(&r["completed"]),"reused":flag(&r["reused"])});
        for k in ["requested", "header", "body", "connection"] {
            signal[k] = json!(r[k].as_str().filter(|v| valid_model(v)))
        }
        for k in ["requestedTier", "reportedTier"] {
            signal[k] = json!(r[k].as_str().filter(|v| valid_tier(v)))
        }
        for k in [
            "firstEventMs",
            "firstOutputMs",
            "firstTextMs",
            "elapsedMs",
            "durationMs",
            "attempts",
            "streams",
        ] {
            signal[k] = json!(routes::timing(&r[k]))
        }
        signal["transport"] = json!(
            r["transport"]
                .as_str()
                .filter(|v| matches!(*v, "ws" | "http"))
        );
        signal["endStatus"] = json!(r["endStatus"].as_str().filter(|v| matches!(
            *v,
            "completed" | "interrupted" | "failed" | "incomplete" | "unobserved"
        )));
    }
    json!({"ok":grade.is_some(),"grade":grade,"usage":usage,"route":signal,"reason":grade.is_none().then_some("format")})
}
fn send(ctx: &App, s: &V, run: &V, auto: bool, ack: &str) -> Res<V> {
    let exe = ctx.validated_service(false)?;
    let fresh = ctx.config()?;
    if !watch(&fresh) || auto && !flag(&fresh["autoProbe"]) || tick_key(s) != tick_key(&fresh) {
        return Ok(error("changed"));
    }
    if !permits(&quota(ctx, &fresh, now()), auto, ack) {
        return Ok(error("quota"));
    }
    let mut cmd = crate::command(&exe);
    cmd.arg("studio-quality-check")
        .current_dir(&ctx.root)
        .env_clear()
        .env("CODEX_HOME", &ctx.home);
    for key in [
        "USERPROFILE",
        "SystemRoot",
        "WINDIR",
        "SystemDrive",
        "LOCALAPPDATA",
        "APPDATA",
        "PROGRAMFILES",
        "PROGRAMDATA",
        "USERNAME",
        "TEMP",
        "TMP",
        "HOMEDRIVE",
        "HOMEPATH",
    ] {
        if let Some(v) = std::env::var_os(key) {
            cmd.env(key, v);
        }
    }
    if let Some(system) = std::env::var_os("SystemRoot") {
        cmd.env("PATH", Path::new(&system).join("System32"));
    }
    let input = json!({"mode":"run","consent":"subscription-synthetic-v1","seed":run["seed"],"model":run["model"],"effort":run["effort"]});
    let (success, data) = crate::output(
        &mut cmd,
        Duration::from_secs(123),
        16384,
        Some(input.to_string().into_bytes()),
    )?;
    if !success {
        return Ok(error("runtime"));
    }
    Ok(sanitize(crate::parse_json(&data)?, run))
}
fn reserve(ctx: &App, s: &V, args: &V, auto: bool, time: i64) -> Res<Option<V>> {
    if !watch(s) {
        if auto {
            return Ok(None);
        }
        return Err("请先开启后台用量和路由观测。".into());
    }
    if !auto {
        if !flag(&args["accept"]) {
            return Err("主动抽测需要确认使用订阅额度。".into());
        }
        if args["model"] != s["probeModel"] || args["effort"] != s["probeEffort"] {
            return Err(safe_notice("changed").into());
        }
        let guard = quota(ctx, s, time);
        if !permits(&guard, false, string(&args["quotaAck"])) {
            return Err(warning(&guard) + "请重新确认本次订阅用量。");
        }
    }
    // 只有计时器确实到点才读取额度，磁盘扫描在 SQLite 写事务外执行。
    let guard = if auto {
        let marked = mark(ctx, "active");
        if marked["key"] == tick_key(s) && marked["next"].as_i64().is_some_and(|v| time >= v) {
            Some(quota(ctx, s, time))
        } else {
            None
        }
    } else {
        None
    };
    tx(ctx, |db| {
        trim(db, s, time)?;
        if auto {
            let old = get(db, "active");
            if !flag(&s["autoProbe"]) {
                if !old.is_null() {
                    set(db, "active", &V::Null)?
                }
                return Ok(None);
            }
            if old["key"] != tick_key(s) || !old["next"].is_i64() {
                set(db, "active", &armed(s, time))?;
                return Ok(None);
            }
            if time < millis(&old["next"]) || guard.is_none() {
                return Ok(None);
            }
            set(db, "active", &armed(s, time))?;
            let n: i64 = db
                .query_row(
                    "SELECT count(*) FROM samples WHERE scheduled=1 AND at>=?",
                    [today(time)],
                    |r| r.get(0),
                )
                .map_err(|_| MESSAGE)?;
            if n >= millis(&s["probeDailyLimit"])
                || guard.as_ref().is_none_or(|v| flag(&v["blocked"]))
            {
                return Ok(None);
            }
        }
        let busy: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM samples WHERE reply IS NULL OR at>?)",
                [time - 15000],
                |r| r.get(0),
            )
            .map_err(|_| MESSAGE)?;
        if busy {
            if auto {
                return Ok(None);
            }
            return Err("已有抽测正在运行或刚结束。".into());
        }
        let run = id();
        let seed = (uuid::Uuid::new_v4().as_u128() >> 96) as u32;
        db.execute(
            "INSERT INTO samples(id,at,scheduled,model,effort,seed,version) VALUES (?,?,?,?,?,?,?)",
            params![
                run,
                time,
                auto,
                string(&s["probeModel"]),
                string(&s["probeEffort"]),
                seed,
                REV
            ],
        )
        .map_err(|_| MESSAGE)?;
        Ok(Some(
            json!({"id":run,"seed":seed,"model":s["probeModel"],"effort":s["probeEffort"]}),
        ))
    })
}
pub fn probe(ctx: &App, args: &V, auto: bool, time: i64) -> Res<V> {
    let s = ctx.config()?;
    let Some(run) = reserve(ctx, &s, args, auto, time)? else {
        return Ok(V::Null);
    };
    let reply =
        send(ctx, &s, &run, auto, string(&args["quotaAck"])).unwrap_or_else(|_| error("runtime"));
    let latest = ctx.config()?;
    tx(ctx, |c| {
        if watch(&latest) {
            c.execute(
                "UPDATE samples SET reply=? WHERE id=?",
                params![reply.to_string(), string(&run["id"])],
            )
        } else {
            c.execute("DELETE FROM samples WHERE id=?", [string(&run["id"])])
        }
        .map_err(|_| MESSAGE)?;
        Ok(())
    })?;
    Ok(
        json!({"ok":reply["ok"],"grade":reply["grade"],"reason":reply["reason"].as_str().map(safe_notice),"usage":reply["usage"]}),
    )
}
pub fn periodic(ctx: &App, time: i64) -> Res<()> {
    let cfg = ctx.config()?;
    if !watch(&cfg) {
        return Ok(());
    }
    let owner = id();
    let due = tx(ctx, |c| {
        let at = millis(&get(c, "scheduled")["at"]);
        let lease = millis(&get(c, "lock")["until"]);
        if time >= at && time - at < millis(&cfg["routeIntervalMinutes"]) * MIN
            || lease > time && lease <= time + 4 * MIN
        {
            return Ok(false);
        }
        set(c, "lock", &json!({"owner":owner,"until":time+3*MIN}))?;
        trim(c, &cfg, time)?;
        Ok(true)
    })?;
    if due {
        let params = json!({"range":"24h","role":"all"});
        let result = routes::inspect(ctx, &cfg, &params, time, true);
        let fresh = ctx.config().ok();
        tx(ctx, |c| {
            if get(c, "lock")["owner"] != owner {
                return Ok(());
            }
            if let Ok(r) = result
                && fresh.as_ref().is_some_and(watch)
            {
                let v = metadata(&r, &params, time, true);
                set(c, "scheduled", &v)?;
                if millis(&get(c, "scan")["at"]) <= time {
                    set(c, "scan", &v)?
                }
            }
            set(c, "lock", &V::Null)
        })?;
    }
    if flag(&cfg["autoProbe"]) {
        probe(ctx, &V::Null, true, time)?;
    } else if due {
        replace_mark(ctx, "active", |x| (!x.is_null()).then_some(V::Null))?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn settings_reads_only_the_visible_record_without_creating_a_route_database() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_owned();
        let app = App {
            root: root.clone(),
            store: root.join("data"),
            local: root.clone(),
            home: root.join("home"),
            sqlite: root,
        };
        crate::save(app.prefs(), &json!({"autoProbe":false,"usageStats":true})).unwrap();
        let dir = app.live().join("routing-v1");
        mkdir(&dir).unwrap();
        let view = || crate::page::render(&app, "settings", &json!({})).unwrap();
        let empty = view();
        assert_eq!(string(&empty["html"]).matches("class=\"row\"").count(), 41);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let c = db(&app).unwrap();
        // 保持写连接打开，验证尚未回写主库的 WAL 中也能读到刚提交的记录。
        set(&c, "scheduled", &json!({"at":now(),"known":2,"total":3})).unwrap();
        set(
            &c,
            "memoryLast",
            &json!({"state":"trimmed","at":now(),"trimmed":999,"unknown":"不显示的字段"}),
        )
        .unwrap();
        let page = view();
        let html = string(&page["html"]);
        assert!(html.contains("上次空闲内存整理") && html.contains("2 个进程"));
        assert!(!html.contains("不显示的字段") && !html.contains("2 / 3 条有返回标识"));
        let full = crate::operations::call(&app, "studio_settings_read", &json!({})).unwrap();
        assert!(full["layout"].to_string().contains("2 / 3 条有返回标识"));
        assert_eq!(full["memory"]["trimmed"], 2);
        c.execute_batch("PRAGMA journal_mode=DELETE;BEGIN EXCLUSIVE;")
            .unwrap();
        assert_eq!(view(), empty);
        let saved = crate::operations::call(
            &app,
            "studio_settings_update",
            &json!({"set":{"dynamicBudget":false}}),
        )
        .unwrap();
        assert_eq!(saved["values"]["dynamicBudget"], false);
        assert_eq!(app.config().unwrap()["dynamicBudget"], false);
        c.execute_batch("ROLLBACK").unwrap();
        assert!(string(&view()["html"]).contains("上次空闲内存整理"));
    }
    #[test]
    fn disabled_probes_skip_only_a_confirmed_empty_schedule() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_owned();
        let app = App {
            root: root.clone(),
            store: root.join("data"),
            local: root.clone(),
            home: root.join("home"),
            sqlite: root,
        };
        crate::save(app.prefs(), &json!({"autoProbe":false})).unwrap();
        let update = |set: V| {
            crate::operations::call(&app, "studio_settings_update", &json!({"set":set})).unwrap()
        };
        update(json!({"routeMonitor":false}));
        assert!(!app.live().join("routing-v1").exists());
        let c = db(&app).unwrap();
        let raw = || {
            c.query_row("SELECT v FROM marks WHERE k='active'", [], |r| r.get::<_, String>(0))
                .optional()
                .unwrap()
        };
        c.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(no_probe_schedule(&app));
        update(json!({"routeMonitor":true}));
        assert!(raw().is_none());
        c.execute_batch("ROLLBACK").unwrap();
        set(&c, "active", &V::Null).unwrap();
        assert!(no_probe_schedule(&app));

        // 模拟旧程序或外部修改遗留的到期计划，重新打开后不能立刻发出抽测。
        let stale = armed(&app.config().unwrap(), now() - DAY);
        set(&c, "active", &stale).unwrap();
        assert!(!no_probe_schedule(&app));
        update(json!({"dynamicBudget":false}));
        assert_eq!(get(&c, "active"), stale);
        update(json!({"routeMonitor":false}));
        assert_eq!(raw().as_deref(), Some("null"));
        c.execute("UPDATE marks SET v='{' WHERE k='active'", []).unwrap();
        assert!(!no_probe_schedule(&app));
        update(json!({"routeMonitor":true}));
        assert_eq!(raw().as_deref(), Some("null"));
        c.execute_batch("PRAGMA journal_mode=DELETE;BEGIN EXCLUSIVE;").unwrap();
        assert!(!no_probe_schedule(&app));
        c.execute_batch("ROLLBACK").unwrap();
        let before = now();
        update(json!({"autoProbe":true,"probeEveryMinutes":30}));
        assert!(millis(&get(&c, "active")["next"]) >= before + 30 * MIN);
        update(json!({"autoProbe":false}));
        assert_eq!(raw().as_deref(), Some("null"));
    }
    #[test]
    fn quota_and_clock() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_owned();
        let app = App {
            root: root.clone(),
            store: root.join("data"),
            local: root.clone(),
            home: root.join("home"),
            sqlite: root.clone(),
        };
        crate::save(
            app.prefs(),
            &json!({"autoProbe":true,"probeEveryMinutes":30,"probeDailyLimit":1}),
        )
        .unwrap();
        let s = app.config().unwrap();
        let t = now();
        assert!(flag(&quota(&app, &s, t)["blocked"]));
        let day = history::day(t);
        let folder = app.live().join("usage-v1");
        std::fs::create_dir_all(&folder).unwrap();
        let mut f = File::create(folder.join(format!("usage-{day}-{}.jsonl", id()))).unwrap();
        let data = |at, used| json!({"v":1,"quota":{"at":at,"scope":key("home",&normalized(&app.home)),"windows":[{"kind":"primary","minutes":10080,"used":used,"reset":t+3*DAY}]}});
        writeln!(f, "{}", data(t, 96)).unwrap();
        assert_eq!(quota(&app, &s, t)["current"]["left"], 4.0);
        assert!(reserve(&app, &s, &V::Null, true, t).unwrap().is_none());
        assert!(
            reserve(&app, &s, &V::Null, true, t + 30 * MIN)
                .unwrap()
                .is_none()
        );
        assert!(
            reserve(
                &app,
                &s,
                &json!({"accept":true,"model":s["probeModel"],"effort":s["probeEffort"]}),
                false,
                t + 35 * MIN
            )
            .is_err()
        );
        writeln!(f, "{}", data(t + 48 * MIN, 35)).unwrap();
        assert!(
            reserve(&app, &s, &V::Null, true, t + 61 * MIN)
                .unwrap()
                .is_some()
        );
        assert!(
            reserve(&app, &s, &V::Null, true, t + 61 * MIN + 5)
                .unwrap()
                .is_none()
        );
        let state = summary(&app, &s, t + 62 * MIN).unwrap();
        assert_eq!(state["today"]["scheduled"], 1);
        assert!(flag(&quota(&app, &s, t + 2 * DAY)["blocked"]));
    }
    #[test]
    fn sanitize_reply() {
        let run = json!({"model":"gpt-6.3-astra","effort":"low","seed":18});
        let mut reply = run.clone();
        reply["ok"] = json!(true);
        reply["sent"] = json!(true);
        reply["revision"] = json!(REV);
        reply["grade"] = json!({"blocks":[2,1,2,1],"text":"不能保存"});
        reply["route"] = json!({"v":1,"body":"gpt-6.3-astra","text":"不能保存"});
        let result = sanitize(reply, &run);
        assert_eq!(result["grade"]["score"], 75.0);
        assert!(!result.to_string().contains("不能保存"))
    }
}
