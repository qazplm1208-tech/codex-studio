//! MCP Apps 走父进程的标准管道。协议探活不排队，统计读取不会卡住设置或取消按钮。
use crate::{App, Res, V, VERSION, json, memory, monitor, now, operations, page, settings, string};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    collections::HashMap,
    io::{self, BufRead, Write},
    sync::{
        Arc, Mutex, Once,
        mpsc::{self, SyncSender},
    },
    thread,
    time::Duration,
};
const MIME: &str = "text/html;profile=mcp-app";
const MAX_INPUT: usize = 32768;
const MAX_RESULT: usize = 640 * 1024;
fn info() -> V {
    let icon = STANDARD.encode(include_bytes!(
        "../../../desktop/resources/app/studio/registry/plugins/codex-studio/assets/studio.svg"
    ));
    json!({"name":"codex-studio","title":"Codex Studio","version":VERSION,
 "description":"本机用量、路由检测、缓存诊断、任务续接与版本管理",
 "icons":[{"mimeType":"image/svg+xml","sizes":["any"],"src":format!("data:image/svg+xml;base64,{icon}")}]})
}
fn failure(id: &V, code: i64, msg: &str) -> V {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":msg}})
}
fn answer(id: &V, result: V) -> V {
    let mut packet = json!({"jsonrpc":"2.0","id":id});
    packet["result"] = result;
    packet
}
fn rejected(id: &V, msg: &str) -> V {
    let content = if msg
        .chars()
        .next()
        .is_some_and(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
    {
        msg.chars().take(180).collect::<String>()
    } else {
        "本机操作未完成，请检查设置和文件状态。".into()
    };
    answer(
        id,
        json!({"isError":true,"content":[{"type":"text","text":content}]}),
    )
}
fn tool(ctx: &App, req: &V) -> V {
    let id = &req["id"];
    let p = &req["params"];
    let empty = json!({});
    let args = p
        .get("arguments")
        .filter(|v| !v.is_null())
        .unwrap_or(&empty);
    match operations::call(ctx, string(&p["name"]), args) {
        Ok(v) => {
            let mut result = json!({"content":[]});
            result["structuredContent"] = v;
            answer(id, result)
        }
        Err(e) => rejected(id, &e),
    }
}
fn service(req: &V) -> V {
    let spec = json!({"readTool":"studio_settings_read","updateTool":"studio_settings_update"});
    let id = &req["id"];
    let p = &req["params"];
    let result = match string(&req["method"]) {
        "initialize" => {
            let v = match string(&p["protocolVersion"]) {
                s @ ("2025-11-25" | "2025-06-18" | "2025-03-26" | "2024-11-05") => s,
                _ => "2025-11-25",
            };
            json!({"protocolVersion":v,"serverInfo":info(),"capabilities":{"tools":{},"resources":{},"experimental":{"openai/settings":spec}}})
        }
        "server/discover" => {
            json!({"resultType":"complete","ttlMs":0,"cacheScope":"private","supportedVersions":["2026-07-28"],
 "_meta":{"io.modelcontextprotocol/serverInfo":info()},"capabilities":{"tools":{},"resources":{},"extensions":{"openai/settings":spec}}})
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools":&*settings::TOOLS}),
        "resources/list" => {
            json!({"resources":[{"uri":settings::uri(),"name":"studio-workspace","title":"Codex Studio","mimeType":MIME,"description":"Studio 本机用量和维护"}]})
        }
        "resources/templates/list" => json!({"resourceTemplates":[]}),
        "resources/read" => {
            let uri = settings::uri();
            if p["uri"] != uri {
                return failure(id, -32002, "未找到该本机资源。");
            }
            json!({"contents":[{"uri":uri,"mimeType":MIME,"text":page::document(),"_meta":{"ui":{"prefersBorder":false,"csp":{"connectDomains":[],"resourceDomains":[]}}}}]})
        }
        _ => return failure(id, -32601, "未提供此方法。"),
    };
    answer(id, result)
}
fn write_frame(v: &V) -> bool {
    let Ok(mut data) = serde_json::to_vec(&v) else {
        return false;
    };
    if data.len() > MAX_RESULT {
        data = rejected(&v["id"], "结果较多，请缩短查询日期。")
            .to_string()
            .into_bytes();
    }
    data.push(b'\n');
    let mut stream = io::stdout().lock();
    stream.write_all(&data).and_then(|_| stream.flush()).is_ok()
}
// 对过长行清空缓冲并丢弃剩余字节，下一条请求仍能正常解析。
fn line(r: &mut impl BufRead, b: &mut Vec<u8>) -> io::Result<bool> {
    b.clear();
    loop {
        let bytes = r.fill_buf()?;
        if bytes.is_empty() {
            return Ok(!b.is_empty());
        }
        let end = memchr::memchr(b'\n', bytes);
        let n = end.unwrap_or(bytes.len());
        if b.len() + n > MAX_INPUT {
            r.consume(n + usize::from(end.is_some()));
            if end.is_none() {
                r.skip_until(b'\n')?;
            }
            b.clear();
            return Ok(true);
        }
        b.extend_from_slice(&bytes[..n]);
        r.consume(n + usize::from(end.is_some()));
        if end.is_some() {
            return Ok(true);
        }
    }
}
/// Rust 首选窗口没有常驻的桌面插件进程，复用同一个有跨窗口互斥与额度保护的统计时钟。
pub fn start_desktop_clock(ctx: App) {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(move || start_clock(ctx));
}
fn start_clock(ctx: App) {
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(9500));
        let mut hidden = false;
        loop {
            monitor::release_view();
            let _ = monitor::periodic(&ctx, now());
            let _ = memory::tick(&ctx, &mut hidden);
            thread::sleep(Duration::from_secs(60))
        }
    });
}
// 报表和归档检索单独串行；设置、取消等轻操作不会排在长查询、导出或订阅请求之后。
// 按需建线程。队列、等候同一份结果的请求数均有明确上界，不启动额外进程。
fn lane(v: &V) -> (usize, bool) {
    let args = &v["params"]["arguments"];
    match string(&v["params"]["name"]) {
        "studio_view"
            if matches!(
                string(&args["view"]),
                "home" | "routes" | "cache" | "resume"
            ) =>
        {
            (1, true)
        }
        "studio_query" if matches!(string(&args["view"]), "usage" | "tasks" | "preview") => {
            (1, true)
        }
        "studio_route_read" => (1, true),
        "studio_route_scan" | "studio_clear_index" => (1, false),
        "studio_probe_once" | "studio_export" | "studio_open" | "studio_continue" => (2, false),
        "studio_query" if args["view"] == "verify" => (2, true),
        _ => (0, false),
    }
}
type Shared = Arc<Mutex<HashMap<String, Vec<V>>>>;
struct Worker {
    tx: SyncSender<(V, String)>,
    wait: Shared,
    handle: thread::JoinHandle<()>,
}
impl Worker {
    fn new(ctx: &App) -> Self {
        let (tx, rx) = mpsc::sync_channel::<(V, String)>(8);
        let wait: Shared = Arc::default();
        let joined = wait.clone();
        let app = ctx.clone();
        let handle = thread::spawn(move || {
            while let Ok((req, key)) = rx.recv() {
                let mut frame = std::panic::catch_unwind(|| tool(&app, &req))
                    .unwrap_or_else(|_| rejected(&req["id"], "本机操作未完成，请刷新后重试。"));
                let others = if key.is_empty() {
                    None
                } else {
                    joined
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&key)
                };
                if !write_frame(&frame) {
                    break;
                }
                for id in others.into_iter().flatten() {
                    frame["id"] = id;
                    if !write_frame(&frame) {
                        return;
                    }
                }
            }
        });
        Self { tx, wait, handle }
    }
    fn submit(&self, req: V, share: bool) -> bool {
        let mut key = String::new();
        if share {
            key = crate::digest(format!(
                "{}/{}",
                req["params"]["name"], req["params"]["arguments"]
            ));
            let mut pending = self.wait.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(ids) = pending.get_mut(&key) {
                if ids.len() >= 8 {
                    return write_frame(&rejected(&req["id"], "已有多份相同查询，稍后再试。"));
                }
                ids.push(req["id"].clone());
                return true;
            }
            pending.insert(key.clone(), Vec::new());
        }
        if let Err(e) = self.tx.try_send((req, key)) {
            let (v, k) = match e {
                mpsc::TrySendError::Full(v) | mpsc::TrySendError::Disconnected(v) => v,
            };
            if !k.is_empty() {
                self.wait
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&k);
            }
            return write_frame(&rejected(&v["id"], "本机请求太多，请稍后再试。"));
        }
        true
    }
    fn finish(self) {
        drop(self.tx);
        let _ = self.handle.join();
    }
}
pub fn serve(ctx: &App) -> Res<()> {
    let mut input = io::stdin().lock();
    let mut buf = Vec::with_capacity(8192);
    let clock = Once::new();
    let mut pool: [Option<Worker>; 3] = [None, None, None];
    while line(&mut input, &mut buf).map_err(|_| "本机工具连接无法读取。")? {
        if buf.is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_slice::<V>(&buf) else {
            if !write_frame(&failure(&V::Null, -32700, "无法解析本机工具消息。")) {
                break;
            }
            continue;
        };
        if !req.is_object() || !matches!(req.get("id"), Some(V::String(_) | V::Number(_) | V::Null))
        {
            continue;
        }
        match string(&req["method"]) {
            "tools/call" => {
                let (i, share) = lane(&req);
                if !pool[i]
                    .get_or_insert_with(|| Worker::new(ctx))
                    .submit(req, share)
                {
                    break;
                }
                continue;
            }
            "initialize" | "server/discover" => clock.call_once(|| start_clock(ctx.clone())),
            _ => (),
        }
        if !write_frame(&service(&req)) {
            break;
        }
    }
    for worker in pool.into_iter().flatten() {
        worker.finish()
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn negotiation() {
        for ver in ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"] {
            let out = service(
                &json!({"method":"initialize","params":{"protocolVersion":ver},"id":"测试"}),
            );
            assert_eq!(out["result"]["protocolVersion"], ver);
            assert_eq!(out["id"], "测试")
        }
        assert_eq!(
            service(&json!({"method":"server/discover","id":2}))["result"]["capabilities"]["extensions"]
                ["openai/settings"]["readTool"],
            "studio_settings_read"
        );
        assert_eq!(
            service(&json!({"method":"resources/read","params":{"uri":"file:///no"},"id":3}))["error"]
                ["code"],
            -32002
        );
    }
    #[test]
    fn large_line() {
        let mut bytes = vec![1; MAX_INPUT * 3];
        bytes.extend_from_slice(b"\nnext\n");
        let mut r = io::BufReader::with_capacity(137, &bytes[..]);
        let mut b = vec![];
        assert!(line(&mut r, &mut b).unwrap());
        assert!(b.is_empty());
        assert!(line(&mut r, &mut b).unwrap());
        assert_eq!(&b, b"next");
    }
}
