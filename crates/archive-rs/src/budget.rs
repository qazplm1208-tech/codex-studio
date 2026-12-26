//! 在 Rust 引擎已确认历史输入的前提下，复核发出的预览，再按新增段估算。
//! 仅用于本机策略，服务端用量不受影响。
use crate::config::Settings;
use crate::model::{Candidate, Doc, Request};
use crate::util::{Result, hash, now, tokens};
use crate::vault::State;
use serde_json::{Value, json};
use std::collections::HashMap;

pub struct Plan {
    pub raw: usize,
    pub local: usize,
    pub estimate: usize,
    pub previous: Option<usize>,
    pub boundary: usize,
    pub prior_at: u64,
    wire: bool,
}

fn seal(docs: &[Doc], end: usize, edits: Option<&HashMap<usize, String>>) -> Result<String> {
    let mut pieces = Vec::new();
    for doc in docs {
        if doc.w.index >= end {
            continue;
        }
        let preview = match edits {
            Some(edits) => edits.get(&doc.w.index).map(String::as_str),
            None => doc.current.as_deref().map(String::as_str),
        };
        if let Some(text) = preview
            && text != doc.text()
        {
            pieces.push((doc.w.index, &doc.key, hash(text)));
        }
    }
    Ok(hash(serde_json::to_vec(&pieces)?))
}

impl Plan {
    pub fn make(
        q: &Request,
        count: usize,
        docs: &mut [Doc],
        state: &State,
        cfg: &Settings,
    ) -> Result<Self> {
        let wire = q.wire == 2 && q.budget["v"] == 1;
        let raw = q.total.clamp(1, 1_000_000_000) as usize;
        let saved: usize = docs.iter().map(Doc::old_saved).sum();
        let local = raw.saturating_sub(saved).max(1);
        let old_total = state.usage["totalTokens"]
            .as_u64()
            .unwrap_or(0)
            .min(1_000_000_000) as usize;
        let mut plan = Self {
            raw,
            local,
            estimate: if wire { local } else { local.max(old_total) },
            wire,
            previous: None,
            boundary: 0,
            prior_at: 0,
        };
        if !wire || (!cfg.dynamicBudget && !cfg.cacheFirst) {
            return Ok(plan);
        }
        let a = &q.budget["anchor"];
        let (Some(prior), Some(input), Some(rows), Some(at), Some(key)) = (
            a["raw"].as_u64(),
            a["input"].as_u64(),
            a["rows"].as_u64(),
            a["at"].as_u64(),
            a["seal"].as_str(),
        ) else {
            return Ok(plan);
        };
        if prior == 0
            || prior > raw as u64
            || !(1..=1_000_000_000).contains(&input)
            || rows == 0
            || rows > count as u64
            || at == 0
            || at > now() + 30000
            || key.len() != 64
        {
            return Ok(plan);
        }
        let (prior, input, rows) = (prior as usize, input as usize, rows as usize);
        let removed: usize = docs
            .iter()
            .filter(|r| r.w.index < rows)
            .map(Doc::old_saved)
            .sum();
        let baseline = prior.saturating_sub(removed);
        if baseline == 0 || baseline > local || key != seal(docs, rows, None)? {
            return Ok(plan);
        }
        // 工具预览与已完成请求逐项一致时，即使没有开启动态预算也能保护前缀。
        plan.boundary = rows;
        if !cfg.dynamicBudget {
            return Ok(plan);
        }
        let scale = input as f64 / baseline as f64;
        let next = input + (local - baseline);
        if !(0.2..=5.0).contains(&scale) || next > 1_000_000_000 {
            return Ok(plan);
        }
        plan.estimate = next;
        plan.previous = Some(input);
        plan.prior_at = at;
        let rate = scale.min(1.0);
        let mut offset = 0;
        for r in docs {
            if let Some(0..=1_000_000_000) = r.w.prefix {
                let old = (r.w.prefix.unwrap_or_default() as usize).saturating_sub(offset);
                r.keep = Some(
                    (old.min(baseline) as f64 * rate).floor() as usize
                        + old.saturating_sub(baseline),
                );
                if r.w.index < rows {
                    r.rate = rate;
                }
            }
            offset += r.old_saved();
        }
        Ok(plan)
    }

    pub fn receipt(
        &self,
        docs: &[Doc],
        count: usize,
        edits: &HashMap<usize, String>,
        stats: &mut Value,
    ) -> Result<Option<Value>> {
        let saved = stats["saved"].as_u64().unwrap_or(0) as usize;
        let local = self.raw.saturating_sub(saved).max(1);
        stats["current"] = json!(local);
        if !self.wire {
            return Ok(None);
        }
        let estimate = self
            .estimate
            .saturating_sub(self.local.saturating_sub(local))
            .max(1);
        let added = self.previous.map_or(0, |v| estimate.saturating_sub(v));
        let anchored = self.previous.is_some();
        stats["current"] = json!(estimate);
        stats["local"] = json!(local);
        stats["added"] = json!(added);
        stats["calibrated"] = json!(anchored);
        // 只累加与有效前缀相比新出现的结果，不重复计算每轮携带的旧预览。
        let saved_bytes: usize = if self.boundary > 0 {
            docs.iter()
                .filter(|d| d.w.index >= self.boundary && d.captured)
                .filter_map(|d| {
                    edits
                        .get(&d.w.index)
                        .map(|v| d.text().len().saturating_sub(v.len()))
                })
                .sum()
        } else {
            0
        };
        stats["savedBytes"] = json!(saved_bytes);
        Ok(Some(json!({
            "seal":seal(docs,count,Some(edits))?, "local":local, "estimate":estimate,
            "anchored":anchored, "added":added, "idle":stats["idle"].as_u64().unwrap_or(0),
            "protected":stats["protected"].as_u64().unwrap_or(0), "savedBytes":saved_bytes,
            "joinedBytes":stats["wire"]["joined"].as_u64().unwrap_or(0)
        })))
    }

    pub fn idle(
        &self,
        q: &Request,
        docs: &[Doc],
        cfg: &Settings,
        state: &State,
        mid: bool,
    ) -> Result<(bool, Option<Value>)> {
        let turn = q.turn.as_deref().unwrap_or("");
        if !self.wire || !cfg.idleTrim || !cfg.cut() || turn.is_empty() || q.group == 0 {
            return Ok((false, None));
        }
        let values: Vec<_> = docs
            .iter()
            .map(|d| (&d.key, d.w.group, d.w.round, &d.w.source))
            .collect();
        let stamp = hash(serde_json::to_vec(&values)?);
        let next = json!({"turn":hash(turn),"group":q.group,"stamp":stamp});
        let prev = &state.last;
        let age = now().saturating_sub(self.prior_at.max(prev["at"].as_u64().unwrap_or(0)));
        let allow = !mid
            && !state.force
            && prev["model"] == q.model
            && q.window.is_some()
            && prev["window"].as_i64() == q.window
            && prev["resume"]["turn"] != next["turn"]
            && prev["resume"]["group"]
                .as_u64()
                .is_some_and(|g| g < q.group as u64)
            && prev["resume"]["stamp"] == next["stamp"]
            && age >= cfg.resumeIdleMinutes as u64 * 60000
            && self.estimate >= cfg.resumeMinTokens
            && prev["current"].as_u64().unwrap_or(0) >= cfg.resumeMinTokens as u64;
        Ok((allow, Some(next)))
    }
}

#[derive(Default)]
pub struct TurnBudget {
    turn: String,
    after: usize,
    next: u32,
    charges: Vec<(u32, usize)>,
}

pub fn gain(docs: &[Doc], proposal: &[Candidate], total: usize) -> Option<(usize, usize, usize)> {
    let first = proposal
        .iter()
        .filter(|x| x.kind == "cut")
        .min_by_key(|x| x.seq)?;
    let before = &docs[first.seq];
    let removed: usize = docs[..first.seq].iter().map(Doc::old_saved).sum();
    let prefix = before.keep.or_else(|| {
        before
            .w
            .prefix
            .map(|p| (p.max(0) as usize).saturating_sub(removed))
    })?;
    let saved = proposal
        .iter()
        .filter(|x| x.kind == "cut")
        .map(|item| {
            let doc = &docs[item.seq];
            let value = tokens(doc.text()).saturating_sub(tokens(&item.text));
            (value as f64 * doc.rate).floor() as usize
        })
        .sum();
    let rewrite = total.saturating_sub(saved).saturating_sub(prefix);
    Some((saved, rewrite, prefix))
}

pub fn profitable(rows: &[Doc], proposal: &[Candidate], total: usize, min: usize) -> bool {
    if !proposal.iter().any(|r| r.kind == "cut") {
        return true;
    }
    gain(rows, proposal, total).is_some_and(|(saved, rewrite, _)| saved >= min && saved >= rewrite)
}

impl TurnBudget {
    pub fn allow(
        &mut self,
        q: &Request,
        cfg: &Settings,
        total: usize,
        mid: bool,
        forced: bool,
    ) -> bool {
        if self.turn != q.turn.as_deref().unwrap_or("") {
            *self = Self {
                turn: q.turn.clone().unwrap_or_default(),
                ..Self::default()
            };
        }
        self.charges
            .retain(|&(step, _)| q.round.saturating_sub(step) < 48);
        if forced {
            return total < cfg.bigGate && (!mid || total > cfg.keepRoundTokens);
        }
        if !cfg.cut() || total < cfg.minTokens || total >= cfg.bigGate {
            return false;
        }
        if !mid {
            return true;
        }
        if q.round < self.next
            || (self.after > 0 && total < self.after + 8000)
            || !cfg.midTurn
            || total < cfg.midTokens
            || total <= cfg.keepRoundTokens
        {
            return false;
        }
        if q.round as usize > cfg.keepRounds {
            self.next = q.round.saturating_add(4)
        }
        true
    }

    pub fn check(
        &self,
        rows: &[Doc],
        proposals: &[Candidate],
        total: usize,
    ) -> Option<(usize, usize)> {
        let (saved, rewrite, prefix) = gain(rows, proposals, total)?;
        let spent = self.charges.iter().map(|p| p.1).sum::<usize>();
        if saved < 8000
            || saved < rewrite
            || spent + rewrite > 96000
            || self.charges.len() >= 6
            || (total < 64000 && (prefix < 16000 || prefix * 2 < rewrite * 3))
            || (spent > 0 && total < 80000 && saved < 20000)
        {
            return None;
        }
        Some((saved, rewrite))
    }

    pub fn commit(&mut self, total: usize, round: u32, (saved, rewrite): (usize, usize)) {
        self.after = total.saturating_sub(saved);
        self.charges.push((round, rewrite));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bank::{Bank, Packet},
        model::Wire,
    };
    use std::rc::Rc;

    fn fixture() -> Vec<Doc> {
        let sample = "已读取的目录条目与数据编号，行内容正常。".repeat(55);
        let rows = (0..7)
            .map(|index| Wire {
                id: format!("tool-{index}"),
                index,
                name: "read_file".into(),
                prefix: Some((index * 80000) as i64),
                text: Some(sample.clone()),
                ..Default::default()
            })
            .collect();
        let Packet::Ready(items, _, _) =
            Bank::default().hydrate("thread", 0, 1, rows, true).unwrap()
        else {
            panic!("合成工具块不应提示缺项")
        };
        items
            .into_iter()
            .enumerate()
            .map(|(seq, v)| Doc {
                w: v.row,
                seq,
                segment: v.segment,
                key: format!("g{seq}"),
                hidden: None,
                old: None,
                current: None,
                captured: false,
                fresh: false,
                protected: false,
                count: tokens(&sample),
                keep: None,
                rate: 1.0,
            })
            .collect()
    }

    #[test]
    fn adjusted_prefix_and_changed_preview() {
        let mut docs = fixture();
        let budget = json!({"v":1,"anchor":{"input":426561,"rows":6,"seal":seal(&docs,6,None).unwrap(),"at":now()-300,"raw":688382}});
        let previous = State {
            usage: json!({"totalTokens":965000}),
            ..Default::default()
        };
        let q = Request {
            total: 690883,
            wire: 2,
            budget,
            ..Default::default()
        };
        let cfg = Settings::default();
        let plan = Plan::make(&q, 7, &mut docs, &previous, &cfg).unwrap();
        assert_eq!((plan.estimate, plan.local), (429062, 690883));
        assert!(docs[4].keep.unwrap() < 320000);
        let cut = Candidate::new(&docs[4], "cut", "短".into());
        assert!(!profitable(&docs, &[cut], plan.estimate, 500));
        docs[0].current = Some(Rc::new("外部折叠后预览".into()));
        docs[0].count = 10;
        let changed = Plan::make(&q, 7, &mut docs, &previous, &cfg).unwrap();
        assert!(changed.previous.is_none(), "预览变化后必须等待新一轮用量");
        assert_eq!(changed.estimate, changed.local);
    }

    #[test]
    fn rewrite_cooldown_and_new_turn_reset() {
        let mut current = TurnBudget::default();
        let mut q = Request {
            turn: Some("turn-a".into()),
            round: 7,
            ..Default::default()
        };
        let cfg = Settings::default();
        assert!(current.allow(&q, &cfg, 67000, true, false));
        current.commit(67000, 7, (14000, 8000));
        q.round = 8;
        assert!(!current.allow(&q, &cfg, 95000, true, false));
        q.round = 11;
        assert!(!current.allow(&q, &cfg, 60999, true, false));
        assert!(current.allow(&q, &cfg, 61000, true, false));
        q.turn = Some("turn-b".into());
        assert!(current.allow(&q, &cfg, 50000, true, false));
        assert!(current.charges.is_empty());
        assert!(!current.allow(&q, &cfg, cfg.bigGate, false, false));
    }
}
