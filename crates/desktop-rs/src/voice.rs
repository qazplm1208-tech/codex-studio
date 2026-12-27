//! 听写只在用户点按后启动。每次开始、间隔 20 秒和停止提交前都由原服务重新核对路由。
use crate::app::{Job, Studio, safe_message};
use crate::protocol::{Emitter, Event, Paths, command_word as field, local, simple_file};
use serde_json::{Value as V, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Stdio};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Voice {
    pub generation: u64,
    pub label: String,
    pub partial: String,
    pub route: Option<V>,
    pub stop: bool,
    pub ending: bool,
    channel: Option<Sender<bool>>,
    checking: Option<Instant>,
    started: Option<Instant>,
    checked: Option<Instant>,
    values: [Option<V>; 4],
}
impl Voice {
    pub fn active(&self) -> bool {
        self.started.is_some()
    }
    pub fn elapsed(&self) -> u64 {
        self.started.map_or(0, |t| t.elapsed().as_secs())
    }
    fn clear(&mut self) {
        let next = self.generation.wrapping_add(1);
        *self = Self {
            generation: next,
            ..Default::default()
        };
    }
}

fn stop_child(child: &mut Child) {
    drop(child.stdin.take());
    for _ in 0..20 {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        thread::sleep(Duration::from_millis(30));
    }
    let _ = child.kill();
    let _ = child.wait();
}
fn begin(paths: Paths, out: Emitter, token: u64, start: V) -> Result<Sender<bool>, &'static str> {
    let exe = paths.app.join("StudioVoice.exe");
    if !simple_file(&exe) {
        return Err("本机听写组件不可用。");
    }
    let (tx, rx) = mpsc::channel();
    thread::Builder::new().name("studio-voice".into()).spawn(move||{
        let notify=|message:V|out.fire(Event::Voice(token,message));
        let mut command=local(&exe);
        command.current_dir(&paths.app).env("CODEX_HOME",&paths.home).stdin(Stdio::piped()).stdout(Stdio::piped());
        let Ok(mut child)=command.spawn()else{
            notify(json!({"type":"error","text":"未能启动听写组件。"}));return;
        };
        let Some(stdout)=child.stdout.take()else{stop_child(&mut child);return;};
        let stream=out.clone();
        let (done_tx,done_rx)=mpsc::channel();
        thread::spawn(move||{
            let mut reader=BufReader::new(stdout);
            let mut line=Vec::new();
            loop{
                line.clear();
                if !matches!((&mut reader).take(1024*1024+1).read_until(b'\n',&mut line),Ok(n) if n>0&&n<=1024*1024){break;}
                let Ok(event)=serde_json::from_slice::<V>(&line)else{continue;};
                let terminal=matches!(field(&event,"type"),"final"|"error"|"cancelled");
                if !stream.fire(Event::Voice(token,event)){break;}
                if terminal{let _=done_tx.send(true);return;}
            }
            let _=done_tx.send(false);
        });
        let send=|p:&mut Child,v:V|->bool{
            p.stdin.as_mut().is_some_and(|w|writeln!(w,"{v}").and_then(|_|w.flush()).is_ok())
        };
        // 启动辅助进程期间如已失焦或被取消，不打开麦克风。
        if !matches!(rx.try_recv(),Err(mpsc::TryRecvError::Empty)){
            stop_child(&mut child);notify(json!({"type":"cancelled"}));return;
        }
        let mut ok=send(&mut child,start);
        while ok{
            if let Ok(accepted)=done_rx.try_recv(){ok=accepted;break;}
            match rx.recv_timeout(Duration::from_millis(80)){
                Ok(stop)=>{
                    ok=send(&mut child,json!({"type":if stop{"stop"}else{"cancel"}}));
                    if !stop{break;}
                }
                Err(mpsc::RecvTimeoutError::Disconnected)=>{let _=send(&mut child,json!({"type":"cancel"}));break;}
                Err(mpsc::RecvTimeoutError::Timeout)=>(),
            }
        }
        stop_child(&mut child);
        if !ok{notify(json!({"type":"error","text":"听写进程已停止，原草稿未改动。"}));}
    }).map_err(|_|"无法启动听写线程。")?;
    Ok(tx)
}

impl Studio {
    fn voice_focused(&self) -> bool {
        if !self.timeline.native {
            return self.ctx.input(|i| i.focused);
        }
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId,
        };
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        }
        pid == std::process::id()
    }
    pub fn toggle_voice(&mut self) {
        if !self.online || self.inflight.is_some() {
            return;
        }
        if self.voice.active() {
            if self.voice.route.is_none() {
                self.cancel_voice();
                return;
            }
            if !self.voice.ending {
                self.voice.stop = true;
                if self.voice.checking.is_none() {
                    self.ask_voice();
                }
            }
            return;
        }
        if !self.voice_focused() {
            self.toast("请先切回当前窗口。");
            return;
        }
        self.voice.clear();
        self.voice.started = Some(Instant::now());
        self.voice.label = "正在核对听写来源…".into();
        self.ask_voice();
    }
    pub fn cancel_voice(&mut self) {
        if let Some(tx) = self.voice.channel.take() {
            let _ = tx.send(false);
        }
        self.voice.clear();
        self.focus = true;
    }
    pub fn voice_tick(&mut self) {
        if !self.voice.active() {
            return;
        }
        if !self.voice_focused() {
            self.cancel_voice();
            return;
        }
        self.ctx.request_repaint_after(Duration::from_millis(300));
        if self
            .voice
            .checking
            .is_some_and(|t| t.elapsed() > Duration::from_secs(12))
            || self.voice.elapsed() > 360
        {
            self.cancel_voice();
            self.toast("听写超时，已安全取消。");
            return;
        }
        if !self.voice.ending
            && self.voice.checking.is_none()
            && self
                .voice
                .checked
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(20))
        {
            self.ask_voice();
        }
    }
    fn ask_voice(&mut self) {
        self.voice.checking = Some(Instant::now());
        self.voice.values = Default::default();
        let id = self.voice.generation;
        let cwd = if !self.selected.cwd.is_empty() {
            json!({"cwd":self.selected.cwd})
        } else {
            json!({})
        };
        self.rpc("config/read", cwd, Job::Voice(id, 0));
        self.rpc("configRequirements/read", json!({}), Job::Voice(id, 1));
        if self.preferences.voice == "local" {
            self.voice.values[2] = Some(V::Null);
            self.voice.values[3] = Some(V::Null);
        } else {
            self.rpc(
                "account/read",
                json!({"refreshToken":false}),
                Job::Voice(id, 2),
            );
            self.rpc("modelProvider/list", json!({}), Job::Voice(id, 3));
        }
    }
    pub fn got_voice(&mut self, id: u64, index: usize, value: V) {
        if self.voice.generation != id || !self.voice.active() {
            return;
        }
        self.voice.values[index] = Some(value);
        if self.voice.values.iter().any(Option::is_none) {
            return;
        }
        self.voice.checking = None;
        self.voice.checked = Some(Instant::now());
        let [config, requirements, account, providers] =
            std::mem::take(&mut self.voice.values).map(Option::unwrap_or_default);
        let provider = self
            .current()
            .and_then(|t| (!t.provider.is_empty()).then_some(t.provider.as_str()));
        let choice = if self.preferences.voice.is_empty() {
            "stream"
        } else {
            &self.preferences.voice
        };
        let route = studio_audio::route::select(
            choice,
            provider,
            &config,
            &requirements,
            &account,
            &providers,
        );
        let input = match route {
            Ok(packet) => packet,
            Err(e) => {
                self.cancel_voice();
                self.toast(e);
                return;
            }
        };
        if !self.voice_focused() {
            self.cancel_voice();
            return;
        }
        if let Some(old) = &self.voice.route {
            if old != &input {
                self.cancel_voice();
                self.toast("账号或来源发生变化，听写已取消。");
                return;
            }
            if self.voice.stop {
                if self
                    .voice
                    .channel
                    .as_ref()
                    .is_none_or(|tx| tx.send(true).is_err())
                {
                    self.cancel_voice();
                    self.toast("听写服务已离线。");
                    return;
                }
                self.voice.ending = true;
                self.voice.label = "正在转写…".into();
            }
            return;
        }
        self.voice.label = field(&input["route"], "label").to_owned();
        match begin(self.paths.clone(), self.sender.clone(), id, input.clone()) {
            Ok(tx) => {
                self.voice.route = Some(input);
                self.voice.channel = Some(tx);
            }
            Err(e) => {
                self.cancel_voice();
                self.toast(e);
            }
        }
    }
    pub fn voice_event(&mut self, id: u64, v: V) {
        if id != self.voice.generation || !self.voice.active() {
            return;
        }
        if !self.voice_focused() {
            self.cancel_voice();
            return;
        }
        let text = field(&v, "text").trim();
        match field(&v, "type") {
            "partial" => self.voice.partial = text.into(),
            "final" => {
                if !text.is_empty() {
                    if self
                        .draft
                        .text
                        .ends_with(|c: char| c.is_ascii_alphanumeric())
                        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
                    {
                        self.draft.text.push(' ');
                    }
                    self.draft.text.push_str(text);
                }
                self.voice.clear();
                self.focus = true;
            }
            "error" => {
                self.voice.clear();
                self.toast(safe_message(text));
            }
            "cancelled" => self.cancel_voice(),
            _ => (),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{layout, mock};
    use eframe::egui;

    #[test]
    fn partial_updates_only_touch_the_draft_on_final() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut gui = mock(ctx.clone(), temp.path());
        let _ = ctx.run(
            egui::RawInput {
                focused: true,
                ..Default::default()
            },
            |_| {},
        );
        assert_eq!(gui.preferences.voice, "stream");
        gui.draft.text = "原草稿。".into();
        gui.voice.started = Some(Instant::now());
        let generation = gui.voice.generation;
        for text in ["现在", "现在测试"] {
            gui.voice_event(generation, json!({"type":"partial","text":text}));
            assert_eq!(gui.voice.partial, text);
            assert_eq!(gui.draft.text, "原草稿。");
        }
        gui.voice_event(generation, json!({"type":"final","text":"现在测试。"}));
        assert_eq!(gui.draft.text, "原草稿。现在测试。");
        assert!(!gui.voice.active());
        gui.voice.started = Some(Instant::now());
        let next = gui.voice.generation;
        gui.voice_event(generation, json!({"type":"final","text":"延迟返回"}));
        assert!(gui.voice.active());
        gui.cancel_voice();
        gui.voice_event(next, json!({"type":"final","text":"取消后的结果"}));
        assert_eq!(gui.draft.text, "原草稿。现在测试。");
        assert!(!gui.voice.active());
    }
    #[test]
    fn a_changed_route_or_lost_focus_cancels_voice() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        crate::fonts(&ctx);
        crate::view::styles(&ctx);
        let mut gui = mock(ctx.clone(), temp.path());
        let _ = layout(&ctx, &mut gui, [1024., 800.]);
        let cfg = json!({"config":{"model_provider":"openai","cli_auth_credentials_store":"file"}});
        let account = |project: &str| json!({"account":{"type":"chatgpt"},"workspaceRouting":{"chatgptAccountId":project}});
        let list = json!({"data":[{"id":"openai","settings":{"type":"openai"}}]});
        let packet = studio_audio::route::select(
            "stream",
            None,
            &cfg,
            &V::Null,
            &account("workspace-a"),
            &list,
        )
        .unwrap();
        assert_eq!(packet["mode"], "stream");
        for (change, stop) in [(true, false), (false, true), (false, false)] {
            let (tx, rx) = mpsc::channel();
            gui.voice.started = Some(Instant::now());
            gui.voice.channel = Some(tx);
            gui.voice.route = Some(packet.clone());
            gui.voice.stop = stop;
            let id = gui.voice.generation;
            for (i, value) in [
                cfg.clone(),
                V::Null,
                account(if change { "workspace-b" } else { "workspace-a" }),
                list.clone(),
            ]
            .into_iter()
            .enumerate()
            {
                gui.got_voice(id, i, value);
            }
            if change {
                assert!(!gui.voice.active());
                assert!(!rx.try_recv().unwrap());
            } else if stop {
                assert!(gui.voice.ending && rx.try_recv().unwrap());
                gui.voice_event(id, json!({"type":"final","text":"完成"}));
                assert_eq!(gui.draft.text, "完成");
            } else {
                assert!(gui.voice.active());
                let _ = ctx.run(
                    egui::RawInput {
                        focused: false,
                        ..Default::default()
                    },
                    |_| gui.voice_tick(),
                );
                assert!(!gui.voice.active());
                assert!(!rx.try_recv().unwrap());
            }
        }
    }
}
