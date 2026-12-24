//! 只为 Studio 原版窗口声明随安装提供的本机插件目录。
//! 不安装到共享插件缓存，不持久化用户偏好，不切换用户已有的插件开关。
use std::path::PathBuf;

fn market() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let bin = exe.parent()?;
    let engine = bin.parent()?;
    if exe.file_name()? != "codex-studio-native.exe"
        || bin.file_name()? != "bin" || engine.file_name()? != "engine"
    {
        return None;
    }
    let path = engine.parent()?.join("desktop/resources/app/studio/registry");
    let plugin = path.join("plugins/codex-studio");
    if !path.join(".agents/plugins/marketplace.json").is_file()
        || !plugin.join(".codex-plugin/plugin.json").is_file()
        || !plugin.join(".mcp.json").is_file()
    {
        return None;
    }
    Some(path)
}

pub(crate) fn register(raw: &mut Vec<String>) {
    if std::env::var_os("CODEX_STUDIO_DESKTOP").as_deref() != Some(std::ffi::OsStr::new("1")) {
        return;
    }
    let Some(dir) = market() else { return; };
    let Some(value) = dir.to_str() else { return; };
    if !dir.is_absolute() || value.chars().any(char::is_control) { return; }
    let source = value.replace('\\', "\\\\").replace('"', "\\\"");
    raw.push(format!("marketplaces.studio-desktop={{source_type=\"local\",source=\"{source}\",auto_update=false}}"));
    // 空表继承原版“已安装”默认值。用户显式关闭和管理员策略仍然优先。
    raw.insert(0, "plugins.codex-studio@studio-desktop={}".to_owned());
}
