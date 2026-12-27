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
