use super::*;
use crate::string;
use std::collections::BTreeSet;

fn local(address: &str) -> bool {
    address.split(['?', '#']).next() == Some("app://-/index.html")
}
fn page(item: &V) -> bool {
    item["type"] == "page"
        && local(string(&item["url"]))
        && item["openerId"].is_null()
        && !string(&item["targetId"]).is_empty()
}
fn key(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 96
        && value
            .bytes()
            .all(|n| n.is_ascii_alphanumeric() || b"-_".contains(&n))
}
#[derive(Debug)]
enum Pending {
    Attach(String),
    Inspect(String),
    World(String, u64),
    Bind(String, u64),
    Mount(String, u64),
}
struct Page {
    target: String,
    loader: String,
    serial: u64,
    context: u64,
    valid: Arc<AtomicBool>,
    mounted: bool,
    hidden: bool,
    last: u64,
}
impl Page {
    fn new(target: String) -> Self {
        Self {
            target,
            loader: String::new(),
            serial: 0,
            context: 0,
            valid: Arc::new(AtomicBool::new(true)),
            mounted: false,
            hidden: false,
            last: 0,
        }
    }
    fn reset(&mut self, loader: String, serial: u64) {
        self.valid.store(false, Ordering::Release);
        self.valid = Arc::new(AtomicBool::new(true));
        self.serial = serial;
        self.loader = loader;
        self.context = 0;
        self.mounted = false;
        self.hidden = false;
        self.last = 0;
    }
}
impl Drop for Page {
    fn drop(&mut self) {
        self.valid.store(false, Ordering::Release)
    }
}
pub(super) struct Controller<W> {
    app: App,
    output: W,
    started: Instant,
    views: SyncSender<Work>,
    actions: SyncSender<Work>,
    binding: String,
    reply: String,
    next: u64,
    serial: u64,
    waiting: BTreeMap<u64, Pending>,
    targets: BTreeSet<String>,
    pages: BTreeMap<String, Page>,
    recorder: Option<performance::Recorder>,
}

impl<W: Write> Controller<W> {
    pub(super) fn new(
        app: App,
        output: W,
        started: Instant,
        views: SyncSender<Work>,
        actions: SyncSender<Work>,
    ) -> Self {
        Self {
            app,
            output,
            started,
            views,
            actions,
            binding: format!("__studio_{}", id()),
            reply: format!("__studio_reply_{}", id()),
            next: 0,
            serial: 0,
            waiting: BTreeMap::new(),
            targets: BTreeSet::new(),
            pages: BTreeMap::new(),
            recorder: None,
        }
    }
    fn send(
        &mut self,
        method: &str,
        params: V,
        sid: Option<&str>,
        pending: Option<Pending>,
    ) -> Res<()> {
        if self.waiting.len() >= 64 {
            return Err("窗口连接请求过多。".into());
        }
        self.next += 1;
        let mut message = json!({"id":self.next,"method":method,"params":params});
        if let Some(sid) = sid {
            message["sessionId"] = json!(sid)
        }
        if let Some(p) = pending {
            self.waiting.insert(self.next, p);
        }
        let mut bytes = serde_json::to_vec(&message).map_err(|_| "无法编码本机页面动作。")?;
        bytes.push(0);
        self.output
            .write_all(&bytes)
            .and_then(|_| self.output.flush())
            .map_err(|_| "原版窗口已结束。".to_string())
    }
    pub(super) fn discover(&mut self) -> Res<()> {
        self.send(
            "Target.setDiscoverTargets",
            json!({"discover":true,"filter":[{"type":"page"}]}),
            None,
            None,
        )
    }
    fn unlink(&mut self, sid: &str, notify: bool) -> Res<()> {
        if let Some(old) = self.pages.remove(sid) {
            self.targets.remove(&old.target);
            self.refresh_visibility();
            if notify {
                self.send(
                    "Target.detachFromTarget",
                    json!({"sessionId":sid}),
                    None,
                    None,
                )?
            }
        }
        Ok(())
    }
    fn forget(&mut self, target: &str, detach: bool) -> Res<()> {
        self.targets.remove(target);
        if let Some(sid) = self
            .pages
            .iter()
            .find(|(_, p)| p.target == target)
            .map(|(k, _)| k.clone())
        {
            self.unlink(&sid, detach)?
        }
        Ok(())
    }
    fn inspect(&mut self, sid: &str, frame: &V) -> Res<()> {
        if !frame["parentId"].is_null() || !self.pages.contains_key(sid) {
            return Ok(());
        }
        if !local(string(&frame["url"])) {
            return self.unlink(sid, true);
        }
        let fid = string(&frame["id"]);
        let loader = string(&frame["loaderId"]);
        if !key(fid) || !key(loader) {
            return Ok(());
        }
        let page = self.pages.get_mut(sid).unwrap();
        if page.loader == loader {
            return Ok(());
        }
        self.serial += 1;
        page.reset(loader.into(), self.serial);
        self.send(
            "Page.createIsolatedWorld",
            json!({"frameId":fid,"worldName":self.binding}),
            Some(sid),
            Some(Pending::World(sid.into(), self.serial)),
        )
    }
    fn answer(&mut self, status: Pending, data: &V) -> Res<()> {
        let r = &data["result"];
        match status {
            Pending::Attach(t) => {
                let sid = string(&r["sessionId"]);
                if !key(sid) {
                    self.targets.remove(&t);
                    return Ok(());
                }
                if !self.targets.contains(&t) {
                    return self.send(
                        "Target.detachFromTarget",
                        json!({"sessionId":sid}),
                        None,
                        None,
                    );
                }
                self.pages.insert(sid.into(), Page::new(t));
                self.send("Page.enable", json!({}), Some(sid), None)?;
                self.send(
                    "Page.getFrameTree",
                    json!({}),
                    Some(sid),
                    Some(Pending::Inspect(sid.into())),
                )
            }
            Pending::Inspect(sid) => self.inspect(&sid, &r["frameTree"]["frame"]),
            Pending::World(sid, serial) => {
                let Some(p) = self.pages.get_mut(&sid).filter(|p| p.serial == serial) else {
                    return Ok(());
                };
                let Some(context) = r["executionContextId"].as_u64().filter(|n| *n > 0) else {
                    return self.unlink(&sid, true);
                };
                p.context = context;
                self.send(
                    "Runtime.addBinding",
                    json!({"name":self.binding,"executionContextId":context}),
                    Some(&sid),
                    Some(Pending::Bind(sid.clone(), serial)),
                )
            }
            Pending::Bind(sid, serial) => {
                let Some(p) = self.pages.get(&sid).filter(|p| p.serial == serial) else {
                    return Ok(());
                };
                if !data["error"].is_null() {
                    return self.unlink(&sid, true);
                }
                let source = script(&self.binding, &self.reply);
                self.send(
                    "Runtime.evaluate",
                    json!({"expression":source,"contextId":p.context,
                    "returnByValue":true,"allowUnsafeEvalBlockedByCSP":false}),
                    Some(&sid),
                    Some(Pending::Mount(sid.clone(), serial)),
                )
            }
            Pending::Mount(sid, serial) => {
                if self.pages.get(&sid).is_some_and(|p| p.serial == serial)
                    && r["result"]["value"] != true
                {
                    return self.unlink(&sid, true);
                }
                Ok(())
            }
        }
    }
    fn refresh_visibility(&self) {
        if let Some(recorder) = &self.recorder {
            recorder.visibility(self.pages.values().filter(|v| v.mounted).all(|v| v.hidden));
        }
    }
    fn action(&mut self, sid: &str, v: &V) -> Res<()> {
        let Some(page) = self.pages.get_mut(sid) else {
            return Ok(());
        };
        if page.context == 0
            || v["executionContextId"].as_u64() != Some(page.context)
            || v["name"] != self.binding
        {
            return Ok(());
        }
        let Some(req) = decode(string(&v["payload"])) else {
            return Ok(());
        };
        if req.id == 0 {
            if req.name == "visibility" {
                if page.mounted {
                    page.hidden = req.args["hidden"] == true;
                    self.refresh_visibility()
                }
                return Ok(());
            }
            page.mounted = true;
            if self.recorder.is_none() {
                let record = performance::Recorder::start(
                    self.app.clone(),
                    self.app
                        .config()
                        .is_ok_and(|v| flag(&v["performanceHistory"])),
                    self.started.elapsed(),
                );
                self.recorder = Some(record);
                crate::monitor::start_desktop_clock(self.app.clone());
            }
            return Ok(());
        }
        if !page.mounted || req.id <= page.last {
            return Ok(());
        }
        page.last = req.id;
        if req.name == "studio_view"
            && req.args["view"] == "performance"
            && let Some(r) = &self.recorder
        {
            r.refresh()
        }
        let ticket = Ticket {
            session: sid.into(),
            serial: page.serial,
            id: req.id,
            valid: page.valid.clone(),
        };
        let queue = if req.name == "studio_view" {
            &self.views
        } else {
            &self.actions
        };
        if let Err(e) = queue.try_send(Work { ticket, req }) {
            let (mpsc::TrySendError::Full(work) | mpsc::TrySendError::Disconnected(work)) = e;
            return self.deliver(
                &work.ticket,
                json!({"id":work.ticket.id,"ok":false,"error":"本机操作繁忙，稍后再试。"}),
            );
        }
        Ok(())
    }
    pub(super) fn deliver(&mut self, ticket: &Ticket, value: V) -> Res<()> {
        if !ticket.valid.load(Ordering::Acquire) {
            return Ok(());
        }
        let sid = &ticket.session;
        let Some(page) = self
            .pages
            .get(sid)
            .filter(|p| p.serial == ticket.serial && p.mounted)
        else {
            return Ok(());
        };
        // 返回值作为按值复制的参数传入，不拼接到脚本中。聊天页面和外部 iframe 均不可调用。
        self.send("Runtime.callFunctionOn",json!({
            "executionContextId":page.context,
            "functionDeclaration":"function(key,message){const cb=globalThis[key];if(typeof cb==='function')cb(message)}",
            "arguments":[{"value":self.reply},{"value":value}],"returnByValue":true
        }),Some(sid),None)
    }
    pub(super) fn handle(&mut self, v: &V) -> Res<()> {
        if let Some(n) = v["id"].as_u64() {
            if let Some(p) = self.waiting.remove(&n) {
                return self.answer(p, v);
            }
            return Ok(());
        }
        let args = &v["params"];
        let sid = string(&v["sessionId"]);
        match string(&v["method"]) {
            "Target.targetCreated" | "Target.targetInfoChanged" if sid.is_empty() => {
                let row = &args["targetInfo"];
                let t = string(&row["targetId"]);
                if !key(t) {
                    return Ok(());
                }
                if !page(row) {
                    return self.forget(t, true);
                }
                if self.targets.len() < MAX_PAGES && self.targets.insert(t.to_string()) {
                    self.send(
                        "Target.attachToTarget",
                        json!({"targetId":t,"flatten":true}),
                        None,
                        Some(Pending::Attach(t.into())),
                    )?
                }
            }
            "Target.targetDestroyed" if sid.is_empty() => {
                self.forget(string(&args["targetId"]), false)?
            }
            "Target.detachedFromTarget" if sid.is_empty() => {
                self.unlink(string(&args["sessionId"]), false)?
            }
            "Page.frameNavigated" => self.inspect(sid, &args["frame"])?,
            "Runtime.bindingCalled" => self.action(sid, args)?,
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_top_level_application_pages() {
        let good = json!({"targetId":"main","type":"page","url":"app://-/index.html?mode=desktop#/session"});
        assert!(page(&good));
        for url in [
            "https://example.org/index.html",
            "app://other/index.html",
            "app://-/index.html/file",
            "app://-/signin",
            "file:///index.html",
            "app://-@example.org/index.html",
        ] {
            assert!(!local(url))
        }
        let mut pop = good.clone();
        pop["openerId"] = json!("x");
        assert!(!page(&pop));
        let mut frame = good;
        frame["type"] = json!("iframe");
        assert!(!page(&frame));
    }
    #[test]
    fn old_ticket_stops_at_reload() {
        let mut p = Page::new("main".into());
        p.reset("document-1".into(), 1);
        let valid = p.valid.clone();
        p.context = 184;
        p.mounted = true;
        p.last = 16;
        p.reset("document-2".into(), 2);
        assert!(!valid.load(Ordering::Acquire));
        assert!(p.valid.load(Ordering::Acquire));
        assert!(!p.mounted && p.context == 0 && p.last == 0);
        let state = p.valid.clone();
        drop(p);
        assert!(!state.load(Ordering::Acquire))
    }
}
