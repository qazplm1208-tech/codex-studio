//! 独立后台交互：数据与用户正在使用的浏览器、窗口及输入设备分开。
pub(crate) mod authorization;
mod browser;
mod native;
mod pipe;
mod profile;
mod protocol;
mod snapshot;
mod targets;

use crate::{App, Res, V, hex_id, id, json, string};
use browser::Browser;
use native::Desktop;
pub use profile::own_profile;
use protocol::{Args, Request};
use snapshot::Last;
use std::io::{BufRead, Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

const INPUT: usize = 32_768;
#[derive(Default)]
struct Progress {
    completed: usize,
    attempted: bool,
}
#[derive(Default)]
struct Slot {
    web: Option<(Browser, std::fs::File)>,
    desktop: Option<Desktop>,
    last: Last,
}
impl Slot {
    fn load(
        &mut self,
        ctx: &App,
        session: &str,
        until: Instant,
        check: &impl Fn() -> Res<()>,
        web: bool,
    ) -> Res<V> {
        check()?;
        let result = if web {
            let b = &mut self
                .web
                .as_mut()
                .ok_or("当前会话尚未打开网页或已空闲退出，请先 open。")?
                .0;
            b.inspect(until, check)?
        } else {
            if !self.desktop.as_ref().is_some_and(|d| d.matches(ctx)) {
                self.desktop = None;
                self.desktop = Some(Desktop::open(ctx, session)?);
            }
            self.desktop.as_mut().unwrap().inspect(ctx)?
        };
        if !result["doc"].is_string()
            || !result["controls"].is_array()
            || !result["lines"].is_array()
            || result.to_string().len() > 80_000
        {
            return Err("可见内容过大或状态不完整。".into());
        }
        check()?;
        Ok(result)
    }
    fn call(
        &mut self,
        ctx: &App,
        session: &str,
        args: &Args,
        epoch: &str,
        disconnected: &AtomicBool,
        progress: &mut Progress,
    ) -> Res<V> {
        let web = args.web();
        let act = args.action.as_str();
        let check = || {
            if disconnected.load(Ordering::Acquire) {
                return Err("上游已取消操作，停止剩余步骤。".into());
            }
            authorization::check(ctx, epoch, web)
        };
        check()?;
        if web && act == "open" {
            // 总是新建隔离配置，前一个实例先释放。不因网页请求自行打开第二个窗口。
            *self = Slot::default();
            let browser = Browser::open(
                args.url.as_deref().unwrap(),
                &check,
                crate::revisions::enabled(ctx, "B22"),
            )?;
            self.web = Some((browser, authorization::web_lease(ctx, session)?));
        }
        let until = Instant::now()
            + Duration::from_millis(if act == "wait" {
                args.timeout_ms.unwrap_or(4500)
            } else {
                10000
            });
        let delta = !args.full && ctx.config()?["snapshotDelta"] == true;
        let mut state = self.load(ctx, session, until, &check, web)?;
        let mut image = None;
        let steps = args.list();
        if !steps.is_empty() || act == "screenshot" {
            if args.revision != self.last.revision || state != self.last.state {
                let fresh = self.last.report(state, "", false);
                return Ok(
                    json!({"ok":false,"data":{"error":"状态已变化，没有执行操作。请核对新状态。","completed":0,"state":fresh}}),
                );
            }
            if act == "screenshot" {
                let target = self.last.target(&args.id, "clip", None, &state)?;
                check()?;
                image = Some(self.web.as_mut().unwrap().0.picture(&target)?);
            }
            for step in steps {
                if Instant::now() >= until {
                    return Err("批量操作已达时间上限。".into());
                }
                let target =
                    self.last
                        .target(&step.id, &step.action, step.value.as_deref(), &state)?;
                check()?;
                progress.attempted = true;
                if web {
                    self.web.as_mut().unwrap().0.act(&target)?
                } else {
                    self.desktop.as_ref().unwrap().act(ctx, &target)?
                }
                progress.completed += 1;
                progress.attempted = false;
                state = self.load(ctx, session, until, &check, web)?;
            }
        }
        if act == "wait" {
            while !found(args, &state) && Instant::now() < until {
                std::thread::sleep(
                    Duration::from_millis(if web { 135 } else { 240 })
                        .min(until.saturating_duration_since(Instant::now())),
                );
                state = self.load(ctx, session, until, &check, web)?;
            }
        }
        check()?;
        let matched = act != "wait" || found(args, &state);
        let mut data = self.last.report(state, &args.revision, delta);
        if progress.completed > 0 {
            data["completed"] = json!(progress.completed)
        }
        if act == "wait" {
            data["matched"] = json!(matched);
            data["timedOut"] = json!(!matched)
        }
        let mut answer = json!({"ok":true,"data":data});
        if let Some(image) = image {
            answer["image"] = json!(image)
        }
        Ok(answer)
    }
}

fn found(a: &Args, state: &V) -> bool {
    let matches = |item: &V| {
        a.value
            .as_ref()
            .is_none_or(|text| string(item).contains(text))
    };
    if !a.id.is_empty() {
        return snapshot::control(state, &a.id)
            .is_ok_and(|item| matches(&item["label"]) || matches(&item["selected"]));
    }
    matches(&state["title"])
        || state["lines"].as_array().into_iter().flatten().any(matches)
        || state["controls"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|item| matches(&item["label"]))
}

struct Service<'a> {
    ctx: &'a App,
    owner: String,
    disconnected: Arc<AtomicBool>,
    session: String,
    epoch: String,
    web: Slot,
    window: Slot,
}
impl<'a> Service<'a> {
    fn new(ctx: &'a App) -> Self {
        Self {
            ctx,
            disconnected: Arc::new(AtomicBool::new(false)),
            owner: String::new(),
            session: id(),
            epoch: String::new(),
            web: Slot::default(),
            window: Slot::default(),
        }
    }
    fn handle(&mut self, buf: &[u8]) -> Res<V> {
        let req: Request = serde_json::from_slice(buf).map_err(|_| "无法解析结构化后台请求。")?;
        let a = &req.args;
        if !hex_id(&req.owner, 32, 32)
            || req.scope != a.scope
            || (!self.owner.is_empty() && self.owner != req.owner)
        {
            return Err("请求与当前后台会话不匹配。".into());
        }
        a.validate()?;
        if self.owner.is_empty() {
            self.owner = req.owner
        }
        if a.action == "help" {
            return Ok(json!({"ok":true,"data":protocol::HELP,"closed":self.vacant()}));
        }
        let slot = if a.web() {
            &mut self.web
        } else {
            &mut self.window
        };
        if a.action == "close" {
            if !a.web() {
                authorization::clear(self.ctx, &self.session)?
            }
            *slot = Slot::default();
            return Ok(json!({"ok":true,"data":"已释放对应后台目标。","closed":self.vacant()}));
        }
        if self.epoch.is_empty() {
            self.epoch = authorization::epoch(self.ctx)?
        }
        let mut progress = Progress::default();
        match slot.call(
            self.ctx,
            &self.session,
            a,
            &self.epoch,
            &self.disconnected,
            &mut progress,
        ) {
            Ok(x) => Ok(x),
            Err(e) => {
                let Progress {
                    completed,
                    attempted,
                } = progress;
                if attempted || completed > 0 {
                    slot.last = Last::default()
                }
                // 选项刚关闭时在返回拒绝结果前释放已有实例，不能让后续错误请求一直重置空闲时钟。
                let disabled = self.ctx.config().map_or(true, |c| {
                    c[if a.web() {
                        "backgroundWeb"
                    } else {
                        "backgroundControls"
                    }] != true
                });
                if disabled && !a.web() {
                    let _ = authorization::clear(self.ctx, &self.session);
                }
                if disabled
                    || e.contains("弹窗")
                    || e.contains("浏览器响应超时")
                    || e.contains("浏览器连接已断开")
                {
                    *slot = Slot::default()
                }
                Ok(
                    json!({"ok":false,"data":{"error":e,"completed":completed,"lastStepUncertain":attempted,"retry":false}}),
                )
            }
        }
    }
    fn vacant(&self) -> bool {
        self.web.web.is_none()
            && self.window.desktop.is_none()
            && !authorization::pending(self.ctx, &self.session)
    }
    fn heartbeat(&mut self, elapsed: Duration) -> bool {
        let Ok(opts) = self.ctx.config() else {
            return false;
        };
        if elapsed
            >= Duration::from_secs(
                opts["backgroundIdleMinutes"]
                    .as_u64()
                    .unwrap_or(5)
                    .clamp(1, 30)
                    * 60,
            )
        {
            return false;
        }
        if !self.epoch.is_empty() && !authorization::epoch(self.ctx).is_ok_and(|v| v == self.epoch)
        {
            return false;
        }
        if opts["backgroundWeb"] != true && self.web.web.is_some() {
            self.web = Slot::default()
        }
        if opts["backgroundControls"] != true {
            if self.window.desktop.is_some() {
                self.window = Slot::default()
            }
            let _ = authorization::clear(self.ctx, &self.session);
        } else if self
            .window
            .desktop
            .as_ref()
            .is_some_and(|d| !d.matches(self.ctx))
        {
            self.window = Slot::default()
        }
        true
    }
}
impl Drop for Service<'_> {
    fn drop(&mut self) {
        let _ = authorization::clear(self.ctx, &self.session);
    }
}

// 标准输入是唯一控制端。没有常驻监听器，不把网页、控件名称、表单和截图写进后台日志。
pub fn serve(ctx: &App) -> Res<()> {
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(1);
    let mut state = Service::new(ctx);
    let disconnected = state.disconnected.clone();
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        loop {
            let mut buf = Vec::new();
            if (&mut input)
                .take((INPUT + 1) as u64)
                .read_until(b'\n', &mut buf)
                .is_err()
                || buf.len() > INPUT
                || buf.last() != Some(&b'\n')
                || tx.send(buf).is_err()
            {
                break;
            }
        }
        disconnected.store(true, Ordering::Release);
    });
    let mut active = Instant::now();
    let mut out = std::io::stdout().lock();
    loop {
        let buf = match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(b) => b,
            Err(RecvTimeoutError::Timeout) if state.heartbeat(active.elapsed()) => continue,
            _ => break,
        };
        let mut answer = state
            .handle(&buf)
            .unwrap_or_else(|e| json!({"ok":false,"data":{"error":e,"completed":0}}));
        if answer["ok"] != true && state.vacant() {
            answer["closed"] = json!(true)
        }
        if writeln!(out, "{answer}").and_then(|_| out.flush()).is_err() || answer["closed"] == true
        {
            break;
        }
        active = Instant::now()
    }
    Ok(())
}

#[cfg(test)]
mod tests;
