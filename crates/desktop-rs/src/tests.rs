//! 不打开真实桌面和登录窗口。默认仅生成内存中的 UI 元素与合成请求。
use super::*;
use crate::app::{self, Allowance, Draft, Message, Modal, Model, Project, Studio, Target, Topic};
use crate::protocol::{self, Paths};
use eframe::egui;
use serde_json::{Value as V, json};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[test]
fn access_profiles_are_verified() {
    assert!(protocol::privileged(
        &json!({"sandbox_mode":"danger-full-access"})
    ));
    assert!(protocol::privileged(
        &json!({"default_permissions":":danger-full-access"})
    ));
    assert!(!protocol::privileged(
        &json!({"sandbox_mode":"danger-full-access","default_permissions":":workspace"})
    ));
    for (name, scope, approval, reviewer) in [
        ("workspace-write", "workspaceWrite", "on-request", "user"),
        ("auto-review", "workspaceWrite", "on-request", "auto_review"),
        ("danger-full-access", "dangerFullAccess", "never", "user"),
        ("read-only", "readOnly", "on-request", "user"),
    ] {
        let p = protocol::policy(name, &V::Null).unwrap();
        assert_eq!(p["approvalPolicy"], approval);
        assert_eq!(p["approvalsReviewer"], reviewer);
        let complete = json!({"sandbox":{"type":scope},"approvalPolicy":approval,"approvalsReviewer":reviewer});
        assert!(protocol::verify_policy(&complete, &p).is_ok());
        let wrong = json!({"sandbox":{"type":"wide"},"approvalPolicy":approval,"approvalsReviewer":reviewer});
        assert!(protocol::verify_policy(&wrong, &p).is_err());
    }
    let defaults = protocol::policy("", &V::Null).unwrap();
    assert_eq!(
        defaults,
        json!({"approvalPolicy":"on-request","approvalsReviewer":"user","permissions":":workspace"})
    );
    assert!(
        protocol::verify_policy(
            &json!({"activePermissionProfile":{"id":":workspace"},"approvalPolicy":"on-request"}),
            &defaults
        )
        .is_err()
    );
    let custom = protocol::policy(
        "",
        &json!({"default_permissions":"项目限定","sandbox_mode":"danger-full-access"}),
    )
    .unwrap();
    assert_eq!(custom["permissions"], "项目限定");
    assert!(custom["sandbox"].is_null());
    assert!(protocol::policy("any", &V::Null).is_err());
}
#[test]
fn manual_decisions_are_scoped() {
    let permission = json!({"method":"item/permissions/requestApproval","params":{"permissions":{"network":{"enabled":true}}}});
    let mut answers = HashMap::new();
    assert_eq!(
        protocol::decide(&permission, false, &mut answers)["permissions"],
        json!({})
    );
    let yes = protocol::decide(&permission, true, &mut answers);
    assert_eq!(yes["scope"], "turn");
    let ask = json!({"method":"item/tool/requestUserInput","params":{"questions":[{"id":"q"}]}});
    answers.insert("q".into(), "提交".into());
    assert_eq!(
        protocol::decide(&ask, true, &mut answers)["answers"]["q"]["answers"][0],
        "提交"
    );
    assert!(answers.is_empty());
    assert_eq!(
        protocol::decide(
            &json!({"method":"mcpServer/elicitation/request"}),
            true,
            &mut answers
        )["action"],
        "decline"
    );
}
#[test]
fn modes_attachments_and_cloud() {
    let account = json!({"type":"chatgpt"});
    let active =
        json!({"defaultProviderId":"openai","data":[{"id":"openai","settings":{"type":"openai"}}]});
    assert!(protocol::cloud(&account, &json!({}), &active));
    for config in [
        json!({"model_provider":"gateway"}),
        json!({"openai_base_url":"https://example.invalid/"}),
    ] {
        assert!(!protocol::cloud(&account, &config, &active));
    }
    assert!(!protocol::cloud(
        &json!({"type":"apiKey"}),
        &json!({}),
        &active
    ));
    let model=Model::from(&json!({"model":"model-test","supportedReasoningEfforts":[{"reasoningEffort":"high"},{"reasoningEffort":"persistent"}],"additionalSpeedTiers":["fast","ultrafast"]})).unwrap();
    assert_eq!(model.speeds, ["default", "priority", "ultrafast"]);
    let root = tempfile::tempdir().unwrap();
    let mut data = Draft {
        text: "只核对类型".into(),
        files: vec![],
    };
    for f in ["img.png", "a.wav", "demo.md"] {
        let path = root.path().join(f);
        fs::write(&path, f).unwrap();
        data.files.push(path);
    }
    let values = app::input(&data).unwrap();
    assert_eq!(values[0]["type"], "localImage");
    assert_eq!(values[1]["type"], "localAudio");
    assert_eq!(values[2]["type"], "mention");
    assert_eq!(values[3]["type"], "text");
    assert!(app::input(&Draft::default()).is_err());
}
pub(crate) fn mock(ctx: egui::Context, root: &Path) -> Studio {
    let paths = Paths {
        root: root.to_owned(),
        home: root.join("home"),
        sqlite: root.join("home"),
        app: root.join("desktop/resources/app"),
        documents: root.join("docs"),
        context: root.join("local/live-compact"),
        store: root.join("local"),
    };
    let mut gui = Studio::create(ctx, paths, None, protocol::Client::offline);
    gui.online = true;
    gui.error.clear();
    gui.projects = vec![Project {
        id: "project".into(),
        name: "桌面与工作区".into(),
        roots: vec![root.to_string_lossy().into_owned()],
    }];
    gui.rows = (0..9)
        .map(|i| Topic {
            target: Target {
                id: format!("thread_{i}"),
                cwd: if i < 3 {
                    root.to_string_lossy().into_owned()
                } else {
                    String::new()
                },
                project: if i < 3 { "project".into() } else { "".into() },
            },
            title: [
                "本地用量与缓存核对",
                "检查应用更新",
                "调试项目布局",
                "验证听写快捷键",
                "整理上周任务",
                "检查连接状态",
                "查看改动文件",
                "清理测试记录",
                "编译新版本",
            ][i]
                .into(),
            recency: chrono::Local::now().timestamp() - i as i64 * 3470,
            ..Default::default()
        })
        .collect();
    gui.models = ["GPT-6.3 Astra", "GPT-6.2 Sol", "GPT-6 Luna"]
        .iter()
        .map(|name| Model {
            slug: name.to_lowercase().replace(" ", "-"),
            label: name.to_string(),
            efforts: [
                "low",
                "medium",
                "high",
                "xhigh",
                "max",
                "ultra",
                "persistent",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            default: "high".into(),
            speeds: vec!["default".into(), "priority".into()],
            default_speed: "default".into(),
        })
        .collect();
    gui.options.model = "gpt-6.3-astra".into();
    gui.options.effort = "max".into();
    gui.profile.name = "本机演示".into();
    gui.profile.cloud = true;
    gui.profile.provider = "openai".into();
    gui.profile.quota = vec![Allowance {
        remain: 64.5,
        minutes: 10080,
        reset: 0,
    }];
    gui
}
pub(crate) fn messages(gui: &mut Studio) {
    gui.selected = gui.rows[0].target.clone();
    gui.messages=vec![
        Message{id:"1".into(),kind:"userMessage".into(),text:"请检查今天的缓存情况，并把压缩请求单列。".into(),..Default::default()},
        Message{id:"2".into(),kind:"commandExecution".into(),title:"已运行命令".into(),text:"本机合成数据".into(),..Default::default()},
        Message{id:"3".into(),kind:"agentMessage".into(),text:"### 缓存检查\n\n**压缩请求的旧前缀已复用。** 这些是用于演示排版的合成样本。\n\n|请求类型|次数|命中率|\n|---|---|---|\n|普通|64|99.1%|\n|压缩|1|99.9%|\n\n- 首次输入可能需要重新处理。\n- 可在原版窗口打开缓存诊断。\n\n~~~rust\nlet total = input - cached;\n~~~".into(),..Default::default()},
    ];
    gui.token_usage = "43% 上下文".into();
}
pub(crate) fn layout(ctx: &egui::Context, gui: &mut Studio, size: [f32; 2]) -> egui::FullOutput {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size.into())),
        focused: true,
        ..Default::default()
    };
    ctx.run(input, |ctx| gui.draw(ctx))
}
#[test]
fn layouts_build_in_memory_only() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    fonts(&ctx);
    view::styles(&ctx);
    let mut gui = mock(ctx.clone(), dir.path());
    messages(&mut gui);
    for mode in ["dark", "light"] {
        gui.preferences.theme = mode.into();
        gui.apply_theme();
        for size in [[820., 565.], [1350., 886.]] {
            for modal in [
                Modal::Closed,
                Modal::Access,
                Modal::Model,
                Modal::Quota,
                Modal::Settings,
                Modal::FullAccess,
                Modal::Plugins(true),
            ] {
                gui.modal = modal;
                let out = layout(&ctx, &mut gui, size);
                assert!(!out.shapes.is_empty());
            }
        }
    }
}

#[test]
#[ignore = "需要临时试装服务及本地回环，仅合成会话。"]
fn isolated_end_to_end() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::{Duration, Instant};
    let location = std::env::var_os("LC_RUN_ROOT").expect("请指定独立试装根目录。");
    let package = Path::new(&location).canonicalize().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let home = base.join("home");
    let project = base.join("demo");
    let store = base.join("local/CodexPinned-0.177.4");
    let context = store.join("live-compact");
    for p in [&home, &project, &context] {
        fs::create_dir_all(p).unwrap();
    }
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    server.set_nonblocking(true).unwrap();
    let config = format!(
        r#"model_provider="local"
model="gpt-6.3-astra"
check_for_update_on_startup=false
sandbox_mode="read-only"
approval_policy="on-request"
[model_providers.local]
name="本机隔离验证"
base_url="http://{address}/v1"
wire_api="responses"
supports_websockets=false
request_max_retries=0
stream_max_retries=0
[features]
plugins=false
[analytics]
enabled=false
[feedback]
enabled=false
"#
    );
    fs::write(home.join("config.toml"), config.as_bytes()).unwrap();
    let marks = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let count = marks.clone();
    let closed = stop.clone();
    let host = std::thread::spawn(move || {
        let limit = Instant::now() + Duration::from_secs(100);
        while !closed.load(Ordering::Relaxed) && Instant::now() < limit {
            let Ok((mut p, _)) = server.accept() else {
                std::thread::sleep(Duration::from_millis(8));
                continue;
            };
            p.set_read_timeout(Some(Duration::from_secs(6))).unwrap();
            let mut reader = BufReader::new(p.try_clone().unwrap());
            let mut headers = Vec::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                headers.push(line.to_lowercase());
            }
            if !headers.first().is_some_and(|s| s.contains("/responses ")) {
                let _ = p.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                continue;
            }
            let len = headers
                .iter()
                .find_map(|s| {
                    s.strip_prefix("content-length:")
                        .and_then(|n| n.trim().parse::<usize>().ok())
                })
                .unwrap();
            assert!(len <= 12 * 1024 * 1024);
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            let n = count.fetch_add(1, Ordering::Relaxed) + 1;
            assert!(n <= 3);
            let result = format!("本地回环消息 {n}");
            let response = json!({"id":format!("resp_qa_{n}"),"model":"gpt-6.3-astra","object":"response","created_at":chrono::Local::now().timestamp(),"status":"in_progress","output":[]});
            let item = json!({"type":"message","id":format!("assistant_{n}"),"role":"assistant","phase":"final_answer","status":"completed",
                "content":[{"type":"output_text","text":result,"annotations":[]}]});
            let mut complete = response.clone();
            complete["status"] = json!("completed");
            complete["output"] = json!([item]);
            complete["usage"] = json!({"input_tokens":24000,"input_tokens_details":{"cached_tokens":22700},"output_tokens":60,"total_tokens":24060});
            let stream=[json!({"type":"response.created","response":response}),
               json!({"type":"response.output_item.added","output_index":0,"item":{"type":"message","role":"assistant","id":item["id"],"status":"in_progress","content":[]}}),
               json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"item_id":item["id"],"delta":result}),
               json!({"type":"response.output_item.done","output_index":0,"item":item}),
               json!({"type":"response.completed","response":complete})].into_iter().map(|v|format!("event: {}\ndata: {v}\n\n",v["type"].as_str().unwrap())).collect::<String>();
            let _ = write!(
                p,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                stream.len(),
                stream
            );
        }
    });
    let paths = Paths {
        app: package.join("desktop/resources/app"),
        root: package,
        home: home.clone(),
        sqlite: home.clone(),
        store,
        documents: project.clone(),
        context,
    };
    let ctx = egui::Context::default();
    fonts(&ctx);
    view::styles(&ctx);
    let mut gui = Studio::new(ctx.clone(), paths, None);
    fn wait(gui: &mut Studio, f: impl Fn(&Studio) -> bool, name: &str) {
        let stop = Instant::now() + Duration::from_secs(25);
        while !f(gui) && Instant::now() < stop {
            gui.pump();
            if !gui.error.is_empty() && !f(gui) {
                panic!("{name}：{}", gui.error);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            f(gui),
            "{name}等待超时，当前在线={}，待处理={}，原生服务提示={:?}",
            gui.online,
            gui.pending.len(),
            gui.toast.as_ref().map(|x| &x.0)
        );
    }
    wait(
        &mut gui,
        |s| s.online && !s.settings.is_null() && s.pending.is_empty(),
        "初始化",
    );
    assert!(!gui.cloud());
    assert!(gui.approvals.is_empty());
    assert_eq!(marks.load(Ordering::Relaxed), 0);
    gui.select(
        Target {
            cwd: project.to_string_lossy().to_string(),
            ..Default::default()
        },
        true,
    );
    gui.options.access.clear();
    gui.options.model = "gpt-6.3-astra".into();
    gui.options.effort = "".into();
    gui.options.speed = "default".into();
    gui.draft.text = "第一条离线测试".into();
    gui.submit();
    wait(
        &mut gui,
        |s| {
            !s.selected.id.is_empty()
                && !s.working()
                && s.inflight.is_none()
                && s.messages.iter().any(|m| m.text == "本地回环消息 1")
        },
        "首轮",
    );
    let id = gui.selected.id.clone();
    let _ = layout(&ctx, &mut gui, [960., 640.]);
    let reply = crate::jobs::archive(&gui.paths, &id, &json!({"action":"help"})).unwrap();
    assert_eq!(reply["success"], true);
    assert!(
        reply["archive"]
            .as_str()
            .is_some_and(|v| v.contains("nextColumn"))
    );
    gui.options.access = "read-only".into();
    gui.draft.text = "第二条离线测试".into();
    gui.submit();
    wait(
        &mut gui,
        |s| {
            !s.working()
                && s.inflight.is_none()
                && s.messages.iter().any(|m| m.text == "本地回环消息 2")
        },
        "续发",
    );
    assert!(gui.draft.text.is_empty());
    let original = gui.selected.clone();
    gui.select(Target::default(), true);
    gui.select(original, true);
    wait(
        &mut gui,
        |s| !s.loading && s.messages.iter().any(|m| m.text == "本地回环消息 1"),
        "历史重开",
    );
    assert_eq!(id, gui.selected.id);
    assert!(gui.messages.iter().any(|m| m.text == "本地回环消息 2"));
    // 同一真实会话再通过新主窗口的轻量分页路径打开。浏览和卸载都不发送新推理请求。
    gui.timeline.native = true;
    gui.timeline.mode = crate::timeline::Mode::Light;
    let target = gui.selected.clone();
    gui.select(Target::default(), true);
    let clock = Instant::now();
    gui.idle_cleanup(clock);
    gui.idle_cleanup(clock + Duration::from_secs(15));
    wait(
        &mut gui,
        |s| {
            s.pending
                .values()
                .all(|v| !matches!(v.job, app::Job::Retire(_)))
        },
        "释放空闲订阅",
    );
    assert!(!gui.loaded.contains_key(&id));
    gui.select(target, true);
    wait(
        &mut gui,
        |s| !s.loading && s.timeline.current_latency.is_some(),
        "原生历史分页",
    );
    for text in ["本地回环消息 1", "本地回环消息 2"] {
        assert_eq!(gui.messages.iter().filter(|m| m.text == text).count(), 1);
    }
    assert!(!gui.loaded.contains_key(&id));
    assert!(gui.approvals.is_empty());
    gui.engine.stop();
    wait(&mut gui, |s| !s.online, "主动关闭");
    stop.store(true, Ordering::Relaxed);
    host.join().unwrap();
    assert_eq!(marks.load(Ordering::Relaxed), 2);
    assert_eq!(
        fs::read(home.join("config.toml")).unwrap(),
        config.as_bytes()
    );
    println!(
        "Rust 主窗口与兼容窗口：服务握手、默认隐藏 dot、读取配置与指定只读权限、创建、流式响应、归档回读、续发、历史恢复、按需读取、取消空闲订阅、关闭均通过；合成请求 2 条。"
    );
}

fn events(gui: &mut Studio, events: Vec<egui::Event>) -> egui::FullOutput {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1240., 800.),
        )),
        focused: true,
        events,
        ..Default::default()
    };
    gui.ctx.clone().run(input, |ctx| gui.draw(ctx))
}
fn key(gui: &mut Studio, key: egui::Key, modifiers: egui::Modifiers) {
    for pressed in [true, false] {
        let _ = events(
            gui,
            vec![egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            }],
        );
    }
}
fn click(gui: &mut Studio, caption: &str) {
    for _ in 0..3 {
        let _ = events(gui, vec![]);
    }
    let frame = events(gui, vec![]);
    let pos = frame
        .shapes
        .iter()
        .rev()
        .find_map(|shape| {
            if let egui::Shape::Text(s) = &shape.shape
                && s.galley.job.text == caption
            {
                let p = s.pos + s.galley.size() * 0.5;
                return shape.clip_rect.contains(p).then_some(p);
            }
            None
        })
        .unwrap_or_else(|| panic!("看不到控件：{caption}"));
    let _ = events(gui, vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        let _ = events(
            gui,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
}

#[test]
fn keyboard_composition_and_mouse_confirmation() {
    use egui::{Key, Modifiers};
    let temp = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    fonts(&ctx);
    view::styles(&ctx);
    let mut gui = mock(ctx.clone(), temp.path());
    for _ in 0..3 {
        let _ = events(&mut gui, vec![]);
    }
    assert!(!gui.preferences.folded);
    assert!(gui.options.access.is_empty());
    let _ = events(&mut gui, vec![egui::Event::Text("先输入中文".into())]);
    key(&mut gui, Key::Enter, Modifiers::SHIFT);
    assert_eq!(gui.draft.text, "先输入中文\n");
    assert!(gui.inflight.is_none() && gui.error.is_empty());
    key(&mut gui, Key::B, Modifiers::CTRL);
    assert!(gui.preferences.folded);
    key(&mut gui, Key::B, Modifiers::CTRL);
    assert!(!gui.preferences.folded);
    key(&mut gui, Key::Comma, Modifiers::CTRL);
    assert!(gui.modal == Modal::Settings);
    key(&mut gui, Key::Escape, Modifiers::NONE);
    assert!(gui.modal == Modal::Closed);
    click(&mut gui, "选择文件夹");
    assert!(gui.modal == Modal::ProjectRoots);
    click(&mut gui, "桌面与工作区");
    assert!(gui.modal == Modal::Closed);
    assert_eq!(gui.selected.cwd, temp.path().to_string_lossy());
    assert_eq!(gui.selected.project, "project");
    click(&mut gui, "GPT-6.3 Astra  Max");
    assert!(gui.modal == Modal::Model);
    key(&mut gui, Key::Escape, Modifiers::NONE);
    assert!(gui.modal == Modal::Closed);
    click(&mut gui, "自定义");
    assert!(gui.modal == Modal::Access);
    click(&mut gui, "完全访问权限");
    assert!(gui.modal == Modal::FullAccess);
    assert!(gui.options.access.is_empty());
    click(&mut gui, "取消");
    assert!(gui.modal == Modal::Closed && gui.options.access.is_empty());
    click(&mut gui, "自定义");
    click(&mut gui, "完全访问权限");
    click(&mut gui, "启用完全访问");
    assert!(gui.modal == Modal::Closed && gui.options.access == "danger-full-access");
    click(&mut gui, "完全访问权限");
    click(&mut gui, "只读");
    assert!(gui.modal == Modal::Closed && gui.options.access == "read-only");
    assert!(gui.approvals.is_empty());
}

#[test]
#[ignore = "离屏布局基准，在发行模式下运行以比较屏外布局复用。"]
fn offscreen_layout_benchmark() {
    // 每轮都在计时前预热全量 Markdown，避免将重复解析时间算成布局收益。

    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    fonts(&ctx);
    view::styles(&ctx);
    let mut gui = crate::tests::mock(ctx.clone(), dir.path());
    let payload =
        " 这是离线测试用来测量长聊天渲染的合成段落。**参数**、\u{0060}文件名\u{0060} 和列表。"
            .repeat(25);
    gui.messages = (0..1500)
        .map(|n| Message {
            id: n.to_string(),
            kind: if n % 3 == 1 {
                "commandExecution".into()
            } else {
                "agentMessage".into()
            },
            title: "命令已结束".into(),
            text: format!("第 {n} 条\n\n{payload}"),
            ..Default::default()
        })
        .collect();
    let size = [1360., 885.];
    for _ in 0..5 {
        let _ = crate::tests::layout(&ctx, &mut gui, size);
    }
    let mut measurements = [Vec::new(), Vec::new(), Vec::new()];
    let mut counts = [0; 2];
    let mut documents = [0; 2];
    for n in 0..21 {
        for i in [n % 2, (n + 1) % 2] {
            if i == 0 {
                for m in &gui.messages {
                    m.height.set((0., 0.));
                    if m.kind == "agentMessage" {
                        let _ = m
                            .formatted
                            .get_or_init(|| crate::markdown::Document::parse(&m.text));
                    }
                }
            }
            let start = std::time::Instant::now();
            let shown = crate::tests::layout(&ctx, &mut gui, size);
            let elapsed = start.elapsed().as_secs_f64() * 1000.;
            if i == 1 {
                measurements[2].push(elapsed);
                // 同时记录从全量布局过渡时的释放成本，以及后续同窗口尺寸的日常刷新。
                let steady = std::time::Instant::now();
                let _ = crate::tests::layout(&ctx, &mut gui, size);
                measurements[1].push(steady.elapsed().as_secs_f64() * 1000.);
            } else {
                measurements[0].push(elapsed);
            }
            counts[i] = shown.shapes.len();
            documents[i] = gui
                .messages
                .iter()
                .filter(|m| m.formatted.get().is_some())
                .count();
        }
    }
    let p50 = measurements.map(|mut a| {
        a.sort_by(f64::total_cmp);
        a[a.len() / 2]
    });
    let result = serde_json::json!({"messages":gui.messages.len(),"payloadBytes":gui.messages.iter().map(|m|m.text.len()).sum::<usize>(),"width":size[0],"height":size[1],"rounds":21,"p50NoReuseMs":p50[0],"p50ReuseMs":p50[1],"p50TransitionMs":p50[2],"documents":documents,"shapes":counts,"ratio":p50[0]/p50[1]});
    assert!(documents[1] < documents[0] / 2, "屏外未及时释放排版副本。");
    assert!(counts[1] < counts[0] / 2, "屏外控件仍在重复生成。");
    println!("非整机、非版本对比，仅相同渲染路径是否启用屏外消息高度复用。{result}");
}
