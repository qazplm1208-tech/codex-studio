//! 操作由应用界面发起。持久化的任务只包含状态、版本和进度，安装前重新确认下载摘要。
use crate::{
    App, Res, V, VERSION, command, detached, digest, file_lock, flag, hex_id, id, json, millis,
    mkdir, normalized, now, official, plain, read_json, save, small, string,
};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};
fn job_file(ctx: &App) -> PathBuf {
    ctx.store.join(format!(
        "studio-action-{}.json",
        &digest(normalized(&ctx.root))[..16]
    ))
}
fn ticket(ctx: &App) -> PathBuf {
    ctx.root.join(".studio-rollback-wait")
}
fn pending(ctx: &App, task: &V) -> bool {
    small(ticket(ctx), 64).is_ok_and(|b| b == string(&task["id"]).as_bytes())
}
fn state(ctx: &App) -> V {
    let job = read_json(job_file(ctx), 4096).unwrap_or_default();
    if !hex_id(string(&job["id"]), 32, 32)
        || job["build"] != VERSION
        || !matches!(string(&job["kind"]), "check" | "download" | "rollback")
    {
        V::Null
    } else {
        job
    }
}
fn active(phase: &str) -> bool {
    matches!(
        phase,
        "queued" | "starting" | "checking" | "downloading" | "launching" | "waiting"
    )
}
pub fn current(ctx: &App) -> V {
    let mut job = state(ctx);
    if job.is_null()
        || millis(&job["until"]) < now()
        || job["kind"] == "rollback" && job["phase"] == "waiting" && !pending(ctx, &job)
    {
        return V::Null;
    }
    job["busy"] = json!(active(string(&job["phase"])));
    job
}
fn text(v: &V) -> String {
    string(v)
        .chars()
        .filter(|v| !v.is_control())
        .take(170)
        .collect()
}
pub fn status(ctx: &App) -> Res<V> {
    let source = ctx.store.join("official-source");
    let last = read_json(source.join("last-check.json"), 65536).unwrap_or_default();
    let saved = read_json(source.join("latest.json"), 65536).unwrap_or_default();
    let held = read_json(ctx.root.join("update-hold.json"), 16384).unwrap_or_default();
    let record = ctx.meta();
    let release = read_json(ctx.store.join("studio-update-status.json"), 12000).unwrap_or_default();
    Ok(
        json!({"version":VERSION,"official":official::info(ctx)["version"],"previous":record["rollbackVersion"],"cached":saved["version"],
   "checked":last["success"],"note":text(&last["note"]),"paused":held["version"],"reason":text(&held["reason"]),"latest":release["latest"],
   "lastCheck":release["checked"],"lastSuccess":release["lastSuccess"],"result":text(&release["result"]),"error":text(&release["reason"]),
   "newer":studio_release::newer(string(&release["latest"]),VERSION),"job":current(ctx),"values":ctx.config()?}),
    )
}
fn guard(ctx: &App) -> Res<std::fs::File> {
    mkdir(&ctx.store)?;
    let file = job_file(ctx).with_extension("rust-lock");
    for n in 0..12 {
        match file_lock(&file) {
            Ok(lock) => return Ok(lock),
            Err(e) if n == 11 => return Err(e),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(12)),
        }
    }
    Err("维护任务暂时被占用。".into())
}
pub fn wake(ctx: &App) {
    crate::update_bridge::notify(ctx);
}
pub fn start(ctx: &App, kind: &str, version: &str) -> Res<V> {
    start_job(ctx, kind, version, true)
}

/// 启动器自身的更新确认走同一份记录，不再通知自己。
pub fn accepted(ctx: &App, version: &str) -> Res<V> {
    start_job(ctx, "download", version, false)
}
fn start_job(ctx: &App, kind: &str, version: &str, signal: bool) -> Res<V> {
    let _lock = guard(ctx)?;
    if flag(&current(ctx)["busy"]) {
        return Err("已有维护操作在进行，请先完成或取消。".into());
    }
    let previous = state(ctx);
    let rollback = kind == "rollback";
    let (timeout, phase) = match kind {
        "check" => (2, "starting"),
        "rollback" => (15, "waiting"),
        "download" if studio_release::newer(version, VERSION) => (24 * 60, "queued"),
        _ => return Err("维护操作无效。".into()),
    };
    let marker = id();
    let data = json!({"id":marker,"kind":kind,"build":VERSION,"version":version,"phase":phase,"until":now()+timeout*60000,"bytes":0,"total":0});
    let exe = if rollback {
        ctx.app().join("StudioRollback.exe")
    } else {
        ctx.root.join("desktop/Codex Studio.exe")
    };
    if !plain(&exe) {
        return Err("当前安装缺少相应的维护组件。".into());
    }
    if rollback {
        if previous["kind"] == "rollback"
            && millis(&previous["until"]) < now()
            && pending(ctx, &previous)
        {
            let _ = fs::remove_file(ticket(ctx));
        }
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(ticket(ctx))
            .map_err(|_| "已有一份等待回退的任务。")?;
        file.write_all(marker.as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|_| "无法保存回退确认。")?;
    }
    if let Err(e) = save(job_file(ctx), &data) {
        if rollback && pending(ctx, &data) {
            let _ = fs::remove_file(ticket(ctx));
        }
        return Err(e);
    }
    // 标识已落盘。不要持锁等待新进程启动，否则新进程的第一条状态可能被误当作取消。
    drop(_lock);
    if kind == "download" {
        // 在确认结果返回插件之前，先持久化请求。即使桌面进程随即结束，
        // 启动器仍可接管。没有可接收的启动器时，下次正常启动先办理更新。
        if signal {
            crate::update_bridge::notify(ctx);
        }
        return Ok(current(ctx));
    }
    let result = (|| {
        let mut proc = command(&exe);
        for k in [
            "GH_TOKEN",
            "GITHUB_TOKEN",
            "OPENAI_API_KEY",
            "CODEX_API_KEY",
            "CODEX_ACCESS_TOKEN",
        ] {
            proc.env_remove(k);
        }
        detached(
            proc.current_dir(&ctx.root)
                .arg(if rollback {
                    "--after-exit"
                } else {
                    "--studio-maintenance"
                })
                .arg(&marker),
        )
    })();
    if let Err(error) = result {
        let _guard = guard(ctx)?;
        if current(ctx)["id"] != marker {
            return Err(error);
        }
        if rollback && pending(ctx, &data) {
            let _ = fs::remove_file(ticket(ctx));
        }
        let mut record = data;
        record["phase"] = json!("failed");
        let _ = save(job_file(ctx), &record);
        return Err(error);
    }
    Ok(current(ctx))
}
pub fn cancel(ctx: &App, id: &str) -> Res<V> {
    let _lock = guard(ctx)?;
    let mut job = current(ctx);
    if !hex_id(id, 32, 32) || job["id"] != id || job["busy"] != true || job["phase"] == "launching"
    {
        return Err("操作已结束或已进入安装阶段，请刷新状态。".into());
    }
    if job["kind"] == "rollback" {
        if !pending(ctx, &job) {
            return Err("回退已开始核验，请查看确认窗口。".into());
        }
        fs::remove_file(ticket(ctx)).map_err(|_| "回退状态发生变化，未取消。")?;
    }
    job["phase"] = json!("cancelled");
    job["busy"] = json!(false);
    save(job_file(ctx), &job)?;
    Ok(json!({"cancelled":true}))
}
pub fn launch_installer(ctx: &App, file: &Path, info: &V) -> Res<()> {
    use std::os::windows::fs::OpenOptionsExt;
    // 校验到进程创建期间保持只读共享，不能替换或改写已核验的安装器。
    let _hold = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(file)
        .map_err(|_| "无法锁定下载完成的安装包。")?;
    if !studio_release::verified(file, info) {
        return Err("安装包在启动前校验失败。".into());
    }
    let marker = ctx.meta();
    if marker.is_null() || marker["version"] != VERSION {
        return Err("安装记录与本机路径不符。".into());
    }
    let mut cmd = command(file);
    cmd.current_dir(file.parent().ok_or("安装包目录无效。")?);
    if marker["portable"] == true {
        let root = ctx.root.to_string_lossy();
        if ctx.root.file_name().is_none_or(|s| s != "Codex Studio")
            || root.chars().any(|c| c.is_control() || c == '"')
            || !ctx.root.is_absolute()
        {
            return Err("独立安装路径无效。".into());
        }
        // 为兼容旧客户端，/D 保持在命令行最后，并使用系统的参数引号规则。
        let local = root.trim_start_matches(r"\\?\");
        cmd.arg("/PORTABLE").arg(format!("/D={local}"));
    }
    detached(&mut cmd)
}
fn advance(ctx: &App, id: &str, phase: &str, sent: u64, size: u64) -> bool {
    let Ok(_lock) = guard(ctx) else { return false };
    let mut job = current(ctx);
    if job["id"] != id || !flag(&job["busy"]) {
        return false;
    }
    job["phase"] = json!(phase);
    job["bytes"] = json!(sent);
    job["total"] = json!(size);
    save(job_file(ctx), &job).is_ok()
}
pub fn worker(ctx: &App, id: &str) -> Res<()> {
    let job = current(ctx);
    if !hex_id(id, 32, 32)
        || job["id"] != id
        || job["phase"] != "starting"
        || job["kind"] != "check"
    {
        return Err("无有效待处理更新。".into());
    }
    if !advance(ctx, id, "checking", 0, 0) {
        return Err("任务已取消。".into());
    }
    let result = studio_release::check(&ctx.store, VERSION);
    advance(
        ctx,
        id,
        if result.is_ok() { "complete" } else { "failed" },
        0,
        0,
    );
    result.map(|_| ())
}

/// 维护窗口不依赖插件存活。进程意外退出后 Windows 会释放文件锁；下一次
/// 启动可先恢复未完成的已确认下载。完成、取消、过期和旧版的记录不会再次触发。
pub fn pending_update(ctx: &App) -> Option<String> {
    let job = current(ctx);
    (job["kind"] == "download"
        && job["busy"] == true
        && studio_release::newer(string(&job["version"]), VERSION))
    .then(|| string(&job["id"]).to_owned())
}

pub struct Download {
    _lease: std::fs::File,
    id: String,
    version: String,
}

pub fn claim(ctx: &App, id: &str) -> Res<Option<Download>> {
    let _lock = guard(ctx)?;
    if pending_update(ctx).as_deref() != Some(id) {
        return Ok(None);
    }
    let path = job_file(ctx).with_extension("download-lock");
    let lease = match file_lock(&path) {
        Ok(f) => f,
        Err(_) if path.exists() => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut job = current(ctx);
    job["phase"] = json!("checking");
    job["until"] = json!(now() + 24 * 60 * 60 * 1000);
    save(job_file(ctx), &job)?;
    Ok(Some(Download {
        _lease: lease,
        id: id.to_owned(),
        version: string(&job["version"]).to_owned(),
    }))
}

impl Download {
    pub fn run(
        &self,
        ctx: &App,
        already_checked: Option<V>,
        mut notify: impl FnMut(u64, u64) -> bool,
    ) -> Res<bool> {
        let id = &self.id;
        let run = || -> Res<bool> {
            let latest = match already_checked {
                Some(v) => Some(v),
                None => studio_release::check(&ctx.store, VERSION)?,
            };
            let Some(info) = latest.filter(|v| v["version"] == self.version) else {
                advance(ctx, id, "changed", 0, 0);
                return Err("正式版已变化，请重新检查并确认版本。".into());
            };
            let size = info["size"].as_u64().unwrap_or(0);
            if !advance(ctx, id, "downloading", 0, size) {
                return Ok(false);
            }
            let mut last = 0;
            let mut cancelled = false;
            let downloaded = studio_release::download(&ctx.store, VERSION, &info, |n, total| {
                if !notify(n, total) {
                    let _ = cancel(ctx, id);
                    cancelled = true;
                    return false;
                }
                let time = now();
                if time - last < 400 && n < total {
                    return true;
                }
                last = time;
                advance(ctx, id, "downloading", n, total)
            });
            if cancelled {
                return Ok(false);
            }
            let file = downloaded?;
            if !notify(size, size) {
                let _ = cancel(ctx, id);
                return Ok(false);
            }
            if !advance(ctx, id, "launching", size, size) {
                return Ok(false);
            }
            launch_installer(ctx, &file, &info)?;
            advance(ctx, id, "wizard", size, size);
            Ok(true)
        };
        let result = run();
        if result.is_err() {
            let current = current(ctx);
            if current["id"] == *id && current["phase"] == "cancelled" {
                return Ok(false);
            }
            advance(ctx, id, "failed", 0, 0);
        }
        result
    }
}

fn notes_url(version: &str) -> String {
    let base = "https://github.com/qazplm1208-tech/codex-studio/releases";
    if crate::history::valid_build(version) && version.contains("-c") && version.len() <= 28 {
        format!("{base}/tag/v{version}")
    } else {
        base.to_owned()
    }
}
pub fn open_notes(version: &str) -> Res<()> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let url = crate::wide(notes_url(version));
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            crate::wide("open").as_ptr(),
            url.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if (result as isize) <= 32 {
        return Err("无法打开 GitHub 正式发布页，请检查默认浏览器。".into());
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notes_cannot_redirect() {
        let base = "https://github.com/qazplm1208-tech/codex-studio/releases";
        for v in [
            "",
            "0.177.4-c8/../test",
            "../",
            ":file",
            "https://example.invalid",
            "0.177.4-c1?a=1",
            "history",
        ] {
            assert_eq!(notes_url(v), base);
        }
        assert_eq!(notes_url("0.177.4-c8"), format!("{base}/tag/v0.177.4-c8"));
    }
}
pub fn maintenance(ctx: &App, name: &str, args: &V) -> Res<V> {
    match name {
        "studio_release_page" => {
            open_notes(string(&status(ctx)?["latest"]))?;
            Ok(json!({"notice":"已在默认浏览器打开正式发布页。"}))
        }
        "studio_check" => start(ctx, "check", ""),
        "studio_cancel" => cancel(ctx, string(&args["id"])),
        "studio_upgrade" | "studio_rollback" => {
            if args["accept"] != true {
                return Err("版本切换需要明确确认。".into());
            }
            let state = status(ctx)?;
            let upgrade = name == "studio_upgrade";
            let version = string(&args["version"]);
            if version.is_empty()
                || version != string(&state[if upgrade { "latest" } else { "previous" }])
                || upgrade && !flag(&state["newer"])
            {
                return Err("版本已变化，请刷新后确认。".into());
            }
            start(ctx, if upgrade { "download" } else { "rollback" }, version)
        }
        _ => Err("未知的维护操作。".into()),
    }
}
