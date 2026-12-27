//! 官方签名窗口保持原状。启动前并行核对固定引擎，候选通过签名、清单和独立握手后才能切换。
use crate::{
    App, Res, V, command, detached, guard, hex_id, id, json, memory, mkdir, now, ordinary, output,
    plain, read_json, save, sha, string, verify,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        LazyLock,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};
static PIN: LazyLock<V> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../desktop/resources/app/pin.json"))
        .expect("固定文件清单无效")
});
const GUI: &[&str] = &[
    "ChatGPT.exe",
    "Codex.exe",
    "owl-shell-runtime.json",
    "resources/app.asar",
    "resources/webview.asar",
    "resources/app.asar.unpacked",
    "resources/native",
    "resources/skydive",
    "resources/owl-app.ini",
    "resources/owl-electron-app.json",
    "resources/chatgpt-app-dark.ico",
    "resources/chatgpt-app-light.ico",
    "resources/chatgpt-tray-dark.ico",
    "resources/chatgpt-tray-light.ico",
    "resources/icon-chatgpt.ico",
    "resources/codex-classic.wav",
    "resources/codex-notification.wav",
    "resources/artifact-template-picker",
    "resources/accessibility",
    "resources/cua_node",
    "resources/masque-proxy-origins.txt",
];
pub fn version(v: &str) -> Option<[u32; 4]> {
    let mut result = [0; 4];
    let mut parts = v.split('.');
    for n in &mut result {
        let token = parts.next()?;
        *n = token.parse().ok()?;
        if n.to_string() != token {
            return None;
        }
    }
    if parts.next().is_none() {
        Some(result)
    } else {
        None
    }
}
pub fn native_files(ctx: &App) -> Res<V> {
    read_json(ctx.app().join("native-files.json"), 32768)
}
pub fn component(ctx: &App, file: &str) -> Res<PathBuf> {
    if !matches!(
        file,
        "StudioArchive.exe"
            | "StudioRuntime.exe"
            | "StudioVoice.exe"
            | "StudioDesktop.exe"
            | "OfficialDesktop.exe"
            | "studio-dictation-stream.exe"
            | "studio-transcribe.exe"
    ) {
        return Err("不受支持的运行组件。".into());
    }
    let path = ctx.app().join(file);
    verify(&path, string(&native_files(ctx)?["files"][file]))?;
    Ok(path)
}
fn info_or_none(folder: &Path) -> Option<String> {
    let v = read_json(folder.join("studio-version.json"), 32768).ok()?;
    let t = v["version"].as_str()?;
    version(t)?;
    Some(t.into())
}
pub fn info(ctx: &App) -> V {
    json!({"version":info_or_none(&ctx.root.join("app")),"previous":info_or_none(&ctx.root.join("previous")),"engine":"0.177.4"})
}
fn gui_path(rel: &str) -> bool {
    GUI.iter().any(|prefix| {
        rel == *prefix || rel.strip_prefix(prefix).is_some_and(|s| s.starts_with('/'))
    })
}
fn candidates(dir: &Path, tasks: &mut Vec<(PathBuf, String)>) -> Res<()> {
    guard(dir)?;
    for n in [
        "ChatGPT.exe",
        "resources/app.asar",
        "resources/webview.asar",
        "resources/skydive/Skydive.exe",
        "resources/owl-app.ini",
    ] {
        let p = dir.join(n);
        if !plain(&p) || p.metadata().is_ok_and(|s| s.len() == 0) {
            return Err(format!("原版窗口组件 {n} 缺失。"));
        }
    }
    for (n, p) in PIN["pins"].as_object().ok_or("缺少固定组件清单。")? {
        tasks.push((dir.join("resources").join(n), string(&p["sha"]).into()))
    }
    Ok(())
}
fn verify_many(mut tasks: Vec<(PathBuf, String)>) -> Res<()> {
    // 大文件优先、有限并行。每次启动重新校验内容，避免把时间戳当成可信摘要。
    tasks
        .sort_by_cached_key(|(p, _)| std::cmp::Reverse(p.metadata().map(|m| m.len()).unwrap_or(0)));
    let next = AtomicUsize::new(0);
    let threads = thread::available_parallelism().map_or(2, |n| n.get().min(4));
    thread::scope(|s| {
        let mut jobs = Vec::new();
        for _ in 0..threads {
            jobs.push(s.spawn(|| -> Res<()> {
                while let Some((path, expected)) = tasks.get(next.fetch_add(1, Ordering::Relaxed)) {
                    verify(path, expected)?
                }
                Ok(())
            }));
        }
        for job in jobs {
            job.join().map_err(|_| "固定文件检查未完成。")??;
        }
        Ok(())
    })
}
fn native_checks(ctx: &App, tasks: &mut Vec<(PathBuf, String)>) -> Res<()> {
    let spec = native_files(ctx)?;
    for name in [
        "StudioArchive.exe",
        "StudioRuntime.exe",
        "OfficialDesktop.exe",
        "StudioDesktop.exe",
        "StudioVoice.exe",
        "studio-dictation-stream.exe",
        "studio-transcribe.exe",
    ] {
        tasks.push((ctx.app().join(name), string(&spec["files"][name]).into()))
    }
    Ok(())
}
/// 备用界面先验证可直接被窗口启动的全部辅助程序。固定引擎另由连接线程完整校验，
/// 这样首帧不必等待几百 MiB 的引擎文件，也不会在两个进程里重复散列服务程序。
pub fn verify_frontend(ctx: &App) -> Res<()> {
    let mut tasks = Vec::new();
    native_checks(ctx, &mut tasks)?;
    verify_many(tasks)
}
pub fn verify_install(ctx: &App, custom: bool, include_gui: bool) -> Res<()> {
    let mut tasks = Vec::<(PathBuf, String)>::new();
    for (n, expected) in PIN["files"].as_object().ok_or("缺少引擎清单。")? {
        tasks.push((ctx.root.join("engine").join(n), string(expected).into()))
    }
    if include_gui {
        candidates(&ctx.root.join("app"), &mut tasks)?;
    }
    native_checks(ctx, &mut tasks)?;
    let filename = if custom {
        "compact/server.sha256"
    } else {
        "compact/native.sha256"
    };
    let checksum = crate::small(ctx.app().join(filename), 128)?;
    tasks.push((
        ctx.service(custom),
        String::from_utf8_lossy(&checksum).trim().into(),
    ));
    verify_many(tasks)?;
    let exe = ctx.root.join("engine/bin/codex.exe");
    let (ok, out) = output(
        command(&exe).arg("--version").current_dir(&ctx.root),
        Duration::from_secs(12),
        256,
        None,
    )?;
    if !ok || String::from_utf8_lossy(&out).trim() != "codex-cli 0.177.4" {
        return Err("本机引擎版本与固定清单不符。".into());
    }
    Ok(())
}
fn approved_dir(ctx: &App, folder: &Path) -> bool {
    folder.parent() == Some(ctx.root.as_path())
        && folder
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|s| {
                [".studio-source-", ".studio-stage-", ".studio-retired-"]
                    .iter()
                    .any(|p| s.strip_prefix(*p).is_some_and(|q| hex_id(q, 16, 16)))
            })
}
fn check_tree(root: &Path) -> Res<()> {
    if !ordinary(root) {
        return Err("候选目录不是独立本机目录。".into());
    }
    for entry in fs::read_dir(root).map_err(|_| "候选目录不可读。")? {
        let p = entry.map_err(|_| "无法核对候选文件。")?.path();
        if ordinary(&p) {
            check_tree(&p)?
        } else if !plain(&p) {
            return Err("候选目录含有不允许的链接。".into());
        }
    }
    Ok(())
}
fn discard(ctx: &App, p: &Path) -> Res<()> {
    if !p.exists() {
        return Ok(());
    }
    if !approved_dir(ctx, p)
        || p.canonicalize()
            .ok()
            .and_then(|x| x.parent().map(Path::to_owned))
            != ctx.root.canonicalize().ok()
    {
        return Err("拒绝清理非本次窗口暂存目录。".into());
    }
    check_tree(p)?;
    fs::remove_dir_all(p).map_err(|_| "窗口暂存目录仍在使用。".into())
}
struct Stage<'a>(&'a App, PathBuf);
impl Drop for Stage<'_> {
    fn drop(&mut self) {
        let _ = discard(self.0, &self.1);
    }
}
fn path_for(ctx: &App, phase: &str) -> PathBuf {
    ctx.root.join(format!(".studio-{phase}-{}", &id()[..16]))
}
fn stage<'a>(ctx: &'a App, k: &str) -> Res<Stage<'a>> {
    let dir = path_for(ctx, k);
    if !approved_dir(ctx, &dir) {
        return Err("无效候选目录。".into());
    }
    fs::create_dir(&dir).map_err(|_| "无法创建窗口暂存目录。")?;
    Ok(Stage(ctx, dir))
}
fn copy_portion(from: &Path, into: &Path, allow: bool, rel: &Path) -> Res<()> {
    let dir = from.join(rel);
    if !ordinary(&dir) {
        return Err("更新源目录不受支持。".into());
    }
    for entry in fs::read_dir(dir).map_err(|_| "无法枚举候选目录。")? {
        let src = entry.map_err(|_| "无法枚举官方组件。")?;
        let new = rel.join(src.file_name());
        let key = new.to_string_lossy().replace('\\', "/");
        if key == "studio-version.json" {
            continue;
        }
        if ordinary(&src.path()) {
            if !allow || key == "resources" || gui_path(&key) {
                copy_portion(from, into, allow, &new)?
            }
        } else if plain(&src.path()) {
            if allow != gui_path(&key) {
                continue;
            }
            let dest = into.join(&new);
            mkdir(dest.parent().ok_or("候选目录异常。")?)?;
            if dest.exists() {
                return Err("候选文件重复，已停止。".into());
            }
            fs::copy(src.path(), &dest).map_err(|_| "窗口文件复制失败。")?;
            verify(&dest, &sha(&src.path())?)?;
        } else {
            return Err("更新源包含链接，已停止。".into());
        }
    }
    Ok(())
}
fn rename(from: &Path, to: &Path) -> Res<()> {
    for _ in 0..12 {
        if !to.exists() && fs::rename(from, to).is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(200))
    }
    Err("界面仍被占用，未切换版本。".into())
}
fn swap(ctx: &App, next: &Path) -> Res<()> {
    let app = ctx.root.join("app");
    let prev = ctx.root.join("previous");
    let retired = path_for(ctx, "retired");
    let undo = next == prev;
    if !ordinary(&app) || !ordinary(next) || retired.exists() || (!undo && !approved_dir(ctx, next))
    {
        return Err("无法确认待切换的窗口目录。".into());
    }
    if prev.exists() && !ordinary(&prev) {
        return Err("上一版目录含链接。".into());
    }
    let moved = !undo && prev.exists();
    if moved {
        rename(&prev, &retired)?
    }
    let temp = if undo { &retired } else { &prev };
    if let Err(e) = rename(&app, temp) {
        if moved {
            rename(&retired, &prev)?
        }
        return Err(e);
    }
    if let Err(e) = rename(next, &app) {
        rename(temp, &app)?;
        if moved {
            rename(&retired, &prev)?
        }
        return Err(e);
    }
    if undo {
        if let Err(e) = rename(temp, &prev) {
            rename(&app, next)?;
            rename(temp, &app)?;
            return Err(e);
        }
    } else if moved {
        let _ = discard(ctx, &retired);
    }
    Ok(())
}
fn call(ctx: &App, args: &[&std::ffi::OsStr], seconds: u64) -> Res<V> {
    let runner = component(ctx, "OfficialDesktop.exe")?;
    let (ok, buf) = output(
        command(&runner).args(args).current_dir(&ctx.root),
        Duration::from_secs(seconds),
        65536,
        None,
    )?;
    let response = crate::parse_json(&buf)?;
    if !ok || response["ok"] != true {
        let e = string(&response["error"]);
        return Err(if e.is_empty() {
            "窗口组件核验没有完成。".into()
        } else {
            e.chars().take(200).collect()
        });
    }
    Ok(response)
}
pub fn update(ctx: &App, action: &str) -> Res<V> {
    let app = ctx.root.join("app");
    let prev = ctx.root.join("previous");
    let block = ctx.root.join("update-hold.json");
    if action == "info" {
        return Ok(info(ctx));
    }
    if action == "verify" {
        verify_install(ctx, false, true)?;
        return Ok(info(ctx));
    }
    if !matches!(action, "manual" | "auto" | "rollback") {
        return Err("界面操作无效。".into());
    }
    let _guard = crate::file_lock(&ctx.root.join(".studio-official-operation.lock"))?;
    if !app.exists() && ordinary(&prev) {
        let mut checks = vec![];
        candidates(&prev, &mut checks)?;
        verify_many(checks)?;
        rename(&prev, &app)?;
    }
    let mut current = info(ctx);
    let version_now = string(&current["version"]).to_owned();
    let installed = version(&version_now).ok_or("窗口版本记录无效，请修复安装。")?;
    if action == "rollback" {
        if current["previous"].is_null() {
            return Err("没有保留可回退的窗口版本。".into());
        }
        if memory::running(&app) {
            return Err("请先退出本副本的原版窗口与 Skydive。".into());
        }
        let mut checks = vec![];
        candidates(&prev, &mut checks)?;
        verify_many(checks)?;
        save(
            &block,
            &json!({"version":version_now,"at":now(),"reason":"已回退，暂停该界面版本。"}),
        )?;
        swap(ctx, &prev)?;
        let mut v = info(ctx);
        v["status"] = json!("已回退原版界面。");
        return Ok(v);
    }
    let mut floor = version_now.clone();
    if action == "auto" {
        if let Ok(hold) = read_json(&block, 8192)
            && version(string(&hold["version"])) > Some(installed)
        {
            floor = string(&hold["version"]).into()
        }
        // 缓存元数据只能决定是否需要进一步验签。实际安装始终走完整校验和握手。
        let cached =
            read_json(ctx.store.join("official-source/latest.json"), 32768).unwrap_or_default();
        if version(string(&cached["version"])) <= version(&floor) {
            current["status"] = json!(if floor != version_now {
                "当前候选界面已暂停。"
            } else {
                "暂无已就绪的新界面。"
            });
            return Ok(current);
        }
    }
    if memory::running(&app) {
        current["status"] = json!("请在所有原版窗口退出后更新。");
        return Ok(current);
    }
    let source = stage(ctx, "source")?;
    let response = call(
        ctx,
        &[
            if action == "auto" { "ready" } else { "manual" }.as_ref(),
            source.1.as_os_str(),
            floor.as_ref(),
        ],
        if action == "auto" { 310 } else { 2100 },
    )?;
    if response["changed"] != true {
        current["status"] = response["status"].clone();
        return Ok(current);
    }
    let pkg = &response["package"];
    let next = string(&pkg["version"]);
    if version(next) <= version(&floor)
        || pkg["source"] != "official-msix-x64"
        || !hex_id(string(&pkg["sha256"]), 64, 64)
    {
        return Err("候选版本记录不符合要求。".into());
    }
    let assembled = stage(ctx, "stage")?;
    copy_portion(&app, &assembled.1, false, Path::new(""))?;
    copy_portion(&source.1, &assembled.1, true, Path::new(""))?;
    let checked = || -> Res<()> {
        let mut checks = vec![];
        candidates(&assembled.1, &mut checks)?;
        verify_many(checks)?;
        save(
            assembled.1.join("studio-version.json"),
            &json!({"source":pkg["source"],"version":next,"sha256":pkg["sha256"],"at":now()}),
        )?;
        let signal = call(ctx, &["probe".as_ref(), assembled.1.as_os_str()], 100)?;
        if signal["status"] != "STUDIO_OK" {
            return Err("新版窗口与固定引擎未完成握手。".into());
        }
        Ok(())
    };
    if let Err(error) = checked() {
        save(
            &block,
            &json!({"version":next,"at":now(),"reason":"候选界面未通过校验或握手。"}),
        )?;
        return Err(error);
    }
    if memory::running(&app) {
        return Err("窗口已经打开，将在下次启动时更新。".into());
    }
    swap(ctx, &assembled.1)?;
    if plain(&block) {
        let _ = fs::remove_file(&block);
    }
    let mut v = info(ctx);
    v["status"] = json!("官方界面已同步，固定引擎保持不变。");
    Ok(v)
}

pub fn prefetch(ctx: &App) {
    if let Ok(path) = component(ctx, "OfficialDesktop.exe") {
        let _ = detached(command(&path).arg("prefetch").current_dir(&ctx.root));
    }
}
pub fn launch_plan(ctx: &App, mode: &str, thread: Option<&str>) -> Res<Command> {
    launch_plan_with_profile(ctx, mode, thread, true)
}
pub fn launch_plan_with_profile(
    ctx: &App,
    mode: &str,
    thread: Option<&str>,
    tune: bool,
) -> Res<Command> {
    let custom = mode == "custom";
    let stock = mode == "stock";
    if !matches!(mode, "official" | "custom" | "skydive" | "stock" | "dot") {
        return Err("启动模式无效。".into());
    }
    let app = ctx.root.join("app");
    let program = if custom {
        ctx.app().join("StudioDesktop.exe")
    } else {
        app.join("ChatGPT.exe")
    };
    let cli = if stock {
        app.join("resources/codex.exe")
    } else {
        ctx.service(custom)
    };
    let mut cmd = command(&program);
    cmd.current_dir(if custom { ctx.root.clone() } else { app })
        .env("CODEX_HOME", &ctx.home)
        .env("CODEX_SQLITE_HOME", &ctx.sqlite)
        .env("CODEX_CLI_PATH", &cli)
        .env("CODEX_APP_RUNTIME_CLI_PATH", &cli)
        .env("CODEX_APP_SERVER_USE_LOCAL_DAEMON", "0");
    let mut paths = vec![
        ctx.root.join("engine/bin"),
        ctx.root.join("engine/codex-path"),
    ];
    if let Some(s) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&s))
    }
    if let Ok(list) = std::env::join_paths(paths) {
        cmd.env("PATH", list);
    }
    if !stock {
        mkdir(&ctx.live())?;
        let cfg = read_json(ctx.prefs(), 32768)?;
        studio_archive::util::sync_disabled(&ctx.live(), cfg["mode"] != "off")
            .map_err(|_| "无法同步上下文开关，请检查归档目录。")?;
        cmd.env("CODEX_STUDIO_LIVE_COMPACT", "1")
            .env("CODEX_STUDIO_LC_HOME", ctx.live());
        if !custom {
            cmd.env("CODEX_STUDIO_DESKTOP", "1");
        }
    }
    if !custom {
        let data = ctx.store.join(if stock {
            "official-ui"
        } else {
            "studio-official-ui"
        });
        mkdir(&data)?;
        cmd.env("CODEX_ELECTRON_USER_DATA_PATH", &data)
            .arg(format!("--user-data-dir={}", data.display()));
        // 只调整原版的缓存预算；不降低纹理精度、不改字体或缩放，不禁用 GPU。
        if tune && !stock && crate::revisions::enabled(ctx, "B01") {
            match string(&ctx.config()?["performanceMode"]) {
                "balanced" => {
                    cmd.arg("--js-flags=--optimize-for-size");
                }
                "light" => {
                    cmd.args([
                        "--js-flags=--optimize-for-size",
                        "--force-gpu-mem-available-mb=128",
                    ]);
                }
                _ => {}
            }
        }
        if mode == "skydive" {
            cmd.arg("--open-skydive");
        }
        if mode == "dot" {
            cmd.args(["--single-argument", "codex://dots"]);
        }
    }
    if let Some(id) = thread.filter(|v| v.len() == 36 && uuid::Uuid::parse_str(v).is_ok()) {
        if mode == "official" {
            cmd.arg("--single-argument")
                .arg(format!("codex://threads/{id}"));
        }
        if custom {
            cmd.arg(format!("--studio-thread={id}"));
        }
    }
    Ok(cmd)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert!(version("26.1218.20.0") > version("26.1217.50.0"));
        assert!(version("2.01.3.0").is_none());
        assert!(!gui_path("resources/codex.exe"));
        assert!(gui_path("resources/app.asar.unpacked/item"))
    }

    #[test]
    fn paths_and_switches() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("仅测试夹具");
        let ctx = App {
            root: dir.path().join("Codex Studio"),
            local: dir.path().to_owned(),
            home: home.clone(),
            sqlite: home.clone(),
            store: dir.path().join("试验"),
        };
        fs::create_dir(&ctx.root).unwrap();
        fs::write(ctx.prefs(), br#"{"mode":"hybrid"}"#).unwrap();
        for mode in ["official", "skydive", "dot", "custom", "stock"] {
            let id = uuid::Uuid::new_v4().to_string();
            let cmd = launch_plan(&ctx, mode, Some(&id)).unwrap();
            let args = cmd
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            let val = |key: &str| {
                cmd.get_envs()
                    .find_map(|(k, v)| (k == key).then_some(v).flatten())
                    .map(PathBuf::from)
            };
            assert_eq!(val("CODEX_HOME"), Some(home.clone()));
            assert_eq!(val("CODEX_SQLITE_HOME"), Some(home.clone()));
            assert_eq!(
                val("CODEX_CLI_PATH"),
                Some(if mode == "stock" {
                    ctx.root.join("app/resources/codex.exe")
                } else {
                    ctx.service(mode == "custom")
                })
            );
            assert_eq!(val("CODEX_STUDIO_LC_HOME").is_some(), mode != "stock");
            assert_eq!(
                args.iter().any(|s| s == "--open-skydive"),
                mode == "skydive"
            );
            assert_eq!(args.iter().any(|s| s == "codex://dots"), mode == "dot");
            assert_eq!(
                args.iter().any(|s| s.contains(&id)),
                matches!(mode, "custom" | "official")
            );
            assert_eq!(
                cmd.get_program()
                    .to_string_lossy()
                    .ends_with("StudioDesktop.exe"),
                mode == "custom"
            );
        }
        assert!(launch_plan(&ctx, "unknown", None).is_err());
        let marker = ctx.live().join("disabled");
        fs::write(ctx.prefs(), br#"{"mode":"off"}"#).unwrap();
        launch_plan(&ctx, "official", None).unwrap();
        assert_eq!(fs::read(&marker).unwrap(), b"1");
        fs::write(ctx.prefs(), br#"{"mode":"hybrid"}"#).unwrap();
        launch_plan(&ctx, "official", None).unwrap();
        assert!(!marker.exists());
        fs::write(&marker, b"user").unwrap();
        launch_plan(&ctx, "official", None).unwrap();
        assert_eq!(fs::read(marker).unwrap(), b"user");
    }
}
