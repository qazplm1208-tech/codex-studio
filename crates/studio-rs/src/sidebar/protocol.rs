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
// 只转发所需的开关和数值。页签、位置、操作回执、图片和文件路径均不在窗口间传递。
fn window_notice(scope: Scope, reply: &V) -> Option<V> {
    let data = &reply["data"];
    if reply["ok"] != true || data["cancelled"] == true {
        return None;
    }
    match scope {
        Scope::ReturnEdit | Scope::EntryEdit => {
            let (key, field) = if scope == Scope::ReturnEdit {
                ("F05", "returnEnabled")
            } else {
                ("F06", "entryGuidance")
            };
            let item = data["items"].as_array()?.iter().find(|v| v["id"] == key)?;
            let enabled = item["enabled"].as_bool()?;
            Some(json!({"id":0,(field):enabled}))
        }
        Scope::AppearanceEdit => Some(json!({"id":0,"appearanceChanged":true})),
        Scope::GlassEdit => {
            let glass = &data["glass"];
            let enabled = data["glassEnabled"].as_bool()?;
            let soft_edge = enabled && data["softEdgeEnabled"] == true;
            let selected = data["softEdgeSelected"].as_bool();
            let transparency = glass["transparency"].as_u64().filter(|n| *n <= 100)?;
            let blur = glass["blur"].as_u64().filter(|n| *n <= 36)?;
            Some(
                json!({"id":0,"glassEnabled":enabled,"softEdgeEnabled":soft_edge,
                    "softEdgeSelected":selected,
                    "readingWidthEnabled":data["readingWidthEnabled"]==true,
                    "glass":{"enabled":enabled,"transparency":transparency,"blur":blur}}),
            )
        }
        _ => None,
    }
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
    appearance: bool,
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
            appearance: false,
            hidden: false,
            last: 0,
        }
    }
    fn suspend(&mut self) {
        self.valid.store(false, Ordering::Release);
        self.valid = Arc::new(AtomicBool::new(true));
        self.mounted = false;
        self.appearance = false;
        self.hidden = true;
    }
    fn reset(&mut self, loader: String, serial: u64) {
        self.suspend();
        self.serial = serial;
        self.loader = loader;
        self.context = 0;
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
    allow_appearance: bool,
    recorder: Option<performance::Recorder>,
}

impl<W: Write> Controller<W> {
    pub(super) fn new(
        app: App,
        output: W,
        started: Instant,
        views: SyncSender<Work>,
        actions: SyncSender<Work>,
        allow_appearance: bool,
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
            allow_appearance,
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
                let [feedback, guidance] = sidebar_flags(&self.app, ["F03", "F06"]);
                let source = script(
                    &self.binding,
                    &self.reply,
                    self.allow_appearance,
                    feedback,
                    guidance,
                );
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
            if req.name == "suspended" {
                page.suspend();
                self.refresh_visibility();
                return Ok(());
            }
            if req.name == "appearance_ready" {
                page.appearance =
                    self.allow_appearance && page.mounted && req.args["active"] == true;
                return Ok(());
            }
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
        let scope = req.scope();
        if scope != Scope::Ordinary && !page.appearance {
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
            scope,
        };
        // 其他窗口的选图框可能保持打开很久，不应阻塞当前窗口只读的背景恢复。
        let queue = if req.name == "studio_view" || scope == Scope::AppearanceRead
            || scope == Scope::ThreadReview && matches!(req.args["action"].as_str(), Some("status" | "rail"))
        {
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
        if self.allow_appearance
            && let Some(notice) = window_notice(ticket.scope, &value)
        {
            // 同次启动且已挂载的其他原版主框架才接收通知。
            let peers: Vec<_> = self
                .pages
                .iter()
                .filter(|(_, page)| {
                    page.mounted
                        && page.appearance
                        && page.context != 0
                        && page.valid.load(Ordering::Acquire)
                        && !Arc::ptr_eq(&page.valid, &ticket.valid)
                })
                .map(|(sid, page)| (sid.clone(), page.context))
                .collect();
            for (sid, context) in peers {
                self.reply_to(&sid, context, notice.clone())?;
            }
        }
        if !ticket.valid.load(Ordering::Acquire) {
            return Ok(());
        }
        let sid = &ticket.session;
        let Some(page) = self.pages.get(sid).filter(|p| {
            p.serial == ticket.serial
                && p.mounted
                && Arc::ptr_eq(&p.valid, &ticket.valid)
                && (ticket.scope == Scope::Ordinary || p.appearance)
        }) else {
            return Ok(());
        };
        self.reply_to(sid, page.context, value)
    }
    fn reply_to(&mut self, sid: &str, context: u64, value: V) -> Res<()> {
        // 返回值作为按值复制的参数传入，不拼接到脚本中。聊天页面和外部 iframe 均不可调用。
        self.send("Runtime.callFunctionOn",json!({
            "executionContextId":context,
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

    fn appearance_fixture() -> (Controller<Vec<u8>>, mpsc::Receiver<Work>) {
        let app = App {
            root: Default::default(),
            home: Default::default(),
            local: Default::default(),
            store: Default::default(),
            sqlite: Default::default(),
        };
        let (tx, rx) = mpsc::sync_channel(8);
        let mut ui = Controller::new(app, Vec::new(), Instant::now(), tx.clone(), tx, true);
        for (index, name) in ["source", "other", "inactive", "unmounted", "stale"]
            .iter()
            .enumerate()
        {
            let mut page = Page::new(name.to_string());
            page.reset(format!("document-{index}"), index as u64 + 1);
            page.context = index as u64 + 100;
            page.mounted = *name != "unmounted";
            page.appearance = page.mounted && *name != "inactive";
            if *name == "stale" {
                page.suspend();
            }
            ui.pages.insert(name.to_string(), page);
        }
        (ui, rx)
    }
    fn sent(ui: &Controller<Vec<u8>>) -> Vec<V> {
        ui.output
            .split(|c| *c == 0)
            .filter(|packet| !packet.is_empty())
            .map(|packet| serde_json::from_slice(packet).unwrap())
            .collect()
    }
    fn change_ticket(ui: &Controller<Vec<u8>>) -> Ticket {
        let page = &ui.pages["source"];
        Ticket {
            session: "source".into(),
            serial: page.serial,
            id: 7,
            valid: page.valid.clone(),
            scope: Scope::AppearanceEdit,
        }
    }
    #[test]
    fn a_saved_image_sends_only_an_invalidation_to_another_mounted_main_frame() {
        let (mut ui, _) = appearance_fixture();
        let (independent, _) = appearance_fixture();
        let ticket = change_ticket(&ui);
        let result = json!({"id":7,"ok":true,"data":{"previewUrl":"仅发给发起者"}});
        ui.deliver(&ticket, result.clone()).unwrap();
        let packets = sent(&ui);
        assert_eq!(packets.len(), 2);
        assert_eq!(packets[0]["sessionId"], "other");
        assert_eq!(packets[0]["params"]["executionContextId"], 101);
        assert_eq!(
            packets[0]["params"]["arguments"][1]["value"],
            json!({"id":0,"appearanceChanged":true})
        );
        assert!(!packets[0].to_string().contains("仅发给发起者"));
        assert_eq!(packets[1]["sessionId"], "source");
        assert_eq!(packets[1]["params"]["arguments"][1]["value"], result);
        assert!(sent(&independent).is_empty());
    }
    #[test]
    fn a_glass_edit_only_forwards_effective_render_settings_to_another_main_frame() {
        let (mut ui, _) = appearance_fixture();
        let mut ticket = change_ticket(&ui);
        ticket.scope = Scope::GlassEdit;
        let data = json!({"glass":{"enabled":true,"transparency":75,"blur":6,"debug":"不转发"},"glassEnabled":true,"softEdgeEnabled":true,
            "readingWidthEnabled":true,"softEdgeSelected":true,"notice":"不转发","previewUrl":"不可传入","items":[{"id":"F02"}]});
        ui.pages.get_mut("source").unwrap().suspend();
        ui.deliver(&ticket, json!({"id":7,"ok":true,"data":data}))
            .unwrap();
        let packets = sent(&ui);
        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0]["sessionId"], "other");
        assert_eq!(
            packets[0]["params"]["arguments"][1]["value"],
            json!({"id":0,"glassEnabled":true,"softEdgeEnabled":true,"softEdgeSelected":true,"readingWidthEnabled":true,"glass":{"enabled":true,"transparency":75,"blur":6}})
        );
        let mut retained = data.clone();
        retained["glassEnabled"] = json!(false);
        let notice = window_notice(Scope::GlassEdit, &json!({"ok":true,"data":retained})).unwrap();
        assert_eq!(notice["softEdgeSelected"], true);
        assert_eq!(notice["softEdgeEnabled"], false);
        let mut invalid = data;
        invalid["glass"]["blur"] = json!(37);
        assert!(window_notice(Scope::GlassEdit, &json!({"ok":true,"data":invalid})).is_none());
    }
    #[test]
    fn closing_return_memory_shares_only_the_switch_not_the_destination() {
        let (mut ui, _) = appearance_fixture();
        let mut ticket = change_ticket(&ui);
        ticket.scope = Scope::ReturnEdit;
        let data = json!({"items":[{"id":"V03","enabled":true},
            {"id":"F05","enabled":false,"view":"不应共享","top":306}],"notice":"不转发"});
        ui.deliver(&ticket, json!({"id":7,"ok":true,"data":data}))
            .unwrap();
        let packets = sent(&ui);
        assert_eq!(packets.len(), 2);
        assert_eq!(packets[0]["sessionId"], "other");
        assert_eq!(
            packets[0]["params"]["arguments"][1]["value"],
            json!({"id":0,"returnEnabled":false})
        );
        assert!(
            window_notice(Scope::ReturnEdit, &json!({"ok":true,"data":{"items":[]}})).is_none()
        );
    }
    #[test]
    fn entry_switch_shares_only_its_boolean_with_mounted_peers() {
        let (mut ui, _) = appearance_fixture();
        let mut ticket = change_ticket(&ui);
        let request = decode(r#"{"id":7,"name":"studio_revision","args":{"id":"F06","enabled":false}}"#)
            .unwrap();
        ticket.scope = request.scope();
        assert_eq!(ticket.scope, Scope::EntryEdit);
        let data = json!({"items":[{"id":"F05","enabled":true},
            {"id":"F06","enabled":false,"description":"无需广播"}],"notice":"不转发"});
        ui.deliver(&ticket, json!({"id":7,"ok":true,"data":data}))
            .unwrap();
        let packets = sent(&ui);
        assert_eq!(packets.len(), 2);
        assert_eq!(packets[0]["sessionId"], "other");
        assert_eq!(
            packets[0]["params"]["arguments"][1]["value"],
            json!({"id":0,"entryGuidance":false})
        );
        assert!(window_notice(Scope::EntryEdit, &json!({"ok":true,"data":{"items":[]}})).is_none());
    }
    #[test]
    fn errors_cancellation_and_reads_do_not_invalidate_other_frames() {
        let (mut ui, _) = appearance_fixture();
        let mut ticket = change_ticket(&ui);
        ui.deliver(&ticket, json!({"id":7,"ok":false,"error":"图片无效"}))
            .unwrap();
        ui.deliver(&ticket, json!({"id":7,"ok":true,"data":{"cancelled":true}}))
            .unwrap();
        ticket.scope = Scope::AppearanceRead;
        ui.deliver(&ticket, json!({"id":7,"ok":true,"data":{"enabled":false}}))
            .unwrap();
        let packets = sent(&ui);
        assert_eq!(packets.len(), 3);
        assert!(packets.iter().all(|p| p["sessionId"] == "source"));
    }
    #[test]
    fn a_suspended_page_does_not_receive_a_late_reply() {
        let (mut ui, _) = appearance_fixture();
        let ticket = change_ticket(&ui);
        ui.pages.get_mut("source").unwrap().suspend();
        ui.deliver(&ticket, json!({"id":7,"ok":true,"data":{"enabled":false}}))
            .unwrap();
        let packets = sent(&ui);
        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0]["sessionId"], "other");
        assert!(packets[0]["params"]["arguments"][1]["value"]["appearanceChanged"] == true);
    }
    #[cfg(feature = "storage")]
    #[test]
    fn registration_is_per_document_and_not_available_to_other_modes() {
        let (mut ui, rx) = appearance_fixture();
        let payload = |name: &str, request: V| {
            json!({
                "name":name,"executionContextId":102,"payload":request.to_string()
            })
        };
        let ready = payload(
            &ui.binding,
            json!({"id":0,"name":"appearance_ready","args":{"active":true}}),
        );
        let read = payload(
            &ui.binding,
            json!({"id":1,"name":"studio_appearance","args":{"action":"state"}}),
        );
        ui.action("inactive", &read).unwrap();
        assert!(rx.try_recv().is_err());
        ui.allow_appearance = false;
        ui.action("inactive", &ready).unwrap();
        assert!(!ui.pages["inactive"].appearance);
        ui.allow_appearance = true;
        ui.action("inactive", &ready).unwrap();
        ui.action("inactive", &read).unwrap();
        assert_eq!(rx.try_recv().unwrap().ticket.scope, Scope::AppearanceRead);
        ui.pages
            .get_mut("inactive")
            .unwrap()
            .reset("replacement".into(), 20);
        ui.action("inactive", &ready).unwrap();
        assert!(!ui.pages["inactive"].appearance);
    }
}
