//! 原生窗口与真实业务层之间的契约。使用临时目录和断开的引擎，不能启动真实程序。
use super::*;
use crate::app::Request;

fn setup(root: &Path) -> Host {
    let mut core = crate::tests::mock(eframe::egui::Context::default(), root);
    core.timeline.native = true;
    let (native_tx, native_rx) = mpsc::channel();
    let install = App {
        root: root.into(),
        home: root.join("home"),
        local: root.join("local"),
        store: root.join("local/store"),
        sqlite: root.join("home"),
    };
    Host {
        core,
        install,
        startup: Instant::now(),
        config: settings::PREFS["defaults"].clone(),
        page: String::new(),
        dynamic: V::Null,
        generation: 0,
        confirm: None,
        pending_setting: false,
        native_tx,
        native_rx,
        dirty: true,
        seen_ready: false,
        next_report: Instant::now(),
        search: None,
        theme_changed: true,
        stats_filter: "today".into(),
        cpu_chart: false,
        stats_view: "overview".into(),
    }
}

#[test]
fn cloud_controls_require_the_current_openai_provider() {
    let temp = tempfile::tempdir().unwrap();
    let mut host = setup(temp.path());
    let mut d = Data::default();
    host.sync(&mut d);
    assert!(d.cloud && d.quota == Some(64.5));
    assert!(d.efforts.iter().any(|c| c.id == "persistent"));
    assert!(d.speeds.iter().any(|c| c.id == "priority"));
    host.action(Action::Speed("priority".into()), &mut d);
    assert_eq!(host.core.options.speed, "priority");
    host.action(Action::Speed("虚构速度".into()), &mut d);
    assert_eq!(host.core.options.speed, "priority");
    host.core.profile.cloud = false;
    host.sync(&mut d);
    assert!(!d.cloud && d.quota.is_none());
    host.action(Action::Dot, &mut d);
    assert!(host.core.pending.is_empty());
    assert!(host.core.toast.as_ref().unwrap().0.contains("不支持"));
}

#[test]
fn user_must_approve_local_privilege_and_swarm_edits_are_visible() {
    let temp = tempfile::tempdir().unwrap();
    let mut host = setup(temp.path());
    let mut data = Data::default();
    host.action(Action::Access("danger-full-access".into()), &mut data);
    host.sync(&mut data);
    let id = data.prompt.as_ref().unwrap().id.clone();
    assert_ne!(host.core.options.access, "danger-full-access");
    host.answer_ui("stale", true, vec![], &mut data);
    assert_ne!(host.core.options.access, "danger-full-access");
    host.answer_ui(&id, false, vec![], &mut data);
    assert_ne!(host.core.options.access, "danger-full-access");
    host.action(Action::Access("danger-full-access".into()), &mut data);
    let token = host.confirm.as_ref().unwrap().id.clone();
    host.answer_ui(&token, true, vec![], &mut data);
    assert_eq!(host.core.options.access, "danger-full-access");
    host.core.draft.text = "执行合成测试".into();
    host.command("swarm-set", &mut data);
    let token = host.confirm.as_ref().unwrap().id.clone();
    host.answer_ui(
        &token,
        true,
        vec![
            ("count".into(), "12".into()),
            ("nested".into(), "yes".into()),
        ],
        &mut data,
    );
    assert_eq!(
        host.core.draft.text,
        "[蜂群 并发=12 嵌套=允许]\n执行合成测试"
    );
    assert!(host.core.pending.is_empty() && host.core.inflight.is_none());
    host.command("swarm-set", &mut data);
    let token = host.confirm.as_ref().unwrap().id.clone();
    host.answer_ui(
        &token,
        true,
        vec![
            ("count".into(), "10".into()),
            ("nested".into(), "no".into()),
        ],
        &mut data,
    );
    assert_eq!(
        host.core.draft.text,
        "[蜂群 并发=10 嵌套=禁止]\n执行合成测试"
    );
}

#[test]
fn bounded_forms_and_matching_prompt() {
    let temp = tempfile::tempdir().unwrap();
    let mut host = setup(temp.path());
    let mut data = Data::default();
    let params = json!({"mode":"form","requestedSchema":{"type":"object","properties":{
        "choice":{"type":"string","enum":["好","否"]},"n":{"type":"integer","minimum":4,"maximum":5},
        "ok":{"type":"boolean"}},"required":["choice","n"]}});
    let mut values = HashMap::from([("choice".into(), "好".into()), ("n".into(), "11".into())]);
    assert!(protocol::form_answer(&params, &values).is_none());
    values.insert("n".into(), "5".into());
    assert_eq!(
        protocol::form_answer(&params, &values).unwrap(),
        json!({"choice":"好","n":5})
    );
    assert!(protocol::form_answer(&json!({"mode":"url"}), &values).is_none());
    host.core.approvals.push_back(Request {
        msg: json!({"method":"mcpServer/elicitation/request","id":12,"params":params}),
        answers: HashMap::new(),
    });
    let prompt = host.server_prompt().unwrap();
    assert_eq!(prompt.questions.len(), 3);
    assert!(prompt.questions.iter().any(|q| q.id == "ok" && q.optional));
    host.answer_ui("server:10", true, vec![], &mut data);
    host.answer_ui(&prompt.id, true, vec![], &mut data);
    assert_eq!(host.core.approvals.len(), 1);
    host.answer_ui(&prompt.id, false, vec![], &mut data);
    assert!(host.core.approvals.is_empty());
}

#[test]
fn all_visible_settings_have_a_supported_action() {
    let temp = tempfile::tempdir().unwrap();
    let mut host = setup(temp.path());
    let layout = items_count(&settings::PREFS["layout"]);
    assert_eq!(layout, 7);
    let mut fields = 0;
    for n in 0..layout {
        host.go(&format!("group:{n}"));
        let sheet = host.sheet().unwrap();
        assert!(!sheet.title.is_empty());
        for row in sheet.rows {
            if !row.buttons.is_empty() {
                assert!(row.buttons.iter().all(|b| {
                    ["toggle:", "set:", "number:"]
                        .iter()
                        .any(|k| b.command.starts_with(k))
                }));
                fields += 1;
            }
        }
    }
    assert_eq!(fields, 43);
    for page in [
        "performance",
        "swarm",
        "voice",
        "plugins",
        "skills",
        "settings",
        "git",
        "quota",
        "computer",
        "updates",
        "usage",
        "snapshots",
        "archived",
    ] {
        host.go(page);
        let body = host.sheet().unwrap();
        assert!(!body.rows.is_empty() && !body.title.is_empty())
    }
}
fn items_count(value: &V) -> usize {
    value.as_array().map_or(0, Vec::len)
}

#[test]
fn wire_numbers_do_not_create_a_prompt_or_send_a_draft() {
    let temp = tempfile::tempdir().unwrap();
    let mut host = setup(temp.path());
    let mut data = Data::default();
    host.core.selected.id = "thread_1".to_owned();
    host.core.timeline.pulse(
        json!({"thread":"thread_1","requested":12,"version":1,"nested":true,"text":"假命令"}),
    );
    host.action(Action::Swarm, &mut data);
    host.sync(&mut data);
    assert!(
        data.sheet
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .any(|v| v.detail.contains("申请并发 12"))
    );
    assert!(data.prompt.is_none() && host.core.inflight.is_none() && data.draft.is_empty());
    host.action(Action::Close, &mut data);
    assert!(data.quit);
}
