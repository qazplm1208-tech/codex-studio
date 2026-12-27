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

pub(super) fn view(ctx: &App, s: &V, refresh: &mut i32) -> Res<String> {
    let cfg = ctx.config()?;
    let choose = &s["choose"];
    let v = authorization::status(ctx, choose)?;
    let paused = flag(&v["paused"]);
    let quiet = flag(&cfg["quietComputer"]);
    let grant = &v["grant"];
    let waiting = array(&v["requests"]);
    let selecting = !string(choose).is_empty();
    let action = if paused {
        halt("resume", "恢复后台操作")
    } else {
        halt("pause", "全部暂停")
    };
    let mut page = heading(
        "电脑操作",
        "在后台操作网页和指定窗口，不占用键鼠或剪贴板。",
        &action,
    );
    if paused {
        page += &note(
            "后台操作已暂停，窗口授权已撤销。恢复后不会自动重放上次操作。",
            true,
        );
    }
    if !quiet {
        page += &note(
            "不打扰工作已关闭，原有的前台 Computer Use 工具可以使用。暂停仅影响 Studio 后台工具。",
            true,
        )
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
        stat(
            "不打扰工作",
            if quiet { "已开启" } else { "已关闭" },
            if quiet {
                "拦截前台操作"
            } else {
                "允许前台工具"
            }
        ),
        stat(
            "独立网页",
            &browser,
            &format!("空闲 {} 分钟释放", num(&cfg["backgroundIdleMinutes"]))
        ),
        stat("指定窗口", desk, "一次只授权一个")
    );
    page += &group("运行状态", &card(&body), &controls);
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
        "网页不继承日常浏览器的登录状态。读到的网页和窗口内容会进入当前聊天。",
        false,
    );
    Ok(format!("<div class=\"quiet-view\">{page}</div>"))
}
