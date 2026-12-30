//! 续接、快照和程序更新。页面只持有匿名会话、备份和任务编号，不向工具传入文件路径。
use super::*;
fn size(n: &V) -> String {
    let v = n.as_f64().unwrap_or_default();
    if v >= 1048576. {
        format!("{} MiB", num(&json!(v / 1048576.)))
    } else if v >= 1024. {
        format!("{} KiB", num(&json!(v / 1024.)))
    } else {
        format!("{} 字节", num(n))
    }
}
fn open(thread: &V) -> String {
    btn(
        "完整打开",
        "",
        json!({"call":"studio_open","args":{"thread":thread},"pass":true}),
    )
}
// 预览不是 Markdown 执行环境。保持文字顺序，只给表格和围栏代码分段，全部内容按纯文本转义。
fn note_preview(data: &V) -> String {
    let note = data["notePreview"]
        .as_str()
        .unwrap_or_else(|| string(&data["note"]));
    if data.get("notePreview").is_none() && !flag(&data["previewClipped"]) {
        return format!(r#"<pre class="note-body">{}</pre>"#, esc(note));
    }
    let mut out = String::from(r#"<div class="note-body note-layout">"#);
    let mut fence = None;
    let mut block = "";
    for line in note.split_inclusive('\n') {
        // 截断的代码围栏不能把后面的记录说明吞进代码段。
        if line.starts_with("需要核对细节时，")
            || line.starts_with("未确认进度：")
            || line.starts_with("部分记录未完整写入")
        {
            fence = None;
        }
        let content = line.trim_start();
        let content = content.strip_prefix("- ").unwrap_or(content);
        let marker = ["~~~", "```"]
            .into_iter()
            .find(|token| content.starts_with(token));
        let kind = if fence.is_some() || marker.is_some() {
            "code"
        } else if content.starts_with('|') {
            "table"
        } else {
            ""
        };
        if kind != block {
            if !block.is_empty() {
                out.push_str("</code>");
            }
            if !kind.is_empty() {
                let _ = write!(out, r#"<code class="note-block note-{kind}">"#);
            }
            block = kind;
        }
        out.push_str(&esc(line));
        if let Some(token) = marker {
            if fence == Some(token) {
                fence = None
            } else if fence.is_none() {
                fence = marker
            }
        }
    }
    if !block.is_empty() {
        out.push_str("</code>");
    }
    out.push_str("</div>");
    if flag(&data["previewClipped"]) {
        out.push_str(r#"<p class="help">部分摘录已截短。点“完整打开”可查看原会话。</p>"#);
    }
    out
}
#[cfg(test)]
#[test]
fn preview_never_parses_markup_or_mixes_clipped_code_with_notes() {
    let example = "| 项目 | 进度 |\n| A | 正常 |\n~~~html\n<div onclick=\"test()\">\n需要核对细节时，请查看原会话。";
    let result = note_preview(&json!({"notePreview":example,"previewClipped":true}));
    assert_eq!(result.matches("<code ").count(), 2);
    assert!(result.contains("</code>需要核对细节时"));
    assert!(result.contains("&lt;div onclick=&quot;test()&quot;&gt;"));
    assert!(result.contains("部分摘录已截短"));
    let legacy = note_preview(&json!({"note":"以前的笔记\n<内容>"}));
    assert_eq!(
        legacy,
        "<pre class=\"note-body\">以前的笔记\n&lt;内容&gt;</pre>"
    );
}
pub fn tasks(ctx: &App, s: &V, enhanced: bool) -> Res<String> {
    let mut out = heading(
        "接续任务",
        "保留原会话，按需预览一份用于新会话的精简笔记。",
        "",
    );
    if !string(&s["thread"]).is_empty() {
        let confirmed = flag(&s["confirmed"]);
        let d = operations::query(
            ctx,
            &json!({"view":"preview","thread":s["thread"],"confirmed":confirmed}),
        )?;
        let back = btn(
            "返回列表",
            "",
            shift(json!({"thread":"","confirmed":false})),
        );
        let _ = write!(
            out,
            "<div class=\"between taskbar\">{back}{}</div>",
            open(&d["thread"])
        );
        let mut switch = String::new();
        if flag(&d["previous"]) {
            switch = btn(
                if confirmed {
                    "查看最新记录"
                } else {
                    "查看上次完整记录"
                },
                "",
                shift(json!({"confirmed":!confirmed})),
            );
        }
        if flag(&d["interrupted"]) {
            out += &note(
                "上次任务可能中断。请先核对最近完成的操作，再决定接续哪份记录。",
                true,
            )
        }
        if flag(&d["allowance"]["low"]) {
            out += &note(&monitor::warning(&d["allowance"]), true)
        }
        let cost = format!(
            "匿名编号 {} · 原输入约 {} Token · 笔记 {}",
            text(&d["thread"]),
            num(&d["input"]),
            size(&d["noteBytes"])
        );
        let excerpt = if flag(&d["previewClipped"]) {
            " · 部分摘录已截短"
        } else {
            ""
        };
        let body = format!(
            r#"<div class="card inset"><p class="caption">{cost}{excerpt}</p>{}</div>"#,
            note_preview(&d)
        );
        out += &group(
            if confirmed {
                "上次完整笔记"
            } else {
                "预览续接笔记"
            },
            &body,
            &switch,
        );
        let action = btn(
            "用这份笔记接续…",
            "primary",
            json!({"call":"studio_continue",
       "args":{"accept":true,"thread":d["thread"],"digest":d["digest"],"confirmed":confirmed},
       "confirm":["创建新会话？","只把预览中的内容写入新会话，不自动发送模型请求。原会话和附件仍保留。","创建并打开"],
       "to":"resume"}),
        );
        out += &format!("<div class=\"end taskbar\">{action}</div>");
        return Ok(out);
    }
    let search = string(&s["search"]);
    let data = operations::query(
        ctx,
        &json!({"view":"tasks","search":search,"page":millis(&s["page"])}),
    )?;
    let hint = if enhanced {
        "标题或编号"
    } else {
        "搜索会话标题或匿名编号"
    };
    let _ = write!(
        out,
        "<div class=\"line searchline\"><input id=\"search\" type=\"search\" maxlength=\"112\" aria-label=\"搜索会话标题或匿名编号\" placeholder=\"{hint}\" data-enter=\"task-search\" value=\"{}\"><button class=\"btn\" id=\"task-search\" {}>搜索</button>{}</div>",
        esc(search),
        bind(&json!({"fields":["search"],"set":{"page":0}})),
        if search.is_empty() {
            String::new()
        } else {
            apply("resume", json!({}), "清除")
        }
    );
    let light = flag(&data["enabled"]);
    if !light {
        out += &note("精简续接已关闭，仍可完整打开旧会话。", false)
    }
    if flag(&data["allowance"]["low"]) {
        out += &note(&monitor::warning(&data["allowance"]), true)
    }
    let mut list = String::new();
    for item in array(&data["items"]) {
        let id = &item["thread"];
        let h = &item["hint"];
        let mut bar = open(id);
        let mut desc = format!("{} · {}", text(id), date(&item["time"]));
        if let Some(n) = h["input"].as_u64().filter(|n| *n > 0) {
            let _ = write!(desc, " · 上次输入 {} Token", amount(&json!(n)));
        }
        if flag(&h["expensive"]) {
            desc += " · 长上下文，建议先预览"
        }
        if light {
            bar += &btn(
                "精简预览",
                if flag(&h["expensive"]) { "primary" } else { "" },
                shift(json!({"thread":id,"confirmed":false})),
            )
        }
        let _ = write!(
            list,
            "<div class=\"row\"><div><h3>{}</h3><p>{desc}</p></div><div class=\"end\">{bar}</div></div>",
            text(&item["title"])
        );
    }
    if list.is_empty() {
        out += &empty("没有找到会话", "可换一个关键词，或确认当前共享的聊天目录。")
    } else {
        let top = if enhanced {
            page_buttons(&data, "page", true)
        } else {
            String::new()
        };
        out += &group(
            &format!("本机会话 · {} 条", num(&data["size"])),
            &format!(
                "<div class=\"card inset tasks\">{list}</div>{}",
                pager(&data, "page")
            ),
            &top,
        )
    }
    Ok(out)
}
fn job(j: &V, refresh: &mut i32) -> String {
    if !j.is_object() {
        return String::new();
    }
    let phase = string(&j["phase"]);
    let busy = flag(&j["busy"]);
    let msg = match phase {
        "queued" => "已确认下载。若未出现独立进度窗口，退出后使用“更新 Codex Studio”继续。",
        "starting" => "正在启动更新任务…",
        "checking" => "正在检查 GitHub 正式版…",
        "downloading" => "独立更新器正在下载。关闭聊天窗口不会取消更新。",
        "launching" => "正在打开安装向导…",
        "waiting" => "等待退出 Studio 后回退。请先保存其他窗口中的工作。",
        "complete" => "已检查正式版。",
        "wizard" => "已启动独立安装向导。在向导中点“更新”，再从托盘退出 Studio，向导会自动继续。",
        "cancelled" => "任务已取消。",
        "changed" => "正式版已变化，请重新检查。",
        "failed" => "任务未完成。请检查网络、磁盘空间和安装目录后重试。",
        _ => return String::new(),
    };
    if busy {
        *refresh = if phase == "waiting" { 5000 } else { 1200 };
    }
    let cancel = if busy
        && matches!(
            phase,
            "queued" | "starting" | "waiting" | "checking" | "downloading"
        ) {
        btn(
            "取消",
            "",
            json!({"call":"studio_cancel","args":{"id":j["id"]},"notice":"已请求取消。"}),
        )
    } else {
        String::new()
    };
    let mut out = format!("<div class=\"between\"><b>{msg}</b>{cancel}</div>");
    if phase == "downloading" && millis(&j["total"]) > 0 {
        let p = (millis(&j["bytes"]) as f64 * 100. / millis(&j["total"]) as f64).clamp(0., 100.);
        let _ = write!(
            out,
            "<div class=\"track\"><i style=\"width:{p:.1}%\"></i></div><p class=\"caption\">{} / {} · {p:.1}%</p>",
            size(&j["bytes"]),
            size(&j["total"])
        );
    }
    card(&out)
}
pub fn updates(ctx: &App, s: &V, refresh: &mut i32) -> Res<String> {
    let data = operations::query(ctx, &json!({"view":"status"}))?;
    let busy = flag(&data["job"]["busy"]);
    let action = if busy {
        String::new()
    } else {
        btn(
            "检查更新",
            "",
            json!({"call":"studio_check","notice":"正在检查 GitHub 正式版。"}),
        )
    };
    let mut out = heading(
        "更新和备份",
        "Studio 从 GitHub 获取正式版；官方界面从微软签名的原包提取。",
        &action,
    );
    out += &job(&data["job"], refresh);
    let mut info = pairs(&[
        ("Studio", text(&data["version"])),
        ("最新正式版", text(&data["latest"])),
        ("固定引擎", "0.177.4".into()),
        ("成功检查", date(&data["lastSuccess"])),
        ("原版界面", text(&data["official"])),
        ("本地原包", text(&data["cached"])),
        ("原包检查", date(&data["checked"])),
        ("可回退版本", text(&data["previous"])),
    ]);
    for k in ["note", "reason", "error"] {
        if !string(&data[k]).is_empty() {
            info += &note(string(&data[k]), k == "error")
        }
    }
    let mut actions = btn(
        "查看发行说明",
        "",
        json!({"call":"studio_release_page","pass":true}),
    );
    if !busy && flag(&data["newer"]) {
        let latest = &data["latest"];
        actions += &btn(
            "下载并安装…",
            "primary",
            json!({"call":"studio_upgrade","args":{"accept":true,"version":latest},
       "confirm":[format!("下载 Studio {}？",string(latest)),"由独立更新器从 GitHub 下载并核验安装包。打开向导后点“更新”，保存工作并从托盘退出 Studio；向导会等你退出。","下载并校验"]}),
        )
    }
    if !busy && !string(&data["previous"]).is_empty() {
        let prev = &data["previous"];
        actions += &btn(
            "回退上一版…",
            "warn",
            json!({"call":"studio_rollback","args":{"accept":true,"version":prev},
       "confirm":[format!("退出后回退到 {}？",string(prev)),"只切回上一份已核验的程序，不覆盖当前聊天和配置。在退出前可以取消。","安排回退"]}),
        )
    }
    if !actions.is_empty() {
        info += &format!("<div class=\"line taskbar\">{actions}</div>")
    }
    out += &group("版本信息", &card(&info), "");
    let snapshots = operations::query(ctx, &json!({"view":"snapshots"}))?;
    let mut rows = String::new();
    for item in array(&snapshots["items"]) {
        let id = &item["id"];
        let verify = btn(
            "核验",
            "",
            json!({"call":"studio_query","args":{"view":"verify","backup":id},"pass":true,"notice":"快照内的文件已逐项核验。"}),
        );
        let export = btn(
            "导出…",
            "",
            json!({"call":"studio_export","args":{"backup":id,"accept":true},"pass":true,
    "confirm":["导出这份快照？","先校验文件，再导出到本机单独的新目录，不覆盖正式配置。导出的内容可能包括本机偏好和归档，请妥善保管。","核验并导出"]}),
        );
        let _ = write!(
            rows,
            "<div class=\"row mob\"><div><h3>{} · {}</h3><p>{} 个文件 · 新增 {} · 复用 {} 个块</p></div><div class=\"end\">{verify}{export}</div></div>",
            date(&item["created"]),
            text(&item["version"]),
            num(&item["count"]),
            size(&item["newBytes"]),
            num(&item["reused"])
        );
    }
    let body = if rows.is_empty() {
        empty("暂无可用快照", "启用自动备份后，会在下次覆盖升级前创建。")
    } else {
        card(&rows)
    };
    let extra = if flag(&data["values"]["autoBackup"]) {
        format!("保留 {} 份", num(&data["values"]["backupRetention"]))
    } else {
        "自动备份已关".into()
    };
    out += &group("升级前快照", &body, &chip(&extra, ""));
    out += &note(
        "程序回退不会还原聊天数据库。这里的快照不替代对共享聊天目录和附件的单独备份。",
        false,
    );
    let _ = s;
    Ok(out)
}
/// 仅由原版窗口的私有设置页调用，未向其他宿主注册新动作。
pub(crate) fn revision_controls(ctx: &App) -> String {
    let data = match crate::revisions::page_data(ctx) {
        Ok(v) => v,
        Err(error) => return note(&format!("暂时无法读取迭代开关：{error}"), true),
    };
    render_revisions(&data)
}
// 只列配置上可以确定的阻断条件，不根据尚无样本、未触发或当前会话状态推断开关失效。
// 页面能修改的条件按控件编号引用，保存成功后由同一页重新判断，不在这里缓存开关值。
fn revision_dependencies(id: &str, conditions: &V) -> Option<V> {
    let keys: &[&str] = match id {
        "B03" | "B26" => &["workspaceRead", "deduplicate"],
        "B05" | "B11" | "B18" => &["taskMemory"],
        "B12" => &["taskMemory", "subagentTools"],
        "B14" => &["usageStats", "cacheDiagnostics", "taskMemory"],
        "B15" | "B16" | "B19" => &[],
        "B20" => &[
            "revision-B14",
            "usageStats",
            "cacheDiagnostics",
            "routeMonitor",
            "taskMemory",
        ],
        "B23" | "B25" => &["revision-B17"],
        "B24" => &["revision-B17", "deduplicate"],
        "B28" => return Some(json!({"keys":["revision-B27"]})),
        "B31" | "B32" => return Some(json!({"keys":["revision-B27","revision-B28"]})),
        "F09" => return Some(json!({"keys":["revision-F07"]})),
        "N01" | "B29" => return Some(json!({"keys":["revision-F03"]})),
        // 原外观区域负责区分无图、图片不可用和深色主题，这里只补上定位入口。
        "V02" | "F04" => return Some(json!({"keys":["revision-V01"],"appearance":true})),
        "V03" => return Some(json!({"keys":["revision-V01","revision-V02"],"appearance":true})),
        _ => return None,
    };
    let mut rule = json!({"keys":keys});
    let phase = matches!(id, "B14" | "B18" | "B20");
    if phase {
        // 主会话与子代理是备选路径。B12 已开但子代理工具关闭时，只缺后者。
        rule["paths"] = json!([["revision-B11"], ["revision-B12", "subagentTools"]]);
    }
    if id == "B12" {
        rule["status"] = json!("已开启，阶段记录暂停。");
    } else if id == "B14" {
        rule["status"] = json!("已开启，暂停新增观测。");
    }
    let checkpoint = phase || matches!(id, "B11" | "B12");
    let mut note = String::new();
    if conditions["archive"] == false {
        note += "归档已关闭。";
    } else if matches!(id, "B03" | "B05" | "B26") && conditions["explicitMode"] == false {
        note += "配置中未指定有效的归档模式。";
    } else if (checkpoint || matches!(id, "B03" | "B23" | "B24" | "B26"))
        && conditions["ingress"] == false
    {
        note += "当前归档模式不支持入站精简。";
    }
    if checkpoint && conditions["midTurn"] == false {
        note += "轮内精简已关闭。";
    }
    if !note.is_empty() {
        rule["blocked"] = json!(note);
    } else if keys.is_empty() {
        return None;
    }
    if keys.contains(&"usageStats") && conditions["usageRecorded"] == false {
        rule["usageRecorded"] = json!(false);
    }
    Some(rule)
}
fn render_revisions(data: &V) -> String {
    let mut appearance = String::new();
    let items = array(&data["items"]);
    let dependencies = items.iter().any(|item| item["id"] == "F08");
    let mut body = String::from(r#"<div class="card inset settings" id="revision-list">"#);
    // 控件只在原版设置页本地生效，不绑定宿主操作。旧前端没有筛选逻辑时仍展示完整列表。
    let count = if items.iter().any(|item| item["id"] == "F07") {
        body.push_str(
            r#"<div class="line searchline" id="revision-filter" hidden>
<input type="search" id="revision-query" placeholder="编号/关键词" aria-label="按编号或关键词筛选分项回退" maxlength="80" autocomplete="off" spellcheck="false">
<span class="inline"><label class="checkbox"><input type="checkbox" id="revision-changed">只看非默认项</label>
<button type="button" id="revision-clear" class="link" aria-label="清除筛选" disabled>清除</button></span>
</div>"#,
        );
        if items.iter().any(|item| item["id"] == "F09") {
            body.push_str(
                r#"<div class="line help" id="setting-locations" role="group" aria-label="普通设置位置" hidden></div>"#,
            );
        }
        r#"<span id="revision-count" class="caption" role="status" aria-atomic="true" hidden></span>"#
    } else {
        ""
    };
    for item in items {
        let id = text(&item["id"]);
        let title = text(&item["title"]);
        let desc = text(&item["description"]);
        let enabled = flag(&item["enabled"]);
        let default = match item["defaultEnabled"].as_bool() {
            Some(true) => "true",
            Some(false) => "false",
            None => "",
        };
        let row = format!(r#"data-revision="{id}" data-default="{default}""#);
        if id == "V01" {
            let choose = bind(&json!({"call":"studio_appearance","args":{"action":"choose"}}));
            let clear = bind(
                &json!({"call":"studio_appearance","args":{"action":"clear"},
                "confirm":["移除浅色背景？","将恢复原版外观，并清除本机保存的背景副本。不会删除原图。","移除背景"]}),
            );
            let picker = format!(
                r#"<div class="card inset settings"><div class="row"><div>
<h3><label for="revision-V01">浅色玻璃背景</label></h3>
<p id="appearance-info">仅在浅色模式下显示。选择图片后立即应用。</p>
<div class="line appearance-actions">
<button class="btn" type="button" id="appearance-choose" {choose}>选择图片…</button>
<button class="link" type="button" id="appearance-clear" {clear} hidden>移除背景…</button>
</div></div>
<label class="switch"><input type="checkbox" role="switch" id="revision-V01" aria-label="浅色玻璃背景" aria-describedby="appearance-info" disabled></label>
</div>
<div id="reading-glass" hidden>
  <div class="between"><h3>正文背景</h3><button type="button" id="glass-reset" class="link">恢复默认</button></div>
  <div class="reading-tools">
    <div class="reading-control">
      <label for="glass-transparency">透明度</label>
      <input type="range" id="glass-transparency" data-glass-tune="transparency" min="0" max="100" step="1" value="42">
      <output id="glass-transparency-label" for="glass-transparency">42%</output>
      <label for="glass-blur">毛玻璃强度</label>
      <input type="range" id="glass-blur" data-glass-tune="blur" min="0" max="36" step="1" value="13">
      <output id="glass-blur-label" for="glass-blur">13 px</output>
    </div>
    <div class="reading-example" aria-label="正文背景实时预览"><div><b>阅读区预览</b><p>背景随滑杆变化，文字保持清晰。</p></div></div>
  </div>
  <p class="help" id="glass-state" role="status">只调整聊天正文底色，左右方向键可微调。</p>
</div></div>"#
            );
            appearance = format!(
                r#"<div id="appearance-settings" tabindex="-1" hidden>{}</div>"#,
                group("外观", &picker, "")
            );
            // 分项回退只做定位；选图、切换和移除共用顶部这一组控件。
            let _ = write!(
                body,
                r#"<div class="row" id="appearance-summary" {row} hidden><div><h3>V01 · {title}</h3><p id="appearance-state"></p></div><button id="appearance-locate" class="btn" type="button" aria-controls="appearance-settings">前往外观</button></div>"#
            );
            continue;
        }
        // 即时应用的外观与联网开关，不应再标作“下次进入页面”。引擎项依各自的处理时机说明。
        let fallback = match id.as_str() {
            "V02" | "V03" | "F04" | "N01" => "",
            "B03" => "从下一次读取生效。",
            "B04" => "下一次压缩、新会话或重新打开会话后生效。",
            "B05" => "下一次任务生效。",
            _ if flag(&item["restart"]) => "重启应用后生效。",
            _ => "下次进入页面生效。",
        };
        let when = if fallback.is_empty() {
            String::new()
        } else {
            format!(" {}", esc(label(&item["effect"], fallback)))
        };
        let mut action =
            json!({"call":"studio_revision","args":{"id":item["id"],"enabled":!enabled}});
        if id == "F01" {
            // 重新开启后无需重绘即可再次确认关闭。旧窗口只识别 confirm。
            action[if enabled { "confirm" } else { "confirmOff" }] = json!([
                "关闭左侧的 Studio 入口？",
                format!(
                    "完全退出应用和托盘再打开后，此设置页也会隐藏。\n{}",
                    string(&data["recovery"])
                ),
                "关闭入口"
            ]);
        } else if id == "B29" {
            // 与反馈页的入口一致，只在明确开启时确认。关闭后再次开启也需确认。
            action["confirm"] = json!([
                "开启 AI 工具评价？",
                "从下个任务起，在本机汇总调用次数、失败、慢调用和 AI 自主评分。评分可能占用少量工具调用，不会自动提交。",
                "开启本机统计"
            ]);
        }
        let checked = if enabled { "checked" } else { "" };
        let binding = bind(&action);
        let dependency = if dependencies
            && let Some(rule) = revision_dependencies(&id, &data["conditions"])
        {
            format!(
                r#"<p class="caption" id="revision-needs-{id}" data-dependencies="{}" hidden></p>"#,
                esc(&rule.to_string())
            )
        } else {
            String::new()
        };
        let _ = write!(
            body,
            r#"<div class="row" {row}><div><h3><label for="revision-{id}">{id} · {title}</label></h3><p id="revision-tip-{id}">{desc}{when}</p>{dependency}</div><label class="switch"><input id="revision-{id}" type="checkbox" role="switch" aria-label="{title}" aria-describedby="revision-tip-{id}" {binding} {checked}></label></div>"#
        );
    }
    body += "</div>";
    let _ = write!(body, r#"<p class="help">{}</p>"#, text(&data["recovery"]));
    appearance + &group("分项回退", &body, count)
}
#[cfg(test)]
#[test]
fn tool_review_switch_always_carries_its_opt_in_confirmation() {
    for enabled in [false, true] {
        let html = render_revisions(&json!({"items":[
            {"id":"B29","title":"AI 工具评价","enabled":enabled},
            {"id":"F03","title":"反馈与建议","enabled":true}
        ]}));
        assert_eq!(html.matches("&quot;confirm&quot;").count(), 1);
        assert!(html.contains("评分可能占用少量工具调用，不会自动提交。"));
    }
}
#[cfg(test)]
#[test]
fn revision_dependencies_distinguish_archive_ingress_and_optional_phase_paths() {
    let enabled = json!({"archive":true,"ingress":true,"explicitMode":true,
                         "midTurn":true,"usageRecorded":true});
    let rule = |id| revision_dependencies(id, &enabled).unwrap();
    assert_eq!(rule("B23")["keys"], json!(["revision-B17"]));
    assert_eq!(rule("B24")["keys"], json!(["revision-B17", "deduplicate"]));
    assert_eq!(rule("B25")["keys"], json!(["revision-B17"]));
    assert_eq!(rule("B26")["keys"], json!(["workspaceRead", "deduplicate"]));
    assert_eq!(rule("B03"), rule("B26"));
    assert_eq!(rule("B12")["keys"], json!(["taskMemory", "subagentTools"]));
    assert_eq!(
        rule("B20")["keys"],
        json!(["revision-B14","usageStats","cacheDiagnostics","routeMonitor","taskMemory"])
    );
    for id in ["B14", "B18", "B20"] {
        assert_eq!(
            rule(id)["paths"],
            json!([["revision-B11"], ["revision-B12", "subagentTools"]])
        );
    }
    assert_eq!(rule("V03")["keys"], json!(["revision-V01", "revision-V02"]));
    assert_eq!(rule("F04")["keys"], json!(["revision-V01"]));
    assert_eq!(rule("F09")["keys"], json!(["revision-F07"]));
    assert_eq!(rule("B29")["keys"], json!(["revision-F03"]));
    for id in ["F07", "F08", "B17", "X99"] {
        assert!(revision_dependencies(id, &enabled).is_none());
    }
    let classic = json!({"archive":true,"ingress":false,"explicitMode":true});
    for id in ["B23", "B24", "B26"] {
        assert!(revision_dependencies(id, &classic).unwrap()["blocked"].is_string());
    }
    assert!(revision_dependencies("B25", &classic).unwrap()["blocked"].is_null());
    let legacy = json!({"explicitMode":false,"ingress":true,"archive":true});
    for id in ["B03", "B05", "B26"] {
        assert!(revision_dependencies(id, &legacy).unwrap()["blocked"].is_string());
    }
    assert!(revision_dependencies("B24", &legacy).unwrap()["blocked"].is_null());
    let disabled = json!({"archive":false,"ingress":false,"midTurn":false,"usageRecorded":false});
    assert_eq!(
        revision_dependencies("B28", &disabled),
        Some(json!({"keys":["revision-B27"]}))
    );
    assert!(revision_dependencies("B27", &disabled).is_none());
    for id in ["B31", "B32"] {
        assert_eq!(
            revision_dependencies(id, &disabled),
            Some(json!({"keys":["revision-B27","revision-B28"]}))
        );
    }
    let phase = revision_dependencies("B14", &disabled).unwrap();
    assert_eq!(phase["blocked"], "归档已关闭。轮内精简已关闭。");
    assert_eq!(phase["usageRecorded"], false);
    assert!(revision_dependencies("B19", &disabled).unwrap()["blocked"].is_string());
    let unknown = json!({"archive":"off","ingress":0,"midTurn":null});
    assert!(revision_dependencies("B20", &unknown).unwrap()["blocked"].is_null());
}
#[cfg(test)]
#[test]
fn revision_dependencies_are_hidden_local_metadata_and_absent_in_legacy_templates() {
    let mut data = json!({"items":[{"id":"B24","enabled":true,"title":"去重"}]});
    assert!(!render_revisions(&data).contains("data-dependencies="));
    data["items"].as_array_mut().unwrap().push(json!({"id":"F08","enabled":false}));
    let html = render_revisions(&data);
    let rule = html.split_once(r#"id="revision-needs-B24""#).unwrap().1;
    let rule = rule.split_once("</p>").unwrap().0;
    assert!(rule.contains("data-dependencies=") && rule.contains("hidden"));
    assert!(rule.contains("&quot;revision-B17&quot;"));
    assert!(!rule.contains("data-bind="));
}
#[cfg(test)]
#[test]
fn revision_filter_is_local_and_keeps_factory_defaults_separate_from_saved_values() {
    let html = render_revisions(&json!({"items":[
        {"id":"F07","title":"筛选","enabled":false,"defaultEnabled":true},
        {"id":"B04","title":"实验项","enabled":true,"defaultEnabled":false},
        {"id":"V01","title":"浅色背景","enabled":false,"defaultEnabled":false},
        {"id":"X99","title":"未知默认值","enabled":true}
    ]}));
    let controls = html.split_once(r#"id="revision-filter" hidden>"#).unwrap().1;
    let controls = controls.split_once("</div>").unwrap().0;
    assert!(controls.contains(r#"autocomplete="off""#));
    assert!(!controls.contains("data-bind"));
    assert!(html.contains(r#"data-revision="F07" data-default="true""#));
    assert!(html.contains(r#"data-revision="B04" data-default="false""#));
    assert!(html.contains(r#"data-revision="V01" data-default="false""#));
    assert!(html.contains(r#"data-revision="X99" data-default="""#));
    assert!(!render_revisions(&json!({"items":[{"id":"B04"}]})).contains("revision-filter"));
}
#[cfg(test)]
#[test]
fn one_appearance_switch_with_a_shortcut_in_revisions() {
    let html = render_revisions(&json!({"items":[
        {"id":"F01","enabled":true,"title":"原版窗口内 Studio"},
        {"id":"V01","enabled":false,"title":"浅色背景"}
    ],"recovery":"恢复方式"}));
    assert_eq!(html.matches(r#"id="revision-V01""#).count(), 1);
    assert_eq!(html.matches(r#"id="appearance-choose""#).count(), 1);
    assert_eq!(html.matches(r#"id="appearance-clear""#).count(), 1);
    let (before, after) = html.split_once("分项回退").unwrap();
    assert!(before.contains("浅色玻璃背景"));
    assert_eq!(before.matches(r#"type="range""#).count(), 2);
    assert!(before.contains(r#"id="reading-glass" hidden"#));
    assert!(before.contains(r#"max="100" step="1" value="42""#));
    assert!(before.contains(r#"max="36" step="1" value="13""#));
    assert!(!after.contains("glass-reset"));
    assert!(after.contains("V01 · 浅色背景") && after.contains("前往外观"));
    assert!(!after.contains("studio_appearance"));
}
#[cfg(test)]
#[test]
fn timing_does_not_mislabel_the_active_switch() {
    let html = render_revisions(&json!({"items":[
        {"id":"B01","description":"启动参数。","restart":true},
        {"id":"B02","description":"按需统计。"},
        {"id":"B03","description":"按页复用。","effect":"下一次读取生效，保留 <旧内容>。"},
        {"id":"B04","description":"长任务风格。"},
        {"id":"B05","description":"回查原话。"},
        {"id":"V02","description":"浅色背景衔接。"},
        {"id":"V03","description":"局部柔和过渡。","effect":"仅用于浅色窗口。"},
        {"id":"F04","description":"阅读宽度。"},
        {"id":"N01","description":"暂停收发。"}
    ]}));
    assert_eq!(html.matches("下次进入页面生效。").count(), 1);
    assert!(html.contains("启动参数。 重启应用后生效。"));
    assert!(html.contains("按需统计。 下次进入页面生效。"));
    assert!(html.contains("按页复用。 下一次读取生效，保留 &lt;旧内容&gt;。"));
    assert!(html.contains("长任务风格。 下一次压缩、新会话或重新打开会话后生效。"));
    assert!(html.contains("回查原话。 下一次任务生效。"));
    assert!(html.contains("局部柔和过渡。</p>"));
}
pub fn settings_page(ctx: &App) -> Res<String> {
    // 快捷入口只用工具名，不需要完整设置协议里的额度警告和路由统计。
    let values = ctx.config()?;
    let data = &*settings::PREFS;
    let mut out = heading(
        "Studio 设置",
        "更改即保存。引擎相关设置在下一次请求或重新打开会话时生效。",
        "",
    );
    for section in array(&data["layout"]) {
        let mut rows = String::new();
        let mut shortcut = String::new();
        for item in array(&section["items"]) {
            if let Some(tool) = item["tool"].as_str() {
                let tab = match tool {
                    "studio_usage" => "home",
                    "studio_routes" => "routes",
                    "studio_resume" => "resume",
                    "studio_computer" => "computer",
                    "studio_updates" => "updates",
                    "studio_cache" => "cache",
                    "studio_performance" => "performance",
                    _ => continue,
                };
                shortcut = apply(tab, json!({}), "查看");
                continue;
            }
            let key = string(&item["property"]);
            let spec = &data["schema"]["properties"][key];
            let value = &values[key];
            let title = text(&spec["title"]);
            let desc = text(&spec["description"]);
            // 只标记内置普通设置的静态标题。分组跳转、维护操作、选项值与说明不参与匹配。
            let alias = match key {
                "deduplicate" => "去重",
                "routeMonitor" => "路由监测",
                "cacheDiagnostics" => "未命中 缓存未命中",
                "usageStats" => "用量",
                "autoBackup" => "备份",
                _ => "",
            };
            let mut action =
                json!({"setting":key,"call":"studio_settings_update","notice":"设置已保存。"});
            match key {
                "performanceMode" => {
                    action["notice"] = json!("已保存。完全退出 Studio 和托盘，下次打开生效。")
                }
                "autoProbe" => {
                    action["confirm"] = json!([
                        "开启定时订阅抽测？",
                        "开启后将按照所选间隔发送独立合成题，消耗当前 ChatGPT 订阅额度。不发送聊天、项目或附件。",
                        "开启抽测"
                    ])
                }
                "idleTrim" => {
                    action["confirm"] = json!([
                        "启用长间隔智能续接？",
                        "只在预计收益足够时缩短旧工具结果副本。原文可回读，实际缓存读取仍以服务端为准。",
                        "允许精简"
                    ])
                }
                _ => (),
            }
            let attr = format!("id=\"{key}\" aria-label=\"{title}\" {}", bind(&action));
            let control = match string(&spec["type"]) {
                "boolean" => format!(
                    "<label class=\"switch\"><input type=\"checkbox\" role=\"switch\" {attr} {}></label>",
                    if flag(value) { "checked" } else { "" }
                ),
                "integer" => format!(
                    "<input type=\"number\" required step=\"1\" {attr} min=\"{}\" max=\"{}\" value=\"{}\">",
                    millis(&spec["minimum"]),
                    millis(&spec["maximum"]),
                    millis(value)
                ),
                _ => {
                    let mut options = String::new();
                    for v in array(&spec["enum"]) {
                        let caption = match string(v) {
                            "none" => "不设对照",
                            "full" => "原样",
                            "balanced" => "省内存",
                            "low" => "低",
                            "medium" => "中",
                            "high" => "高",
                            "xhigh" => "极高",
                            s => s,
                        };
                        let _ = write!(
                            options,
                            "<option value=\"{}\" {}>{}</option>",
                            text(v),
                            if v == value { "selected" } else { "" },
                            esc(caption)
                        );
                    }
                    format!("<select {attr}>{options}</select>")
                }
            };
            let _ = write!(
                rows,
                "<div class=\"row\"><div><h3><label for=\"{key}\" data-setting-alias=\"{alias}\">{title}</label></h3><p>{desc}</p></div>{control}</div>"
            );
        }
        out += &group(
            string(&section["title"]),
            &format!("<div class=\"card inset settings\">{rows}</div>"),
            &shortcut,
        )
    }
    let clear = btn(
        "清理统计索引…",
        "",
        json!({"call":"studio_clear_index","args":{"accept":true},"confirm":["清理用量统计索引？","只清除本机统计加速索引，不删除聊天、用量原始记录或工具归档。下次查询会重新建立索引。","清理索引"]}),
    );
    out += &group(
        "本机维护",
        &card(&format!(
            "<div class=\"between\"><span>历史用量加速索引</span>{clear}</div>"
        )),
        "",
    );
    if let Some(m) = operations::memory_record(monitor::settings_memory(ctx)) {
        out += &note(
            &format!(
                "上次空闲内存整理：{} · {} 个进程。",
                date(&m["at"]),
                num(&m["trimmed"])
            ),
            false,
        )
    }
    Ok(out)
}
