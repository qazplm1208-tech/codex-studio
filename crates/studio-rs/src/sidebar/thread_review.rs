//! 只允许可信的原版主框架操作本机根会话。该入口不在模型工具、通用调用或命令行中登记。
use crate::{App, Res, V, guard, history, json, mkdir, plain, string};
use crate::review_gate as gate;
use std::fs;

const INVALID: &str = "请从本地 Codex 会话的审查菜单操作。";
const STALE: &str = "该会话的审查设置已经变化，请重新打开菜单核对。";

pub(super) fn permitted(a: &V) -> bool {
    let Some(obj) = a.as_object() else { return false };
    if !gate::canonical(string(&a["thread"])) { return false; }
    let revision = string(&a["revision"]);
    let accepted = a["accept"] == true;
    match string(&a["action"]) {
        "status" | "rail" => obj.len() == 2,
        "set" => obj.len() == 5 && accepted
            && (revision == "off" || gate::revision(revision))
            && matches!(string(&a["mode"]), "direct" | "patch" | "user" | "agent"),
        "wait" => obj.len() == 5 && accepted && gate::revision(revision) && a["enabled"].is_boolean(),
        "correct" | "approve" | "reject" => {
            let feedback = obj.get("feedback");
            obj.len() == 5 + usize::from(feedback.is_some()) && accepted && gate::revision(revision)
                && gate::token(string(&a["id"])) && feedback.is_none_or(V::is_string)
                && (a["action"] != "correct" || feedback.is_some())
        }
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

fn status(thread: &str, data: &gate::Choices) -> V {
    let mode = match data.scope.as_deref() {
        Some(s) if s.starts_with("user:") => "user",
        Some(_) => "agent",
        None if data.review.is_some() => "patch",
        None => "direct",
    };
    json!({"thread":thread,"mode":mode,"revision":data.version("review"),
        "available":true,"wait":data.wait})
}

fn rail(thread: &str, data: &gate::Choices, items: V) -> V {
    let mut result=status(thread,data);
    result["items"]=items;
    result
}

pub(super) fn dispatch(ctx: &App, a: &V) -> Res<V> {
    if !permitted(a) { return Err(INVALID.into()); }
    let thread=string(&a["thread"]);
    local_codex(ctx,thread)?;
    let home=ctx.live();
    let action=string(&a["action"]);
    let version=string(&a["revision"]);
    match action {
        "status" => return Ok(status(thread,&gate::current(&home,thread)?)),
        "rail" => {
            let data=gate::current(&home,thread)?;
            return Ok(rail(thread,&data,gate::rail::items(&home,thread,&data)?));
        }
        "correct" | "approve" | "reject" => {
            let (data,items)=gate::rail::answer(&home,thread,version,string(&a["id"]),action,
                string(&a["feedback"]))?;
            return Ok(rail(thread,&data,items));
        }
        _ => {}
    }
    let mode=string(&a["mode"]);
    let (file,_)=gate::location(&home,thread)?;
    if mode=="direct" && version=="off" {
        let data=gate::current(&home,thread)?;
        if data.review.is_some() {return Err(STALE.into());}
        return Ok(status(thread,&data));
    }
    if action=="set" {mkdir(file.parent().ok_or(INVALID)?)?;}
    let _writer=gate::writer(&home,thread)?;
    let mut data=gate::current(&home,thread)?;
    if data.version("review")!=version {return Err(STALE.into());}
    let fresh=|prefix:&str|format!("{prefix}:{}",uuid::Uuid::new_v4().simple());
    if action=="wait" {
        let wait=a["enabled"]==true;
        if data.wait!=wait {
            // 切换等待方式不能等同“批准旧票”。预检时间线，再只轮换设置版本、保留本档记录。
            gate::rail::items(&home,thread,&data)?;
            data.series=Some(data.series().to_owned());
            data.v=2;
            data.wait=wait;
            data.review=Some(fresh("review"));
            gate::store(&home,thread,&data)?;
        }
        return Ok(rail(thread,&data,gate::rail::items(&home,thread,&data)?));
    }
    if status(thread,&data)["mode"]==mode {return Ok(status(thread,&data));}
    if mode=="direct" {
        // 只回收已核对身份的本机会话偏好，不读写原会话数据。
        if !plain(&file) {return Err(STALE.into());}
        fs::remove_file(&file).map_err(|_|"本次关闭未保存，请重新打开菜单确认。")?;
    } else {
        data.v=2;
        data.review=Some(fresh("review"));
        data.series=data.review.clone();
        data.scope=matches!(mode,"user"|"agent").then(||fresh(mode));
        gate::store(&home,thread,&data)?;
    }
    let stored=gate::current(&home,thread)?;
    if mode=="direct" && stored.review.is_some() || mode!="direct" && stored!=data {
        return Err(STALE.into());
    }
    Ok(status(thread,&stored))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{revisions,save};
    use crate::review_gate::rail::{State,Ticket};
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
    fn no_generic_calls_and_old_global_toggles_do_not_disable_per_thread_review() {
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
        save(ctx.prefs(),&json!({"studioRevisions":{"B27":false,"B28":false}})).unwrap();
        assert_eq!(through(&ctx,&state(A)).unwrap()["available"],true);
        assert_eq!(through(&ctx,&set(B,"patch","off")).unwrap()["mode"],"patch");
        assert_eq!(through(&ctx,&state(A)).unwrap()["mode"],"agent");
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

    fn panel(ctx:&App,thread:&str)->V {
        through(ctx,&json!({"thread":thread,"action":"rail"})).unwrap()
    }
    fn wait(ctx:&App,rev:&str,enabled:bool)->Res<V> {
        through(ctx,&json!({"action":"wait","thread":A,"revision":rev,"enabled":enabled,"accept":true}))
    }
    fn start(ctx:&App,wait_for_me:bool)->String {
        let settings=through(ctx,&set(A,"patch","off")).unwrap();
        let rev=string(&settings["revision"]);
        if !wait_for_me {return rev.to_owned();}
        string(&wait(ctx,rev,true).unwrap()["revision"]).to_owned()
    }
    fn ticket(ctx:&App,rev:&str,name:&str)->Ticket {
        Ticket::open_at(&ctx.live(),A,"合成轮次不应落盘",rev,"change",vec![name.to_owned()]).unwrap()
    }
    fn publish(t:&Ticket)->State {
        t.publish("allow","目标是修正计时初值。","本次仅修正一行。","可补充边界测试。",true).unwrap()
    }
    fn act(thread:&str,rev:&str,id:&str,action:&str)->V {
        json!({"action":action,"thread":thread,"id":id,"revision":rev,"accept":true})
    }
    fn book(ctx:&App,thread:&str)->PathBuf {
        location(ctx,thread).with_extension("rail.json")
    }

    #[test]
    fn old_preferences_migrate_only_on_edit_and_keep_the_visible_history() {
        let (_temp,ctx)=lab();
        assert_eq!(panel(&ctx,A),json!({"thread":A,"mode":"direct","available":true,
            "revision":"off","wait":false,"items":[]}));
        assert!(!ctx.live().exists());
        let (path,key)=gate::location(&ctx.live(),A).unwrap();
        let rev=format!("review:{}",crate::id());
        let scope=format!("agent:{}",crate::id());
        save(&path,&json!({"v":1,"key":key,"review":rev,"scope":scope})).unwrap();
        let old=fs::read(&path).unwrap();
        let initial=panel(&ctx,A);
        assert_eq!(initial["mode"],"agent");
        assert_eq!(initial["wait"],false);
        let t=ticket(&ctx,&rev,"src/clock.rs:12");
        assert_eq!(panel(&ctx,A)["items"][0]["state"],"checking");
        assert!(t.feedback().unwrap().is_none());
        assert_eq!(publish(&t),State::Done);
        assert!(t.current());
        assert_eq!(fs::read(&path).unwrap(),old);
        let row=panel(&ctx,A)["items"][0].clone();
        assert_eq!(row["state"],"approved");
        assert_eq!(row["targets"],json!(["src/clock.rs:12"]));
        assert_eq!(row.as_object().unwrap().len(),9);
        assert!(row["at"].as_i64().unwrap()>0);
        for field in ["basis","reason","suggestion","feedback"] {assert!(row[field].is_string());}
        let raw=fs::read_to_string(book(&ctx,A)).unwrap();
        assert!(!raw.contains(A) && !raw.contains("合成轮次"));
        let toggled=wait(&ctx,&rev,true).unwrap();
        assert_ne!(toggled["revision"],rev);
        assert_eq!(toggled["items"][0],row);
        assert_eq!(toggled["wait"],true);
        assert_eq!(crate::read_json(&path,1024).unwrap()["v"],2);
        assert_eq!(gate::scope_generation(&ctx.live(),A).unwrap(),Some(scope));
        assert!(!t.current());
        assert!(wait(&ctx,&rev,false).is_err());
        assert!(Ticket::open_at(&ctx.live(),A,"下一轮",&rev,"change",vec![]).is_err());
        assert_eq!(wait(&ctx,string(&toggled["revision"]),true).unwrap(),toggled);
    }

    #[test]
    fn confirmation_is_single_use_bound_to_one_local_thread_and_never_implicit() {
        let (_temp,ctx)=lab();
        let rev=start(&ctx,true);
        let other=through(&ctx,&set(B,"patch","off")).unwrap();
        let t=ticket(&ctx,&rev,"src/a.rs");
        let id=panel(&ctx,A)["items"][0]["id"].as_str().unwrap().to_owned();
        let approve=act(A,&rev,&id,"approve");
        assert!(through(&ctx,&approve).is_err(),"检查中不接受预批准");
        assert_eq!(publish(&t),State::Waiting);
        assert_eq!(t.poll().unwrap(),State::Waiting);
        for thread in [B,CHILD,CHAT,OLD] {
            assert!(through(&ctx,&act(thread,&rev,&id,"approve")).is_err());
        }
        assert!(through(&ctx,&act(B,string(&other["revision"]),&id,"approve")).is_err());
        assert_eq!(panel(&ctx,B)["items"],json!([]));
        for (k,v) in [("id",json!("../bad")),("accept",json!(false)),("extra",json!(1)),
            ("thread",json!(format!("local:{A}"))),("feedback",json!([])),("revision",json!("off"))]
        {
            let mut forged=approve.clone();
            forged[k]=v;
            assert!(through(&ctx,&forged).is_err());
        }
        assert!(crate::operations::call(&ctx,"studio_thread_review",&approve).is_err());
        assert!(crate::operations::sidebar_call(&ctx,"studio_thread_review",&approve).is_err());
        assert_eq!(through(&ctx,&approve).unwrap()["items"][0]["state"],"confirmed");
        assert!(through(&ctx,&approve).is_err());
        assert!(through(&ctx,&act(A,&rev,&id,"reject")).is_err());
        assert_eq!(t.poll().unwrap(),State::Confirmed);
        assert!(t.current() && t.poll().is_err());
        assert!(t.publish("allow","再次许可","不应生效","",true).is_err());
        let mut correct=act(A,&rev,&id,"correct");
        correct["feedback"]=json!("这不是启动值。\n不要改变它。");
        let result=through(&ctx,&correct).unwrap();
        assert_eq!(result["items"][0]["state"],"corrected");
        assert_eq!(result["items"][0]["feedback"],"这不是启动值。 不要改变它。");
        assert!(!t.current());
        assert_eq!(t.poll().unwrap(),State::Recheck("这不是启动值。 不要改变它。".into()));
        assert!(through(&ctx,&correct).is_err());
        let scope=Ticket::open_at(&ctx.live(),A,"下一轮",&rev,"scope",vec!["src/a.rs".into()]).unwrap();
        assert_eq!(scope.feedback().unwrap().as_deref(),Some("这不是启动值。 不要改变它。"));
        assert_eq!(scope.publish("allow","必要文件","仅作范围建议","",false).unwrap(),State::Done);
        assert!(scope.current());
        let next=ticket(&ctx,&rev,"src/a.rs");
        assert_eq!(publish(&next),State::Waiting);
        let switched=wait(&ctx,&rev,false).unwrap();
        assert_eq!(switched["items"][2]["state"],"cancelled");
        assert!(next.poll().is_err() && !next.current());
        let fresh=string(&switched["revision"]);
        let new=ticket(&ctx,fresh,"src/a.rs");
        assert_eq!(new.feedback().unwrap().as_deref(),Some("这不是启动值。 不要改变它。"));
        assert_eq!(publish(&new),State::Done);
        let changed=through(&ctx,&set(A,"user",fresh)).unwrap();
        assert_eq!(panel(&ctx,A)["items"],json!([]));
        let t=ticket(&ctx,string(&changed["revision"]),"src/a.rs");
        assert!(t.feedback().unwrap().is_none() && !new.current());
    }

    #[test]
    fn correcting_during_sampling_requeues_only_with_a_new_ticket_and_reject_is_final() {
        let (_temp,ctx)=lab();
        let rev=start(&ctx,true);
        let first=ticket(&ctx,&rev,"src/one.rs");
        let parallel=ticket(&ctx,&rev,"src/two.rs");
        assert_eq!(publish(&parallel),State::Waiting);
        let rows=panel(&ctx,A);
        let mut correction=act(A,&rev,string(&rows["items"][0]["id"]),"correct");
        correction["feedback"]=json!("只需更改计时器，不改报表。");
        through(&ctx,&correction).unwrap();
        let expected=State::Recheck("只需更改计时器，不改报表。".into());
        assert_eq!(publish(&first),expected);
        assert_eq!(parallel.poll().unwrap(),expected);
        assert!(!parallel.current());
        let next=ticket(&ctx,&rev,"src/one.rs");
        assert_eq!(publish(&next),State::Waiting);
        let mut reject=act(A,&rev,string(&panel(&ctx,A)["items"][2]["id"]),"reject");
        reject["feedback"]=json!("请保留当前数值。");
        assert_eq!(through(&ctx,&reject).unwrap()["items"][2]["state"],"rejected");
        assert_eq!(next.poll().unwrap(),State::Rejected);
        assert!(!next.current() && next.poll().is_err());
        let last=ticket(&ctx,&rev,"src/one.rs");
        assert_eq!(last.feedback().unwrap().as_deref(),Some("请保留当前数值。"));
        drop(last);
        assert_eq!(panel(&ctx,A)["items"][3]["state"],"cancelled");
        for (decision,state) in [("revise","rejected"),("uncertain","uncertain")] {
            let t=ticket(&ctx,&rev,"src/one.rs");
            assert_eq!(t.publish(decision,"仍需核实","必要性不足","",false).unwrap(),State::Done);
            assert!(t.current());
            let rows=panel(&ctx,A);
            assert_eq!(rows["items"].as_array().unwrap().last().unwrap()["state"],state);
        }
    }

    #[test]
    fn model_text_and_feedback_have_hard_privacy_and_size_limits() {
        let (_temp,ctx)=lab();
        let rev=start(&ctx,false);
        let t=Ticket::open_at(&ctx.live(),A,"合成轮次",&rev,"change",
            vec!["src/clock.rs".into(),r"C:\private\demo.txt".into(),".env".into()]).unwrap();
        assert_eq!(publish(&t),State::Done);
        let row=panel(&ctx,A)["items"][0].clone();
        assert_eq!(row["targets"],json!(["src/clock.rs","文件 2","文件 3"]));
        let mut msg=act(A,&rev,string(&row["id"]),"correct");
        assert!(through(&ctx,&msg).is_err());
        for bad in ["  ","含有\u{202e}隐藏字符","*** Begin Patch\n+秘密","Bearer QA_PRIVATE_VALUE",
                "exec_command 脚本","显示推理过程",r"C:\private\data","https://example.invalid/",&"意".repeat(501)]
        {
            msg["feedback"]=json!(bad);
            assert!(through(&ctx,&msg).is_err());
        }
        assert!(Ticket::open_at(&ctx.live(),A,"本轮",&rev,"appeal",vec![]).is_err());
        assert!(Ticket::open_at(&ctx.live(),A,"本轮",&rev,"change",vec!["x".into();13]).is_err());
        let bad=ticket(&ctx,&rev,"src/clock.rs");
        assert!(bad.publish("allow","*** Begin Patch","不应记录","",true).is_err());
        assert!(!bad.current());
        let raw=fs::read_to_string(book(&ctx,A)).unwrap();
        for word in ["QA_PRIVATE_VALUE","private","*** Begin Patch","exec_command",".env"] {
            assert!(!raw.contains(word));
        }
        msg["feedback"]=json!("意".repeat(500));
        assert!(through(&ctx,&msg).is_ok());
    }

    #[test]
    fn visible_state_alone_cannot_confirm_and_storage_failures_do_not_release_the_writer() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
        let (_temp,ctx)=lab();
        let rev=start(&ctx,true);
        let t=ticket(&ctx,&rev,"src/a.rs");
        assert_eq!(publish(&t),State::Waiting);
        let file=book(&ctx,A);
        let original=fs::read(&file).unwrap();
        let mut fake:V=serde_json::from_slice(&original).unwrap();
        let approve=act(A,&rev,string(&fake["items"][0]["item"]["id"]),"approve");
        fake["items"][0]["item"]["state"]=json!("confirmed");
        save(&file,&fake).unwrap();
        assert!(t.poll().is_err() && !t.current());
        fs::write(&file,&original).unwrap();
        let alias=ctx.live().join("alias.json");
        fs::hard_link(&file,&alias).unwrap();
        assert!(through(&ctx,&approve).is_err());
        fs::remove_file(alias).unwrap();
        let block=||fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&file).unwrap();
        let locked=block();
        assert!(through(&ctx,&approve).is_err());
        drop(locked);
        assert_eq!(t.poll().unwrap(),State::Waiting);
        through(&ctx,&approve).unwrap();
        let locked=block();
        assert!(t.poll().is_err());
        drop(locked);
        assert!(t.poll().is_err() && !t.current(),"不能在落账失败后继续领取同一次确认");
    }

    #[test]
    fn concurrent_publications_keep_each_live_ticket_and_only_one_answer_wins() {
        let (_temp,ctx)=lab();
        let rev=start(&ctx,true);
        let tickets=std::thread::scope(|scope| {
            let jobs:Vec<_>=(0..4).map(|i| {
                let ctx=&ctx;
                let rev=&rev;
                scope.spawn(move || {
                    let t=ticket(ctx,rev,&format!("src/case{i}.rs"));
                    assert_eq!(publish(&t),State::Waiting);
                    t
                })
            }).collect();
            jobs.into_iter().map(|j|j.join().unwrap()).collect::<Vec<_>>()
        });
        let data=panel(&ctx,A);
        let rows=data["items"].as_array().unwrap();
        assert_eq!(rows.len(),4);
        let prompt=act(A,&rev,string(&rows[0]["id"]),"approve");
        std::thread::scope(|scope| {
            let first=scope.spawn(||through(&ctx,&prompt));
            let second=scope.spawn(||through(&ctx,&prompt));
            assert_ne!(first.join().unwrap().is_ok(),second.join().unwrap().is_ok());
        });
        for row in &rows[1..] {
            through(&ctx,&act(A,&rev,string(&row["id"]),"approve")).unwrap();
        }
        for ticket in tickets {
            assert_eq!(ticket.poll().unwrap(),State::Confirmed);
            assert!(ticket.poll().is_err());
        }
    }

    #[test]
    fn history_is_bounded_and_never_evicts_an_unanswered_ticket() {
        let (_temp,ctx)=lab();
        let rev=start(&ctx,true);
        let keep=ticket(&ctx,&rev,"src/keep.rs");
        assert_eq!(publish(&keep),State::Waiting);
        let id=panel(&ctx,A)["items"][0]["id"].clone();
        for i in 0..33 {
            drop(ticket(&ctx,&rev,&format!("src/file{i}.rs")));
        }
        let data=panel(&ctx,A);
        assert_eq!(data["items"].as_array().unwrap().len(),32);
        assert_eq!(data["items"][0]["id"],id);
        assert_eq!(data["items"][31]["targets"][0],"src/file32.rs");
        through(&ctx,&act(A,&rev,string(&id),"approve")).unwrap();
        assert_eq!(keep.poll().unwrap(),State::Confirmed);
    }
}
