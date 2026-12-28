//! 所有统计、图表、交互参数和文字都在 Rust 生成。宿主脚本仅执行标准管道与 DOM 绑定。
use crate::{
    App, Res, V, VERSION, flag, history, json, millis, monitor, now, operations, settings, string,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::fmt::Write;

pub fn document() -> String {
    let script = include_str!("../resources/host.js")
        .replace("__STUDIO_VERSION__", VERSION)
        .replace("\r\n", "\n");
    let hash = STANDARD.encode(Sha256::digest(script.as_bytes()));
    include_str!("../resources/page.html")
        .replace("__STUDIO_VERSION__", VERSION)
        .replace(
            "/* STUDIO_STYLE */",
            include_str!("../resources/studio.css"),
        )
        .replace("__STUDIO_HASH__", &hash)
        .replace("/* STUDIO_SCRIPT */", &script)
}
mod computer;
mod feedback;
mod interval;
mod manage;
mod performance;
mod phase;
mod report;
mod route;
mod savings;
mod swarm;
pub(crate) use manage::revision_controls;
pub(crate) fn feedback_entry(active: bool) -> String {
    feedback::entry(active)
}
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\n' | '\t' | '\r' => out.push(c),
            c if c.is_control() => (),
            _ => out.push(c),
        }
    }
    out
}
fn bind(spec: &V) -> String {
    format!("data-bind=\"{}\"", esc(&spec.to_string()))
}
fn label<'a>(v: &'a V, fallback: &'a str) -> &'a str {
    v.as_str().filter(|s| !s.is_empty()).unwrap_or(fallback)
}
fn array(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn text(v: &V) -> String {
    match v {
        V::String(s) => esc(s),
        V::Number(_) => num(v),
        V::Bool(b) => {
            if *b {
                "是".into()
            } else {
                "否".into()
            }
        }
        _ => "—".into(),
    }
}
fn date(v: &V) -> String {
    if let Some(n) = v.as_i64().filter(|n| *n > 0) {
        esc(&history::local_time(if n < 100000000000 {
            n * 1000
        } else {
            n
        }))
    } else if let Some(s) = v.as_str().filter(|s| !s.is_empty()) {
        if let Ok(d) = chrono::DateTime::parse_from_rfc3339(s) {
            esc(&history::local_time(d.timestamp_millis()))
        } else {
            esc(s)
        }
    } else {
        "—".into()
    }
}
fn num(x: &V) -> String {
    let Some(n) = x.as_f64() else {
        return "—".into();
    };
    if !n.is_finite() {
        return "—".into();
    }
    let digits = format!("{:.2}", n.abs());
    let (base, decimal) = digits.split_once('.').unwrap_or((&digits, ""));
    let mut out = if n < 0. {
        "-".to_string()
    } else {
        String::new()
    };
    for (i, c) in base.chars().enumerate() {
        if i > 0 && (base.len() - i) % 3 == 0 {
            out.push(',')
        }
        out.push(c)
    }
    if let v = decimal.trim_end_matches('0')
        && !v.is_empty()
    {
        out.push('.');
        out.push_str(v)
    }
    out
}
fn pct(v: &V) -> String {
    if v.is_number() {
        format!("{}%", num(v))
    } else {
        "—".into()
    }
}
fn amount(n: &V) -> String {
    let f = n.as_f64().unwrap_or(0.);
    if f.abs() < 10000. {
        return num(n);
    }
    let (d, u) = if f.abs() >= 100000000. {
        (100000000., "亿")
    } else {
        (10000., "万")
    };
    format!("{}{}", num(&json!(f / d)), u)
}
fn field(v: &V, k: &str) -> String {
    if k.ends_with("百分比") || k.ends_with("率") || matches!(k, "原加权误差" | "校准加权误差")
    {
        pct(v)
    } else if k == "at" {
        date(v)
    } else {
        text(v)
    }
}
fn btn(content: &str, kind: &str, spec: V) -> String {
    format!(
        "<button type=\"button\" class=\"btn {kind}\" {}>{}</button>",
        bind(&spec),
        esc(content)
    )
}
fn go(to: &str, state: V) -> V {
    json!({"to":to,"set":state})
}
fn apply(to: &str, state: V, title: &str) -> String {
    btn(title, "", go(to, state))
}
fn shift(set: V) -> V {
    json!({"set":set})
}
fn segment(items: &[(&str, &str)], k: &str, cur: &str) -> String {
    let mut s = String::from("<div class=\"segment\">");
    for (key, name) in items {
        let mut v = json!({k:*key,"page":0,"routePage":0});
        if k == "period" {
            v["from"] = json!("");
            v["to"] = json!("")
        }
        let _ = write!(
            s,
            "<button class=\"{}\" aria-pressed=\"{}\" {}>{}</button>",
            if *key == cur { "selected" } else { "" },
            *key == cur,
            bind(&json!({"set":v,"reuse":matches!(k,"chart"|"routeList")})),
            esc(name)
        );
    }
    s + "</div>"
}
fn select(id: &str, desc: &str, items: &[(&str, &str)], current: &str) -> String {
    let mut s = format!(
        "<select id=\"{id}\" aria-label=\"{}\" {}>",
        esc(desc),
        bind(&json!({"input":id,"set":{"page":0,"routePage":0}}))
    );
    for (k, name) in items {
        let _ = write!(
            s,
            "<option value=\"{}\"{}>{}</option>",
            esc(k),
            if *k == current { " selected" } else { "" },
            esc(name)
        );
    }
    s + "</select>"
}
fn heading(title: &str, subtitle: &str, extra: &str) -> String {
    format!(
        "<div class=\"title between\"><div><h1>{}</h1><p class=\"muted\">{}</p></div>{extra}</div>",
        esc(title),
        esc(subtitle)
    )
}
fn group(title: &str, body: &str, extra: &str) -> String {
    format!(
        "<section class=\"section\"><div class=\"between\"><h2>{}</h2>{extra}</div>{body}</section>",
        esc(title)
    )
}
fn note(body: &str, warn: bool) -> String {
    format!(
        "<p class=\"note {}\">{}</p>",
        if warn { "warning" } else { "" },
        esc(body)
    )
}
fn empty(title: &str, desc: &str) -> String {
    format!(
        "<div class=\"empty\"><strong>{}</strong><p>{}</p></div>",
        esc(title),
        esc(desc)
    )
}
fn chip(body: &str, kind: &str) -> String {
    format!("<span class=\"chip {kind}\">{}</span>", esc(body))
}
fn stat(name: &str, value: &str, info: &str) -> String {
    format!(
        "<div class=\"stat\"><span class=\"label\">{}</span><strong>{value}</strong><small>{info}</small></div>",
        esc(name)
    )
}
fn pairs(items: &[(&str, String)]) -> String {
    let mut html = String::from("<dl class=\"pairs\">");
    for (k, v) in items {
        let _ = write!(
            html,
            "<div class=\"pair\"><dt>{}</dt><dd>{v}</dd></div>",
            esc(k)
        );
    }
    html + "</dl>"
}
fn card(body: &str) -> String {
    format!("<div class=\"card inset\">{body}</div>")
}
fn table(data: &[V], columns: &[(&str, &str)]) -> String {
    if data.is_empty() {
        return empty("没有可显示的记录", "可尝试扩大日期范围。");
    }
    let mut s = String::from("<div class=\"tablebox\" tabindex=\"0\"><table><thead><tr>");
    for (_, name) in columns {
        let _ = write!(s, "<th scope=\"col\">{}</th>", esc(name));
    }
    s.push_str("</tr></thead><tbody>");
    for row in data.iter().take(140) {
        s.push_str("<tr>");
        for (k, _) in columns {
            let _ = write!(s, "<td>{}</td>", field(&row[k], k));
        }
        s.push_str("</tr>");
    }
    s + "</tbody></table></div>"
}
fn expand(title: &str, body: &str) -> String {
    format!(
        "<details class=\"detail\"><summary><div><b>{title}</b></div><div><svg width=\"15\" height=\"15\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\"><path d=\"m6 3 5 5-5 5\"/></svg></div></summary><div class=\"details\">{body}</div></details>"
    )
}
fn pager(v: &V, key: &str) -> String {
    page_buttons(v, key, false)
}
fn page_buttons(v: &V, key: &str, compact: bool) -> String {
    let count = millis(&v["total"]);
    let page = millis(&v["index"]);
    if count <= 1 {
        return String::new();
    }
    let button = |to: i64, caption: &str| {
        if (0..count).contains(&to) {
            btn(
                caption,
                "",
                json!({"set":{key:to},"reuse":key=="routePage"}),
            )
        } else {
            format!("<button class=\"btn\" disabled>{caption}</button>")
        }
    };
    let (class, summary) = if compact {
        ("task-pages", format!("{} / {count} 页", page + 1))
    } else {
        (
            "pager",
            format!("{} / {count} 页 · 共 {} 条", page + 1, num(&v["size"])),
        )
    };
    format!(
        r#"<div class="line {class}">{}<span class="muted" tabindex="-1">{summary}</span>{}</div>"#,
        button(page - 1, "上一页"),
        button(page + 1, "下一页")
    )
}
fn nav(name: &str) -> (String, String) {
    let mut nav = String::new();
    for (key, long, short) in [
        ("home", "用量", "用量"),
        ("cache", "缓存诊断", "缓存"),
        ("performance", "性能", "性能"),
        ("swarm", "蜂群", "蜂群"),
        ("routes", "路由检测", "路由"),
        ("resume", "接续任务", "接续"),
        ("computer", "电脑操作", "电脑"),
        ("updates", "更新和备份", "更新"),
    ] {
        let _ = write!(
            nav,
            "<button {} {} aria-label=\"{long}\"><span class=\"long\">{long}</span><span class=\"short\">{short}</span></button>",
            bind(&go(key, json!({}))),
            if key == name {
                "aria-current=\"page\""
            } else {
                ""
            }
        );
    }
    let icon = |action: V, title: &str, cls: &str, path: &str| {
        format!(
            "<button {} class=\"iconbtn {cls}\" aria-label=\"{title}\" title=\"{title}\"><svg width=\"18\" height=\"18\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-linecap=\"round\" stroke-linejoin=\"round\" stroke-width=\"1.7\"><path d=\"{path}\"/></svg></button>",
            bind(&action)
        )
    };
    let refresh = icon(
        json!({}),
        "刷新",
        "refresh",
        "M20 11a8 8 0 1 0-2 6M20 5v6h-6",
    );
    let settings = icon(
        go("settings", json!({})),
        "Studio 设置",
        if name == "settings" { "current" } else { "" },
        "M9.5 4 10 2h4l.5 2 2.1 1.2 1.9-.6 2 3.4-1.4 1.5v2.7l1.4 1.5-2 3.4-1.9-.6-2.1 1.2L14 20h-4l-.5-2-2.1-1.2-1.9.6-2-3.4 1.4-1.5V9.8L3.5 8.3l2-3.4 1.9.6zM15.3 11.2a3.3 3.3 0 1 1-6.6 0 3.3 3.3 0 1 1 6.6 0",
    );
    (nav, refresh + &settings)
}
pub fn render(ctx: &App, view: &str, state: &V) -> Res<V> {
    let (nav, actions) = nav(view);
    let mut refresh = 0;
    let enhanced = crate::revisions::enabled(ctx, "F02");
    let result = match view {
        "home" | "cache" => report::view(ctx, state, view == "cache", enhanced),
        "routes" => route::view(ctx, state, &mut refresh),
        "resume" => manage::tasks(ctx, state, enhanced),
        "computer" => computer::view(ctx, state, &mut refresh),
        "performance" => performance::view(ctx, &mut refresh, enhanced),
        "updates" => manage::updates(ctx, state, &mut refresh),
        "swarm" => swarm::view(ctx),
        "settings" => manage::settings_page(ctx),
        "feedback" if crate::revisions::enabled(ctx, "F03") => Ok(feedback::page()),
        _ => return Err("未提供该页。".into()),
    };
    let html = match result {
        Ok(page) => page,
        Err(e) => format!(
            "{}<div class=\"end\">{}{}</div>",
            empty("暂时无法显示", &e),
            btn("重试", "", json!({})),
            apply(view, json!({}), "重置筛选")
        ),
    };
    Ok(json!({"nav":nav,"actions":actions,"html":html,"refreshMs":refresh,"enhanced":enhanced}))
}
