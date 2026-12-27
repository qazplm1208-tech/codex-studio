//! 只检验窗口行为，不连接网络、读取用户目录或发送真实操作。
use super::{
    api::{Choice, Data, Message, Prompt, Question},
    paint::Canvas,
    state::*,
};

#[test]
fn geometry_144dpi() {
    let mut state = State::new(false, true);
    state.data.effort = "light".into();
    let l = Layout::make(1200., 1160. / 1.5, 1.5, &state);
    assert_eq!(l.rail * 1.5, 390.);
    assert_eq!(l.body.y * 1.5, 54.);
    assert!((l.input.x * 1.5 - 544.).abs() < 1.);
    assert_eq!(l.input.w * 1.5, 1104.);
    assert_eq!(l.input.h * 1.5, 147.);
    assert!((l.input.bottom() * 1.5 - 1137.).abs() < 1.);
    assert!((l.send.cx() * 1.5 - 1615.).abs() < 1.);
    assert_eq!(l.mic.w, 0.);
}
#[test]
fn narrow_window_preserves_reachable_controls() {
    for width in [320., 420., 540., 730., 900., 1200., 1800.] {
        for cloud in [true, false] {
            let mut s = State::new(false, false);
            s.data.cloud = cloud;
            s.data.draft = "普通文字\n".repeat(100);
            let l = Layout::make(width, 512., 1., &s);
            assert!(l.input.x >= 0. && l.input.right() <= width);
            assert!(l.send.right() < l.input.right());
            assert!(l.model.right() <= l.send.x);
            assert!(l.rail <= width - 40.);
            assert!(l.effort.right() <= width - 4.);
            assert!(l.editor.bottom() < l.send.y);
            if cloud {
                assert!(l.mic.w > 15.)
            }
        }
    }
}
#[test]
fn slider_value_follows_actual_capabilities() {
    let mut s = State::new(true, false);
    s.data.efforts = ["low", "medium", "high", "max", "persistent"]
        .into_iter()
        .map(|a| Choice::new(a, a))
        .collect();
    let n = visible_choices(&s.data).count();
    assert_eq!(n, 4);
    let l = Layout::make(1080., 700., 1.5, &s);
    assert_eq!(l.slider_index(-100., n), Some(0));
    assert_eq!(l.slider_index(20000., n), Some(n - 1));
    assert_eq!(l.slider_index(20000., 0), None);
    for k in 0..n {
        assert_eq!(l.slider_index(l.slider_x(k, n), n), Some(k))
    }
    s.data.effort = "persistent".into();
    assert!(s.forever());
}
#[test]
fn options_do_not_carry_across_questions() {
    let mut s = State::new(false, false);
    s.data.prompt = Some(Prompt {
        id: "one".into(),
        questions: vec![
            Question {
                id: "a".into(),
                ..Default::default()
            },
            Question {
                id: "optional".into(),
                optional: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    assert!(s.sync());
    assert!(!s.complete());
    s.answers.insert("a".into(), "  ".into());
    assert!(!s.complete());
    s.answers.insert("a".into(), "ok".into());
    assert!(s.complete());
    s.data.messages.push(Message {
        text: "后台新增信息".into(),
        ..Default::default()
    });
    s.sync();
    assert!(s.complete());
    s.data.prompt.as_mut().unwrap().id = "two".into();
    s.sync();
    assert!(s.answers.is_empty());
    assert!(!s.complete());
}
#[test]
fn actual_custom_access_warning() {
    let mut s = State::new(false, false);
    s.data
        .permissions
        .push(Choice::new("", "自定义 · 完全访问"));
    assert!(s.full());
    s.data.access = "workspace-write".into();
    assert!(!s.full());
    s.data.access = "danger-full-access".into();
    assert!(s.full());
}
#[test]
fn pending_does_not_replace_anchor() {
    let mut s = State::new(true, false);
    s.data.active_id = "test".into();
    assert!(s.sync());
    s.history.at_end = false;
    s.history.anchor = Some(("msg-id".into(), -30.));
    s.data.busy = true;
    s.data.messages.push(Message {
        text: "追加的消息".to_owned(),
        ..Default::default()
    });
    s.sync();
    assert_eq!(s.history.anchor, Some(("msg-id".into(), -30.)));
    s.data.scroll_end = true;
    s.sync();
    assert!(s.history.at_end);
    assert!(s.history.anchor.is_none());
}
#[test]
fn utf16_selects_real_text() {
    let c = Canvas::new().unwrap();
    let s = "混合 Rust 与表情 🙂";
    let p = c.text_block(s, 286., 14., 22., 400, false, &[]).unwrap();
    let runs = [Run {
        para: p,
        origin: (0., 0.),
        message: 0,
    }];
    let end = s.encode_utf16().count() as u32;
    let sel = Selection {
        start: (0, end),
        end: (0, 0),
        source: s.into(),
    };
    assert_eq!(sel.plain(&runs), s);
    assert!(!runs[0].para.boxes(3, 4).is_empty());
    let result = c.wrap(&"测试可读性与长行恢复。".repeat(1350), 255., 13.);
    assert!(result.len() > 50);
    assert_eq!(result.concat(), "测试可读性与长行恢复。".repeat(1350));
}
#[test]
fn model_identity_is_preserved() {
    let mut s = State::new(false, false);
    s.data = Data {
        models: vec![Choice::new("gpt-6.3-astra", "GPT-6.3-Astra")],
        model: "gpt-6.3-astra".into(),
        ..Default::default()
    };
    assert_eq!(s.model_name(), "6.3 Astra");
    s.data.cloud = true;
    assert_eq!(s.model_name(), "GPT-6.3 Astra");
    assert_eq!(s.data.model, "gpt-6.3-astra")
}
