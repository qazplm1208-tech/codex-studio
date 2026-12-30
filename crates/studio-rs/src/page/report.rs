//! 合并口径沿用旧报告；不把预估节省计作账单抵扣。
use super::*;
const MODES: [(&str, &str); 15] = [
    ("models", "模型与推理强度"),
    ("model", "模型总量"),
    ("speed", "加速与普通"),
    ("type", "请求类型"),
    ("tool", "工具结果"),
    ("threads", "按会话"),
    ("requests", "逐响应"),
    ("uncached", "未命中从高到低"),
    ("tasks", "按任务"),
    ("turns", "按轮次"),
    ("agents", "按子代理"),
    ("builds", "按版本"),
    ("issues", "缓存异常"),
    ("quota", "额度历史"),
    ("overview", "构成概览"),
];

fn filters(s: &V, r: &V, explain: bool) -> String {
    let period = label(&s["period"], "today");
    let mut out = String::from("<div class=\"line filters\">");
    out += &segment(
        &[
            ("today", "今天"),
            ("yesterday", "昨天"),
            ("week", "7 天"),
            ("month", "30 天"),
            ("custom", "自定义"),
        ],
        "period",
        period,
    );
    let build = string(&s["build"]);
    let mut versions = vec![
        ("", "全部版本"),
        ("history", "共享历史"),
        ("upstream", "原版记录"),
    ];
    for x in array(&r["按版本"]) {
        let v = string(&x["版本"])
            .strip_prefix("Studio ")
            .unwrap_or_else(|| string(&x["版本"]));
        if history::valid_build(v) && !versions.iter().any(|(k, _)| *k == v) {
            versions.push((v, v));
        }
    }
    if !versions.iter().any(|(k, _)| *k == build) {
        versions.push((build, build))
    }
    out += &select("build", "筛选版本", &versions, build);
    if period == "custom" {
        let _ = write!(
            out,
            "<div class=\"line date\"><input required id=\"from\" aria-label=\"开始日期\" type=\"date\" value=\"{}\" data-enter=\"set-days\"><span>至</span><input required id=\"to\" aria-label=\"结束日期\" type=\"date\" value=\"{}\" data-enter=\"set-days\"><button id=\"set-days\" class=\"btn\" {}>应用</button></div>",
            text(&r["开始日期"]),
            text(&r["结束日期"]),
            bind(&json!({"fields":["from","to"],"set":{"page":0}}))
        );
    }
    out.push_str("</div><div class=\"line filters\">");
    let thread = string(&s["thread"]);
    let attrs = if explain {
        r#"maxlength="80" autocomplete="off" spellcheck="false" data-thread-format aria-describedby="thread-guide thread-error" placeholder="匿名编号，如 ab12cd34ef56""#
    } else {
        r#"maxlength="32" placeholder="匿名会话编号""#
    };
    let _ = write!(
        out,
        "<input type=\"text\" id=\"thread\" aria-label=\"匿名会话编号\" value=\"{}\" {attrs} pattern=\"[a-f0-9]{{8,32}}\" data-enter=\"choose-thread\"><button class=\"btn\" id=\"choose-thread\" {}>筛选会话</button>",
        esc(thread),
        bind(&json!({"fields":["thread"],"set":{"page":0}}))
    );
    if !thread.is_empty() {
        let _ = write!(
            out,
            "<label class=\"line checkbox\"><input id=\"family\" type=\"checkbox\" {} {}>包含子代理</label>",
            if s["family"] == false { "" } else { "checked" },
            bind(&json!({"input":"family","set":{"page":0}}))
        );
        out += &btn("全部会话", "", shift(json!({"thread":"","page":0})));
    }
    if explain {
        out += r#"<p id="thread-guide" class="help">编号可在“接续任务”的会话标题下找到。输入 8–32 位数字或字母 a–f。</p><p id="thread-error" class="help" role="alert" hidden></p>"#;
    }
    out + "</div>"
}
fn headline(r: &V, has_phase: bool) -> String {
    let totals = &r["总计"];
    let unknown = millis(&totals["缺少缓存读数"]) > 0;
    let rate = &totals["缓存命中率百分比"];
    let filled = rate.as_f64().unwrap_or_default().clamp(0., 100.);
    let opacity = if filled > 0. { 1 } else { 0 };
    let caption = if unknown {
        "读数不全"
    } else if rate.is_null() {
        "暂无输入"
    } else {
        "按输入加权"
    };
    let mut out = format!(
        "<div class=\"card headline\"><div class=\"metric\"><div class=\"ring\"><svg viewBox=\"0 0 88 88\" aria-hidden=\"true\"><g fill=\"none\" stroke-width=\"7\"><circle cx=\"44\" cy=\"44\" r=\"39\" stroke=\"var(--track)\"/><circle cx=\"44\" cy=\"44\" r=\"39\" stroke=\"var(--ring)\" pathLength=\"100\" stroke-opacity=\"{opacity}\" stroke-dasharray=\"{filled} 100\" stroke-linecap=\"round\"/></g></svg><strong>{}</strong></div><div><b>缓存命中</b><p class=\"caption\">{caption}</p></div></div>",
        pct(rate)
    );
    for (k, c) in [
        ("输入", "缓存读取"),
        ("未命中输入", "其中推理"),
        ("输出", "请求"),
    ] {
        let detail = if k == "未命中输入" {
            if unknown {
                format!("未知 {}", amount(&totals["未知缓存输入"]))
            } else {
                format!("每次平均 {}", amount(&totals["平均每次未命中输入"]))
            }
        } else if k == "输出" {
            format!("含推理 {}", amount(&totals["其中推理"]))
        } else {
            format!("{c} {}", amount(&totals[c]))
        };
        out += &stat(
            k,
            &format!(
                "<span title=\"{}\">{}</span>",
                num(&totals[k]),
                amount(&totals[k])
            ),
            &detail,
        );
    }
    out.push_str("</div>");
    let _ = write!(
        out,
        "<div class=\"line caption overview-line\"><span>{} 条响应</span><span>{} 个会话</span><span>{} 轮任务</span><span>总计 {} Token</span>",
        num(&totals["请求"]),
        num(&r["会话数"]),
        num(&r["任务轮数"]),
        num(&totals["合计"])
    );
    if has_phase {
        let _ = write!(
            out,
            r#"<button type="button" class="link" id="phase-locate" aria-controls="phase-savings" {}>阶段收益</button>"#,
            bind(&json!({"locate":"phase"}))
        );
    }
    out.push_str("</div>");
    if let Some(reviews) = r.get("审查用量").filter(|v| millis(&v["请求"]) > 0) {
        let missed = if millis(&reviews["缺少缓存读数"]) > 0 {
            "缓存明细不全".to_owned()
        } else {
            format!("未命中 {}",num(&reviews["未命中输入"]))
        };
        let _ = write!(out,
            r#"<div class="line caption overview-line" id="review-usage"><span title="只统计有用量记录的审查请求，不代表通过次数。">其中审查代理 {} 次</span><span>进展 {} · 范围 {} · 补丁 {} · 复核 {}</span><span>输入 {} · {} · 输出 {}</span></div>"#,
            num(&reviews["请求"]),num(&reviews["进展判断"]),num(&reviews["范围审核"]),num(&reviews["补丁审查"]),num(&reviews["拦截复核"]),
            num(&reviews["输入"]),missed,num(&reviews["输出"]));
    }
    if unknown {
        out += &note(
            &format!(
                "{} 条响应没有缓存明细，共 {} 个输入 Token。总输入仍包含这些请求，命中率留空，未命中量和零命中次数不含未知项。",
                num(&totals["缺少缓存读数"]),
                num(&totals["未知缓存输入"])
            ),
            false,
        );
    }
    out
}
fn timeline(rows: &[V]) -> String {
    if rows.len() < 2 {
        return String::new();
    }
    let gap = if rows.len() > 70 {
        rows.len().div_ceil(60)
    } else {
        1
    };
    let points: Vec<_> = rows
        .chunks(gap)
        .map(|group| {
            let sum = |key: &str| group.iter().map(|x| millis(&x[key])).sum::<i64>();
            let date = if group.len() == 1 {
                text(&group[0]["日期"])
            } else {
                format!(
                    "{} 至 {}",
                    text(&group[0]["日期"]),
                    text(&group[group.len() - 1]["日期"])
                )
            };
            (
                date,
                sum("缓存读取"),
                sum("未命中输入"),
                sum("输出"),
                sum("未知缓存输入"),
            )
        })
        .collect();
    let peak = points
        .iter()
        .map(|(_, a, b, _, u)| a + b + u)
        .max()
        .unwrap_or(1)
        .max(1) as f64;
    let mut bars = String::from(
        "<div class=\"card trend\"><div class=\"between\"><b>输入趋势</b><div class=\"line legend\"><span><i class=\"dot\"></i>缓存读取</span><span><i class=\"dot light\"></i>未命中</span></div></div><div class=\"chart\">",
    );
    if points.iter().any(|v| v.4 > 0) {
        bars=bars.replace("</span></div></div>",r#"</span><span><i class="dot" style="background:var(--sub)"></i>未知</span></div></div>"#);
    }
    for (day, a, b, c, u) in points {
        let mut info = format!(
            "{day} · 缓存读取 {} · 未命中 {} · 输出 {}",
            num(&json!(a)),
            num(&json!(b)),
            num(&json!(c))
        );
        if u > 0 {
            let _ = write!(info, " · 未知缓存输入 {}", num(&json!(u)));
        }
        let _ = write!(
            bars,
            "<span tabindex=\"0\" class=\"bar\" title=\"{info}\" aria-label=\"{info}\"><i><b style=\"height:{:.3}%\"></b><em style=\"height:{:.3}%\"></em><span style=\"background:var(--sub);height:{:.3}%\"></span></i></span>",
            a as f64 * 100. / peak,
            b as f64 * 100. / peak,
            u as f64 * 100. / peak
        );
    }
    let _ = write!(
        bars,
        "</div><div class=\"between caption\"><span>{}</span><span>{}</span></div></div>",
        text(&rows[0]["日期"]),
        text(&rows[rows.len() - 1]["日期"])
    );
    bars
}
fn quota(r: &V) -> String {
    let mut cards = String::new();
    let grade = &r["allowance"];
    let data = array(&r["额度快照"]);
    if data.is_empty() && array(&grade["windows"]).is_empty() {
        return String::new();
    }
    let mut window = |v: &V, latest: bool| {
        let left = &v[if latest { "left" } else { "剩余百分比" }];
        let size = millis(&v[if latest { "minutes" } else { "窗口分钟" }]);
        let unit = if size > 0 && size % 1440 == 0 {
            format!("{} 天", size / 1440)
        } else if size > 0 && size % 60 == 0 {
            format!("{} 小时", size / 60)
        } else {
            format!("{size} 分钟")
        };
        let group = if latest {
            "近期".into()
        } else {
            text(&v["额度组"])
        };
        let reset = date(&v[if latest { "reset" } else { "重置时间" }]);
        let at = date(&v[if latest { "at" } else { "记录时间" }]);
        let _ = write!(
            cards,
            "<div><div class=\"between\"><b>{group} · {unit}</b><span>剩余 {}</span></div><div class=\"track\"><i style=\"width:{}%\"></i></div><p class=\"caption\">重置 {reset}</p><p class=\"caption\">观测 {at}</p></div>",
            pct(left),
            left.as_f64().unwrap_or_default().clamp(0., 100.)
        );
    };
    if data.is_empty() {
        for row in array(&grade["windows"]) {
            window(row, true)
        }
    } else {
        for row in data {
            window(row, false)
        }
    }
    group(
        "额度快照",
        &format!(
            "<div class=\"card inset quota\">{cards}</div><p class=\"help\">显示最近观测值，不额外请求服务端。历史区间的快照不表示当前余额。</p>"
        ),
        &btn("查看历史", "", shift(json!({"detail":"quota","page":0}))),
    )
}
fn summary_rows(m: &V) -> String {
    let mut info = String::new();
    for (key, name, label) in [
        ("按请求类型", "请求类型", "类型"),
        ("按执行者", "执行者", "执行者"),
        ("按模型", "使用模型", "模型"),
        ("按服务档位", "服务档位", "档位"),
        ("按主会话归集", "主会话及其子代理", "编号"),
    ] {
        if m[key].as_array().is_some_and(|v| !v.is_empty()) {
            info += &group(
                name,
                &table(
                    array(&m[key]),
                    &[
                        (label, name),
                        ("请求", "响应"),
                        ("输入", "输入"),
                        ("缓存读取", "读取"),
                        ("未命中输入", "未命中"),
                        ("输出", "输出"),
                        ("缓存命中率百分比", "命中率"),
                    ],
                ),
                "",
            )
        }
    }
    if !array(&m["工具输入估算"]).is_empty() {
        info += &group(
            "工具输入估算",
            &table(
                array(&m["工具输入估算"]),
                &[
                    ("工具", "工具类型"),
                    ("请求数", "请求"),
                    ("调用出现次数", "调用"),
                    ("结果出现次数", "结果"),
                    ("输入结果字节", "字节"),
                    ("估算Token", "估算 Token"),
                ],
            ),
            "",
        )
    }
    info
}
fn details(v: &V) -> String {
    let mut list = vec![];
    for (k, x) in v.as_object().into_iter().flatten() {
        if x.is_null() || x.is_object() {
            continue;
        }
        let value = if x.is_array() {
            array(x)
                .iter()
                .filter_map(V::as_str)
                .map(esc)
                .collect::<Vec<_>>()
                .join("、")
        } else {
            field(x, k)
        };
        if !value.is_empty() {
            list.push((k.as_str(), value))
        }
    }
    let mut out = pairs(&list);
    for key in ["未命中拆分", "上下文校准", "本次新增"] {
        if v[key].is_object() {
            out += &format!("<h4>{key}</h4>");
            out += &details(&v[key])
        }
    }
    out
}
fn entries(data: &V, detail: &str) -> String {
    let list = &data["records"];
    let rows = array(&list["items"]);
    if detail == "tool" {
        return savings::tools(data);
    }
    if let Some((key, label)) = match detail {
        "speed" => Some(("按服务档位", "档位")),
        "model" => Some(("按模型", "模型")),
        "type" => Some(("按请求类型", "类型")),
        _ => None,
    } {
        return table(
            array(&data[key]),
            &[
                (label, label),
                ("请求", "响应"),
                ("输入", "输入"),
                ("缓存读取", "读取"),
                ("未命中输入", "未命中"),
                ("输出", "输出"),
                ("缓存命中率百分比", "命中率"),
            ],
        );
    }
    if detail == "overview" {
        return summary_rows(data);
    }
    if rows.is_empty() {
        return empty("暂无记录", "换一个统计维度或日期范围。");
    }
    let mut out = String::new();
    if detail == "quota" {
        out = table(
            rows,
            &[
                ("时间", "时间"),
                ("额度组", "额度组"),
                ("分钟", "窗口分钟"),
                ("剩余百分比", "剩余"),
                ("重置时间", "重置时间"),
            ],
        );
    } else {
        let key = match detail {
            "models" => "模型与强度",
            "builds" => "版本",
            "threads" | "agents" => "编号",
            "turns" | "tasks" => "轮次",
            _ => "时间",
        };
        for x in rows {
            let name = text(&x[key]);
            let mut body = details(x);
            let thread = if x["会话"].is_string() {
                string(&x["会话"])
            } else {
                string(&x["编号"])
            };
            let mut links = String::new();
            if history_id(thread) {
                links += &btn(
                    "会话用量",
                    "",
                    shift(json!({"thread":thread,"page":0,"detail":"requests"})),
                );
                links += &apply("routes", json!({"thread":thread}), "查看路由");
                links += &apply("resume", json!({"search":thread}), "接续任务");
            }
            let version = string(&x[key])
                .strip_prefix("Studio ")
                .unwrap_or_else(|| string(&x[key]));
            if detail == "builds" && history::valid_build(version) {
                links += &btn(
                    "仅看该版本",
                    "",
                    shift(json!({"build":version,"page":0,"detail":"models"})),
                )
            }
            if !links.is_empty() {
                body += &format!("<div class=\"line taskbar\">{links}</div>")
            }
            let desc = if x["请求"].is_number() {
                format!(
                    "{} 条 · 命中 {}",
                    num(&x["请求"]),
                    pct(&x["缓存命中率百分比"])
                )
            } else {
                format!("{} · {}", text(&x["模型"]), pct(&x["命中率百分比"]))
            };
            let title = format!(
                "<span class=\"detail-name\">{name}</span> <small>{desc}</small> <span class=\"right-label\">未命中 {}</span>",
                amount(&x["未命中输入"])
            );
            out += &expand(&title, &body);
        }
        out = format!("<div class=\"card\">{out}</div>")
    }
    out + &pager(list, "page")
}
fn history_id(s: &str) -> bool {
    crate::hex_id(s, 8, 32)
}
fn cache(ctx: &App, s: &V, r: &V, stage: &str) -> String {
    let h = &r["缓存健康"];
    let lost = millis(&r["总计"]["未命中输入"]).max(0) as f64;
    let mut bars = String::new();
    let mut captions = String::new();
    for (key, name, color) in [
        ("增长内未命中", "新增部分未命中", "var(--ring)"),
        ("原前缀差额", "旧前缀差额", "var(--light)"),
        ("无法拆分", "无法拆分", "var(--track)"),
    ] {
        let width = (millis(&h[key]).max(0) as f64 * 100. / lost.max(1.)).min(100.);
        let _ = write!(
            bars,
            "<i style=\"background:{color};width:{width:.3}%\"></i>"
        );
        let _ = write!(
            captions,
            "<div><span class=\"muted\"><i class=\"dot\" style=\"background:{color}\"></i>{name}</span><strong>{}</strong><small>{:.1}%</small></div>",
            num(&h[key]),
            width
        );
    }
    let mut out = group(
        "未命中输入拆分",
        &card(&format!(
            "<div class=\"cache-stack\">{bars}</div><div class=\"cache-parts\">{captions}</div><p class=\"help\">前缀连续时，用前一次的输入作基线。新输入也可能命中缓存；旧前缀差额不等于服务端过期。其余样本不推断原因。</p>{}{}",
            savings::spikes(s, &h["大额未命中"]),
            savings::context(h)
        )),
        "",
    );
    out += &savings::hotspots(ctx, s, r);
    out += &group("请求间隔与命中率", &interval::plot(h), "");
    let health = pairs(&[
        ("完整前缀", num(&h["完整前缀"])),
        ("前缀切换", num(&h["切换"])),
        ("新基线", num(&h["新基线"])),
        ("流已结束", num(&h["已结束"])),
        ("流中断", num(&h["中断"])),
        ("未确认结束", num(&h["未确认"])),
        ("原加权误差", pct(&h["原加权误差"])),
        ("校准后误差", pct(&h["校准加权误差"])),
        ("已校准", num(&h["已校准"])),
        ("长间隔整理段数", num(&h["长间隔整理"])),
    ]);
    out += &group("请求完成与上下文校准", &card(&health), "");
    let removal = &h["推理移除"];
    let reported = millis(&removal["已报告请求"]);
    let counts = &removal["明细"];
    let detail = if reported > 0 {
        let summary = pairs(&[
            ("报告移除的请求", num(&removal["涉及请求"])),
            ("移除条目", num(&counts["移除条目"])),
            ("前缀不符", num(&counts["前缀不符"])),
            ("模型不符", num(&counts["模型不符"])),
            ("轮次边界", num(&counts["轮次边界"])),
            ("其他", num(&counts["其他"])),
        ]);
        card(&format!(
            r#"{summary}<p class="help">只统计服务端报告的条目，不是 Token 数，也不等于缓存未命中。另有 {} 条请求没有可用报告。</p>"#,
            num(&removal["未报告请求"])
        ))
    } else {
        empty(
            "没有可用报告",
            "服务端未返回变换明细，或本次没有记录缓存诊断。无法据此判断是否移除了推理条目。",
        )
    };
    out += &group(
        "推理条目移除",
        &detail,
        &chip(&format!("已报告 {reported} 条请求"), ""),
    );
    if millis(&h["长间隔评估"]) > 0 {
        let decisions = pairs(&[
            ("评估请求", num(&h["长间隔评估"])),
            ("实际缩短", num(&h["长间隔缩短请求"])),
            ("少发送正文", savings::bytes(&h["长间隔缩短字节"])),
        ]);
        out += &group(
            "长间隔续接",
            &card(&format!(
                "{decisions}<p class=\"help\">只计本次新增的缩短量，重复沿用不再累计。字节数不等于节省的 Token。</p>"
            )),
            "",
        );
    }
    let mut compare = String::new();
    for name in ["压缩合计", "压缩后首条"] {
        let x = &r[name];
        let _ = write!(
            compare,
            "<div><h3>{name}</h3>{}</div>",
            pairs(&[
                ("请求", num(&x["请求"])),
                ("零命中", num(&x["零命中"])),
                ("缓存读取", num(&x["缓存读取"])),
                ("输入命中率", pct(&x["缓存命中率百分比"]))
            ])
        );
    }
    let prefix_note = if millis(&h["压缩后可比"]) > 0 {
        format!(
            "<p class=\"help\">前两项一致：{} / {} 次。这里只核对请求开头；实际命中见缓存读取。</p>",
            num(&h["压缩后前两项一致"]),
            num(&h["压缩后可比"])
        )
    } else {
        String::new()
    };
    out += &group(
        "压缩前后",
        &card(&format!(
            "<div class=\"double\">{compare}</div>{prefix_note}<p class=\"help\">配对输入缩短比例：{}。压缩请求和压缩后的第一条请求分别计量。</p>{stage}",
            pct(&r["压缩后首条"]["输入缩短比例百分比"])
        )),
        "",
    );
    if !array(&r["零命中压缩样本"]).is_empty() {
        out += &group(
            "零命中压缩样本",
            &table(
                array(&r["零命中压缩样本"]),
                &[
                    ("时间", "时间"),
                    ("会话", "会话"),
                    ("类别", "类型"),
                    ("输入", "输入"),
                ],
            ),
            "",
        )
    }
    let a = &r["本地上下文估算"];
    if a.is_object() {
        out += &group(
            "本地工具归档",
            &card(
                &(details(a)
                    + "<p class=\"help\">本地预览只估算上下文缩短量，不表示节省的订阅额度。</p>"),
            ),
            "",
        );
    }
    out
}
pub fn view(ctx: &App, s: &V, is_cache: bool, enhanced: bool) -> Res<String> {
    let detail = label(&s["detail"], if is_cache { "issues" } else { "models" });
    let period = label(&s["period"], "today");
    let mut args =
        json!({"view":"usage","detail":detail,"period":period,"family":s["family"]!=false});
    for key in ["thread", "build", "page"] {
        if let Some(v) = s.get(key) {
            args[key] = v.clone()
        }
    }
    if period == "custom" {
        let d = history::day(now());
        for key in ["from", "to"] {
            args[key] = json!(label(&s[key], &d))
        }
    }
    let r = operations::usage_page(ctx, &args, is_cache)?;
    // 只生成一次，使页首定位动作和当前筛选内实际可见的标题始终成对。
    let stage = if is_cache {
        phase::render(&r["缓存健康"]["压缩收益"], crate::revisions::enabled(ctx, "B14"))
    } else {
        String::new()
    };
    let date = format!(
        "{} 至 {} · 后台和共享历史按响应去重",
        string(&r["开始日期"]),
        string(&r["结束日期"])
    );
    let mut out = heading(
        if is_cache {
            "缓存诊断"
        } else {
            "用量统计"
        },
        &date,
        "",
    ) + &filters(s, &r, enhanced)
        + &headline(&r, !stage.is_empty());
    if flag(&r["allowance"]["low"]) {
        out += &note(&monitor::warning(&r["allowance"]), true)
    }
    if is_cache {
        out += &cache(ctx, s, &r, &stage)
    } else if !matches!(detail, "uncached" | "tool") {
        out += &timeline(array(&r["按日期"]));
        out += &quota(&r);
        let m = &r["routeHint"];
        if m.is_object() {
            out += &format!(
                "<div class=\"between card inset hint\"><span>近 24 小时 · {}/{} 条有返回标识，{} 条疑似降档</span>{}</div>",
                num(&m["known"]),
                num(&m["total"]),
                num(&m["lower"]),
                apply("routes", json!({}), "路由检测")
            );
        }
    }
    out += &group(
        "用量明细",
        &entries(&r, detail),
        &select("detail", "统计维度", &MODES, detail),
    );
    let coverage = &r["统计覆盖"];
    let index = &r["历史加速"];
    let mut about = details(coverage);
    if index.is_object() {
        about += &format!("<h4>历史索引</h4>{}", details(index))
    }
    let warnings = millis(&r["忽略异常"]) + millis(&r["无法读取的文件"]);
    if warnings > 0 {
        about += &note(
            &format!(
                "跳过 {} 条格式异常的记录；{} 个文件未能读取。",
                num(&r["忽略异常"]),
                num(&r["无法读取的文件"])
            ),
            true,
        )
    }
    out += &format!(
        "<section class=\"section card\">{}</section>",
        expand(
            &format!(
                "统计覆盖 · 可读 {} / {} 个会话",
                num(&coverage["可读会话"]),
                num(&coverage["候选会话"])
            ),
            &about
        )
    );
    Ok(out)
}
