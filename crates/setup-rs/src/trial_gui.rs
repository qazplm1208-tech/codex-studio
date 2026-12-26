//! 原版界面自动同步、回退与暂停的隔离协议回归。仅由本次便携验收脚本创建的目录可用。
//! 运行时需要 STUDIO_QA_PORTABLE_ROOT；不对正式安装、真实用户目录或商店安装执行操作。
use crate::{
    build_version,
    fault::{Fault, IoResult, Result, check},
    files::{
        self, decode, digest, encode, guard, inspect_dir, inspect_file, parent, small_file, under,
    },
    install::Install,
    manifest::RUNTIME,
    package::CHANNEL,
    platform::{self, NamedLock},
    process, register,
};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};

fn metadata(path: &Path) -> Result<Value> {
    decode(&small_file(path, 65536)?, 12, "隔离试装记录格式无效。")
}

fn trial(root: &Path) -> Result<()> {
    let install = Install::new(root, Some(true), false)?;
    let _lock = NamedLock::setup()?;
    let dir = &install.parent;
    check(
        files::special(dir, "rolltest-", 12)
            && root.file_name().is_some_and(|v| v == register::NAME),
        12,
        "此用例只接受独立试装目录。",
    )?;
    let label = files::label(
        dir.file_name()
            .map(Path::new)
            .ok_or_else(|| Fault::new(12, "没有隔离目录。"))?,
    )?;
    let tag = small_file(&under(dir, "trial-only.txt")?, 128)?;
    check(tag == label.as_bytes(), 12, "试验标记与目录不匹配。")?;
    let receipt = metadata(&under(dir, "test-receipt.json")?)?;
    let record = install.active()?;
    check(
        record.portable
            && record.version == build_version()
            && record.source == CHANNEL
            && receipt["root"] == files::label(root)?
            && receipt["version"] == record.version
            && receipt["trial"] == label
            && receipt["uninstall"] == digest(&under(root, register::UNINSTALL)?)?
            && receipt["launcher"] == digest(&under(root, register::DESKTOP)?)?,
        12,
        "与本次便携试装的登记数据不符。",
    )?;
    platform::idle(root)?;
    let profile = dir.join("isolated-user");
    for sub in [
        "home",
        "Temp",
        "Roaming",
        "Local",
        "AppData/Local",
        "AppData/Roaming",
    ] {
        let location = under(&profile, sub)?;
        guard(&location)?;
        check(inspect_dir(&location)?, 12, "必须有完整的独立用户目录。")?;
    }
    let service = under(root, RUNTIME)?;
    let native = metadata(&under(root, "desktop/resources/app/native-files.json")?)?;
    check(
        native["files"]["StudioRuntime.exe"] == digest(&service)?,
        12,
        "运行时组件不匹配。",
    )?;
    let source = under(&profile, "Local/CodexPinned-0.177.4/official-source")?;
    guard(&source)?;
    let cached = metadata(&source.join("latest.json"))?;
    check(
        cached["version"] == record.source_version
            && cached["sha256"] == record.source_sha256
            && digest(&source.join("ChatGPT-x64.msix"))? == record.source_sha256,
        12,
        "需要本次验签通过的隔离缓存。",
    )?;
    let run = |mode: &str| -> Result<Value> {
        let mut cmd = process::command(&service, root);
        let home = profile.join("home");
        cmd.env("USERPROFILE", &profile)
            .env("LOCALAPPDATA", profile.join("Local"))
            .env("APPDATA", profile.join("Roaming"))
            .env("TEMP", profile.join("Temp"))
            .env("TMP", profile.join("Temp"))
            .env("CODEX_HOME", &home)
            .env("CODEX_SQLITE_HOME", &home)
            .env("HOME", &home)
            .args(["gui", mode]);
        let reply = process::output(
            cmd,
            Duration::from_secs(480),
            16,
            "隔离窗口更新进程没有完成。",
        )?;
        decode(reply.as_bytes(), 16, "窗口更新进程输出格式无效。")
    };
    let path = under(root, "app/studio-version.json")?;
    let previous = under(root, "previous")?;
    let hold = under(root, "update-hold.json")?;
    guard(parent(&path)?)?;
    check(
        !inspect_dir(&previous)? && inspect_file(&hold)?.is_none(),
        12,
        "必须从全新的便携临时安装开始。",
    )?;
    let original = small_file(&path, 65536)?;
    let mut fake: Value = decode(&original, 12, "窗口版本记录异常。")?;
    check(
        fake["source"] == CHANNEL
            && fake["sha256"] == record.source_sha256
            && fake["version"] == record.source_version
            && files::version(&record.source_version) > Some([0, 0, 0, 1]),
        12,
        "界面版本或原包校验值异常。",
    )?;
    let before = run("auto")?;
    check(
        before["version"] == record.source_version && before["previous"].is_null(),
        12,
        "同版不应重复切换。",
    )?;
    fake["version"] = json!("0.0.0.1");
    files::atomic_write(&path, &encode(&fake)?)?;
    let result = (|| -> Result<()> {
        let changed = run("auto")?;
        check(
            changed["version"] == record.source_version && changed["previous"] == "0.0.0.1",
            16,
            "自动切换失败。",
        )?;
        let next = metadata(&path)?;
        check(
            next["sha256"] == record.source_sha256
                && next["source"] == CHANNEL
                && run("verify")?["engine"] == "0.177.4",
            16,
            "升级后的来源或引擎发生变化。",
        )?;
        let old = run("rollback")?;
        check(
            old["version"] == "0.0.0.1" && old["previous"] == record.source_version,
            16,
            "未回退到指定窗口。",
        )?;
        let pause = run("auto")?;
        check(
            pause["version"] == "0.0.0.1" && metadata(&hold)?["version"] == record.source_version,
            16,
            "回退后的版本暂停未生效。",
        )?;
        Ok(())
    })();
    // 两棵目录均来自同一份已核验原包，测试只修改当前目录的版本记录。
    let current = metadata(&path)?;
    if current["source"] == CHANNEL && current["sha256"] == record.source_sha256 {
        files::atomic_write(&path, &original)?;
    }
    if inspect_file(&hold)?.is_some() && metadata(&hold)?["version"] == record.source_version {
        fs::remove_file(&hold).stage(19, "移除本次隔离测试的暂停标记")?;
    }
    result?;
    check(
        run("verify")?["version"] == record.source_version && small_file(&path, 65536)? == original,
        16,
        "还原窗口版本或固定引擎核验失败。",
    )?;
    for item in fs::read_dir(root).stage(12, "核对临时目录")? {
        let name = item.stage(12, "核对临时项目")?.file_name();
        check(
            !name.to_string_lossy().starts_with(".studio-"),
            12,
            "仍有更新暂存文件未释放。",
        )?;
    }
    Ok(())
}

#[test]
#[ignore = "需先用 tests/rust-install.ps1 -Mode smoke 创建隔离安装，再指定 STUDIO_QA_PORTABLE_ROOT"]
fn portable_official_update() {
    let path = PathBuf::from(env::var_os("STUDIO_QA_PORTABLE_ROOT").expect("请指定本次试装目录"));
    let root = files::local_dir(&path).unwrap();
    trial(&root).unwrap();
    println!("官方窗口同步、候选握手、回退、暂停、固定引擎和临时目录释放检查通过。");
}

#[cfg(test)]
mod mcp_updates {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::{
        io::{Read, Write},
        process::Stdio,
        thread,
        time::Instant,
    };

    struct View {
        temp: PathBuf,
        base: PathBuf,
        app: PathBuf,
        user: PathBuf,
        binary: PathBuf,
        store: PathBuf,
    }
    impl View {
        fn new() -> Self {
            let temp = files::local_dir(&env::temp_dir()).unwrap();
            let base = temp.join(format!("studio-mcp-{}", files::uuid(16)));
            platform::private_dir(&base, false).unwrap();
            let app = base.join("Codex Studio");
            let binary = app.join(RUNTIME);
            let user = base.join("测试用户");
            let store = user.join("AppData/Local/CodexPinned-0.177.4");
            for dir in [
                &store,
                &user.join("AppData/Roaming"),
                &user.join("home"),
                &user.join("Temp"),
            ] {
                files::ensure_dir(dir).unwrap();
            }
            let helper = env::var_os("STUDIO_QA_RUNTIME_EXE")
                .map(PathBuf::from)
                .expect("请指定本次编译的 StudioRuntime.exe");
            assert!(helper.is_absolute() && helper.file_name().unwrap() == "StudioRuntime.exe");
            guard(parent(&helper).unwrap()).unwrap();
            files::copy_checked(&helper, &binary, None).unwrap();
            let data = json!({"root":app,"product":crate::manifest::PRODUCT,"portable":true,"version":build_version(),"rollbackVersion":"0.177.4-c7"});
            files::save_new(&app.join(crate::manifest::MARKER), &encode(&data).unwrap()).unwrap();
            let settings = json!({"checkStudioUpdates":false,"routeMonitor":false,"autoProbe":false,"reduceIdleMemory":false});
            files::save_new(
                &app.join(crate::manifest::SETTINGS),
                &encode(&settings).unwrap(),
            )
            .unwrap();
            Self {
                temp,
                base,
                app,
                user,
                binary,
                store,
            }
        }
        fn status(&self, latest: &str) {
            let data = json!({"schema":1,"installed":build_version(),"result":"available","lastSuccess":123456789,"checked":123456789,"latest":latest,"attempt":3});
            files::atomic_write(
                &self.store.join("studio-update-status.json"),
                &encode(&data).unwrap(),
            )
            .unwrap();
        }
        fn rpc(&self, name: &str, arguments: Value) -> Value {
            let mut cmd = process::command(&self.binary, &self.app);
            let home = self.user.join("home");
            cmd.arg("mcp")
                .env("USERPROFILE", &self.user)
                .env("LOCALAPPDATA", self.user.join("AppData/Local"))
                .env("APPDATA", self.user.join("AppData/Roaming"))
                .env("TEMP", self.user.join("Temp"))
                .env("TMP", self.user.join("Temp"))
                .env("CODEX_HOME", &home)
                .env("HOME", &home)
                .env("CODEX_SQLITE_HOME", &home)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped());
            let mut child = cmd.spawn().unwrap();
            let input = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":arguments}});
            let mut sink = child.stdin.take().unwrap();
            writeln!(sink, "{input}").unwrap();
            drop(sink);
            let stream = child.stdout.take().unwrap();
            let answer = thread::spawn(move || {
                let mut buf = Vec::new();
                stream.take(655360).read_to_end(&mut buf).unwrap();
                buf
            });
            let started = Instant::now();
            let status = loop {
                if let Some(status) = child.try_wait().unwrap() {
                    break status;
                }
                if started.elapsed() > Duration::from_secs(15) {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("隔离的更新协议测试超时。")
                }
                thread::sleep(Duration::from_millis(15));
            };
            assert!(status.success());
            let data = answer.join().unwrap();
            let mut reply: Value = serde_json::from_slice(&data).unwrap();
            assert_eq!(reply["id"], 1);
            assert_eq!(reply["jsonrpc"], "2.0");
            reply["result"].take()
        }
        fn page(&self) -> String {
            let result = self.rpc("studio_view", json!({"view":"updates"}));
            let html = result["structuredContent"]["html"].as_str().unwrap();
            assert!(!html.contains("暂时无法显示"));
            html.to_owned()
        }
        fn current(&self) -> Value {
            self.rpc("studio_query", json!({"view":"status"}))["structuredContent"].take()
        }
    }
    impl Drop for View {
        fn drop(&mut self) {
            let _ = files::discard(&self.base, &self.temp, "studio-mcp-", 16);
        }
    }

    #[test]
    #[ignore = "只复制本次编译的 StudioRuntime.exe 到独立目录；不运行下载的程序或打开浏览器"]
    fn update_controls() {
        let sample = View::new();
        let current = build_version();
        let next = format!("0.177.4-c{}", files::build_number(current).unwrap() + 1);
        let package: Value = serde_json::from_slice(include_bytes!(
            "../../../desktop/resources/app/package.json"
        ))
        .unwrap();
        assert_eq!(package["version"], current);
        sample.status(&next);
        let item = sample.current();
        assert_eq!(item["version"], current);
        assert_eq!(item["latest"], next);
        assert_eq!(item["lastSuccess"], 123456789);
        assert_eq!(item["newer"], true);
        assert_eq!(item["previous"], "0.177.4-c7");
        assert_eq!(item["values"]["checkStudioUpdates"], false);
        assert!(item["job"].is_null());
        for (name, args) in [
            ("studio_upgrade", json!({"accept":false,"version":next})),
            ("studio_upgrade", json!({"accept":true,"version":current})),
            ("studio_upgrade", json!({"version":next})),
            (
                "studio_rollback",
                json!({"accept":false,"version":"0.177.4-c7"}),
            ),
            (
                "studio_rollback",
                json!({"accept":true,"version":"0.177.4-c1"}),
            ),
        ] {
            assert_eq!(sample.rpc(name, args)["isError"], true);
        }
        assert!(sample.current()["job"].is_null());
        assert!(!sample.app.join(".studio-rollback-wait").exists());
        let key = format!("{:x}", Sha256::digest(files::lower(&sample.app).as_bytes()));
        let path = sample
            .store
            .join(format!("studio-action-{}.json", &key[..16]));
        let id = files::uuid(32);
        let pending = json!({"kind":"download","phase":"downloading","build":current,"version":next,
            "until":chrono::Utc::now().timestamp_millis()+60000,"id":id,"bytes":360,"total":720});
        files::save_new(&path, &encode(&pending).unwrap()).unwrap();
        assert_eq!(sample.current()["job"]["busy"], true);
        assert_eq!(
            sample.rpc("studio_cancel", json!({"id":files::uuid(32)}))["isError"],
            true
        );
        assert_eq!(
            sample.rpc("studio_cancel", json!({"id":id}))["structuredContent"]["cancelled"],
            true
        );
        let cancelled = sample.current();
        assert_eq!(cancelled["job"]["busy"], false);
        assert_eq!(cancelled["job"]["phase"], "cancelled");
        assert!(!sample.store.join("studio-updates").exists());
        println!("已验证真实 MCP 便携状态、禁用自动检查、拒绝缺少确认或版本变化的操作及取消传输。");
    }

    #[test]
    #[ignore = "仅渲染隔离的更新页，验证入口和确认语义，不打开发布页或安装程序"]
    fn offers_only_for_newer_versions() {
        let sample = View::new();
        let current = build_version();
        let next = format!("0.177.4-c{}", files::build_number(current).unwrap() + 1);
        sample.status(&next);
        let page = sample.page();
        for text in [
            "检查更新",
            "查看发行说明",
            "下载并安装",
            "下载并校验",
            "回退上一版",
        ] {
            assert!(page.contains(text), "更新页缺少 {text}");
        }
        for version in [current, "0.177.4-c1", "0.177.4-beta"] {
            sample.status(version);
            let page = sample.page();
            assert!(!page.contains("下载并安装"));
            assert!(page.contains("查看发行说明"));
            assert_eq!(sample.current()["newer"], false);
        }
        assert!(!sample.store.join("studio-updates").exists());
    }
}
