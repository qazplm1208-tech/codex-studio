//! 与统计、更新共用原版侧栏的 Studio 工作区。窗口名仅供本机选窗，模型只收到已授权窗口的控件数据。
use super::*;
use crate::background::authorization;

fn halt(mode: &str, title: &str) -> String {
    btn(
        title,
        if mode == "resume" { "primary" } else { "warn" },
        json!({"call":"studio_halt","to":"computer","args":{"mode":mode,"accept":true}}),
    )
}
fn windows(v: &V, code: &V) -> String {
    let mut rows = String::new();
    for item in array(&v["options"]) {
        let grant = |write: bool| {
            let title = if write { "允许交互" } else { "仅查看" };
            let message = if write {
                "可读取控件、点击按钮、填入内容及选择选项。操作会改变文档，应用本身可能弹窗。"
            } else {
                "只读取此窗口中的可见文字和控件名称，不允许点击或填写。"
            };
            btn(
                title,
                if write { "" } else { "primary" },
                json!({"call":"studio_bind","to":"computer",
                "args":{"code":code,"target":item["target"],"interact":write,"accept":true},
                "confirm":[format!("授权给请求 {}？",string(code)),
                format!("{} · {}。{} 读取结果会进入该会话。授权最长 10 分钟，替换之前的授权。",string(&item["program"]),string(&item["title"]),message),title]}),
            )
        };
        let _ = write!(
            rows,
            r#"<div class="row"><div><strong>{}</strong><p class="muted">{}</p></div><div class="end">{}{}</div></div>"#,
            text(&item["title"]),
            text(&item["program"]),
            grant(false),
            grant(true)
        );
    }
    if rows.is_empty() {
        return empty(
            "没有可选的后台窗口",
            "将支持的应用保持打开、不要最小化，然后回到此页刷新。",
        );
    }
    card(&rows)
}

// 只显示本机权限策略。当前对话是否提供工具由 Codex 决定，不探测账号、标签页或登录。
fn browser_policy(policy: &str) -> (&'static str, &'static str, &'static str) {
    match policy {
        "restricted" => (
            "仅限网页",
            "需当前会话支持",
            "仅限当前会话获准访问的内置标签页，可沿用站点登录状态。开启或调整权限后请新开对话；关闭“内置网页操作”后从下一次调用起拦截。",
        ),
        "unrestricted" => (
            "原版权限",
            "由 Codex 决定",
            "Studio 不再拦截已识别的前台操作，这不代表已获授权。调整“不打扰工作”后请新开对话，由 Codex 确认权限。",
        ),
        "unverified" => (
            "已拦截",
            "未通过核验",
            "尚未核验此官方版本或运行组件。即使开启“内置网页操作”，Studio 也会拦截内置网页请求。",
        ),
        _ => (
            "已拦截",
            "未单独放行",
            "“内置网页操作”未开启，或无法确认当前配置。Studio 仍会拦截内置网页请求。",
        ),
    }
}

pub(super) fn view(ctx: &App, s: &V, refresh: &mut i32) -> Res<String> {
    let cfg = ctx.config()?;
    let choose = &s["choose"];
    let v = authorization::status(ctx, choose)?;
    let paused = flag(&v["paused"]);
    let policy = crate::iab::policy(ctx);
    let (access, hint, explanation) = browser_policy(policy);
    let grant = &v["grant"];
    let waiting = array(&v["requests"]);
    let selecting = !string(choose).is_empty();
    let action = if paused {
        halt("resume", "恢复后台操作")
    } else {
        halt("pause", "暂停后台操作")
    };
    let mut page = heading(
        "电脑操作",
        if policy == "unrestricted" {
            "不打扰工作已关闭。"
        } else {
            "不打扰工作已开启。桌面、真实键鼠和外部浏览器的前台操作仍受限。"
        },
        &action,
    );
    if paused {
        page += &note(
            "临时 Edge 和指定后台窗口已暂停，窗口授权已撤销。恢复后不会重放上次操作。内置网页不受影响。",
            true,
        );
    }
    let browser = if !flag(&cfg["backgroundWeb"]) {
        "已关闭".to_owned()
    } else if paused {
        "已暂停".to_owned()
    } else if millis(&v["web"]) == 0 && !flag(&v["edge"]) {
        "未找到 Edge".to_owned()
    } else if millis(&v["web"]) == 0 {
        "已就绪".to_owned()
    } else {
        format!("{} 个运行中", num(&v["web"]))
    };
    let desk = if !flag(&cfg["backgroundControls"]) {
        "已关闭"
    } else if paused {
        "已暂停"
    } else if grant.is_object() {
        if flag(&grant["interact"]) {
            "允许交互"
        } else {
            "只读"
        }
    } else {
        "未授权"
    };
    let controls = btn("设置", "", go("settings", json!({})));
    let body = format!(
        r#"<div class="quiet-grid">{}{}{}</div>"#,
        stat("Codex 内置浏览器", access, hint),
        stat(
            "临时 Edge",
            &browser,
            &format!("不共享登录 · 空闲 {} 分钟释放", num(&cfg["backgroundIdleMinutes"]))
        ),
        stat("指定后台窗口", desk, "一次只授权一个")
    );
    page += &group("权限与状态", &card(&body), &controls);
    page += &note(explanation, policy == "unrestricted");
    if grant.is_object() {
        let body = pairs(&[
            ("应用", text(&grant["window"]["program"])),
            ("请求码", text(&grant["code"])),
            ("到期", date(&grant["until"])),
        ]);
        page += &group("当前授权", &card(&body), &halt("revoke", "撤销授权"));
    }
    if !paused && flag(&cfg["backgroundControls"]) {
        if selecting {
            page += &group(
                &format!("为 {} 选择窗口", string(choose)),
                &windows(&v, choose),
                &apply("computer", json!({}), "返回"),
            );
        } else if waiting.is_empty() && grant.is_null() {
            page += &group(
                "窗口请求",
                &empty(
                    "暂无选窗请求",
                    "在完全访问会话中说“后台读取我指定的窗口”，收到请求码后回到这里。",
                ),
                "",
            );
        } else if !waiting.is_empty() {
            let mut rows = String::new();
            for x in waiting {
                let _ = write!(
                    rows,
                    r#"<div class="row"><div><strong>{}</strong><p class="muted">有效至 {}</p></div>{}</div>"#,
                    text(&x["code"]),
                    date(&x["until"]),
                    btn("选择窗口", "primary", shift(json!({"choose":x["code"]})))
                );
            }
            page += &group(
                "核对会话中的请求码",
                &card(&rows),
                &halt("revoke", "全部撤销"),
            );
        }
        page += &expand(
            "哪些窗口可以用？",
            "支持记事本、Notepad++、计算器、画图、Office、WPS、LibreOffice 和部分 PDF 阅读器、编辑器。把普通权限的应用留在后台，不要最小化。只有点“选择窗口”时才会列出候选。",
        );
    }
    if !selecting && !paused {
        *refresh = if grant.is_object() || !waiting.is_empty() {
            5000
        } else {
            10000
        }
    }
    page += &note(
        if paused {
            "读取的网页和窗口内容会进入当前聊天。"
        } else {
            "暂停后台操作只影响临时 Edge 和指定后台窗口，不会暂停 Codex 内置网页。读取的网页和窗口内容会进入当前聊天。"
        },
        false,
    );
    Ok(format!("<div class=\"quiet-view\">{page}</div>"))
}

#[cfg(test)]
mod tests {
    use super::browser_policy;

    #[test]
    fn policy_is_not_a_live_account_or_connection_check() {
        let (access, hint, explanation) = browser_policy("restricted");
        assert_eq!(access, "仅限网页");
        assert!(hint.contains("需当前会话支持"));
        assert!(explanation.contains("获准访问") && explanation.contains("新开对话"));
        for mode in ["held", "", "unexpected"] {
            let (access, _, explanation) = browser_policy(mode);
            assert_eq!(access, "已拦截");
            assert!(explanation.contains("未开启") && explanation.contains("无法确认"));
        }
        let (access, _, explanation) = browser_policy("unverified");
        assert_eq!(access, "已拦截");
        assert!(explanation.contains("官方版本或运行组件"));
        let (access, _, explanation) = browser_policy("unrestricted");
        assert_eq!(access, "原版权限");
        assert!(explanation.contains("不代表已获授权") && explanation.contains("新开对话"));
    }
}
