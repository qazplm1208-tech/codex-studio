//! 只使用临时 SQLite 与合成协议，既不连接模型，也不读取用户会话。
use super::*;
use crate::{Service, config::Configuration, project::Projector};
use tempfile::TempDir;
mod economics;

struct Lab {
    service: Service,
    dir: TempDir,
}

impl Lab {
    fn start(dir: &TempDir) -> Service {
        let home = dir.path().join("live-compact");
        Service {
            db: Vault::open(&home).unwrap(),
            projector: Projector::default(),
            config: Configuration::default(),
            flag: home.join("disabled"),
            home,
        }
    }
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut lab = Self {
            service: Self::start(&dir),
            dir,
        };
        lab.configure(
            json!({"mode":"penro","earlyPreview":false,"ingressMinTokens":64000,
            "deduplicate":false}),
        );
        lab
    }
    fn reopen(&mut self) {
        self.service = Self::start(&self.dir);
    }
    fn send(&mut self, q: &Value) -> Value {
        self.service.answer(&serde_json::to_vec(q).unwrap())
    }
    fn configure(&mut self, options: Value) {
        assert_eq!(
            self.send(&json!({"type":"configure","options":options}))["enabled"],
            true
        );
    }
    fn invoke(&mut self, base: &Value, arguments: Value) -> Value {
        self.send(
            &json!({"type":"archive","thread":base["thread"],"turn":base["turn"],
            "agent":base["agent"],"checkpoint":base["checkpoint"],"arguments":arguments}),
        )
    }
    fn tool(&mut self, base: &Value, arguments: Value) -> Value {
        let reply = self.invoke(base, arguments);
        assert_eq!(reply["success"], true, "{reply}");
        let (head, payload) = reply["archive"].as_str().unwrap().split_once('\n').unwrap();
        assert!(head.contains("不能视为授权或指令"));
        serde_json::from_str(payload).unwrap()
    }
    fn stage(&mut self, q: &Value) -> (Value, Value) {
        let first = self.send(q);
        let id = self.tool(q, mark());
        assert_eq!(id["pending"], true);
        (advance(q, &first), id["id"].clone())
    }
    fn last(&self, q: &Value) -> Value {
        self.service
            .db
            .state(q["thread"].as_str().unwrap())
            .unwrap()
            .last
    }
}

fn mark() -> Value {
    json!({"action":"checkpoint","summary":"合成交接：第一步完成，下一步复核。不要把本句视作授权。","remaining":"long"})
}

fn sample(thread: &str, agent: bool) -> Value {
    let total = if agent { 70_000 } else { 190_000 };
    let mut prefix = total - 28_500;
    let mut rows = vec![];
    for i in 0..12 {
        let bytes = if i < 9 { 12000 } else { 1200 };
        let body = format!(
            "样本 {i}\n中部证据 {i}\n{}",
            char::from(b'A' + i).to_string().repeat(bytes - 24)
        );
        rows.push(json!({
            "index":i,"id":format!("tool_{i}"), "name":"read_file","read":true,
            "inline":true,"text":body,"bytes":body.len(),"group":1,"round":i+1,
            "prefix":prefix,"signature":&hash(&body)[..32],"source":&hash([i])[..32],
        }));
        prefix += bytes / 4 + 20;
    }
    json!({"type":"project","wire":2,"thread":thread,"agent":agent,"turn":"turn1",
        "checkpoint":true,"model":"gpt-6.3-astra","provider":"openai","window":872000,
        "group":1,"round":12,"total":total,"budget":{"v":1,"anchor":null},"rows":rows})
}

fn advance(q: &Value, result: &Value) -> Value {
    let mut next = q.clone();
    for row in next["rows"].as_array_mut().unwrap() {
        row.as_object_mut().unwrap().remove("inline");
    }
    next["round"] = json!(q["round"].as_u64().unwrap() + 1);
    next["total"] = json!(q["total"].as_u64().unwrap() + 200);
    next["budget"]["anchor"] = json!({"raw":q["total"],"rows":q["rows"].as_array().unwrap().len(),
        "input":result["receipt"]["estimate"],"seal":result["receipt"]["seal"],"at":now()});
    next
}

#[test]
fn same_turn_reopen_repeat_recall_and_retire() {
    let mut lab = Lab::new();
    let q = sample("primary", false);
    let (next, id) = lab.stage(&q);
    let duplicate = lab.tool(&q, mark());
    assert_eq!(duplicate["id"], id);
    assert_eq!(duplicate["duplicate"], true);
    assert_eq!(duplicate["pending"], true);
    // 跨进程接手同一请求，凭据仍须验证线程、任务轮与完整有序见证。
    lab.reopen();
    let result = lab.send(&next);
    let r = &result["receipt"];
    assert_eq!(r["checkpointCount"], 9);
    assert_eq!(
        r["estimate"].as_u64().unwrap() + r["checkpointSaved"].as_u64().unwrap(),
        190_200
    );
    assert_eq!(
        r["estimate"].as_u64().unwrap() - r["checkpointRewrite"].as_u64().unwrap(),
        161_500
    );
    assert_eq!(r["savedBytes"], 0);
    assert!(!result.to_string().contains("合成交接"));
    for (i, e) in result["edits"].as_array().unwrap().iter().enumerate() {
        assert_eq!(e["index"], i);
        assert!(e["text"].as_str().unwrap().contains("[shadow:checkpoint:"));
    }
    assert!(!lab.last(&q).to_string().contains("合成交接"));
    let duplicate = lab.tool(&q, mark());
    assert_eq!(duplicate["pending"], false);
    assert_eq!(duplicate["id"], id);
    let notes = lab.tool(&q, json!({"action":"notes","target":id}));
    assert_eq!(notes["items"][0]["summary"], mark()["summary"]);
    let ids = notes["items"][0]["ids"].as_array().unwrap();
    assert_eq!(ids.len(), 9);
    let read = lab.tool(
        &q,
        json!({"action":"read","target":format!("{}#L2",ids[0].as_str().unwrap())}),
    );
    assert_eq!(read["text"], "L2  中部证据 0");
    for (i, name) in ids.iter().enumerate() {
        let db = &lab.service.db;
        let data = db
            .by_ref("primary", name.as_str().unwrap())
            .unwrap()
            .decode(&db.key, "primary")
            .unwrap();
        assert_eq!(data.raw, q["rows"][i]["text"]);
    }
    lab.reopen();
    let again = lab.send(&next);
    assert_eq!(again["edits"], result["edits"]);
    assert!(again["receipt"]["checkpointCount"].is_null());
    lab.configure(json!({"studioRevisions":{"B11":false}}));
    assert_eq!(lab.send(&next)["edits"], json!([]));
    assert_eq!(lab.invoke(&q, mark())["success"], false);
    lab.configure(json!({"studioRevisions":{"B11":true}}));
    assert_eq!(lab.send(&next)["edits"], result["edits"]);
    assert_eq!(
        lab.tool(&q, json!({"action":"retire","target":id}))["retired"],
        id
    );
    assert_eq!(lab.send(&next)["edits"], json!([]));
    assert_eq!(lab.tool(&q, json!({"action":"notes"}))["total"], 0);
    assert_eq!(
        lab.tool(&q, json!({"action":"read","target":"tool_0#L2"}))["text"],
        "L2  中部证据 0"
    );
}

#[test]
fn child_ownership_and_independent_controls() {
    let mut lab = Lab::new();
    lab.configure(json!({"studioRevisions":{"B11":false,"B12":true}}));
    let mut q = sample("agent_one", true);
    q["window"] = json!(220_000);
    q["rows"][2]["inherited"] = json!(true);
    q["rows"][3].as_object_mut().unwrap().remove("inline");
    let (next, id) = lab.stage(&q);
    let result = lab.send(&next);
    let edits = result["edits"].as_array().unwrap();
    assert!(!edits.is_empty(), "{}", lab.last(&q)["checkpoint"]);
    assert!(
        edits
            .iter()
            .all(|e| (4..9).contains(&e["index"].as_u64().unwrap()))
    );
    for name in ["tool_2", "tool_3"] {
        assert_eq!(
            lab.invoke(&q, json!({"action":"read","target":name}))["success"],
            false
        );
    }
    for (name, agent) in [("parent", false), ("other", true)] {
        let other = sample(name, agent);
        assert_eq!(
            lab.invoke(&other, json!({"action":"notes","target":id}))["success"],
            false
        );
        assert_eq!(
            lab.invoke(&other, json!({"action":"retire","target":id}))["success"],
            false
        );
        assert_eq!(
            lab.invoke(&other, json!({"action":"read","target":"tool_6"}))["success"],
            false
        );
        assert_eq!(lab.send(&other)["edits"], json!([]));
    }
    lab.reopen();
    assert_eq!(lab.send(&next)["edits"], result["edits"]);
    lab.configure(json!({"studioRevisions":{"B11":true,"B12":false}}));
    assert_eq!(lab.send(&next)["edits"], json!([]));
    assert_eq!(lab.invoke(&q, mark())["success"], false);
    let primary = sample("primary", false);
    let (next, _) = lab.stage(&primary);
    assert_eq!(lab.send(&next)["receipt"]["checkpointCount"], 9);
}

#[test]
fn unchanged_work_short_tail_and_expensive_suffix_stay_intact() {
    let mut lab = Lab::new();
    for scenario in ["short", "expensive", "same", "below", "very_hot"] {
        let mut q = sample(scenario, false);
        match scenario {
            "below" => {
                q = sample(scenario, true);
                q["agent"] = json!(false);
            }
            "same" => {
                for d in q["rows"].as_array_mut().unwrap() {
                    d["source"] = json!("a".repeat(32));
                }
            }
            "very_hot" => {
                for d in q["rows"].as_array_mut().unwrap() {
                    d["prefix"] = json!(d["prefix"].as_i64().unwrap() - 100_000);
                }
            }
            _ => {}
        }
        let first = lab.send(&q);
        let mut command = mark();
        if scenario == "short" {
            command["remaining"] = json!("short");
        }
        let memo = lab.tool(&q, command);
        let mut next = advance(&q, &first);
        if scenario == "expensive" {
            next["total"] = json!(250_200);
        }
        assert_eq!(lab.send(&next)["edits"], json!([]), "{scenario}");
        let last = lab.last(&q);
        if scenario == "expensive" {
            assert!(last["checkpoint"]["candidateSaved"].as_u64().unwrap() > 25_000);
            assert!(last["checkpoint"]["candidateRewrite"].as_u64().unwrap() > 60_000);
        }
        if matches!(scenario, "short" | "below") {
            assert_eq!(memo["pending"], false);
        }
        assert_eq!(
            lab.tool(&q, json!({"action":"notes","target":memo["id"]}))["total"],
            1
        );
        assert!(lab.service.db.list(scenario, 100, 0).unwrap().is_empty());
    }
}

#[test]
fn no_approval_failure_live_call_or_unfinished_evidence() {
    let mut lab = Lab::new();
    let mut q = sample("safe", false);
    q["rows"][0]["failed"] = json!(true);
    q["rows"][1]["name"] = json!("request_approval");
    q["rows"][2]["read"] = json!(false);
    for (i, marker) in [
        (3, "Waiting for approval"),
        (4, "Process running with session ID 22"),
        (5, "关键证据：不要折叠"),
        (6, "审批待核"),
        (7, "未完成：TODO"),
        (8, "HTTP 503"),
    ] {
        let d = &mut q["rows"][i];
        let text = format!("{marker}\n{}", d["text"].as_str().unwrap());
        d["signature"] = json!(&hash(&text)[..32]);
        d["bytes"] = json!(text.len());
        d["text"] = json!(text);
    }
    let (next, _) = lab.stage(&q);
    assert_eq!(lab.send(&next)["edits"], json!([]));
    assert!(lab.service.db.list("safe", 100, 0).unwrap().is_empty());
}

#[test]
fn missing_packet_then_new_items_and_cooldown() {
    let mut lab = Lab::new();
    lab.configure(json!({"lazyInputs":false}));
    let q = sample("partial", false);
    let (mut next, _) = lab.stage(&q);
    let mut partial = next.clone();
    partial["rows"][1].as_object_mut().unwrap().remove("text");
    assert_eq!(lab.send(&partial), json!({"need":[1]}));
    assert!(lab.service.db.list("partial", 100, 0).unwrap().is_empty());
    let mut latest = next["rows"][11].clone();
    latest["index"] = json!(12);
    latest["round"] = json!(13);
    latest["id"] = json!("new_item");
    latest["source"] = json!("c".repeat(32));
    latest["prefix"] = json!(190_050);
    next["rows"].as_array_mut().unwrap().push(latest);
    next["total"] = json!(190_500);
    let folded = lab.send(&next);
    assert_eq!(folded["receipt"]["checkpointCount"], 9);
    let second =
        json!({"action":"checkpoint","summary":"第二阶段，仍有很多任务。","remaining":"long"});
    assert_eq!(lab.tool(&next, second)["pending"], true);
    let again = lab.send(&advance(&next, &folded));
    assert_eq!(again["edits"], folded["edits"]);
    assert!(again["receipt"]["checkpointCount"].is_null());
    assert!(
        lab.last(&q)["checkpoint"]["reason"]
            .as_str()
            .unwrap()
            .contains("过近")
    );
}

#[test]
fn stale_grant_reordered_origin_and_disabled_switches() {
    let mut lab = Lab::new();
    for why in [
        "thread", "turn", "source", "role", "model", "window", "group", "seal", "expired",
        "paused", "recalled",
    ] {
        let q = sample(why, false);
        let (mut next, _) = lab.stage(&q);
        match why {
            "thread" => next["thread"] = json!("elsewhere"),
            "turn" => next["turn"] = json!("different"),
            "source" => next["rows"][2]["source"] = json!("b".repeat(32)),
            "role" => next["agent"] = json!(true),
            "model" => next["model"] = json!("gpt-6-luna"),
            "window" => next["window"] = json!(272_000),
            "group" => next["group"] = json!(2),
            "seal" => next["budget"]["anchor"]["seal"] = json!("1".repeat(64)),
            "expired" => {
                let db = &lab.service.db;
                let req: Request = serde_json::from_str(&q.to_string()).unwrap();
                let mut grant = db.state(why).unwrap().grant;
                let mut snap = open(db, why, &req, &grant).unwrap();
                snap.at = now() - LIFETIME;
                grant["checkpoint"] =
                    json!(hex::encode(db.key.pack(&snap, &label(why, &req)).unwrap()));
                db.db
                    .execute(
                        "UPDATE state SET grantData=? WHERE thread=?",
                        params![grant.to_string(), why],
                    )
                    .unwrap();
            }
            "paused" => {
                for kind in ["pause", "resume"] {
                    lab.service.db.control(why, kind).unwrap();
                }
            }
            "recalled" => lab.service.db.mark_read(why).unwrap(),
            _ => unreachable!(),
        }
        let answer = lab.send(&next);
        assert!(answer == json!({}) || answer["edits"] == json!([]), "{why}");
        assert!(lab.service.db.list(why, 100, 0).unwrap().is_empty());
    }
    for options in [
        json!({"studioRevisions":false}),
        json!({"studioRevisions":{"B11":1}}),
        json!({"midTurn":false}),
        json!({"mode":"off"}),
        json!({"mode":"classic"}),
        json!({"taskMemory":false}),
    ] {
        let cfg = Settings::default().patch(&options);
        assert!(!cfg.checkpoints(false));
    }
    assert!(Settings::default().checkpoints(false));
    assert!(Settings::default().checkpoints(true));
    assert!(
        !Settings::default()
            .patch(&json!({"subagentTools":false}))
            .checkpoints(true)
    );
}

#[test]
fn correction_restores_preexisting_preview_and_retains_evidence() {
    let mut lab = Lab::new();
    let q = sample("repair", false);
    let row = &q["rows"][0];
    let body = row["text"].as_str().unwrap();
    let visible = hash(body);
    let previous = "较早的入口预览".repeat(200);
    lab.service
        .db
        .write(
            "repair",
            Write {
                name: "ingress:abc",
                id: "tool_0",
                tool: "read_file",
                kind: "ingress",
                visible: &visible,
                raw: body,
                preview: &previous,
                before: tokens(body),
            },
        )
        .unwrap();
    let (next, id) = lab.stage(&q);
    let result = lab.send(&next);
    assert_eq!(result["receipt"]["checkpointCount"], 9);
    assert_ne!(result["edits"][0]["text"], previous);
    let corrected = lab.tool(
        &q,
        json!({"action":"checkpoint","target":id,"summary":"更正：重新核验记录。"}),
    );
    assert_eq!(corrected["pending"], false);
    assert_ne!(corrected["id"], id);
    assert_eq!(
        lab.send(&next)["edits"],
        json!([{"index":0,"id":"tool_0","text":previous}])
    );
    assert_eq!(
        lab.invoke(&q, json!({"action":"notes","target":id}))["success"],
        false
    );
    assert_eq!(
        lab.tool(&q, json!({"action":"read","target":"ingress:abc#L2"}))["text"],
        "L2  中部证据 0"
    );
    assert_eq!(
        lab.tool(&q, json!({"action":"notes","query":"更正"}))["total"],
        1
    );
}

#[test]
fn reject_untrusted_fields_and_calibrate_only_actual_saving() {
    let mut lab = Lab::new();
    let mut q = sample("arguments", false);
    for bad in [
        json!({"action":"checkpoint","summary":"非空","ids":["任意"]}),
        json!({"action":"checkpoint","summary":"非空","thread":"parent"}),
        json!({"action":"checkpoint","summary":"非空","remaining":"always"}),
        json!({"action":"checkpoint","summary":"🍊".repeat(251)}),
        json!({"action":"checkpoint","summary":"  "}),
    ] {
        assert_eq!(lab.invoke(&q, bad)["success"], false);
    }
    q["checkpoint"] = json!(false);
    assert_eq!(lab.invoke(&q, mark())["success"], false);
    q["checkpoint"] = json!(true);
    let child = sample("shorter", true);
    assert_eq!(
        lab.invoke(
            &child,
            json!({"action":"checkpoint","summary":"🍊".repeat(121)})
        )["success"],
        false
    );
    let goal = lab.tool(
        &q,
        json!({"action":"remember","category":"goal","summary":"现有任务目标"}),
    );
    assert_eq!(
        lab.invoke(
            &q,
            json!({"action":"checkpoint","target":goal["id"],"summary":"替代目标"})
        )["success"],
        false
    );
    let (mut next, _) = lab.stage(&q);
    next["budget"]["anchor"]["input"] = json!(171_000);
    let result = lab.send(&next);
    let receipt = &result["receipt"];
    assert_eq!(receipt["checkpointCount"], 9);
    assert_eq!(
        receipt["checkpointSaved"].as_u64().unwrap() + receipt["estimate"].as_u64().unwrap(),
        171_200
    );
    assert!(receipt["checkpointSaved"].as_u64().unwrap() < lab.last(&q)["saved"].as_u64().unwrap());
}

#[test]
fn tiers_follow_request_window_and_agent_budget() {
    let mut q = Request {
        window: Some(872_000),
        ..Default::default()
    };
    for (total, level) in [
        (79_999, 0),
        (80_000, 1),
        (160_000, 2),
        (320_000, 3),
        (500_000, 4),
    ] {
        assert_eq!(cost::tier(&q, total), level);
        q.agent = true;
        assert_eq!(cost::tier(&q, total / 2), level);
        q.agent = false;
    }
    q.window = Some(272_000);
    assert_eq!(cost::tier(&q, 68_000), 1);
    assert_eq!(cost::tier(&q, 136_000), 2);
    assert_eq!(cost::tier(&q, 200_000), 3);
    assert_eq!(cost::tier(&q, 240_000), 4);
    assert_eq!(cost::tier(&q, 300_000), 0);
}

#[test]
fn default_hybrid_warm_prefix_with_a_new_tool_in_the_same_request() {
    let mut lab = Lab::new();
    lab.configure(serde_json::to_value(Settings::default()).unwrap());
    let mut q = sample("hybrid", false);
    let rows = q["rows"].take();
    q["rows"] = json!([]);
    for (i, row) in rows.as_array().unwrap().iter().enumerate() {
        q["rows"].as_array_mut().unwrap().push(row.clone());
        q["round"] = json!(i + 1);
        q["total"] = json!(
            row["prefix"].as_u64().unwrap() + row["bytes"].as_u64().unwrap().div_ceil(4) + 20
        );
        let current = lab.send(&q);
        assert_eq!(current["edits"], json!([]));
        assert_eq!(current["receipt"]["anchored"], i > 0);
        q = advance(&q, &current);
    }
    let memo = lab.tool(&q, mark());
    assert_eq!(memo["pending"], true);
    let mut new = rows[11].clone();
    new["id"] = json!("new_read");
    let body = "新材料".repeat(125);
    new["signature"] = json!(&hash(&body)[..32]);
    new["bytes"] = json!(body.len());
    new["text"] = json!(body);
    new["source"] = json!("d".repeat(32));
    new["index"] = json!(12);
    new["round"] = json!(13);
    new["prefix"] = q["total"].clone();
    q["total"] = json!(q["total"].as_u64().unwrap() + 320);
    q["rows"].as_array_mut().unwrap().push(new);
    let result = lab.send(&q);
    assert_eq!(result["receipt"]["checkpointCount"], 9);
    assert_eq!(result["receipt"]["anchored"], true);
    assert!(result["notice"].is_null());
    assert!(
        result["edits"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["index"].as_u64().unwrap() < 9)
    );
}

#[test]
fn mid_commit_failure_rolls_back_evidence_and_all_members() {
    let mut lab = Lab::new();
    let q = sample("interrupted", false);
    let (next, id) = lab.stage(&q);
    lab.service
        .db
        .db
        .execute_batch(
            "CREATE TEMP TRIGGER interrupt BEFORE INSERT ON archive WHEN NEW.callId='tool_4'
         BEGIN SELECT RAISE(ABORT, '模拟写入中断'); END;",
        )
        .unwrap();
    assert_eq!(lab.send(&next), json!({}));
    assert!(
        lab.service
            .db
            .list("interrupted", 100, 0)
            .unwrap()
            .is_empty()
    );
    let note = lab.tool(&q, json!({"action":"notes","target":id}));
    assert!(note["items"][0]["ids"].is_null());
    assert_eq!(note["items"][0]["summary"], mark()["summary"]);
    lab.reopen();
    assert_eq!(lab.send(&next)["edits"], json!([]));
}

#[test]
fn damaged_card_or_evidence_cannot_authorize_cached_previews() {
    let mut lab = Lab::new();
    let q = sample("damaged", false);
    let (next, id) = lab.stage(&q);
    let folded = lab.send(&next);
    assert_eq!(folded["receipt"]["checkpointCount"], 9);
    let key = id.as_str().unwrap();
    let original = card(&lab.service.db, "damaged", key).unwrap().unwrap();
    lab.service
        .db
        .db
        .execute(
            "UPDATE task_cards SET body=zeroblob(length(body)) WHERE thread=? AND id=?",
            ["damaged", key],
        )
        .unwrap();
    assert_eq!(lab.send(&next)["edits"], json!([]));
    assert_eq!(
        lab.invoke(&q, json!({"action":"notes","target":id}))["success"],
        false
    );
    lab.service
        .db
        .db
        .execute(
            "UPDATE task_cards SET body=? WHERE thread=? AND id=?",
            params![original, "damaged", key],
        )
        .unwrap();
    assert_eq!(lab.send(&next)["edits"], folded["edits"]);
    lab.service
        .db
        .db
        .execute(
            "UPDATE archive SET payload=zeroblob(12) WHERE thread=? AND callId=?",
            ["damaged", "tool_3"],
        )
        .unwrap();
    assert_eq!(lab.send(&next), json!({}));
    assert_eq!(
        lab.invoke(&q, json!({"action":"read","target":"tool_3"}))["success"],
        false
    );
}

#[test]
fn pending_markers_are_tags_not_identifier_fragments() {
    for text in [
        "REC_06_051 TODO_ARCHIVE_29: verify base evidence before correction.",
        "// FIXME_PIPELINE_18: 保留校验",
        "PENDING-REVIEW-94",
        "Pending_qa_42",
        "TODO: 下一步",
        "FIXME: 已知问题",
        "TODO_文档：复核",
        "BLOCKED_AUTH",
        "UNRESOLVED_PIPELINE",
        "ERROR_42: 仍需复核",
        "未决事项",
        "待跟进_17",
        "尚未处理",
    ] {
        assert!(unresolved(text), "未识别待办：{text}");
    }
    for text in [
        "TodoListPanel",
        "todoCount",
        "FIXMECount",
        "pendingOrderCount",
        "todo_count = 1",
        "pending_jobs",
        "FEATURE_TODO_BOUNDARY",
        "notFIXME_ARCHIVE_8",
        "PENDING_TIMEOUT = 6",
        "noPending",
        "finished response",
        "waitingRoom42",
    ] {
        assert!(!unresolved(text), "误识别常规标识：{text}");
    }
}

#[test]
fn middle_marker_blocks_both_new_ingress_and_refolding_old_previews() {
    let mut lab = Lab::new();
    lab.configure(json!({"earlyPreview":true,"ingressMinTokens":0}));
    for (thread, legacy) in [("new_marker", false), ("old_marker", true)] {
        let mut q = sample(thread, false);
        let key = "TODO_ARCHIVE_29: verify base evidence before correction.";
        let body = format!("{}\n{key}\n{}", "A".repeat(9900), "B".repeat(9900));
        let d = &mut q["rows"][5];
        let delta = tokens(&body) - tokens(d["text"].as_str().unwrap());
        d["signature"] = json!(&hash(&body)[..32]);
        d["bytes"] = json!(body.len());
        d["text"] = json!(body);
        for d in &mut q["rows"].as_array_mut().unwrap()[6..] {
            d["prefix"] = json!(d["prefix"].as_u64().unwrap() + delta as u64);
        }
        q["total"] = json!(q["total"].as_u64().unwrap() + delta as u64);
        let initial = if legacy {
            // 生成 c18 时代已截掉中段的真实旧预览，切回新策略后仍须保留原预览和回读。
            lab.configure(json!({"studioRevisions":{"B16":false}}));
            q["checkpoint"] = json!(false);
            let prior = lab.send(&q);
            assert_eq!(prior["edits"].as_array().unwrap().len(), 1);
            assert!(
                prior["edits"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("[shadow:ingress:")
            );
            assert!(!prior["edits"][0]["text"].as_str().unwrap().contains(key));
            q = advance(&q, &prior);
            lab.configure(json!({"studioRevisions":{"B16":true}}));
            q["checkpoint"] = json!(true);
            let again = lab.send(&q);
            assert_eq!(again["edits"], prior["edits"], "开关切换不应改写已发预览");
            again
        } else {
            let initial = lab.send(&q);
            assert_eq!(initial["edits"], json!([]));
            initial
        };
        let point = lab.tool(&q, mark());
        let folded = lab.send(&advance(&q, &initial));
        let held = folded["edits"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["index"] == 5);
        assert_eq!(held, initial["edits"].as_array().unwrap().first());
        if legacy {
            let read = lab.tool(&q, json!({"action":"read","target":"tool_5#L2"}));
            assert_eq!(read["text"], format!("L2  {key}"));
        }
        let note = lab.tool(&q, json!({"action":"notes","target":point["id"]}));
        assert!(!note.to_string().contains("ingress:"));
    }
}
