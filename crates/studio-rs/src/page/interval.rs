//! 缓存间隔图的两种口径同页渲染，用浏览器原生单选组切换，不必再次读取用量数据库。
use super::*;

fn one(rows: &[V], stable: bool) -> String {
    let axis = |i: usize| 83. + i as f64 * 108.;
    let count: i64 = rows.iter().map(|v| millis(&v["样本"])).sum();
    let desc = if stable {
        "已核对前缀的主会话续发；压缩请求单列。"
    } else {
        "在同一会话中重新建立基线，不能确认新旧前缀相同。"
    };
    let mut html = format!(
        "<div class=\"interval-view {}\"><p class=\"caption\">{desc} 共 {} 条。少于 5 条的区间用小点标出。</p>",
        if stable { "continued" } else { "reopened" },
        count
    );
    if count == 0 {
        return html + &empty("这个范围还没有可对照的请求", "可以换一个时间范围查看。") + "</div>";
    }
    html += "<div class=\"plot-wrap\"><svg viewBox=\"0 0 790 246\" class=\"gap-plot\" role=\"group\" aria-label=\"按时间间隔比较输入命中率与零命中占比\">";
    for k in 0..=4 {
        let y = 192 - 43 * k;
        let _ = write!(
            html,
            "<text x=\"43\" y=\"{}\" text-anchor=\"end\">{}%</text><path d=\"M54 {y} H774\" stroke=\"var(--line)\"/>",
            y + 4,
            k * 25
        );
    }
    for (key, color) in [
        ("输入命中率", "var(--ring)"),
        ("零命中率", "var(--route-alt)"),
    ] {
        let mut line = String::new();
        let mut dots = String::new();
        let mut open = false;
        for (i, v) in rows.iter().enumerate() {
            let Some(value) = v[key].as_f64() else {
                open = false;
                continue;
            };
            if millis(&v["样本"]) < 1 {
                open = false;
                continue;
            }
            let x = axis(i);
            let y = 192. - value.clamp(0., 100.) * 1.72;
            let _ = write!(line, "{}{x:.1} {y:.2} ", if open { "L" } else { "M" });
            open = true;
            let _ = write!(
                dots,
                "<circle cx=\"{x:.1}\" cy=\"{y:.2}\" r=\"{}\" fill=\"{color}\" stroke=\"var(--card)\" stroke-width=\"1.25\"/>",
                if millis(&v["样本"]) < 5 { "3" } else { "4.6" }
            );
        }
        let _ = write!(
            html,
            "<path d=\"{line}\" stroke=\"{color}\" stroke-width=\"2.2\" fill=\"none\"/>{dots}"
        );
    }
    let mut areas = String::new();
    let mut first = String::new();
    for (i, v) in rows.iter().enumerate() {
        let x = axis(i);
        let n = millis(&v["样本"]);
        let name = text(&v["时段"]);
        let _ = write!(
            html,
            "<text x=\"{x:.1}\" y=\"215\" text-anchor=\"middle\">{name}</text><text x=\"{x:.1}\" y=\"234\" text-anchor=\"middle\">{n} 条</text>"
        );
        let msg = format!(
            "{name} · 样本 {n} · 零命中 {} 条 · 输入命中率 {} · 零命中占比 {}",
            num(&v["零命中"]),
            pct(&v["输入命中率"]),
            pct(&v["零命中率"])
        );
        if n > 0 && first.is_empty() {
            first = msg.clone()
        }
        let _ = write!(
            areas,
            "<rect x=\"{:.1}\" y=\"8\" width=\"96\" height=\"230\" data-tip=\"{msg}\" aria-label=\"{msg}\" tabindex=\"0\"/>",
            x - 48.
        );
    }
    let _ = write!(
        html,
        "<g>{areas}</g></svg></div><div class=\"plot-tip\" role=\"status\">{first}</div>"
    );
    let values = table(
        rows,
        &[
            ("时段", "间隔"),
            ("样本", "样本"),
            ("零命中", "零命中"),
            ("输入命中率", "输入命中率"),
            ("零命中率", "零命中占比"),
            ("前缀复用率", "旧前缀复用率"),
        ],
    );
    html + &format!(
        "<details class=\"gap-table\"><summary>查看各间隔样本数</summary>{values}</details></div>"
    )
}
pub(super) fn plot(h: &V) -> String {
    let main = one(array(&h["沿用"]), true);
    let later = one(array(&h["重开"]), false);
    let default =
        millis(&h["稳定样本"]) == 0 && array(&h["重开"]).iter().any(|v| millis(&v["样本"]) > 0);
    let (checked, other) = if default {
        ("", "checked")
    } else {
        ("checked", "")
    };
    format!(
        "<div class=\"card route-chart interval\"><input type=\"radio\" id=\"stable\" name=\"gap-view\" {checked}><input type=\"radio\" id=\"restart\" name=\"gap-view\" {other}><div class=\"between\"><div class=\"segment\"><label for=\"stable\">同一前缀</label><label for=\"restart\">重开会话</label></div><div class=\"line legend\"><span><i class=\"dot\"></i>输入命中率</span><span><i class=\"dot alt\"></i>零命中占比</span></div></div>{main}{later}</div>"
    )
}
