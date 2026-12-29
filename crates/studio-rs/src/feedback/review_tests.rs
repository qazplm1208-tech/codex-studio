use super::*;
use super::super::review_store as store;
use chrono::Local;
use std::path::Path;

fn setup() -> Lab {
    let lab = Lab::new();
    fs::create_dir_all(lab.ctx.live()).unwrap();
    lab
}
fn on(lab: &Lab, value: bool) -> V {
    lab.local(json!({"action":"reviewToggle","enabled":value})).unwrap()
}
fn view(lab: &Lab) -> V {
    lab.local(json!({"action":"reviews"})).unwrap()
}
fn file(lab: &Lab) -> PathBuf {
    lab.ctx.live().join("tool-reviews-v1/totals.json")
}
fn record(home: &Path, name: &str, bad: bool, slow: bool) -> store::Ticket {
    store::record_if(home,name,bad,slow,||true).unwrap()
}
fn vote(home: &Path, name: &str, score: u8, reason: &str, proposal: &str) {
    let ticket = record(home,name,false,false);
    assert!(store::rate_if(home,ticket,score,reason,proposal,||true));
}

#[test]
fn tools_are_optional_and_only_feedback_sidebar_can_see_them() {
    let lab = setup();
    let home = lab.ctx.live();
    let report = view(&lab);
    assert_eq!(report["enabled"],false);
    assert_eq!(report["calls"],0);
    assert!(report["average"].is_null());
    assert!(!home.join("tool-reviews-v1").exists());
    assert!(lab.local(json!({"action":"reviewDraft"})).is_err());
    for invalid in [
        json!({"action":"reviews","path":"any"}),
        json!({"action":"reviewToggle","enabled":"true"}),
        json!({"action":"clearReviews","accept":false}),
        json!({"action":"reviewDraft","send":true}),
        json!({"action":"rate","tool":"studio_read","score":3}),
    ] {
        assert!(lab.local(invalid).is_err());
    }
    for op in ["reviews","reviewDraft","reviewToggle","clearReviews"] {
        assert!(crate::operations::call(&lab.ctx,"studio_feedback",&json!({"action":op})).is_err());
    }
    assert_eq!(on(&lab,true)["enabled"],true);
    let ticket = record(&home,"studio_read",false,false);
    assert_eq!(on(&lab,false)["calls"],1);
    assert_eq!(on(&lab,true)["enabled"],true);
    assert!(!store::rate_if(&home,ticket,5,"useful","keep",||true));
    assert_eq!(view(&lab)["rated"],0);
    revisions::change(&lab.ctx,"F03",false).unwrap();
    assert!(lab.local(json!({"action":"reviews"})).is_err());
    revisions::change(&lab.ctx,"F03",true).unwrap();
    assert_eq!(view(&lab)["calls"],1);
}

#[test]
fn calls_are_not_votes_and_issues_are_not_automatic_diagnoses() {
    let lab = setup();
    on(&lab,true);
    let home=lab.ctx.live();
    let _ = record(&home,"exec_command",true,true);
    let _ = record(&home,"exec_command",false,false);
    for s in [4,5,5] { vote(&home,"studio_read",s,"useful","keep"); }
    for s in [1,2] { vote(&home,"studio_read",s,"too_long","trim"); }
    vote(&home,"studio_read",3,"too_long","precision");
    let r=view(&lab);
    assert_eq!(r["calls"],8); assert_eq!(r["rated"],6);
    assert_eq!(r["failed"],1); assert_eq!(r["slow"],1); assert_eq!(r["low"],2);
    assert_eq!(r["average"],3.3);
    assert_eq!(r["items"][0]["tool"],"studio_read");
    assert_eq!(r["items"][0]["issue"],"结果太长");
    assert_eq!(r["items"][0]["issueCount"],3);
    assert_eq!(r["items"][0]["suggestion"],"精简重复内容");
    assert_eq!(r["items"][0]["suggestionCount"],2);
    assert!(r["items"][1]["average"].is_null());
    assert_eq!(r["items"][1]["issueCount"],0);
    assert!(!r.to_string().contains("epoch"));
    let raw=fs::read_to_string(file(&lab)).unwrap();
    assert!(!raw.contains("studio_read")&&!raw.contains("exec_command")&&!raw.contains("too_long"));
    assert_eq!(fs::read_dir(home.join("tool-reviews-v1")).unwrap().count(),2);
}

#[test]
fn only_explicit_preview_and_exact_confirmation_can_send_the_report() {
    let lab=setup();
    on(&lab,true);
    let body="保留原有普通草稿";
    lab.local(json!({"action":"save","body":body})).unwrap();
    let home=lab.ctx.live();
    for name in store::TOOLS { vote(&home,name,2,"incomplete","more_context"); }
    let draft=lab.local(json!({"action":"reviewDraft"})).unwrap();
    let text=string(&draft["body"]);
    assert_eq!(draft["kind"],"feature");
    assert!(text.contains("实际调用 8 次")&&text.contains("工具统计"));
    assert!(text.contains("缺少信息")&&text.contains("补充关键上下文"));
    assert!(!text.contains(body)&&!text.contains("FB1-")&&!text.contains("epoch"));
    assert!(text.chars().count()<4000);
    let network=RefCell::new(Vec::new());
    let mock=|action: Action, bytes: &[u8]| -> Res<(u16,Vec<u8>)> {
        assert!(matches!(action,Action::Send));
        let req:V=serde_json::from_slice(bytes).unwrap();
        assert_eq!(req["product"],"studio");
        assert_eq!(req["kind"],"feature");
        assert_eq!(req["body"],draft["body"]);
        assert_eq!(req["title"],draft["title"]);
        assert_eq!(req.as_object().unwrap().len(),6);
        network.borrow_mut().push(true);
        Ok((201,serde_json::to_vec(&json!({"ok":true,"product":"studio","id":"CS-1234567890abcdef",
            "status":"received","message":"","updatedAt":now()})).unwrap()))
    };
    let mut form=draft.clone();
    form["action"]=json!("preview");
    let p=lab.mock(form.clone(),&mock).unwrap();
    assert_eq!(p["blocked"],false);
    assert_eq!(p["body"],draft["body"]);
    assert_eq!(network.borrow().len(),0);
    form["action"]=json!("send");
    form["digest"]=p["digest"].clone();
    assert!(lab.mock(form.clone(),&mock).is_err());
    form["accept"]=json!(true);
    let mut changed=form.clone();
    changed["body"]=json!("新的未预览内容");
    assert!(lab.mock(changed,&mock).is_err());
    assert_eq!(network.borrow().len(),0);
    assert_eq!(lab.mock(form.clone(),&mock).unwrap()["sent"],true);
    assert_eq!(lab.mock(form,&mock).unwrap()["sent"],true);
    assert_eq!(network.borrow().len(),1);
    let pending=record(&home,"apply_patch",false,true);
    let receipts=lab.local(json!({"action":"status"})).unwrap()["receipts"].clone();
    let c=lab.local(json!({"action":"clearReviews","accept":true})).unwrap();
    assert_eq!(c["calls"],0);
    assert_eq!(c["enabled"],true);
    let _=record(&home,"apply_patch",true,false);
    assert!(!store::rate_if(&home,pending,5,"useful","keep",||true));
    assert_eq!(view(&lab)["rated"],0);
    assert_eq!(lab.local(json!({"action":"draft"})).unwrap()["body"],body);
    assert_eq!(lab.local(json!({"action":"status"})).unwrap()["receipts"],receipts);
    assert_eq!(network.borrow().len(),1);
}

#[test]
fn malformed_tags_counts_or_aliases_never_become_a_valid_report() {
    let lab=setup();
    on(&lab,true);
    let home=lab.ctx.live();
    assert!(store::record_if(&home,"untrusted/user/project",false,false,||true).is_none());
    assert!(store::record_if(&home,"studio_read",false,false,||false).is_none());
    for (score,issue,action) in [(0,"useful","keep"),(6,"failed","stability"),(2,"用户内容","trim"),(1,"slow","任意建议")] {
        let t=record(&home,"studio_read",false,false);
        assert!(!store::rate_if(&home,t,score,issue,action,||true));
    }
    let t=record(&home,"studio_read",false,false);
    assert!(!store::rate_if(&home,t,5,"useful","keep",||false));
    let fresh=view(&lab);
    assert_eq!(fresh["calls"],5); assert_eq!(fresh["rated"],0);
    let data=file(&lab);
    let linked=home.join("另一个文件");
    fs::hard_link(&data,&linked).unwrap();
    assert_eq!(view(&lab)["unavailable"],true);
    assert!(lab.local(json!({"action":"clearReviews","accept":true})).is_err());
    assert!(lab.local(json!({"action":"reviewDraft"})).is_err());
    fs::remove_file(&linked).unwrap();
    let raw=crate::read_json(&data,524288).unwrap();
    let mut broken=raw.clone();
    broken["rows"][0]["scores"][0]=json!(99999999);
    crate::save(&data,&broken).unwrap();
    assert_eq!(view(&lab)["unavailable"],true);
    assert!(lab.local(json!({"action":"reviewDraft"})).is_err());
    let mut old=raw.clone();
    old["rows"][0]["date"]=json!(Local::now().date_naive()-chrono::Duration::days(30));
    crate::save(&data,&old).unwrap();
    assert_eq!(view(&lab)["calls"],0);
    old["rows"][0]["date"]=json!(Local::now().date_naive()-chrono::Duration::days(29));
    crate::save(&data,&old).unwrap();
    assert_eq!(view(&lab)["calls"],5);
    old["rows"][0]["content"]=json!("非预期字段");
    crate::save(&data,&old).unwrap();
    assert_eq!(view(&lab)["unavailable"],true);
    assert!(store::record_if(&home,"studio_read",false,false,||true).is_none());
    assert_eq!(on(&lab,false)["enabled"],false);
    assert_eq!(lab.local(json!({"action":"clearReviews","accept":true})).unwrap()["calls"],0);
    assert_eq!(view(&lab)["items"],json!([]));
}

#[test]
fn parallel_tool_calls_share_bounded_aggregate_without_overwriting_each_other() {
    let lab=setup();
    let home=lab.ctx.live();
    let workers=(0..4).map(|n| {
        let folder=home.clone();
        std::thread::spawn(move||{
            let mut recorded=0;
            let mut rated=0;
            for _ in 0..12 {
                if let Some(t)=store::record_if(&folder,store::TOOLS[n],n%2==0,false,||true) {
                    recorded+=1;
                    rated+=u64::from(store::rate_if(&folder,t,4,"useful","keep",||true));
                }
            }
            (recorded,rated)
        })
    }).collect::<Vec<_>>();
    let mut all=0u64;
    let mut votes=0u64;
    for worker in workers {
        let (n,m)=worker.join().unwrap(); all+=n;votes+=m;
    }
    let r=view(&lab);
    assert_eq!(r["calls"],all);
    assert_eq!(r["rated"],votes);
    assert!(all>=24&&votes>0);
    assert_eq!(fs::read_dir(home.join("tool-reviews-v1")).unwrap().count(),2);
}
