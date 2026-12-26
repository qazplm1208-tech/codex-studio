//! 路由观测只解析需要的字段。常见行借用输入缓冲区，避开反复分配缓存、额度和工具结果。
//! 旧记录或带转义的字段走通用解码，两条路径沿用同一份有效性规则。
use super::*;
use crate::history::{Errors, lines, usage_files};
use serde::Deserialize;

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Signal<'a> {
    pub v: u64,
    pub requested: Option<&'a str>,
    pub header: Option<&'a str>,
    pub body: Option<&'a str>,
    pub connection: Option<&'a str>,
    pub conflict: bool,
    pub requested_tier: Option<&'a str>,
    pub reported_tier: Option<&'a str>,
    pub first_event_ms: Option<u64>,
    pub first_output_ms: Option<u64>,
    pub first_text_ms: Option<u64>,
    pub duration_ms: Option<u64>,
    pub elapsed_ms: Option<u64>,
    pub end_status: Option<&'a str>,
    pub completed: Option<bool>,
    pub reused: bool,
    pub attempts: Option<u64>,
    pub transport: Option<&'a str>,
}
impl<'a> Signal<'a> {
    pub fn value(s: &'a V) -> Self {
        Self {
            v: s["v"].as_u64().unwrap_or(0),
            requested: s["requested"].as_str(),
            header: s["header"].as_str(),
            body: s["body"].as_str(),
            connection: s["connection"].as_str(),
            conflict: flag(&s["conflict"]),
            requested_tier: s["requestedTier"].as_str(),
            reported_tier: s["reportedTier"].as_str(),
            first_event_ms: s["firstEventMs"].as_u64(),
            first_output_ms: s["firstOutputMs"].as_u64(),
            first_text_ms: s["firstTextMs"].as_u64(),
            duration_ms: s["durationMs"].as_u64(),
            elapsed_ms: s["elapsedMs"].as_u64(),
            end_status: s["endStatus"].as_str(),
            completed: s["completed"].as_bool(),
            reused: flag(&s["reused"]),
            attempts: s["attempts"].as_u64(),
            transport: s["transport"].as_str(),
        }
    }
}
pub(super) fn duration(v: Option<u64>) -> Option<u32> {
    v.filter(|t| *t <= DAY as u64).map(|n| n as u32)
}
#[derive(Deserialize)]
struct Entry<'a> {
    v: u8,
    at: i64,
    thread: &'a str,
    turn: &'a str,
    response: &'a str,
    kind: &'a str,
    role: &'a str,
    #[serde(rename = "root")]
    _root: &'a str,
    #[serde(rename = "client")]
    _client: &'a str,
    #[serde(rename = "build")]
    _build: &'a str,
    #[serde(rename = "template")]
    _template: &'a str,
    model: &'a str,
    effort: &'a str,
    tier: &'a str,
    input: u64,
    cached: u64,
    #[serde(default, rename = "cacheReported")]
    cache_reported: Option<bool>,
    write: u64,
    output: u64,
    reasoning: u64,
    total: u64,
    #[serde(default)]
    incomplete: bool,
    #[serde(default, borrow)]
    route: Option<Signal<'a>>,
}
impl Entry<'_> {
    fn valid(&self) -> bool {
        self.v == 1
            && self.at > 0
            && hex_id(self.thread, 32, 32)
            && hex_id(self.turn, 32, 32)
            && hex_id(self.response, 32, 32)
            && matches!(
                self.kind,
                "sample" | "compact" | "background" | "historical"
            )
            && matches!(self.role, "main" | "agent" | "internal")
            && [
                self.input,
                self.output,
                self.cached,
                self.write,
                self.reasoning,
                self.total,
            ]
            .into_iter()
            .all(|n| n < 1 << 44)
            && self.cached <= self.input
    }
}
pub(super) fn read(
    ctx: &App,
    start: i64,
    end: i64,
    mut visit: impl FnMut(EntryView<'_>, Signal<'_>),
) -> (Errors, i64) {
    let mut errors = Errors::default();
    let mut next = i64::MAX;
    for file in usage_files(ctx, start, end) {
        let status = lines(&file, false, false, |line| {
            if line.iter().all(u8::is_ascii_whitespace) {
                return;
            }
            if let Ok(x) = serde_json::from_slice::<Entry<'_>>(line) {
                if x.at < start {
                    return;
                }
                if x.at >= end {
                    next = next.min(x.at);
                    return;
                }
                if !x.valid() {
                    errors.malformed += 1;
                    return;
                }
                let meta = EntryView {
                    at: x.at,
                    thread: x.thread,
                    response: x.response,
                    kind: x.kind,
                    role: x.role,
                    model: name(x.model),
                    effort: if history::valid_name(x.effort) {
                        x.effort
                    } else {
                        "unknown"
                    },
                    tier: x.tier,
                    input: x.input,
                    output: x.output,
                    cached: x.cached,
                    cache_reported: x.cache_reported,
                    incomplete: x.incomplete,
                };
                visit(meta, x.route.unwrap_or_default());
            } else {
                let Ok(mut x) = serde_json::from_slice::<Row>(line) else {
                    errors.malformed += 1;
                    return;
                };
                if x.at < start {
                    return;
                }
                if x.at >= end {
                    next = next.min(x.at);
                    return;
                }
                if !x.valid() {
                    errors.malformed += 1;
                    return;
                }
                x.sane();
                let data = Row::raw(&x.route);
                visit(EntryView::from(&x), Signal::value(&data));
            }
        });
        match status {
            Ok(bad) => errors.malformed += bad,
            Err(_) => errors.unreadable += 1,
        }
    }
    (errors, next)
}
pub(super) struct EntryView<'a> {
    pub at: i64,
    pub thread: &'a str,
    pub response: &'a str,
    pub kind: &'a str,
    pub role: &'a str,
    pub model: &'a str,
    pub effort: &'a str,
    pub tier: &'a str,
    pub input: u64,
    pub cached: u64,
    pub cache_reported: Option<bool>,
    pub output: u64,
    pub incomplete: bool,
}
impl<'a> From<&'a Row> for EntryView<'a> {
    fn from(x: &'a Row) -> Self {
        Self {
            at: x.at,
            thread: &x.thread,
            response: &x.response,
            kind: &x.kind,
            role: &x.role,
            model: &x.model,
            effort: &x.effort,
            tier: &x.tier,
            input: x.input,
            output: x.output,
            cached: x.cached,
            cache_reported: x.cache_reported,
            incomplete: x.incomplete,
        }
    }
}
