//! 仅向界面说明本机策略。不枚举浏览器、会话或登录状态，实际授权由每次工具调用核对。
use crate::{App, revisions, settings};

pub fn policy(ctx: &App) -> &'static str {
    let Ok(raw) = settings::original(ctx) else {
        return "held";
    };
    if raw["quietComputer"] == false {
        return "unrestricted";
    }
    if !raw.get("quietComputer").is_none_or(|v| v == true)
        || !revisions::configured(&raw, "B09").unwrap_or(false)
    {
        return "held";
    }
    if supports_install(ctx) {
        "restricted"
    } else {
        "unverified"
    }
}

// 安装时核验的官方来源只决定能否展示策略，不能替代引擎对本次绑定的检查。
fn supports_install(ctx: &App) -> bool {
    let app = ctx.root.join("app");
    let Ok(meta) = crate::read_json(app.join("studio-version.json"), 32768) else {
        return false;
    };
    let node = app.join("resources/cua_node/bin/node_repl.exe");
    meta["source"] == "official-msix-x64"
        && meta["version"] == "26.1218.6710.0"
        && meta["sha256"] == "d98ac5f5b85e76103f81706838c31a6efb944c6ae358f1cfad10b2970bbdf912"
        && verified_node(&node)
}

// 只有界面摘要说明可复用同一文件标识的核验结果。每次新建实际连接仍须验证可执行文件。
fn verified_node(node: &std::path::Path) -> bool {
    use std::sync::Mutex;
    static LAST: Mutex<Option<String>> = Mutex::new(None);
    const SHA: &str = "82f677499795b69f6c2e00f6421229901bfbb972ef2aa46a05f8a7bfdaf24f8c";
    if !crate::plain(node) || node.metadata().map(|m| m.len()).ok() != Some(28_991_280) {
        return false;
    }
    let Some(stamp) = crate::history::file_change(node) else {
        return false;
    };
    let Ok(mut checked) = LAST.lock() else {
        return false;
    };
    if checked.as_ref() == Some(&stamp) {
        return true;
    }
    if crate::verify(node, SHA).is_err()
        || crate::history::file_change(node).as_ref() != Some(&stamp)
    {
        return false;
    }
    *checked = Some(stamp);
    true
}
