//! 使用临时目录与合成输入。普通测试没有网络，跨服务用例仅连接本次子进程的回环地址。
use super::*;
#[path = "review_tests.rs"]
mod tool_reviews;
use std::{cell::RefCell, fs, path::PathBuf};

struct Lab {
    _temp: tempfile::TempDir,
    ctx: App,
}
impl Lab {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().to_owned();
        let ctx = App {
            root: base.join("安装试样"),
            local: base.clone(),
            store: base.join("local"),
            home: base.join("home"),
            sqlite: base.join("sqlite"),
        };
        fs::create_dir_all(&ctx.root).unwrap();
        fs::write(
            ctx.prefs(),
            br#"{"usageStats":true,"performanceHistory":false,"autoProbe":false}"#,
        )
        .unwrap();
        Self { _temp: tmp, ctx }
    }
    fn local(&self, a: V) -> Res<V> {
        process(&self.ctx, &a, "", &|_, _| panic!("离线操作不应联网。"))
    }
    fn mock(&self, a: V, post: &Post) -> Res<V> {
        process(&self.ctx, &a, "synthetic.invalid", post)
    }
    fn prepare(&self, service: &str) -> V {
        let v = process(
            &self.ctx,
            &json!({"action":"preview","kind":"usage","body":"测试反馈中的普通消息。"}),
            service,
            &|_, _| panic!("预览不联网。"),
        )
        .unwrap();
        json!({"action":"send","kind":v["kind"],"title":v["title"],"body":v["body"],"digest":v["digest"],"accept":true})
    }
}

#[test]
fn approved_path_boundaries_and_explicit_diagnostics() {
    let samples: Vec<(String, String)> =
        serde_json::from_str(include_str!("../../../../tests/feedback-paths.json")).unwrap();
    let lab = Lab::new();
    assert_eq!(samples.len(), 15);
    for (text, expected) in samples {
        let shown = lab.local(json!({"action":"preview","body":text})).unwrap();
        assert_eq!(shown["body"], expected);
        assert_eq!(shown["blocked"], false);
        assert_eq!(
            shown["markdown"]
                .as_str()
                .unwrap()
                .matches(&expected)
                .count(),
            1
        );
    }
    let fresh = lab.local(json!({"action":"status"})).unwrap();
    assert_eq!(fresh["configured"], false);
    assert!(!storage::directory(&lab.ctx).exists());
    assert_eq!(
        lab.local(json!({"action":"diagnostics","items":[]}))
            .unwrap()["text"],
        ""
    );
    let fields = lab
        .local(json!({"action":"diagnostics","items":["performance","usage"]}))
        .unwrap();
    let details = string(&fields["text"]);
    assert!(
        !details.contains("固定引擎")
            && details.contains("近期样本")
            && details.contains("本机计数")
    );
    for invalid in [
        json!({"action":"diagnostics","items":["logs"]}),
        json!({"action":"diagnostics","items":["version","version"]}),
        json!({"action":"feedback"}),
        json!({"action":"preview","body":"一条","file":"任意文件"}),
        json!({"action":"preview","body":"一条","product":"switch"}),
        json!({"action":"send","body":"一条","url":"https://example.invalid/"}),
    ] {
        assert!(lab.local(invalid).is_err());
    }
    assert!(
        crate::operations::call(&lab.ctx, "studio_feedback", &json!({"action":"draft"})).is_err()
    );
}

#[test]
fn diagnostics_do_not_repeat_a_one_line_title_or_change_the_sent_fields() {
    let lab = Lab::new();
    let title = "切换窗口之后按钮位置不对。";
    let body = format!("{title}\n\n附加诊断：\n今日 Studio 本机计数：2 条响应");
    let visible = lab.local(json!({"action":"preview","body":body})).unwrap();
    assert_eq!(visible["title"], title);
    assert_eq!(visible["body"], body);
    assert_eq!(string(&visible["markdown"]).matches(title).count(), 1);
    assert!(string(&visible["markdown"]).contains("2 条响应"));
    let original = Letter::parse(&visible).unwrap();
    assert_eq!(original.digest(""), visible["digest"]);
    let separate = lab
        .local(json!({"action":"preview","title":"另一份标题","body":body}))
        .unwrap();
    assert!(string(&separate["markdown"]).contains("另一份标题"));
    assert_eq!(string(&separate["markdown"]).matches(title).count(), 1);
    assert_ne!(visible["digest"], separate["digest"]);
}
#[test]
fn local_preview_draft_offline_export_and_restore() {
    let lab = Lab::new();
    let plain = "合成草稿 密码=不可外传 邮箱 qa@example.invalid";
    lab.local(json!({"action":"save","body":plain})).unwrap();
    assert_eq!(lab.local(json!({"action":"draft"})).unwrap()["body"], plain);
    let blob = fs::read(storage::directory(&lab.ctx).join("private.bin")).unwrap();
    assert!(!blob.windows(12).any(|part| part == &plain.as_bytes()[..12]));
    let review = lab.local(json!({"action":"preview","body":plain})).unwrap();
    assert!(
        !review.to_string().contains("不可外传") && !review.to_string().contains("example.invalid")
    );
    let mut args = lab.prepare("");
    assert_eq!(lab.local(args.clone()).unwrap()["sent"], false);
    args["body"] = json!("未预览的文本");
    assert!(lab.local(args.clone()).is_err());
    args = lab.prepare("");
    args["accept"] = V::Bool(false);
    assert!(lab.local(args.clone()).is_err());
    let out = lab.ctx.root.join("本机导出.md");
    export::write(&out, string(&review["markdown"])).unwrap();
    assert_eq!(
        fs::read_to_string(&out).unwrap(),
        string(&review["markdown"])
    );
    assert!(export::write(&out, "禁止覆盖").is_err());
    assert!(export::write(&out.with_extension("txt"), "禁止其他格式").is_err());
    assert!(lab.local(json!({"action":"clear","accept":false})).is_err());
    revisions::change(&lab.ctx, "F03", false).unwrap();
    assert!(lab.local(json!({"action":"draft"})).is_err());
    revisions::change(&lab.ctx, "F03", true).unwrap();
    assert_eq!(lab.local(json!({"action":"draft"})).unwrap()["body"], plain);
    lab.local(json!({"action":"clear","accept":true})).unwrap();
    assert_eq!(lab.local(json!({"action":"draft"})).unwrap()["empty"], true);
}

#[test]
fn network_switch_is_independent_of_local_drafts_and_never_auto_sends() {
    let lab = Lab::new();
    revisions::change(&lab.ctx, "N01", false).unwrap();
    let status = sidebar(&lab.ctx, &json!({"action":"status"})).unwrap();
    assert_eq!(status["networkDisabled"], true);
    assert_eq!(status["configured"], false);
    assert_eq!(status["enabled"], true);
    sidebar(&lab.ctx, &json!({"action":"save","body":"草稿样本"})).unwrap();
    let submission = lab.prepare("");
    assert_eq!(sidebar(&lab.ctx, &submission).unwrap()["sent"], false);
    assert!(
        sidebar(
            &lab.ctx,
            &json!({"action":"lookup","code":generate().unwrap()})
        )
        .is_err()
    );
    revisions::change(&lab.ctx, "N01", true).unwrap();
    assert_eq!(
        sidebar(&lab.ctx, &json!({"action":"draft"})).unwrap()["body"],
        "草稿样本"
    );
    assert!(storage::read(&lab.ctx).unwrap().receipts.is_empty());
}

#[test]
fn previous_studio_receipt_survives_upgrade_and_network_pause() {
    let lab = Lab::new();
    let endpoint = "synthetic.invalid";
    let original = lab.prepare(endpoint);
    let legacy_hash = digest(
        json!([
            "studio.feedback.v1",
            endpoint,
            original["kind"],
            original["title"],
            original["body"]
        ])
        .to_string(),
    );
    assert_eq!(original["digest"], legacy_hash);
    let code = generate().unwrap();
    let legacy_id = "CS-1234567890abcdef";
    storage::edit(&lab.ctx, |local| {
        local.receipts.push(Receipt {
            id: legacy_id.into(),
            code: code.clone(),
            digest: legacy_hash,
            at: now(),
            status: "received".into(),
        });
        Ok(())
    })
    .unwrap();
    let file = storage::directory(&lab.ctx).join("private.bin");
    let before = fs::read(&file).unwrap();
    let calls = std::cell::Cell::new(0);
    let via = |a: V| {
        sidebar_via(&lab.ctx, &a, endpoint, &|action, body| {
            assert!(matches!(action, Action::Lookup));
            calls.set(calls.get() + 1);
            let q: V = serde_json::from_slice(body).unwrap();
            assert!(q["code"] == code && q["product"] == PRODUCT);
            Ok((200,serde_json::to_vec(&json!({"ok":true,"id":legacy_id,"product":"studio","status":"resolved","message":"","updatedAt":now()})).unwrap()))
        })
    };
    let status = || via(json!({"action":"status"})).unwrap();
    assert_eq!(status()["configured"], true);
    assert_eq!(status()["receipts"][0]["id"], legacy_id);
    revisions::change(&lab.ctx, "N01", false).unwrap();
    assert_eq!(status()["networkDisabled"], true);
    assert_eq!(status()["configured"], false);
    assert_eq!(status()["receipts"][0]["id"], legacy_id);
    assert!(via(json!({"action":"lookup","code":code})).is_err());
    assert!(via(json!({"action":"result","code":code,"result":"open","accept":true})).is_err());
    assert!(via(original.clone()).is_err());
    assert_eq!(via(lab.prepare("")).unwrap()["sent"], false);
    assert_eq!(fs::read(&file).unwrap(), before);
    revisions::change(&lab.ctx, "N01", true).unwrap();
    assert_eq!(status()["configured"], true);
    assert_eq!(calls.get(), 0);
    let replay = via(original).unwrap();
    assert!(replay["sent"] == true && replay["id"] == legacy_id && replay["code"] == code);
    assert_eq!(calls.get(), 0);
    let progress = via(json!({"action":"lookup","code":code})).unwrap();
    assert_eq!(calls.get(), 1);
    assert_eq!(progress["status"], "resolved");
    assert_eq!(status()["receipts"].as_array().unwrap().len(), 1);
    assert_eq!(status()["receipts"][0]["status"], "resolved");
}
#[test]
fn interrupted_send_reuses_encrypted_code_and_never_retries_on_its_own() {
    let lab = Lab::new();
    let approved = lab.prepare("synthetic.invalid");
    let calls = RefCell::new(Vec::new());
    let post = |action: Action, body: &[u8]| -> Res<(u16, Vec<u8>)> {
        assert!(matches!(action, Action::Send));
        let request: V = serde_json::from_slice(body).unwrap();
        assert!(request.as_object().unwrap().keys().all(|k| matches!(
            k.as_str(),
            "product" | "kind" | "title" | "body" | "code" | "accept"
        )));
        assert_eq!(request["product"], "studio");
        let mut issued = calls.borrow_mut();
        issued.push(request["code"].clone());
        if issued.len() == 1 {
            return Err("模拟收件后断线".into());
        }
        Ok((201,serde_json::to_vec(&json!({"ok":true,"product":"studio","id":"CS-1234567890abcdef","status":"received","message":"","updatedAt":now(),"body":"模拟多余字段"})).unwrap()))
    };
    let pending = lab.mock(approved.clone(), &post).unwrap();
    assert_eq!(pending["sent"], false);
    assert_eq!(pending["pending"], true);
    let receipt = lab.mock(json!({"action":"status"}), &post).unwrap();
    assert_eq!(receipt["receipts"][0]["status"], "pending");
    assert!(!receipt.to_string().contains("FB1-"));
    assert_eq!(calls.borrow().len(), 1);
    let accepted = lab.mock(approved.clone(), &post).unwrap();
    assert_eq!(accepted["sent"], true);
    assert!(!accepted.to_string().contains("模拟多余字段"));
    let again = lab.mock(approved, &post).unwrap();
    assert_eq!(again["sent"], true);
    let requested = calls.borrow();
    assert!(
        requested.len() == 2 && requested[0] == requested[1] && requested[1] == accepted["code"]
    );
    let code = string(&accepted["code"]);
    assert!(valid_code(code));
    let file = fs::read(storage::directory(&lab.ctx).join("private.bin")).unwrap();
    assert!(!file.windows(code.len()).any(|x| x == code.as_bytes()));
    assert!(
        lab.local(json!({"action":"reveal","id":accepted["id"]}))
            .unwrap()["code"]
            == code
    );
    assert!(
        lab.local(json!({"action":"forget","id":accepted["id"],"accept":false}))
            .is_err()
    );
    lab.local(json!({"action":"forget","id":accepted["id"],"accept":true}))
        .unwrap();
    assert!(
        lab.local(json!({"action":"reveal","id":accepted["id"]}))
            .is_err()
    );
}
#[test]
fn untrusted_status_fields_and_other_repository_urls_are_not_forwarded() {
    for link in [
        "https://example.invalid/",
        "https://github.com/qazplm1208-tech/codex-studio/issues/3?q=1",
        "https://github.com/other/repo/issues/3",
        "https://github.com/qazplm1208-tech/phuket-switch/issues/3",
    ] {
        let response = json!({"ok":true,"product":"studio","id":"CS-1234567890abcdef","status":"working","updatedAt":now(),"message":"已收到","issueUrl":link});
        assert!(
            request(
                &|_, _| Ok((200, serde_json::to_vec(&response).unwrap())),
                Action::Lookup,
                json!({})
            )
            .is_err()
        );
    }
    assert!(!valid_code("FB1-短码"));
    assert!(!valid_code(&format!("FB1-{}", "A".repeat(43))));
}

#[test]
fn shared_service_fixes_the_product_and_rejects_cross_product_receipts() {
    let lab = Lab::new();
    let code = generate().unwrap();
    for mut args in [
        lab.prepare("synthetic.invalid"),
        json!({"action":"lookup","code":code}),
        json!({"action":"result","code":code,"result":"open","accept":true}),
    ] {
        args["product"] = json!("switch");
        assert!(
            lab.mock(args, &|_, _| panic!("页面不能改投其他产品"))
                .is_err()
        );
    }
    for action in [Action::Send, Action::Lookup, Action::Result] {
        for product in [
            json!(null),
            json!("switch"),
            json!("Studio"),
            json!("studio"),
        ] {
            let res = request(
                &|_, req| {
                    let outbound: V = serde_json::from_slice(req).unwrap();
                    assert_eq!(outbound["product"], PRODUCT);
                    let row = json!({"ok":true,"id":"CS-1234567890abcdef","product":product,"status":"working","message":"合成进展","updatedAt":now()});
                    Ok((200, serde_json::to_vec(&row).unwrap()))
                },
                action,
                json!({}),
            );
            assert_eq!(res.is_ok(), product == PRODUCT);
        }
    }
    assert!(storage::read(&lab.ctx).unwrap().receipts.is_empty());
}

#[test]
#[ignore = "仅当提供本机独立 Worker 演练脚本后，启动内存服务并连接其自动分配的回环端口。"]
fn local_worker_roundtrip() {
    run_worker_roundtrip(false);
}

#[test]
#[ignore = "只使用指定的内存版反馈站，在独立回环端口验证工具评价的手工提交与凭码查询。"]
fn local_worker_review_roundtrip() {
    run_worker_roundtrip(true);
}

fn run_worker_roundtrip(with_reviews: bool) {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::{Ipv4Addr, SocketAddr, TcpStream},
        os::windows::process::CommandExt,
        process::{Child, Command, Stdio},
    };
    struct Local(Child);
    impl Drop for Local {
        fn drop(&mut self) {
            if let Some(mut input) = self.0.stdin.take() {
                let _ = input.write_all(b"exit\n");
            }
            for _ in 0..50 {
                if self.0.try_wait().ok().flatten().is_some() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let lab = Lab::new();
    let script = PathBuf::from(
        std::env::var_os("STUDIO_QA_FEEDBACK_WORKER").expect("请指定本次内存站点脚本。"),
    );
    assert!(
        script.is_absolute()
            && (script.ends_with("original-ui/sites/feedback/tests/preview.mjs")
                || script.ends_with("original-ui/shared-feedback-v2/tests/preview.mjs"))
    );
    assert!(crate::plain(&script));
    let mut cmd = Command::new("node.exe");
    cmd.args(["--no-warnings"])
        .arg(script)
        .arg("--controlled")
        .env_clear()
        .creation_flags(crate::CREATE_NO_WINDOW)
        .current_dir(&lab.ctx.root);
    for key in ["SystemRoot", "WINDIR", "ComSpec", "SystemDrive"] {
        if let Some(v) = std::env::var_os(key) {
            cmd.env(key, v);
        }
    }
    let mut local = Local(
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let mut initial = String::new();
    BufReader::new(local.0.stdout.take().unwrap())
        .read_line(&mut initial)
        .unwrap();
    let port = initial
        .trim()
        .strip_prefix("本机匿名：http://127.0.0.1:")
        .unwrap()
        .trim_end_matches('/')
        .parse::<u16>()
        .unwrap();
    assert!(port > 1024);
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let post = |action: Action, bytes: &[u8]| -> Res<(u16, Vec<u8>)> {
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let query = format!(
            "POST {} HTTP/1.0\r\nHost: {addr}\r\nConnection: close\r\nX-Studio-Action: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            action.path(),
            bytes.len()
        );
        stream.write_all(query.as_bytes()).unwrap();
        stream.write_all(bytes).unwrap();
        let mut raw = Vec::new();
        stream.take(16384).read_to_end(&mut raw).unwrap();
        let pivot = raw.windows(4).position(|v| v == b"\r\n\r\n").unwrap();
        let status = std::str::from_utf8(&raw[..pivot])
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<u16>()
            .unwrap();
        Ok((status, raw[pivot + 4..].to_vec()))
    };
    let letter = if with_reviews {
        let home=lab.ctx.live();
        fs::create_dir_all(&home).unwrap();
        lab.local(json!({"action":"reviewToggle","enabled":true})).unwrap();
        lab.local(json!({"action":"save","body":"不要加入工具稿的合成普通反馈"})).unwrap();
        for name in review_store::TOOLS {
            let t=review_store::record_if(&home,name,false,false,||true).unwrap();
            assert!(review_store::rate_if(&home,t,2,"incomplete","more_context",||true));
        }
        let mut draft=lab.local(json!({"action":"reviewDraft"})).unwrap();
        assert!(!draft.to_string().contains("合成普通反馈"));
        draft["action"]=json!("preview");
        let preview=lab.mock(draft.clone(),&post).unwrap();
        assert_eq!(preview["blocked"],false);
        assert_eq!(preview["body"],draft["body"]);
        assert!(storage::read(&lab.ctx).unwrap().receipts.is_empty());
        draft["action"]=json!("send");
        draft["digest"]=preview["digest"].clone();
        assert!(lab.mock(draft.clone(),&post).is_err());
        draft["accept"]=json!(true);
        draft
    } else {
        lab.prepare("synthetic.invalid")
    };
    let result = lab.mock(letter, &post).unwrap();
    assert_eq!(result["sent"], true);
    assert_eq!(result["product"], PRODUCT);
    let code = string(&result["code"]);
    assert!(valid_code(code));
    let query = lab
        .mock(json!({"action":"lookup","code":code}), &post)
        .unwrap();
    assert_eq!(query["status"], "received");
    assert_eq!(query["product"], PRODUCT);
    assert!(query.get("body").is_none() && query.get("code").is_none());
    for outcome in ["resolved", "open"] {
        let row = lab
            .mock(
                json!({"action":"result","code":code,"result":outcome,"accept":true}),
                &post,
            )
            .unwrap();
        assert_eq!(row["status"], outcome);
        assert_eq!(row["product"], PRODUCT);
    }
    assert!(
        lab.mock(json!({"action":"lookup","code":generate().unwrap()}), &post)
            .is_err()
    );
}
