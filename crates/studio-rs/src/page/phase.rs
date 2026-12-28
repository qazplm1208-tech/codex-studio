//! 复用“压缩前后”卡片。上半部分是原生压缩，此处只解释本机工具结果的投影。
use super::*;

fn role_line(data: &V, name: &str) -> String {
    let row = &data[name];
    let detail = if millis(&row["已观察"]) == 0 {
        if millis(&row["未提供"]) > 0 {
            "未提供".to_owned()
        } else {
            "缺样".to_owned()
        }
    } else if millis(&row["已缩短"]) == 0 {
        "未发生新增压缩".to_owned()
    } else {
        format!("{} 次 · {} 件 · 约少带 {} Token",
            num(&row["已缩短"]), num(&row["缩短件数"]), amount(&row["估算少带Token"]))
    };
    format!("{name}：{detail}")
}

fn payback(data: &V) -> String {
    let v = &data["合计"];
    let b = &v["估算回本"];
    let title = if millis(&b["首次回本"]) > 0 {
        format!("估算回本 {} 次 · 平均跟踪 {} 次后续请求",
            num(&b["首次回本"]), num(&b["平均跟踪请求"]))
    } else if millis(&b["跟踪中响应"]) > 0 {
        "估算回本 · 仍在跟踪".to_owned()
    } else if millis(&b["缺样响应"]) > 0 {
        "估算回本 · 缺样，暂无法判断".to_owned()
    } else {
        return String::new();
    };
    let mut body = format!(
        "<p>后续请求累计抵消估算成本时只计一次，可能对应更早的压缩。仍在跟踪 {} 条响应，缺样 {} 条响应。</p>",
        num(&b["跟踪中响应"]), num(&b["缺样响应"])
    );
    let observed = |name: &str| {
        let track = &data[name]["估算回本"];
        if millis(&track["首次回本"]) > 0 {
            format!("估算回本 {} 次", num(&track["首次回本"]))
        } else if millis(&track["跟踪中响应"]) > 0 {
            "仍在跟踪".to_owned()
        } else if millis(&track["缺样响应"]) > 0 {
            "缺样".to_owned()
        } else {
            "无跟踪记录".to_owned()
        }
    };
    body += &pairs(&[("主会话", observed("主会话")), ("子代理", observed("子代理"))]);
    if millis(&v["携带预览请求"]) > 0 {
        let _ = write!(body,
            "<p>本期 {} 次请求携带阶段预览，平均每次估算少带 {} Token。沿用旧预览不重复计入首次缩短。</p>",
            num(&v["携带预览请求"]), num(&v["平均少带Token"]));
    }
    expand(&title, &body)
}

fn measured(v: &V) -> String {
    if millis(&v["已缩短"]) == 0 {
        return String::new();
    }
    let pairs_data = &v["配对"];
    let mut body = format!(
        "<p>仅比对同一线程、同一路由的连续请求。缓存读数未提供 {} 次，跨边界 {} 次，其他缺样 {} 次。</p>",
        num(&pairs_data["未提供缓存"]), num(&pairs_data["跨界"]), num(&pairs_data["缺样"])
    );
    let title = if millis(&pairs_data["样本"]) > 0 {
        body += &pairs(&[
            ("前次输入", num(&pairs_data["前次输入"])),
            ("本次输入", num(&pairs_data["本次输入"])),
            ("前次缓存读取", num(&pairs_data["前次缓存读取"])),
            ("本次缓存读取", num(&pairs_data["本次缓存读取"])),
            ("前次未命中", num(&pairs_data["前次未命中"])),
            ("本次未命中", num(&pairs_data["本次未命中"])),
        ]);
        let _ = write!(body,
            "<p class=\"help\">本次输出 {} Token。输入已包含缓存读取。新增内容也会影响前后用量，差额不能直接算作压缩收益。</p>",
            num(&pairs_data["本次输出"]));
        format!("缩短当次的实测用量 · {} 组配对", num(&pairs_data["样本"]))
    } else {
        "缩短当次的实测用量 · 缺少可配对样本".to_owned()
    };
    expand(&title, &body)
}

pub(super) fn render(data: &V, enabled: bool) -> String {
    let all = &data["合计"];
    let observed = millis(&all["已观察"]);
    if !enabled && observed == 0 {
        return String::new();
    }
    let mut out = String::from(r#"<h3 id="phase-savings" tabindex="-1">阶段压缩收益（估算）</h3>"#);
    if !enabled {
        out += "<p class=\"help\">观察已关闭，仅显示已有记录。</p>";
    }
    if observed == 0 && millis(&all["未提供"]) + millis(&all["记录异常"]) == 0 {
        out += "<p class=\"help\">本期没有可用的本机普通请求，缺少观察样本。</p>";
        return out;
    }
    let _ = write!(out,
        "<p class=\"help\">已观察 {} 条普通响应，{} 条未提供阶段记录，{} 条记录异常。</p>",
        num(&all["已观察"]), num(&all["未提供"]), num(&all["记录异常"]));
    if observed == 0 {
        out += "<p class=\"help\">没有可用的阶段记录，不能判断是否发生压缩。新记录需要开启用量统计、缓存诊断和对应的阶段功能。</p>";
        return out;
    }
    if millis(&all["已缩短"]) > 0 {
        let _ = write!(out,
            "<div class=\"cache-parts cost-numbers\"><div><span class=\"muted\">新增缩短</span><strong>{} 次</strong><small>{} 件工具结果</small></div><div><span class=\"muted\">估算少带</span><strong>{}</strong><small>Token · 只计首次</small></div><div><span class=\"muted\">估算重建</span><strong>{}</strong><small>Token · 受影响的后缀</small></div></div>",
            num(&all["已缩短"]), num(&all["缩短件数"]), amount(&all["估算少带Token"]), amount(&all["估算重建Token"]));
    } else {
        out += "<p class=\"help\">已观察的请求中，未发生新的阶段压缩。</p>";
    }
    let _ = write!(out, "<p class=\"help\">{}<br>{}</p>",
        role_line(data, "主会话"), role_line(data, "子代理"));
    if !array(&all["原因"]).is_empty() {
        let title = format!("未缩短原因 · 仅存笔记 {} 次，跳过 {} 次，失败 {} 次",
            num(&all["仅存笔记"]), num(&all["跳过"]), num(&all["失败"]));
        let mut rows = array(&all["原因"]).to_vec();
        for row in &mut rows {
            for role in ["主会话", "子代理"] {
                if millis(&data[role]["已观察"]) > 0 {
                    let count = array(&data[role]["原因"]).iter()
                        .find(|e| e["原因"] == row["原因"] && e["结果"] == row["结果"])
                        .map_or(0, |e| millis(&e["次数"]));
                    row[role] = json!(count);
                }
            }
        }
        out += &expand(&title, &table(&rows, &[
            ("结果", "结果"), ("原因", "原因"), ("主会话", "主会话"), ("子代理", "子代理")
        ]));
    }
    out += &measured(all);
    out += &payback(data);
    if millis(&all["已缩短"]) > 0 || millis(&all["携带预览请求"]) > 0 {
        out += "<p class=\"help\">缩短、重建与回本均为本机估算，不代表实际账单或订阅额度变化。</p>";
    }
    out
}
