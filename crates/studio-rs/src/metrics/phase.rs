//! 阶段压缩只按已经去重、筛选后的运行时回执统计。不从相邻日志自行拼接基线，
//! 不把沿用旧预览反复计为新增缩短，也不从输入下降反推真实账单。
use super::{Row, V, fixed, json, string};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Report {
    all: Scope,
    main: Scope,
    agent: Scope,
}

#[derive(Default)]
struct Scope {
    absent: u64,
    invalid: u64,
    observed: u64,
    none: u64,
    stored: u64,
    skipped: u64,
    failed: u64,
    projected: u64,
    pieces: u64,
    saved: u64,
    rewrite: u64,
    carrying: u64,
    carried: u64,
    reasons: BTreeMap<(&'static str, &'static str), u64>,
    pairs: Pairs,
    reached: u64,
    steps: u64,
    pending: u64,
    unknown: u64,
}

#[derive(Default)]
struct Pairs {
    count: u64,
    unreported: u64,
    boundary: u64,
    missing: u64,
    before: u64,
    before_cached: u64,
    input: u64,
    cached: u64,
    output: u64,
}

#[derive(Clone, Copy)]
enum Pair {
    Valid(u64, u64),
    Unreported,
    Boundary,
    Missing,
}

#[derive(Clone, Copy)]
enum Action {
    None,
    Stored(&'static str),
    Skipped(&'static str),
    Failed(&'static str),
    Projected,
}

// 不将原始原因、路径、工具参数或未知字符串直接放入报表。必须同时核对动作和原因。
fn action(p: &V) -> Option<Action> {
    use Action::{Failed, Skipped, Stored};
    Some(match (string(&p["state"]), string(&p["reason"])) {
        ("none", "none") => Action::None,
        ("saved", "short") => Stored("临近收尾"),
        ("saved", "small") => Stored("上下文较短"),
        ("saved", "duplicate") => Stored("重复笔记"),
        ("saved", "updated") => Stored("更正已有笔记"),
        ("saved", "recorded") => Stored("仅记录阶段"),
        ("skipped", "protected") => Skipped("保留近期内容或关键证据"),
        ("skipped", "cost") => Skipped("预计节省不足以抵消重建成本"),
        ("skipped", "cooldown") => Skipped("距上次整理过近"),
        ("skipped", "expired") => Skipped("阶段记录失效或原文已变"),
        ("skipped", "capacity") => Skipped("归档空间不足"),
        ("skipped", "backoff") => Skipped("连续无收益，暂缓重试"),
        ("skipped", "cache") => Skipped("保护缓存前缀"),
        ("failed", "rejected") => Failed("阶段请求未通过校验"),
        ("failed", "unavailable") => Failed("归档暂不可用"),
        ("failed", "incomplete") => Failed("响应未完成"),
        ("projected", "applied") => Action::Projected,
        _ => return None,
    })
}

#[derive(Clone, Copy)]
enum Payback {
    Reached(u64),
    Pending,
    Unknown,
}

#[derive(Clone, Copy)]
struct Event {
    action: Action,
    count: u64,
    saved: u64,
    rewrite: u64,
    carried: u64,
    pair: Pair,
    payback: Payback,
}

fn event(x: &Row, c: &V, status: &str) -> Option<Event> {
    let budget = &c["budget"];
    let p = &budget["phase"];
    if c["schema"] != 1 || budget["v"] != 1 || p["v"] != 1
        || !matches!(string(&p["mode"]), "base" | "guarded" | "strict")
        || p["tier"].as_u64()? > 4
        || p["horizon"].as_u64()? > 16
        || p["backoff"].as_u64()? > 8
    {
        return None;
    }
    let action = action(p)?;
    let count = p["count"].as_u64().filter(|n| *n <= 6000)?;
    let tokens = |k: &str| p[k].as_u64().filter(|n| *n <= 1_000_000_000);
    let (saved, rewrite, carried) = (tokens("saved")?, tokens("rewrite")?, tokens("carried")?);
    if matches!(action, Action::Projected) {
        if count == 0 || saved == 0 {
            return None;
        }
    } else if count != 0 || saved != 0 || rewrite != 0 {
        return None;
    }

    // 只有引擎确认的同作用域配对可比较。显式的缓存零值有效，旧版默认零不可代替实测。
    let pair = match string(&p["observation"]) {
        "unreported" => Pair::Unreported,
        "boundary" => Pair::Boundary,
        "missing" => Pair::Missing,
        "paired" if x.cache_reported == Some(false) => Pair::Unreported,
        "paired" => match (tokens("beforeInput"), tokens("beforeCached")) {
            (Some(input), Some(cached))
                if input > 0 && cached <= input && x.cache_reported == Some(true)
                    && (1..=1_000_000_000).contains(&x.input) && x.cached <= x.input
                    && x.write <= x.input && x.output <= 1_000_000_000 && !x.incomplete
                    && !matches!(status, "failed" | "interrupted" | "unknown") =>
            {
                Pair::Valid(input, cached)
            }
            _ => Pair::Missing,
        },
        _ => return None,
    };
    let tracked = carried > 0 && matches!(pair, Pair::Valid(..));
    let payback = match string(&p["payback"]) {
        "reached" if tracked && !matches!(action, Action::Projected) => match p["paybackStep"].as_u64() {
            Some(step @ 2..=32) => Payback::Reached(step),
            _ => Payback::Unknown,
        },
        "pending" if tracked => Payback::Pending,
        "unknown" | "pending" | "reached" => Payback::Unknown,
        _ => return None,
    };
    Some(Event { action, count, saved, rewrite, carried, pair, payback })
}

impl Pairs {
    fn add(&mut self, pair: Pair, x: &Row) {
        match pair {
            Pair::Valid(input, cached) => {
                self.count += 1;
                self.before += input;
                self.before_cached += cached;
                self.input += x.input;
                self.cached += x.cached;
                self.output += x.output;
            }
            Pair::Unreported => self.unreported += 1,
            Pair::Boundary => self.boundary += 1,
            Pair::Missing => self.missing += 1,
        }
    }

    fn result(&self) -> V {
        let actual = |n| (self.count > 0).then_some(n);
        json!({
            "样本":self.count, "未提供缓存":self.unreported, "跨界":self.boundary, "缺样":self.missing,
            "前次输入":actual(self.before), "本次输入":actual(self.input),
            "前次缓存读取":actual(self.before_cached), "本次缓存读取":actual(self.cached),
            "前次未命中":actual(self.before-self.before_cached), "本次未命中":actual(self.input-self.cached),
            "本次输出":actual(self.output)
        })
    }
}

impl Scope {
    fn push(&mut self, x: &Row, e: Event) {
        self.observed += 1;
        let reason = match e.action {
            Action::None => {
                self.none += 1;
                None
            }
            Action::Stored(why) => {
                self.stored += 1;
                Some(("仅存笔记", why))
            }
            Action::Skipped(why) => {
                self.skipped += 1;
                Some(("跳过", why))
            }
            Action::Failed(why) => {
                self.failed += 1;
                Some(("失败", why))
            }
            Action::Projected => {
                self.projected += 1;
                self.pieces += e.count;
                self.saved += e.saved;
                self.rewrite += e.rewrite;
                self.pairs.add(e.pair, x);
                None
            }
        };
        if let Some(key) = reason {
            *self.reasons.entry(key).or_default() += 1;
        }
        if e.carried > 0 {
            self.carrying += 1;
            self.carried += e.carried;
        }
        // 回本可在后续普通帧出现。只计引擎标出的首次覆盖成本，不跨筛选边界推算比例。
        match e.payback {
            Payback::Reached(steps) => {
                self.reached += 1;
                self.steps += steps;
            }
            Payback::Pending => self.pending += 1,
            Payback::Unknown if e.carried > 0 || matches!(e.action, Action::Projected) => {
                self.unknown += 1;
            }
            Payback::Unknown => {}
        }
    }

    fn result(&self) -> V {
        let mut reasons = self.reasons.iter().collect::<Vec<_>>();
        reasons.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        let rows = reasons.into_iter().map(|((kind, name), n)| {
            json!({"结果":kind,"原因":name,"次数":n})
        }).collect::<Vec<_>>();
        let known = |n| (self.observed > 0).then_some(n);
        let estimate = |n| (self.projected > 0).then_some(n);
        let avg = |n: u64, d: u64| (d > 0).then(|| fixed(n as f64 / d as f64, 1));
        json!({
            "已观察":self.observed, "未提供":self.absent, "记录异常":self.invalid,
            "未发生":known(self.none), "仅存笔记":known(self.stored), "跳过":known(self.skipped),
            "失败":known(self.failed), "已缩短":known(self.projected), "缩短件数":known(self.pieces),
            "估算少带Token":estimate(self.saved), "估算重建Token":estimate(self.rewrite),
            "携带预览请求":known(self.carrying), "平均少带Token":avg(self.carried,self.carrying),
            "原因":rows,"配对":self.pairs.result(),
            "估算回本":{"首次回本":(self.reached+self.pending>0).then_some(self.reached),
                "平均跟踪请求":avg(self.steps,self.reached),
                "跟踪中响应":known(self.pending),"缺样响应":known(self.unknown)}
        })
    }
}

impl Report {
    pub(super) fn push(&mut self, x: &Row, c: &V, status: &str) {
        if x.kind != "sample" || !x.native() {
            return;
        }
        let scope = match x.role.as_str() {
            "main" => &mut self.main,
            "agent" => &mut self.agent,
            _ => return,
        };
        if c["budget"].get("phase").is_none() {
            self.all.absent += 1;
            scope.absent += 1;
        } else if let Some(e) = event(x, c, status) {
            self.all.push(x, e);
            scope.push(x, e);
        } else {
            self.all.invalid += 1;
            scope.invalid += 1;
        }
    }

    pub(super) fn result(&self) -> V {
        json!({"合计":self.all.result(), "主会话":self.main.result(), "子代理":self.agent.result()})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasons_belong_to_one_action_and_never_pass_through() {
        for (state, reasons) in [
            ("none", "none"),
            ("projected", "applied"),
            ("saved", "short small duplicate updated recorded"),
            ("skipped", "protected cost cooldown expired capacity backoff cache"),
            ("failed", "rejected unavailable incomplete"),
        ] {
            for reason in reasons.split_whitespace() {
                for kind in ["none", "projected", "saved", "skipped", "failed"] {
                    let data = json!({"state":kind,"reason":reason});
                    assert_eq!(action(&data).is_some(), kind == state);
                }
            }
            assert!(action(&json!({"state":state,"reason":"未识别的工具原文"})).is_none());
        }
    }

    #[test]
    fn only_confirmed_followups_can_report_payback() {
        let row = Row {
            kind: "sample".into(), role: "main".into(), client: "official".into(),
            input: 12000, cached: 0, cache_reported: Some(true), ..Row::default()
        };
        let mut report = Report::default();
        for step in [0, 1, 2, 32, 33] {
            let c = json!({"schema":1,"budget":{"v":1,"phase":{
                "v":1,"state":"none","reason":"none","mode":"guarded","backoff":0,
                "tier":2,"horizon":7,"count":0,"saved":0,"rewrite":0,"carried":5000,
                "observation":"paired","beforeInput":12000,"beforeCached":500,
                "payback":"reached","paybackStep":step
            }}});
            report.push(&row, &c, "completed");
        }
        let result = report.result();
        let all = &result["合计"];
        assert_eq!(all["估算回本"]["首次回本"], 2);
        assert_eq!(all["估算回本"]["平均跟踪请求"], 17.0);
        assert_eq!(all["估算回本"]["缺样响应"], 3);
        assert_eq!(all["已缩短"], 0);
        assert!(all["估算少带Token"].is_null());
        assert!(result["子代理"]["已缩短"].is_null());
    }
}
