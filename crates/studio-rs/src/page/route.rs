//! 路由信号和能力题是两类证据。没有有效观测的时间桶留空，不能补零或跨缺口连线。
use super::*;
const CHARTS: [(&str, &str); 4] = [
    ("models", "模型轨迹"),
    ("rate", "差异占比"),
    ("latency", "首字时间"),
    ("grade", "能力抽测"),
];
const RANGES: [(&str, &str); 5] = [
    ("1h", "近 1 小时"),
    ("6h", "近 6 小时"),
    ("24h", "近 24 小时"),
    ("7d", "近 7 天"),
    ("30d", "近 30 天"),
];
const ROLES: [(&str, &str); 4] = [
    ("main", "主会话"),
    ("all", "全部请求"),
    ("agents", "子代理"),
    ("compaction", "压缩请求"),
];
fn observed(row: &V) -> &'static str {
    match string(&row["observation"]) {
        "consistent" => "响应头一致",
        "echo" => "回显相同",
        "snapshot" => "同系列快照",
        "conflict" => "标识冲突",
        "lower" => "疑似降档",
        "different" => "标识不同",
        _ => "证据不足",
    }
}
fn time(v: &V) -> String {
    match v.as_f64() {
        Some(n) if n >= 1000. => format!("{} 秒", num(&json!(n / 1000.))),
        Some(n) if n >= 0. => format!("{} ms", num(v)),
        _ => "—".into(),
    }
}
struct Point {
    at: i64,
    values: [Option<f64>; 2],
    note: String,
    warn: bool,
}
fn chart(s: &V, r: &V, st: &V) -> String {
    let key = label(&s["chart"], "models");
    let (legend, desc);
    let mut top = 100.;
    let mut names = Vec::<String>::new();
    let mut data = vec![];
    match key {
        "rate" => {
            legend = ["不同标识", "疑似降档"];
            desc = "以本条返回模型标识的请求为分母。空白表示没有有效观测。";
            for x in array(&r["buckets"]) {
                data.push(Point {
                    at: millis(&x["at"]),
                    values: [x["pct"].as_f64(), x["lowerPct"].as_f64()],
                    warn: millis(&x["lower"]) > 0,
                    note: format!(
                        "有标识 {}/{} · 不同 {} · 疑似降档 {}",
                        num(&x["known"]),
                        num(&x["total"]),
                        pct(&x["pct"]),
                        pct(&x["lowerPct"])
                    ),
                });
            }
        }
        "latency" => {
            legend = ["首字中位数", "首字 P95"];
            desc = "从提交到首段文本；不含纯工具响应。时间变长不能单独证明降档。";
            top = 1.;
            for x in array(&r["buckets"]) {
                let a = &x["answer"];
                let value = |k: &str| a[k].as_f64().map(|v| v / 1000.);
                let values = [value("median"), value("p95")];
                top = values.into_iter().flatten().fold(top, f64::max);
                data.push(Point {
                    at: millis(&x["at"]),
                    values,
                    warn: false,
                    note: format!(
                        "{} 条 · 中位数 {} · P95 {}",
                        num(&a["n"]),
                        time(&a["median"]),
                        time(&a["p95"])
                    ),
                });
            }
            top = top.ceil()
        }
        "grade" => {
            legend = ["本次得分", "历史基线"];
            desc = "同模型、同强度，至多显示最近 48 次。排除标识冲突和已知换模；失败留空。";
            let mut prior = vec![];
            for x in array(&st["samples"])
                .iter()
                .rev()
                .filter(|x| x["changed"].is_null())
            {
                let base = (prior.len() >= 8)
                    .then(|| prior.iter().rev().take(24).sum::<f64>() / prior.len().min(24) as f64);
                let score = if flag(&x["ok"]) {
                    x["grade"]["score"]
                        .as_f64()
                        .filter(|n| (0.0..=100.).contains(n))
                } else {
                    None
                };
                if let Some(n) = score {
                    prior.push(n)
                }
                data.push(Point {
                    at: millis(&x["at"]),
                    values: [score, score.and(base)],
                    warn: false,
                    note: format!(
                        "得分 {} · {} · 总计 {} Token",
                        pct(&x["grade"]["score"]),
                        if flag(&x["scheduled"]) {
                            "定时"
                        } else {
                            "手动"
                        },
                        num(&x["usage"]["total"])
                    ),
                });
            }
            data.drain(..data.len().saturating_sub(48));
        }
        _ => {
            legend = ["请求模型", "回包标识"];
            desc = "按请求先后排列，纵轴只区分型号，不表示能力高低。无标识的回包不连线。";
            let rows: Vec<_> = array(&r["recent"]).iter().take(45).rev().collect();
            for x in &rows {
                for key in ["expected", "reported"] {
                    let n = string(&x[key]);
                    if !n.is_empty() && !names.iter().any(|s| s == n) {
                        names.push(n.into())
                    }
                }
            }
            if names.len() > 6 {
                names.truncate(5);
                names.push("其他".into())
            }
            top = names.len().saturating_sub(1).max(1) as f64;
            for x in rows {
                let idx = |k: &str| {
                    x[k].as_str()
                        .filter(|n| !n.is_empty())
                        .map(|n| names.iter().position(|s| s == n).unwrap_or(5) as f64)
                };
                data.push(Point {
                    at: millis(&x["at"]),
                    values: [idx("expected"), idx("reported")],
                    warn: flag(&x["mismatch"]) || flag(&x["conflict"]),
                    note: format!(
                        "{} → {} · {} · 首字 {}",
                        label(&x["expected"], "未指明"),
                        label(&x["reported"], "未提供"),
                        observed(x),
                        time(&x["firstTextMs"])
                    ),
                });
            }
        }
    }
    let mut out = format!(
        "<section class=\"card route-chart\"><div class=\"between\">{}<div class=\"line legend\"><span><i class=\"dot\"></i>{}</span><span><i class=\"dot alt\"></i>{}</span></div></div>",
        segment(&CHARTS, "chart", key),
        legend[0],
        legend[1]
    );
    if data.is_empty() || !data.iter().any(|p| p.values.iter().any(Option::is_some)) {
        out += &empty(
            if key == "grade" {
                "没有同条件的抽测样本"
            } else {
                "本时段暂无可绘制的数据"
            },
            desc,
        );
        return out + "</section>";
    }
    let offset = if names.is_empty() { 54. } else { 131. };
    let width = 770. - offset;
    let step = width / (data.len().saturating_sub(1).max(1) as f64);
    let x = |i: usize| {
        if data.len() == 1 {
            offset + width / 2.
        } else {
            offset + step * i as f64
        }
    };
    let y = |n: f64| {
        if names.len() == 1 {
            108.
        } else {
            196. - (n / top).clamp(0., 1.) * 174.
        }
    };
    out.push_str("<div class=\"plot-wrap\"><svg id=\"route-plot\" role=\"group\" aria-label=\"路由观测折线图\" viewBox=\"0 0 790 234\">");
    let ticks = if names.is_empty() { 5 } else { names.len() };
    for i in 0..ticks {
        let (pos, caption) = if names.is_empty() {
            let n = top * i as f64 / 4.;
            (
                y(n),
                format!(
                    "{}{}",
                    num(&json!(n)),
                    if key == "latency" { "s" } else { "%" }
                ),
            )
        } else {
            let m = &names[i];
            let mut name = m.chars().take(19).collect::<String>();
            if name.len() < m.len() {
                name.push('…')
            }
            (y(i as f64), esc(&name))
        };
        let _ = write!(
            out,
            "<path stroke=\"var(--line)\" d=\"M{offset} {pos:.1}H770\"/><text x=\"{}\" y=\"{:.1}\" text-anchor=\"end\">{caption}</text>",
            offset - 10.,
            pos + 4.
        );
    }
    let mut ticks = Vec::new();
    for i in 0..5 {
        let k = (data.len() - 1) * i / 4;
        if !ticks.contains(&k) {
            ticks.push(k)
        }
    }
    for i in ticks {
        let stamp = history::local_time(data[i].at);
        let time = if data.last().unwrap().at - data[0].at > 86400000 {
            stamp.get(5..10)
        } else {
            stamp.get(11..16)
        };
        let _ = write!(
            out,
            "<text x=\"{:.1}\" y=\"219\" text-anchor=\"middle\">{}</text>",
            x(i),
            time.unwrap_or("—")
        );
    }
    for (j, color) in ["var(--ring)", "var(--route-alt)"].iter().enumerate() {
        let mut d = String::new();
        let mut round = String::new();
        let mut open = false;
        for (i, p) in data.iter().enumerate() {
            if let Some(v) = p.values[j] {
                let (a, b) = (x(i), y(v));
                let _ = write!(d, "{}{a:.2} {b:.2}", if open { "L" } else { "M" });
                open = true;
                let _ = write!(
                    round,
                    "<circle cx=\"{a:.2}\" cy=\"{b:.2}\" r=\"{}\" fill=\"{}\" stroke=\"var(--card)\" stroke-width=\"1.1\"/>",
                    if j == 0 { 4.4 } else { 2.8 },
                    if p.warn && j == 1 {
                        "var(--warm)"
                    } else {
                        color
                    }
                );
            } else {
                open = false
            }
        }
        let _ = write!(
            out,
            "<path d=\"{d}\" stroke=\"{color}\" stroke-width=\"2\" fill=\"none\" {} />{round}",
            if j == 0 && !names.is_empty() || j == 1 && key == "grade" {
                "stroke-dasharray=\"4 4\""
            } else {
                ""
            }
        );
    }
    out.push_str("<g>");
    let tip = |p: &Point| esc(&format!("{} · {}", history::local_time(p.at), p.note));
    for (i, p) in data.iter().enumerate() {
        let t = tip(p);
        let size = step.min(60.);
        let _ = write!(
            out,
            "<rect data-tip=\"{t}\" aria-label=\"{t}\" x=\"{:.2}\" y=\"7\" width=\"{size:.2}\" height=\"206\" tabindex=\"0\"/>",
            x(i) - size / 2.
        );
    }
    let last = data
        .iter()
        .rfind(|p| p.values.iter().any(Option::is_some))
        .unwrap();
    let _ = write!(
        out,
        "</g></svg></div><div id=\"chart-tip\" role=\"status\">{}</div><p class=\"help\">{desc}</p></section>",
        tip(last)
    );
    out
}
fn samples(st: &V) -> String {
    let t = &st["trend"];
    let today = &st["today"];
    let allowance = &st["allowance"];
    let mut toolbar = String::from("<div class=\"line\">");
    let model = string(&st["model"]);
    let effort = string(&st["effort"]);
    let (status, desc) = match string(&t["state"]) {
        "drop" => (
            "近期得分偏低",
            "最近四次中至少三次偏低，均分降幅也达到阈值。只表示这组题表现异常，不能确认换模。",
        ),
        "ceiling" => ("基线接近满分", "题目可能偏易，对相近型号的区分能力有限。"),
        "stable" => (
            "未见持续下降",
            "没有触发持续下降规则。一次答错、变慢或推理量变化都不足以认定降档。",
        ),
        _ => (
            "积累基线中",
            "需要至少 8 次基线和 4 次近期有效样本。只对照同型号、同强度、不同种子的完整结果。",
        ),
    };
    toolbar += &chip(status, if t["state"] == "drop" { "warn" } else { "" });
    if flag(&st["running"]) {
        toolbar += &chip("正在抽测…", "blue")
    } else {
        let mut args = json!({"accept":true,"model":model,"effort":effort});
        let warning = monitor::warning(allowance);
        if flag(&allowance["blocked"]) {
            args["quotaAck"] = json!(if flag(&allowance["low"]) {
                "low"
            } else {
                "unknown"
            })
        }
        let consent = format!(
            "仅发送一组独立合成题给 {model}（{effort}），会消耗本机当前 ChatGPT 订阅额度。不会发送聊天、项目或附件。{warning}"
        );
        toolbar += &btn(
            "订阅抽测…",
            "",
            json!({"call":"studio_probe_once","args":args,"confirm":["确认本次订阅抽测？",consent,"开始抽测"],"set":{"chart":"grade"}}),
        );
    }
    toolbar += "</div>";
    let mut content = String::from("<div class=\"card inset\"><div class=\"metrics probe-stats\">");
    content += &stat(
        "历史基线",
        &pct(&t["baseline"]),
        &format!("{} 个样本", num(&t["baseN"])),
    );
    content += &stat(
        "最近均分",
        &pct(&t["recent"]),
        &format!("{} 个样本", num(&t["recentN"])),
    );
    content += &stat(
        "今日抽测",
        &num(&today["count"]),
        &format!("自动 {} 次", num(&today["scheduled"])),
    );
    content += &stat("额外用量", &amount(&today["total"]), "今日 Token");
    let msg = if flag(&st["scheduled"]) {
        if flag(&allowance["blocked"]) {
            monitor::warning(allowance)
        } else {
            format!(
                "每 {} 分钟 · 今日自动 {} / {} 次 · 下次 {}",
                num(&st["every"]),
                num(&today["scheduled"]),
                num(&st["dailyLimit"]),
                date(&st["next"])
            )
        }
    } else {
        "定时抽测已关闭".into()
    };
    let _ = write!(
        content,
        "</div><p class=\"help\">{} · {} · {msg}</p><p class=\"help\">{desc}</p>",
        esc(model),
        esc(effort)
    );
    let reasoning = &t["reasoning"];
    if reasoning["change"].is_number() {
        let _ = write!(
            content,
            "<p class=\"help\">近期推理量变化 {}，仅作辅助观察。</p>",
            pct(&reasoning["change"])
        );
    }
    if !array(&st["samples"]).is_empty() {
        let mut list = String::new();
        for x in array(&st["samples"]).iter().take(24) {
            let grade = if flag(&x["ok"]) {
                pct(&x["grade"]["score"])
            } else {
                text(&x["reason"])
            };
            let label = if !x["changed"].is_null() {
                "标识差异，不计入基线"
            } else if flag(&x["scheduled"]) {
                "定时"
            } else {
                "手动"
            };
            let name = format!("{} · {label} · {grade}", date(&x["at"]));
            let usage = &x["usage"];
            list += &expand(
                &name,
                &pairs(&[
                    ("正确核对值", format!("{} / 8", num(&x["grade"]["correct"]))),
                    ("输入", num(&usage["input"])),
                    ("输出", num(&usage["output"])),
                    ("缓存读取", num(&usage["cached"])),
                    ("推理", num(&usage["reasoning"])),
                    ("合计", num(&usage["total"])),
                ]),
            )
        }
        content += &format!(
            "<details class=\"samplelist\"><summary>抽测记录 · 排除 {} 条标识差异与 {} 条重复结果</summary>{list}</details>",
            num(&st["changed"]),
            num(&t["repeated"])
        );
    }
    content += "</div>";
    group("合成能力抽测", &content, &toolbar)
}
fn latency(r: &V) -> String {
    let a = &r["all"];
    let mut rows = vec![];
    for (k, name) in [
        ("first", "首个事件"),
        ("output", "首次输出"),
        ("answer", "首段文本"),
        ("duration", "响应结束"),
    ] {
        let x = &a[k];
        rows.push(json!({"key":name,"n":x["n"],"median":time(&x["median"]),"p95":time(&x["p95"])}))
    }
    let stats = table(
        &rows,
        &[
            ("key", "耗时"),
            ("n", "样本"),
            ("median", "中位数"),
            ("p95", "P95"),
        ],
    );
    let extra = format!(
        "<p class=\"help\">中断 {} · 未完成 {} · 未确认结束 {}。样本来自当前筛选，不把缺测按零计算。</p>",
        num(&a["interrupted"]),
        num(&a["unavailable"]),
        num(&a["unknownEnd"])
    );
    group("响应速度", &(stats + &extra), "")
}
fn records(s: &V, r: &V) -> String {
    let mut list = String::new();
    let key = match string(&s["routeList"]) {
        k @ ("issues" | "flows") => k,
        _ => "recent",
    };
    let menu = segment(
        &[
            ("recent", "最近"),
            ("issues", "差异"),
            ("flows", "中断与未确认"),
        ],
        "routeList",
        key,
    );
    let data = array(&r[key]);
    let pages = data.len().div_ceil(16);
    let index = (millis(&s["routePage"]) as usize).min(pages.saturating_sub(1));
    for x in data.iter().skip(index * 16).take(16) {
        let source = match string(&x["source"]) {
            "header" => "响应头",
            "body" => "响应体",
            "connection" => "仅连接级",
            _ => "未提供",
        };
        let finish = match string(&x["finish"]) {
            "ok" | "completed" | "done" => "已完成",
            "interrupted" => "已中断",
            "failed" => "未完成",
            _ => "未确认",
        };
        let name = format!(
            "{} · {} <small>{} → {}</small>",
            date(&x["at"]),
            observed(x),
            text(&x["expected"]),
            text(&x["reported"])
        );
        let mut item = pairs(&[
            ("证据来源", source.into()),
            ("结束状态", finish.into()),
            ("响应头", text(&x["header"])),
            ("响应体", text(&x["body"])),
            ("连接级", text(&x["connection"])),
            ("推理强度", text(&x["effort"])),
            ("请求档位", text(&x["requestedTier"])),
            ("回包档位", text(&x["reportedTier"])),
            ("首个事件", time(&x["firstEventMs"])),
            ("首段文本", time(&x["firstTextMs"])),
            ("输入", num(&x["input"])),
            ("缓存读取", num(&x["cached"])),
            ("输出", num(&x["tokens"])),
            ("总耗时", time(&x["elapsedMs"])),
            ("响应编号", text(&x["response"])),
            ("匿名会话", text(&x["thread"])),
        ]);
        item += &format!(
            "<div class=\"line taskbar\">{}{}</div>",
            btn(
                "只看此会话",
                "",
                shift(json!({"thread":x["thread"],"role":"all"}))
            ),
            apply(
                "home",
                json!({"thread":x["thread"],"detail":"requests","period":"month"}),
                "查看会话用量"
            )
        );
        list += &expand(&name, &item);
    }
    let body = if list.is_empty() {
        empty("没有匹配的记录", "可切换到其他分组。")
    } else {
        format!("<div class=\"card\">{list}</div>")
    };
    let footer = pager(
        &json!({"size":data.len(),"index":index,"total":pages}),
        "routePage",
    );
    group("请求明细", &(body + &footer), &menu)
}
pub fn view(ctx: &App, s: &V, refresh: &mut i32) -> Res<String> {
    let range = label(&s["range"], "24h");
    let role = label(&s["role"], "main");
    let model = string(&s["model"]);
    let mut args = json!({"range":range,"role":role});
    for k in ["model", "thread"] {
        if let Some(v) = s.get(k) {
            args[k] = v.clone()
        }
    }
    settings::validate("studio_route_read", &args)?;
    let data = monitor::scan_for_view(ctx, &args, false, flag(&s["reuse"]))?;
    let st = &data["status"];
    let r = &data["report"];
    let a = &r["all"];
    if !flag(&st["enabled"]) {
        return Ok(heading(
            "路由检测",
            "已暂停采集本机记录。",
            &apply("settings", json!({}), "前往设置"),
        ) + &empty("尚未启用观测", "在设置中打开后台用量统计和路由观测。"));
    }
    if flag(&st["running"]) {
        *refresh = 3500;
    }
    let action = btn(
        "立即检测",
        "",
        json!({"call":"studio_route_scan","reuse":true,"args":args,"notice":"已核对所选范围的本机记录。"}),
    );
    let mut out = heading(
        "路由检测",
        &format!(
            "每 {} 分钟核对本机记录，不调用模型 · 上次 {}",
            num(&st["interval"]),
            date(&st["last"]["at"])
        ),
        &action,
    );
    let mut options = vec![("", "全部模型")];
    for x in array(&r["models"]) {
        let m = string(&x["label"]);
        if !m.is_empty() && !options.iter().any(|(k, _)| *k == m) {
            options.push((m, m))
        }
    }
    if !options.iter().any(|(k, _)| *k == model) {
        options.push((model, model))
    }
    let _ = write!(
        out,
        "<div class=\"line filters\">{}{}{}",
        select("range", "观察范围", &RANGES, range),
        select("role", "请求来源", &ROLES, role),
        select("model", "筛选请求模型", &options, model)
    );
    if !string(&s["thread"]).is_empty() {
        out += &btn(
            &format!("{} ×", string(&s["thread"])),
            "",
            shift(json!({"thread":""})),
        )
    }
    out += "</div><div class=\"card inset metrics\">";
    out += &stat(
        "已观测",
        &num(&a["total"]),
        &format!("有标识 {} 条", num(&a["known"])),
    );
    out += &stat(
        "标识不同",
        &pct(&a["pct"]),
        &format!("{} 条 · 冲突 {}", num(&a["mismatch"]), num(&a["conflict"])),
    );
    out += &stat(
        "疑似降档",
        &if millis(&a["known"]) > 0 {
            num(&a["lower"])
        } else {
            "—".into()
        },
        &if st["lowerModel"] == "none" {
            "仅同系列轻量标记".into()
        } else {
            format!("对照 {}", text(&st["lowerModel"]))
        },
    );
    out += &stat(
        "首字中位数",
        &time(&a["answer"]["median"]),
        &format!("P95 {}", time(&a["answer"]["p95"])),
    );
    out += "</div>";
    if flag(&st["allowance"]["low"]) {
        out += &note(&monitor::warning(&st["allowance"]), true)
    }
    out += &chart(s, r, st);
    let help = format!(
        "{} 条只回显请求名，{} 条没有本条标识，{} 条档位变化。连接级信息和抽测得分都不能证明服务端实际使用了哪套权重。",
        num(&a["echo"]),
        num(&a["missing"]),
        num(&a["tierChanged"])
    );
    out += &note(&help, false);
    if s["chart"] == "grade" {
        out += &samples(st);
        out += &latency(r)
    } else {
        out += &latency(r);
        out += &samples(st)
    }
    let sections = [("models", "请求模型"), ("roles", "请求来源")];
    let mut groups = String::new();
    for (k, label) in sections {
        if !array(&r[k]).is_empty() {
            groups += &table(
                array(&r[k]),
                &[
                    ("label", label),
                    ("total", "响应"),
                    ("known", "有标识"),
                    ("mismatch", "标识不同"),
                    ("lower", "疑似降档"),
                    ("tierChanged", "档位变化"),
                ],
            )
        }
    }
    if !groups.is_empty() {
        out += &group("分组核对", &groups, "")
    }
    out += &records(s, r);
    if ["old", "bad", "skipped", "unread"]
        .iter()
        .any(|k| millis(&r[k]) > 0)
    {
        out += &note(
            &format!(
                "旧记录 {} · 异常 {} · 已跳过 {} · 不可读文件 {}",
                num(&r["old"]),
                num(&r["bad"]),
                num(&r["skipped"]),
                num(&r["unread"])
            ),
            false,
        )
    }
    Ok(out)
}
