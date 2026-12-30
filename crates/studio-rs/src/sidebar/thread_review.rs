//! 仅原版侧边栏的受信任脚本可修改当前右键会话。设置不走模型工具或对外的命令行。
use crate::{App, Res, V, guard, history, json, mkdir, plain, revisions, save, string};
use crate::review_gate as gate;
use std::fs::{self, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;

const INVALID: &str = "请从本地 Codex 会话的右键菜单操作。";
const STALE: &str = "该会话的审查设置已经变化，请重新打开菜单核对。";
const REQUIRED: &str = "请先在 Studio 设置中开启补丁改动保护 B27 和高影响命令保护 B28。";
const BUSY: &str = "另一项审查设置正在保存，请稍后重新打开菜单。";

fn valid_version(value: &str) -> bool {
    if value == "off" { return true; }
    let Some(nonce) = value.strip_prefix("review:") else { return false };
    nonce.len() == 32 && nonce.bytes().all(|n| n.is_ascii_hexdigit() && !n.is_ascii_uppercase())
}

pub(super) fn permitted(a: &V) -> bool {
    let Some(obj) = a.as_object() else { return false };
    if !gate::canonical(string(&a["thread"])) { return false; }
    match string(&a["action"]) {
        "status" => obj.len() == 2,
        "set" => obj.len() == 5
            && a["accept"] == true
            && valid_version(string(&a["revision"]))
            && matches!(string(&a["mode"]), "direct" | "patch" | "user" | "agent"),
        _ => false,
    }
}

// 只按主键验证存在和来源，不查询标题、预览、会话正文或历史文件路径。
fn local_codex(ctx:&App, thread:&str) -> Res<()> {
    guard(&ctx.sqlite)?;
    let db=history::open_ro(&ctx.sqlite.join("state_5.sqlite"))?;
    let mut predicate=String::from("id=?1 AND source IN ('cli','vscode','exec')");
    for (column,test) in [("archived"," AND archived=0"),
        ("attached_thread_parent_id"," AND attached_thread_parent_id IS NULL")] {
        let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('threads') WHERE name=?1)",
            [column], |r|r.get(0)).map_err(|_|INVALID)?;
        if present {predicate.push_str(test);}
    }
    let ok:bool = db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM threads WHERE {predicate})"),
        [thread], |r| r.get(0)).map_err(|_| INVALID)?;
    if !ok {return Err(INVALID.into());}
    Ok(())
}

fn status(thread: &str, data: &gate::Choices, available: bool) -> V {
    let mode = match data.scope.as_deref() {
        Some(s) if s.starts_with("user:") => "user",
        Some(_) => "agent",
        None if data.review.is_some() => "patch",
        None => "direct",
    };
    let mut reply = json!({"thread":thread,"mode":mode,
        "revision":data.version("review"),"available":available});
    if !available { reply["notice"] = json!(REQUIRED); }
    reply
}

pub(super) fn dispatch(ctx: &App, a: &V) -> Res<V> {
    if !permitted(a) { return Err(INVALID.into()); }
    let thread = string(&a["thread"]);
    local_codex(ctx, thread)?;
    let home = ctx.live();
    let all = crate::settings::original(ctx)?;
    let available = revisions::configured(&all,"B27")? && revisions::configured(&all,"B28")?;
    if a["action"] == "status" {
        return Ok(status(thread, &gate::current(&home,thread)?, available));
    }
    let mode = string(&a["mode"]);
    if mode != "direct" && !available { return Err(REQUIRED.into()); }
    let (file,_) = gate::location(&home,thread)?;
    let dir = file.parent().ok_or(INVALID)?;
    if mode == "direct" && a["revision"] == "off" {
        let data = gate::current(&home,thread)?;
        if data.review.is_some() { return Err(STALE.into()); }
        return Ok(status(thread, &data, available));
    }
    mkdir(dir)?;
    // 一次提交切换整套规则，两个窗口只有第一个持有当前版本的操作可以写入。
    let key = dir.join("writer.lock");
    if key.exists() && !plain(&key) { return Err(BUSY.into()); }
    let _writer = OpenOptions::new().read(true).write(true).create(true)
        .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(0).open(&key).map_err(|_| BUSY)?;
    let mut state = gate::current(&home, thread)?;
    if state.version("review") != string(&a["revision"]) { return Err(STALE.into()); }
    if status(thread,&state,available)["mode"] == mode {
        return Ok(status(thread,&state,available));
    }
    let fresh = |prefix: &str| format!("{prefix}:{}",uuid::Uuid::new_v4().simple());
    state.review = (mode != "direct").then(|| fresh("review"));
    state.scope = matches!(mode, "user" | "agent").then(|| fresh(mode));
    if state.review.is_none() {
        // 只回收这一条已核对身份的本机偏好，不删除聊天或历史中的任何内容。
        if !plain(&file) { return Err(STALE.into()); }
        fs::remove_file(&file).map_err(|_| "本次关闭未保存，请重新打开菜单确认。")?;
    } else {
        save(&file,&serde_json::to_value(&state).map_err(|_| INVALID)?)?;
    }
    let stored = gate::current(&home, thread)?;
    if state.review != stored.review || state.scope != stored.scope { return Err(STALE.into()); }
    Ok(status(thread, &stored, available))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sidebar::{Scope,decode};
    use rusqlite::Connection;
    use std::path::PathBuf;
    const A:&str = "019be2f1-8811-7777-8888-000000000001";
    const B:&str = "019be2f1-8811-7777-8888-000000000002";
    const CHAT:&str = "019be2f1-8811-7777-8888-000000000003";
    const OLD:&str = "019be2f1-8811-7777-8888-000000000004";
    const CHILD:&str = "019be2f1-8811-7777-8888-000000000005";
    fn lab() -> (tempfile::TempDir,App) {
        let temp=tempfile::tempdir().unwrap();
        let base=temp.path().to_owned();
        let ctx=App {
            root:base.join("trial"),local:base.clone(),store:base.join("store"),
            home:base.join("home"),sqlite:base.join("sqlite"),
        };
        mkdir(&ctx.root).unwrap();
        mkdir(&ctx.sqlite).unwrap();
        save(ctx.prefs(),&json!({})).unwrap();
        let db=Connection::open(ctx.sqlite.join("state_5.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE threads(id TEXT PRIMARY KEY,source TEXT NOT NULL,archived INTEGER NOT NULL,attached_thread_parent_id TEXT)").unwrap();
        for (id,source,archived,parent) in [
            (A,"vscode",0,None),(B,"cli",0,None),
            (CHAT,"{\"custom\":\"chatgpt\"}",0,None),
            (OLD,"vscode",1,None),(CHILD,"vscode",0,Some(A)),
        ]{
            db.execute("INSERT INTO threads VALUES(?,?,?,?)",rusqlite::params![id,source,archived,parent]).unwrap();
        }
        (temp,ctx)
    }
    fn state(id:&str)->V {json!({"action":"status","thread":id})}
    fn set(id:&str,mode:&str,revision:&str)->V {
        json!({"action":"set","thread":id,"mode":mode,"revision":revision,"accept":true})
    }
    fn through(ctx:&App,a:&V)->Res<V>{
        let msg=json!({"id":34,"name":"studio_thread_review","args":a});
        let req=decode(&msg.to_string()).ok_or(INVALID)?;
        assert_eq!(req.scope(),Scope::ThreadReview);
        crate::sidebar::dispatch(ctx,&req)
    }
    fn location(ctx:&App,id:&str)->PathBuf{
        gate::location(&ctx.live(),id).unwrap().0
    }
    #[test]
    fn only_the_clicked_codex_row_changes_and_lookup_never_invents_a_thread() {
        let (_temp,ctx)=lab();
        let db=ctx.sqlite.join("state_5.sqlite");
        let original=fs::read(&db).unwrap();
        for bad in [CHAT,OLD,CHILD,"019be2f1-8811-7777-8888-000000000006"]{
            assert!(through(&ctx,&state(bad)).is_err());
            assert!(through(&ctx,&set(bad,"agent","off")).is_err());
        }
        assert_eq!(through(&ctx,&state(A)).unwrap()["mode"],"direct");
        assert!(gate::generation(&ctx.live(),A).unwrap().is_none());
        assert!(!ctx.live().exists(),"默认关不得在读取时创建目录");
        let b=through(&ctx,&set(B,"patch","off")).unwrap();
        assert_eq!(b["thread"],B);
        assert_eq!(b["mode"],"patch");
        assert_eq!(through(&ctx,&state(A)).unwrap()["mode"],"direct");
        assert_eq!(gate::generation(&ctx.live(),B).unwrap().as_deref(),b["revision"].as_str());
        assert!(gate::scope_generation(&ctx.live(),B).unwrap().is_none());
        assert!(through(&ctx,&set(B,"agent","off")).is_err(),"过期菜单不能写入");
        assert!(through(&ctx,&set(A,"agent",string(&b["revision"]))).is_err());
        let user=through(&ctx,&set(B,"user",string(&b["revision"]))).unwrap();
        let scope=gate::scope_generation(&ctx.live(),B).unwrap().unwrap();
        assert!(scope.starts_with("user:"));
        assert_ne!(b["revision"],user["revision"]);
        let auto=through(&ctx,&set(B,"agent",string(&user["revision"]))).unwrap();
        assert_ne!(auto["revision"],user["revision"]);
        assert!(gate::scope_generation(&ctx.live(),B).unwrap().unwrap().starts_with("agent:"));
        let p=location(&ctx,B);
        let file=fs::read_to_string(&p).unwrap();
        assert!(!file.contains(B) && !p.to_string_lossy().contains(B));
        assert!(!location(&ctx,A).exists());
        assert_eq!(through(&ctx,&set(B,"direct",string(&auto["revision"]))).unwrap()["revision"],"off");
        assert!(!p.exists());
        assert_eq!(fs::read(&db).unwrap(),original);
    }
    #[test]
    fn review_extensions_never_enable_or_replace_thread_choices() {
        let (_temp,ctx)=lab();
        for id in ["B31","B32"] {
            assert!(!revisions::enabled(&ctx,id));
            revisions::change(&ctx,id,true).unwrap();
            assert_eq!(through(&ctx,&state(A)).unwrap()["mode"],"direct");
            assert!(!ctx.live().exists(),"分项开关不能创建审查会话");
        }
        let chosen=through(&ctx,&set(B,"user","off")).unwrap();
        let saved=fs::read(location(&ctx,B)).unwrap();
        for on in [false,true] {
            for id in ["B31","B32"] {
                revisions::change(&ctx,id,on).unwrap();
                assert_eq!(through(&ctx,&state(A)).unwrap()["mode"],"direct");
                assert!(!location(&ctx,A).exists());
                assert_eq!(through(&ctx,&state(B)).unwrap(),chosen);
                assert_eq!(fs::read(location(&ctx,B)).unwrap(),saved);
            }
        }
    }
    #[test]
    fn no_generic_calls_and_no_implicit_bypass_of_existing_guards() {
        let (_temp,ctx)=lab();
        let msg=set(A,"agent","off");
        assert!(crate::operations::call(&ctx,"studio_thread_review",&msg).is_err());
        assert!(crate::operations::sidebar_call(&ctx,"studio_thread_review",&msg).is_err());
        for (k,v) in [
            ("thread",json!(format!("local:{A}"))),("thread",json!("../../settings")),
            ("thread",json!(A.to_uppercase())),("thread",json!(uuid::Uuid::nil().to_string())),
            ("accept",json!(false)),("accept",json!("true")),("mode",json!("auto_allow")),
            ("revision",json!("user:1")),("path",json!("any")),("kind",json!("scope")),
        ] {
            let mut args=msg.clone();
            args[k]=v;
            assert!(through(&ctx,&args).is_err(),"应拒绝 {k}");
        }
        let selected=through(&ctx,&msg).unwrap();
        for flag in ["B27","B28"] {
            revisions::change(&ctx,flag,false).unwrap();
            assert_eq!(through(&ctx,&state(A)).unwrap()["available"],false);
            assert!(through(&ctx,&set(B,"patch","off")).is_err());
            assert_eq!(through(&ctx,&state(A)).unwrap()["mode"],"agent");
            revisions::change(&ctx,flag,true).unwrap();
        }
        revisions::change(&ctx,"B28",false).unwrap();
        assert_eq!(through(&ctx,&set(A,"direct",string(&selected["revision"]))).unwrap()["mode"],"direct");
    }
    #[test]
    fn records_are_bound_to_a_single_thread_and_fail_closed_on_damage() {
        let (_temp,ctx)=lab();
        let data=through(&ctx,&set(A,"user","off")).unwrap();
        let first=location(&ctx,A);
        let second=location(&ctx,B);
        fs::copy(&first,&second).unwrap();
        assert!(gate::current(&ctx.live(),B).is_err());
        fs::remove_file(&second).unwrap();
        fs::hard_link(&first,&second).unwrap();
        assert!(gate::current(&ctx.live(),A).is_err());
        assert!(through(&ctx,&set(A,"direct",string(&data["revision"]))).is_err());
        fs::remove_file(second).unwrap();
        let mut value=crate::read_json(&first,1024).unwrap();
        value["review"]=V::Null;
        save(&first,&value).unwrap();
        assert!(gate::generation(&ctx.live(),A).is_err());
        fs::write(&first, b"{").unwrap();
        assert!(through(&ctx,&state(A)).is_err());
        assert!(through(&ctx,&set(A,"patch","off")).is_err());
        assert_eq!(fs::read(&first).unwrap(),b"{");
    }
}
