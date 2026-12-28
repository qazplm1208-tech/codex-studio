//! 只在切换到新任务轮时评估长间隔恢复。时间是检查门槛，不是缓存已失效的证明。
use crate::budget::{Plan, gain};
use crate::config::Settings;
use crate::model::{Candidate, Doc, Request};
use crate::preview::{can_idle, render};
use crate::util::{Result, hash, now, tokens, valid_sig};
use crate::vault::State;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::io::{BufWriter, Write};

#[derive(Default)]
pub struct Resume {
    pub witness: Option<Value>,
    pub minutes: u64,
    pub verified: bool,
    pub hold: bool,
}

impl Resume {
    pub fn evaluate(
        q: &Request,
        docs: &[Doc],
        cfg: &Settings,
        state: &State,
        plan: &Plan,
        mid: bool,
    ) -> Result<Self> {
        let turn = q.turn.as_deref().unwrap_or_default();
        if q.wire != 2
            || q.budget["v"] != 1
            || !cfg.cut()
            || !cfg.idleTrim
            || turn.is_empty()
            || q.group == 0
            || plan.estimate < cfg.resumeMinTokens
            || q.window.is_none_or(|n| n <= 0)
        {
            return Ok(Self::default());
        }
        // 核对完整正文摘要、来源、工具名、顺序、归属、任务轮和路由。只保存合并摘要。
        // 长会话可能有数千条元数据；分段喂给摘要器，避免额外分配整个索引和 JSON。
        let mut digest = Sha256::new();
        {
            let mut sink = BufWriter::with_capacity(8192, &mut digest);
            serde_json::to_writer(
                &mut sink,
                &(
                    2,
                    q.agent,
                    &q.provider,
                    &q.host,
                    &q.budget["anchor"]["resumeScope"],
                ),
            )?;
            for d in docs {
                serde_json::to_writer(
                    &mut sink,
                    &(
                        d.w.index,
                        &d.w.id,
                        &d.w.name,
                        &d.w.source,
                        &d.segment.digest,
                        d.w.group,
                        d.w.round,
                        d.w.read,
                        d.w.failed,
                    ),
                )?;
            }
            sink.flush()?;
        }
        let stamp = hex::encode(digest.finalize());
        let next = json!({"turn":hash(turn),"group":q.group,"stamp":stamp});
        let prev = &state.last;
        let at = prev["at"].as_u64().unwrap_or_default().max(plan.prior_at);
        let elapsed = now().saturating_sub(at) / 60000;
        let transition = !mid
            && !state.force
            && at > 0
            && prev["resume"]["turn"].is_string()
            && prev["resume"]["turn"] != next["turn"]
            && prev["resume"]["group"]
                .as_u64()
                .is_some_and(|g| g < q.group as u64)
            && prev["current"].as_u64().unwrap_or_default() >= cfg.resumeMinTokens as u64;
        let due = transition && elapsed >= cfg.resumeIdleMinutes as u64;
        let verified = due
            && prev["model"] == q.model
            && prev["window"].as_i64() == q.window
            && prev["resume"]["stamp"] == next["stamp"]
            && docs
                .iter()
                .all(|d| d.w.group < q.group && d.w.round <= q.round);
        // 重启后可能没有进程内锚点。间隔短时也不以普通小切破坏仍可能命中的旧段。
        let hold = due
            || (transition
                && cfg.cacheFirst
                && cfg.protectPrefix
                && plan.estimate.saturating_mul(4)
                    < (q.window.unwrap_or_default() as usize).saturating_mul(3));
        Ok(Self {
            witness: Some(next),
            minutes: if due { elapsed.min(1_000_000) } else { 0 },
            verified,
            hold,
        })
    }
}

// 从靠近末尾的旧读取开始倒序评估；一次最多处理 40 段、原文合计不超过 2 MiB。
// 每次向前扩展都会暴露更早的后缀，因此按“省去的输入减去可能需重读的后缀”择优。
// 即使再往前添加的块仍过最低收益线，也不能用微小的节省换掉大段连续前缀。
pub fn select(
    docs: &[Doc],
    cfg: &Settings,
    q: &Request,
    floor: usize,
    planned: &HashSet<usize>,
    total: usize,
) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    let mut bytes = 0usize;
    let mut best = (0usize, 0usize, 0usize);
    for row in docs[floor..].iter().rev() {
        if candidates.len() >= 40 || bytes >= 2 * 1024 * 1024 {
            break;
        }
        if row.w.group == 0
            || row.w.group >= q.group
            || row.w.prefix.is_none_or(|n| n <= 0)
            || row.w.round.saturating_add(cfg.keepRounds.max(3) as u32) > q.round
            || planned.contains(&row.seq)
            || !valid_sig(&row.w.source)
            || bytes + row.w.bytes > 2 * 1024 * 1024
            || !can_idle(row)
        {
            continue;
        }
        let Some(mut value) = render(row, "cut", cfg.diagnosticPreview, cfg.studioRevisions.B16)
        else {
            continue;
        };
        if tokens(&value.text) * 2 > tokens(row.text()) {
            continue;
        }
        bytes += row.w.bytes;
        value.variant = "idle";
        candidates.push(value);
        let Some((saved, rewrite, prefix)) = gain(docs, &candidates, total) else {
            continue;
        };
        if prefix == 0
            || prefix >= total
            || saved > total - prefix
            || saved < cfg.minCutBenefit.max(4096)
            || saved <= rewrite
        {
            continue;
        }
        let score = (saved - rewrite, saved, candidates.len());
        if score > best {
            best = score;
        }
    }
    candidates.truncate(best.2);
    candidates.reverse();
    candidates
}
