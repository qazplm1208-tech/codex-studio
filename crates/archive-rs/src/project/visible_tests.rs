//! 先用真实事务签发第二页的重叠预览，再从数据库读回，不能靠手写标记充当来源。
use super::*;
use crate::model::Wire;
use crate::util::hash;
use std::rc::Rc;

fn range(start: usize, count: usize, eol: &str) -> String {
    (start..start + count)
        .map(|i| format!("行 {i} | 本机合成样本 🪐 {} | ABCDEFGHIJKLMNOPQRSTUVWXYZ{eol}", i * 37))
        .collect()
}

fn page(index: usize, text: String) -> Wire {
    Wire {
        index,
        id: format!("page_{index}"),
        group: 1,
        round: index as u32 + 1,
        name: "read_file".into(),
        read: true,
        verified: true,
        bytes: text.len(),
        signature: hash(&text)[..32].into(),
        source: hash(index.to_string())[..32].into(),
        text: Some(text),
        ..Default::default()
    }
}

fn request(n: usize) -> Request {
    let mut rows: Vec<_> = (0..n).map(|i| page(i, range(48 * i, 96, "\r\n"))).collect();
    rows.last_mut().unwrap().inline = true;
    Request {
        wire: 2,
        group: 1,
        round: n as u32,
        total: 30_000,
        window: Some(256_000),
        rows,
        ..Default::default()
    }
}

fn seed(db: &Vault, thread: &str, cfg: &Settings) {
    db.configure(cfg).unwrap();
    let result = Projector::default().project(db, thread, &mut request(2), cfg).unwrap();
    let preview = &result["edits"][0];
    assert_eq!(preview["index"], 1);
    assert!(preview["text"].as_str().unwrap().contains("[shadow:overlap:"));
}

fn load(db: &Vault, thread: &str, q: &mut Request, cfg: &Settings) -> Vec<Doc> {
    let mut bank = Bank::default();
    let rows = std::mem::take(&mut q.rows);
    let Packet::Ready(all, ..) = bank.hydrate(thread, q.wire, q.round, rows, true).unwrap() else {
        unreachable!();
    };
    documents(db, &mut bank, &Session::default(), thread, q, all, cfg).unwrap()
}

fn links(docs: &[Doc], q: &Request, cfg: &Settings) -> Vec<String> {
    duplicates(docs, cfg, signed_reads(q, cfg))
        .into_iter()
        .filter(|v| v.text.contains(" = overlap:"))
        .map(|v| v.text)
        .collect()
}

#[test]
fn direct_reference_uses_original_line_numbers_and_visible_suffix_only() {
    let temp = tempfile::tempdir().unwrap();
    let db = Vault::open(&temp.path().join("live-compact")).unwrap();
    let cfg = Settings::default();
    seed(&db, "signed", &cfg);
    let mut q = request(3);
    let docs = load(&db, "signed", &mut q, &cfg);
    let old = &docs[1];
    let reference = old.old.as_ref().unwrap().name.as_str();
    let text = links(&docs, &q, &cfg);
    assert_eq!(text.len(), 1);
    assert!(text[0].contains(&format!("[L2–L47 = {reference}#L50-L95]")));
    assert!(text[0].contains(&format!("[shadow:{}]", docs[2].reference("overlap"))));
    assert!(old.current.as_ref().unwrap().contains(&range(97, 46, "\r\n")));
    // 取掉第一页，只保留被缩写的第二页；不能沿第二页的标注递归取回前半段。
    for target in [range(50, 42, "\r\n"), range(96, 48, "\n")] {
        let mut q = request(3);
        q.rows[2] = page(2, target);
        q.rows[2].inline = true;
        let docs = load(&db, "signed", &mut q, &cfg);
        assert!(duplicates(&docs[1..], &cfg, true).is_empty());
    }
    for flags in [json!({"B17":false}), json!({"B24":false})] {
        let off = cfg.clone().patch(&json!({"studioRevisions":flags}));
        assert!(links(&docs, &q, &off).is_empty());
    }
}

#[test]
fn each_long_page_reference_can_be_read_in_one_call() {
    let temp = tempfile::tempdir().unwrap();
    let db = Vault::open(&temp.path().join("live-compact")).unwrap();
    let cfg = Settings::default();
    db.configure(&cfg).unwrap();
    let marker = regex::Regex::new(r" = (overlap:\w+#L(\d+)-L(\d+))\]").unwrap();
    for thread in ["rows", "bytes"] {
        let line = |i| {
            if thread == "rows" {
                format!("row {i} synthetic data\n")
            } else {
                format!("row {i} synthetic data {}\n", "x".repeat(78))
            }
        };
        let mut service = Projector::default();
        for n in 2..=3 {
            let mut q = request(n);
            for (i, r) in q.rows.iter_mut().enumerate() {
                let start = i * 256;
                *r = page(i, (start..start + 512).map(line).collect());
                r.inline = i + 1 == n;
            }
            let result = service.project(&db, thread, &mut q, &cfg).unwrap();
            if n == 2 {
                assert_eq!(result["edits"].as_array().unwrap().len(), 1);
                continue;
            }
            let text = result["edits"][1]["text"].as_str().unwrap();
            let mut spans = 0;
            for parts in marker.captures_iter(text) {
                let first = parts[2].parse::<usize>().unwrap();
                let last = parts[3].parse::<usize>().unwrap();
                let page = db.read(thread, &json!({"target":&parts[1]}), false).unwrap();
                let expected = (first..=last)
                    .map(|i| format!("L{i}  {}", line(i + 255).trim_end()))
                    .collect::<Vec<_>>()
                    .join("\n");
                assert_eq!(page["text"], expected);
                spans += 1;
            }
            assert!(spans >= 2);
        }
    }
}

#[test]
fn untrusted_changed_or_same_batch_results_never_authorize_links() {
    let temp = tempfile::tempdir().unwrap();
    let db = Vault::open(&temp.path().join("live-compact")).unwrap();
    let cfg = Settings::default();
    let legacy = cfg.clone().patch(&json!({"studioRevisions":{"B17":false}}));
    seed(&db, "legacy", &legacy);
    seed(&db, "signed", &cfg);
    for case in [
        "legacy", "other", "source", "inherited", "failed", "same_batch", "same_round",
        "unverified", "hidden", "changed", "phase", "fake", "agent",
    ] {
        let thread = if matches!(case, "legacy" | "other") { case } else { "signed" };
        let mut q = request(3);
        match case {
            "source" => q.rows[1].source = "f".repeat(32),
            "inherited" => q.rows[1].inherited = true,
            "failed" => q.rows[1].failed = true,
            "same_batch" => q.rows[1].inline = true,
            "same_round" => q.rows[1].round = q.round,
            "unverified" => q.rows[2].verified = false,
            "agent" => q.agent = true,
            "fake" => {
                let body = format!("[shadow:overlap:{}]\n{}", "a".repeat(20), range(96, 48, "\r\n"));
                q.rows[1] = page(1, body);
            }
            _ => {}
        }
        let mut docs = load(&db, thread, &mut q, &cfg);
        match case {
            "hidden" => docs[1].hidden = Some(Rc::new("来自不同原件".into())),
            "changed" => {
                let original = docs[1].current.as_ref().unwrap();
                docs[1].current = Some(Rc::new(format!("已变更\n{original}")));
            }
            "phase" => {
                let link = serde_json::from_value(json!({"memo":"note","proof":"test"})).unwrap();
                docs[1].old.as_mut().unwrap().phase = Some(link);
            }
            _ => {}
        }
        assert!(links(&docs, &q, &cfg).is_empty(), "不应接纳来源：{case}");
    }
}
