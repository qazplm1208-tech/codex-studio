//! 路由标识、流结束事件和能力抽测各自独立。缺失数据不按零计入曲线。
use crate::{
    App, Res, V, flag, hex_id,
    history::{self, Row, valid_model, valid_tier},
    json,
    metrics::{finish, percent},
    millis, string,
};
mod feed;
use feed::{EntryView, Signal, duration};
use regex::Regex;
use std::{collections::VecDeque, rc::Rc};
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};
pub const DAY: i64 = 86_400_000;
static DATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"-20\d\d-(?:0[1-9]|1[012])-(?:0[1-9]|[12]\d|3[01])$").unwrap());
static FAMILY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(gpt-\d+(?:\.\d+)?)(?:-(mini|nano))?(?:-20\d\d-\d\d-\d\d)?$").unwrap()
});
fn alias(a: &str, b: &str) -> bool {
    !a.is_empty()
        && !b.is_empty()
        && (a == b || DATE.replace(a, "") == b || DATE.replace(b, "") == a)
}
fn different(a: &str, b: &str) -> bool {
    !a.is_empty() && !b.is_empty() && !alias(a, b)
}
fn lower(a: &str, b: &str, p: &V) -> Option<&'static str> {
    if !different(a, b) {
        return None;
    }
    if p["lowerModel"] != p["probeModel"]
        && p["lowerModel"] != "none"
        && alias(a, string(&p["probeModel"]))
        && alias(b, string(&p["lowerModel"]))
    {
        return Some("configured");
    }
    let x = FAMILY.captures(a)?;
    let y = FAMILY.captures(b)?;
    let rank = |c: &regex::Captures| match c.get(2).map(|s| s.as_str()) {
        Some("nano") => 0,
        Some("mini") => 1,
        _ => 2,
    };
    (x[1] == y[1] && rank(&x) > rank(&y)).then_some("named")
}
pub fn timing(v: &V) -> Option<u32> {
    v.as_u64().filter(|&t| t <= DAY as u64).map(|t| t as u32)
}
fn name(s: &str) -> &str {
    if valid_model(s) { s } else { "" }
}
fn optional(s: &str) -> Option<&str> {
    (!s.is_empty()).then_some(s)
}
#[derive(Default)]
struct Reading {
    expected: String,
    header: String,
    body: String,
    connection: String,
    source: &'static str,
    known: bool,
    mismatch: bool,
    conflict: bool,
    suggestion: Option<&'static str>,
    label: &'static str,
    requested_tier: String,
    reported_tier: String,
    tier_changed: bool,
    first: Option<u32>,
    answer: Option<u32>,
    duration: Option<u32>,
    output: Option<u32>,
    finish: &'static str,
}
impl Reading {
    fn parse(x: &Row, s: &V, settings: &V) -> Self {
        Self::parse_view(&EntryView::from(x), &Signal::value(s), settings)
    }
    fn parse_view(x: &EntryView<'_>, s: &Signal<'_>, settings: &V) -> Self {
        let clean = |v: Option<&str>| {
            let text = v.unwrap_or_default();
            if text.len() > 76 {
                return String::new();
            }
            let lower = text.to_ascii_lowercase();
            if valid_model(&lower) {
                lower
            } else {
                String::new()
            }
        };
        let mut expected = clean(s.requested);
        if expected.is_empty() {
            expected = name(x.model).to_owned()
        }
        let header = clean(s.header);
        let body = clean(s.body);
        let connection = clean(s.connection);
        let reported = if header.is_empty() { &body } else { &header };
        let conflict = s.conflict || different(&header, &body);
        let known = !expected.is_empty() && !reported.is_empty();
        let mismatch = different(&expected, reported);
        let suggestion = if !conflict && mismatch {
            lower(&expected, reported, settings)
        } else {
            None
        };
        let source = if !header.is_empty() {
            "header"
        } else if !body.is_empty() {
            "body"
        } else if !connection.is_empty() {
            "connection"
        } else {
            "missing"
        };
        let label = if conflict {
            "conflict"
        } else if !known {
            "unknown"
        } else if suggestion.is_some() {
            "lower"
        } else if mismatch {
            "different"
        } else if expected != *reported {
            "snapshot"
        } else if !header.is_empty() {
            "consistent"
        } else {
            "echo"
        };
        let tier = |s: &str| {
            if valid_tier(s) {
                s.to_owned()
            } else {
                String::new()
            }
        };
        let mut requested_tier = tier(s.requested_tier.unwrap_or_default());
        if requested_tier.is_empty() {
            requested_tier = tier(x.tier)
        }
        let reported_tier = tier(s.reported_tier.unwrap_or_default());
        let speed = |s: &str| matches!(s, "priority" | "fast" | "ultrafast");
        let tier_changed = !matches!(
            requested_tier.as_str(),
            "" | "auto" | "default" | "standard"
        ) && !matches!(reported_tier.as_str(), "" | "auto")
            && requested_tier != reported_tier
            && (!speed(&requested_tier) || !speed(&reported_tier));
        Self {
            expected,
            header,
            body,
            connection,
            source,
            known,
            mismatch,
            conflict,
            suggestion,
            label,
            requested_tier,
            reported_tier,
            tier_changed,
            first: duration(s.first_event_ms),
            output: duration(s.first_output_ms),
            answer: duration(s.first_text_ms),
            duration: duration(s.elapsed_ms).or_else(|| duration(s.duration_ms)),
            finish: finish(x.incomplete, s.end_status.unwrap_or_default(), s.completed),
        }
    }
    fn json(&self, x: &Row, s: &Point) -> V {
        json!({"expected":optional(&self.expected),"header":optional(&self.header),"body":optional(&self.body),
       "connection":optional(&self.connection),"reported":optional(&self.header).or_else(||optional(&self.body)),"source":self.source,"known":self.known,
       "mismatch":self.mismatch,"conflict":self.conflict,"suggestion":self.suggestion,"observation":self.label,
       "requestedTier":optional(&self.requested_tier),"reportedTier":optional(&self.reported_tier),"tierChanged":self.tier_changed,
       "firstEventMs":self.first,"firstTextMs":self.answer,"firstOutputMs":self.output,"durationMs":s.duration,"elapsedMs":self.duration,
       "reused":s.reused,"attempts":s.attempts,
       "transport":s.transport,
       "at":x.at,"thread":x.thread[..12],"response":x.response[..12],"role":x.role,"kind":x.kind,
       "input":x.input,"cached":x.missed().map(|_|x.cached),"tokens":x.output,"effort":x.effort,"incomplete":x.incomplete,"finish":self.finish})
    }
}
pub fn changed(row: &V, p: &V) -> Option<&'static str> {
    let x = Row {
        model: string(&row["model"]).to_owned(),
        ..Default::default()
    };
    let m = Reading::parse(&x, &row["route"], p);
    (m.conflict || m.mismatch).then_some(m.label)
}
pub fn median(xs: &mut [u32]) -> Option<u32> {
    if xs.is_empty() {
        return None;
    }
    xs.sort_unstable();
    let i = xs.len() / 2;
    Some(if xs.len() % 2 == 0 {
        ((xs[i - 1] as u64 + xs[i] as u64).div_ceil(2)) as u32
    } else {
        xs[i]
    })
}
fn distribution(mut data: Vec<u32>) -> V {
    let med = median(&mut data);
    let n = data.len();
    json!({"n":n,"median":med,"p95":data.get((n*95).div_ceil(100).wrapping_sub(1))})
}
#[derive(Default)]
struct Bin {
    at: i64,
    total: u64,
    known: u64,
    header: u64,
    echo: u64,
    conflict: u64,
    mismatch: u64,
    lower: u64,
    headers_diff: u64,
    grade: u64,
    ordinary: u64,
    bad: u64,
    interrupted: u64,
    unseen: u64,
    first: Vec<u32>,
    answer: Vec<u32>,
    duration: Vec<u32>,
    output: Vec<u32>,
    input: u64,
    read: u64,
    out: u64,
}
impl Bin {
    fn add(&mut self, x: &EntryView<'_>, r: &Reading, counts: bool) {
        self.total += 1;
        self.known += u64::from(r.known);
        self.header += u64::from(r.known && r.source == "header");
        self.echo += u64::from(r.known && r.source == "body");
        self.conflict += u64::from(r.conflict);
        self.mismatch += u64::from(r.mismatch);
        self.lower += u64::from(r.suggestion.is_some());
        self.headers_diff += u64::from(r.mismatch && r.source == "header");
        self.grade += u64::from(r.tier_changed);
        self.ordinary += u64::from(x.kind == "sample");
        self.input += x.input;
        self.read += x.cached;
        self.out += x.output;
        self.interrupted += u64::from(r.finish == "interrupted");
        self.bad += u64::from(r.finish == "failed");
        self.unseen += u64::from(r.finish == "unknown");
        if !counts {
            self.first.extend(r.first);
            self.answer.extend(r.answer);
            self.duration.extend(r.duration);
            self.output.extend(r.output)
        }
    }
    fn display(self) -> V {
        json!({"at":self.at,"total":self.total,"known":self.known,"header":self.header,"echo":self.echo,"missing":self.total-self.known,
    "conflict":self.conflict,"mismatch":self.mismatch,"lower":self.lower,"headerMismatch":self.headers_diff,"tierChanged":self.grade,
    "ordinary":self.ordinary,"unavailable":self.bad,"interrupted":self.interrupted,"unknownEnd":self.unseen,"first":distribution(self.first),
    "answer":distribution(self.answer),"duration":distribution(self.duration),"output":distribution(self.output),
    "input":self.input,"read":self.read,"out":self.out,"pct":percent(self.mismatch,self.known,1),"lowerPct":percent(self.lower,self.known,1)})
    }
}
fn groups(m: HashMap<String, Bin>) -> Vec<V> {
    let mut g: Vec<_> = m.into_iter().collect();
    g.sort_by(|(ka, a), (kb, b)| b.total.cmp(&a.total).then(ka.cmp(kb)));
    g.into_iter()
        .take(32)
        .map(|(k, b)| {
            let mut v = b.display();
            v["label"] = json!(k);
            v
        })
        .collect()
}
// 先筛选时间，再为需要展示的最新记录构造 JSON。避免把全月的每个回包都扩成界面对象。
struct Point {
    row: Row,
    reading: Reading,
    duration: Option<u32>,
    reused: bool,
    attempts: Option<u64>,
    transport: Option<&'static str>,
}
impl Point {
    fn new(x: EntryView<'_>, r: Reading, s: &Signal<'_>) -> Self {
        let row = Row {
            at: x.at,
            thread: x.thread.into(),
            response: x.response.into(),
            kind: x.kind.into(),
            role: x.role.into(),
            effort: x.effort.into(),
            input: x.input,
            cached: x.cached,
            cache_reported: x.cache_reported,
            output: x.output,
            incomplete: x.incomplete,
            ..Default::default()
        };
        Self {
            row,
            reading: r,
            duration: duration(s.duration_ms),
            reused: s.reused,
            attempts: s.attempts.map(|v| v.clamp(1, 100)),
            transport: match s.transport {
                Some("ws") => Some("ws"),
                Some("http") => Some("http"),
                _ => None,
            },
        }
    }
}
#[derive(Default)]
struct Recent(VecDeque<Rc<Point>>);
impl Recent {
    fn admits(&self, at: i64) -> bool {
        self.0.len() < 80 || self.0.back().is_some_and(|p| p.row.at < at)
    }
    fn consider(&mut self, p: &Rc<Point>) {
        let at = p.row.at;
        if !self.admits(at) {
            return;
        }
        let i = self.0.partition_point(|v| v.row.at >= at);
        if self.0.len() == 80 {
            self.0.pop_back();
        }
        self.0.insert(i, Rc::clone(p));
    }
    fn take(self) -> Vec<V> {
        self.0
            .into_iter()
            .map(|p| p.reading.json(&p.row, &p))
            .collect()
    }
}
pub fn span(range: &str) -> Res<(i64, i64)> {
    match range {
        "1h" => Ok((3600000, 24)),
        "6h" => Ok((21600000, 24)),
        "24h" => Ok((DAY, 24)),
        "7d" => Ok((7 * DAY, 28)),
        "30d" => Ok((30 * DAY, 30)),
        _ => Err("未知的路由检测时间段。".into()),
    }
}
pub fn inspect(ctx: &App, prefs: &V, args: &V, at: i64, counts: bool) -> Res<V> {
    inspect_until(ctx, prefs, args, at, counts).map(|p| p.0)
}
pub fn inspect_until(ctx: &App, prefs: &V, args: &V, at: i64, counts: bool) -> Res<(V, i64)> {
    let range = args["range"].as_str().unwrap_or("24h");
    let (span, slots) = span(range)?;
    let start = at - span;
    let filter = string(&args["thread"]);
    let model = string(&args["model"]);
    let role = string(&args["role"]);
    if !filter.is_empty() && !hex_id(filter, 8, 32) {
        return Err("请选择有效的匿名会话编号。".into());
    }
    let mut owner = String::new();
    let mut ambiguous = false;
    let mut all = Bin {
        at: start,
        ..Default::default()
    };
    let mut bins = (0..slots)
        .map(|i| Bin {
            at: start + i * (span / slots),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let mut seen = HashSet::new();
    let mut recent = Recent::default();
    let mut issues = Recent::default();
    let mut flows = Recent::default();
    let mut models = HashMap::<String, Bin>::new();
    let mut roles = HashMap::<String, Bin>::new();
    let (mut skipped, mut old, mut newest, mut events) = (0u64, 0u64, 0i64, 0u64);
    // 计算窗口内第一条会离开原时间桶的记录。越过边界后即使文件不变也必须重新统计。
    let mut until = at + 30000;
    let (err, future) = feed::read(ctx, start, at + 1, |x, signal| {
        if !counts {
            until = until.min(at + (x.at - start) % (span / slots) + 1)
        }
        if x.kind == "historical" {
            return;
        }
        if !filter.is_empty() {
            if !x.thread.starts_with(filter) {
                skipped += 1;
                return;
            }
            if !owner.is_empty() && x.thread != owner {
                ambiguous = true;
                return;
            }
            if owner.is_empty() {
                owner = x.thread.into()
            }
        }
        if role == "main" && (x.kind != "sample" || x.role != "main")
            || role == "agents" && x.role != "agent"
            || role == "compaction" && x.kind == "sample"
        {
            skipped += 1;
            return;
        }
        if signal.v != 1 {
            old += 1;
            return;
        }
        let r = Reading::parse_view(&x, &signal, prefs);
        if !model.is_empty() && model != r.expected {
            skipped += 1;
            return;
        }
        let mut k = [0; 32];
        if hex::decode_to_slice(&x.thread, &mut k[..16]).is_err()
            || hex::decode_to_slice(&x.response, &mut k[16..]).is_err()
            || !seen.insert(k)
        {
            return;
        }
        all.add(&x, &r, counts);
        if counts {
            return;
        }
        newest = newest.max(x.at);
        bins[((x.at - start) * slots / span).min(slots - 1) as usize].add(&x, &r, false);
        let issue = r.mismatch || r.conflict || r.tier_changed;
        if issue {
            events += 1
        }
        let flow = matches!(r.finish, "unknown" | "failed" | "interrupted");
        let label = if r.expected.is_empty() {
            "未标明"
        } else {
            &r.expected
        };
        let group = if x.kind == "sample" { x.role } else { x.kind };
        let accumulate = |m: &mut HashMap<String, Bin>, k: &str| {
            if let Some(b) = m.get_mut(k) {
                b.add(&x, &r, false)
            } else {
                m.entry(k.into()).or_default().add(&x, &r, false);
            }
        };
        accumulate(&mut models, label);
        accumulate(&mut roles, group);
        if recent.admits(x.at) || issue && issues.admits(x.at) || flow && flows.admits(x.at) {
            let point = Rc::new(Point::new(x, r, &signal));
            recent.consider(&point);
            if issue {
                issues.consider(&point)
            }
            if flow {
                flows.consider(&point)
            }
        }
    });
    if ambiguous {
        return Err("匿名会话编号不唯一，请换用更长的编号。".into());
    }
    let mut report = json!({"all":all.display(),"range":range,"start":start,"now":at,"old":old,"bad":err.malformed,"skipped":skipped,"unread":err.unreadable});
    if !counts {
        report["buckets"] = V::Array(bins.into_iter().map(Bin::display).collect());
        report["newest"] = json!(newest);
        report["events"] = json!(events);
        report["recent"] = V::Array(recent.take());
        report["issues"] = V::Array(issues.take());
        report["flows"] = V::Array(flows.take());
        report["models"] = V::Array(groups(models));
        report["roles"] = V::Array(groups(roles));
    }
    Ok((report, until.min(future)))
}

fn rounded(n: f64) -> V {
    json!((n * 10.).round() / 10.)
}
fn mean(a: &[f64]) -> Option<f64> {
    (!a.is_empty()).then(|| a.iter().sum::<f64>() / a.len() as f64)
}
fn variance(a: &[f64], m: f64) -> f64 {
    a.iter().map(|v| (v - m).powi(2)).sum::<f64>() / (a.len().saturating_sub(1).max(1) as f64)
}
fn shape(a: &[&V], b: &[&V]) -> V {
    let collect = |p: &[&V], k: &str| {
        p.iter()
            .filter_map(|r| {
                r["usage"][k]
                    .as_u64()
                    .filter(|t| *t > 0 && *t <= u32::MAX as u64)
                    .map(|t| t as u32)
            })
            .collect::<Vec<_>>()
    };
    let mut left = collect(a, "reasoning");
    let mut right = collect(b, "reasoning");
    let x = median(&mut left);
    let y = median(&mut right);
    let unknown = json!({"state":"unknown","previous":x,"recent":y});
    let Some((x, y)) = x.zip(y) else {
        return unknown;
    };
    let one = median(&mut collect(a, "input"));
    let two = median(&mut collect(b, "input"));
    if left.len() < 8
        || b.len() < 4
        || right.len() < 3
        || x == 0
        || one
            .zip(two)
            .is_none_or(|(u, v)| (v as f64 / u as f64 - 1.).abs() > 0.15)
    {
        return unknown;
    }
    let spread =
        median(&mut left.iter().map(|v| v.abs_diff(x)).collect::<Vec<_>>()).unwrap_or_default();
    let threshold = 80f64.max(4. * spread as f64).max(x as f64 / 2.);
    let more = right
        .iter()
        .filter(|n| **n as f64 - x as f64 >= threshold)
        .count();
    let less = right
        .iter()
        .filter(|n| x as f64 - **n as f64 >= threshold)
        .count();
    let pct = y as f64 / x as f64;
    let state = if more >= 3 && pct >= 1.65 {
        "more"
    } else if less >= 3 && pct <= 0.55 {
        "less"
    } else {
        "similar"
    };
    json!({"state":state,"previous":x,"recent":y,"change":rounded((pct-1.)*100.)})
}
pub fn trend(series: &[V]) -> V {
    let mut sorted: Vec<_> = series
        .iter()
        .filter(|v| v["changed"].is_null() && v["reason"] != "正在抽测…")
        .collect();
    sorted.sort_by_key(|v| millis(&v["at"]));
    let events = sorted.len();
    let mut valid = 0;
    let mut used = HashSet::new();
    let mut rows = Vec::new();
    let mut scores = Vec::new();
    for x in sorted {
        if !flag(&x["ok"]) {
            continue;
        }
        let Some(score) = x["grade"]["score"]
            .as_f64()
            .filter(|s| (0.0..=100.0).contains(s))
        else {
            continue;
        };
        valid += 1;
        if !used.insert(x["seed"].as_u64().unwrap_or(0)) {
            continue;
        }
        rows.push(x);
        scores.push(score)
    }
    let n = rows.len();
    let start = n.saturating_sub(28);
    let end = n.saturating_sub(4);
    let base = &scores[start..end];
    let fresh = &scores[end..];
    let previous = mean(base);
    let current = mean(fresh);
    let delta = previous.zip(current).map(|(x, y)| y - x);
    let mut threshold = None;
    let mut state = "collecting";
    if base.len() >= 8
        && let Some((x, y)) = previous.zip(current)
    {
        let guard = 20f64.max(
            2.5 * (variance(base, x) / base.len() as f64 + variance(fresh, y) / fresh.len() as f64)
                .sqrt(),
        );
        let low = fresh.iter().filter(|s| **s <= x - 12.5).count();
        threshold = Some(rounded(guard));
        state = if x - y >= guard && low >= 3 {
            "drop"
        } else if x >= 98. {
            "ceiling"
        } else {
            "stable"
        }
    }
    json!({"n":n,"events":events,"invalid":events-valid,"repeated":valid-n,"state":state,"baseline":previous.map(rounded),"recent":current.map(rounded),
    "delta":delta.map(rounded),"threshold":threshold,"baseN":base.len(),"recentN":fresh.len(),"reasoning":shape(&rows[start..end],&rows[end..])})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signals() {
        let config = json!({"probeModel":"gpt-6.3-astra","lowerModel":"gpt-6-luna"});
        let row = Row {
            model: "gpt-6.3-astra".into(),
            ..Default::default()
        };
        for (s, kind) in [
            (json!({"header":"gpt-6-luna"}), "lower"),
            (
                json!({"header":"gpt-6-luna","body":"gpt-6.3-astra"}),
                "conflict",
            ),
            (json!({"body":"gpt-6.3-astra-2026-12-21"}), "snapshot"),
            (json!({"connection":"gpt-6-luna"}), "unknown"),
            (json!({"body":"gpt-6.3-astra"}), "echo"),
        ] {
            assert_eq!(Reading::parse(&row, &s, &config).label, kind)
        }
        assert_eq!(lower("gpt-5", "gpt-5-mini", &config), Some("named"));
        assert_eq!(lower("gpt-5-nano", "gpt-5", &config), None)
    }
    #[test]
    fn score() {
        let rows = |v| {
            (0..12)
                .map(|i| {
                    json!({"at":i,"seed":i,"ok":true,"grade":{"score":if i>=8{v}else{96}},
     "usage":{"input":1000,"reasoning":if i>=8{900}else{400}}})
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(trend(&rows(90))["state"], "stable");
        assert_eq!(trend(&rows(40))["state"], "drop");
        assert_eq!(trend(&rows(90))["reasoning"]["state"], "more");
        assert_eq!(trend(&rows(40)[1..])["state"], "collecting");
        let mut m = rows(40);
        m[8]["changed"] = json!("conflict");
        assert_eq!(trend(&m)["n"], 11)
    }
}

#[cfg(test)]
mod live_logs {
    use super::*;
    use std::{fs, path::PathBuf};
    fn source() -> (tempfile::TempDir, App, PathBuf, i64) {
        let root = tempfile::tempdir().unwrap();
        let p = root.path().to_path_buf();
        let at = crate::now();
        let ctx = App {
            root: p.clone(),
            local: p.clone(),
            home: p.clone(),
            sqlite: p.clone(),
            store: p.clone(),
        };
        let dir = ctx.live().join("usage-v1");
        fs::create_dir_all(&dir).unwrap();
        fs::write(ctx.prefs(), b"{}").unwrap();
        let target = dir.join(format!(
            "usage-{}-{}.jsonl",
            history::day(at),
            "a".repeat(32)
        ));
        (root, ctx, target, at)
    }
    fn row(at: i64, id: u32) -> V {
        json!({"v":1,"at":at,"thread":"a".repeat(32),"response":format!("{id:032x}"),"root":"b".repeat(32),
      "role":"main","kind":"sample","turn":"c".repeat(32),"client":"official","build":crate::VERSION,"model":"gpt-6.3-astra",
      "effort":"high","tier":"default","template":"v2","input":40000,"cached":38000,"write":0,"output":100,
      "total":40100,"reasoning":60,"route":{"v":1,"requested":"gpt-6.3-astra","completed":true,"header":"gpt-6-luna","body":"gpt-6-luna"}})
    }
    #[test]
    fn boundary_includes_future_rows() {
        let (_tmp, ctx, file, at) = source();
        // 一条恰好在一小时时间桶的边界；下一毫秒就会移动到左边时间桶。
        let config = ctx.config().unwrap();
        let args = json!({"range":"24h"});
        fs::write(
            &file,
            format!("{}\n{}", row(at - 3600000, 1), row(at + 500, 2)),
        )
        .unwrap();
        let (initial, expiry) = inspect_until(&ctx, &config, &args, at, false).unwrap();
        assert_eq!(initial["all"]["total"], 1);
        assert_eq!(expiry, at + 1);
        let (later, next) = inspect_until(&ctx, &config, &args, at + 100, false).unwrap();
        assert_eq!(later["buckets"][22]["total"], 1);
        assert_eq!(next, at + 500);
        assert_eq!(
            inspect(&ctx, &config, &args, at + 500, false).unwrap()["all"]["total"],
            2
        );
    }
    #[test]
    fn file_change_is_immediate() {
        let (_tmp, ctx, file, at) = source();
        let args = json!({"range":"24h"});
        fs::write(&file, row(at - 10000, 1).to_string()).unwrap();
        let first = crate::monitor::scan(&ctx, &args, false).unwrap();
        assert_eq!(first["report"]["all"]["lower"], 1);
        let same = crate::monitor::scan_for_view(&ctx, &args, false, true).unwrap();
        assert_eq!(same["report"]["recent"], first["report"]["recent"]);
        fs::write(
            &file,
            row(at - 10000, 1)
                .to_string()
                .replace("gpt-6-luna", "gpt-6-mini"),
        )
        .unwrap();
        let second = crate::monitor::scan(&ctx, &args, false).unwrap();
        assert_eq!(second["report"]["recent"][0]["reported"], "gpt-6-mini");
        let mut escaped = row(at - 10000, 2);
        escaped["route"]["firstTextMs"] = json!("旧数据中无有效计时");
        fs::write(&file, escaped.to_string()).unwrap();
        let third = crate::monitor::scan(&ctx, &args, true).unwrap();
        assert_eq!(third["report"]["all"]["answer"]["n"], 0);
        assert_eq!(third["report"]["all"]["total"], 1);
    }
}
