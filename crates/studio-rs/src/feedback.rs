//! 仅允许原版侧栏发起的反馈操作。不能读取调用方指定的路径、地址、响应头或身份字段。
mod content;
mod export;
// 采集端和读取端共用固定格式；宿主不编入任何模型可调用的评分入口。
#[allow(dead_code)]
mod review_store;
mod reviews;
mod storage;
#[cfg(test)]
mod tests;
use crate::{
    App, Res, V, VERSION, digest, id, json, now, official, performance, revisions, string, usage,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use content::Letter;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};
use storage::Receipt;
use studio_release::feedback::{self as service, Action};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};

// 只在托管站点完成公开匿名收件和管理权限验证后切换。用户配置、环境变量不能指定地址。
const PUBLISHED: bool = !cfg!(test);
const PRODUCT: &str = "studio";
const OFFLINE: &str = "尚未配置可用的反馈服务，内容留在本机，未发送。";
const INVALID: &str = "不支持的反馈操作或参数。";
const UNSENT: &str = "没有收到服务确认。保留查询码后，可手动查询或重新提交同一份内容。";
const PREVIEW: &str = "内容已变化或预览已过期，请重新核对。";
const ISSUE: &str = "https://github.com/qazplm1208-tech/codex-studio/issues/";
const AGE: Duration = Duration::from_secs(15 * 60);
pub(crate) fn expire_tickets(ctx: &App) {
    let _ = review_store::invalidate(&ctx.live());
}
static PREVIEWS: LazyLock<Mutex<HashMap<String, Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
type Post<'a> = dyn Fn(Action, &[u8]) -> Res<(u16, Vec<u8>)> + 'a;

fn fields(a: &V, allowed: &[&str]) -> Res<()> {
    if !a.as_object().is_some_and(|map| {
        map.keys()
            .all(|k| k == "action" || allowed.contains(&k.as_str()))
    }) {
        return Err(INVALID.into());
    }
    Ok(())
}
fn confirmed(a: &V) -> Res<()> {
    if a["accept"] != true {
        return Err("请先确认本次反馈操作。".into());
    }
    Ok(())
}
fn preview(ctx: &App, a: &V, service: &str) -> Res<V> {
    fields(a, &["kind", "title", "body"])?;
    let raw = Letter::parse(a)?;
    let visible = raw.display()?;
    let blocked = visible.blocked() || visible.display()? != visible;
    let key = visible.digest(service);
    if !blocked {
        let mut seen = PREVIEWS.lock().map_err(|_| PREVIEW)?;
        seen.retain(|_, at| at.elapsed() <= AGE);
        if seen.len() >= 64 {
            if let Some(oldest) = seen
                .iter()
                .min_by_key(|(_, at)| **at)
                .map(|(key, _)| key.clone())
            {
                seen.remove(&oldest);
            }
        }
        seen.insert(scope(ctx, &key), Instant::now());
    }
    let note = if blocked {
        "内容仍可能含敏感材料或无有效描述，暂不能发送或导出，请先修改。"
    } else if raw.body != visible.body || !raw.title.is_empty() && raw.title != visible.title {
        "已在本机隐藏部分敏感信息，请核对以下预览。"
    } else {
        "请核对这份内容。不会自动附带聊天、截图或日志。"
    };
    Ok(
        json!({"kind":visible.kind,"title":visible.title,"body":visible.body,
        "markdown":visible.markdown(),"digest":key,"blocked":blocked,"notice":note,
        "configured":!service.is_empty(),"serviceLabel":service,"product":PRODUCT}),
    )
}
fn scope(ctx: &App, key: &str) -> String {
    digest(format!(
        "{}\0{key}",
        crate::normalized(&storage::directory(ctx))
    ))
}
fn approved(ctx: &App, a: &V, service: &str) -> Res<(Letter, String)> {
    fields(a, &["kind", "title", "body", "digest", "accept"])?;
    confirmed(a)?;
    let value = Letter::parse(a)?;
    let hash = value.digest(service);
    if value.blocked()
        || value.display()? != value
        || string(&a["digest"]) != hash
        || a["body"] != value.body
        || a["title"] != value.title
        || a["kind"] != value.kind
        || !PREVIEWS.lock().is_ok_and(|mut set| {
            set.retain(|_, at| at.elapsed() <= AGE);
            set.contains_key(&scope(ctx, &hash))
        })
    {
        return Err(PREVIEW.into());
    }
    Ok((value, hash))
}
fn generate() -> Res<String> {
    let mut bytes = [0u8; 32];
    if unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    } < 0
    {
        return Err("无法创建查询码，未提交。".into());
    }
    Ok(format!("FB1-{}", URL_SAFE_NO_PAD.encode(bytes)))
}
fn valid_code(raw: &str) -> bool {
    raw.len() == 47
        && raw.strip_prefix("FB1-").is_some_and(|body| {
            URL_SAFE_NO_PAD.decode(body).is_ok_and(|bytes| {
                bytes.len() == 32
                    && bytes.iter().any(|n| *n != bytes[0])
                    && URL_SAFE_NO_PAD.encode(&bytes) == body
            })
        })
}
fn valid_id(id: &str) -> bool {
    id.strip_prefix("CS-").is_some_and(|body| {
        body.len() == 16
            && body
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}
fn request(post: &Post, action: Action, mut payload: V) -> Res<V> {
    // 共享站点按产品收件。应用固定使用 Studio，页面不能指定或改投其他产品。
    payload
        .as_object_mut()
        .ok_or(INVALID)?
        .insert("product".into(), json!(PRODUCT));
    let raw = serde_json::to_vec(&payload).map_err(|_| INVALID)?;
    if raw.len() > 24576 {
        return Err("请缩短反馈内容后重试。".into());
    }
    let (status, body) = post(action, &raw).map_err(|_| UNSENT)?;
    if !matches!(status, 200 | 201) {
        return Err(match status {
            404 => "没有找到 Studio 反馈，请核对产品、查询码或留存期。",
            409 => "反馈内容或状态已经变化，请重新核对。",
            413 => "文字过长，请缩短反馈后重试。",
            422 => "服务检测到可能的敏感信息，请先删除相关字段再预览。",
            429 => "提交或查询过于频繁，请稍后手动重试。",
            _ => UNSENT,
        }
        .into());
    }
    if body.len() > 8192 {
        return Err(UNSENT.into());
    }
    let v: V = serde_json::from_slice(&body).map_err(|_| UNSENT)?;
    if v["ok"] != true
        || v["product"] != PRODUCT
        || !valid_id(string(&v["id"]))
        || !matches!(
            string(&v["status"]),
            "received" | "reviewing" | "working" | "resolved" | "open" | "closed"
        )
        || !v["updatedAt"]
            .as_i64()
            .is_some_and(|n| (1..(1i64 << 53)).contains(&n))
        || !v["message"]
            .as_str()
            .is_some_and(|m| m.chars().count() <= 500 && !m.contains("FB1-"))
    {
        return Err(UNSENT.into());
    }
    let mut data = json!({"id":v["id"],"product":PRODUCT,"status":v["status"],"message":v["message"],"updatedAt":v["updatedAt"]});
    if let Some(link) = v.get("issueUrl") {
        let valid = string(link).strip_prefix(ISSUE).is_some_and(|n| {
            n.len() <= 10
                && !n.is_empty()
                && !n.starts_with('0')
                && n.bytes().all(|c| c.is_ascii_digit())
        });
        if !valid {
            return Err(UNSENT.into());
        }
        data["issueUrl"] = link.clone()
    }
    Ok(data)
}
fn send(ctx: &App, post: &Post, letter: Letter, hash: String) -> Res<V> {
    // 先落盘随机凭码，避免服务已收件而本机断线时重复创建。只有用户再次确认后才重新发送。
    let receipt = storage::edit(ctx, |state| {
        if let Some(saved) = state.receipts.iter().rev().find(|r| r.digest == hash) {
            return Ok(saved.clone());
        }
        let pending = Receipt {
            id: format!("LOCAL-{}", &id()[..16]),
            code: generate()?,
            digest: hash,
            at: now(),
            status: "pending".into(),
        };
        state.receipts.push(pending.clone());
        Ok(pending)
    })?;
    if receipt.status != "pending" {
        return Ok(
            json!({"sent":true,"product":PRODUCT,"id":receipt.id,"status":receipt.status,"code":receipt.code,"notice":"这份反馈先前已提交，未重复发送。"}),
        );
    }
    let mut result = match request(
        post,
        Action::Send,
        json!({
            "kind":letter.kind,"title":letter.title,"body":letter.body,"code":receipt.code,"accept":true,
        }),
    ) {
        Ok(data) => data,
        Err(reason) => {
            return Ok(json!({"sent":false,"pending":true,"id":receipt.id,"notice":reason}));
        }
    };
    let updated = remember(ctx, &receipt.code, &result);
    result["sent"] = V::Bool(true);
    result["code"] = json!(receipt.code);
    result["notice"] = json!(if updated.is_ok() {
        "服务已收到反馈。请妥善保存查询码。"
    } else {
        "服务已收件，但没有更新本机凭条，请立即保存查询码。"
    });
    Ok(result)
}
fn remember(ctx: &App, code: &str, status: &V) -> Res<()> {
    storage::edit(ctx, |state| {
        let saved = state
            .receipts
            .iter_mut()
            .find(|r| r.code == code)
            .ok_or("本机未保存该查询码。")?;
        if saved.status != "pending" && saved.id != status["id"] {
            return Err(UNSENT.into());
        }
        saved.id = string(&status["id"]).to_owned();
        saved.status = string(&status["status"]).to_owned();
        Ok(())
    })
}
fn diagnostic(ctx: &App, a: &V) -> Res<V> {
    fields(a, &["items"])?;
    let parts = a["items"]
        .as_array()
        .filter(|items| items.len() <= 3)
        .ok_or(INVALID)?;
    let mut lines = Vec::new();
    for (i, item) in parts.iter().enumerate() {
        if parts[..i].contains(item) {
            return Err(INVALID.into());
        }
        let value = match item.as_str() {
            Some("version") => {
                let gui = official::info(ctx);
                format!(
                    "版本：Studio {VERSION} · 固定引擎 0.177.4 · 官方窗口 {}",
                    gui["version"].as_str().unwrap_or("未记录")
                )
            }
            Some("performance") => {
                let value = performance::read(ctx)?;
                if !value["latest"].is_object() || value["stale"] == true {
                    "性能：暂无近期样本".into()
                } else {
                    let mem = value["latest"]["total"]["private"].as_u64().unwrap_or(0);
                    let cpu = value["latest"]["cpu"]
                        .as_f64()
                        .map_or_else(|| "暂无".to_owned(), |v| format!("{v:.2}%"));
                    format!(
                        "性能：专用工作集 {:.1} MiB · CPU {cpu}",
                        mem as f64 / 1048576.0
                    )
                }
            }
            Some("usage") => {
                let data = usage::collect(
                    ctx,
                    &json!({"mode":"native","period":"today","brief":true}),
                    true,
                )?;
                let t = &data["总计"];
                let count = |field: &str| t[field].as_u64().unwrap_or(0);
                let cached = if count("缺少缓存读数") > 0 {
                    "读数不完整".to_owned()
                } else {
                    count("缓存读取").to_string()
                };
                format!(
                    "今日 Studio 本机计数：{} 条响应 · 输入 {} · 缓存读取 {cached} · 输出 {}",
                    count("请求"),
                    count("输入"),
                    count("输出")
                )
            }
            _ => return Err(INVALID.into()),
        };
        lines.push(value);
    }
    Ok(json!({"text":lines.join("\n")}))
}

fn process(ctx: &App, a: &V, service: &str, post: &Post) -> Res<V> {
    let op = string(&a["action"]);
    let configured = !service.is_empty();
    let enabled = revisions::enabled(ctx, "F03");
    if !enabled {
        if op == "status" {
            return Ok(
                json!({"enabled":false,"configured":false,"receipts":[],"hasDraft":false,"serviceLabel":""}),
            );
        }
        return Err("反馈入口已关闭，可在分项回退中恢复。".into());
    }
    match op {
        "reviews" | "reviewToggle" | "reviewDraft" | "clearReviews" => reviews::action(ctx, a),
        "status" => {
            fields(a, &[])?;
            let state = storage::read(ctx)?;
            Ok(
                json!({"enabled":true,"configured":configured,"product":PRODUCT,"serviceLabel":service,"receipts":state.visible(),"hasDraft":state.draft.is_some()}),
            )
        }
        "draft" => {
            fields(a, &[])?;
            Ok(storage::read(ctx)?
                .draft
                .map_or(json!({"empty":true}), |v| json!(v)))
        }
        "save" => {
            fields(a, &["kind", "title", "body"])?;
            let draft = Letter::parse(a)?;
            storage::edit(ctx, |s| {
                s.draft = Some(draft);
                Ok(json!({"saved":true,"notice":"草稿已在本机加密保存，未发送。"}))
            })
        }
        "clear" => {
            fields(a, &["accept"])?;
            confirmed(a)?;
            storage::edit(ctx, |s| {
                s.draft = None;
                Ok(json!({"cleared":true,"notice":"已清除本机草稿。"}))
            })
        }
        "preview" => preview(ctx, a, service),
        "diagnostics" => diagnostic(ctx, a),
        "send" | "export" => {
            let (letter, hash) = approved(ctx, a, service)?;
            if op == "export" {
                return export::save(&letter.markdown());
            }
            if !configured {
                return Ok(json!({"sent":false,"configured":false,"notice":OFFLINE}));
            }
            send(ctx, post, letter, hash)
        }
        "reveal" | "forget" => {
            let local = string(&a["id"]);
            if op == "reveal" {
                fields(a, &["id"])?;
                let state = storage::read(ctx)?;
                let saved = state
                    .receipts
                    .iter()
                    .find(|r| r.id == local)
                    .ok_or("没有找到本机凭条。")?;
                return Ok(json!({"id":local,"code":saved.code}));
            }
            fields(a, &["id", "accept"])?;
            confirmed(a)?;
            storage::edit(ctx, |state| {
                let index = state
                    .receipts
                    .iter()
                    .position(|r| r.id == local)
                    .ok_or("没有找到本机凭条。")?;
                state.receipts.remove(index);
                Ok(
                    json!({"forgotten":true,"id":local,"notice":"已移除本机查询码，不影响服务记录。"}),
                )
            })
        }
        "lookup" | "result" => {
            if !configured {
                return Err(OFFLINE.into());
            }
            let code = string(&a["code"]).trim();
            if !valid_code(code) {
                return Err("请输入完整的反馈查询码。".into());
            }
            let result = if op == "lookup" {
                fields(a, &["code"])?;
                request(post, Action::Lookup, json!({"code":code}))?
            } else {
                fields(a, &["code", "result", "accept"])?;
                confirmed(a)?;
                if !matches!(string(&a["result"]), "resolved" | "open") {
                    return Err(INVALID.into());
                }
                request(
                    post,
                    Action::Result,
                    json!({"code":code,"result":a["result"],"accept":true}),
                )?
            };
            if storage::read(ctx).is_ok_and(|s| s.receipts.iter().any(|r| r.code == code)) {
                let _ = remember(ctx, code, &result);
            }
            Ok(result)
        }
        _ => Err(INVALID.into()),
    }
}
fn sidebar_via(ctx: &App, a: &V, service: &str, post: &Post) -> Res<V> {
    let allowed = revisions::enabled(ctx, "N01");
    let mut data = process(ctx, a, if allowed { service } else { "" }, post)?;
    if !allowed && matches!(string(&a["action"]), "status" | "preview" | "send") {
        data["networkDisabled"] = V::Bool(true);
        if a["action"] == "send" {
            data["notice"] = json!("反馈联网已关闭，未发送。你可以保存本机草稿或导出。");
        }
    }
    Ok(data)
}
pub(crate) fn sidebar(ctx: &App, a: &V) -> Res<V> {
    sidebar_via(
        ctx,
        a,
        if PUBLISHED { service::HOST } else { "" },
        &service::post,
    )
}
