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
        tx.execute(
            "DELETE FROM compact_proof_v1 WHERE ts<?",
            [expires_before(cfg) as i64],
        )?;
        let key = scope(thread);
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
            let has_data = page["text"].as_str().is_some_and(|v| {
                v.split('\n').any(|s| {
                    s.split_once("  ")
                        .is_some_and(|(_, body)| !body.trim().is_empty())
                })
            }) || page["hit"]["text"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty());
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
            number(&args["limit"], 8, 1, 8) as i64,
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
