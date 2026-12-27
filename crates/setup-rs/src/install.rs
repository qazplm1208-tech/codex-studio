//! 同卷装配流程。只有原包签名、固定服务、隔离握手和必要备份全部完成后才交换目录。
//! 用户已拥有的设置只复制到新版本；任何可恢复的注册失败都将原目录换回。
use crate::{
    build_version,
    fault::{Fault, IoResult, Result, check},
    files::{self, guard, inspect_dir, inspect_file, parent, same, under},
    manifest::{self, APP_CLI, Installed, MARKER, NATIVE, Payload, RUNTIME, SETTINGS},
    official::{self, Mode},
    platform, process,
    register::{self, NAME},
};
use serde_json::Value;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use windows_sys::Win32::UI::Shell::CSIDL_LOCAL_APPDATA;

#[derive(Debug)]
pub struct Install {
    pub target: PathBuf,
    pub parent: PathBuf,
    pub portable: bool,
    pub desktop: bool,
}

pub fn default_target() -> Result<PathBuf> {
    Ok(files::folder(CSIDL_LOCAL_APPDATA)?
        .join("Programs")
        .join(NAME))
}

impl Install {
    pub fn new(path: &Path, portable: Option<bool>, desktop: bool) -> Result<Self> {
        check(
            cfg!(all(target_arch = "x86_64", target_os = "windows")),
            11,
            "此安装器仅支持 Windows x64。",
        )?;
        let target = files::local_dir(path)?;
        let base = parent(&target)?.to_path_buf();
        check(
            base.parent().is_some()
                && target
                    .file_name()
                    .is_some_and(|v| v.eq_ignore_ascii_case(NAME)),
            12,
            "安装位置必须是本机专用的 Codex Studio 子目录。",
        )?;
        let regular = default_target()?;
        let derived = !same(&target, &regular);
        let portable = portable.unwrap_or(derived);
        check(
            derived == portable,
            12,
            "安装位置与模式不符。独立副本需使用 /PORTABLE 并指定专用目录。",
        )?;
        guard(&target)?;
        if portable && target.exists() && regular.exists() {
            let a = fs::canonicalize(&target).stage(12, "核对便携路径")?;
            let b = fs::canonicalize(&regular).stage(12, "核对安装位置")?;
            check(!same(&a, &b), 12, "便携目录与正式安装位置相同。")?;
        }
        Ok(Self {
            target,
            parent: base,
            portable,
            desktop: desktop && !portable,
        })
    }

    pub fn original(&self) -> Result<Option<Installed>> {
        guard(&self.target)?;
        if !inspect_dir(&self.target)? || files::directory_empty(&self.target)? {
            return Ok(None);
        }
        Installed::read(&self.target, &self.target, self.portable).map(Some)
    }

    pub fn active(&self) -> Result<Installed> {
        self.original()?
            .ok_or_else(|| Fault::new(12, "未找到可维护的 Studio 安装。"))
    }

    pub fn check(&self) -> Result<Option<Installed>> {
        self.check_space(0)
    }

    fn check_space(&self, already_staged: u64) -> Result<Option<Installed>> {
        let original = self.original()?;
        platform::idle(&self.target)?;
        register::check_links(&self.target, self.portable, self.desktop)?;
        check(
            sufficient_space(files::capacity(&self.target)?, already_staged),
            15,
            "可用空间不足，请预留至少 10 GB 后重试。",
        )?;
        Ok(original)
    }

    pub fn register(&self, version: &str, remove: bool) -> Result<()> {
        register::register(&self.target, self.portable, self.desktop, version, remove)
    }

    pub fn had_desktop(&self) -> Result<bool> {
        Ok(!self.portable && inspect_file(&register::desktop_link()?)?.is_some())
    }

    pub fn restore_registration(&self, version: &str, had_desktop: bool) -> Result<()> {
        register::register(&self.target, self.portable, had_desktop, version, false)
    }

    fn backup(&self, stage: &Path, old: &Installed, settings: &[u8]) -> Result<()> {
        let cfg: Value = files::decode(settings, 12, "无法读取现有的 Studio 设置。")?;
        if cfg["autoBackup"] == false {
            return Ok(());
        }
        let dest = if self.portable {
            self.parent.join(".studio-user-backups")
        } else {
            files::folder(CSIDL_LOCAL_APPDATA)?.join(r"CodexStudioBackups\managed-01774")
        };
        platform::private_dir(&dest, true)?;
        let binary = under(stage, RUNTIME)?;
        let mut command = process::command(&binary, stage);
        // 仅对备份进程传递用户选定的目录。其他进程均使用独立配置与空白工作区。
        for key in ["CODEX_HOME", "CODEX_SQLITE_HOME"] {
            if let Some(value) = std::env::var_os(key).filter(|v| !v.is_empty()) {
                command.env(key, value);
            }
        }
        command
            .args(["backup", "upgrade"])
            .arg(&self.target)
            .arg(dest)
            .arg(&old.version);
        let why = "本地增量备份未完成，原程序未切换。请检查数据库、备份位置和磁盘空间。";
        let reply = process::output(command, Duration::from_secs(1200), 25, why)?;
        check(
            reply.lines().any(|s| s.starts_with("STUDIO_BACKUP_OK ")),
            25,
            why,
        )
    }

    fn assemble(
        &self,
        stage: &Path,
        old: Option<&Installed>,
        exe: &Path,
    ) -> Result<official::Response> {
        let candidate = stage.join(format!(".cs-ui-{}", files::uuid(12)));
        fs::create_dir(&candidate).stage(19, "创建官方桌面候选目录")?;
        let floor = old.map(|x| x.floor(&self.target)).transpose()?;
        let _ = crate::report(exe, "正在核对官方原包，必要时下载并验证签名与文件分块…");
        let verified = official::invoke(Mode::Install, Some(&candidate), floor.as_deref())
            .map_err(|mut e| {
                e.code = 10;
                e
            })?;
        let receipt = verified
            .package
            .as_ref()
            .ok_or_else(|| Fault::new(10, "未取得经过验证的桌面原包。"))?;
        check(
            verified.changed
                && receipt.source == crate::package::CHANNEL
                && files::hex(&receipt.sha256, 64),
            10,
            "官方原包验签记录不完整。",
        )?;
        let _ = crate::report(exe, "正在验证固定引擎和官方窗口的隔离连接…");
        manifest::overlay(stage, &candidate, receipt)?;
        let location = stage.join("version-home");
        platform::private_dir(&location, false)?;
        for (file, args) in [
            (APP_CLI, &["--version"][..]),
            (NATIVE, &["app-server", "--version"][..]),
        ] {
            let executable = under(stage, file)?;
            let mut cmd = process::command(&executable, stage);
            cmd.env("USERPROFILE", &location)
                .env("HOME", &location)
                .env("LOCALAPPDATA", &location)
                .env("APPDATA", &location)
                .env("CODEX_HOME", &location)
                .env("CODEX_SQLITE_HOME", &location)
                .args(args);
            let msg = "固定引擎版本不匹配，已保留当前程序。";
            let value = process::output(cmd, Duration::from_secs(20), 16, msg)?;
            check(
                if file == APP_CLI {
                    value == "codex-cli 0.177.4"
                } else {
                    value.ends_with(" 0.177.4")
                },
                16,
                msg,
            )?;
        }
        // 版本探测目录不应出现在最终程序清单里。
        discard_version_home(stage, &location)?;
        process::probe_with_status(&candidate, |message| {
            let _ = crate::report(exe, message);
        })?;
        rename_checked(stage, &candidate, &stage.join("app"))?;
        Ok(verified)
    }

    fn activate(
        &self,
        stage: &Path,
        previous: &Path,
        original: Option<&Installed>,
        settings: Option<&[u8]>,
        register: impl FnOnce() -> Result<()>,
    ) -> Result<bool> {
        check(
            parent(stage)? == self.parent
                && files::special(stage, ".cs-new-", 12)
                && parent(previous)? == self.parent
                && files::special(previous, ".cs-old-", 12),
            12,
            "交换目录不属于安装位置。",
        )?;
        let existed = inspect_dir(&self.target)?;
        let had_desktop = self.had_desktop()?;
        platform::idle(&self.target)?;
        let current = self.original()?;
        check(
            current.as_ref() == original,
            12,
            "安装记录已被其它进程修改，请稍后重试。",
        )?;
        if current.is_some() {
            check(
                manifest::read_settings(&self.target)?.as_deref() == settings,
                12,
                "切换前设置有变化，请重新启动安装程序。",
            )?;
        }
        if existed {
            rename_checked(&self.parent, &self.target, previous)?;
        }
        let mut moved = false;
        let action = (|| {
            rename_checked(&self.parent, stage, &self.target)?;
            moved = true;
            register()
        })();
        if let Err(why) = action {
            if moved {
                let _ = self.register(build_version(), true);
                rename_checked(&self.parent, &self.target, stage)?;
            }
            if existed {
                rename_checked(&self.parent, previous, &self.target)?;
                if let Some(old) = original {
                    self.restore_registration(&old.version, had_desktop)?;
                }
            }
            return Err(why);
        }
        Ok(existed)
    }

    pub fn install(&self, exe: &Path) -> Result<String> {
        let _ = crate::report(exe, "正在核对清单并复制 Studio 与固定引擎…");
        let base = parent(exe)?;
        let index = Payload::load(base)?;
        // 引导器预检时尚未解包，第二次检查只扣回同盘、清单内已经解压的载荷，最多 2 GiB。
        let mut unpacked = 0u64;
        if files::label(base)?[..2].eq_ignore_ascii_case(&files::label(&self.target)?[..2]) {
            let source = base.join("payload");
            guard(&source)?;
            for rel in index.files.keys() {
                let file = under(&source, rel)?;
                guard(parent(&file)?)?;
                unpacked = unpacked.saturating_add(inspect_file(&file)?.unwrap_or_default());
            }
        }
        let active = self.check_space(unpacked)?;
        let old = active.as_ref();
        files::ensure_dir(&self.parent)?;
        let nonce = files::uuid(12);
        let stage = self.parent.join(format!(".cs-new-{nonce}"));
        let previous = self.parent.join(format!(".cs-old-{nonce}"));
        check(
            files::meta(&stage).stage(12, "核对暂存路径")?.is_none()
                && files::meta(&previous).stage(12, "核对预留路径")?.is_none(),
            12,
            "暂存目录已被占用。",
        )?;
        fs::create_dir(&stage).stage(18, "准备安装暂存目录")?;
        let result = (|| -> Result<_> {
            index.install(base, &stage, &self.target, exe)?;
            let mut response = self.assemble(&stage, old, exe)?;
            let source = response
                .package
                .take()
                .ok_or_else(|| Fault::new(10, "候选界面签名记录缺失。"))?;
            let actual = source.version.clone();
            let mut saved = None;
            if let Some(item) = old {
                saved = manifest::read_settings(&self.target)?;
                if let Some(settings) = &saved {
                    files::atomic_write(&under(&stage, SETTINGS)?, settings)?;
                    let _ = crate::report(exe, "正在保留本机偏好并按设置执行升级前备份…");
                    self.backup(&stage, item, settings)?;
                    check(
                        &small_file_for_settings(&stage)? == settings,
                        12,
                        "保留原设置时内容核验失败。",
                    )?;
                }
            }
            let _ = crate::report(exe, "正在切换程序目录并登记快捷方式…");
            let moved = self.activate(&stage, &previous, old, saved.as_deref(), || {
                register::local(&self.target, build_version())?;
                Installed::register(&self.target, self.portable, source, old, &previous)?;
                self.register(build_version(), false)
            })?;
            Ok((moved, actual, response.cache_deferred))
        })();
        if stage.exists() {
            let _ = files::discard(&stage, &self.parent, ".cs-new-", 12);
        }
        let (moved, source, deferred) = result?;
        let mut text = format!(
            "已安装 Codex Studio {}。官方 x64 界面版本 {source}。",
            build_version()
        );
        if deferred {
            text.push_str("已验签组件可用。本次原包缓存未保存，下一次可能重新下载。");
        }
        if moved && old.is_some_and(|x| x.version != build_version()) {
            if let Some(prior) = old {
                self.forget_saved(prior);
                text.push_str(&format!("已保留可回退版本 {}。", prior.version));
            }
        } else if moved {
            if let Some(prior) = old {
                let _ = forget(&previous, prior);
            } else if files::directory_empty(&previous).unwrap_or(false) {
                let _ = fs::remove_dir(&previous);
            }
            if previous.exists() {
                text.push_str("已在原安装的同级目录保留未登记文件。");
            }
        }
        Ok(text)
    }

    fn forget_saved(&self, info: &Installed) {
        if info.rollback.is_some()
            && let Ok((folder, older)) = info.previous(&self.target)
        {
            let _ = forget(&folder, &older);
        }
    }

    pub fn check_removal(&self, active: &Installed, launching: bool) -> Result<()> {
        platform::idle(&self.target)?;
        let allowed = owned_names(active);
        for rel in files::walk(&self.target)?.0 {
            if launching && rel.eq_ignore_ascii_case(register::UNINSTALL) {
                continue;
            }
            if allowed.contains(&rel.to_lowercase()) {
                files::removal_ready(&under(&self.target, &rel)?)?;
            }
        }
        platform::idle(&self.target)?;
        check(
            &self.active()? == active,
            12,
            "卸载预检期间安装记录发生变化。",
        )
    }

    pub fn remove(&self) -> Result<String> {
        let active = self.active()?;
        self.check_removal(&active, false)?;
        self.register(&active.version, true)?;
        self.forget_saved(&active);
        forget(&self.target, &active)?;
        Ok(if self.target.exists() {
            "程序已移除，保留了目录中的其它文件。"
        } else {
            "程序已卸载，聊天、账户和用户配置保持不变。"
        }
        .into())
    }
}

fn sufficient_space(available: u64, already_staged: u64) -> bool {
    const GIB: u64 = 1024 * 1024 * 1024;
    available >= 10 * GIB - already_staged.min(2 * GIB)
}

fn small_file_for_settings(root: &Path) -> Result<Vec<u8>> {
    files::small_file(&under(root, SETTINGS)?, 32768)
}

fn discard_version_home(stage: &Path, location: &Path) -> Result<()> {
    let next = stage.join(format!("version-home-{}", files::uuid(16)));
    check(
        location == stage.join("version-home") && files::special(stage, ".cs-new-", 12),
        12,
        "临时版本检查目录无效。",
    )?;
    rename_checked(stage, location, &next)?;
    files::discard(&next, stage, "version-home-", 16)
}

pub fn rename_checked(base: &Path, source: &Path, destination: &Path) -> Result<()> {
    check(
        base.is_absolute()
            && parent(source)? == base
            && parent(destination)? == base
            && !same(source, destination),
        12,
        "仅允许交换同一目录中的指定程序版本。",
    )?;
    guard(source)?;
    let canonical = fs::canonicalize(base).stage(12, "核对交换根目录")?;
    let full = fs::canonicalize(source).stage(12, "核对交换目录")?;
    check(
        same(parent(&full)?, &canonical) && full.file_name() == source.file_name(),
        12,
        "实际目录与预期交换路径不匹配。",
    )?;
    for i in 0..=20 {
        check(
            inspect_dir(source)?
                && files::meta(destination)
                    .stage(12, "核对交换目标")?
                    .is_none(),
            12,
            "目录切换候选已变化。",
        )?;
        match fs::rename(source, destination) {
            Ok(()) => return Ok(()),
            Err(e) if i < 20 && matches!(e.raw_os_error(), Some(5 | 32 | 33 | 1224)) => {
                thread::sleep(Duration::from_millis(250))
            }
            Err(e) => return Err(Fault::io(19, "切换安装目录", e)),
        }
    }
    unreachable!()
}

fn owned_names(active: &Installed) -> HashSet<String> {
    let mut allowed = HashSet::new();
    for path in &active.files {
        let lower = path.to_lowercase();
        if let Some(tail) = lower.strip_prefix("app\\") {
            allowed.insert(format!("previous\\{tail}"));
        }
        allowed.insert(lower);
    }
    allowed.insert(MARKER.into());
    allowed
}

pub fn forget(root: &Path, active: &Installed) -> Result<()> {
    let normal = Path::new(&active.root);
    let parent_dir = parent(normal)?;
    check(
        root.is_absolute()
            && parent(root)? == parent_dir
            && (same(root, normal) || files::special(root, ".cs-old-", 12)),
        12,
        "待移除目录与登记信息不符。",
    )?;
    guard(root)?;
    if !inspect_dir(root)? {
        return Ok(());
    }
    let canonical = fs::canonicalize(root).stage(12, "检查程序目录")?;
    check(
        same(
            parent(&canonical)?,
            &fs::canonicalize(parent_dir).stage(12, "检查安装父目录")?,
        ),
        12,
        "移除目录超出安装位置。",
    )?;
    let allowed = owned_names(active);
    let (mut files, _) = files::walk(root)?;
    // 意外被占用时仍留有卸载程序和安装清单，可以再次执行同一卸载操作。
    files.sort_by_key(|name| {
        if name.eq_ignore_ascii_case(MARKER) {
            2
        } else if name.eq_ignore_ascii_case(register::UNINSTALL) {
            1
        } else {
            0
        }
    });
    let mut parents = HashSet::new();
    for rel in files {
        if !allowed.contains(&rel.to_lowercase()) {
            continue;
        }
        let path = under(root, &rel)?;
        if inspect_file(&path)?.is_some() {
            crate::fault::retry_io(|| fs::remove_file(&path)).stage(19, "移除程序文件")?;
        }
        let mut ancestor = parent(&path)?;
        while ancestor != root && ancestor.starts_with(root) {
            parents.insert(ancestor.to_owned());
            ancestor = parent(ancestor)?;
        }
    }
    let mut parents: Vec<_> = parents.into_iter().collect();
    parents.sort_by_key(|dir| std::cmp::Reverse(dir.components().count()));
    for folder in parents {
        if inspect_dir(&folder)? && files::directory_empty(&folder)? {
            fs::remove_dir(folder).stage(19, "移除程序空目录")?;
        }
    }
    if files::directory_empty(root)? {
        fs::remove_dir(root).stage(19, "移除程序根目录")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        manifest::MCP,
        package::{CHANNEL, Receipt},
    };
    use serde_json::json;

    struct Trial {
        base: PathBuf,
        app: Install,
        stage: PathBuf,
        previous: PathBuf,
    }

    fn sample(dir: &Path, logical: &Path, version: &str) -> Installed {
        files::ensure_dir(dir).unwrap();
        let cli = under(dir, register::DESKTOP).unwrap();
        files::ensure_dir(parent(&cli).unwrap()).unwrap();
        fs::write(cli, version).unwrap();
        fs::write(dir.join(register::UNINSTALL), "旧版卸载器样本").unwrap();
        fs::write(dir.join(SETTINGS), b"{\"usageRetentionDays\":44}").unwrap();
        let plugin = under(dir, MCP).unwrap();
        files::ensure_dir(parent(&plugin).unwrap()).unwrap();
        let legacy = json!({"mcpServers":{"codex_studio_ui":{
            "command":logical.join(register::DESKTOP),
            "args":[logical.join(r"desktop\resources\app\studio\server.cjs")],
            "env":{"ELECTRON_RUN_AS_NODE":"1"}
        }}});
        fs::write(&plugin, files::encode(&legacy).unwrap()).unwrap();
        let item = Installed {
            product: manifest::PRODUCT.into(),
            version: version.into(),
            root: logical.to_str().unwrap().into(),
            source_version: "26.1218.6710.0".into(),
            source: CHANNEL.into(),
            source_sha256: "b".repeat(64),
            portable: true,
            files: files::walk(dir).unwrap().0,
            maintenance_sha256: None,
            ownership_sha256: None,
            rollback: None,
            rollback_version: None,
            rollback_seal: None,
        };
        fs::write(dir.join(MARKER), files::encode(&item).unwrap()).unwrap();
        item
    }

    impl Trial {
        fn new() -> Self {
            let base = std::env::temp_dir().join(format!("setup-test-{}", files::uuid(16)));
            platform::private_dir(&base, false).unwrap();
            let target = base.join(NAME);
            sample(&target, &target, "0.177.4-c7");
            let app = Install::new(&target, Some(true), false).unwrap();
            let nonce = files::uuid(12);
            let stage = base.join(format!(".cs-new-{nonce}"));
            let previous = base.join(format!(".cs-old-{nonce}"));
            sample(&stage, &target, build_version());
            fs::remove_file(stage.join(MARKER)).unwrap();
            Self {
                base,
                app,
                stage,
                previous,
            }
        }
    }
    impl Drop for Trial {
        fn drop(&mut self) {
            let _ = files::discard(&self.base, &std::env::temp_dir(), "setup-test-", 16);
        }
    }

    #[test]
    fn capacity_before_and_after_unpack() {
        let gib = 1024 * 1024 * 1024;
        assert!(sufficient_space(10 * gib, 0));
        assert!(!sufficient_space(10 * gib - 1, 0));
        assert!(sufficient_space(9 * gib, gib));
        assert!(!sufficient_space(9 * gib - 1, gib));
        assert!(!sufficient_space(8 * gib - 1, u64::MAX));
    }

    #[test]
    fn reject_unowned_and_links() {
        let t = Trial::new();
        assert!(Install::new(&t.base, Some(true), false).is_err());
        assert!(Install::new(&t.app.target, Some(false), false).is_err());
        let marker = t.app.target.join(MARKER);
        fs::remove_file(&marker).unwrap();
        assert!(t.app.check().is_err());
        assert!(t.app.remove().is_err());
        assert!(t.app.target.join(SETTINGS).exists());
    }

    #[test]
    fn in_use_uninstall_retains_manifest() {
        let t = Trial::new();
        let p = under(&t.app.target, register::DESKTOP).unwrap();
        let before = manifest::seal(&t.app.target).unwrap();
        let locked = files::unlock_read(&p).unwrap();
        let failed = t.app.remove().unwrap_err();
        assert_eq!(failed.code, 19);
        drop(locked);
        assert_eq!(manifest::seal(&t.app.target).unwrap(), before);
        assert!(t.app.active().is_ok());
        t.app.remove().unwrap();
        assert!(!t.app.target.exists());
    }

    #[test]
    fn staged_registration_failure() {
        let t = Trial::new();
        let original = t.app.active().unwrap();
        let settings = manifest::read_settings(&t.app.target).unwrap();
        let before = manifest::seal(&t.app.target).unwrap();
        let result = t.app.activate(
            &t.stage,
            &t.previous,
            Some(&original),
            settings.as_deref(),
            || Err(Fault::new(17, "模拟登记失败。")),
        );
        assert_eq!(result.unwrap_err().code, 17);
        assert_eq!(before, manifest::seal(&t.app.target).unwrap());
        assert!(t.stage.is_dir() && !t.previous.exists());
        fs::write(t.app.target.join(SETTINGS), b"{}").unwrap();
        assert!(
            t.app
                .activate(
                    &t.stage,
                    &t.previous,
                    Some(&original),
                    settings.as_deref(),
                    || Ok(())
                )
                .is_err()
        );
        assert!(t.stage.is_dir() && !t.previous.exists());
    }

    #[test]
    fn restore_c7_settings_and_launch_target() {
        let t = Trial::new();
        let original = t.app.active().unwrap();
        let legacy = fs::read(under(&t.app.target, MCP).unwrap()).unwrap();
        let settings = manifest::read_settings(&t.app.target).unwrap();
        let newer = under(&t.stage, MCP).unwrap();
        fs::write(
            newer,
            br#"{"mcpServers":{"codex_studio_ui":{"args":["mcp"]}}}"#,
        )
        .unwrap();
        t.app
            .activate(
                &t.stage,
                &t.previous,
                Some(&original),
                settings.as_deref(),
                || {
                    let source = Receipt {
                        source: CHANNEL.into(),
                        version: "26.1218.6710.0".into(),
                        sha256: "a".repeat(64),
                        bytes: 11,
                        etag: None,
                        modified: None,
                    };
                    Installed::register(&t.app.target, true, source, Some(&original), &t.previous)?;
                    Ok(())
                },
            )
            .unwrap();
        let active = t.app.active().unwrap();
        assert_eq!(active.version, build_version());
        assert!(active.previous(&t.app.target).is_ok());
        let old_cli = under(&t.previous, register::DESKTOP).unwrap();
        fs::write(&old_cli, "意料外变动").unwrap();
        assert!(crate::rollback::trial(&t.app, &active).is_err());
        assert_eq!(t.app.active().unwrap().version, build_version());
        fs::write(&old_cli, "0.177.4-c7").unwrap();
        let keep = b"{\"usageRetentionDays\":33,\"autoProbe\":false}";
        fs::write(t.app.target.join(SETTINGS), keep).unwrap();
        let result = crate::rollback::trial(&t.app, &active).unwrap();
        assert_eq!(result, "0.177.4-c7");
        assert_eq!(
            fs::read(under(&t.app.target, MCP).unwrap()).unwrap(),
            legacy
        );
        assert_eq!(fs::read(t.app.target.join(SETTINGS)).unwrap(), keep);
        let foreign = t.app.target.join("自建文件.txt");
        fs::write(&foreign, b"outside").unwrap();
        t.app.remove().unwrap();
        assert!(foreign.is_file() && !t.app.target.join(register::DESKTOP).exists());
    }
}
