//! 合成行协议只走测试服务；不读取真实凭据、模型用量或会话。
use super::*;

fn configured(flags: Value) -> Lab {
    let mut lab = Lab::new();
    lab.configure(json!({"usageStats":true,"cacheDiagnostics":true,"studioRevisions":flags}));
    lab
}

fn pulse(q: &mut Value, sequence: u32) {
    let input = q["budget"]["anchor"]["input"].as_u64().unwrap();
    q["budget"]["feedback"] = json!({"v":1,"sequence":sequence,"paired":true,
        "input":input,"cached":input-900,"write":0,"output":30,"projected":false,
        "rewrite":0,"recovered":false});
}

#[test]
fn decision_is_new_once_and_carried_until_retired() {
    let mut lab = configured(json!({}));
    let q = sample("evidence", false);
    let seed = lab.send(&q);
    assert_eq!(seed["receipt"]["phase"]["reason"], "none");
    let memo = lab.tool(&q, mark());
    let next = advance(&q, &seed);
    let projected = lab.send(&next);
    let first = &projected["receipt"];
    assert_eq!(first["phase"]["reason"], "applied");
    assert_eq!(first["phase"]["carried"], first["checkpointSaved"]);
    let later = advance(&next, &projected);
    let again = lab.send(&later);
    assert_eq!(again["receipt"]["phase"]["reason"], "none");
    assert_eq!(again["receipt"]["phase"]["chain"], first["phase"]["chain"]);
    assert_eq!(
        again["receipt"]["phase"]["carried"],
        first["checkpointSaved"]
    );
    assert!(again["receipt"]["checkpointCount"].is_null());
    let stats = lab.last(&q);
    assert!(stats["phase"].get("chain").is_none());
    assert!(!stats.to_string().contains(memo["id"].as_str().unwrap()));
    lab.tool(&q, json!({"action":"retire","target":memo["id"]}));
    let restored = lab.send(&advance(&later, &again));
    assert_eq!(restored["receipt"]["phase"]["carried"], 0);
    assert!(restored["receipt"]["phase"].get("chain").is_none());
}

#[test]
fn backoff_is_bounded_optional_and_yields_to_changed_work() {
    for enabled in [true, false] {
        let mut lab = configured(json!({"B18":enabled}));
        let mut q = sample("budget", false);
        q["total"] = json!(250_000);
        let mut first = lab.send(&q);
        for (n, delay) in [2, 1, 4, 3, 2, 1, 8, 7].into_iter().enumerate() {
            let mut m = mark();
            m["summary"] = json!(format!("合成交接第 {n} 次"));
            assert_eq!(lab.tool(&q, m)["pending"], true);
            q = advance(&q, &first);
            first = lab.send(&q);
            let phase = &first["receipt"]["phase"];
            assert_eq!(phase["backoff"], if enabled { delay } else { 0 });
            assert_eq!(
                phase["reason"],
                if !enabled || [0, 2, 6].contains(&n) {
                    "cost"
                } else {
                    "backoff"
                }
            );
            assert_eq!(first["edits"], json!([]));
        }
        // 工作量发生实质变化时，不等到旧的截止步。
        let mut fresh = advance(&q, &first);
        fresh["total"] = json!(fresh["total"].as_u64().unwrap() + 10_000);
        assert_eq!(lab.send(&fresh)["receipt"]["phase"]["backoff"], 0);
    }
}

#[test]
fn notices_need_an_actual_previous_offer_and_invalid_does_not_stall_pressure() {
    let mut ledger = Ledger::default();
    let cfg = Settings::default();
    let mut q: Request = serde_json::from_str(&sample("notice", false).to_string()).unwrap();
    q.budget["anchor"] =
        json!({"rows":12,"raw":190000,"input":190000,"at":now(),"seal":hash("[]")});
    let mut state = State::default();
    let plan = Plan::make(&q, 12, &mut [], &state, &cfg).unwrap();
    for step in [12, 13, 14] {
        q.round = step;
        assert_eq!(
            ledger
                .begin(&q, &cfg, &[], &state, &plan, None)
                .unwrap()
                .backoff,
            0
        );
    }
    state.last = json!({"stage":true});
    state.grant = json!({"refs":["x"]});
    q.round += 1;
    assert_eq!(
        ledger
            .begin(&q, &cfg, &[], &state, &plan, None)
            .unwrap()
            .backoff,
        2
    );
    state.force = true;
    assert_eq!(
        ledger
            .begin(&q, &cfg, &[], &state, &plan, None)
            .unwrap()
            .backoff,
        0
    );
    state.force = false;
    state.grant = Value::Null;
    q.budget["stageEvent"] = json!("rejected");
    q.round += 1;
    assert_eq!(
        ledger
            .begin(&q, &cfg, &[], &state, &plan, None)
            .unwrap()
            .backoff,
        2
    );
    ledger.started = now() - 121_000;
    q.budget["stageEvent"] = Value::Null;
    assert_eq!(
        ledger
            .begin(&q, &cfg, &[], &state, &plan, None)
            .unwrap()
            .backoff,
        0
    );
    q.window = Some(201_000);
    q.budget["stageEvent"] = json!("unavailable");
    assert_eq!(
        ledger
            .begin(&q, &cfg, &[], &state, &plan, None)
            .unwrap()
            .backoff,
        0
    );
}

#[test]
fn observed_heat_tightens_but_missing_feedback_and_switches_keep_baseline() {
    for scenario in [
        "warm",
        "unreported",
        "unpaired",
        "stale",
        "duplicate",
        "b14",
        "b20",
        "unknown",
        "route_off",
        "stats_off",
        "diag_off",
    ] {
        let mut lab = configured(json!({"B14":scenario!="b14","B20":scenario!="b20","B18":false}));
        lab.configure(
            json!({"routeMonitor":scenario!="route_off","usageStats":scenario!="stats_off",
            "cacheDiagnostics":scenario!="diag_off"}),
        );
        let mut q = sample(scenario, false);
        let mut first = lab.send(&q);
        for i in 1..=3 {
            if i == 3 {
                assert_eq!(lab.tool(&q, mark())["pending"], true);
            }
            q = advance(&q, &first);
            pulse(&mut q, if scenario == "duplicate" { 1 } else { i });
            match scenario {
                "unreported" => q["budget"]["feedback"]["cached"] = Value::Null,
                "unpaired" => q["budget"]["feedback"]["paired"] = json!(false),
                "stale" => q["budget"]["feedback"]["input"] = json!(1),
                "unknown" => q["budget"]["feedback"] = Value::Null,
                _ => {}
            }
            if i == 3 {
                q["total"] = json!(194_000);
            }
            first = lab.send(&q);
        }
        let r = &first["receipt"];
        if scenario == "warm" {
            assert_eq!(r["phase"]["mode"], "guarded");
            assert_eq!(r["phase"]["reason"], "cache");
            assert!(r["checkpointCount"].is_null());
        } else {
            assert_eq!(r["checkpointCount"], 9, "{scenario}");
            if matches!(scenario, "b14" | "stats_off" | "diag_off") {
                assert!(r["phase"].is_null());
                assert!(lab.last(&q)["phase"].is_null());
            } else {
                assert_eq!(r["phase"]["mode"], "base");
            }
        }
    }
}

#[test]
fn only_continuous_late_recovery_can_select_strict_mode() {
    for case in ["late", "pending", "broken", "early", "switch", "off"] {
        let mut lab = configured(json!({"B20":case!="off"}));
        let seed = sample(case, false);
        let (mut q, _) = lab.stage(&seed);
        let mut r = lab.send(&q);
        assert_eq!(r["receipt"]["checkpointCount"], 9);
        assert_eq!(r["receipt"]["phase"]["horizon"], 7);
        for step in 0..=12 {
            q = advance(&q, &r);
            pulse(&mut q, step + 4);
            if step == 0 {
                q["budget"]["feedback"]["projected"] = json!(true);
                q["budget"]["feedback"]["rewrite"] = r["receipt"]["checkpointRewrite"].clone();
                q["budget"]["feedback"]["cached"] = json!(50000);
            }
            if step == 4 && case == "broken" {
                q["budget"]["feedback"] = Value::Null;
            }
            if step >= 5 && case == "switch" {
                q["host"] = json!("changed.local");
            }
            if case != "pending" && step == if case == "early" { 6 } else { 9 } {
                q["budget"]["feedback"]["recovered"] = json!(true);
            }
            r = lab.send(&q);
            // 仅 9 − 7 = 2 次评估临时调严。单次异常、尚在跟踪、缺样或切换均不推断。
            assert_eq!(
                r["receipt"]["phase"]["mode"] == "strict",
                case == "late" && matches!(step, 9 | 10),
                "{case} 第 {step} 步"
            );
        }
    }
}

#[test]
fn hot_guard_resets_on_missing_route_or_changed_scope() {
    let mut ledger = Ledger::default();
    let cfg = Settings::default().patch(&json!({"usageStats":true}));
    let mut frame = sample("privacy", false);
    frame["budget"]["anchor"] =
        json!({"rows":12,"raw":190000,"input":190000,"at":now(),"seal":hash("[]")});
    let state = State::default();
    for i in 1..=8 {
        pulse(&mut frame, i);
        if i == 8 {
            frame["host"] = json!("other.local");
        }
        let q: Request = serde_json::from_str(&frame.to_string()).unwrap();
        let plan = Plan::make(&q, 12, &mut [], &state, &cfg).unwrap();
        let options = cfg.clone().patch(&json!({"routeMonitor":i!=4}));
        let advice = ledger
            .begin(&q, &options, &[], &state, &plan, None)
            .unwrap();
        assert_eq!(advice.hot, matches!(i, 2 | 3 | 6 | 7));
        assert_eq!(
            advice.mode == crate::checkpoint::economy::Mode::Guarded,
            matches!(i, 3 | 7)
        );
    }
}

#[test]
fn verified_sources_affect_only_marginal_stage_not_every_future_read() {
    for scenario in [
        "none", "single", "paging", "empty", "three", "four", "disabled", "pressure", "large",
        "agent",
    ] {
        let mut lab = configured(json!({"B15":scenario!="disabled"}));
        lab.configure(json!({"earlyPreview":true,"ingressMinTokens":0}));
        let mut q = sample(scenario, scenario == "agent");
        // 同一批真实密封原件：只有命中的不同来源才增加有效权重。
        for i in 0..4 {
            let raw = format!("原件 {i}\n用于回读的第 2 行\n第 3 行\n第 4 行");
            let name = format!("ingress:{i}");
            lab.service
                .db
                .write(
                    scenario,
                    Write {
                        name: &name,
                        id: &format!("prior-{i}"),
                        tool: "read_file",
                        kind: "ingress",
                        visible: &hash(&raw),
                        raw: &raw,
                        preview: "短预览",
                        before: tokens(&raw),
                    },
                )
                .unwrap();
        }
        let reads = match scenario {
            "none" => 0,
            "single" => 1,
            "three" => 3,
            _ => 4,
        };
        for i in 0..reads {
            let mut request = json!({"action":"read","target":format!("ingress:{i}"),"limit":1});
            if scenario == "paging" {
                request["target"] = json!("ingress:0");
                request["offset"] = json!(i + 1);
            }
            if scenario == "empty" {
                request["query"] = json!("并不存在的文字");
            }
            lab.tool(&q, request);
        }
        let size = if scenario == "large" { 62000 } else { 16400 };
        let text = "测试数据X".repeat(size / 13 + 1);
        q["rows"] = json!([{"id":"new","index":0,"read":true,"inline":true,"text":text,"name":"read_file",
            "bytes":text.len(),"round":1,"group":1,"prefix":32000,"signature":&hash(&text)[..32],"source":&hash("now")[..32]}]);
        q["window"] = json!(272000);
        q["total"] = json!(if scenario == "pressure" {
            220000
        } else {
            54000
        });
        q["round"] = json!(1);
        let result = lab.send(&q);
        assert_eq!(
            result["edits"].as_array().unwrap().len(),
            1,
            "首次预览不应因历史回读失效：{scenario}"
        );
        if matches!(scenario, "large" | "agent") {
            continue;
        }
        let mut stage = sample(scenario, false);
        if scenario == "pressure" {
            stage["window"] = json!(280000);
        }
        let (mut next, _) = lab.stage(&stage);
        next["total"] = json!(194_600);
        let projected = lab.send(&next);
        let status = lab.last(&next);
        let reserve = status["checkpoint"]["recallReserve"].as_u64().unwrap_or(0);
        if scenario == "four" {
            assert_eq!(reserve, 256);
            assert_eq!(projected["receipt"]["phase"]["reason"], "cost", "{status}");
            assert_eq!(projected["edits"], json!([]));
        } else {
            assert_eq!(reserve, 0);
            assert_eq!(
                projected["receipt"]["checkpointCount"], 9,
                "{scenario}: {status}"
            );
        }
    }
    assert_eq!(
        crate::policy::recall_reserve(Some(12.0), 100_000, 872_000),
        512
    );
    assert_eq!(
        crate::policy::recall_reserve(Some(3.6), 100_000, 872_000),
        0
    );
}
