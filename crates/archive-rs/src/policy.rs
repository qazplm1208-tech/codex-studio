//! DSH Live Compact 1.2.1（Merkyor，MIT）和 Penro Loop 1.1.0
//! （Xiangjin Xie，Apache-2.0）在 Studio 中的原生适配。
//! c20 参考 DSH Live Compact 1.3.5 和 Penro Loop 1.2 的部分策略，并非全量换版。
//! 授权见随发行包提供的 LICENSE、LICENSE-PENRO 和 NOTICE。
//! 仅规划允许改写的工具结果，不执行第三方脚本，也不参与账户计费。
use crate::{
    config::Settings,
    model::{Doc, Request},
    util::{hash, tokens},
};
use regex::Regex;
use std::collections::VecDeque;
use std::net::IpAddr;
use std::sync::LazyLock;

static SNAPSHOT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"-(?:20\d{2}-?\d{2}-?\d{2}|(?:preview|exp)-\d\d-\d\d|\d{4})$")
        .expect("型号规则无效")
});

#[derive(Clone, Copy)]
pub(crate) struct Weight {
    pub(crate) input: f64,
    pub(crate) output: f64,
    threshold: Option<f64>,
    caution: f64,
}

impl Weight {
    // 只取参考表内部比值，不能用来推算账单。
    fn model(name: &str) -> Self {
        let lower = name.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
        let id = SNAPSHOT.replace(&lower, "");
        let (input, cached, output, threshold) = match id.as_ref() {
            "gpt-5.4" => (2.5, 0.25, 15.0, Some(272000.0)),
            "gpt-5.4-mini" => (0.75, 0.075, 4.5, None),
            "gpt-4.1-mini" => (0.4, 0.1, 1.6, None),
            "gpt-4o" => (2.5, 1.25, 10.0, None),
            "glm-5.3" => (1.4, 0.26, 4.4, None),
            "glm-5.3-flash" => (0.15, 0.03, 0.5, None),
            "qwen3.8-flash" => (0.15, 0.016, 0.47, None),
            "hy3" => (0.14, 0.035, 0.58, None),
            x if x.starts_with("hy4") || x.starts_with("tencent-hy4") => {
                (0.834, 0.042, 2.501, None)
            }
            x if x == "step-3.7-flash" || x.starts_with("step-5") => (0.2, 0.04, 1.15, None),
            "gemini-2.5-flash-lite" => (0.1, 0.01, 0.4, None),
            "gemini-2.5-flash" => (0.3, 0.03, 2.5, None),
            "gemini-2.5-pro" => (1.25, 0.125, 10.0, Some(200000.0)),
            "deepseek-flash" | "deepseek-v4-flash" | "deepseek-v4.1-flash" => {
                (0.15, 0.003, 0.6, None)
            }
            "deepseek-v4-pro" => (0.66, 0.022, 1.98, None),
            _ => (10.0, 1.0, 50.0, None),
        };
        let light = id
            .split('-')
            .any(|part| matches!(part, "mini" | "flash" | "lite" | "nano" | "haiku" | "small"))
            || id.starts_with("step-5");
        Self {
            input: input / cached,
            output: output / cached,
            threshold,
            caution: if light { 2.0 } else { 1.0 },
        }
    }
    // 仅供 B11/B12 比较收支。旧入口、旧阶段提示和两项均关闭时均保留既有策略。
    pub(crate) fn checkpoint(name: &str) -> Self {
        let mut card = Self::model(name);
        let lower = name.to_ascii_lowercase();
        match SNAPSHOT.replace(&lower, "").as_ref() {
            // Standard 参考表仅取相对权重；不推断账户、服务层级或实际扣费。
            "gpt-6.3-astra" | "gpt-6.2-astra" | "gpt-6.2-sol" | "gpt-6.1-sol" | "gpt-6.1-terra" => {
                card.input = 20.0;
                card.output = 100.0;
            }
            _ => {}
        }
        card
    }
    fn rework(&self, latest: f64, reload: f64) -> f64 {
        (latest + self.output * 350.0 + (self.input - 1.0) * 400.0 + self.input * reload)
            .round()
            .max(1.0)
    }
}

pub fn local(q: &Request) -> bool {
    let Some(host) = q.host.as_deref().filter(|h| !h.is_empty()) else {
        return !matches!(q.provider.as_deref(), None | Some("" | "openai"));
    };
    let host = host.to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".local") {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || (ip.octets()[0] == 100 && (64..=127).contains(&ip.octets()[1]))
        }
        Ok(IpAddr::V6(ip)) => {
            ip.is_loopback()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ip
                    .to_ipv4_mapped()
                    .is_some_and(|v| v.is_loopback() || v.is_private())
        }
        _ => false,
    }
}

pub struct Policy {
    model: String,
    card: Weight,
    alpha: f64,
    beta: f64,
    reads: usize,
    recall: Option<f64>,
    changes: VecDeque<usize>,
    previous: Option<usize>,
    stamp: String,
    rent: f64,
    rent_active: f64,
    group: Option<u32>,
    urgent: Option<f64>,
    cliff: Option<f64>,
    active: bool,
    notify: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            model: String::new(),
            card: Weight::model(""),
            alpha: 1.0,
            beta: 9.0,
            reads: 0,
            recall: None,
            changes: VecDeque::from([480, 915, 1584, 2024]),
            previous: None,
            stamp: String::new(),
            rent: 0.0,
            rent_active: 0.0,
            group: None,
            urgent: None,
            cliff: None,
            active: false,
            notify: false,
        }
    }
}

impl Policy {
    fn offload_prior(&self) -> f64 {
        if let Some(weight) = self.recall {
            // 有效回读已经按本轮来源去重衰减；不能再与累计操作数相加。
            return ((1.0 + weight) / (10.0 + weight)).clamp(0.1, 0.85);
        }
        let count = self.alpha + self.beta;
        (self.alpha / count).clamp(1.0 / (count.min(20.0) + 2.0), 0.85)
    }

    pub fn accepts(&self, doc: &Doc, cfg: &Settings, total: usize, text: &str) -> bool {
        if !cfg.ingress()
            || !doc.fresh
            || matches!(
                doc.w.name.as_str(),
                "todo_write" | "subagent_run" | "job_kill" | "job_list" | "str_replace_editor"
            )
        {
            return false;
        }
        let count = tokens(doc.raw());
        let large =
            doc.raw().len() > 200000 && doc.raw().encode_utf16().take(200001).count() > 200000;
        let read = doc.w.read
            || matches!(
                doc.w.name.as_str(),
                "read" | "read_file" | "view" | "fs_read"
            );
        let carry = self.card.input + 10.0;
        let probability = self.offload_prior();
        let base = if read {
            12000
        } else {
            (650.0 + probability * self.card.rework(total as f64, 1000.0) / carry)
                .round()
                .clamp(1300.0, 12000.0) as usize
        };
        if !large && count <= base.max(cfg.ingressMinTokens) {
            return false;
        }
        if read || large {
            return true;
        }
        let cost = tokens(text);
        let net = count.saturating_sub(cost) as f64 * carry;
        count >= 2 * cost.saturating_add(90)
            && net > probability * self.card.rework(total as f64, count.min(12000) as f64)
    }

    pub fn retired(&mut self, total: usize, saved: usize, mid: bool) {
        let factor = total.saturating_sub(saved) as f64 / total.max(1) as f64;
        if mid {
            self.rent_active *= factor
        } else {
            self.rent *= factor
        }
    }

    // 旧式 fold 只授权已结束用户轮的相邻工具段。当前轮由独立的 checkpoint 策略复核。
    pub fn assess(
        &mut self,
        q: &Request,
        docs: &[Doc],
        total: usize,
        window: usize,
        reads: usize,
        recall: Option<f64>,
    ) -> bool {
        if self.model != q.model {
            *self = Self {
                model: q.model.clone(),
                card: Weight::model(&q.model),
                reads,
                ..Self::default()
            };
        }
        if self.group.is_some_and(|g| g != q.group) {
            self.active = false;
            self.rent_active = 0.0;
            self.cliff = None;
        }
        self.group = Some(q.group);
        self.recall = recall.filter(|x| x.is_finite()).map(|x| x.clamp(0.0, 12.0));
        for _ in 0..reads.saturating_sub(self.reads).min(12) {
            let n = self.alpha + self.beta;
            if n + 1.0 > 20.0 {
                self.alpha *= 19.0 / n;
                self.beta *= 19.0 / n
            }
            self.alpha += 1.0;
        }
        self.reads = reads;
        let mut id = q.turn.clone().unwrap_or_default();
        for r in docs {
            id.push_str(&r.key)
        }
        let stamp = hash(id);
        if self.stamp == stamp {
            return self.notify;
        }
        self.stamp = stamp;
        if let Some(old) = self.previous
            && total > old
        {
            if self.changes.len() >= 20 {
                self.changes.pop_front();
            }
            self.changes.push_back((total - old).min(12000));
        }
        self.previous = Some(total);
        let mut samples = self.changes.iter().copied().collect::<Vec<_>>();
        samples.sort_unstable();
        let p90 = samples[samples.len() * 9 / 10] as f64;
        let maximum = *samples.last().unwrap_or(&0) as f64;
        let mean = samples.iter().sum::<usize>() as f64 / samples.len() as f64;
        let usable = window
            .saturating_sub(16384.min(window * 15 / 100))
            .max(window / 2) as f64;
        let upper = (usable * 0.35).round().min(24000.0);
        let brake = ((2.0 * p90).max(maximum) + 400.0).clamp(upper.min(12000.0), upper);
        let active: Vec<_> = docs
            .iter()
            .filter(|r| r.w.group == q.group && r.old_kind() != "fold")
            .collect();
        let done = docs
            .iter()
            .filter(|r| r.w.group < q.group && r.old_kind() != "fold")
            .map(|r| r.count)
            .sum::<usize>() as f64;
        let work = active.iter().map(|r| r.count).sum::<usize>() as f64;
        let mut total_work = 0.0;
        let mut q_sum = 0.0;
        let mut reload = 0.0;
        let mut best = 0.0;
        let mut previous_work = 0.0;
        let mut expected = 0.0;
        let latest = total as f64;
        for (i, r) in active
            .iter()
            .enumerate()
            .take(active.len().saturating_sub(1))
        {
            let weight = (-((active.len() - 1 - i) as f64) / 10.0).exp();
            total_work += r.count as f64;
            q_sum += weight;
            reload += weight * r.count.min(12000) as f64;
            let rework = q_sum.min(1.0) * self.card.rework((latest - total_work).max(0.0), 0.0)
                + (self.card.input + 10.0) * reload;
            let value = 10.0 * total_work * 0.92 - rework;
            if value > best {
                best = value;
                previous_work = total_work;
                expected = rework;
            }
        }
        let net = |n: f64| n - (n * 0.08).round().min(4500.0);
        self.rent += net(done);
        self.rent_active += net(previous_work);
        let fixed = |suffix: f64| {
            self.card.caution
                * (latest + self.card.output * 1000.0 + (self.card.input - 1.0) * (suffix + 600.0))
                    .round()
        };
        let old_cost = fixed(work);
        let active_cost = fixed(work - previous_work) + self.card.caution * expected.round();
        let economic = net(done) > 0.0 && self.rent >= old_cost && net(done) * 30.0 >= old_cost;
        let active_due = previous_work > 0.0
            && net(done + previous_work) * 30.0 >= active_cost
            && self.rent_active
                >= if self.active {
                    active_cost
                } else {
                    2.0 * active_cost
                };
        let room = usable - latest;
        let urgent = room <= brake
            && self
                .urgent
                .is_none_or(|prev| room <= prev - p90.max(400.0) || room <= maximum + 400.0);
        let near = self.card.threshold.is_some_and(|cliff| {
            let margin = cliff - latest;
            let relief = net(done).min(margin + net(done)).max(0.0);
            cliff < usable
                && margin <= brake
                && self.cliff.is_none_or(|p| margin <= p - p90.max(400.0))
                && relief / mean.max(1.0) * latest >= old_cost
        });
        self.notify = done > 0.0 && (urgent || near || economic || active_due);
        if self.notify {
            self.rent = 0.0;
            if urgent {
                self.urgent = Some(room)
            }
            if near {
                self.cliff = self.card.threshold.map(|c| c - latest)
            }
            if active_due {
                self.active = true;
                self.rent_active = 0.0
            }
        }
        self.notify
    }
}

// B15 只在低压力且近期多次核验不同原件时，保留收益边缘的首次读取。
// 单次命中、同源翻页、空读及关闭反馈时不动旧门槛；大段和原生截断原件仍走既有路径。
pub fn keep_recent_read(
    doc: &Doc,
    preview: &str,
    weight: Option<f64>,
    total: usize,
    window: usize,
) -> bool {
    if !doc.w.read
        || !doc.fresh
        || doc.hidden.is_some()
        || doc.count > 8192
        || total.saturating_mul(2) >= window
        || !weight.is_some_and(|v| v.is_finite() && v >= 4.0)
    {
        return false;
    }
    doc.count.saturating_sub(tokens(preview)) <= 4096
}

// 从最新可选的同组连续段向前扩展。超过单段上限时优先只保留可回读的短预览。
pub fn cut_span<'a>(rows: &'a [&'a Doc], cfg: &Settings) -> &'a [&'a Doc] {
    let mut end = rows.len();
    while end > 0 {
        let mut first = end - 1;
        let last = rows[first];
        while first > 0
            && rows[first - 1].w.group == last.w.group
            && rows[first - 1].seq + 1 == rows[first].seq
        {
            first -= 1
        }
        if last.count > cfg.chunkMax {
            return &rows[end - 1..end];
        }
        let mut start = end;
        let mut total = 0;
        while start > first && total + rows[start - 1].count <= cfg.chunkMax {
            start -= 1;
            total += rows[start].count;
        }
        if total >= cfg.chunkMin {
            return &rows[start..end];
        }
        if let Some(oversized) = rows[first..end]
            .iter()
            .rposition(|d| d.count > cfg.chunkMax)
        {
            return &rows[first + oversized..first + oversized + 1];
        }
        end = first;
    }
    &[]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recall_score_can_decay_without_invalidating_the_legacy_counter() {
        let mut p = Policy::default();
        let q = Request {
            model: "gpt-6.3-astra".into(),
            ..Default::default()
        };
        p.assess(&q, &[], 100_000, 272_000, 0, None);
        let original = p.offload_prior();
        p.assess(&q, &[], 100_000, 272_000, 40, Some(3.0));
        assert_eq!(p.offload_prior(), 4.0 / 13.0);
        p.assess(&q, &[], 100_000, 272_000, 41, Some(0.0));
        assert_eq!(p.offload_prior(), original);
        p.assess(&q, &[], 100_000, 272_000, 42, None);
        assert!(p.offload_prior() > original);
        assert_eq!(p.reads, 42);
    }

    #[test]
    fn checkpoint_rates_do_not_change_legacy_decisions() {
        for model in [
            "gpt-6.3-astra",
            "gpt-6.2-astra",
            "gpt-6.2-sol",
            "gpt-6.1-sol",
            "gpt-6.1-terra",
            "gpt-6.3-astra-2026-12-21",
        ] {
            let old = Weight::model(model);
            let new = Weight::checkpoint(model);
            assert_eq!((old.input, old.output), (10.0, 50.0));
            assert_eq!((new.input, new.output), (20.0, 100.0));
        }
        for model in [
            "gpt-6-astra",
            "gpt-6-sol",
            "gpt-6-luna",
            "gpt-6.3-astra-x",
            "gpt-6.3-sol",
            "private/gpt-6.3-astra",
            "unknown",
            "gpt-4o",
        ] {
            let old = Weight::model(model);
            let new = Weight::checkpoint(model);
            assert_eq!((old.input, old.output), (new.input, new.output));
        }
    }
}
