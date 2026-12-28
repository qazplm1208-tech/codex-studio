//! 一条会话只保留一个短期账本；不读跨会话统计，也不把未上报的缓存量解释为零。
//! 退避只作用于可选的阶段整理和重复提议。真实反馈只能加严，不能绕开已有门槛。
use super::{Phase, cost};
use crate::{
    budget::Plan,
    config::Settings,
    model::{Doc, Request},
    util::{Result, hash, now, tokens},
    vault::State,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mode {
    #[default]
    Base,
    Guarded,
    Strict,
}

#[derive(Default, Clone, Copy)]
pub(super) struct Advice {
    pub(super) backoff: u32,
    pub(super) hot: bool,
    pub(super) mode: Mode,
    pub(super) read_reserve: usize,
}

impl Advice {
    pub(super) fn margin(self) -> f64 {
        match self.mode {
            Mode::Base => 1.0,
            Mode::Guarded => 1.15,
            Mode::Strict => 1.5,
        }
    }
    fn name(self) -> &'static str {
        match self.mode {
            Mode::Base => "base",
            Mode::Guarded => "guarded",
            Mode::Strict => "strict",
        }
    }
}

#[derive(Deserialize)]
struct Feedback {
    v: u8,
    paired: bool,
    sequence: u32,
    input: u64,
    cached: u64,
    write: u64,
    output: u64,
    projected: bool,
    rewrite: u64,
    recovered: bool,
}

impl Feedback {
    fn read(q: &Request, cfg: &Settings, plan: &Plan) -> Option<Self> {
        if !cfg.studioRevisions.B14
            || !cfg.studioRevisions.B20
            || !cfg.usageStats
            || !cfg.cacheDiagnostics
            || !cfg.routeMonitor
            || plan.boundary == 0
            || plan.previous.is_none()
        {
            return None;
        }
        let f = Self::deserialize(&q.budget["feedback"]).ok()?;
        (f.v == 1
            && f.paired
            && f.sequence > 0
            && f.input > 0
            && f.input <= 1_000_000_000
            && f.cached <= f.input
            && f.write <= f.input
            && f.output <= 1_000_000_000
            && f.rewrite <= 1_000_000_000
            && plan.previous == Some(f.input as usize)
            && !(f.recovered && f.projected)
            && q.budget["anchor"]["input"] == f.input)
            .then_some(f)
    }
}

#[derive(Default)]
struct Observations {
    sequence: u32,
    samples: u8,
    hot: u8,
    penalty: u8,
    follow: Option<(u32, u32)>,
}

impl Observations {
    fn update(&mut self, signal: Option<Feedback>, state: &State) {
        let Some(f) = signal else {
            *self = Self::default();
            return;
        };
        if self.sequence == f.sequence {
            return;
        }
        if self.sequence.checked_add(1) != Some(f.sequence) {
            *self = Self::default();
        }
        self.sequence = f.sequence;
        self.samples = self.samples.saturating_add(1);
        self.hot = if f.cached * 100 >= f.input * 92 {
            self.hot.saturating_add(1)
        } else {
            0
        };
        // 仅首次确实跨过估算回收线、且全程连续的反馈可以证明原预测偏短。
        // 尚在观察、单帧未命中偏高、层已撤销或缺失读数都不推断亏损。
        self.penalty = self.penalty.saturating_sub(1);
        let active = state.last["phase"]["carried"]
            .as_u64()
            .is_some_and(|n| n > 0);
        if !active {
            self.follow = None;
        } else if f.projected {
            self.follow = state.last["checkpoint"]["horizon"]
                .as_u64()
                .filter(|n| (1..=16).contains(n))
                .map(|n| (f.sequence, n as u32));
        } else if f.recovered {
            if let Some((start, horizon)) = self.follow.take() {
                let steps = f.sequence.saturating_sub(start);
                if (2..=32).contains(&steps) {
                    self.penalty = steps.saturating_sub(horizon).min(8) as u8;
                }
            }
        } else if self
            .follow
            .is_some_and(|(start, _)| f.sequence.saturating_sub(start) >= 32)
        {
            self.follow = None;
        }
    }
}

#[derive(Default)]
pub(crate) struct Ledger {
    scope: String,
    material: String,
    level: usize,
    total: usize,
    last_at: u64,
    step: u32,
    remaining: usize,
    strikes: u8,
    until: u32,
    pub(super) started: u64,
    measurements: Observations,
}

impl Ledger {
    fn clear_wait(&mut self) {
        self.strikes = 0;
        self.until = 0;
        self.started = 0;
    }
    fn defer(&mut self, step: u32) {
        if step < self.until {
            return;
        }
        self.strikes = (self.strikes + 1).min(3);
        self.until = step.saturating_add(1 << self.strikes);
        self.started = now();
    }

    pub(super) fn begin(
        &mut self,
        q: &Request,
        cfg: &Settings,
        docs: &[Doc],
        state: &State,
        plan: &Plan,
        remaining: Option<usize>,
    ) -> Result<Advice> {
        let at = now();
        let scope = hash(serde_json::to_vec(&(
            &q.turn,
            q.group,
            q.agent,
            &q.model,
            &q.provider,
            &q.host,
            q.window,
            &q.budget["anchor"]["resumeScope"],
            &cfg.studioRevisions,
        ))?);
        let total = plan.estimate;
        let level = cost::tier(q, total);
        if scope != self.scope || q.round < self.step || at.saturating_sub(self.last_at) > 900_000 {
            *self = Self {
                scope,
                ..Self::default()
            };
        }
        self.measurements.update(
            Feedback::read(q, cfg, plan).filter(|f| {
                let applied = state.last["checkpoint"]["count"]
                    .as_u64()
                    .is_some_and(|n| n > 0);
                f.projected == applied
                    && (!applied || state.last["checkpoint"]["rewrite"] == f.rewrite)
            }),
            state,
        );
        // 高压、人工整理、换轮都不等待。这里没有修改原生自动压缩或当前工具请求。
        let hard = state.force
            || q.window
                .is_none_or(|w| w <= 0 || total as u64 * 10 >= (w as u64).saturating_mul(9));
        let allow = cfg.studioRevisions.B18 && !hard;
        let mut advice = Advice::default();
        if allow {
            // 只比较已存在的工具指纹。新的一批实质内容、压力档或剩余工作变化可提前重评。
            let mut digest = Sha256::new();
            for d in docs
                .iter()
                .filter(|d| d.w.group == q.group && d.w.read && !d.protected && d.w.bytes >= 4096)
            {
                digest.update(d.key.as_bytes());
            }
            let material = hex::encode(digest.finalize());
            let changed = material != self.material
                || level != self.level
                || total.abs_diff(self.total) >= 8192
                || remaining.is_some_and(|n| n > 0 && self.remaining > 0 && self.remaining != n);
            if changed || at.saturating_sub(self.started) > 120_000 {
                self.clear_wait();
            }
            let unconsumed = remaining.is_none()
                && state.last["stage"] == true
                && state.grant["refs"].is_array()
                && plan.boundary > 0
                && q.round > self.step;
            let invalid = matches!(
                q.budget["stageEvent"].as_str(),
                Some("rejected" | "unavailable")
            );
            if (!changed && unconsumed) || invalid {
                self.defer(q.round);
            }
            self.material = material;
            advice.backoff = self.until.saturating_sub(q.round).min(8);
            advice.hot = cfg.cacheFirst && cfg.protectPrefix && self.measurements.hot >= 2;
        } else {
            self.clear_wait();
        }
        if cfg.studioRevisions.B20 && !hard && self.measurements.samples >= 3 {
            if self.measurements.penalty > 0 {
                advice.mode = Mode::Strict;
            } else if self.measurements.hot >= 3 {
                advice.mode = Mode::Guarded;
            }
        }
        self.step = q.round;
        self.level = level;
        self.total = total;
        self.last_at = at;
        if let Some(n) = remaining {
            self.remaining = n;
        }
        Ok(advice)
    }
}

impl Phase {
    pub(crate) fn advise(
        &mut self,
        ledger: &mut Ledger,
        q: &Request,
        cfg: &Settings,
        docs: &[Doc],
        state: &State,
        plan: &Plan,
    ) -> Result<bool> {
        if !self.enabled {
            *ledger = Ledger::default();
            return Ok(false);
        }
        let hint = self
            .previous
            .as_ref()
            .and_then(|s| s.mark.as_ref())
            .map(|m| m.remaining);
        self.advice = ledger.begin(q, cfg, docs, state, plan, hint)?;
        Ok(self.advice.backoff > 0)
    }

    // 只记录由本次改写、或仍可核对的阶段覆盖层带来的增量。已有入口预览的节省单独算。
    pub(super) fn account(
        &self,
        ledger: &mut Ledger,
        q: &Request,
        cfg: &Settings,
        docs: &[Doc],
        stats: &mut Value,
        receipt: &mut Value,
    ) -> Result<()> {
        let code = self.decision["code"].as_str().unwrap_or("none");
        if code == "applied" {
            ledger.clear_wait();
        } else if cfg.studioRevisions.B18
            && q.window
                .is_some_and(|w| w > 0 && ledger.total as u64 * 10 < (w as u64).saturating_mul(9))
            && matches!(
                code,
                "protected" | "cost" | "cache" | "expired" | "capacity"
            )
        {
            ledger.defer(q.round);
        }
        if !cfg.studioRevisions.B14 || !cfg.usageStats || !cfg.cacheDiagnostics {
            return Ok(());
        }
        let new: HashSet<_> = self
            .selected
            .iter()
            .filter(|_| code == "applied")
            .map(|c| c.seq)
            .collect();
        let mut carried = receipt["checkpointSaved"].as_u64().unwrap_or(0);
        let mut chain = Vec::new();
        for d in docs {
            if new.contains(&d.seq) {
                chain.push(&d.key);
                continue;
            }
            if d.old_kind() != "checkpoint" {
                continue;
            }
            let (Some(old), Some(current)) = (&d.old, &d.current) else {
                continue;
            };
            if old.phase.is_none() {
                continue;
            }
            let baseline = if old.preview == *current {
                tokens(d.text())
            } else {
                tokens(&old.preview).min(tokens(d.text()))
            };
            carried += (baseline.saturating_sub(d.count) as f64 * d.rate).floor() as u64;
            chain.push(&d.key);
        }
        let mut data = json!({"v":1,"reason":code,"tier":self.decision["tier"].as_u64().unwrap_or(ledger.level as u64),
            "horizon":self.decision["horizon"].as_u64().unwrap_or(0),"mode":self.advice.name(),
            "carried":carried,"backoff":ledger.until.saturating_sub(q.round).min(8)});
        stats["phase"] = data.clone();
        if !chain.is_empty() {
            // 仅用于本机进程间检查同一组覆盖层是否仍在；不进入计量记录和状态表。
            data["chain"] = json!(hash(serde_json::to_vec(&chain)?));
        }
        receipt["phase"] = data;
        Ok(())
    }
}
