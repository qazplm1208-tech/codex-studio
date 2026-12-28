//! B15 只用临时库和合成原件。以真实 SQL 事务确认计数、失败回滚与跨进程可见性。
use super::*;
use crate::model::Request;
use crate::util::hash;
use crate::vault::Write;

const ID: &str = "recall-turns";

fn insert(db: &Vault, id: &str, name: &str, raw: &str) {
    let tx = db.transaction().unwrap();
    db.ensure(ID).unwrap();
    db.write(
        ID,
        Write {
            id,
            name,
            kind: "ingress",
            tool: "read_file",
            visible: &hash(raw),
            raw,
            preview: "已归档",
            before: tokens(raw),
        },
    )
    .unwrap();
    tx.commit().unwrap();
}

fn archive(db: &Vault, args: Value, turn: Option<&str>) -> Value {
    db.tool_in_turn(ID, &args, false, false, turn).unwrap()
}
fn signal(db: &Vault, turn: Option<&str>, group: u32) -> f64 {
    let tx = db.transaction().unwrap();
    let q = Request {
        turn: turn.map(str::to_owned),
        group,
        ..Default::default()
    };
    let n = db.recall_signal(ID, &q, true).unwrap();
    tx.commit().unwrap();
    n
}
fn status(db: &Vault) -> Value {
    db.status(ID, &db.settings().unwrap()).unwrap()
}

#[test]
fn same_source_per_turn_preserves_real_read_count() {
    let root = tempfile::tempdir().unwrap();
    let db = Vault::open(&root.path().join("live-compact")).unwrap();
    let large = "有界 🐳".repeat(8100) + "\n第二行";
    insert(&db, "first", "ingress:1", &large);
    insert(&db, "second", "ingress:2", "下一份原文\n第二行");
    insert(&db, "third", "ingress:3", "第三份独立工具\n另一个结果");
    assert_eq!(signal(&db, Some("A"), 1), 0.0);
    let command = |target: &str| json!({"action":"read","target":target});
    let first_args = json!({"action":"read","target":"first","query":"查不到的词语"});
    assert_eq!(archive(&db, first_args, None)["text"], "");
    assert_eq!(status(&db)["economicReads"], 0);
    let page = archive(&db, command("first"), Some("A"));
    assert!(page["nextColumn"].is_number());
    archive(
        &db,
        json!({"action":"read","target":"ingress:1","offset":1,"column":page["nextColumn"]}),
        Some("A"),
    );
    archive(&db, command("[shadow:ingress:1]#L2"), None);
    archive(
        &db,
        json!({"action":"read","ids":["first","second","second#L2","third","ingress:3"]}),
        Some("A"),
    );
    let sample = status(&db);
    assert_eq!(sample["reads"], 5);
    assert_eq!(sample["economicReads"], 3);
    assert_eq!(sample["economicWeight"], 3.0);
    assert_eq!(sample["recallFeedback"]["empty"], 1);
    assert_eq!(sample["recallFeedback"]["batches"], 1);
    assert_eq!(signal(&db, Some("A"), 1), 3.0);
    let other = Vault::open(&root.path().join("live-compact")).unwrap();
    let failed = json!({"action":"read","ids":["first","invalid"]});
    assert!(
        other
            .tool_in_turn(ID, &failed, false, false, Some("A"))
            .is_err()
    );
    assert!(
        other
            .tool_in_turn("other", &command("first"), false, false, Some("A"))
            .is_err()
    );
    assert_eq!(status(&db)["reads"], 5);
    assert_eq!(signal(&other, Some("B"), 2), 3.0);
    assert_eq!(signal(&other, Some("B"), 2), 3.0);
    assert_eq!(signal(&db, Some("C"), 3), 2.7);
    archive(&db, command("first"), Some("C"));
    archive(&other, command("first"), Some("A"));
    archive(&other, command("first"), None);
    let sample = status(&db);
    assert_eq!(sample["reads"], 8);
    assert_eq!(sample["economicReads"], 4);
    assert_eq!(sample["economicWeight"], 3.7);
    assert_eq!(sample["recallFeedback"]["stale"], 1);
    assert_eq!(sample["recallFeedback"]["silentTurns"], 1);
    assert_eq!(other.recall_signal(ID, &Request::default(), false), None);
}

#[test]
fn checked_reference_wins_over_alias_and_feedback_never_discloses_payload() {
    let root = tempfile::tempdir().unwrap();
    let db = Vault::open(&root.path().join("live-compact")).unwrap();
    insert(&db, "source", "ingress:original", "真实引用原件\n保留");
    insert(
        &db,
        "ingress:original",
        "ingress:shadow",
        "另一份同名调用结果",
    );
    let result = db
        .tool(
            ID,
            &json!({"action":"read","target":"ingress:original#L1"}),
            false,
            false,
        )
        .unwrap();
    assert_eq!(result["text"], "L1  真实引用原件");
    let result = db
        .read(ID, &json!({"target":"ingress:original#L1"}), false)
        .unwrap();
    assert_eq!(result["text"], "L1  真实引用原件");
    assert_eq!(status(&db)["reads"], 1);
    let witness = "轮次-仅作为键-不得明文存储";
    assert_eq!(signal(&db, Some(witness), 1), 1.0);
    let bytes: Vec<u8> = db
        .db
        .query_row(
            "SELECT body FROM recall_feedback_v1 WHERE thread=?",
            [ID],
            |row| row.get(0),
        )
        .unwrap();
    for s in [witness, "ingress:original", "真实引用原件"] {
        assert!(!bytes.windows(s.len()).any(|p| p == s.as_bytes()));
    }
    db.db
        .execute("UPDATE recall_feedback_v1 SET body=zeroblob(7)", [])
        .unwrap();
    assert_eq!(
        db.recall_signal(
            ID,
            &Request {
                turn: Some(witness.into()),
                group: 1,
                ..Default::default()
            },
            true
        ),
        None
    );
    assert_eq!(
        archive(&db, json!({"action":"read","target":"source#L2"}), None)["text"],
        "L2  保留"
    );
    assert_eq!(status(&db)["reads"], 2);
    assert_eq!(status(&db)["economicReads"], Value::Null);
}

#[test]
fn hit_preserves_order_and_utf16_cursor() {
    let prefix = "İ🧪夜012345".repeat(2580);
    let target = "涨幅 K-1.03700e-6 µm";
    let line = format!("{prefix}{target} — 另一次 {target}{}", "🐳".repeat(13300));
    let raw = format!("第一行\r\n{line}\r\n最后一行");
    let query = "涨幅 k-1.03700e-6 µm";
    for available in [2000usize, 3000, 12000] {
        let mut join = String::new();
        let mut args = json!({"query":query});
        for index in 0..80 {
            let result = source_page(&raw, "sample", &args, "ingress:1", available, true);
            let page = result["text"].as_str().unwrap();
            let body = page.strip_prefix("L2  ").unwrap();
            let hit = &result["hit"];
            assert!(units(page) + units(hit["text"].as_str().unwrap_or("")) <= available);
            if index == 0 {
                assert_eq!(hit["line"], 2);
                assert_eq!(hit["more"], true);
                assert_eq!(hit["matchColumn"], units(&prefix) + 1);
                let start = (hit["column"].as_u64().unwrap() - 1) as usize;
                assert!(
                    line[head(&line, start).len()..].starts_with(hit["text"].as_str().unwrap())
                );
                assert!(hit["text"].as_str().unwrap().contains(target));
                assert!(!body.contains(target));
            } else {
                assert!(hit.is_null())
            }
            join.push_str(body);
            if result["nextOffset"].is_null() {
                break;
            }
            args["column"] = result["nextColumn"].clone();
            args["offset"] = result["nextOffset"].clone();
            assert_eq!(args["offset"], 2);
            assert_eq!(args["column"], units(&join) + 1);
        }
        assert_eq!(join, line);
    }
    let old = source_page(&raw, "sample", &json!({"query":query}), "r", 12000, false);
    assert!(old.get("hit").is_none());
    assert_eq!(units(old["text"].as_str().unwrap()).abs_diff(12000), 1);
    let outside = source_page(&raw, "r#L1", &json!({"query":query}), "r", 12000, true);
    assert_eq!(outside["text"], "");
    assert!(outside.get("hit").is_none());
}

#[test]
fn clipped_later_row_or_whitespace_does_not_drop_original() {
    let first = format!("命中{}", "甲".repeat(1900));
    let second = format!("{}命中", "🔵".repeat(4400));
    let raw = format!("{first}\n{second}");
    let one = source_page(&raw, "r", &json!({"query":"命中"}), "r", 2000, true);
    let body = one["text"].as_str().unwrap();
    assert_eq!(body, format!("L1  {first}"));
    assert_eq!(one["nextOffset"], 2);
    assert_eq!(one["nextColumn"], 1);
    let page = source_page(
        &raw,
        "r",
        &json!({"query":"命中","offset":2}),
        "r",
        2000,
        true,
    );
    assert_eq!(page["hit"]["matchColumn"], 8801);
    let blank = source_page("\n  \n\t", "r", &json!({}), "r", 2000, true);
    assert!(!has_content(&blank));
}

#[test]
fn remote_hit_is_short_but_all_pages_still_form_the_original_line() {
    let marker = "定位样本🍎9.01e-310";
    // 第 160 个 UTF-16 单元正是补充字符的高代理项；行首不得切开该字符。
    let prefix = format!("{}🧪{}", "甲".repeat(159), "前缀文".repeat(26612) + "乙");
    assert_eq!(units(&prefix), 79998);
    let line = format!("{prefix}{marker}{}", "核对结束🐳".repeat(2600));
    let raw = format!("非目标行\n也非目标行\n{line}\n范围外{marker}");
    let args = json!({"query":marker});
    let first = source_page(&raw, "r#L2-L3", &args, "r", 12000, true);
    assert_eq!(first["hit"]["line"], 3);
    assert_eq!(first["hit"]["matchColumn"], 79999);
    assert!(first["hit"]["text"].as_str().unwrap().contains(marker));
    assert_eq!(first["text"], format!("L3  {}", "甲".repeat(159)));
    assert_eq!(first["nextOffset"], 3);
    assert_eq!(first["nextColumn"], 160);
    assert!(
        first.to_string().len() < 2200,
        "远端命中首屏不得继续发送大段无关前缀"
    );
    let mut joined = String::new();
    let mut page = first;
    for i in 0..20 {
        if i > 0 {
            assert!(page.get("hit").is_none(), "重复发送命中窗");
        }
        let value = page["text"].as_str().unwrap().strip_prefix("L3  ").unwrap();
        if i == 1 {
            assert!(value.starts_with("🧪"));
            assert!(units(value) > 11000)
        }
        joined.push_str(value);
        if page["nextColumn"].is_null() {
            break;
        }
        assert_eq!(page["nextColumn"], units(&joined) + 1);
        page = source_page(
            &raw,
            "r#L2-L3",
            &json!({"query":marker,"offset":page["nextOffset"],"column":page["nextColumn"]}),
            "r",
            12000,
            true,
        );
    }
    assert_eq!(joined, line);
    // 无查询、靠前即可见的查询以及关闭 B15 都不改变原来的文本或下一位置。
    for opt in [
        json!({}),
        json!({"query":"甲"}),
        json!({"query":"不可见关键字"}),
    ] {
        assert_eq!(
            source_page(&raw, "r", &opt, "r", 12000, true),
            source_page(&raw, "r", &opt, "r", 12000, false)
        );
    }
    let old = source_page(&raw, "r#L2-L3", &args, "r", 12000, false);
    assert!(old.get("hit").is_none());
    assert!(units(old["text"].as_str().unwrap()) > 11000);
}
