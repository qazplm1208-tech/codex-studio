//! 使用当前请求的窗口、前缀和可省输入，比较各候选起点的净收益。
//! 所有量都只是本机估算；不改变模型采样、计费字段或原生上下文上限。
use super::{Mark, Snapshot, preview};
use crate::{
    budget::Plan,
    config::Settings,
    model::{Candidate, Doc, Request},
    policy::Weight,
    util::{tokens, units, valid_sig},
};
use regex::Regex;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::LazyLock;

// 识别完整标签，不解释后面的文字。下划线也是正则的“单词字符”，因此不能只匹配
// TODO 两侧的单词边界；也不能把任意含有 todo、pending 的程序标识当成待办。
static OPEN_ITEM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i-u:\b(?:TODO|FIXME|PENDING|UNRESOLVED|BLOCKED)(?:[_-][a-z0-9]+)*\b)",
        r"|(?i-u:\b(?:TODO|FIXME|PENDING|UNRESOLVED|BLOCKED)[_-])\p{Han}+",
        r"|(?i-u:\b(?:ERROR|FAILED|FAILURE|APPROVAL|CRITICAL|CONSTRAINT|WAITING)(?:[_-][a-z0-9]+)+\b)",
        r"|待办|待处理|待核(?:实|验)?|待验证|待跟进|待复查|待复核|待修复|待确认|待解决|待审批",
        r"|未决|未完成|未解决|未处理|未确认|未核实|未验证|未修复|尚待处理|仍需复核|审批中"
    )).expect("待办标签规则无效")
});

pub(crate) fn unresolved(text: &str) -> bool {
    OPEN_ITEM.find_iter(text).any(|hit| {
        let tag = hit.as_str();
        if !tag.is_ascii() || !tag.contains(['_', '-']) {
            return true;
        }
        let after = text[hit.end()..].trim_start_matches([' ', '\t']);
        after.starts_with([':', '：'])
            || tag.bytes().any(|b| b.is_ascii_digit())
            || (!tag.bytes().any(|b| b.is_ascii_lowercase()) && !after.starts_with(['=', '(', '.']))
    })
}

static HOLD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?i)(?-u:\b)(?:pending|running|unresolved|in progress|waiting|TODO|FIXME|critical|approval|(?:final|key) (?:results?|evidence)|requires_confirmation|requires_approval|sha-?256)(?-u:\b)|"(?:success|ok)"\s*:\s*false|"(?:isError|is_error)"\s*:\s*true|审批|待处理|待核|待验证|未决|未完成|未解决|进行中|待定|阻塞|暂停|等待|关键(?:证据|结论|结果)|唯一证据|必须保留|不要折叠"#
).expect("阶段保留规则无效")
});

pub(super) fn tier(q: &Request, total: usize) -> usize {
    let window = q.window.unwrap_or_default().clamp(0, 1_000_000_000) as usize;
    if window < 16_000 || total > window {
        return 0;
    }
    let divisor = if q.agent { 2 } else { 1 };
    [
        (80_000usize, 25),
        (160_000, 50),
        (320_000, 72),
        (500_000, 88),
    ]
    .into_iter()
    .filter(|&(n, percent)| total >= n.min(window * percent / 100) / divisor)
    .count()
}

fn eligible(d: &Doc) -> bool {
    !d.protected
        && !d.w.inherited
        && !d.w.failed
        && !d.fresh
        && d.w.read
        && d.w.round > 0
        && matches!(
            d.w.name.as_str(),
            "read_file"
                | "read"
                | "view"
                | "fs_read"
                | "grep"
                | "list_dir"
                | "shell_command"
                | "exec_command"
                | "shell"
                | "exec"
        )
        && valid_sig(&d.w.source)
        && d.hidden.is_none()
        && matches!(d.old_kind(), "" | "ingress" | "cut")
        && !d.old.as_ref().is_some_and(|o| o.phase.is_some())
        && d.count >= 500
        && d.w.bytes <= 384 * 1024
        && !d.segment.unresolved()
        && !crate::preview::attention(d.text())
        && !HOLD.is_match(d.text())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn choose(
    q: &Request,
    cfg: &Settings,
    plan: &Plan,
    docs: &[Doc],
    snapshot: &Snapshot,
    mark: &Mark,
    summary: &str,
    planned: &HashSet<usize>,
    advice: super::economy::Advice,
    report: &mut Value,
) -> Vec<Candidate> {
    let total = plan.estimate;
    let level = tier(q, total);
    report["tier"] = json!(level);
    report["code"] = json!("protected");
    let divisor = if q.agent { 2 } else { 1 };
    if level == 0
        || total < cfg.midTokens.min(q.window.unwrap_or(0).max(0) as usize / 3) / divisor
        || total <= cfg.keepRoundTokens / divisor
    {
        report["code"] = json!("small");
        report["reason"] = json!("工作上下文尚短");
        return Vec::new();
    }
    let recent = cfg.keepRounds.max(3) as u32;
    let cooldown = &snapshot.cooldown;
    if cooldown.count > 0
        && (q.round.saturating_sub(cooldown.step) < recent.max(5)
            || total < cooldown.after.saturating_add(8000 / divisor)
            || cooldown.count >= 6)
    {
        report["code"] = json!("cooldown");
        report["reason"] = json!("距上次折叠过近，保持现有前缀");
        return Vec::new();
    }

    // 最近的工具步和仍在读的同源材料不得动。仅用确实观察过的步骤估计剩余采样上限。
    let mut active = HashSet::new();
    let mut steps = HashSet::new();
    for (i, d) in docs
        .iter()
        .rev()
        .filter(|d| d.w.group == q.group)
        .enumerate()
    {
        if d.w.index >= snapshot.rows || i < 3 || d.w.round.saturating_add(recent) > snapshot.step {
            active.insert(&d.w.source);
        }
        if d.w.index < snapshot.rows {
            steps.insert(d.w.round);
        }
    }
    let horizon = [0, 4, 7, 12, 16][level]
        .min(mark.remaining)
        .min(steps.len().max(1));
    let min_gain = cfg
        .minCutBenefit
        .max([0, 12_000, 8_000, 6_000, 4_000][level] / divisor);
    let base_floor = if cfg.cacheFirst && cfg.protectPrefix {
        total * [0, 65, 55, 48, 40][level] / 100
    } else {
        0
    }
    .max(16_000 / divisor);
    let floor = if advice.hot {
        base_floor.max(total * 67 / 100)
    } else {
        base_floor
    };
    let mut cache_guard = false;
    let mut removed = 0;
    let positions = docs
        .iter()
        .map(|d| {
            let prefix = d.keep.or_else(|| {
                let value = usize::try_from(d.w.prefix?).ok()?;
                value.checked_sub(removed)
            });
            removed += d.old_saved();
            prefix
        })
        .collect::<Vec<_>>();
    report["horizon"] = json!(horizon);
    report["prefixFloor"] = json!(floor);
    if advice.read_reserve > 0 {
        report["recallReserve"] = json!(advice.read_reserve);
    }

    let card = Weight::checkpoint(&q.model);
    let summary_tokens = tokens(summary).max(units(summary) / 2);
    let handoff =
        (summary_tokens + 44) as f64 * card.output + (summary_tokens + 96) as f64 * card.input;
    let margin = if plan.previous.is_some() { 1.10 } else { 1.30 };
    let mut candidates = Vec::new();
    let (mut bytes, mut saved) = (0usize, 0usize);
    let mut best = (0.0, 0, 0, 0, 0);
    report["reason"] = json!("没有可折叠的独立已完成结果");
    for d in docs.iter().rev() {
        if candidates.len() >= if q.agent { 20 } else { 32 } {
            break;
        }
        if d.w.group != q.group
            || d.w.index >= snapshot.rows
            || d.w.round.saturating_add(recent) > snapshot.step
            || active.contains(&d.w.source)
            || planned.contains(&d.seq)
            || bytes + d.w.bytes > 2 * 1024 * 1024 / divisor
        {
            continue;
        }
        let Some(prefix) = positions[d.seq] else {
            continue;
        };
        if prefix < base_floor || prefix >= total || !eligible(d) {
            continue;
        }
        if prefix < floor {
            cache_guard = true;
            continue;
        }
        let name = d
            .old
            .as_ref()
            .map_or_else(|| d.reference("checkpoint"), |old| old.name.clone());
        let text = preview(d, &name, &mark.memo);
        let cost = tokens(&text);
        if cost * 2 > d.count || text.len() >= d.w.bytes {
            continue;
        }
        let gain = ((d.count - cost) as f64 * d.rate).floor() as usize;
        if saved + gain > total - prefix {
            continue;
        }
        bytes += d.w.bytes;
        saved += gain;
        candidates.push(Candidate {
            seq: d.seq,
            kind: "checkpoint",
            variant: "",
            name,
            text,
            basis: None,
        });

        // 从最早变化的位置计算整个后缀，包含中间未修改的用户文字、工具调用和最后几步。
        // 即使高压也计入摘要输出、回填、可能的回读和重新建立缓存的额外开销。
        let rewrite = total - prefix - saved;
        let reread = ((saved / 24 + 96).min(1500) + advice.read_reserve) as f64 * card.input;
        let expense = (card.input - 1.0).max(0.0) * rewrite as f64 + handoff + reread;
        let net = (saved * horizon) as f64 - margin * expense * advice.margin();
        if saved >= min_gain && net <= 0.0 && (saved * horizon) as f64 > margin * expense {
            cache_guard = true;
        }
        report["candidateSaved"] = json!(saved);
        report["candidateRewrite"] = json!(rewrite);
        report["code"] = json!("cost");
        report["reason"] = json!("预计节省不足以抵消重建后缀和回读");
        if saved >= min_gain
            && net > best.0
            && cooldown.rewrite.saturating_add(rewrite) <= 96_000 / divisor
        {
            best = (net, candidates.len(), saved, rewrite, prefix);
        }
    }
    candidates.truncate(best.1);
    candidates.reverse();
    if !candidates.is_empty() {
        report["code"] = json!("applied");
        report["count"] = json!(best.1);
        report["saved"] = json!(best.2);
        report["rewrite"] = json!(best.3);
        report["prefix"] = json!(best.4);
        report["reason"] = json!("已核验已完成的阶段，保留最近活动和原件");
    } else if cache_guard {
        report["code"] = json!("cache");
        report["reason"] = json!("近期缓存读数或重建代价需要更高收益，保留当前前缀");
    }
    candidates
}
