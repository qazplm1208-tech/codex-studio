//! 缓存页和工具明细共用同一份本地计数。字节、Token 和服务端额度分开显示。
use super::*;

pub(super) fn bytes(v: &V) -> String {
    let Some(n) = v.as_u64() else {
        return "—".into();
    };
    for (scale, name) in [
        (1_u64 << 30, "GiB"),
        (1_u64 << 20, "MiB"),
        (1_u64 << 10, "KiB"),
    ] {
        if n >= scale {
            return format!("{:.1} {name}", n as f64 / scale as f64);
        }
    }
    format!("{n} B")
}

fn target(s: &V, detail: &str) -> V {
    let mut state = json!({"detail":detail,"page":0});
    for key in ["thread", "family", "period", "from", "to", "build"] {
        if let Some(v) = s.get(key) {
            state[key] = v.clone();
        }
    }
    state
}

fn bar(value: &V) -> String {
    let width = value.as_f64().unwrap_or_default().clamp(0., 100.);
    format!(
        "<span class=\"cost-track\" aria-hidden=\"true\"><i style=\"width:{width:.2}%\"></i></span>"
    )
}

// 原拆分按输入段计量，这里按整条响应看未命中的集中程度。两者不能叠进同一条图。
pub(super) fn spikes(s: &V, data: &V) -> String {
    let (Some(limit), Some(known), Some(total), Some(count), Some(missed)) = (
        data["门槛"].as_u64(),
        data["有读数响应"].as_u64(),
        data["已知未命中输入"].as_u64(),
        data["响应"].as_u64(),
        data["未命中输入"].as_u64(),
    ) else {
        return String::new();
    };
    let mut out = String::from(
        r#"<div class="cost-measure" id="usage-spikes"><div class="between"><h3>大额未命中占比</h3>"#,
    );
    if total > 0 {
        let action = bind(&go("home", target(s, "uncached")));
        let _ = write!(
            out,
            r#"<button type="button" class="link line" aria-label="查看全部响应排行（含旧记录）" title="按未命中量从高到低，展开单条响应可查看准确数值" id="spike-responses" {action}>查看全部响应排行<span>（含旧记录）</span></button>"#
        );
    }
    out += "</div>";
    if known == 0 {
        out += r#"<p class="help">没有可确认的缓存读数，无法计算占比。</p>"#;
    } else if total == 0 {
        out += r#"<p class="help">有读数的响应没有未命中输入，占比不适用。</p>"#;
    } else {
        let ratio = &data["占已知未命中百分比"];
        let share = match ratio.as_f64() {
            Some(0.) if missed > 0 => "不足 0.01%".into(),
            Some(100.) if missed < total => "超过 99.99%".into(),
            _ => pct(ratio),
        };
        let _ = write!(
            out,
            "<p>仅看有明确读数的 {} 条响应：{} 条单次未命中超过 {} Token。大额未命中 / 已知未命中：{} / {} Token（<strong>{share}</strong>）。</p>{}",
            num(&json!(known)), num(&json!(count)), num(&json!(limit)), num(&json!(missed)), num(&json!(total)), bar(ratio)
        );
    }
    if millis(&data["旧版零值响应"]) > 0 {
        let _ = write!(
            out,
            r#"<p class="help">另有 {} 条旧记录（{} 个输入 Token）无法区分零读取和缺少读数，未计入本项。</p>"#,
            num(&data["旧版零值响应"]), num(&data["旧版零值输入"])
        );
    }
    let scenes = array(&data["场景"]);
    if !scenes.is_empty() {
        let lead = scenes.iter().take(2)
            .map(|v| format!("{} {}", text(&v["场景"]), pct(&v["占大额百分比"])))
            .collect::<Vec<_>>().join(" · ");
        let mut body = table(scenes, &[
            ("场景", "观察场景"), ("响应", "响应"),
            ("未命中输入", "未命中输入"), ("占大额百分比", "占大额未命中"),
        ]);
        for scene in scenes {
            let part = &scene["其中首差为工具结果"];
            if millis(&part["响应"]) > 0 {
                let _ = write!(
                    body,
                    r#"<p class="help">窗口变化中，{} 条的首处差异是工具结果，共 {} 个未命中 Token，已包含在上表中。</p>"#,
                    num(&part["响应"]), num(&part["未命中输入"])
                );
            }
        }
        body += r#"<p class="help">每条大额响应只计一次，按整条未命中量归类，不与上方拆分相加。场景是同时观察到的信号，不能据此判断缓存过期。</p>"#;
        out += &expand(&format!("占大额未命中量：{lead}"), &body);
    }
    out + "</div>"
}

pub(super) fn context(h: &V) -> String {
    let parts = array(&h["无法拆分明细"]);
    if parts.is_empty() {
        return String::new();
    }
    let first = &parts[0];
    let title = format!(
        "无法拆分的记录中，{}最多 · {} Token",
        text(&first["场景"]),
        amount(&first["未命中输入"])
    );
    expand(
        &title,
        &(table(
            parts,
            &[
                ("场景", "当时的情况"),
                ("响应", "响应"),
                ("未命中输入", "未命中输入"),
            ],
        ) + "<p class=\"help\">每条仅列一次。首次观测只代表本进程没有上次请求记录，不代表新对话或缓存过期。</p>"),
    )
}

fn note_for(tool: &str, enabled: bool) -> &'static str {
    if !enabled && matches!(tool, "终端" | "代码执行" | "读取与检索" | "工作区阅读")
    {
        return "工作区阅读当前已关闭。需要批量读取时，可在“缓存与工具结果”中启用。";
    }
    match tool {
        "终端" | "代码执行" | "读取与检索" => {
            "查代码时，可用 studio_read 一次读多段或只取匹配行附近的内容。"
        }
        "归档回读" => "多处核对可用 ids 一次取回，编号后加 #L5-L20 限定行段。",
        "工作区阅读" => "重复核对同一页时，用 known 附上页标记；内容不变就只返回确认。",
        "网络" => "需要复查时，用页面定位信息读取原段，避免反复载入整页。",
        _ => "这里只看新增结果，不重复累加下一次请求继续携带的历史。",
    }
}

pub(super) fn hotspots(ctx: &App, s: &V, r: &V) -> String {
    let rows = array(&r["未命中会话排行"]);
    let fresh = &r["新增输入"];
    if rows.is_empty() && !fresh["样本"].as_u64().is_some_and(|v| v > 0) {
        return String::new();
    }
    let names = flag(&s["showTitles"]);
    let ids: Vec<_> = rows.iter().take(5).map(|v| string(&v["编号"])).collect();
    let titles = if names {
        history::display_titles(ctx, &ids).unwrap_or_default()
    } else {
        Default::default()
    };
    let toggle = if rows.is_empty() {
        String::new()
    } else {
        btn(
            if names {
                "隐藏标题"
            } else {
                "显示本机标题"
            },
            "",
            shift(json!({"showTitles":!names})),
        )
    };
    let mut left = String::from(
        "<div class=\"between\"><h3>未命中较多的会话</h3><span class=\"caption\">Token · 占比</span></div>",
    );
    if rows.is_empty() {
        left.push_str("<p class=\"help\">没有未命中输入。</p>");
    }
    for v in rows.iter().take(5) {
        let id = string(&v["编号"]);
        if !crate::hex_id(id, 12, 12) {
            continue;
        }
        let mut state = target(s, "uncached");
        let title = titles
            .get(id)
            .map(|t| {
                format!(
                    r#"<span class="cost-name" title="{}">{}</span>"#,
                    esc(t),
                    esc(t)
                )
            })
            .unwrap_or_else(|| format!("<small>{id}</small>"));
        state["thread"] = json!(id);
        state["family"] = json!(false);
        let _ = write!(
            left,
            "<button type=\"button\" class=\"cost-link\" {} title=\"按未命中量从高到低查看此会话的响应\"><span>{} {title}</span><b>{}</b><small>{}</small>{}</button>",
            bind(&go("home", state)),
            text(&v["执行者"]),
            amount(&v["未命中输入"]),
            pct(&v["占比百分比"]),
            bar(&v["占比百分比"])
        );
    }
    if names && !ids.is_empty() && titles.len() < ids.len() {
        left.push_str(r#"<small>未能唯一匹配本机标题的会话仍显示编号。</small>"#);
    }
    let by_role = table(
        array(&r["按执行者"]),
        &[
            ("执行者", "执行者"),
            ("请求", "响应"),
            ("未命中输入", "未命中"),
            ("缓存命中率百分比", "命中率"),
        ],
    );
    left += &expand("按主会话、子代理和内部任务查看", &by_role);
    let mut right = format!(
        "<div class=\"between\"><h3>新增工具结果</h3>{}</div>",
        apply("home", target(s, "tool"), "工具明细")
    );
    let tools = array(&fresh["按工具"]);
    if let Some(first) = tools.first().filter(|_| millis(&fresh["工具结果字节"]) > 0) {
        let _ = write!(
            right,
            "<p class=\"cost-measure\"><strong>{}</strong> <small>占新增输入 {}</small></p>",
            bytes(&fresh["工具结果字节"]),
            pct(&fresh["工具结果占比百分比"])
        );
        for tool in tools
            .iter()
            .take(3)
            .filter(|v| millis(&v["新增结果字节"]) > 0)
        {
            let _ = write!(
                right,
                "<div class=\"cost-item\"><span>{}</span><b>{}</b><small>{}</small>{}</div>",
                text(&tool["工具"]),
                bytes(&tool["新增结果字节"]),
                pct(&tool["占比百分比"]),
                bar(&tool["占比百分比"])
            );
        }
        let _ = write!(
            right,
            "<p class=\"help\">{} 条可比响应。{}</p>",
            num(&fresh["样本"]),
            note_for(
                string(&first["工具"]),
                ctx.config().is_ok_and(|c| flag(&c["workspaceRead"]))
            )
        );
    } else if millis(&fresh["样本"]) > 0 {
        let _ = write!(
            right,
            "<p class=\"help\">{} 条可比响应中没有新增的工具结果。</p>",
            num(&fresh["样本"])
        );
    } else {
        right.push_str("<p class=\"help\">暂无可比记录。c9 起，后台用量统计与缓存诊断同时开启，且连续请求前缀一致时才统计新增量。不会把旧数据算成零。</p>");
    }
    let body = format!("<div class=\"cost-grid\"><div>{left}</div><div>{right}</div></div>");
    group("开销定位", &card(&body), &toggle)
}

pub(super) fn tools(r: &V) -> String {
    let v = &r["新增输入"];
    let mut out = String::new();
    if millis(&v["样本"]) > 0 {
        let _ = write!(
            out,
            "<div class=\"card inset\"><h3>仅看连续请求的新增部分</h3><div class=\"cache-parts cost-numbers\">"
        );
        for (label, value, hint) in [
            (
                "新增输入",
                bytes(&v["新增字节"]),
                format!("{} 条可比响应", num(&v["样本"])),
            ),
            (
                "其中工具结果",
                bytes(&v["工具结果字节"]),
                format!("占新增输入 {}", pct(&v["工具结果占比百分比"])),
            ),
            (
                "预览缩短正文",
                bytes(&v["预览缩短字节"]),
                format!("{} 次请求保留了旧前缀", num(&v["前缀保护请求"])),
            ),
        ] {
            let _ = write!(
                out,
                "<div><span class=\"caption\">{label}</span><strong>{value}</strong><small>{hint}</small></div>"
            );
        }
        out.push_str("</div><p class=\"help\">新增输入按请求项的本地序列化字节统计。缩短量只比较新工具原文和预览，不含重用的旧预览。两者都不是服务端 Token 或订阅扣费。</p>");
        if millis(&v["合并传输字节"]) > 0 {
            let _ = write!(
                out,
                r#"<p class="help">本机有 {} 工具正文只传给归档进程一次，省去重复传送。</p>"#,
                bytes(&v["合并传输字节"])
            );
        }
        out.push_str(r#"<div class="cost-table">"#);
        out += &table(
            array(&v["按工具"]),
            &[
                ("工具", "工具"),
                ("调用", "调用"),
                ("结果", "结果"),
                ("新增结果字节", "字节"),
                ("占比百分比", "占比"),
            ],
        );
        out.push_str("</div>");
        out += &expand(
            "按新增内容类型查看",
            &table(
                array(&v["按内容"]),
                &[
                    ("类别", "请求项"),
                    ("新增字节", "新增字节"),
                    ("占比百分比", "新增占比"),
                ],
            ),
        );
        out += &expand(
            "文件阅读与归档回读怎么用",
            r#"<p>可以对 Codex 说：“用 studio_read 从 src/lib.rs 和 src/main.rs 查找 cache，带前后两行。”也可以指定 src/lib.rs#L5-L20 只读一段。</p><p>核对多个归档位置时，要求它把编号和行号放进一次 read 的 ids 数组。每次最多 6 段，只读当前会话。</p><p class="help">此处仅显示示例，不会发送请求。文件读取沿用当前环境权限，实际读取的内容将随对话发给所选模型。</p>"#,
        );
        out.push_str("</div>");
    } else {
        out += &note(
            "尚无连续请求的新增量。下面的历史统计会重复计入同一段结果。",
            false,
        );
    }
    let history = table(
        array(&r["工具输入估算"]),
        &[
            ("工具", "工具"),
            ("请求数", "请求"),
            ("调用出现次数", "调用"),
            ("结果出现次数", "结果"),
            ("输入结果字节", "输入字节"),
            ("估算Token", "估算 Token"),
        ],
    );
    out + &card(&expand(
        "完整输入中的工具结果（含历史重复）",
        &(history + "<p class=\"help\">按字节粗估，不代表新增量、未命中量或账单。</p>"),
    ))
}
