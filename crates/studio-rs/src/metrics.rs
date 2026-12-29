//! 缓存未读取的部分按相同逻辑前缀估算。数据不足时不补零、不推断保留期限。
use crate::history::{Row, local_time};
use crate::{V, flag, hex_id, json, string};
mod phase;
mod spikes;
// 与原报告的 toFixed 一致。乘法已舍入为半数时，用单次融合乘加判断真实值在哪一侧。
pub fn fixed(value: f64, digits: u32) -> f64 {
    let scale = 10f64.powi(digits as i32);
    let positive = value.abs();
    let scaled = positive * scale;
    if scaled >= 4503599627370496.0 || !scaled.is_finite() {
        return value;
    }
    let floor = scaled.floor();
    let up = if scaled - floor == 0.5 {
        positive.mul_add(scale, -(floor + 0.5)) >= 0.
    } else {
        scaled - floor > 0.5
    };
    ((floor + if up { 1. } else { 0. }) / scale).copysign(value)
}
pub fn percent(n: u64, d: u64, digits: u32) -> V {
    if d == 0 {
        return V::Null;
    }
    json!(fixed(100. * n as f64 / d as f64, digits))
}
pub fn end_state(x: &Row, r: &V) -> &'static str {
    finish(
        x.incomplete,
        string(&r["endStatus"]),
        r["completed"].as_bool(),
    )
}
pub fn finish(incomplete: bool, state: &str, completed: Option<bool>) -> &'static str {
    match state {
        "interrupted" => "interrupted",
        "failed" | "incomplete" => "failed",
        _ if incomplete => "failed",
        "unobserved" => "unknown",
        "completed" if completed == Some(false) => "unknown",
        "completed" => "completed",
        _ if completed == Some(true) => "completed",
        _ if completed == Some(false) => "unknown",
        _ => "untracked",
    }
}
pub(crate) fn comparable(c: &V) -> bool {
    matches!(string(&c["change"]), "same" | "append")
        && ![
            "modelChanged",
            "baseChanged",
            "toolsChanged",
            "windowChanged",
            "routeChanged",
            "tierChanged",
            "effortChanged",
            "first",
            "afterCompact",
        ]
        .iter()
        .any(|k| flag(&c[*k]))
        && c["matchedItems"] == c["previousItems"]
        && c["matchedItems"].as_u64().is_some_and(|v| v > 0)
}
struct Difference {
    previous: u64,
    growth: u64,
    inside: u64,
    lost: u64,
}
fn split(x: &Row, c: &V) -> Option<Difference> {
    if c["schema"] != 1 || x.incomplete || x.missing_read() || !comparable(c) {
        return None;
    }
    let previous = c["previousInput"]
        .as_u64()
        .or_else(|| c["expectedRead"].as_u64())?;
    if previous == 0 || previous > x.input {
        return None;
    }
    let lost = previous.saturating_sub(x.cached);
    Some(Difference {
        previous,
        growth: x.input - previous,
        inside: x.input - x.cached - lost,
        lost,
    })
}
fn budget(c: &V) -> Option<(u64, u64, bool, u64, u64)> {
    let b = &c["budget"];
    if b["v"] != 1 {
        return None;
    }
    let local = b["local"].as_u64()?;
    let est = b["estimate"].as_u64()?;
    if local == 0 || est == 0 || local > 1_000_000_000 || est > 1_000_000_000 {
        return None;
    }
    Some((
        local,
        est,
        flag(&b["anchored"]),
        b["added"].as_u64()?.min(1_000_000_000),
        b["idle"].as_u64()?.min(1_000_000),
    ))
}
#[derive(Default)]
struct Bin {
    n: u64,
    input: u64,
    read: u64,
    zero: u64,
    previous: u64,
    lost: u64,
}
const DESC: [&str; 7] = [
    "<1 分",
    "1–10 分",
    "10–30 分",
    "30–60 分",
    "1–2 小时",
    "2–6 小时",
    "≥6 小时",
];
const MS: [i64; 7] = [0, 60000, 600000, 1800000, 3600000, 7200000, 21600000];
fn add(bins: &mut [Bin; 7], gap: i64, x: &Row, d: Option<&Difference>) {
    if gap < 0 {
        return;
    }
    let b = &mut bins[MS.partition_point(|&v| v <= gap) - 1];
    b.n += 1;
    b.input += x.input;
    b.read += x.cached;
    b.zero += u64::from(x.cached == 0);
    if let Some(v) = d {
        b.previous += v.previous;
        b.lost += v.lost
    }
}
fn bin_list(bins: &[Bin; 7]) -> Vec<V> {
    bins.iter().enumerate().map(|(i,b)|json!({"时段":DESC[i],"起点":MS[i],"样本":b.n,"零命中":b.zero,"输入":b.input,"读取":b.read,"旧段":b.previous,"差额":b.lost,"输入命中率":percent(b.read,b.input,3),"零命中率":percent(b.zero,b.n,3),"前缀复用率":percent(b.previous-b.lost,b.previous,3)})).collect()
}
fn matching_head(c: &V) -> Option<bool> {
    if c["schema"] != 1 || !flag(&c["afterCompact"]) {
        return None;
    }
    Some(
        c["matchedItems"].as_u64()? >= 2
            && c["firstDiff"] != 0
            && !flag(&c["modelChanged"])
            && !flag(&c["routeChanged"]),
    )
}

// 只统计服务端实际返回的变换记录。未披露不能按零移除处理；不借命中率反推移除。
fn removals(c: &V) -> Option<[u64; 4]> {
    if c["schema"] != 1 {
        return None;
    }
    let m = c["reasoningRemoved"].as_object()?;
    let mut values = [0; 4];
    for (i, key) in ["prefix", "model", "boundary", "other"]
        .into_iter()
        .enumerate()
    {
        values[i] = m.get(key)?.as_u64().filter(|n| *n <= 1_000_000)?;
    }
    Some(values)
}
fn breakdown(values: [u64; 4]) -> V {
    json!({"移除条目":values.iter().sum::<u64>(),"前缀不符":values[0],"模型不符":values[1],"轮次边界":values[2],"其他":values[3]})
}
#[derive(Default)]
pub struct Health {
    phase: phase::Report,
    spikes: Option<spikes::Report>,
    removal_records: [u64; 4],
    reported: u64,
    affected: u64,
    stable: [Bin; 7],
    restart: [Bin; 7],
    full: u64,
    missing: u64,
    context: std::collections::BTreeMap<&'static str, [u64; 2]>,
    growth: u64,
    lost: u64,
    fresh: u64,
    unpaired: u64,
    changed: u64,
    statuses: [u64; 5],
    calibrated: u64,
    original_error: u64,
    new_error: u64,
    measured: u64,
    idle: u64,
    resumed: u64,
    reduced: u64,
    idle_bytes: u64,
    compared_heads: u64,
    aligned_heads: u64,
}
impl Health {
    pub(crate) fn with_spikes(enabled: bool) -> Self {
        Self {
            spikes: enabled.then(spikes::Report::default),
            ..Self::default()
        }
    }

    pub fn push(&mut self, x: &Row, c: &V, prev: Option<&Row>, status: &str) {
        self.phase.push(x, c, status);
        if let Some(counts) = removals(c) {
            self.reported += 1;
            self.affected += u64::from(counts.iter().any(|n| *n > 0));
            for (n, v) in self.removal_records.iter_mut().zip(counts) {
                *n += v
            }
        }
        self.statuses[match status {
            "completed" => 0,
            "failed" => 1,
            "interrupted" => 2,
            "unknown" => 3,
            _ => 4,
        }] += 1;
        if x.kind == "sample"
            && let Some(aligned) = matching_head(c)
        {
            self.compared_heads += 1;
            self.aligned_heads += u64::from(aligned);
        }
        let delta = split(x, c);
        if let Some(spikes) = &mut self.spikes {
            spikes.push(x, c, prev, status, delta.as_ref());
        }
        if let Some(d) = &delta {
            self.full += 1;
            self.growth += d.growth;
            self.lost += d.lost;
            self.fresh += d.inside
        } else {
            let miss = x.missed().unwrap_or_default();
            self.missing += miss;
            if miss > 0 {
                // 每条未能拆分的记录只归入一个观察场景。这些是同时出现的信号，不是服务端归因。
                let label = if x.incomplete || matches!(status, "interrupted" | "failed") {
                    "响应未完成"
                } else if x.kind != "sample" {
                    "压缩请求"
                } else if after(c, prev) {
                    "压缩后首条"
                } else if c["schema"] != 1 {
                    "仅有用量记录"
                } else if flag(&c["first"]) {
                    "本进程首次观测"
                } else if string(&c["change"]) == "tool_output" {
                    "工具结果变化"
                } else if flag(&c["toolsChanged"]) || string(&c["change"]) == "tools" {
                    "工具定义变化"
                } else if flag(&c["windowChanged"]) {
                    "上下文窗口变化"
                } else if [
                    "modelChanged",
                    "baseChanged",
                    "tierChanged",
                    "effortChanged",
                    "routeChanged",
                ]
                .iter()
                .any(|k| flag(&c[*k]))
                    || string(&c["change"]) == "format"
                {
                    "模型、指令或请求参数变化"
                } else if c["firstDiff"].is_number() {
                    "其他历史内容变化"
                } else {
                    "缺少可比基线"
                };
                let entry = self.context.entry(label).or_default();
                entry[0] += 1;
                entry[1] += miss;
            }
        }
        if let Some((raw, est, on, _, idle)) = budget(c) {
            self.idle += idle;
            // 只汇总本次长间隔决定实际新缩短的正文，不把沿用的归档再次计入。
            if x.kind == "sample"
                && c["budget"]["resumeMinutes"]
                    .as_u64()
                    .is_some_and(|v| (1..=1_000_000).contains(&v))
            {
                self.resumed += 1;
                if idle > 0
                    && let Some(bytes @ 1..=2_097_152) = c["budget"]["idleBytes"].as_u64()
                {
                    self.reduced += 1;
                    self.idle_bytes += bytes;
                }
            }
            if on && x.input > 0 {
                self.calibrated += 1;
                self.measured += x.input;
                self.original_error += raw.abs_diff(x.input);
                self.new_error += est.abs_diff(x.input)
            }
        }
        if c["schema"] != 1
            || x.missing_read()
            || x.role != "main"
            || x.kind != "sample"
            || x.input == 0
            || x.incomplete
            || flag(&c["afterCompact"])
            || status == "interrupted"
        {
            return;
        }
        if let Some(d) = delta
            && let Some(gap) = c["gapMs"].as_i64().filter(|n| *n >= 0)
        {
            add(&mut self.stable, gap, x, Some(&d))
        } else if flag(&c["first"]) {
            if let Some(p) =
                prev.filter(|p| p.kind == "sample" && !p.incomplete && p.model == x.model)
                && let Some(at) = c["at"].as_i64().filter(|v| *v >= p.at)
            {
                add(&mut self.restart, at - p.at, x, None)
            } else {
                self.unpaired += 1
            }
        } else {
            self.changed += 1
        }
    }
    pub fn result(&self) -> V {
        let mut parts = self.context.iter().collect::<Vec<_>>();
        parts.sort_by_key(|(_, v)| std::cmp::Reverse(v[1]));
        let parts = parts
            .into_iter()
            .map(|(label, v)| json!({"场景":label,"响应":v[0],"未命中输入":v[1]}))
            .collect::<Vec<_>>();
        let removed = if self.reported > 0 {
            breakdown(self.removal_records)
        } else {
            V::Null
        };
        let mut result = json!({"压缩收益":self.phase.result(),"推理移除":{"已报告请求":self.reported,"未报告请求":self.statuses.iter().sum::<u64>().saturating_sub(self.reported),
        "涉及请求":(self.reported>0).then_some(self.affected),"明细":removed},"无法拆分明细":parts,"完整前缀":self.full,"原前缀差额":self.lost,"净增长":self.growth,"增长内未命中":self.fresh,"无法拆分":self.missing,
    "新基线":self.unpaired,"切换":self.changed,"已结束":self.statuses[0],"未完成":self.statuses[1],"中断":self.statuses[2],"未确认":self.statuses[3],"未观测":self.statuses[4],
    "稳定样本":self.stable.iter().map(|b|b.n).sum::<u64>(),"沿用":bin_list(&self.stable),"重开":bin_list(&self.restart),"已校准":self.calibrated,
    "原加权误差":percent(self.original_error,self.measured,3),"校准加权误差":percent(self.new_error,self.measured,3),"长间隔整理":self.idle,
    "长间隔评估":self.resumed,"长间隔缩短请求":self.reduced,"长间隔缩短字节":self.idle_bytes,
    "压缩后可比":self.compared_heads,"压缩后前两项一致":self.aligned_heads});
        if let Some(spikes) = &self.spikes {
            result["大额未命中"] = spikes.result();
        }
        result
    }
}
pub fn issue(x: &Row, c: &V) -> bool {
    let expected = c["expectedRead"].as_u64().unwrap_or(0);
    x.input > 0
        && !x.missing_read()
        && (x.cached == 0
            || x.kind != "sample" && x.cached * 5 < x.input * 4
            || expected > 4096 && x.cached * 2 < expected)
}
pub fn version(r: &Row) -> String {
    if r.native() {
        format!("Studio {}", r.build)
    } else {
        match r.template.as_str() {
            "upstream" => "上游模板（未证实构建）",
            "other" => "共享历史（未知构建）",
            _ => "历史精简模板（未证实构建）",
        }
        .into()
    }
}
pub fn kind(x: &Row) -> &'static str {
    match x.kind.as_str() {
        "compact" => "前台压缩",
        "background" => "后台压缩",
        "historical" => "原生压缩",
        _ => "普通",
    }
}
pub fn role(x: &Row) -> &'static str {
    match x.role.as_str() {
        "agent" => "子代理",
        "internal" => "内部任务",
        _ => "主会话",
    }
}
pub fn after(c: &V, prev: Option<&Row>) -> bool {
    flag(&c["afterCompact"])
        || c["schema"] != 1
            && prev.is_some_and(|p| matches!(p.kind.as_str(), "compact" | "historical"))
}
pub fn describe(x: &Row, c: &V, prev: Option<&Row>, status: &str) -> V {
    let actual = c["schema"] == 1;
    let gap = c["gapMs"]
        .as_i64()
        .or_else(|| prev.filter(|p| p.at <= x.at).map(|p| x.at - p.at));
    let first = after(c, prev);
    let mut signs = vec![];
    let removal = removals(c);
    if let Some(counts) = removal {
        if counts[0] > 0 {
            signs.push("服务端报告前缀不符，移除了推理条目")
        } else if counts.iter().any(|n| *n > 0) {
            signs.push("服务端报告已移除推理条目")
        }
    }
    match status {
        "interrupted" => signs.push("可继续的流中断"),
        "unknown" => signs.push("结束标记未确认"),
        "failed" => signs.push("响应未完成"),
        _ => (),
    }
    if first {
        signs.push("压缩后的首条");
        if matching_head(c) == Some(true) {
            signs.push("开头至少两项一致")
        }
    }
    if budget(c).is_some() && c["budget"]["resumeMinutes"].as_u64().is_some_and(|m| m > 0) {
        if c["budget"]["idleBytes"].as_u64().is_some_and(|n| n > 0) {
            signs.push("续接时缩短了旧读取")
        } else {
            signs.push("续接时保留了旧读取")
        }
    }
    for (k, label) in [
        ("modelChanged", "模型变化"),
        ("tierChanged", "服务档位变化"),
        ("effortChanged", "推理强度变化"),
        ("baseChanged", "基础段变化"),
        ("toolsChanged", "工具集合变化"),
        ("windowChanged", "上下文窗口切换"),
        ("routeChanged", "缓存键或保留设置变化"),
    ] {
        if flag(&c[k]) {
            signs.push(label)
        }
    }
    if gap.is_some_and(|g| g >= 3600000) {
        signs.push("请求间隔较长")
    }
    if flag(&c["first"]) {
        signs.push("本进程首次观测")
    }
    if !actual {
        signs.push("未记录请求指纹")
    }
    let category = match string(&c["change"]) {
        "model" => "模型",
        "format" => "格式或并行设置",
        "base" => "基础指令",
        "tools" => "工具定义",
        "developer" => "开发者指令",
        "tool_output" => "工具结果",
        "tool_call" => "工具调用",
        "user" => "用户输入",
        "checkpoint" => "压缩检查点",
        "shorter" => "输入缩短",
        "message" => "消息",
        "reasoning" => "推理项",
        "trigger" => "压缩触发",
        "same" => "相同",
        "append" => "仅追加",
        _ => "无基线",
    };
    let equal = matches!(string(&c["change"]), "append" | "same");
    let mut reason = match c["firstDiff"].as_u64() {
        Some(0) => "输入前的控制参数变化".into(),
        Some(n) => format!("输入第 {n} 项：{category}"),
        None if equal => "已有前缀一致".into(),
        None if actual => "本进程尚无基线".into(),
        None => "只有用量记录".into(),
    };
    if x.missing_read() {
        reason = "响应未提供缓存读取明细，不能判定是否命中".into();
        signs.push("缓存读数缺失");
    } else if x.input > 0 && x.cached == 0 && x.cache_reported.is_none() {
        signs.push("旧记录未区分零读取与缺失");
    }
    if equal && issue(x, c) {
        reason += "；仅凭客户端不能确定未命中的原因"
    }
    let delta=split(x,c).map(|d|json!({"前次输入":d.previous,"净增长":d.growth,"增长内未命中":d.inside,"原前缀差额":d.lost}));
    let cal = budget(c).map(
        |(r, e, a, n, i)| json!({"原估算":r,"当前估算":e,"校准":a,"新增估计":n,"长间隔整理":i}),
    );
    let added = crate::usage::added_detail(x, c, status);
    let sig = |s: &str| c[s].as_str().filter(|v| hex_id(v, 16, 16));
    let source = if c["gapMs"].is_number() {
        "上次响应至请求"
    } else if gap.is_some() {
        "两次响应间隔"
    } else {
        "未知"
    };
    let mut item = json!({"时间":local_time(x.at),"会话":x.thread[..12],"轮次":x.turn[..12],"响应":x.response[..12],"版本":version(x),"类型":kind(x),"模型":x.model,
 "强度":x.effort,"档位":x.tier,"输入":x.input,"缓存读取":x.missed().map(|_|x.cached),"未命中输入":x.missed(),"输出":x.output,"合计":x.total,
 "命中率百分比":x.missed().map(|_|percent(x.cached,x.input,2)),"未命中拆分":delta,"上下文校准":cal,"流状态":status,"已实测前缀":actual,"请求间隔毫秒":gap,"间隔来源":source,
 "基础段指纹":sig("baseSig"),"工具指纹":sig("toolsSig"),"之前项数":c["previousItems"].as_u64(),"连续一致项数":c["matchedItems"].as_u64(),
 "推理移除":removal.map(breakdown),"首差项":c["firstDiff"].as_u64(),"首差类别":category,"压缩后首条":first,"预估复用":c["expectedRead"].as_u64(),"判断":reason,"迹象":signs,"异常":issue(x,c)});
    if let Some(added) = added {
        item["本次新增"] = added;
    }
    item
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_rounding() {
        for (s, k, expected) in [
            (1.15, 1, 1.1),
            (1.25, 1, 1.3),
            (-1.25, 1, -1.3),
            (2.675, 2, 2.67),
            (0., 3, 0.),
        ] {
            assert_eq!(fixed(s, k), expected)
        }
    }
    #[test]
    fn reported_removal_is_not_cache_loss() {
        let r = Row::default();
        let mut h = Health::default();
        for event in [
            V::Null,
            json!({"schema":1}),
            json!({"schema":1,"reasoningRemoved":{"prefix":999999999999u64}}),
        ] {
            h.push(&r, &event, None, "completed");
        }
        assert!(h.result()["推理移除"]["明细"].is_null());
        for v in [[0, 0, 0, 0], [3, 0, 1, 2]] {
            h.push(&r,&json!({"schema":1,"reasoningRemoved":{"prefix":v[0],"model":v[1],"boundary":v[2],"other":v[3]}}),None,"completed");
        }
        let counts = &h.result()["推理移除"];
        assert_eq!(counts["已报告请求"], 2);
        assert_eq!(counts["未报告请求"], 3);
        assert_eq!(counts["涉及请求"], 1);
        assert_eq!(counts["明细"]["移除条目"], 6);
        assert_eq!(counts["明细"]["前缀不符"], 3);
    }
    #[test]
    fn decomposition() {
        let r = Row {
            input: 24150,
            cached: 23965,
            role: "main".into(),
            kind: "sample".into(),
            ..Default::default()
        };
        let c = json!({"schema":1,"matchedItems":10,"previousItems":10,"previousInput":24000,"change":"append","gapMs":60000});
        let mut h = Health::default();
        h.push(&r, &c, None, "completed");
        let v = h.result();
        assert_eq!(v["原前缀差额"], 35);
        assert_eq!(v["增长内未命中"], 150);
        assert!(v["沿用"][0]["零命中率"].is_null());
        assert_eq!(v["沿用"][1]["样本"], 1);
        let mut c = c;
        c["baseChanged"] = json!(true);
        assert!(split(&r, &c).is_none());
        assert_eq!(end_state(&r, &json!({"completed":false})), "unknown");
        assert_eq!(
            end_state(&r, &json!({"completed":false,"endStatus":"interrupted"})),
            "interrupted"
        );
    }
}
