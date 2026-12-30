//! 原版窗口的本机导航。只有本次启动的应用主框架可用；不改 ASAR、不启用网络调试、不登记插件。
//! 仅挂载编译时确定的页面，界面消息只允许走参数检查过的本机操作，不转发任意协议命令。
mod pipe;
mod protocol;
#[cfg(feature = "storage")]
mod thread_review;
use crate::{App, Res, V, VERSION, flag, id, json, operations, performance, start_child};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufRead, BufReader, Write},
    os::windows::io::{AsRawHandle, OwnedHandle, RawHandle},
    process::{Child, Command},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
    thread,
    time::Instant,
};

pub enum Client {
    Standard(Child),
    Attached(OwnedHandle),
}
impl AsRawHandle for Client {
    fn as_raw_handle(&self) -> RawHandle {
        match self {
            Self::Standard(c) => c.as_raw_handle(),
            Self::Attached(h) => h.as_raw_handle(),
        }
    }
}
impl Client {
    pub fn wait_for_exit(&self) {
        use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};
        unsafe {
            WaitForSingleObject(self.as_raw_handle(), INFINITE);
        }
    }
}
pub fn launch(ctx: &App, cmd: &mut Command, enabled: bool) -> Res<Client> {
    let started = Instant::now();
    let allow_appearance = appearance_supported(cmd);
    // 即使系统禁用了匿名通道，也不妨碍正常使用原版客户端。成功创建后绝不再启动第二个实例。
    if enabled && let Ok(desktop) = pipe::start(ctx, cmd) {
        let app = ctx.clone();
        let pipe::Desktop {
            process,
            input,
            output,
        } = desktop;
        let _ = thread::Builder::new()
            .name("studio-navigation".into())
            .spawn(move || {
                let _ = serve(app, input, output, started, allow_appearance);
            });
        return Ok(Client::Attached(process));
    }
    start_child(cmd).map(Client::Standard)
}

fn appearance_supported(cmd: &Command) -> bool {
    cfg!(feature = "storage")
        && !cmd
            .get_args()
            .any(|arg| matches!(arg.to_str(), Some("--open-skydive" | "codex://dots")))
}

const MAX_FRAME: usize = 2 * 1024 * 1024;
const MAX_REQUEST: usize = 32 * 1024;
const MAX_RESULT: usize = 640 * 1024;
// 仅本机浅色背景的展示图需要更大的出站应答。入站参数和其他页面上限均保持原样。
const MAX_PICTURE_RESULT: usize = 4 * 1024 * 1024;
const MAX_PAGES: usize = 8;
const SIDEBAR: &str = include_str!("../../resources/sidebar.js");
fn script(
    binding: &str,
    reply: &str,
    allow_appearance: bool,
    feedback_enabled: bool,
    entry_guidance: bool,
) -> String {
    // 原版可折叠左右栏，视口不等于主内容宽度。只将宽度断点改成以 Studio 容器为准。
    let css = include_str!("../../resources/studio.css")
        .replace(":root[data-theme=\"dark\"]", ":host([data-theme=\"dark\"])")
        .replace(":root", ":host")
        .replace("@media(max-width:", "@container(max-width:")
        + "\n"
        + include_str!("../../resources/sidebar.css")
        + "\n"
        + include_str!("../../resources/sidebar-feedback.css");
    let html = include_str!("../../resources/sidebar.html").replace("__STUDIO_VERSION__", VERSION);
    let background = if allow_appearance {
        include_str!("../../resources/sidebar-appearance.css")
    } else {
        ""
    };
    let payload = json!({
        "binding":binding, "reply":reply, "css":css, "html":html, "backgroundCss":background,
        "feedbackEnabled":allow_appearance && feedback_enabled,
        "entryGuidance":allow_appearance && entry_guidance
    });
    SIDEBAR
        .replace(
            "__STUDIO_FEEDBACK__",
            include_str!("../../resources/sidebar-feedback.js"),
        )
        .replace(
            "__STUDIO_APPEARANCE__",
            include_str!("../../resources/sidebar-appearance.js"),
        )
        .replace(
            "/* STUDIO_THREAD_REVIEW */",
            include_str!("../../resources/sidebar-thread-review.js"),
        )
        .replace(
            "/* STUDIO_REVIEW_RAIL */",
            include_str!("../../resources/sidebar-review-rail.js"),
        )
        .replace("__STUDIO_PAYLOAD__", &payload.to_string())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    id: u64,
    name: String,
    args: V,
}
// 参数结构在独立通道和服务操作各检查一次。界面不能传递路径、任意目标地址或请求头。
fn permitted_feedback(args: &V) -> bool {
    let Some(map) = args.as_object() else {
        return false;
    };
    let fields = |allowed: &[&str]| {
        map.keys()
            .all(|k| k == "action" || allowed.contains(&k.as_str()))
    };
    let accepted = args["accept"] == true;
    match args["action"].as_str() {
        Some("status" | "draft" | "reviews" | "reviewDraft") => map.len() == 1,
        Some("reviewToggle") => map.len() == 2 && args["enabled"].is_boolean(),
        Some("clear" | "clearReviews") => accepted && fields(&["accept"]),
        Some("save" | "preview") => args["body"].is_string() && fields(&["kind", "title", "body"]),
        Some("send" | "export") => {
            accepted
                && args["digest"].is_string()
                && args["body"].is_string()
                && fields(&["kind", "title", "body", "digest", "accept"])
        }
        Some("diagnostics") => {
            map.len() == 2
                && args["items"].as_array().is_some_and(|list| {
                    (1..=3).contains(&list.len())
                        && list.iter().all(|item| {
                            matches!(item.as_str(), Some("version" | "performance" | "usage"))
                        })
                })
        }
        Some("lookup") => map.len() == 2 && args["code"].is_string(),
        Some("reveal") => map.len() == 2 && args["id"].is_string(),
        Some("forget") => map.len() == 3 && args["id"].is_string() && accepted,
        Some("result") => {
            map.len() == 4
                && accepted
                && args["code"].is_string()
                && matches!(args["result"].as_str(), Some("resolved" | "open"))
        }
        _ => false,
    }
}
fn decode(text: &str) -> Option<Request> {
    if text.len() > MAX_REQUEST {
        return None;
    }
    let req: Request = serde_json::from_str(text).ok()?;
    if !req.args.is_object() || req.id > 9_007_199_254_740_991 {
        return None;
    }
    if req.id == 0 {
        let ok = (matches!(req.name.as_str(), "mounted" | "suspended") && req.args == json!({}))
            || (req.name == "appearance_ready"
                && req.args["active"].is_boolean()
                && req.args.as_object()?.len() == 1)
            || (req.name == "visibility"
                && req.args["hidden"].is_boolean()
                && req.args.as_object()?.len() == 1);
        return ok.then_some(req);
    }
    if req.name == "studio_feedback" {
        return (cfg!(feature = "storage") && permitted_feedback(&req.args)).then_some(req);
    }
    #[cfg(feature = "storage")]
    if req.name == "studio_thread_review" {
        return thread_review::permitted(&req.args).then_some(req);
    }
    if req.name == "studio_glass" {
        return (cfg!(feature = "storage")
            && req.args.as_object()?.len() == 2
            && req.args["transparency"].as_u64().is_some_and(|n| n <= 100)
            && req.args["blur"].as_u64().is_some_and(|n| n <= 36))
        .then_some(req);
    }
    if req.name == "studio_appearance" {
        let allowed = cfg!(feature = "storage")
            && req.args.as_object()?.len() == 1
            && matches!(
                req.args["action"].as_str(),
                Some("state" | "choose" | "clear" | "enable" | "disable")
            );
        return allowed.then_some(req);
    }
    if !matches!(
        req.name.as_str(),
        "studio_view"
            | "studio_bind"
            | "studio_halt"
            | "studio_query"
            | "studio_check"
            | "studio_cancel"
            | "studio_rollback"
            | "studio_upgrade"
            | "studio_release_page"
            | "studio_continue"
            | "studio_open"
            | "studio_export"
            | "studio_settings_update"
            | "studio_revision"
            | "studio_route_scan"
            | "studio_probe_once"
            | "studio_clear_index"
    ) {
        return None;
    }
    Some(req)
}
struct Ticket {
    session: String,
    serial: u64,
    id: u64,
    valid: Arc<AtomicBool>,
    scope: Scope,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    Ordinary,
    AppearanceRead,
    AppearanceEdit,
    GlassEdit,
    ReturnEdit,
    EntryEdit,
    Feedback,
    ThreadReview,
}
impl Request {
    fn scope(&self) -> Scope {
        match self.name.as_str() {
            "studio_feedback" => Scope::Feedback,
            "studio_thread_review" => Scope::ThreadReview,
            "studio_glass" => Scope::GlassEdit,
            "studio_revision"
                if matches!(self.args["id"].as_str(), Some("V02" | "V03" | "F04")) =>
            {
                Scope::GlassEdit
            }
            "studio_appearance" if self.args["action"] == "state" => Scope::AppearanceRead,
            "studio_appearance" => Scope::AppearanceEdit,
            "studio_revision" if self.args["id"] == "V01" => Scope::AppearanceEdit,
            "studio_revision" if self.args["id"] == "F05" => Scope::ReturnEdit,
            "studio_revision" if self.args["id"] == "F06" => Scope::EntryEdit,
            _ => Scope::Ordinary,
        }
    }
}
struct Work {
    ticket: Ticket,
    req: Request,
}
enum Signal {
    Packet(V),
    Answer(Ticket, V),
    Closed,
}
// 重新打开只允许无参数的只读页。其他窗口撤销 F05 后，以当前设置为准。
fn reopened_view(args: &V, enabled: bool) -> Res<V> {
    let view = crate::string(&args["view"]);
    if !matches!(view, "home" | "cache" | "performance" | "settings") {
        return Err("不能直接重新打开此页。".into());
    }
    Ok(json!({"view":if enabled {view} else {"home"},"state":{"reuse":false}}))
}
// 同一次绑定或读页只取一次本机设置，不在多条路径重复读盘。
fn sidebar_flags<const N: usize>(ctx: &App, ids: [&str; N]) -> [bool; N] {
    let settings = crate::settings::original(ctx).ok();
    ids.map(|id| {
        settings
            .as_ref()
            .is_some_and(|all| crate::revisions::configured(all, id).unwrap_or(false))
    })
}
fn dispatch(ctx: &App, req: &Request) -> Res<V> {
    #[cfg(feature = "storage")]
    if req.name == "studio_thread_review" {
        return thread_review::dispatch(ctx, &req.args);
    }
    if req.name != "studio_view" {
        return operations::sidebar_call(ctx, &req.name, &req.args);
    }
    let [feedback, reopen] = sidebar_flags(ctx, ["F03", "F05"]);
    let fallback;
    let args = if req.args["reopen"] == true {
        fallback = reopened_view(&req.args, reopen)?;
        &fallback
    } else {
        &req.args
    };
    let mut value = operations::sidebar_call(ctx, &req.name, args)?;
    value["feedbackEnabled"] = json!(feedback);
    value["returnEnabled"] = json!(reopen);
    if feedback {
        let entry = crate::page::feedback_entry(args["view"] == "feedback");
        value["actions"] = json!(entry + crate::string(&value["actions"]));
    }
    if args["view"] == "settings" {
        value["revisions"] = json!(crate::page::revision_controls(ctx))
    }
    Ok(value)
}
fn workers(ctx: &App, send: &SyncSender<Signal>, read: bool) -> Res<SyncSender<Work>> {
    let (tx, rx) = mpsc::sync_channel::<Work>(8);
    let ctx = ctx.clone();
    let send = send.clone();
    thread::Builder::new().name(if read{"studio-views"}else{"studio-actions"}.into()).spawn(move||{
        for work in rx{
            let Work{ticket,req}=work;
            if !ticket.valid.load(Ordering::Acquire){continue}
            let value=std::panic::catch_unwind(||dispatch(&ctx,&req))
                .unwrap_or_else(|_|Err("本机操作未完成，请重试。".into()));
            let limit=if req.name=="studio_appearance"{MAX_PICTURE_RESULT}else{MAX_RESULT};
            let response=match value{
                Ok(data) if serde_json::to_vec(&data).is_ok_and(|v|v.len()<=limit)=>json!({"id":ticket.id,"ok":true,"data":data}),
                Ok(_)=>json!({"id":ticket.id,"ok":false,"error":"本页数据较多，请缩小范围。"}),
                Err(e)=>json!({"id":ticket.id,"ok":false,"error":e.chars().take(280).collect::<String>()}),
            };
            // 已完成的窗口偏好仍同步给其余主框架，即使发起页面已经关闭。
            if (matches!(ticket.scope, Scope::AppearanceEdit | Scope::GlassEdit | Scope::ReturnEdit | Scope::EntryEdit) || ticket.valid.load(Ordering::Acquire))
                && send.send(Signal::Answer(ticket,response)).is_err(){break}
        }
    }).map_err(|_|"无法启动 Studio 本机操作。")?;
    Ok(tx)
}
fn receive(mut input: impl BufRead, tx: &SyncSender<Signal>) {
    let mut frame = Vec::with_capacity(4096);
    let mut overflow = false;
    while let Ok(buf) = input.fill_buf() {
        if buf.is_empty() {
            break;
        }
        let end = buf.iter().position(|b| *b == 0);
        let n = end.unwrap_or(buf.len());
        if !overflow && frame.len() + n <= MAX_FRAME {
            frame.extend_from_slice(&buf[..n]);
        } else {
            overflow = true
        }
        input.consume(n + usize::from(end.is_some()));
        if end.is_some() {
            if !overflow
                && let Ok(packet) = serde_json::from_slice::<V>(&frame)
                && tx.send(Signal::Packet(packet)).is_err()
            {
                break;
            }
            frame.clear();
            if frame.capacity() > 128 * 1024 {
                frame.shrink_to(8192)
            }
            overflow = false;
        }
    }
}

fn serve(ctx: App, input: File, output: File, started: Instant, allow_appearance: bool) -> Res<()> {
    let (tx, rx) = mpsc::sync_channel(48);
    let views = workers(&ctx, &tx, true)?;
    let actions = workers(&ctx, &tx, false)?;
    let mut ui = protocol::Controller::new(ctx, output, started, views, actions, allow_appearance);
    thread::Builder::new()
        .name("studio-local-input".into())
        .spawn(move || {
            receive(BufReader::with_capacity(65536, input), &tx);
            let _ = tx.send(Signal::Closed);
        })
        .map_err(|_| "无法读取 Studio 本机操作。")?;
    ui.discover()?;
    for event in rx {
        match event {
            Signal::Closed => break,
            Signal::Packet(packet) => ui.handle(&packet)?,
            Signal::Answer(ticket, value) => ui.deliver(&ticket, value)?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
