//! 新增量只来自两次连续请求间经核对的后缀，不对旧记录作差或倒推。
use super::*;

#[derive(Default)]
pub(super) struct Fresh {
    samples: u64,
    bytes: u64,
    named: BTreeMap<&'static str, [u64; 3]>,
    parts: BTreeMap<&'static str, u64>,
    saved: u64,
    joined: u64,
    guards: u64,
    kept: u64,
}

fn part(key: &str) -> Option<&'static str> {
    Some(match key {
        "tool_output" => "工具结果",
        "tool_call" => "工具调用",
        "reasoning" => "推理项",
        "message" => "回复及其他消息",
        "user" => "用户输入",
        "developer" | "base" => "指令",
        "tools" => "工具定义",
        "checkpoint" | "trigger" => "压缩相关",
        _ => return None,
    })
}

fn counts(v: &V) -> Option<[u64; 3]> {
    let a = v["calls"].as_u64()?;
    let b = v["results"].as_u64()?;
    let n = v["bytes"].as_u64()?;
    (a <= 32768 && b <= 32768 && n <= 1 << 30 && (b > 0 || n == 0)).then_some([a, b, n])
}

fn valid(x: &Row, c: &V, status: &str) -> Option<u64> {
    let v = c.get("fresh")?;
    if x.kind != "sample"
        || x.incomplete
        || matches!(status, "interrupted" | "failed")
        || c["schema"] != 1
        || !comparable(c)
        || c["prior"] != "sample"
    {
        return None;
    }
    let n = v["bytes"].as_u64()?;
    if n > 1 << 30 || (c["change"] == "same" && n != 0) {
        return None;
    }
    let mut included = 0u64;
    for (k, b) in v["parts"].as_object()? {
        part(k)?;
        included = included.checked_add(b.as_u64()?)?;
    }
    let mut results = 0u64;
    for (k, t) in v["tools"].as_object()? {
        tool_name(k)?;
        results = results.checked_add(counts(t)?[2])?;
    }
    // 某些专用工具的回执记在消息中；不得将这部分再次叠加到新增总量。
    (n == included && results <= n).then_some(n)
}

impl Fresh {
    pub(super) fn push(&mut self, x: &Row, c: &V, status: &str) {
        let Some(bytes) = valid(x, c, status) else {
            return;
        };
        self.samples += 1;
        self.bytes += bytes;
        let v = &c["fresh"];
        if let Some(parts) = v["parts"].as_object() {
            for (k, n) in parts {
                if let Some(label) = part(k) {
                    *self.parts.entry(label).or_default() += n.as_u64().unwrap_or_default();
                }
            }
        }
        if let Some(tools) = v["tools"].as_object() {
            for (k, t) in tools {
                if let (Some(label), Some(nums)) = (tool_name(k), counts(t)) {
                    let sums = self.named.entry(label).or_default();
                    for j in 0..3 {
                        sums[j] += nums[j];
                    }
                }
            }
        }
        let b = &c["budget"];
        if b["v"] == 1
            && let Some(n @ 1..=524288) = b["joinedBytes"].as_u64()
        {
            self.joined += n;
        }
        if b["v"] == 1 && flag(&b["anchored"]) {
            if let Some(n @ 1..=6000) = b["protected"].as_u64() {
                self.guards += 1;
                self.kept += n;
            }
            if let Some(n @ 1..=16_777_216) = b["savedBytes"].as_u64() {
                self.saved += n;
            }
        }
    }

    pub(super) fn report(&self) -> V {
        let mut tools = self.named.iter().collect::<Vec<_>>();
        tools.sort_by_key(|(_, v)| std::cmp::Reverse(v[2]));
        let tool_bytes = tools.iter().map(|(_, v)| v[2]).sum::<u64>();
        let tools=tools.into_iter().map(|(k,[a,b,n])|json!({
            "工具":k,"调用":a,"结果":b,"新增结果字节":n,"占比百分比":percent(*n,tool_bytes,1)
        })).collect::<Vec<_>>();
        let mut parts = self.parts.iter().collect::<Vec<_>>();
        parts.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        let parts = parts
            .into_iter()
            .map(|(label, n)| {
                json!({
                    "类别":label,"新增字节":n,"占比百分比":percent(*n,self.bytes,1)
                })
            })
            .collect::<Vec<_>>();
        json!({"样本":self.samples,"新增字节":self.bytes,"工具结果字节":tool_bytes,
               "按工具":tools,"按内容":parts,"工具结果占比百分比":percent(tool_bytes,self.bytes,1),
               "合并传输字节":self.joined,"预览缩短字节":self.saved,"前缀保护请求":self.guards,"受保护项次":self.kept})
    }
}

pub(super) fn hot(s: &Statistics) -> V {
    let mut threads = s
        .threads
        .iter()
        .filter(|(_, t)| t.lost() > 0)
        .collect::<Vec<_>>();
    let key = |v: &Total| (std::cmp::Reverse(v.lost()), std::cmp::Reverse(v.last));
    // 只需要五条，不为此再完整排列所有会话。
    let order = |a: &(&String, &Total), b: &(&String, &Total)| {
        key(a.1).cmp(&key(b.1)).then_with(|| a.0.cmp(b.0))
    };
    if threads.len() > 5 {
        threads.select_nth_unstable_by(5, order);
        threads.truncate(5);
    }
    threads.sort_unstable_by(order);
    let missed = s.all.lost();
    V::Array(threads.into_iter().map(|(id,t)|{
        let lost=t.lost();
        let role=s.owners.get(id).map(|p|p.0.as_str()).unwrap_or("未知");
        json!({"编号":prefix(id),"执行者":role,"响应":t.n,"未命中输入":lost,"缓存命中率百分比":t.rate(2),
            "占比百分比":percent(lost,missed,1)})
    }).collect())
}

pub(crate) fn added_detail(x: &Row, c: &V, status: &str) -> Option<V> {
    let bytes = valid(x, c, status)?;
    let mut v = json!({"输入字节":bytes});
    if c["budget"]["v"] == 1
        && let Some(n @ 1..=524288) = c["budget"]["joinedBytes"].as_u64()
    {
        v["本机合并传输字节"] = json!(n);
    }
    for (k, t) in c["fresh"]["tools"].as_object()? {
        let [_, results, n] = counts(t)?;
        if results > 0 {
            v[format!("{}结果字节", tool_name(k)?)] = json!(n);
        }
    }
    let b = &c["budget"];
    if b["v"] == 1 && flag(&b["anchored"]) {
        if let Some(n @ 1..=6000) = b["protected"].as_u64() {
            v["保护旧段"] = json!(n);
        }
        if let Some(n @ 1..=16_777_216) = b["savedBytes"].as_u64() {
            v["预览缩短字节"] = json!(n);
        }
    }
    Some(v)
}

// CLI 简报避免为每个任务、轮次和会话生成完整报表。只在要求时返回前 N 条匿名记录。
pub(super) fn brief(
    s: &mut Statistics,
    r: &Range,
    coverage: V,
    names: &str,
    errors: &history::Errors,
) -> V {
    let total = |t: &Total| {
        json!({"请求":t.n,"输入":t.input,"缓存读取":t.read,"未命中输入":t.lost(),"缺少缓存读数":t.unreported,"未知缓存输入":t.unknown_input,
        "输出":t.out,"其中推理":t.reason,"零命中":t.zero,"缓存命中率百分比":t.rate(4)})
    };
    let health = s.health.result();
    let mut fresh = s.fresh.report();
    if s.fresh.samples == 0 {
        fresh = V::Null;
    } else {
        fresh.as_object_mut().unwrap().remove("按内容");
        if let Some(tools) = fresh["按工具"].as_array_mut() {
            tools.truncate(3);
        }
    }
    let mut out = json!({"简报":true,"开始日期":r.from,"结束日期":r.to,"读取来源":names,"总计":total(&s.all),
        "压缩合计":total(&s.compact),"压缩后首条":total(&s.after),"会话数":s.threads.len(),
        "缓存异常数":s.errors,"忽略重复":s.dup,"忽略异常":errors.malformed,"无法读取的文件":errors.unreadable,
        "有前缀诊断的请求":coverage["有前缀诊断的请求"],"增长内未命中":health["增长内未命中"],
        "原前缀差额":health["原前缀差额"],"无法拆分":health["无法拆分"],
        "推理移除":health["推理移除"],"新增输入":fresh,"未命中会话排行":hot(s)});
    if let Some(threads) = out["未命中会话排行"].as_array_mut() {
        threads.truncate(s.top);
    }
    if r.detail == "uncached" {
        s.details
            .sort_unstable_by_key(|(n, k, _)| (std::cmp::Reverse(*n), *k));
        out["逐响应"] = V::Array(
            s.details
                .iter()
                .take(s.top)
                .map(|(_, _, x)| {
                    json!({
                        "时间":x["时间"],"会话":x["会话"],"响应":x["响应"],"类型":x["类型"],
                        "未命中输入":x["未命中输入"],"判断":x["判断"]
                    })
                })
                .collect(),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_aggregates_leave_no_partial_counts() {
        let r = Row {
            kind: "sample".into(),
            ..Default::default()
        };
        let mut cache = json!({"schema":1,"change":"append","matchedItems":2,"previousItems":2,"prior":"sample",
             "fresh":{"bytes":80,"parts":{"tool_output":77,"user":3},"tools":{"workspace":{"calls":1,"results":1,"bytes":77}}}});
        let mut fresh = Fresh::default();
        fresh.push(&r, &cache, "completed");
        let baseline = fresh.report();
        assert_eq!(baseline["工具结果字节"], 77);
        assert_eq!(baseline["样本"], 1);
        fresh.push(&r, &cache, "interrupted");
        cache["windowChanged"] = json!(true);
        fresh.push(&r, &cache, "completed");
        cache["windowChanged"] = json!(false);
        cache["fresh"]["bytes"] = json!(500);
        fresh.push(&r, &cache, "completed");
        cache["fresh"]["bytes"] = json!(80);
        cache["fresh"]["tools"]["未知类别"] = json!({"calls":0,"results":0,"bytes":0});
        fresh.push(&r, &cache, "completed");
        assert_eq!(fresh.report(), baseline);
    }
}
