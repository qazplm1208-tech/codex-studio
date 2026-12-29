use super::*;
#[test]
fn sidebar_cannot_forward_a_generic_command() {
    for bad in [
        r#"{"id":0,"name":"studio_view","args":{}}"#,
        r#"{"id":2,"name":"Runtime.evaluate","args":{}}"#,
        r#"{"name":"studio_view","id":4,"args":{"view":"settings"},"extra":true}"#,
        r#"{"name":"studio_view","id":3,"args":false}"#,
        r#"{"id":0,"name":"mounted","args":{"value":"text"}}"#,
        r#"{"id":0,"name":"visibility","args":{"hidden":false,"text":"extra"}}"#,
        r#"{"id":0,"name":"suspended","args":{"other":true}}"#,
        r#"{"id":0,"name":"appearance_ready","args":{"active":1}}"#,
        r#"{"id":0,"name":"appearance_ready","args":{"active":true,"uri":"x"}}"#,
        r#"{"id":1,"name":"studio_background","args":{}}"#,
        r#"{"id":1,"name":"studio_settings_read","args":{}}"#,
    ] {
        assert!(decode(bad).is_none(), "{bad}")
    }
    assert!(decode(r#"{"id":0,"name":"mounted","args":{}}"#).is_some());
    assert!(decode(r#"{"id":0,"name":"suspended","args":{}}"#).is_some());
    assert!(decode(r#"{"id":0,"name":"appearance_ready","args":{"active":true}}"#).is_some());
    assert!(decode(r#"{"id":0,"name":"visibility","args":{"hidden":true}}"#).is_some());
    assert!(decode(r#"{"id":3,"name":"studio_view","args":{"view":"performance"}}"#).is_some());
    assert!(decode(&" ".repeat(MAX_REQUEST + 1)).is_none())
}
#[test]
fn skips_oversize_frame_and_recovers() {
    let mut bytes = vec![b' '; MAX_FRAME + 1];
    bytes.extend_from_slice(b"\0bad\0{\"id\":24}\0");
    let (tx, rx) = mpsc::sync_channel(3);
    receive(BufReader::with_capacity(2048, &bytes[..]), &tx);
    assert!(matches!(rx.try_recv().unwrap(),Signal::Packet(v)if v["id"]==24));
    assert!(rx.try_recv().is_err());
}
#[test]
fn only_compiled_assets_in_isolated_world() {
    let js = script("__one", "__two", true, true, true);
    assert!(js.contains(r#""entryGuidance":true"#));
    assert!(js.contains("attachShadow({mode:'closed'})"));
    assert!(js.contains("isTrusted") && js.contains("data-codex-studio-entry"));
    for text in [
        "__STUDIO_PAYLOAD__",
        "__STUDIO_VERSION__",
        "__STUDIO_APPEARANCE__",
        "__STUDIO_FEEDBACK__",
        "http://127.0.0.1",
        "postMessage(",
        "document.cookie",
        "localStorage",
        "sessionStorage",
        "fetch(",
        "XMLHttpRequest",
        "window.open(",
        "window.electron",
        "eval(",
        "new Function(",
    ] {
        assert!(!js.contains(text), "不应包含 {text}")
    }
}
#[test]
fn dot_and_skydive_never_receive_the_glass_sheet() {
    let mut cmd = Command::new("ChatGPT.exe");
    assert_eq!(appearance_supported(&cmd), cfg!(feature = "storage"));
    cmd.arg("--open-skydive");
    assert!(!appearance_supported(&cmd));
    let mut dot = Command::new("ChatGPT.exe");
    dot.args(["--single-argument", "codex://dots"]);
    assert!(!appearance_supported(&dot));
    let source = script("__one", "__two", false, false, true);
    assert!(source.contains(r#""entryGuidance":false"#));
    assert!(!source.contains("--studio-art-side:"));
}

#[test]
fn appearance_accepts_only_fixed_local_actions() {
    for action in ["state", "choose", "enable", "disable", "clear"] {
        let v = json!({"id":1,"name":"studio_appearance","args":{"action":action}});
        assert_eq!(decode(&v.to_string()).is_some(), cfg!(feature = "storage"));
    }
    for args in [
        json!({"action":"choose","path":"fake.png"}),
        json!({"action":"state","extra":true}),
        json!({"action":"clear","id":"other"}),
        json!({"action":"set"}),
        json!({}),
    ] {
        let v = json!({"id":1,"name":"studio_appearance","args":args});
        assert!(decode(&v.to_string()).is_none());
    }
    assert_eq!(MAX_RESULT, 640 * 1024);
    assert_eq!(MAX_REQUEST, 32 * 1024);
}
#[test]
fn glass_accepts_exactly_two_bounded_integers() {
    let scope = |args: V| {
        let v = json!({"id":4,"name":"studio_glass","args":args});
        decode(&v.to_string()).map(|r| r.scope())
    };
    for (transparency, blur) in [(0, 0), (42, 13), (75, 6), (100, 36)] {
        assert_eq!(
            scope(json!({"transparency":transparency,"blur":blur})),
            cfg!(feature = "storage").then_some(Scope::GlassEdit)
        );
    }
    for args in [
        json!({"transparency":101,"blur":0}),
        json!({"transparency":100,"blur":37}),
        json!({"transparency":42.1,"blur":0}),
        json!({"transparency":-1,"blur":3}),
        json!({"transparency":42,"blur":"6"}),
        json!({"transparency":true,"blur":3}),
        json!({"transparency":42,"blur":6,"path":"other"}),
        json!({"blur":0}),
    ] {
        assert_eq!(scope(args), None)
    }
    for id in ["V02", "V03", "F04"] {
        let message = json!({"id":5,"name":"studio_revision","args":{"id":id,"enabled":false}});
        assert_eq!(
            decode(&message.to_string()).unwrap().scope(),
            Scope::GlassEdit
        )
    }
}
#[test]
fn feedback_is_limited_to_the_named_private_operations() {
    let valid = |args: V| {
        let packet = json!({"id":4,"name":"studio_feedback","args":args});
        decode(&packet.to_string()).is_some()
    };
    for sample in [
        json!({"action":"status"}),
        json!({"action":"reviews"}),
        json!({"action":"reviewDraft"}),
        json!({"action":"reviewToggle","enabled":true}),
        json!({"action":"clearReviews","accept":true}),
        json!({"action":"preview","kind":"feature","body":"本机合成反馈"}),
        json!({"action":"diagnostics","items":["version","performance","usage"]}),
        json!({"action":"export","body":"合成","digest":"演练","accept":true}),
    ] {
        assert_eq!(valid(sample), cfg!(feature = "storage"));
    }
    for sample in [
        json!({"action":"send","body":"合成","digest":"演练"}),
        json!({"action":"reviews","path":"随意"}),
        json!({"action":"reviewToggle","enabled":"true"}),
        json!({"action":"reviewDraft","send":true}),
        json!({"action":"clearReviews","accept":false}),
        json!({"action":"clearReviews","accept":true,"all":true}),
        json!({"action":"rate","tool":"studio_read","score":1}),
        json!({"action":"export","body":"合成","digest":"演练","accept":true,"path":"untrusted"}),
        json!({"action":"preview","body":"合成","url":"untrusted"}),
        json!({"action":"diagnostics","items":["chat"]}),
        json!({"action":"result","code":"合成","result":"open","accept":false}),
        json!({"action":"status","header":"untrusted"}),
        json!({"action":"publish"}),
    ] {
        assert!(!valid(sample))
    }
}

#[test]
fn reopen_carries_no_input_and_cannot_trigger_actions() {
    for view in ["home", "cache", "performance", "settings"] {
        let args = json!({"view":view, "reopen":true, "state":{
            "thread":"合成编号", "text":"合成正文", "code":"合成凭码", "reuse":true,
            "accept":true, "page":23, "period":"custom"
        }});
        assert_eq!(
            reopened_view(&args, true).unwrap(),
            json!({"view":view,"state":{"reuse":false}})
        );
        assert_eq!(
            reopened_view(&args, false).unwrap(),
            json!({"view":"home","state":{"reuse":false}})
        );
    }
    for view in [
        "resume", "feedback", "routes", "swarm", "computer", "updates", "preview", "",
    ] {
        for current in [true, false] {
            assert!(reopened_view(&json!({"view":view, "reopen":true}), current).is_err());
        }
    }
}
