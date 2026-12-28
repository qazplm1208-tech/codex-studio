use super::*;
use rusqlite::{Connection, params};
use serde_json::json;
use std::fs;
use tempfile::TempDir;

struct Lab {
    _tmp: TempDir,
    root: PathBuf,
    home: PathBuf,
    sqlite: PathBuf,
    store: PathBuf,
    project: PathBuf,
    out: PathBuf,
}

impl Lab {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().canonicalize().unwrap();
        let root = path.join("Codex Studio");
        let home = path.join("home");
        let sqlite = path.join("user-db");
        let project = path.join("本机测试");
        let store = path.join("Local").join("CodexPinned-0.177.4");
        let out = location(&root, store.parent().unwrap());
        for d in [
            &home,
            &sqlite,
            &root,
            &store,
            &project,
            &home.join("sessions"),
        ] {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(
            root.join("live-compact.json"),
            br#"{"mode":"hybrid","usageStats":true}"#,
        )
        .unwrap();
        Self {
            _tmp: tmp,
            root,
            home,
            sqlite,
            store,
            project,
            out,
        }
    }
    fn save(&self) -> Value {
        backup::save(
            &self.root,
            &self.home,
            &self.sqlite,
            &self.store.join("live-compact"),
            &self.out,
            "0.177.4-c7",
            2,
        )
        .unwrap()
    }
    fn call(&self, name: &str, args: Value) -> Result<Value, String> {
        execute(
            &self.root,
            &self.home,
            &self.sqlite,
            &self.store,
            name,
            &args,
        )
    }
    fn query(&self, args: Value) -> Result<Value, String> {
        self.call("studio_query", args)
    }
    fn setup_history(&self) -> (String, PathBuf, Vec<u8>) {
        let id = uuid::Uuid::new_v4().hyphenated().to_string();
        let tid = tasks::sid(&id);
        let db = Connection::open(self.sqlite.join("state_5.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE threads(id TEXT PRIMARY KEY, rollout_path TEXT,source TEXT,cwd TEXT,title TEXT,updated_at INTEGER);CREATE TABLE thread_spawn_edges(parent_thread_id TEXT,child_thread_id TEXT);").unwrap();
        let path = self.home.join("sessions").join("history.jsonl");
        let seconds = safe::time() / 1000 - 5 * 3600;
        db.execute(
            "INSERT INTO threads VALUES (?,?,?,?,?,?)",
            params![
                id,
                path.to_string_lossy(),
                "vscode",
                self.project.to_string_lossy(),
                "本机练习",
                seconds as i64
            ],
        )
        .unwrap();
        let child = uuid::Uuid::new_v4().hyphenated().to_string();
        db.execute(
            "INSERT INTO threads VALUES (?,?,?,?,?,?)",
            params![
                child,
                path.to_string_lossy(),
                "vscode",
                self.project.to_string_lossy(),
                "不显示的子会话",
                seconds as i64
            ],
        )
        .unwrap();
        db.execute(
            "INSERT INTO thread_spawn_edges VALUES (?,?)",
            params![id, child],
        )
        .unwrap();
        let date = chrono::DateTime::from_timestamp(seconds as i64, 0)
            .unwrap()
            .to_rfc3339();
        let make = |kind: &str, payload: Value| {
            format!(r#"{{"timestamp":"{date}","type":"{kind}","payload":{payload}}}"#)
        };
        let line = |payload: Value| make("event_msg", payload);
        let data=[
            make("session_meta",json!({"id":id})),
            line(json!({"type":"task_started"})),
            line(json!({"type":"item_completed","item":{"type":"UserMessage","content":[{"type":"text","text":"本机验收 https://example.invalid/private/1234 密码=不应显示"}]}})),
            make("response_item",json!({"type":"function_call","name":"update_plan","call_id":"plan_123","arguments":json!({"plan":[{"status":"completed","step":"准备合成记录"},{"status":"pending","step":"复核"}]}).to_string()})),
            make("response_item",json!({"type":"function_call_output","call_id":"plan_123","output":"ok"})),
            line(json!({"type":"item_completed","item":{"type":"CommandExecution","command":"cargo test --quiet --example 禁止复制参数","status":"completed","exit_code":0}})),
            line(json!({"type":"item_completed","item":{"type":"FileChange","status":"completed","changes":{"demo.rs":{}}}})),
            make("token_usage_record",json!({"thread_id":id,"usage":{"input_tokens":320000,"output_tokens":11}})),
            make("token_usage_record",json!({"thread_id":child,"usage":{"input_tokens":100}})),
            line(json!({"type":"task_complete","last_agent_message":"已完成本机验收。下一步复核。"})),
            line(json!({"type":"task_started"})),
            line(json!({"type":"user_message","message":"尚未结束的新要求"})),
            line(json!({"type":"turn_aborted"})),
            "{".to_owned(),
        ].join("\n");
        let packed = zstd::encode_all(data.as_bytes(), 1).unwrap();
        let zipped = safe::with_suffix(&path, ".zst");
        fs::write(&zipped, &packed).unwrap();
        let meter = self.store.join("live-compact/usage-v1");
        fs::create_dir_all(&meter).unwrap();
        let entry = json!({"v":1,"thread":tid,"at":seconds*1000,"kind":"sample","role":"main","input":320011});
        fs::write(
            meter.join(format!(
                "usage-{}-{}.jsonl",
                chrono::Local::now().format("%Y-%m-%d"),
                "1".repeat(32)
            )),
            format!("{entry}\n"),
        )
        .unwrap();
        (tid, zipped, packed)
    }
}

#[test]
fn sidebar_navigation_is_private_and_does_not_launch() {
    let lab = Lab::new();
    let (tid, _, _) = lab.setup_history();
    let resolve = |args: Value, copy: bool| {
        sidebar_target(&lab.root, &lab.home, &lab.sqlite, &lab.store, &args, copy)
    };
    let id = resolve(json!({"thread":&tid[..12]}), false).unwrap();
    assert!(tasks::valid(&id));
    assert_eq!(tasks::sid(&id), tid);
    let list = lab.query(json!({"view":"tasks"})).unwrap();
    assert!(!list.to_string().contains(&id));
    assert!(resolve(json!({"thread":id}), false).is_err());
    assert!(resolve(json!({"thread":&tid[..8]}), false).is_err());
    assert!(resolve(json!({"thread":&tid[..12],"accept":false}), true).is_err());
    assert!(
        resolve(
            json!({"thread":&tid[..12],"accept":true,"digest":"过期"}),
            true
        )
        .is_err()
    );
    let db = Connection::open(lab.sqlite.join("state_5.sqlite")).unwrap();
    let child: String = db
        .query_row("SELECT child_thread_id FROM thread_spawn_edges", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(resolve(json!({"thread":&tasks::sid(&child)[..12]}), false).is_err());
    // 夹具没有可启动程序；旧入口不能把一次解析当作用户已切换。
    assert!(
        lab.call("studio_open", json!({"thread":&tid[..12]}))
            .is_err()
    );
}

#[test]
fn preview_preserves_only_confirmed_whitespace_without_copying_more_text() {
    let lab = Lab::new();
    let (tid, file, packed) = lab.setup_history();
    let body = String::from_utf8(zstd::decode_all(&packed[..]).unwrap()).unwrap();
    let text = body
        .replace("本机验收 https:", r"本机验收\r\n第二行 https:")
        .replace(
            "已完成本机验收。下一步复核。",
            r"已完成本机验收。\n下一步复核。",
        )
        .replace(
            "尚未结束的新要求",
            &format!("第一行😊\\n第二行{}保密尾部", "长".repeat(900)),
        );
    fs::write(&file, zstd::encode_all(text.as_bytes(), 1).unwrap()).unwrap();
    for confirmed in [false, true] {
        let args = json!({"view":"preview","thread":&tid[..12],"confirmed":confirmed});
        let normal = lab.query(args.clone()).unwrap();
        assert!(normal.get("notePreview").is_none());
        let page = preview_page(&lab.root, &lab.home, &lab.sqlite, &lab.store, &args).unwrap();
        for key in ["digest", "note", "noteBytes"] {
            assert_eq!(page[key], normal[key]);
        }
        let note = normal["note"].as_str().unwrap();
        let rendered = page["notePreview"].as_str().unwrap();
        assert_eq!(note.len(), rendered.len());
        assert!(
            note.bytes()
                .zip(rendered.bytes())
                .all(|(a, b)| a == b || a == b' ' && b == b'\n')
        );
        assert!(rendered.contains("本机验收\n第二行"));
        assert!(rendered.contains("已完成本机验收。\n下一步复核。"));
        assert!(
            !rendered.contains("保密尾部")
                && !rendered.contains("不应显示")
                && !rendered.contains("example.invalid")
        );
        assert_eq!(page["previewClipped"], !confirmed);
    }
    fs::rename(&file, file.with_extension("moved")).unwrap();
    let args = json!({"view":"preview","thread":&tid[..12]});
    let cached = preview_page(&lab.root, &lab.home, &lab.sqlite, &lab.store, &args).unwrap();
    assert_eq!(cached["cached"], true);
    assert!(cached.get("notePreview").is_none());
}

#[test]
fn wal_incremental_export_and_integrity() {
    let lab = Lab::new();
    let config = lab.home.join("config.toml");
    let content = "仅限本机合成测试的内容".repeat(92);
    fs::write(&config, &content).unwrap();
    fs::write(lab.home.join("auth.json"), b"excluded").unwrap();
    fs::write(lab.home.join("sessions/opaque.jsonl"), b"excluded").unwrap();
    let mut db = Connection::open(lab.sqlite.join("state_5.sqlite")).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL; CREATE TABLE entries(no INTEGER PRIMARY KEY, body TEXT);",
    )
    .unwrap();
    let tx = db.transaction().unwrap();
    for _ in 0..835 {
        tx.execute("INSERT INTO entries(body) VALUES (?)", [&content])
            .unwrap();
    }
    tx.commit().unwrap();
    let first = lab.save();
    assert_eq!(first["count"], 3);
    assert_eq!(
        lab.query(json!({"view":"verify","backup":first["id"]}))
            .unwrap()["count"],
        3
    );
    let second = lab.save();
    assert_eq!(second["blocks"], 0);
    assert_eq!(second["unchanged"], 3);
    fs::write(&config, "新设置").unwrap();
    db.execute("INSERT INTO entries(body) VALUES ('已追加')", [])
        .unwrap();
    let third = lab.save();
    assert!(third["reused"].as_u64().unwrap() > 1024 * 1024);
    assert!(third["blocks"].as_u64().unwrap() > 0);
    let list = lab.query(json!({"view":"snapshots"})).unwrap();
    let entries = list["items"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["id"], third["id"]);
    assert_eq!(entries[1]["id"], second["id"]);
    assert!(
        lab.call(
            "studio_export",
            json!({"backup":third["id"],"accept":false})
        )
        .is_err()
    );
    assert!(
        lab.query(json!({"view":"export","backup":third["id"],"accept":true}))
            .is_err()
    );
    for (i, row) in entries.iter().enumerate() {
        let output = lab
            .call("studio_export", json!({"backup":row["id"],"accept":true}))
            .unwrap();
        let path = PathBuf::from(output["target"].as_str().unwrap());
        assert!(path.starts_with(&lab.out));
        assert!(!path.join("home/auth.json").exists() && !path.join("home/sessions").exists());
        assert_eq!(
            fs::read_to_string(path.join("home/config.toml")).unwrap(),
            if i == 0 { "新设置" } else { &content }
        );
        let check = safe::open_db(&path.join("sqlite/state_5.sqlite"), false).unwrap();
        assert_eq!(
            check
                .query_row("SELECT count(*) FROM entries", [], |r| r.get::<_, u32>(0))
                .unwrap(),
            836 - i as u32
        );
    }
    let objects = lab.out.join("objects");
    let path = fs::read_dir(&objects)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut raw = fs::read(&path).unwrap();
    assert!(!raw.windows(12).any(|b| b == &content.as_bytes()[..12]));
    let last = raw.len() - 1;
    raw[last] ^= 1;
    fs::write(path, raw).unwrap();
    assert!(entries.iter().any(|r| {
        lab.query(json!({"view":"verify","backup":r["id"]}))
            .is_err()
    }));
    let key = lab.out.join("archive.key");
    fs::rename(&key, lab.out.join("saved-key.tmp")).unwrap();
    assert!(lab.query(json!({"view":"snapshots"})).is_err());
    assert!(!key.exists());
    assert_eq!(
        db.query_row("SELECT count(*) FROM entries", [], |r| r.get::<_, u32>(0))
            .unwrap(),
        836
    );
}

#[test]
fn checkpoint_preview_and_sanitization() {
    let lab = Lab::new();
    let (tid, zipped, packed) = lab.setup_history();
    let list = lab.query(json!({"view":"tasks","page":999})).unwrap();
    assert_eq!(list["size"], 1);
    assert_eq!(list["items"][0]["thread"], tid[..12]);
    assert_eq!(list["items"][0]["hint"]["suggestLight"], true);
    let latest = lab
        .query(json!({"view":"preview","thread":&tid[..12]}))
        .unwrap();
    assert_eq!(latest["input"], 320011);
    for k in ["interrupted", "previous", "persisted", "suggestLight"] {
        assert_eq!(latest[k], true, "字段 {k} 不符");
    }
    assert!(
        latest["note"]
            .as_str()
            .unwrap()
            .contains("尚未结束的新要求")
    );
    let args = json!({"view":"preview","thread":tid,"confirmed":true});
    let previous = lab.query(args.clone()).unwrap();
    let note = previous["note"].as_str().unwrap();
    assert!(note.starts_with(notes::MARKER));
    for label in [
        "demo.rs",
        "准备合成记录",
        "复核",
        "退出码 0",
        "已完成本机验收",
        "不完整行",
    ] {
        assert!(note.contains(label), "缺少 {label}");
    }
    for label in [
        "禁止复制参数",
        "不应显示",
        "尚未结束的新要求",
        "example.invalid",
        "opaque.jsonl",
    ] {
        assert!(!note.contains(label), "泄露 {label}");
    }
    assert!(
        lab.call(
            "studio_continue",
            json!({"thread":tid,"digest":previous["digest"],"accept":false})
        )
        .is_err()
    );
    assert!(
        lab.call(
            "studio_continue",
            json!({"thread":tid,"digest":"stale","accept":true})
        )
        .is_err()
    );
    assert!(
        lab.call("studio_open", json!({"thread":"../../other"}))
            .is_err()
    );
    assert_eq!(fs::read(&zipped).unwrap(), packed);
    fs::rename(&zipped, zipped.with_extension("gone")).unwrap();
    let fallback = lab.query(args).unwrap();
    assert_eq!(fallback["cached"], true);
    assert_eq!(fallback["note"], previous["note"]);
    fs::write(
        lab.root.join("live-compact.json"),
        br#"{"checkpointResume":false}"#,
    )
    .unwrap();
    assert!(lab.query(json!({"view":"preview","thread":tid})).is_err());
}

#[test]
fn memory_bounds_and_path_rules() {
    assert!(!safe::local(Path::new(r"..\shared")));
    assert!(!safe::local(Path::new(r"\\server\share\folder")));
    assert!(!safe::local(Path::new(r"C:\a\..\b")));
    assert!(safe::local(Path::new(r"\\?\C:\project\session.jsonl")));
    for raw in [
        "https://example.invalid/a",
        "Authorization: Bearer abcdefghijklmnop",
        "密码: 隐私值",
        "令牌：示例值",
        "-----BEGIN CERTIFICATE-----abcdef",
    ] {
        let text = notes::clean(raw, 80);
        assert!(text.contains("省略") && !text.contains("隐私值"));
    }
    assert_eq!(notes::clean("文🍎字", 2), "文");
}

#[test]
#[ignore = "需要已经校验的旧版 c7 临时载荷和 Node 24，交付程序不依赖它们"]
fn legacy_compatibility() {
    use std::os::windows::process::CommandExt;
    let old = PathBuf::from(std::env::var_os("STUDIO_STORAGE_C7").expect("请指定旧版临时载荷"));
    let entry = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/rust-storage-compat.cjs")
        .canonicalize()
        .unwrap();
    let lab = Lab::new();
    fs::create_dir(&lab.out).unwrap();
    fs::write(
        lab._tmp.path().join("storage-compat.fixture"),
        "只用本次数据",
    )
    .unwrap();
    fs::write(lab.home.join("config.toml"), "旧测试配置").unwrap();
    let (tid, path, _) = lab.setup_history();
    let run = |mode: &str| {
        let child = std::process::Command::new("node.exe")
            .current_dir(lab._tmp.path())
            .arg("--no-warnings")
            .arg(&entry)
            .arg(mode)
            .env("CODEX_HOME", &lab.home)
            .env("CODEX_SQLITE_HOME", &lab.sqlite)
            .env("LOCALAPPDATA", lab.store.parent().unwrap())
            .env("STUDIO_STORAGE_C7", &old)
            .env_remove("NODE_OPTIONS")
            .env_remove("NODE_PATH")
            .env_remove("ELECTRON_RUN_AS_NODE")
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "旧版脚本异常：{}",
            String::from_utf8_lossy(&child.stderr)
        );
    };
    run("v7");
    let list = lab.query(json!({"view":"snapshots"})).unwrap();
    let id = &list["items"][0]["id"];
    assert!(id.is_string());
    let result = lab
        .call("studio_export", json!({"backup":id,"accept":true}))
        .unwrap();
    let file = PathBuf::from(result["target"].as_str().unwrap()).join("home/config.toml");
    assert_eq!(fs::read_to_string(file).unwrap(), "旧测试配置");
    let temp = path.with_extension("preserved");
    fs::rename(&path, &temp).unwrap();
    let old_note = lab
        .query(json!({"view":"preview","thread":tid,"confirmed":true}))
        .unwrap();
    assert_eq!(old_note["cached"], true);
    assert!(
        old_note["note"]
            .as_str()
            .is_some_and(|s| s.contains("已完成本机验收") && !s.contains("不应显示"))
    );
    fs::rename(temp, &path).unwrap();
    let new_note = lab
        .query(json!({"view":"preview","thread":tid,"confirmed":true}))
        .unwrap();
    assert_eq!(new_note["cached"], false);
    assert_eq!(new_note["persisted"], true);
    assert_eq!(new_note["note"], old_note["note"]);
    fs::write(lab.home.join("config.toml"), "新测试配置").unwrap();
    backup::save(
        &lab.root,
        &lab.home,
        &lab.sqlite,
        &lab.store.join("live-compact"),
        &lab.out,
        "0.177.4-c17",
        3,
    )
    .unwrap();
    run("v12");
}

#[test]
#[ignore = "需要 LC_RUN_ROOT 指向单独的试装服务"]
fn real_service_import() {
    use std::net::TcpListener;
    let package = PathBuf::from(std::env::var_os("LC_RUN_ROOT").expect("需要本机试装组件"));
    let lab = Lab::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write(
        lab.home.join("config.toml"),
        format!(
            r#"model_provider="local"
model="gpt-6.3-astra"
check_for_update_on_startup=false
sandbox_mode="read-only"
approval_policy="on-request"
[model_providers.local]
name="本机隔离验证"
base_url="http://{endpoint}/v1"
wire_api="responses"
supports_websockets=false
[analytics]
enabled=false
"#
        ),
    )
    .unwrap();
    let id = uuid::Uuid::new_v4().hyphenated().to_string();
    let tid = tasks::sid(&id);
    let rec = tasks::Record {
        id,
        tid,
        title: "本机练习".into(),
        file: lab.home.join("sessions/fake.jsonl"),
        cwd: lab.project.clone(),
        updated: safe::time(),
    };
    let context = lab.store.join("live-compact");
    fs::create_dir_all(&context).unwrap();
    let note = format!("{}本机测试编排，只有已确认笔记。", notes::MARKER);
    let new_id = bridge::create(&package, &lab.home, &lab.sqlite, &context, &rec, &note).unwrap();
    assert!(tasks::valid(&new_id));
    assert_ne!(new_id, rec.id);
    assert!(listener.accept().is_err(), "不应产生任何模型请求。");
    assert!(lab.sqlite.join("state_5.sqlite").is_file());
    let db = safe::open_db(&lab.sqlite.join("state_5.sqlite"), false).unwrap();
    let number = db
        .query_row("SELECT COUNT(*) FROM threads WHERE id=?", [new_id], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap();
    assert_eq!(number, 1);
}
