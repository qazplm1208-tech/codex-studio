//! 单会话投影。入口只消费已配对的纯文本块，保证替换前先归档并复核。
//! 不改变原会话、工具调用顺序、模型选择、审批和服务器请求字段。
use crate::bank::{Bank, Input, Packet, excluded, restricted};
use crate::budget::{Plan, TurnBudget, profitable};
use crate::checkpoint::{self, Phase};
use crate::config::{Mode, Settings};
use crate::delta::duplicates;
use crate::model::{Candidate, Doc, Request};
use crate::policy::{Policy, local};
use crate::preview::render;
use crate::resume::Resume;
use crate::util::{Error, Result, now, tokens, valid_id};
use crate::vault::{Vault, Write};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Default)]
struct Session {
    seen: HashSet<String>,
    agent_ids: HashSet<String>,
    budget: TurnBudget,
    policy: Policy,
    economics: checkpoint::Ledger,
}

#[derive(Default)]
pub struct Projector {
    pub bank: Bank,
    sessions: VecDeque<(String, Session)>,
    date: String,
}

fn documents(
    db: &Vault,
    bank: &mut Bank,
    session: &Session,
    thread: &str,
    q: &Request,
    all: Vec<Input>,
    settings: &Settings,
) -> Result<Vec<Doc>> {
    let mut ids = HashSet::new();
    let mut docs = Vec::with_capacity(all.len());
    for Input { row: w, segment } in all {
        if !valid_id(&w.id) || w.name.is_empty() || excluded(&w.name) {
            continue;
        }
        if !ids.insert(w.id.clone()) {
            return Err(Error("重复的工具调用编号"));
        }
        let capture = bank
            .take(thread, &w.id, &segment.text)
            .filter(|_| !w.inline);
        let captured = (w.inline || capture.is_some()) && (!q.agent || w.group == q.group);
        // 将原调用及来源绑定到预览自身的加密 AAD。只在严格模式的实际成功读取上签发。
        let key = if q.wire == 2
            && !q.agent
            && settings.studioRevisions.B17
            && w.verified
            && w.read
            && !w.failed
            && !w.inherited
            && crate::util::valid_sig(&w.source)
        {
            db.semantic_key(thread, &w, &segment.digest)
        } else {
            Doc::new_key(thread, &w.id, &segment.digest)
        };
        let old = segment.previous(db, thread, &w.id)?;
        if q.agent && !captured && old.is_none() && !session.seen.contains(&key) {
            continue;
        }
        let captured_hidden = capture.filter(|s| captured && s.as_str() != segment.text);
        let mismatch = old
            .as_ref()
            .is_some_and(|x| captured && x.raw.as_deref() != captured_hidden.as_deref());
        let hidden = old.as_ref().and_then(|x| x.raw.clone()).or(captured_hidden);
        let protected = w.failed
            || segment.restricted
            || mismatch
            || hidden.as_ref().is_some_and(|s| restricted(s))
            // 只保护本轮尚未归档的读取。已有入站预览保持原样，阶段筛选另查完整原文。
            || (q.checkpoint && q.wire == 2 && settings.checkpoints(q.agent)
                && w.group == q.group && w.read && old.is_none() && segment.unresolved());
        let current = old
            .as_ref()
            .filter(|x| {
                !protected
                    && settings.use_preview(&x.kind)
                    && x.preview.len() < w.bytes
                    && tokens(&x.preview) < tokens(&segment.text)
            })
            .map(|x| x.preview.clone());
        let count = current
            .as_ref()
            .map_or_else(|| tokens(&segment.text), |x| tokens(x));
        let fresh = captured
            || (q.wire != 2
                && !session.seen.contains(&key)
                && w.group == q.group
                && w.round == q.round);
        docs.push(Doc {
            w,
            segment,
            seq: docs.len(),
            key,
            hidden,
            old,
            current,
            captured,
            fresh,
            protected,
            count,
            keep: None,
            rate: 1.0,
        });
    }
    Ok(docs)
}

fn repeats(
    docs: &[Doc],
    settings: &Settings,
    floor: usize,
    planned: &mut HashSet<usize>,
) -> Vec<Candidate> {
    let mut changes = Vec::new();
    for value in duplicates(docs, settings) {
        if value.seq < floor {
            continue;
        }
        if let Some(basis) = value.basis
            && planned.insert(basis)
        {
            let prior = &docs[basis];
            changes.push(Candidate::new(prior, "basis", prior.text().to_owned()));
        }
        planned.insert(value.seq);
        changes.push(value);
    }
    changes
}

// B23 先检查整批，再按原序跳过放不下的项。禁止从混合计划中单独摘出预览，
// 也不能把仅凭首尾对上的隐藏原件、继承结果或已经投影过的内容当成新读取。
fn fit_ingress(
    cfg: &Settings,
    q: &Request,
    docs: &[Doc],
    changes: &mut Vec<Candidate>,
    mut room: usize,
) -> bool {
    if room == 0
        || !cfg.studioRevisions.B23
        || !cfg.studioRevisions.B17
        || q.wire != 2
        || q.agent
        || changes.len() < 2
    {
        return false;
    }
    if !changes.iter().all(|item| {
        let d = &docs[item.seq];
        item.kind == "ingress"
            && item.basis.is_none()
            && d.fresh
            && d.captured
            && d.old.is_none()
            && d.current.is_none()
            && d.hidden.is_none()
            && !d.protected
            && d.w.group == q.group
            && d.w.round == q.round
            && d.w.read
            && d.w.verified
            && !d.w.failed
            && !d.w.inherited
            && crate::util::valid_sig(&d.w.source)
    }) {
        return false;
    }
    changes.retain(|item| {
        let Some(left) = room.checked_sub(docs[item.seq].raw().len()) else {
            return false;
        };
        room = left;
        true
    });
    !changes.is_empty()
}

fn stage(
    docs: &[Doc],
    cfg: &Settings,
    q: &Request,
    changes: &mut Vec<Candidate>,
) -> Option<(Value, String)> {
    let planned: HashSet<usize> = changes.iter().map(|c| c.seq).collect();
    let mut best = (0usize, 0usize, 0usize);
    let mut range = (0usize, 0usize);
    for d in docs {
        if d.w.group >= q.group
            || d.w.round as usize + cfg.keepRounds > q.round as usize
            || d.protected
            || d.old.as_ref().is_some_and(|o| o.phase.is_some())
            || matches!(
                d.old_kind(),
                "fold" | "repeat" | "overlap" | "delta" | "basis"
            )
            || d.count < 150
            || planned.contains(&d.seq)
        {
            range = (d.seq + 1, 0);
            continue;
        }
        if d.seq > range.0 && (docs[d.seq - 1].w.group != d.w.group || d.seq - range.0 == 10) {
            range = (d.seq, 0);
        }
        range.1 += d.count;
        if range.1 > best.2 {
            best = (range.0, d.seq + 1, range.1)
        }
    }
    if best.2 <= 700 {
        return None;
    }
    let mut refs = Vec::new();
    for d in &docs[best.0..best.1] {
        if let Some(prior) = &d.old {
            refs.push(prior.name.clone());
        } else {
            let c = Candidate::new(d, "stage", d.text().to_owned());
            refs.push(c.name.clone());
            changes.push(c);
        }
    }
    let ids = serde_json::to_string(&refs).ok()?;
    let message = format!(
        "<live_compact_notice>旧阶段工具输出可折叠。需要时先用 live_compact_context 的 read 核对原文，再单独调用 fold，ids 为 {ids}，summary 保留已验证结果、路径、约束、失败与待办。也可继续正常回答。</live_compact_notice>"
    );
    Some((json!({"refs":refs,"until":now()+30*60000}), message))
}

impl Projector {
    pub fn discard(&mut self, thread: &str) {
        self.bank.discard(thread);
        self.sessions.retain(|(t, _)| t != thread);
    }

    pub fn project(
        &mut self,
        db: &Vault,
        thread: &str,
        q: &mut Request,
        cfg: &Settings,
    ) -> Result<Value> {
        if cfg.mode == Mode::Off
            || db.paused(thread)?
            || (q.agent && (!cfg.subagentTools || q.wire != 2))
        {
            self.discard(thread);
            return Ok(json!({}));
        }
        let count = q.rows.len();
        let rows = std::mem::take(&mut q.rows);
        let packet = if q.agent {
            let mut owned = self
                .sessions
                .iter()
                .find(|(name, _)| name == thread)
                .map(|(_, s)| s.agent_ids.clone())
                .unwrap_or_default();
            // 子代理重开后，仅补回本线程已入库的调用。数据库查询不读工具正文。
            let mut stmt=db.db.prepare_cached("SELECT callId FROM archive WHERE thread=? AND length(callId)<=240 ORDER BY ts DESC LIMIT 6000")?;
            for id in stmt.query_map([thread], |r| r.get::<_, String>(0))? {
                owned.insert(id?);
            }
            self.bank
                .scoped(thread, q.wire, q.round, rows, cfg.lazyInputs, Some(&owned))?
        } else {
            self.bank
                .hydrate(thread, q.wire, q.round, rows, cfg.lazyInputs)?
        };
        let (input, wire, refilled) = match packet {
            Packet::Missing(need) => return Ok(json!({"need":need})),
            Packet::Ready(input, wire, refilled) => (input, wire, refilled),
        };
        let mut session = self
            .sessions
            .iter()
            .position(|x| x.0 == thread)
            .and_then(|i| self.sessions.remove(i))
            .map(|x| x.1)
            .unwrap_or_default();
        let result = self.apply(
            db,
            thread,
            q,
            cfg,
            &mut session,
            count,
            input,
            wire,
            refilled,
        );
        self.bank.prune();
        if result.is_ok() {
            if self.sessions.len() >= 4 {
                self.sessions.pop_front();
            }
            self.sessions.push_back((thread.to_owned(), session));
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn apply(
        &mut self,
        db: &Vault,
        thread: &str,
        q: &Request,
        cfg: &Settings,
        session: &mut Session,
        count: usize,
        input: Vec<Input>,
        wire: Value,
        refilled: bool,
    ) -> Result<Value> {
        // 同一短事务保证配置、容量和已验预览不被另一个窗口交错更新。
        let tx = db.transaction()?;
        db.ensure(thread)?;
        db.usage(thread, &q.latest_usage)?;
        let state = db.state(thread)?;
        if state.paused || db.settings()? != *cfg {
            return Ok(json!({}));
        }
        let mut docs = documents(db, &mut self.bank, session, thread, q, input, cfg)?;
        if docs.is_empty() {
            return Ok(json!({}));
        }
        if q.checkpoint && cfg.checkpoints(q.agent) && q.wire == 2 {
            checkpoint::restore(db, thread, q.agent, &mut docs)?;
        }
        let mut phase = Phase::begin(db, thread, q, cfg, &state);
        let floor = docs
            .iter()
            .rposition(|r| matches!(r.old_kind(), "cut" | "fold"))
            .map_or(0, |n| n + 1);
        let window = q
            .window
            .filter(|n| *n > 0)
            .or_else(|| state.usage["window"].as_i64().filter(|n| *n > 0))
            .unwrap_or(200_000)
            .min(1_000_000_000) as usize;
        let plan = Plan::make(q, count, &mut docs, &state, cfg)?;
        let defer = phase.advise(&mut session.economics, q, cfg, &docs, &state, &plan)?;
        let total = plan.estimate;
        let mid = docs.iter().any(|d| d.w.group == q.group);
        let resume = Resume::evaluate(q, &docs, cfg, &state, &plan, mid)?;
        let cut = !q.agent
            && !phase.marked()
            && !resume.hold
            && session.budget.allow(q, cfg, total, mid, state.force);
        // 已确认的热前缀优先保护。首次预览开启时不因窗口压力改写旧段，手动整理和
        // 长间隔恢复仍需独立核对来源和收益，不假定服务端缓存永不过期。
        let pressure = total.saturating_mul(4) >= window.saturating_mul(3);
        let warm = cfg.cacheFirst
            && cfg.protectPrefix
            && plan.boundary > 0
            && !state.force
            && (cfg.earlyPreview && cfg.ingress() || !pressure);
        let mut protected = 0usize;
        if plan.boundary > 0 {
            for d in &mut docs {
                if d.w.index < plan.boundary {
                    d.captured = false;
                    d.fresh = false;
                }
            }
        }
        let recall = db.recall_signal(thread, q, cfg.studioRevisions.B15);
        let notify = !q.agent
            && session
                .policy
                .assess(q, &docs, total, window, state.reads, recall)
            && !defer;
        let mut planned = HashSet::new();
        let mut changes = repeats(&docs, cfg, floor, &mut planned);
        let local = local(q);
        let mut eligible = Vec::new();
        let mut decision_count = 0;
        for d in &docs[floor..] {
            if d.protected || d.old.is_some() || planned.contains(&d.seq) {
                continue;
            }
            // 只在第一次送出前处理已确认来源的长读取，不回改既有的模型历史。
            let early = cfg.earlyPreview
                && d.fresh
                && d.captured
                && d.w.read
                && d.hidden.is_none()
                && d.w.bytes >= 16 * 1024
                && d.count >= cfg.ingressMinTokens
                && crate::preview::early_candidate(d.text());
            if d.fresh
                && cfg.ingress()
                && tokens(d.raw()) > 1300
                && (early || !d.w.read || tokens(d.raw()) > 12000)
                && decision_count < 48
                && let Some(value) =
                    render(d, "ingress", cfg.diagnosticPreview, cfg.studioRevisions.B16)
                && (early && tokens(&value.text) * 2 < d.count
                    || (!d.w.read || tokens(d.raw()) > 12000)
                        && session.policy.accepts(d, cfg, total, &value.text))
            {
                changes.push(value);
                decision_count += 1;
                planned.insert(d.seq);
                continue;
            }
            if cut
                && (!local || d.w.group == q.group)
                && d.w.round as usize + cfg.keepRounds <= q.round as usize
            {
                if warm && d.w.index < plan.boundary {
                    protected += 1;
                } else {
                    eligible.push(d);
                }
            }
        }
        for d in crate::policy::cut_span(&eligible, cfg) {
            if decision_count >= 48 {
                break;
            }
            if let Some(c) = render(d, "cut", cfg.diagnosticPreview, cfg.studioRevisions.B16) {
                changes.push(c);
                planned.insert(d.seq);
                decision_count += 1;
            }
        }
        let mut blocked = false;
        let mut charge = None;
        if changes.iter().any(|x| x.kind == "cut") && !state.force {
            if mid {
                charge = session.budget.check(&docs, &changes, total);
                blocked = charge.is_none();
            } else if cfg.protectPrefix {
                blocked = !profitable(&docs, &changes, total, cfg.minCutBenefit);
            }
            if blocked {
                changes.retain(|x| x.kind != "cut");
            }
        }
        if resume.verified && total <= window && !phase.marked() {
            changes.extend(crate::resume::select(&docs, cfg, q, floor, &planned, total));
        }
        if !resume.hold {
            phase.select(db, thread, q, cfg, &docs, &state, &plan, &changes, recall)?;
        }
        // 自动小切会改写既有内容，折叠提示只附在新结果末尾。高压时仍可提示，
        // 直到收到带有效阶段编号的 fold 调用，旧前缀与原件都要原样保留。
        let can_offer = !warm
            || pressure
                && docs.last().is_some_and(|d| {
                    d.w.index >= plan.boundary
                        && d.w.index + 1 == count
                        && d.w.group == q.group
                        && !d.protected
                });
        let mut notice = if cfg.ingress() && notify && can_offer && !resume.hold && !phase.marked()
        {
            stage(&docs, cfg, q, &mut changes)
        } else {
            None
        };
        let mut stats = json!({
            "repeat":0,"overlap":0,"runs":0,"paths":0,"delta":0,"span":0,"bodyRepeat":0,"idle":0,"diagnostics":0,
            "wire":wire,"refill":refilled,"protectedPrefix":blocked||protected>0,"protected":protected,"version":crate::config::STRATEGY_VERSION,"at":now(),
            "model":q.model,"route":if local{"local"}else{"cloud"},"window":window,"total":total,
            "projection":plan.local,"round":q.round,"ingress":0,"cut":0,"fold":0,"reused":0,"saved":0,
            "stage":notice.is_some(),"earliest":null,"reason":"本轮没有可缩短的输出"
        });
        if resume.minutes > 0 {
            stats["resumeMinutes"] = json!(resume.minutes);
            stats["resumeVerified"] = json!(resume.verified);
        }
        if let Some(next) = resume.witness {
            stats["resume"] = next
        }
        let mut edits = HashMap::new();
        let increment = |s: &mut Value, k: &str| s[k] = json!(s[k].as_u64().unwrap_or(0) + 1);
        for d in &docs {
            if let Some(value) = &d.current {
                edits.insert(d.w.index, value.as_str().to_owned());
                increment(&mut stats, "reused");
                if d.old_kind() == "fold" {
                    increment(&mut stats, "fold")
                }
            }
        }
        let phase_bytes = phase.bytes(&docs);
        let size = phase_bytes
            + changes
                .iter()
                .map(|c| docs[c.seq].raw().len())
                .sum::<usize>();
        let room = if size == 0 {
            0
        } else {
            (cfg.maxMB * 1024 * 1024).saturating_sub(db.total_bytes()?)
        };
        let capacity = size > room;
        let partial = capacity
            && !state.force
            && !phase.marked()
            && phase_bytes == 0
            && q.budget["stageEvent"] != "queued"
            && notice.is_none()
            && !resume.hold
            && fit_ingress(cfg, q, &docs, &mut changes, room);
        if capacity {
            stats["reason"] = json!(if partial {
                "归档余量不足，仅缩短部分独立读取，其余保留原文"
            } else {
                "归档已达到上限，本轮保留新原文"
            });
            stats["stage"] = json!(false);
            notice = None;
        }
        if !capacity || partial {
            let mut removed = 0usize;
            for item in changes {
                let doc = &docs[item.seq];
                db.write(
                    thread,
                    Write {
                        name: &item.name,
                        id: &doc.w.id,
                        tool: &doc.w.name,
                        kind: item.kind,
                        visible: &doc.segment.digest,
                        raw: doc.raw(),
                        preview: &item.text,
                        before: tokens(doc.text()),
                    },
                )?;
                if matches!(item.kind, "stage" | "basis") {
                    continue;
                }
                if tokens(&item.text) >= tokens(doc.text()) || item.text.len() >= doc.w.bytes {
                    return Err(Error("投影没有缩短，原文保持不变"));
                }
                removed += tokens(doc.text()) - tokens(&item.text);
                if item.text.contains("诊断候选行 ") {
                    increment(&mut stats, "diagnostics")
                }
                increment(&mut stats, item.kind);
                match item.variant {
                    "runs" | "paths" => increment(&mut stats, item.variant),
                    "span" => increment(&mut stats, "span"),
                    "body" => increment(&mut stats, "bodyRepeat"),
                    "idle" => {
                        increment(&mut stats, "idle");
                        stats["idleBytes"] = json!(
                            stats["idleBytes"].as_u64().unwrap_or(0)
                                + doc.text().len().saturating_sub(item.text.len()) as u64
                        );
                    }
                    _ => {}
                }
                edits.insert(doc.w.index, item.text);
            }
            if !capacity && let Some(cost) = charge {
                session.budget.commit(total, q.round, cost)
            }
            if removed > 0 {
                session.policy.retired(total, removed, mid)
            }
            if !capacity {
                phase.publish(db, thread, q, &docs, &mut edits)?;
            }
        }
        stats["used"] = json!(edits.len());
        stats["earliest"] = json!(edits.keys().min());
        let mut saved = 0;
        if q.agent {
            session.agent_ids = docs.iter().map(|d| d.w.id.clone()).collect();
            session.seen = docs.iter().map(|d| d.key.clone()).collect();
        }
        for d in &docs {
            if q.wire != 2 {
                session.seen.insert(d.key.clone());
            }
            if let Some(t) = edits.get(&d.w.index) {
                saved += tokens(d.text()).saturating_sub(tokens(t))
            }
        }
        if session.seen.len() > 10000 {
            session.seen = docs.iter().map(|d| d.key.clone()).collect()
        }
        stats["saved"] = json!(saved);
        if !capacity {
            let used = |key: &str| stats[key].as_u64().unwrap_or(0) > 0;
            let reason = if blocked {
                "缓存前缀保护，本轮跳过小切"
            } else if used("idle") {
                "长间隔后已缩短可回读的历史工具内容"
            } else if resume.minutes > 0 && !resume.verified {
                "续接见证不匹配，保持原有前缀"
            } else if resume.verified {
                "原有前缀更划算，长间隔续接未改写旧段"
            } else if used("span") {
                "已保留同源长文本的全部变更与原文引用"
            } else if used("delta") {
                "已发送新增、删除和替换行的差异"
            } else if used("paths") || used("runs") {
                "已缩写重复路径或连续相同的行，原文可回读"
            } else if used("repeat") || used("overlap") {
                "已缩短本次读取中的重复文本"
            } else if used("ingress") || used("cut") {
                "已完成本地压缩"
            } else if protected > 0 {
                "已保护连续请求的相同工具前缀"
            } else if used("reused") {
                "沿用已验证的归档预览"
            } else if notice.is_some() {
                "可进行阶段折叠"
            } else {
                "本轮没有可缩短的输出"
            };
            stats["reason"] = json!(reason);
        }
        let correction = if capacity { 0 } else { phase.correction(&docs) };
        let mut receipt = plan.receipt(&docs, count, &edits, correction, &mut stats)?;
        let mut grant = notice.as_ref().map(|n| n.0.clone());
        phase.finish(
            db,
            thread,
            q,
            cfg,
            &state,
            &docs,
            count,
            capacity,
            &mut stats,
            &mut receipt,
            &mut grant,
            &mut session.economics,
        )?;
        db.store_stats(thread, &stats, grant.as_ref())?;
        if cfg.usageStats {
            let _ = db.measure(&stats, cfg.usageRetentionDays, &mut self.date);
        }
        let mut rendered = Vec::with_capacity(edits.len());
        for d in &docs {
            if let Some(text) = edits.remove(&d.w.index) {
                rendered.push(json!({"index":d.w.index,"id":d.w.id,"text":text}));
            }
        }
        let mut result = json!({"edits":rendered});
        if let Some(v) = receipt {
            result["receipt"] = v
        }
        if let Some((_, text)) = notice {
            result["notice"] = json!(text)
        }
        if serde_json::to_vec(&result)?.len() >= 8 * 1024 * 1024 {
            return Err(Error("归档结果过大，已保留原文"));
        }
        tx.commit()?;
        Ok(result)
    }
}

#[cfg(test)]
mod capacity_tests {
    use super::*;
    use crate::model::Wire;

    fn batch() -> (Request, Vec<Doc>) {
        let temp = tempfile::tempdir().unwrap();
        let db = Vault::open(&temp.path().join("live-compact")).unwrap();
        let mut bank = Bank::default();
        let q = Request {
            wire: 2,
            group: 1,
            round: 3,
            ..Default::default()
        };
        let rows = [36_000, 19_000, 16_500]
            .into_iter()
            .enumerate()
            .map(|(index, bytes)| Wire {
                id: format!("read_{index}"),
                name: "read_file".into(),
                group: q.group,
                round: q.round,
                index,
                bytes,
                text: Some("x".repeat(bytes)),
                signature: "a".repeat(32),
                source: "b".repeat(32),
                inline: true,
                read: true,
                verified: true,
                ..Default::default()
            })
            .collect();
        let Packet::Ready(all, ..) = bank.hydrate("test", 2, q.round, rows, true).unwrap() else {
            unreachable!();
        };
        let docs = documents(
            &db,
            &mut bank,
            &Session::default(),
            "test",
            &q,
            all,
            &Settings::default(),
        )
        .unwrap();
        (q, docs)
    }

    fn candidates(docs: &[Doc]) -> Vec<Candidate> {
        docs.iter()
            .map(|d| Candidate::new(d, "ingress", "可回读预览".into()))
            .collect()
    }

    #[test]
    fn partial_fits_in_original_order_and_never_exceeds_room() {
        let (q, docs) = batch();
        for (room, expected) in [
            (0, vec![]),
            (16_499, vec![]),
            (16_500, vec![2]),
            (35_499, vec![1]),
            (35_500, vec![1, 2]),
            (52_500, vec![0, 2]),
        ] {
            let mut items = candidates(&docs);
            let partial = fit_ingress(&Settings::default(), &q, &docs, &mut items, room);
            assert_eq!(partial, !expected.is_empty());
            if partial {
                assert_eq!(items.iter().map(|c| c.seq).collect::<Vec<_>>(), expected);
                assert!(items.iter().map(|c| docs[c.seq].raw().len()).sum::<usize>() <= room);
            }
        }
    }

    #[test]
    fn unsafe_or_dependent_batch_stays_whole() {
        let (mut q, mut docs) = batch();
        for flags in [json!({"B17":false}), json!({"B23":false}), json!({"B17":null})] {
            let cfg = Settings::default().patch(&json!({"studioRevisions":flags}));
            let mut items = candidates(&docs);
            assert!(!fit_ingress(&cfg, &q, &docs, &mut items, 35_500));
            assert_eq!(items.len(), 3);
        }
        let reject = |q: &Request, docs: &[Doc], mut items: Vec<Candidate>| {
            assert!(!fit_ingress(&Settings::default(), q, docs, &mut items, 35_500));
            assert_eq!(items.len(), 3, "拒绝拆批前不能先丢掉超额项");
        };
        for kind in ["basis", "delta", "stage", "cut", "fold", "repeat", "overlap"] {
            let mut items = candidates(&docs);
            items[0].kind = kind;
            reject(&q, &docs, items);
        }
        let mut items = candidates(&docs);
        items[2].basis = Some(1);
        reject(&q, &docs, items);
        q.agent = true;
        reject(&q, &docs, candidates(&docs));
        q.agent = false;
        q.wire = 1;
        reject(&q, &docs, candidates(&docs));
        q.wire = 2;
        docs[0].hidden = Some(std::rc::Rc::new("不可推断的被截断正文".into()));
        reject(&q, &docs, candidates(&docs));
        docs[0].hidden = None;
        docs[0].w.verified = false;
        reject(&q, &docs, candidates(&docs));
        docs[0].w.verified = true;
        docs[0].w.source.clear();
        reject(&q, &docs, candidates(&docs));
    }
}
