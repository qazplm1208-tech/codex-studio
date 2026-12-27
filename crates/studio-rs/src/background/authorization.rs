//! 只有本机应用页可以选窗。模型仅获得短请求码，不获得窗口目录、原生句柄或选择接口。
//! 授权与当前进程的随机标识绑定。关闭、改选、过期或暂停后旧请求不能重用。
use crate::{
    App, Res, V, file_lock, id, json, key, millis, normalized, now, read_json, save, string,
};
use std::fs::File;
use std::path::PathBuf;

const REQUEST: i64 = 3 * 60_000;
const GRANT: i64 = 10 * 60_000;
fn dir(ctx: &App) -> PathBuf {
    ctx.store
        .join("quiet-v1")
        .join(key("instance", &normalized(&ctx.root)))
}
fn load(ctx: &App) -> Res<V> {
    let d = dir(ctx);
    crate::guard(&d)?;
    let p = d.join("gate.json");
    let mut state = if p.try_exists().map_err(|_| "无法读取后台状态。")? {
        let v = read_json(&p, 16 * 1024)?;
        if !v["paused"].is_boolean() || !v["epoch"].is_string() || !v["requests"].is_array() {
            return Err("后台状态文件异常，已停止操作。".into());
        }
        v
    } else {
        json!({"epoch":"initial","paused":false,"requests":[]})
    };
    let t = now();
    state["requests"]
        .as_array_mut()
        .unwrap()
        .retain(|x| (1..=REQUEST).contains(&(millis(&x["until"]).saturating_sub(t))));
    if !(1..=GRANT).contains(&millis(&state["grant"]["until"]).saturating_sub(t)) {
        state["grant"] = V::Null
    }
    Ok(state)
}
fn update<T>(ctx: &App, f: impl FnOnce(&mut V) -> Res<T>) -> Res<T> {
    let folder = dir(ctx);
    crate::mkdir(&folder)?;
    let _lock = file_lock(&folder.join("gate.lock"))?;
    let mut v = load(ctx)?;
    let answer = f(&mut v)?;
    save(folder.join("gate.json"), &v)?;
    Ok(answer)
}
pub(super) fn epoch(ctx: &App) -> Res<String> {
    let v = load(ctx)?;
    if v["paused"] == true {
        return Err("后台操作已暂停，请在 Studio → 电脑操作中手动恢复。".into());
    }
    Ok(string(&v["epoch"]).to_owned())
}
pub(super) fn web_lease(ctx: &App, session: &str) -> Res<File> {
    let d = dir(ctx);
    crate::mkdir(&d)?;
    file_lock(&d.join(format!("web-{session}.active")))
}
pub(super) fn check(ctx: &App, epoch_start: &str, web: bool) -> Res<()> {
    if epoch(ctx)? != epoch_start {
        return Err("用户已停止本次后台会话，之前的控件引用已失效。".into());
    }
    if ctx.config()?[if web {
        "backgroundWeb"
    } else {
        "backgroundControls"
    }] != true
    {
        return Err("对应的后台功能已关闭。".into());
    }
    Ok(())
}
fn grant_for(state: &V, session: &str) -> bool {
    state["paused"] == false && state["grant"]["session"] == session
}
pub(super) fn pending(ctx: &App, session: &str) -> bool {
    load(ctx).is_ok_and(|v| {
        grant_for(&v, session)
            || v["requests"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["session"] == session)
    })
}
pub(super) fn acquire(ctx: &App, session: &str) -> Res<V> {
    let state = load(ctx)?;
    if grant_for(&state, session) {
        return Ok(state["grant"].clone());
    }
    let code = update(ctx, |v| {
        if v["paused"] != false {
            return Err("后台操作已暂停。".into());
        }
        let queue = v["requests"].as_array_mut().unwrap();
        if let Some(x) = queue.iter().find(|q| q["session"] == session) {
            return Ok(x["code"].clone());
        }
        if queue.len() >= 8 {
            return Err("等待选窗的请求已满，请稍后再试。".into());
        }
        let code = &id()[..8];
        queue.push(json!({"session":session,"code":code,"until":now()+REQUEST}));
        Ok(json!(code))
    })?;
    Err(format!(
        "等待用户选窗，未访问桌面。请在 3 分钟内打开 Studio → 电脑操作，核对请求码 {} 并选择窗口。用户选好后再 read。",
        string(&code)
    ))
}
pub(super) fn current(ctx: &App, grant: &V, write: bool) -> Res<()> {
    let state = load(ctx)?;
    if !grant_for(&state, string(&grant["session"])) || &state["grant"] != grant {
        return Err("窗口授权已过期、撤销或更换，请重新读取。".into());
    }
    if write && grant["interact"] != true {
        return Err("此窗口只允许读取，未执行交互。".into());
    }
    Ok(())
}
pub(super) fn clear(ctx: &App, session: &str) -> Res<()> {
    let v = load(ctx)?;
    if !grant_for(&v, session)
        && !v["requests"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["session"] == session)
    {
        return Ok(());
    }
    update(ctx, |state| {
        if grant_for(state, session) {
            state["grant"] = V::Null
        }
        state["requests"]
            .as_array_mut()
            .unwrap()
            .retain(|r| r["session"] != session);
        Ok(())
    })
}
pub(crate) fn control(ctx: &App, a: &V) -> Res<V> {
    if a["accept"] != true {
        return Err("请确认本次后台操作。".into());
    }
    update(ctx, |v| {
        let notice = match string(&a["mode"]) {
            "pause" | "resume" => {
                let pause = a["mode"] == "pause";
                *v = json!({"paused":pause,"epoch":id(),"requests":[]});
                if pause {
                    "已停止接收操作，撤销所有授权。正在进行的单步可能已生效。"
                } else {
                    "后台操作已恢复，窗口需重新授权。"
                }
            }
            "revoke" => {
                v["grant"] = V::Null;
                v["requests"] = json!([]);
                "已撤销窗口授权并清空待选请求。"
            }
            _ => return Err("请选择暂停、恢复或撤销。".into()),
        };
        Ok(json!({"notice":notice}))
    })
}
fn request<'a>(v: &'a V, code: &V) -> Res<&'a V> {
    if v["paused"] != false || !crate::hex_id(string(code), 8, 8) {
        return Err("请先核对待授权请求。".into());
    }
    v["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["code"] == *code)
        .ok_or_else(|| "请求已过期或已处理，请重新请求。".into())
}
pub(crate) fn bind(ctx: &App, a: &V) -> Res<V> {
    if a["accept"] != true
        || !a["interact"].is_boolean()
        || ctx.config()?["backgroundControls"] != true
    {
        return Err("请先开启窗口控件并确认授权。".into());
    }
    update(ctx, |v| {
        let req = request(v, &a["code"])?;
        let window = super::native::choose(string(&a["target"]))?;
        v["grant"] = json!({"session":req["session"],"code":req["code"],"window":window,"nonce":id(),"interact":a["interact"],"until":now()+GRANT});
        v["requests"]
            .as_array_mut()
            .unwrap()
            .retain(|r| r["code"] != a["code"]);
        Ok(json!({"notice":"已授权这一个窗口，最长 10 分钟。可随时撤销。"}))
    })
}
pub(crate) fn status(ctx: &App, choose: &V) -> Res<V> {
    let mut v = load(ctx)?;
    let list = if !string(choose).is_empty() && ctx.config()?["backgroundControls"] == true {
        request(&v, choose)?;
        super::native::options()
    } else {
        Vec::new()
    };
    let web_count = std::fs::read_dir(dir(ctx))
        .into_iter()
        .flatten()
        .flatten()
        .take(96)
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with("web-") && n.ends_with(".active"))
        })
        .count();
    v["web"] = json!(web_count);
    v["edge"] = json!(super::pipe::program().is_some());
    v["options"] = json!(list);
    Ok(v)
}
