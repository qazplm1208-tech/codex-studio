//! 原生压缩的证据目录只存加密引用。只关联当前线程已存在、且在换窗中消失的工具结果。
//! 不采信摘要、聊天或工具正文里的影子链接。读取时重新核验来源、可见原文和加密归档。
use crate::bank::{excluded, restricted};
use crate::config::{Mode, Settings};
use crate::model::Request;
use crate::recall::{number, source_page};
use crate::util::{Error, Result, hash, now, valid_id, valid_thread};
use crate::vault::Vault;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

const PREFIX: &str = "proof:";
const MAX_ITEM: usize = 512 * 1024;
const MAX_SELECTION: usize = 12;
const MAX_REFS: usize = 4;
const MAX_INDEX: usize = 1024 * 1024;
const PER_THREAD: usize = 128 * 1024;
const INVALID: Error = Error("压缩前证据不存在、已过期或原件校验失败。请重新核对来源。");
const UNAVAILABLE: Error = Error("当前会话的压缩证据回查已关闭或暂停。");
const QUOTA: Error = Error("本机证据索引空间不足，已保留原归档。");
const INPUT: Error = Error("仅接受已完成的当前线程工具来源。");

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Binding {
    v: u8,
    window: String,
    original: String,
    id: String,
    tool: String,
    digest: String,
    bytes: usize,
    at: u64,
}

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn accepted(tool: &str) -> bool {
    !excluded(tool)
        && matches!(
            tool,
            "read_file"
                | "read"
                | "view"
                | "fs_read"
                | "grep"
                | "grep_files"
                | "list_dir"
                | "shell"
                | "shell_command"
                | "exec_command"
                | "exec"
        )
}
fn valid_ref(name: &str) -> bool {
    name.strip_prefix(PREFIX).is_some_and(|id| {
        id.len() == 32
            && id
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}
fn split_target(target: &str) -> Result<&str> {
    let (name, lines) = match target.split_once("#L") {
        Some((name, lines)) => (name, Some(lines)),
        None => (target, None),
    };
    if !valid_ref(name) {
        return Err(INVALID);
    }
    if let Some(s) = lines {
        let parse = |v: &str| {
            v.parse::<usize>()
                .ok()
                .filter(|n| (1..=100_000_000).contains(n))
                .ok_or(INVALID)
        };
        let (a, b) = s.split_once('-').unwrap_or((s, s));
        if parse(a)? > parse(b.strip_prefix('L').unwrap_or(b))? {
            return Err(INVALID);
        }
    }
    Ok(name)
}
fn enabled(cfg: &Settings, q: &Request, thread: &str) -> bool {
    cfg.studioRevisions.B19 && cfg.mode != Mode::Off && !q.agent && valid_thread(thread)
}
fn expires_before(cfg: &Settings) -> u64 {
    now().saturating_sub(cfg.usageRetentionDays.clamp(1, 365) as u64 * 86_400_000)
}
fn aad(thread: &str, name: &str) -> String {
    format!("studio-proof/1/{thread}/{name}")
}
fn scope(thread: &str) -> String {
    hash(format!("studio-proof/1/{thread}"))
}
fn reference(thread: &str, p: &Binding) -> String {
    // 同一个调用和原件在重复安装时只有一个引用。换窗戳存入加密正文，不承担访问控制。
    let id = hash(format!("{thread}\n{}\n{}\n{}", p.id, p.original, p.digest));
    format!("{PREFIX}{}", &id[..32])
}

impl Vault {
    fn evidence_active(&self) -> Result<bool> {
        Ok(self.db.prepare_cached("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='compact_proof_v1')")?
           .query_row([],|r|r.get(0))?)
    }
    pub(crate) fn evidence_bytes(&self) -> Result<usize> {
        if !self.evidence_active()? {
            return Ok(0);
        }
        Ok(self
            .db
            .prepare_cached("SELECT COALESCE(SUM(length(payload)),0) FROM compact_proof_v1")?
            .query_row([], |r| r.get::<_, i64>(0))?
            .max(0) as usize)
    }
    fn decode_proof(&self, thread: &str, name: &str, packed: &[u8], at: u64) -> Result<Binding> {
        if !valid_ref(name) || packed.len() > 4096 {
            return Err(INVALID);
        }
        let binding: Binding = self
            .key
            .unpack(packed, &aad(thread, name))
            .map_err(|_| INVALID)?;
        if binding.v != 1
            || binding.at != at
            || binding.at > now().saturating_add(60_000)
            || !accepted(&binding.tool)
            || !valid_id(&binding.id)
            || !valid_id(&binding.original)
            || !digest(&binding.digest)
            || !digest(&binding.window)
            || binding.bytes == 0
            || binding.bytes > MAX_ITEM
            || reference(thread, &binding) != name
        {
            return Err(INVALID);
        }
        Ok(binding)
    }
    fn evidence_source(&self, thread: &str, b: &Binding) -> Result<String> {
        let item = self.by_ref(thread, &b.original).map_err(|_| INVALID)?;
        if item.tool != b.tool
            || item.id != b.id
            || item.name != b.original
            || item.source != b.digest
            || item.visible != b.digest
            || item.payload.len() > MAX_ITEM * 3
        {
            return Err(INVALID);
        }
        let plain = item.decode(&self.key, thread).map_err(|_| INVALID)?;
        if plain.raw.len() != b.bytes || restricted(&plain.raw) {
            return Err(INVALID);
        }
        Ok(plain.raw)
    }
    pub(crate) fn capture_evidence(
        &self,
        thread: &str,
        q: &Request,
        cfg: &Settings,
    ) -> Result<Value> {
        if !enabled(cfg, q, thread) || self.paused(thread)? {
            return Err(UNAVAILABLE);
        }
        let window = q.turn.as_deref().filter(|s| digest(s)).ok_or(INPUT)?;
        if q.wire != 2 || q.rows.len() > MAX_SELECTION || q.rows.is_empty() {
            return Err(INPUT);
        }
        let mut seen = HashSet::new();
        let mut ready = Vec::new();
        let at = now();
        for row in &q.rows {
            if !row.read
                || row.failed
                || row.inherited
                || row.text.is_some()
                || row.inline
                || !accepted(&row.name)
                || !valid_id(&row.id)
                || !digest(&row.source)
                || row.bytes == 0
                || row.bytes > MAX_ITEM
                || !seen.insert(&row.id)
            {
                return Err(INPUT);
            }
            if ready.len() == MAX_REFS {
                continue;
            }
            // 只接受和当前会话可见结果逐字一致的已有原件，不借此解开当时不可见的截断部分。
            let name:Option<String>=self.db.prepare_cached(
              "SELECT ref FROM archive WHERE thread=? AND callId=? AND visibleHash=?
               AND sourceHash=visibleHash AND tool=? AND bytes=? AND length(payload)<=? AND length(ref)<=240")?
                .query_row(params![thread,row.id,row.source,row.name,row.bytes as i64,(MAX_ITEM*3)as i64],|r|r.get(0)).optional()?;
            let Some(original) = name.filter(|n| valid_id(n)) else {
                continue;
            };
            let binding = Binding {
                v: 1,
                window: window.to_owned(),
                original,
                id: row.id.clone(),
                tool: row.name.clone(),
                digest: row.source.clone(),
                bytes: row.bytes,
                at,
            };
            if self.evidence_source(thread, &binding).is_err() {
                continue;
            }
            let key = reference(thread, &binding);
            let packed = self.key.pack(&binding, &aad(thread, &key))?;
            if packed.len() > 4096 {
                return Err(INPUT);
            }
            ready.push((key, binding, packed));
        }
        if ready.is_empty() {
            return Ok(json!({"saved":0}));
        }
        let tx = self.transaction()?;
        if self.paused(thread)? {
            return Err(UNAVAILABLE);
        }
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS compact_proof_v1 (
            scope TEXT NOT NULL, ref TEXT NOT NULL, payload BLOB NOT NULL, ts INTEGER NOT NULL,
            PRIMARY KEY(scope,ref)) WITHOUT ROWID;
            CREATE INDEX IF NOT EXISTS compact_proof_time ON compact_proof_v1(scope,ts DESC)",
        )?;
        let key = scope(thread);
        tx.execute(
            "DELETE FROM compact_proof_v1 WHERE scope=? AND ts<?",
            params![key, expires_before(cfg) as i64],
        )?;
        let mut total = self.total_bytes()?;
        let mut indexed = self.evidence_bytes()?;
        let mut mine = tx
            .query_row(
                "SELECT COALESCE(SUM(length(payload)),0) FROM compact_proof_v1 WHERE scope=?",
                [&key],
                |r| r.get::<_, i64>(0),
            )?
            .max(0) as usize;
        let mut saved = 0usize;
        for (name, b, packed) in &ready {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM compact_proof_v1 WHERE scope=? AND ref=?)",
                params![key, name],
                |r| r.get(0),
            )?;
            if exists {
                continue;
            }
            let present:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM archive WHERE thread=? AND ref=? AND callId=? AND visibleHash=? AND sourceHash=visibleHash AND tool=? AND bytes=?)",
                params![thread,b.original,b.id,b.digest,b.tool,b.bytes as i64],|r|r.get(0))?;
            if !present {
                return Err(INVALID);
            }
            mine = mine.saturating_add(packed.len());
            indexed = indexed.saturating_add(packed.len());
            total = total.saturating_add(packed.len());
            if mine > PER_THREAD
                || indexed > MAX_INDEX
                || total > cfg.maxMB.saturating_mul(1024 * 1024)
            {
                return Err(QUOTA);
            }
            tx.execute(
                "INSERT INTO compact_proof_v1(scope,ref,payload,ts) VALUES(?,?,?,?)",
                params![key, name, packed, at as i64],
            )?;
            let data:Vec<u8>=tx.query_row("SELECT payload FROM compact_proof_v1 WHERE scope=? AND ref=? AND length(payload)<=4096",params![key,name],|r|r.get(0))?;
            if self.decode_proof(thread, name, &data, at)? != *b {
                return Err(INVALID);
            }
            saved += 1;
        }
        tx.commit()?;
        Ok(json!({"saved":saved}))
    }

    fn proof_page(
        &self,
        thread: &str,
        target: &str,
        args: &Value,
        cfg: &Settings,
        turn: Option<&str>,
    ) -> Result<Value> {
        let name = split_target(target)?;
        if !self.evidence_active()? {
            return Err(INVALID);
        }
        let (at,packed):(i64,Vec<u8>)=self.db.prepare_cached(
            "SELECT ts,payload FROM compact_proof_v1 WHERE scope=? AND ref=? AND length(payload)<=4096 AND ts>=?")?
            .query_row(params![scope(thread),name,expires_before(cfg) as i64],|r|Ok((r.get(0)?,r.get(1)?))).optional()?.ok_or(INVALID)?;
        let binding = self.decode_proof(thread, name, &packed, at as u64)?;
        let body = self.evidence_source(thread, &binding)?;
        let mut page = source_page(&body, target, args, name, 12000, cfg.studioRevisions.B15);
        page["source"] = json!("原生压缩前的工具结果；仅是当时的归档证据，不代表当前文件状态。");
        // 同一素材只有一个经济性标识；proof 回查和普通 shadow 回查共用原件名。
        if cfg.studioRevisions.B15 {
            let has_data = crate::recall::has_content(&page);
            let sources = if has_data {
                std::slice::from_ref(&binding.original)
            } else {
                &[]
            };
            self.mark_feedback(thread, turn, sources, false)?;
        } else {
            self.mark_read(thread)?;
        }
        page["capturedAt"] = json!(at);
        Ok(page)
    }
    fn proof_list(&self, thread: &str, args: &Value, cfg: &Settings) -> Result<Vec<Value>> {
        if !self.evidence_active()? {
            return Ok(Vec::new());
        }
        let mut stmt=self.db.prepare_cached(
            "SELECT ref,ts,CASE WHEN length(payload)<=4096 THEN payload ELSE X'' END
             FROM compact_proof_v1 WHERE scope=? AND ts>=? AND length(ref)=38 ORDER BY ts DESC,ref LIMIT ? OFFSET ?")?;
        let mut found = stmt.query(params![
            scope(thread),
            expires_before(cfg) as i64,
            number(&args["limit"], 20, 1, 40) as i64,
            (number(&args["offset"], 1, 1, 1_000_001) - 1) as i64
        ])?;
        let mut list = Vec::new();
        while let Some(row) = found.next()? {
            let name: String = row.get(0)?;
            let at = row.get::<_, i64>(1)? as u64;
            let bytes: Vec<u8> = row.get(2)?;
            if let Ok(b) = self.decode_proof(thread, &name, &bytes, at) {
                list.push(json!({"ref":name,"tool":b.tool,"bytes":b.bytes,"capturedAt":at}));
            }
        }
        Ok(list)
    }
    pub(crate) fn evidence_action(
        &self,
        thread: &str,
        q: &Request,
        cfg: &Settings,
    ) -> Result<Value> {
        let args = &q.arguments;
        let action = args["action"].as_str().unwrap_or("");
        let target = args["target"].as_str().unwrap_or("");
        let flagged = target.starts_with(PREFIX)
            || args["ids"].as_array().is_some_and(|ids| {
                ids.iter()
                    .any(|v| v.as_str().is_some_and(|s| s.starts_with(PREFIX)))
            });
        if action == "read" && flagged {
            if !enabled(cfg, q, thread) || self.paused(thread)? {
                return Err(UNAVAILABLE);
            }
            if !args["ids"].is_null() {
                return Err(Error("压缩前证据一次只回读一个准确的 proof 编号。"));
            }
            return self
                .proof_page(thread, target, args, cfg, q.turn.as_deref())
                .map_err(|_| INVALID);
        }
        let mut result = self.tool_in_turn(
            thread,
            args,
            q.checkpoint && cfg.checkpoints(q.agent),
            q.agent,
            q.turn.as_deref(),
        )?;
        if matches!(action, "list" | "help") && enabled(cfg, q, thread) && !self.paused(thread)? {
            if action == "help" {
                result["evidence"] = json!(
                    "list 中的 evidence 是原生压缩前仍有归档原件的工具目录。read 的 target 用一个准确的 proof 编号，可追加 #L起始行-L结束行。"
                );
            } else {
                let entries = self.proof_list(thread, args, cfg).unwrap_or_default();
                if !entries.is_empty() {
                    result["evidence"] = Value::Array(entries);
                }
            }
        }
        Ok(result)
    }
}

// 冷重开只回放已在严格路径签发的普通预览。ref 也是加密正文的 AAD；
// 历史工具即使同名、同调用号和同输出，参数或分段不同也不复用。
impl Vault {
    pub(crate) fn semantic_key(
        &self,
        thread: &str,
        row: &crate::model::Wire,
        visible: &str,
    ) -> String {
        let tag = format!(
            "studio-read-v1\n{thread}\n{}\n{}\n{}\n{visible}",
            row.id, row.name, row.source
        );
        format!("g{}", &self.key.object_id(tag.as_bytes())[..20])
    }
    pub(crate) fn replay_reads(&self, thread: &str, q: &Request, cfg: &Settings) -> Result<Value> {
        if !cfg.studioRevisions.B17
            || cfg.mode == Mode::Off
            || q.agent
            || !valid_thread(thread)
            || q.wire != 2
            || q.rows.len() > 512
            || self.paused(thread)?
        {
            return Err(UNAVAILABLE);
        }
        let mut ids = HashSet::new();
        let mut edits = Vec::new();
        let mut remaining = 1024 * 1024usize;
        let mut input_budget = 8 * 1024 * 1024usize;
        for (i, row) in q.rows.iter().enumerate() {
            input_budget = input_budget.checked_sub(row.bytes).ok_or(INPUT)?;
            if row.index != i
                || !row.read
                || row.failed
                || row.inherited
                || row.text.is_some()
                || row.inline
                || !valid_id(&row.id)
                || !accepted(&row.name)
                || !crate::util::valid_sig(&row.source)
                || !digest(&row.signature)
                || row.bytes < 256
                || row.bytes > 2 * 1024 * 1024
                || !ids.insert(&row.id)
            {
                return Err(INPUT);
            }
            let Some(record) = self.by_id(thread, &row.id, &row.signature)? else {
                continue;
            };
            let key = self.semantic_key(thread, row, &row.signature);
            if record.tool != row.name
                || record.id != row.id
                || !cfg.use_preview(&record.kind)
                || record.source != row.signature
                || record.name != format!("{}:{}", record.kind, &key[1..])
                || record.payload.len() > 3 * 1024 * 1024
            {
                continue;
            }
            let Ok(body) = record.decode(&self.key, thread) else {
                continue;
            };
            if body.phase.is_some()
                || body.raw.len() != row.bytes
                || restricted(&body.raw)
                || body.preview.is_empty()
                || body.preview.len() >= row.bytes
                || body.preview.len() > remaining
            {
                continue;
            }
            remaining -= body.preview.len();
            edits.push(json!({"index":i,"id":row.id,"text":body.preview}));
        }
        Ok(json!({"edits":edits,"success":true}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Wire;
    use crate::vault::Write;
    use tempfile::TempDir;

    const OWNER: &str = "qa_read_7";
    const OTHER: &str = "qa_read_9";
    const CONTENT: &str = "B19 合成开头\n关键证据 QA_ROW_57\nB19 合成结尾";
    fn setup() -> (TempDir, Vault, Settings) {
        let temp = tempfile::tempdir().unwrap();
        let db = Vault::open(&temp.path().join("live-compact")).unwrap();
        let prefs = Settings::default();
        assert!(prefs.studioRevisions.B19);
        (temp, db, prefs)
    }
    fn original(db: &Vault, thread: &str, id: &str, raw: &str, visible: &str) -> Wire {
        let sig = hash(visible);
        let name = format!("ingress:{id}");
        let tx = db.transaction().unwrap();
        db.write(
            thread,
            Write {
                name: &name,
                id,
                tool: "exec_command",
                kind: "ingress",
                visible: &sig,
                raw,
                preview: "合成工具摘要",
                before: raw.len().div_ceil(4),
            },
        )
        .unwrap();
        tx.commit().unwrap();
        Wire {
            id: id.to_owned(),
            name: "exec_command".into(),
            bytes: visible.len(),
            read: true,
            source: sig,
            ..Default::default()
        }
    }
    fn packet(row: Wire) -> Request {
        Request {
            kind: "evidence".into(),
            wire: 2,
            turn: Some(hash("本机压缩事件")),
            rows: vec![row],
            ..Default::default()
        }
    }
    fn args(v: Value) -> Request {
        Request {
            kind: "archive".into(),
            turn: Some("t1".into()),
            arguments: v,
            ..Default::default()
        }
    }
    fn list(db: &Vault, cfg: &Settings) -> Value {
        db.evidence_action(OWNER, &args(json!({"action":"list"})), cfg)
            .unwrap()
    }
    fn accept(db: &Vault, cfg: &Settings) -> String {
        let row = original(db, OWNER, "one", CONTENT, CONTENT);
        let q = packet(row);
        assert_eq!(db.capture_evidence(OWNER, &q, cfg).unwrap()["saved"], 1);
        let b = db.total_bytes().unwrap();
        assert!(b > CONTENT.len());
        assert_eq!(db.capture_evidence(OWNER, &q, cfg).unwrap()["saved"], 0);
        assert_eq!(db.total_bytes().unwrap(), b);
        let directory = list(db, cfg);
        assert!(!directory.to_string().contains("QA_ROW_57"));
        directory["evidence"][0]["ref"].as_str().unwrap().to_owned()
    }
    #[test]
    fn encrypted_references_require_original_and_exact_scope() {
        let (_temp, db, cfg) = setup();
        let id = accept(&db, &cfg);
        let loaded: Vec<u8> = db
            .db
            .query_row("SELECT payload FROM compact_proof_v1", [], |r| r.get(0))
            .unwrap();
        assert!(
            !loaded
                .windows("ingress:one".len())
                .any(|w| w == b"ingress:one")
        );
        assert!(!loaded.windows(9).any(|w| w == b"QA_ROW_57"));
        let q = args(json!({"action":"read","target":format!("{id}#L2-L2")}));
        let actual = db.evidence_action(OWNER, &q, &cfg).unwrap();
        assert!(actual["text"].as_str().unwrap().contains("QA_ROW_57"));
        assert!(!actual["text"].as_str().unwrap().contains("结尾"));
        assert!(db.evidence_action(OTHER, &q, &cfg).is_err());
        for target in [
            format!("{id}#L2-L0"),
            format!("{id}#L2#L1"),
            format!("{id}:catalog"),
            id[..14].to_owned(),
        ] {
            assert!(
                db.evidence_action(OWNER, &args(json!({"action":"read","target":target})), &cfg)
                    .is_err()
            );
        }
        db.db
            .execute("DELETE FROM archive WHERE thread=?", [OWNER])
            .unwrap();
        assert!(db.evidence_action(OWNER, &q, &cfg).is_err());
    }
    #[test]
    fn damaged_and_expired_index_never_break_ordinary_reads() {
        for damage in ["过期", "索引密文", "原件密文", "表结构"] {
            let (_temp, db, cfg) = setup();
            let id = accept(&db, &cfg);
            let sql = match damage {
                "过期" => "UPDATE compact_proof_v1 SET ts=1",
                "索引密文" => "UPDATE compact_proof_v1 SET payload=zeroblob(120)",
                "原件密文" => "UPDATE archive SET payload=zeroblob(120)",
                _ => "ALTER TABLE compact_proof_v1 RENAME COLUMN payload TO missing",
            };
            db.db.execute_batch(sql).unwrap();
            assert!(
                db.evidence_action(OWNER, &args(json!({"action":"read","target":id})), &cfg)
                    .is_err()
            );
            assert_eq!(list(&db, &cfg)["items"].as_array().unwrap().len(), 1);
            assert!(
                db.evidence_action(OWNER, &args(json!({"action":"help"})), &cfg)
                    .is_ok()
            );
            if damage != "原件密文" {
                let ordinary = args(json!({"action":"read","target":"ingress:one"}));
                assert!(
                    db.evidence_action(OWNER, &ordinary, &cfg).unwrap()["text"]
                        .as_str()
                        .unwrap()
                        .contains("QA_ROW_57")
                );
            }
        }
    }
    #[test]
    fn reject_hidden_incomplete_mismatched_or_unapproved_sources() {
        let (_temp, db, mut cfg) = setup();
        let hidden = original(
            &db,
            OWNER,
            "hidden",
            &format!("尚未展示的部分\n{CONTENT}"),
            CONTENT,
        );
        let mut q = packet(hidden);
        assert_eq!(db.capture_evidence(OWNER, &q, &cfg).unwrap()["saved"], 0);
        q.rows[0] = original(&db, OWNER, "one", CONTENT, CONTENT);
        q.rows[0].source = hash("替代文本");
        assert_eq!(db.capture_evidence(OWNER, &q, &cfg).unwrap()["saved"], 0);
        q.rows[0].source = hash(CONTENT);
        q.rows[0].inherited = true;
        assert!(db.capture_evidence(OWNER, &q, &cfg).is_err());
        q.rows[0].inherited = false;
        q.rows[0].text = Some(CONTENT.into());
        assert!(db.capture_evidence(OWNER, &q, &cfg).is_err());
        q.rows[0].text = None;
        q.rows[0].failed = true;
        assert!(db.capture_evidence(OWNER, &q, &cfg).is_err());
        q.rows[0].failed = false;
        q.rows[0].read = false;
        assert!(db.capture_evidence(OWNER, &q, &cfg).is_err());
        q.rows[0].read = true;
        q.agent = true;
        assert!(db.capture_evidence(OWNER, &q, &cfg).is_err());
        q.agent = false;
        cfg.studioRevisions.B19 = false;
        assert!(db.capture_evidence(OWNER, &q, &cfg).is_err());
        cfg.studioRevisions.B19 = true;
        db.control(OWNER, "pause").unwrap();
        assert!(db.capture_evidence(OWNER, &q, &cfg).is_err());
        db.control(OWNER, "resume").unwrap();
        cfg.mode = Mode::Off;
        assert!(db.capture_evidence(OWNER, &q, &cfg).is_err());
        assert!(!db.evidence_active().unwrap());
    }
    #[test]
    fn capacity_and_bounded_selection() {
        let (_temp, db, mut cfg) = setup();
        let mut q = packet(original(&db, OWNER, "a", CONTENT, CONTENT));
        let cap = cfg.maxMB;
        cfg.maxMB = 0;
        assert_eq!(db.capture_evidence(OWNER, &q, &cfg).unwrap_err().0, QUOTA.0);
        assert_eq!(db.evidence_bytes().unwrap(), 0);
        cfg.maxMB = cap;
        for n in 1..12 {
            q.rows
                .push(original(&db, OWNER, &format!("call{n}"), CONTENT, CONTENT));
        }
        assert_eq!(db.capture_evidence(OWNER, &q, &cfg).unwrap()["saved"], 4);
        let old = db.evidence_bytes().unwrap();
        assert!(old > 0 && old < 4096);
        assert_eq!(list(&db, &cfg)["evidence"].as_array().unwrap().len(), 4);
        let first = packet(original(&db, OTHER, "old", CONTENT, CONTENT));
        assert_eq!(
            db.capture_evidence(OTHER, &first, &cfg).unwrap()["saved"],
            1
        );
        db.db
            .execute("UPDATE compact_proof_v1 SET ts=0", [])
            .unwrap();
        assert!(list(&db, &cfg)["evidence"].is_null());
        let next = packet(original(&db, OWNER, "new", CONTENT, CONTENT));
        assert_eq!(db.capture_evidence(OWNER, &next, &cfg).unwrap()["saved"], 1);
        let rows: i64 = db
            .db
            .query_row(
                "SELECT COUNT(*) FROM compact_proof_v1 WHERE scope=?",
                [scope(OTHER)],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(rows, 1);
        let rows: i64 = db
            .db
            .query_row(
                "SELECT COUNT(*) FROM compact_proof_v1 WHERE scope=?",
                [scope(OWNER)],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(rows, 1);
    }

    fn replay_fixture(db: &Vault, verified: bool, phase: bool) -> Request {
        let data = CONTENT.repeat(20);
        let row = Wire {
            id: "replay_1".into(),
            name: "exec_command".into(),
            bytes: data.len(),
            read: true,
            source: hash("同源测试参数")[..32].into(),
            signature: hash(&data),
            ..Default::default()
        };
        let key = if verified {
            db.semantic_key(OWNER, &row, &row.signature)
        } else {
            crate::model::Doc::new_key(OWNER, &row.id, &row.signature)
        };
        let name = format!("ingress:{}", &key[1..]);
        let link: Option<crate::checkpoint::Link> = phase
            .then(|| serde_json::from_value(json!({"memo":"旧任务卡","proof":"已撤回"})).unwrap());
        let tx = db.transaction().unwrap();
        db.write_linked(
            OWNER,
            Write {
                name: &name,
                id: &row.id,
                tool: &row.name,
                kind: "ingress",
                visible: &row.signature,
                raw: &data,
                preview: "先前已实际送出的预览",
                before: data.len().div_ceil(4),
            },
            link.as_ref(),
        )
        .unwrap();
        tx.commit().unwrap();
        Request {
            kind: "replayReads".into(),
            wire: 2,
            rows: vec![row],
            ..Default::default()
        }
    }
    #[test]
    fn recover_only_previously_verified_read_without_new_ingress() {
        let (temp, db, mut cfg) = setup();
        let mut req = replay_fixture(&db, true, false);
        let before = db.total_bytes().unwrap();
        drop(db);
        let db = Vault::open(&temp.path().join("live-compact")).unwrap();
        let count = |thread: &str, r: &Request, cfg: &Settings| {
            db.replay_reads(thread, r, cfg).unwrap()["edits"]
                .as_array()
                .unwrap()
                .len()
        };
        for _ in 0..3 {
            assert_eq!(count(OWNER, &req, &cfg), 1);
            assert_eq!(db.total_bytes().unwrap(), before);
            assert_eq!(db.state(OWNER).unwrap().reads, 0);
            assert_eq!(db.evidence_bytes().unwrap(), 0);
        }
        assert_eq!(count(OTHER, &req, &cfg), 0);
        let old = std::mem::replace(&mut req.rows[0].source, hash("其他参数")[..32].into());
        assert_eq!(count(OWNER, &req, &cfg), 0);
        req.rows[0].source = old;
        req.rows[0].bytes += 1;
        assert_eq!(count(OWNER, &req, &cfg), 0);
        req.rows[0].bytes -= 1;
        req.rows[0].name = "exec".into();
        assert_eq!(count(OWNER, &req, &cfg), 0);
        req.rows[0].name = "exec_command".into();
        req.rows[0].failed = true;
        assert!(db.replay_reads(OWNER, &req, &cfg).is_err());
        req.rows[0].failed = false;
        req.agent = true;
        assert!(db.replay_reads(OWNER, &req, &cfg).is_err());
        req.agent = false;
        cfg.studioRevisions.B17 = false;
        assert!(db.replay_reads(OWNER, &req, &cfg).is_err());
        cfg.studioRevisions.B17 = true;
        db.control(OWNER, "pause").unwrap();
        assert!(db.replay_reads(OWNER, &req, &cfg).is_err());
        db.control(OWNER, "resume").unwrap();
        db.db
            .execute("UPDATE archive SET payload=zeroblob(512)", [])
            .unwrap();
        assert_eq!(count(OWNER, &req, &cfg), 0);
    }
    #[test]
    fn do_not_restore_legacy_or_retired_phase_preview() {
        for (verified, phase) in [(false, false), (true, true)] {
            let (_temp, db, mut cfg) = setup();
            let req = replay_fixture(&db, verified, phase);
            for enabled in [true, false] {
                cfg.studioRevisions.B11 = enabled;
                cfg.taskMemory = enabled;
                let value = db.replay_reads(OWNER, &req, &cfg).unwrap();
                assert!(value["edits"].as_array().unwrap().is_empty());
            }
        }
    }
}
