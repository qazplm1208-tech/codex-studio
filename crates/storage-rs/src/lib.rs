//! 本机任务续接与加密快照。路径由运行时专用入口提供，应用只能选择已列出的匿名编号。
use serde_json::Value;
use std::path::{Path, PathBuf};

mod backup;
mod bridge;
mod notes;
mod safe;
mod tasks;

/// 安装版使用固定备份目录，便携版使用与安装根同级的独立位置。
pub fn location(root: &Path, local: &Path) -> PathBuf {
    backup::location(root, local)
}

/// 覆盖升级前只读取旧版的偏好、必要文件及数据库；旧程序无需包含 Rust 备份组件。
pub fn upgrade(old_root: &Path, directory: &Path, version: &str) -> Result<(), String> {
    backup::upgrade(old_root, directory, version).map_err(String::from)
}

/// 仅供本机主框架切换到用户点选的行。不要把原始标识加入通用查询、工具应答或日志。
pub fn sidebar_target(
    root: &Path,
    home: &Path,
    sqlite: &Path,
    store: &Path,
    args: &Value,
    copy: bool,
) -> Result<String, String> {
    if !args["thread"].as_str().is_some_and(|id| id.len() == 12) {
        return Err("请从接续任务列表选择会话。".into());
    }
    bridge::resolve(root, home, sqlite, &store.join("live-compact"), args, copy)
        .map_err(String::from)
}

/// 用户主动打开预览时提供显示用段落信息，常规工具和笔记导入不申请此信息。
pub fn preview_page(
    root: &Path,
    home: &Path,
    sqlite: &Path,
    store: &Path,
    args: &Value,
) -> Result<Value, String> {
    tasks::preview(
        root,
        home,
        &store.join("live-compact"),
        &tasks::select(sqlite, args)?,
        args,
        true,
    )
    .map_err(String::from)
}

/// 与宿主的 MCP 应用操作同名，不提供任意路径、导入文本或模型请求能力。
pub fn execute(
    root: &Path,
    home: &Path,
    sqlite: &Path,
    store: &Path,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    if !args.is_object() {
        return Err("本机操作参数不正确。".into());
    }
    let local = store.parent().ok_or("本机数据目录不可用。")?;
    let context = store.join("live-compact");
    let view = args["view"].as_str().unwrap_or_default();
    match name {
        "studio_query" => match view {
            "snapshots" | "verify" => backup::inspect(&location(root, local), view, args),
            "tasks" => tasks::tasks(root, sqlite, &context, args),
            "preview" => tasks::preview(
                root,
                home,
                &context,
                &tasks::select(sqlite, args)?,
                args,
                false,
            ),
            _ => Err("存储组件不支持这一视图。"),
        },
        "studio_open" | "studio_continue" => bridge::reopen(
            root,
            home,
            sqlite,
            &context,
            args,
            name == "studio_continue",
        ),
        "studio_export" => backup::inspect(&location(root, local), "export", args),
        _ => Err("存储组件不支持这一操作。"),
    }
    .map_err(String::from)
}
#[cfg(test)]
mod tests;
