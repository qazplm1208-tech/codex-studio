//! 回读的真实操作数负责让阶段快照失效，不能用“有效反馈次数”代替。
//! 经济性信号参考 DSH Live Compact 1.3.5 / Penro 的按来源去重、静默轮 0.9 衰减。
//! 只有已验证的原文片段算反馈；目录、无匹配和同轮翻页只计操作次数。
use super::Vault;
use crate::model::Request;
use crate::util::{Error, Result};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const MAX_SOURCES: usize = 256;
const MAX_PRIOR: usize = 24;
const MAX_EFFECT: f64 = 12.0;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Signal {
    current: String,
    history: Vec<String>,
    seen: Vec<String>,
    projected: bool,
    weight: f64,
    unique: u64,
    empty: u64,
    repeated: u64,
    batches: u64,
    stale: u64,
    silent: u64,
}

impl Signal {
    fn group(&mut self, key: Option<String>, project: bool) -> bool {
        let Some(key) = key else {
            // 老客户端没有传入轮次时，沿用最近一次投影；绝不凭页号或请求次数新建一轮。
            self.projected |= project;
            return true;
        };
        if self.current == key {
            self.projected |= project;
            return true;
        }
        if self.history.contains(&key) {
            return false;
        }
        if self.current.is_empty() {
            // 首次拿到真实轮次，未知来源已读的部分仍视作本轮反馈。
            self.current = key;
            self.projected |= project;
            return true;
        }
        // 没有新的策略评估就没有工作样本。只对确实工作过且未命中的静默轮做一次衰减。
        if self.projected && self.seen.is_empty() && self.weight > 0.0 {
            self.weight *= 0.9;
            if self.weight < 0.0001 {
                self.weight = 0.0
            }
            self.silent = self.silent.saturating_add(1);
        }
        if self.history.len() >= MAX_PRIOR {
            self.history.remove(0);
        }
        self.history.push(std::mem::replace(&mut self.current, key));
        self.seen.clear();
        self.projected = project;
        true
    }
    fn add(&mut self, sources: &[String], batch: bool) {
        if batch {
            self.batches = self.batches.saturating_add(1)
        }
        if sources.is_empty() {
            self.empty = self.empty.saturating_add(1);
            return;
        }
        for source in sources {
            // 达到上限不淘汰旧项；否则高频回查第一页会被误算为新来源。
            if self.seen.len() >= MAX_SOURCES || self.seen.contains(source) {
                self.repeated = self.repeated.saturating_add(1);
                continue;
            }
            self.seen.push(source.clone());
            self.weight = (self.weight + 1.0).min(MAX_EFFECT);
            self.unique = self.unique.saturating_add(1);
        }
    }
}

impl Vault {
    fn feedback_anchor(&self, thread: &str, turn: Option<&str>, group: u32) -> Option<String> {
        let scope = match turn.filter(|s| !s.is_empty() && s.len() <= 512) {
            Some(t) => format!("{thread}/turn/{t}"),
            None if group > 0 => format!("{thread}/group/{group}"),
            None => return None,
        };
        Some(self.key.object_id(scope.as_bytes())[..32].to_owned())
    }

    fn feedback(&self, thread: &str) -> Result<Signal> {
        let bytes:Option<Vec<u8>>=self.db.prepare_cached("SELECT CASE WHEN length(body)<=65536 THEN body ELSE X'' END FROM recall_feedback_v1 WHERE thread=?")?
            .query_row([thread],|r|r.get(0)).optional()?;
        let Some(bytes) = bytes else {
            return Ok(Signal::default());
        };
        let result: Signal = self.key.unpack(&bytes, &format!("{thread}/recall-v1"))?;
        if result.seen.len() > MAX_SOURCES
            || result.history.len() > MAX_PRIOR
            || !(0.0..=MAX_EFFECT).contains(&result.weight)
        {
            return Err(Error("回读反馈暂不可用"));
        }
        Ok(result)
    }

    fn save_feedback(&self, thread: &str, state: &Signal) -> Result<()> {
        let bytes = self.key.pack(state, &format!("{thread}/recall-v1"))?;
        self.db
            .prepare_cached(
                "INSERT INTO recall_feedback_v1(thread,body) VALUES(?,?)
               ON CONFLICT(thread) DO UPDATE SET body=excluded.body",
            )?
            .execute(params![thread, bytes])?;
        Ok(())
    }

    pub fn recall_signal(&self, thread: &str, q: &Request, on: bool) -> Option<f64> {
        if !on {
            return None;
        }
        // 调用方已开启本轮的写事务；投影失败时锚点随事务一并回滚。
        // 反馈不可校验时交给上层使用已有 reads；不能用零代表没有再读原文。
        let mut state = self.feedback(thread).ok()?;
        let key = self.feedback_anchor(thread, q.turn.as_deref(), q.group);
        if state.projected && key.as_ref().is_none_or(|k| *k == state.current) {
            return Some(state.weight);
        }
        if state.group(key, true) {
            self.save_feedback(thread, &state).ok()?;
        }
        Some(state.weight)
    }

    pub fn mark_feedback(
        &self,
        thread: &str,
        turn: Option<&str>,
        sources: &[String],
        batch: bool,
    ) -> Result<()> {
        let tx = self.transaction()?;
        self.ensure(thread)?;
        tx.execute("UPDATE state SET reads=reads+1 WHERE thread=?", [thread])?;
        // 分页与空读仍令旧快照失效。可选反馈记录损坏不应阻断已核验的原文回读。
        if let Ok(mut signal) = self.feedback(thread) {
            let anchor = self.feedback_anchor(thread, turn, 0);
            if signal.group(anchor, false) {
                signal.add(sources, batch);
            } else {
                signal.stale = signal.stale.saturating_add(1)
            }
            let _ = self.save_feedback(thread, &signal);
        }
        tx.commit()
    }

    pub(super) fn recall_status(&self, thread: &str, enabled: bool) -> Value {
        if !enabled || thread.is_empty() {
            return Value::Null;
        }
        match self.feedback(thread) {
            Err(_) => Value::Null,
            Ok(v) => {
                json!({"unique":v.unique,"weight":v.weight,"thisTurn":v.seen.len(),"empty":v.empty,
                 "repeated":v.repeated,"batches":v.batches,"stale":v.stale,"silentTurns":v.silent})
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saturation_replay_and_unknown_round() {
        let mut state = Signal::default();
        assert!(state.group(None, false));
        for i in 0..MAX_SOURCES + 31 {
            state.add(&[format!("ref:{i}")], false);
        }
        for _ in 0..300 {
            assert!(state.group(None, false));
            state.add(&["ref:1".into()], false);
        }
        assert_eq!(state.unique, 256);
        assert_eq!(state.weight, MAX_EFFECT);
        assert_eq!(state.seen.len(), MAX_SOURCES);
        assert!(state.seen.iter().any(|s| s == "ref:1"));
        assert!(state.group(Some("project-A".into()), true));
        state.add(&["ref:1".into()], false);
        assert_eq!(state.unique, 256);
        assert_eq!(state.repeated, 332);
        assert!(state.group(Some("project-B".into()), true));
        state.add(&["ref:1".into()], false);
        assert_eq!(state.unique, 257);
        assert_eq!(state.weight, MAX_EFFECT);
        assert!(!state.group(Some("project-A".into()), true));
    }
}
