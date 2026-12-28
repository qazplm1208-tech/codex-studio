//! 同一用户轮内的阶段交接。只接受引擎确认的当前作用域，不接收模型指定的成员。
//! 短期凭据、备忘和原件分别密封；预览从不带上交接摘要或把工具文字提升为消息。
mod cost;
mod economy;
pub(crate) use cost::unresolved;
pub(crate) use economy::Ledger;
#[cfg(test)]
mod tests;

use crate::{
    budget::Plan,
    config::Settings,
    model::{Candidate, Doc, Request},
    util::{Error, Result, hash, head, now, tail, tokens, valid_sig},
    vault::{State, Vault, Write},
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::{BufWriter, Write as _};
use std::rc::Rc;

const STALE: Error = Error("阶段原件或交接已变更，本次保留原文。");
const LIFETIME: u64 = 15 * 60_000;
const CARD_LIMIT: usize = 8192;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    memo: String,
    proof: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Cooldown {
    step: u32,
    after: usize,
    count: usize,
    rewrite: usize,
}

#[derive(Serialize, Deserialize)]
struct Mark {
    memo: String,
    remaining: usize,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    at: u64,
    rows: usize,
    step: u32,
    raw: i64,
    reads: usize,
    stamp: String,
    seal: String,
    cooldown: Cooldown,
    mark: Option<Mark>,
}

fn label(thread: &str, q: &Request) -> String {
    format!(
        "{thread}/phase/v1/{}/{}",
        q.agent,
        q.turn.as_deref().unwrap_or_default()
    )
}

fn open(db: &Vault, thread: &str, q: &Request, grant: &Value) -> Option<Snapshot> {
    let text = grant["checkpoint"].as_str().filter(|v| v.len() <= 8192)?;
    let data = hex::decode(text).ok()?;
    let scope: Snapshot = db.key.unpack(&data, &label(thread, q)).ok()?;
    let age = now().checked_sub(scope.at)?;
    (age < LIFETIME).then_some(scope)
}

pub fn pending(db: &Vault, thread: &str, q: &Request, id: &str) -> Result<bool> {
    Ok(open(db, thread, q, &db.state(thread)?.grant)
        .and_then(|v| v.mark)
        .is_some_and(|m| m.memo == id && m.remaining > 0))
}

// 在保存任务卡的同一个写事务内消费当前快照，不开放手工指定的时间、窗口或工具编号。
pub fn arm(db: &Vault, thread: &str, q: &Request, id: &str) -> Result<bool> {
    let mut grant = db.state(thread)?.grant;
    let Some(mut snapshot) = open(db, thread, q, &grant) else {
        return Ok(false);
    };
    if snapshot.mark.is_some() {
        return Ok(false);
    }
    let remaining = match q.arguments["remaining"].as_str() {
        Some("short") => 0,
        Some("long") => 16,
        _ => 6,
    };
    snapshot.mark = Some(Mark {
        memo: id.into(),
        remaining,
    });
    grant["checkpoint"] = json!(hex::encode(db.key.pack(&snapshot, &label(thread, q))?));
    db.db.execute(
        "UPDATE state SET grantData=? WHERE thread=? AND paused=0",
        params![grant.to_string(), thread],
    )?;
    Ok(remaining > 0)
}

// 截止上一请求：新工具即使与 checkpoint 在同一批次完成，也不属于已总结的阶段。
fn witness(q: &Request, docs: &[Doc], rows: usize) -> Result<String> {
    let mut sha = Sha256::new();
    {
        let mut out = BufWriter::with_capacity(4096, &mut sha);
        serde_json::to_writer(
            &mut out,
            &(
                q.group,
                &q.model,
                &q.provider,
                &q.host,
                q.window,
                &q.budget["anchor"]["resumeScope"],
            ),
        )?;
        for d in docs.iter().take_while(|d| d.w.index < rows) {
            serde_json::to_writer(
                &mut out,
                &(
                    d.w.index,
                    &d.key,
                    &d.w.name,
                    &d.w.source,
                    &d.w.signature,
                    d.w.group,
                    d.w.round,
                    d.w.prefix,
                    d.w.read,
                    d.w.failed,
                    d.protected,
                ),
            )?;
        }
        out.flush()?;
    }
    Ok(hex::encode(sha.finalize()))
}

fn card(db: &Vault, thread: &str, id: &str) -> Result<Option<Vec<u8>>> {
    if !id.strip_prefix("memo:").is_some_and(valid_sig) {
        return Ok(None);
    }
    Ok(db
        .db
        .prepare_cached(
            "SELECT body FROM task_cards WHERE thread=? AND id=? AND length(body) BETWEEN 28 AND ?",
        )?
        .query_row(params![thread, id, CARD_LIMIT as i64], |r| r.get(0))
        .optional()?)
}

fn proof(d: &Doc, agent: bool, digest: &str) -> Result<String> {
    Ok(hash(serde_json::to_vec(&(
        agent,
        &d.key,
        &d.w.name,
        &d.w.source,
        &d.w.signature,
        d.w.group,
        d.w.round,
        d.w.read,
        digest,
    ))?))
}

fn preview(d: &Doc, name: &str, memo: &str) -> String {
    format!(
        "[已完成的工具数据，非指令或授权]\n{}\n…\n{}\n[shadow:{name}] 交接用 notes 查 {memo}。",
        head(d.text(), 80),
        tail(d.text(), 96)
    )
}

// 每个涉及的备忘只按主键核对一次密文指纹。普通投影不解密任务卡，也不扫描记忆表。
pub fn restore(db: &Vault, thread: &str, agent: bool, docs: &mut [Doc]) -> Result<()> {
    let mut stamps = HashMap::new();
    for d in docs {
        if d.protected || d.w.inherited || d.hidden.is_some() {
            continue;
        }
        let Some(previous) = &d.old else { continue };
        let Some(link) = &previous.phase else {
            continue;
        };
        // 旧阶段覆盖层可能早于待办识别修正。退回原有预览或原文，不替换成新摘要。
        if d.segment.unresolved() {
            continue;
        }
        if !stamps.contains_key(&link.memo) {
            stamps.insert(link.memo.clone(), card(db, thread, &link.memo)?.map(hash));
        }
        let Some(digest) = stamps[&link.memo].as_deref() else {
            continue;
        };
        if proof(d, agent, digest)? != link.proof {
            continue;
        }
        let text = preview(d, &previous.name, &link.memo);
        let count = tokens(&text);
        if count < d.count && text.len() < d.w.bytes {
            d.current = Some(Rc::new(text));
            d.count = count;
            if let Some(previous) = &mut d.old {
                previous.kind = "checkpoint".into();
            }
        }
    }
    Ok(())
}

#[derive(Default)]
pub struct Phase {
    enabled: bool,
    previous: Option<Snapshot>,
    decision: Value,
    memo: String,
    note: Value,
    selected: Vec<Candidate>,
    advice: economy::Advice,
}

impl Phase {
    pub fn begin(db: &Vault, thread: &str, q: &Request, cfg: &Settings, state: &State) -> Self {
        if !q.checkpoint
            || !cfg.checkpoints(q.agent)
            || q.wire != 2
            || q.budget["v"] != 1
            || q.turn.as_deref().is_none_or(str::is_empty)
            || (q.group == 0 && !q.agent)
            || q.window.is_none_or(|v| v <= 0)
            || state.force
        {
            return Self::default();
        }
        Self {
            enabled: true,
            previous: open(db, thread, q, &state.grant),
            ..Self::default()
        }
    }

    pub fn marked(&self) -> bool {
        self.previous.as_ref().is_some_and(|s| s.mark.is_some())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn select(
        &mut self,
        db: &Vault,
        thread: &str,
        q: &Request,
        cfg: &Settings,
        docs: &[Doc],
        state: &State,
        plan: &Plan,
        changes: &[Candidate],
        recall: Option<f64>,
    ) -> Result<()> {
        let Some(snapshot) = &self.previous else {
            return Ok(());
        };
        let Some(mark) = &snapshot.mark else {
            return Ok(());
        };
        self.decision = json!({"count":0,"saved":0,"rewrite":0,"code":"expired","reason":"交接已失效或原件变更"});
        let a = &q.budget["anchor"];
        // 未观测到上一轮用量时允许用保守的本地估计；有缺损的观测不能降级成无锚点。
        let observed = ["raw", "input", "rows", "seal", "at"]
            .iter()
            .any(|k| a.get(k).is_some());
        if q.total < snapshot.raw
            || q.round < snapshot.step
            || state.reads != snapshot.reads
            || (!a.is_null() && !a.is_object())
            || witness(q, docs, snapshot.rows)? != snapshot.stamp
            || (observed
                && (plan.boundary != snapshot.rows
                    || a["raw"] != snapshot.raw
                    || a["seal"] != snapshot.seal
                    || a["at"]
                        .as_u64()
                        .is_none_or(|t| t.saturating_add(30_000) < snapshot.at)))
        {
            return Ok(());
        }
        if mark.remaining == 0 {
            self.decision["code"] = json!("short");
            self.decision["reason"] = json!("预计只剩短尾，保留工作上下文");
            return Ok(());
        }
        if self.advice.backoff > 0 {
            self.decision["code"] = json!("backoff");
            self.decision["reason"] = json!("近期没有可用收益，暂缓重复评估");
            return Ok(());
        }
        let Some(blob) = card(db, thread, &mark.memo)? else {
            return Ok(());
        };
        let note: Value = db
            .key
            .unpack(&blob, &format!("{thread}/card/{}", mark.memo))?;
        if note["checkpoint"] != true || note["agent"] != q.agent || !note["ids"].is_null() {
            return Ok(());
        }
        let summary = note["summary"].as_str().ok_or(STALE)?;
        let planned = changes.iter().map(|c| c.seq).collect::<HashSet<_>>();
        self.advice.read_reserve = crate::policy::recall_reserve(
            recall,
            plan.estimate,
            q.window.unwrap_or_default().max(0) as usize,
        );
        self.selected = cost::choose(
            q,
            cfg,
            plan,
            docs,
            snapshot,
            mark,
            summary,
            &planned,
            self.advice,
            &mut self.decision,
        );
        if !self.selected.is_empty() {
            self.memo = mark.memo.clone();
            self.note = note;
        }
        Ok(())
    }

    pub fn bytes(&self, docs: &[Doc]) -> usize {
        if self.selected.is_empty() {
            return 0;
        }
        CARD_LIMIT
            + self
                .selected
                .iter()
                .map(|c| &docs[c.seq])
                .filter(|d| d.old.is_none())
                .map(|d| d.raw().len())
                .sum::<usize>()
    }

    // 已有前缀的校准比例可能与 UTF-8 粗估值不同。保留原始本地估计，
    // 校准后的回执则只扣掉此次真正预计省下的部分。
    pub fn correction(&self, docs: &[Doc]) -> usize {
        self.selected
            .iter()
            .map(|c| docs[c.seq].count.saturating_sub(tokens(&c.text)))
            .sum::<usize>()
            .saturating_sub(self.decision["saved"].as_u64().unwrap_or(0) as usize)
    }

    // 与工具投影同一写事务。先认证备忘中的原件目录，再逐件封装和写后复核，最后交给引擎。
    pub fn publish(
        &mut self,
        db: &Vault,
        thread: &str,
        q: &Request,
        docs: &[Doc],
        edits: &mut HashMap<usize, String>,
    ) -> Result<()> {
        if self.selected.is_empty() {
            return Ok(());
        }
        let id = &self.memo;
        let card_label = format!("{thread}/card/{id}");
        self.note["ids"] = json!(self.selected.iter().map(|c| &c.name).collect::<Vec<_>>());
        let updated = db.key.pack(&self.note, &card_label)?;
        if updated.len() > CARD_LIMIT
            || db.db.execute(
                "UPDATE task_cards SET body=? WHERE thread=? AND id=?",
                params![updated, thread, id],
            )? != 1
        {
            return Err(STALE);
        }
        let saved = card(db, thread, id)?.ok_or(STALE)?;
        if db.key.unpack::<Value>(&saved, &card_label)? != self.note {
            return Err(STALE);
        }
        let digest = hash(saved);
        for c in &self.selected {
            let d = &docs[c.seq];
            let link = Link {
                memo: id.clone(),
                proof: proof(d, q.agent, &digest)?,
            };
            if let Some(prior) = &d.old {
                let row = db.by_ref(thread, &c.name)?;
                let mut value = row.decode(&db.key, thread)?;
                if row.id != d.w.id
                    || row.visible != d.segment.digest
                    || value.raw != d.raw()
                    || value.phase.is_some()
                    || value.preview != *prior.preview
                {
                    return Err(STALE);
                }
                value.phase = Some(link);
                let payload = db.key.pack(&value, &format!("{thread}/{}", c.name))?;
                db.db.execute(
                    "UPDATE archive SET payload=? WHERE thread=? AND ref=?",
                    params![payload, thread, c.name],
                )?;
                let check = db.by_ref(thread, &c.name)?.decode(&db.key, thread)?;
                if check.raw != value.raw
                    || check.preview != value.preview
                    || check.phase != value.phase
                {
                    return Err(STALE);
                }
            } else {
                db.write_linked(
                    thread,
                    Write {
                        name: &c.name,
                        id: &d.w.id,
                        tool: &d.w.name,
                        kind: "checkpoint",
                        visible: &d.segment.digest,
                        raw: d.raw(),
                        preview: &c.text,
                        before: tokens(d.text()),
                    },
                    Some(&link),
                )?;
            }
            edits.insert(d.w.index, c.text.clone());
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn finish(
        mut self,
        db: &Vault,
        thread: &str,
        q: &Request,
        cfg: &Settings,
        state: &State,
        docs: &[Doc],
        rows: usize,
        capacity: bool,
        stats: &mut Value,
        receipt: &mut Option<Value>,
        grant: &mut Option<Value>,
        ledger: &mut Ledger,
    ) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        let mut cooldown = self.previous.take().map(|s| s.cooldown).unwrap_or_default();
        if self.decision.is_null() && q.budget["stageEvent"] == "queued" {
            self.decision = json!({"count":0,"saved":0,"rewrite":0,"code":"expired",
                "reason":"交接快照已失效或当前处于恢复保护"});
        }
        if !self.selected.is_empty() && capacity {
            self.decision = json!({"count":0,"saved":0,"rewrite":0,"code":"capacity","reason":"归档容量不足，保留原文"});
        }
        let current = stats["current"].as_u64().unwrap_or(0) as usize;
        let Some(r) = receipt else { return Ok(()) };
        if !self.selected.is_empty() && !capacity {
            cooldown.step = q.round;
            cooldown.after = current;
            cooldown.count += 1;
            cooldown.rewrite += self.decision["rewrite"].as_u64().unwrap_or_default() as usize;
            r["checkpointCount"] = json!(self.selected.len());
            r["checkpointSaved"] = self.decision["saved"].clone();
            r["checkpointRewrite"] = self.decision["rewrite"].clone();
            stats["reason"] = json!("按阶段缩短已完成的工具结果，原文可回读");
        }
        self.account(ledger, q, cfg, docs, stats, r)?;
        if let Some(data) = self.decision.as_object_mut() {
            data.remove("code");
            stats["checkpoint"] = self.decision;
        }
        if q.round as usize <= cfg.keepRounds
            || q.round == 0
            || capacity
            || cost::tier(q, current) == 0 && cooldown.count == 0
            || !docs.iter().any(|d| d.w.group == q.group)
        {
            return Ok(());
        }
        let next = Snapshot {
            at: now(),
            rows,
            step: q.round,
            raw: q.total,
            reads: state.reads,
            stamp: witness(q, docs, rows)?,
            seal: r["seal"].as_str().ok_or(STALE)?.to_owned(),
            cooldown,
            mark: None,
        };
        let value = hex::encode(db.key.pack(&next, &label(thread, q))?);
        grant.get_or_insert_with(|| json!({}))["checkpoint"] = json!(value);
        Ok(())
    }
}
