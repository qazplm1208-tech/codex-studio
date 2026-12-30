//! 后台与共享历史按会话分批合并。聚合保持整数精度，界面只返回选中页明细。
use crate::{
    App, Res, V, flag, hex_id,
    history::{self, Catalog, Index, Limit, Range, Row, day, local_time},
    json,
    metrics::*,
    string,
};
use rusqlite::params;
use std::collections::{BTreeMap, HashMap, HashSet};
mod economy;
mod screen;
pub(crate) use economy::added_detail;
#[derive(Default, Clone)]
struct Total {
    n: u64,
    input: u64,
    read: u64,
    unreported: u64,
    unknown_input: u64,
    write: u64,
    out: u64,
    reason: u64,
    tokens: u64,
    zero: u64,
    fail: u64,
    agents: u64,
    first: i64,
    last: i64,
}
impl Total {
    fn add(&mut self, x: &Row) {
        self.n += 1;
        self.input += x.input;
        self.read += x.cached;
        self.write += x.write;
        self.out += x.output;
        self.reason += x.reasoning;
        self.tokens += x.total;
        if x.missing_read() {
            self.unreported += 1;
            self.unknown_input += x.input;
        } else {
            self.zero += u64::from(x.input > 0 && x.cached == 0);
        }
        self.fail += u64::from(x.incomplete);
        self.agents += u64::from(x.role == "agent");
        if self.first == 0 || x.at < self.first {
            self.first = x.at
        }
        self.last = self.last.max(x.at)
    }
    fn avg(&self, n: u64, digits: u32) -> V {
        if self.n > 0 {
            json!(fixed(n as f64 / self.n as f64, digits))
        } else {
            V::Null
        }
    }
    fn lost(&self) -> u64 {
        self.input - self.read - self.unknown_input
    }
    fn rate(&self, digits: u32) -> V {
        // 缺少有效明细时，既不把它当成零读取，也不靠移除分母来提高命中率。
        if self.unreported == 0 {
            percent(self.read, self.input, digits)
        } else {
            V::Null
        }
    }
    fn avg_known(&self, n: u64, digits: u32) -> V {
        if self.unreported == 0 {
            self.avg(n, digits)
        } else {
            V::Null
        }
    }
    fn detail(&self) -> V {
        self.counts(false)
    }
    fn totals(&self) -> V {
        self.counts(true)
    }
    fn counts(&self, summary: bool) -> V {
        let mut data = json!({"请求":self.n,"输入":self.input,"缓存读取":self.read,"缓存写入":self.write,"未命中输入":self.lost(),
   "输出":self.out,"其中推理":self.reason,"合计":self.tokens,"零命中":self.zero,"不完整响应":self.fail,"缓存命中率百分比":self.rate(4),
   "平均每次输入":self.avg(self.input,1),"平均每次缓存读取":self.avg_known(self.read,1),"平均每次未命中输入":self.avg_known(self.lost(),1),"平均每次输出":self.avg(self.out,1)});
        // 汇总明确给出零值。只有出现缺失时才在每个任务、会话等明细中重复附加读数状态。
        if summary || self.unreported > 0 {
            data["缺少缓存读数"] = json!(self.unreported);
            data["未知缓存输入"] = json!(self.unknown_input);
        }
        data
    }
}
type Totals = HashMap<String, Total>;
fn report_table(
    m: &Totals,
    label: &str,
    limit: usize,
    edit: impl Fn(&mut V, &str, &Total),
) -> Vec<V> {
    let mut pairs: Vec<_> = m.iter().collect();
    let by_total = |(ka, a): &(&String, &Total), (kb, b): &(&String, &Total)| {
        b.tokens
            .cmp(&a.tokens)
            .then(a.first.cmp(&b.first))
            .then(ka.cmp(kb))
    };
    if pairs.len() > limit {
        pairs.select_nth_unstable_by(limit, by_total);
        pairs.truncate(limit);
    }
    pairs.sort_unstable_by(by_total);
    pairs
        .into_iter()
        .take(limit)
        .map(|(k, t)| {
            let mut value = t.detail();
            if !label.is_empty() {
                value[label] = json!(k)
            }
            edit(&mut value, k, t);
            value
        })
        .collect()
}
fn simple(m: &Totals, label: &str, limit: usize) -> Vec<V> {
    report_table(m, label, limit, |_, _, _| {})
}
fn root_id<'a>(id: &'a str, parents: &'a HashMap<String, String>) -> &'a str {
    let mut x = id;
    for _ in 0..64 {
        if let Some(v) = parents.get(x) {
            if v == id || v == x {
                break;
            }
            x = v
        } else {
            break;
        }
    }
    x
}
fn tool_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "workspace" => "工作区阅读",
        "read" => "读取与检索",
        "shell" => "终端",
        "code" => "代码执行",
        "edit" => "编辑",
        "web" => "网络",
        "archive" => "归档回读",
        "agent" => "子代理",
        "search" => "工具查询",
        "image" => "图像",
        "mcp" => "MCP",
        "other" => "其他工具",
        _ => return None,
    })
}
fn template(x: &Row) -> &'static str {
    match x.template.as_str() {
        "upstream" => "上游",
        "v1" => "第一次精简",
        "v2" => "第二次精简",
        "v3" => "对话风格版",
        "other" => "其他或未知",
        _ => "未知",
    }
}
fn client(x: &Row) -> &'static str {
    match x.client.as_str() {
        "shared" => "共享历史",
        "custom" => "备用窗口",
        "official" => "原版窗口",
        _ => "未知",
    }
}
fn storage(ctx: &App, range: &Range) -> Option<V> {
    let db = history::open_ro(&ctx.live().join("history.sqlite")).ok()?;
    let mut s=db.prepare("SELECT kindOrigin,COUNT(*),SUM(beforeCount),SUM(afterCount) FROM archive WHERE ts>=? AND ts<? GROUP BY kindOrigin").ok()?;
    let rows = s
        .query_map(params![range.start, range.end], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })
        .ok()?;
    let mut count = 0;
    let mut short = 0;
    let mut a = json!({"完全重复":0,"连续重叠":0,"增量":0});
    for (kind, n, b, c) in rows.flatten() {
        count += n;
        short += (b - c).max(0);
        if let Some(name) = match kind.as_str() {
            "repeat" => Some("完全重复"),
            "overlap" => Some("连续重叠"),
            "delta" => Some("增量"),
            _ => None,
        } {
            a[name] = json!(n)
        }
    }
    a["本地归档条数"] = json!(count);
    a["按当前预览估算缩短Token"] = json!(short);
    a["阶段折叠"] = json!(
        db.query_row(
            "SELECT count(*) FROM folds WHERE ts>=? AND ts<?",
            params![range.start, range.end],
            |r| r.get::<_, i64>(0)
        )
        .unwrap_or_default()
    );
    let _=db.query_row("SELECT SUM(projections),SUM(bytes),SUM(reused),SUM(blocked),SUM(diagnostics),SUM(reloaded) FROM local_usage_v1 WHERE day>=? AND day<=?",params![range.from,range.to],|r|{
   for(i,k)in ["本地处理次数","可复用正文总字节","本地管道少传字节","因前缀保护跳过次数","诊断预览","重新补交历史正文次数"].into_iter().enumerate(){a[k]=json!(r.get::<_,i64>(i).unwrap_or(0));}Ok(())
 });
    Some(a)
}
#[derive(Default)]
struct Statistics {
    screen: Option<screen::Counts>,
    // 缓存异常页仅展示任务总数，不为每轮构建明细。只在本次查询内保留匿名任务键。
    cache_tasks: Option<HashSet<String>>,
    counts: [u64; 5],
    brief: bool,
    top: usize,
    all: Total,
    review: Total,
    review_requests: [u64; 4],
    compact: Total,
    after: Total,
    pre: u64,
    post: u64,
    health: Health,
    fresh: economy::Fresh,
    by_kind: Totals,
    by_role: Totals,
    by_source: Totals,
    by_model: Totals,
    by_effort: Totals,
    by_tier: Totals,
    by_build: Totals,
    threads: Totals,
    turns: Totals,
    roots: Totals,
    tasks: Totals,
    dates: Totals,
    owners: HashMap<String, (String, String)>,
    tools: HashMap<&'static str, [u64; 4]>,
    errors: u64,
    dup: u64,
    indexed: Vec<(i64, [u8; 32])>,
    issue_limit: usize,
    issues: Vec<(u64, i64, V)>,
    details: Vec<(i64, [u8; 32], V)>,
    lost: Vec<(u64, i64, V)>,
}
struct Combined {
    row: Row,
    shared: bool,
    native: bool,
    diff: bool,
}
fn disagreement(a: &Row, b: &Row) -> bool {
    a.input != b.input
        || a.cached != b.cached
        || a.write != b.write
        || a.output != b.output
        || a.reasoning != b.reasoning
        || a.total != b.total
}
fn merge(native: Vec<Row>, shared: Vec<Row>, dup: &mut u64) -> Vec<Combined> {
    let mut slots = HashMap::<String, usize>::with_capacity(native.len().max(shared.len()));
    let mut rows: Vec<Combined> = Vec::with_capacity(native.len().max(shared.len()));
    for row in native.into_iter().chain(shared) {
        if let Some(&i) = slots.get(&row.response) {
            *dup += 1;
            let prev = &mut rows[i];
            prev.diff |= disagreement(&prev.row, &row);
            prev.shared |= !row.native();
            if row.native() && !prev.native {
                prev.row = row;
                prev.native = true
            }
        } else {
            let n = row.native();
            slots.insert(row.response.clone(), rows.len());
            rows.push(Combined {
                row,
                native: n,
                shared: !n,
                diff: false,
            });
        }
    }
    rows.sort_by_key(|r| r.row.at);
    rows
}
fn top(list: &mut Vec<(u64, i64, V)>, limit: usize) {
    list.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    list.truncate(limit)
}
fn model_detail(x: &Row) -> String {
    format!(
        "{} · {} · {} · {} · {} · {}",
        client(x),
        x.build,
        template(x),
        x.model,
        x.effort,
        x.tier
    )
}
fn push(m: &mut Totals, name: &str, x: &Row) {
    if let Some(t) = m.get_mut(name) {
        t.add(x)
    } else {
        m.entry(name.to_string()).or_default().add(x)
    }
}
fn prefix(k: &str) -> &str {
    k.get(..12).unwrap_or("")
}
fn market(x: &Row) -> &str {
    match x.tier.as_str() {
        "fast" | "priority" => "Fast 加速",
        "standard" | "default" => "普通",
        "unknown" => "未知",
        v => v,
    }
}
// 会话归属和审查小计共用一套判定，不把普通子代理或旧版未知类别标作审查。
fn review_stage(row: &Row) -> Option<usize> {
    use crate::history::ReviewKind;
    if !row.native() || row.role != "agent" || row.kind != "sample" {
        return None;
    }
    match row.review_kind? {
        ReviewKind::Progress => Some(0),
        ReviewKind::Scope => Some(1),
        ReviewKind::Change => Some(2),
        ReviewKind::Appeal => Some(3),
        ReviewKind::Unknown => None,
    }
}
impl Statistics {
    fn add_review_breakdown(&self, report: &mut V) {
        if self.review.n == 0 { return; }
        let [progress, scope, change, appeal] = self.review_requests;
        let mut review = self.review.totals();
        review["进展判断"] = json!(progress);
        review["范围审核"] = json!(scope);
        review["补丁审查"] = json!(change);
        review["拦截复核"] = json!(appeal);
        report["审查用量"] = review;
    }
    fn count(&mut self, item: &Combined) {
        self.counts[if item.shared && item.native {
            2
        } else if item.native {
            0
        } else {
            1
        }] += 1;
        if item.diff {
            self.counts[3] += 1
        }
        self.all.add(&item.row);
        // 同一批已经筛选、去重的记录。审查费用是总数中的一部分，不再累加进总计。
        let row = &item.row;
        if !self.brief && let Some(stage) = review_stage(row) {
            self.review_requests[stage] += 1;
            self.review.add(row);
        }
    }

    fn accept(
        &mut self,
        r: &Range,
        source: Vec<Row>,
        archive: Vec<Row>,
        parent: &str,
        whole: bool,
    ) {
        let rows = merge(source, archive, &mut self.dup);
        if self.screen.is_some() {
            self.accept_screen(r, &rows, parent);
            return;
        }
        let mut prior = None;
        let mut previous_day = (i64::MIN, String::new());
        let detail = matches!(r.detail.as_str(), "requests" | "uncached");
        let deep = !whole && detail && r.page >= 8;
        let max = if whole && r.detail == "uncached" {
            self.top
        } else if whole {
            usize::MAX / 4
        } else {
            (r.page + 1) * 16
        };
        // 同一毫秒可能有多条响应，边界时间不能先截断；按完整匿名标识稳定排序。
        let earliest = if r.detail == "requests" && r.build.is_empty() && rows.len() > max {
            rows[rows.len() - max].row.at
        } else {
            i64::MIN
        };
        let cap = self.issue_limit.max(10);
        for item in &rows {
            let x = &item.row;
            if !r.version(x) {
                continue;
            }
            self.count(item);
            if x.kind != "sample" {
                self.compact.add(x)
            }
            push(&mut self.threads, &x.thread, x);
            if !self.owners.contains_key(&x.thread) {
                self.owners
                    .insert(x.thread.clone(), (role(x).into(), parent.into()));
            }
            if let Some(tasks) = &mut self.cache_tasks {
                tasks.insert(format!("{parent}/{}", x.root));
                push(&mut self.by_role, role(x), x);
                push(&mut self.by_build, &version(x), x);
            } else if !self.brief {
                push(&mut self.by_kind, kind(x), x);
                push(&mut self.by_role, role(x), x);
                if whole {
                    push(&mut self.by_source, &model_detail(x), x)
                }
                push(&mut self.by_build, &version(x), x);
                push(&mut self.by_tier, market(x), x);
                push(&mut self.by_model, &x.model, x);
                push(
                    &mut self.by_effort,
                    &format!("{} · {}", x.model, x.effort),
                    x,
                );
                let k = x.at / 3600000;
                if previous_day.0 != k {
                    previous_day = (k, day(x.at))
                }
                push(&mut self.dates, &previous_day.1, x);
                push(&mut self.turns, &format!("{}/{}", x.thread, x.turn), x);
                push(&mut self.roots, parent, x);
                push(&mut self.tasks, &format!("{parent}/{}", x.root), x);
            }
            let c = Row::raw(&x.cache);
            let status = end_state(x, &Row::raw(&x.route));
            self.health.push(x, &c, prior, status);
            self.fresh.push(x, &c, status);
            if c["schema"] == 1 {
                self.counts[4] += 1;
                if !self.brief
                    && self.cache_tasks.is_none()
                    && let Some(tools) = c["tools"].as_object()
                {
                    for (name, value) in tools {
                        let Some(group) = tool_name(name) else {
                            continue;
                        };
                        let (Some(a), Some(b), Some(d)) = (
                            value["calls"].as_u64(),
                            value["results"].as_u64(),
                            value["bytes"].as_u64(),
                        ) else {
                            continue;
                        };
                        if [a, b, d].into_iter().any(|v| v > 1 << 44) {
                            continue;
                        }
                        let i = self.tools.entry(group).or_default();
                        i[0] += 1;
                        i[1] += a;
                        i[2] += b;
                        i[3] += d;
                    }
                }
            }
            if x.kind == "sample" && after(&c, prior) {
                self.after.add(x);
                if let Some(prev) = prior
                    && matches!(prev.kind.as_str(), "compact" | "historical")
                {
                    self.pre += prev.input;
                    self.post += x.input;
                }
            }
            if !self.brief
                && x.kind != "sample"
                && x.cached == 0
                && x.input > 0
                && !x.missing_read()
            {
                self.lost.push((x.input,x.at,json!({"时间":local_time(x.at),"会话":prefix(&x.thread),"输入":x.input,"类别":kind(x)})));
                if self.lost.len() > 20 {
                    top(&mut self.lost, 10)
                }
            }
            let err = issue(x, &c);
            if err {
                self.errors += 1
            }
            let rank = order_key(r, x);
            if deep {
                self.indexed.push((rank, locator(x)))
            }
            let want = detail
                && !deep
                && x.at >= earliest
                && (self.details.len() < max
                    || self
                        .details
                        .get(max - 1)
                        .is_some_and(|(t, k, _)| rank > *t || rank == *t && locator(x) < *k));
            let priority = x.missed().unwrap_or(0);
            let problem = !self.brief
                && err
                && (self.issues.len() < cap
                    || self.issues.get(cap - 1).is_some_and(|(lost, at, _)| {
                        priority > *lost || priority == *lost && x.at < *at
                    }));
            if problem || want {
                let v = describe(x, &c, prior, status);
                if problem {
                    self.issues.push((priority, x.at, v.clone()));
                    if self.issues.len() == cap || self.issues.len() > 2 * cap {
                        top(&mut self.issues, cap)
                    }
                }
                if want {
                    self.details.push((
                        rank,
                        if whole && r.detail == "requests" {
                            [0; 32]
                        } else {
                            locator(x)
                        },
                        v,
                    ));
                    if self.details.len() == max || self.details.len() > 2 * max {
                        self.details
                            .sort_unstable_by_key(|(t, k, _)| (std::cmp::Reverse(*t), *k));
                        self.details.truncate(max)
                    }
                }
            }
            if x.kind != "background" {
                prior = Some(x)
            }
        }
    }
}

// 未命中量相同时沿用匿名标识裁决。只换排序键，深分页仍只保留每条 40 字节。
fn order_key(r: &Range, x: &Row) -> i64 {
    if r.detail == "uncached" {
        x.missed().map_or(-1, |v| v as i64)
    } else {
        x.at
    }
}
fn locator(row: &Row) -> [u8; 32] {
    let mut key = [0u8; 32];
    // 行有效性检查保证两个编号均为 32 位十六进制。
    let _ = hex::decode_to_slice(&row.thread, &mut key[..16]);
    let _ = hex::decode_to_slice(&row.response, &mut key[16..]);
    key
}
fn page_window(page: usize, count: usize) -> (usize, std::ops::Range<usize>) {
    let current = page.min(count.div_ceil(16).saturating_sub(1));
    (current, current * 16..(current * 16 + 16).min(count))
}
// 深分页先排时间或未命中量及匿名编号。只对目标页涉及的会话重新提取详情。
// 不把第 1 页到当前页的几十万份完整 JSON 一起放在内存中。
fn deep_page(
    ctx: &App,
    catalog: &Catalog,
    r: &Range,
    index: &mut Option<Index>,
    mut keys: Vec<(i64, [u8; 32])>,
) -> Res<V> {
    keys.sort_unstable_by_key(|x| (std::cmp::Reverse(x.0), x.1));
    let count = keys.len();
    let (current, range) = page_window(r.page, count);
    let lookup: HashMap<_, _> = keys[range.clone()]
        .iter()
        .enumerate()
        .map(|(i, (at, k))| ((*at, *k), i))
        .collect();
    let threads = keys[range.clone()]
        .iter()
        .map(|x| hex::encode(&x.1[..16]))
        .collect::<HashSet<_>>();
    drop(keys);
    let mut items = vec![V::Null; range.len()];
    let mut native = HashMap::<String, Vec<Row>>::new();
    if r.mode != "history" {
        history::native(ctx, r.start, r.end, |x| {
            if threads.contains(&x.thread) {
                native.entry(x.thread.clone()).or_default().push(x);
            }
        });
    }
    for tid in &threads {
        let shared = if r.mode == "native" {
            vec![]
        } else {
            catalog
                .rows
                .iter()
                .find(|t| t.key == *tid)
                .and_then(|record| history::historical(catalog, record, r, index))
                .map(|(d, _)| d.items)
                .unwrap_or_default()
        };
        let mut dup = 0;
        let rows = merge(native.remove(tid).unwrap_or_default(), shared, &mut dup);
        let mut prior = None;
        for row in &rows {
            let x = &row.row;
            if !r.version(x) {
                continue;
            }
            if let Some(&id) = lookup.get(&(order_key(r, x), locator(x))) {
                items[id] = describe(
                    x,
                    &Row::raw(&x.cache),
                    prior,
                    end_state(x, &Row::raw(&x.route)),
                );
            }
            if x.kind != "background" {
                prior = Some(x)
            }
        }
    }
    if items.iter().any(V::is_null) {
        return Err("历史记录在分页时发生变化，请刷新后重试。".into());
    }
    Ok(json!({"items":items,"index":current,"size":count,"total":count.div_ceil(16)}))
}
fn page<T: Clone + serde::Serialize>(values: &[T], position: usize, count: usize) -> V {
    let pages = count.div_ceil(16);
    let current = position.min(pages.saturating_sub(1));
    let offset = current * 16;
    let start = offset.min(values.len());
    let stop = (offset + 16).min(values.len());
    json!({"items":values[start..stop],"index":current,"total":pages,"size":count})
}
fn quota_entries(mut data: Vec<Limit>) -> (Vec<V>, Vec<V>) {
    data.sort_by_key(|r| r.at);
    let mut keys = HashSet::new();
    data.reverse();
    data.retain(|q| {
        keys.insert((
            q.label.clone(),
            q.mode.clone(),
            q.minutes,
            q.used.to_bits(),
            q.reset,
        ))
    });
    data.reverse();
    let mut windows = BTreeMap::new();
    let mut records = Vec::new();
    for q in data {
        let key = (&q.label, &q.mode, q.minutes);
        let used = q.used;
        let left = fixed((100.0 - used).max(0.), 2);
        let time = local_time(q.at);
        let reset = q.reset.map(local_time);
        let period = q.minutes;
        let latest = windows
            .entry((key.0.clone(), key.1.clone(), key.2))
            .or_insert(V::Null);
        let first = if latest["重置毫秒"].as_i64() == q.reset {
            latest["最早已用百分比"].as_f64().unwrap_or(used)
        } else {
            used
        };
        *latest = json!({"额度组":q.label,"窗口分钟":period,"窗口":q.mode,"最早已用百分比":first,"已用百分比":used,"剩余百分比":left,"重置毫秒":q.reset,"重置时间":reset,"记录时间":time});
        records.push(json!({"时间":time,"额度组":q.label,"窗口":q.mode,"分钟":period,"已用百分比":used,"剩余百分比":left,"重置时间":reset}));
    }
    (windows.into_values().collect(), records)
}
fn session_table(s: &Statistics, agent: bool, n: usize) -> Vec<V> {
    let apply = |v: &mut V, id: &str, _: &Total| {
        v["编号"] = json!(prefix(id));
        if let Some((role, parent)) = s.owners.get(id) {
            v["身份"] = json!(role);
            v["根会话"] = json!(prefix(parent));
        }
    };
    if !agent {
        return report_table(&s.threads, "", n, apply);
    }
    let subset = s
        .threads
        .iter()
        .filter(|(id, _)| s.owners.get(*id).is_some_and(|(r, _)| r == "子代理"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    report_table(&subset, "", n, apply)
}
fn turn_row(row: &mut V, id: &str, t: &Total, tasks: bool) {
    if let Some((a, b)) = id.split_once('/') {
        row["会话"] = json!(prefix(a));
        row["轮次"] = json!(prefix(b))
    }
    if !tasks {
        row["最后响应"] = json!(local_time(t.last));
    }
    if tasks {
        row["子代理请求"] = json!(t.agents)
    }
}
fn turns(m: &Totals, tasks: bool, n: usize) -> Vec<V> {
    report_table(m, "", n, |row, id, t| turn_row(row, id, t, tasks))
}
fn group_page(m: &Totals, tasks: bool, p: usize) -> V {
    let mut order: Vec<_> = m.iter().collect();
    order.sort_unstable_by(|(ka, a), (kb, b)| {
        let amount = b
            .tokens
            .cmp(&a.tokens)
            .then(a.first.cmp(&b.first))
            .then(ka.cmp(kb));
        if tasks {
            amount
        } else {
            (b.last / 1000).cmp(&(a.last / 1000)).then(amount.reverse())
        }
    });
    let (page, range) = page_window(p, order.len());
    let items = order[range]
        .iter()
        .map(|(id, t)| {
            let mut row = t.detail();
            turn_row(&mut row, id, t, tasks);
            row
        })
        .collect::<Vec<_>>();
    json!({"items":items,"size":order.len(),"total":order.len().div_ceil(16),"index":page})
}
fn fits(prefix: &str, tid: &str, family: bool, parents: &HashMap<String, String>) -> bool {
    prefix.is_empty()
        || tid.starts_with(prefix)
        || family && root_id(tid, parents).starts_with(prefix)
}
fn caps(whole: bool, detail: &str, key: &str) -> usize {
    if whole || detail == key {
        usize::MAX
    } else {
        12
    }
}
fn bounded(vec: Vec<V>, n: usize) -> V {
    V::Array(vec.into_iter().take(n).collect())
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum View {
    Full,
    Usage,
    Cache,
}
const ISSUE_MAX: usize = 500;

pub fn collect(ctx: &App, query: &V, whole: bool) -> Res<V> {
    collect_inner(ctx, query, whole, View::Full)
}
pub(crate) fn collect_view(ctx: &App, query: &V, view: View) -> Res<V> {
    collect_inner(ctx, query, false, view)
}
fn collect_inner(ctx: &App, query: &V, whole: bool, view: View) -> Res<V> {
    let mut r = Range::read(query)?;
    let brief = whole && flag(&query["brief"]);
    let screen = view == View::Usage && screen::supports(&r.detail);
    let (config, cache, spikes) = {
        let (raw, config) = crate::settings::snapshot(ctx)?;
        let cache = view == View::Cache
            && r.detail == "issues"
            && crate::revisions::configured(&raw, "B07").unwrap_or(false);
        // 轻量用量页和 CLI 简报不需要这份分组；完整报表与缓存页共享一次去重、筛选和聚合。
        let spikes = !brief && !screen && crate::revisions::configured(&raw, "F10").unwrap_or(false);
        (config, cache, spikes)
    };
    let mut stats = Statistics {
        screen: screen.then(screen::Counts::default),
        cache_tasks: cache.then(HashSet::new),
        health: Health::with_spikes(spikes),
        brief,
        top: query["top"].as_u64().unwrap_or(10).clamp(1, 200) as usize,
        issue_limit: if cache {
            // 仍检查全部异常供总数和分页使用，只展开能排到当前页末尾的候选项。
            ((r.page + 1) * 16).min(ISSUE_MAX)
        } else if r.detail == "issues" || flag(&query["issues"]) {
            ISSUE_MAX
        } else {
            10
        },
        ..Default::default()
    };
    let use_db = r.mode != "native" || !r.thread.is_empty() || r.family;
    let (mut catalog, no_index) = if use_db {
        match Catalog::load(ctx) {
            Ok(db) => (db, false),
            Err(e) if r.mode == "history" => return Err(e),
            Err(_) => (Catalog::default(), true),
        }
    } else {
        (Catalog::default(), false)
    };
    if !r.thread.is_empty() {
        r.thread = catalog.resolve(&r.thread)?
    }
    let mut staged = HashMap::<String, Vec<Row>>::new();
    let mut failures = history::Errors::default();
    if r.mode != "history" {
        failures = history::native(ctx, r.start, r.end, |mut x| {
            // 只登记匿名父子关系，不复制响应，不给独立审查伪造缓存诊断。
            if let Some(parent) = x.parent_thread.take()
                && parent != x.thread
                && review_stage(&x).is_some()
            {
                catalog.parents.entry(x.thread.clone()).or_insert(parent);
            }
            if let Some(raw) = x.cache.as_deref()
                && raw.get().contains("\"parent\":\"")
            {
                let parsed = Row::raw(&x.cache);
                let p = string(&parsed["parent"]);
                if hex_id(p, 32, 32) {
                    catalog
                        .parents
                        .entry(x.thread.clone())
                        .or_insert_with(|| p.into());
                }
            }
            x.quota = None;
            if !staged.contains_key(&x.thread) {
                staged.insert(x.thread.clone(), vec![]);
            }
            staged.get_mut(&x.thread).unwrap().push(x)
        });
    }
    let mut index = if r.mode != "native" && !no_index {
        Index::open(ctx, &r, &config)
    } else {
        None
    };
    let mut read = 0;
    let mut count = 0;
    let mut compressed = 0;
    let mut partial = 0;
    let mut measured = 0;
    let mut limits = Vec::new();
    let mut study = HashMap::<String, (u64, u64)>::new();
    if r.mode != "native" {
        if no_index {
            failures.unreadable += 1;
        }
        let selected = catalog
            .rows
            .iter()
            .filter(|t| {
                !(t.updated > 0 && t.updated < r.start / 1000
                    || t.created > 0 && t.created >= (r.end + 999) / 1000)
                    && fits(&r.thread, &t.key, r.family, &catalog.parents)
            })
            .collect::<Vec<_>>();
        count += selected.len() as u64;
        history::walk(&catalog, &selected, &r, &mut index, |t, result| {
            let Some((batch, zst)) = result else {
                failures.unreadable += 1;
                return;
            };
            read += 1;
            if zst {
                compressed += 1
            }
            if batch.bad > 0 {
                partial += 1;
                failures.malformed += batch.bad
            }
            if !batch.items.is_empty() {
                measured += 1
            }
            stats.accept(
                &r,
                staged.remove(&t.key).unwrap_or_default(),
                batch.items,
                root_id(&t.key, &catalog.parents),
                whole,
            );
            if !cache {
                limits.extend(batch.limits);
            }
            for (key, (n, len)) in batch.study {
                let t = study.entry(key).or_default();
                t.0 += n;
                t.1 += len
            }
        });
    }
    for (tid, items) in staged {
        if fits(&r.thread, &tid, r.family, &catalog.parents) {
            stats.accept(&r, items, vec![], root_id(&tid, &catalog.parents), whole)
        }
    }
    let selected = if !stats.indexed.is_empty() {
        Some(deep_page(
            ctx,
            &catalog,
            &r,
            &mut index,
            std::mem::take(&mut stats.indexed),
        )?)
    } else {
        None
    };
    if let Some(cache) = index.as_mut() {
        cache.tidy()
    }
    let mut coverage = json!({"候选会话":count,"可读会话":read,"压缩文件":compressed,"不可读会话":count-read,"部分可读会话":partial,
  "有用量会话":measured,"可读率百分比":percent(read,count,2),"后台独有":stats.counts[0],"历史独有":stats.counts[1],"两边均有":stats.counts[2],"计数冲突":stats.counts[3],"有前缀诊断的请求":stats.counts[4]});
    if no_index {
        coverage["索引不可用"] = json!(true)
    }
    let names = match r.mode.as_str() {
        "history" => "共享目录历史记录（不含未写入历史的后台用量）",
        "native" => "Studio 后台用量",
        _ => "后台与共享历史交叉核对（相同响应只计一次）",
    };
    if stats.brief {
        return Ok(economy::brief(&mut stats, &r, coverage, names, &failures));
    }
    if let Some(counts) = stats.screen.take() {
        return Ok(stats.summary_screen(counts, &r, coverage, &failures, index, limits));
    }
    let mut after = stats.after.totals();
    after["压缩前总输入"] = json!(stats.pre);
    after["配对后总输入"] = json!(stats.post);
    after["输入缩短比例百分比"] = V::Null;
    if stats.pre > 0 {
        after["输入缩短比例百分比"] = json!(fixed(
            (1.0 - stats.post as f64 / stats.pre as f64) * 100.,
            2
        ))
    }
    let task_count = stats
        .cache_tasks
        .as_ref()
        .map_or_else(|| stats.tasks.len(), HashSet::len);
    let mut report = json!({"缓存健康":stats.health.result(),"统计覆盖":coverage,"总计":stats.all.totals(),"压缩合计":stats.compact.totals(),"压缩后首条":after,
  "任务轮数":task_count,"用户轮次及子任务轮次":stats.turns.len(),"会话数":stats.threads.len(),"忽略重复":stats.dup,"忽略异常":failures.malformed,"无法读取的文件":failures.unreadable,
  "最后响应时间戳":stats.all.last,"开始日期":r.from,"结束日期":r.to,"异常数":stats.errors,"读取来源":names,"模式":r.mode,"detail":r.detail,"resumeEnabled":config["checkpointResume"],"largeInput":config["resumeMinTokens"],
  "单次响应均值":{"输入":stats.all.avg(stats.all.input,2),"输出":stats.all.avg(stats.all.out,2),"未命中":stats.all.avg_known(stats.all.lost(),2)}});
    stats.add_review_breakdown(&mut report);
    report["新增输入"] = stats.fresh.report();
    report["未命中会话排行"] = economy::hot(&stats);
    report["显示上限"] = json!(query["top"].as_u64().unwrap_or(10));
    report["筛选版本"] = json!(query.get("build"));
    if let Some(idx) = index {
        report["历史加速"] = idx.count.json()
    }
    if r.mode != "history" && r.thread.is_empty() && r.build.is_empty() {
        report["本地上下文估算"] = storage(ctx, &r).unwrap_or(V::Null)
    }
    if cache {
        // 缓存页用的是异常明细、执行者拆分、版本筛选和零命中压缩样本；
        // 额度保护仍由调用方实时检查，不读之前请求的报表。
        report["按版本"] = V::Array(simple(&stats.by_build, "版本", 12));
        report["按执行者"] = V::Array(simple(&stats.by_role, "执行者", 12));
        top(&mut stats.lost, 10);
        report["零命中压缩样本"] = V::Array(stats.lost.into_iter().map(|(_, _, v)| v).collect());
        top(&mut stats.issues, stats.issue_limit);
        let issues: Vec<_> = stats.issues.into_iter().map(|(_, _, v)| v).collect();
        report["records"] = page(&issues, r.page, (stats.errors as usize).min(ISSUE_MAX));
        return Ok(report);
    }
    let n = if whole { usize::MAX } else { 12 };
    let mut by_day = simple(&stats.dates, "日期", usize::MAX);
    by_day.sort_unstable_by(|a, b| string(&a["日期"]).cmp(string(&b["日期"])));
    report["按日期"] = V::Array(by_day);
    for (m, name, label) in [
        (&stats.by_kind, "按请求类型", "类型"),
        (&stats.by_role, "按执行者", "执行者"),
        (&stats.by_build, "按版本", "版本"),
        (&stats.by_model, "按模型", "模型"),
        (&stats.by_tier, "按服务档位", "档位"),
        (&stats.by_effort, "按推理强度", "模型与强度"),
    ] {
        report[name] = V::Array(simple(
            m,
            label,
            if matches!(
                (name, r.detail.as_str()),
                ("按推理强度", "models") | ("按版本", "builds")
            ) {
                usize::MAX
            } else {
                n
            },
        ))
    }
    if whole {
        report["按模型与强度"] = V::Array(simple(
            &stats.by_source,
            "窗口及构建_指令_模型_强度_服务档位",
            n,
        ));
    }
    // 终端文字版只打印前几名，不为没显示的任务再分配成千上万个 JSON 对象。
    // 完整 JSON 在传入 --top 时也仍保留原有全部分组。
    let printed = if whole && flag(&query["plainText"]) {
        stats.top
    } else {
        usize::MAX
    };
    report["按会话"] = V::Array(session_table(
        &stats,
        false,
        caps(whole, &r.detail, "threads").min(printed),
    ));
    report["按子代理"] = V::Array(session_table(
        &stats,
        true,
        caps(whole, &r.detail, "agents").min(printed),
    ));
    report["按主会话归集"] = V::Array(report_table(&stats.roots, "", n.min(printed), |v, k, t| {
        v["编号"] = json!(prefix(k));
        v["子代理请求"] = json!(t.agents)
    }));
    report["按任务"] = V::Array(turns(&stats.tasks, true, n.min(printed)));
    if whole && (r.detail == "turns" || flag(&query["turns"])) {
        let mut v = turns(&stats.turns, false, usize::MAX);
        v.sort_by(|a, b| string(&a["最后响应"]).cmp(string(&b["最后响应"])));
        report["按轮次"] = V::Array(v);
    }
    let mut tools=stats.tools.into_iter().map(|(k,[n,c,res,b])|json!({"工具":k,"请求数":n,"调用出现次数":c,"结果出现次数":res,"输入结果字节":b,"估算Token":b.div_ceil(4)})).collect::<Vec<_>>();
    tools.sort_by_key(|a| std::cmp::Reverse(a["输入结果字节"].as_u64()));
    report["工具输入估算"] = V::Array(tools);
    top(&mut stats.issues, stats.issue_limit);
    top(&mut stats.lost, 10);
    report["缓存异常"] = V::Array(stats.issues.into_iter().map(|(_, _, v)| v).collect());
    // 旧版完整 CLI 报表没有样本时不输出此字段。应用页维持便于展示的空数组。
    if !whole || !stats.lost.is_empty() {
        report["零命中压缩样本"] = V::Array(stats.lost.into_iter().map(|(_, _, v)| v).collect());
    }
    let (windows, mut readings) = quota_entries(limits);
    report["额度观测数"] = json!(readings.len());
    report["额度快照"] = bounded(windows, n);
    if whole || r.detail == "quota" {
        if !whole {
            readings.reverse()
        }
        report["额度历史"] = V::Array(readings)
    }
    if r.study {
        let mut rows = study
            .into_iter()
            .map(|(k, (n, b))| json!({"类别":k,"新增次数":n,"字节数":b}))
            .collect::<Vec<_>>();
        rows.sort_by_key(|a| std::cmp::Reverse(a["字节数"].as_u64()));
        report["指令增量研究"] = V::Array(rows)
    }
    if matches!(r.detail.as_str(), "requests" | "uncached") {
        if whole && r.detail == "requests" {
            stats.details.sort_by_key(|(at, _, _)| *at)
        } else {
            stats
                .details
                .sort_unstable_by_key(|(at, k, _)| (std::cmp::Reverse(*at), *k))
        }
        if whole && r.detail == "uncached" {
            stats.details.truncate(stats.top);
        }
        let rows: Vec<_> = stats.details.into_iter().map(|(_, _, x)| x).collect();
        if whole {
            report["逐响应"] = V::Array(rows)
        } else {
            report["records"] =
                selected.unwrap_or_else(|| page(&rows, r.page, stats.all.n as usize))
        }
    } else if !whole && matches!(r.detail.as_str(), "tasks" | "turns") {
        report["records"] = if r.detail == "tasks" {
            group_page(&stats.tasks, true, r.page)
        } else {
            group_page(&stats.turns, false, r.page)
        };
        if r.detail == "turns" {
            let head = if r.page == 0 {
                report["records"]["items"].clone()
            } else {
                group_page(&stats.turns, false, 0)["items"].clone()
            };
            report["按轮次"] = head;
        }
    } else if !whole {
        let key = match r.detail.as_str() {
            "issues" => "缓存异常",
            "threads" => "按会话",
            "turns" => "按轮次",
            "tasks" => "按任务",
            "agents" => "按子代理",
            "models" => "按推理强度",
            "builds" => "按版本",
            "quota" => "额度历史",
            _ => "无",
        };
        let data = report[key]
            .as_array()
            .map(|v| page(v, r.page, v.len()))
            .unwrap_or_else(|| json!({"items":[],"index":0,"size":0,"total":0}));
        report["records"] = data;
    }
    if !whole {
        for name in [
            "按轮次",
            "按任务",
            "按会话",
            "按子代理",
            "缓存异常",
            "按推理强度",
            "按版本",
            "额度历史",
        ] {
            if let Some(arr) = report.get_mut(name).and_then(V::as_array_mut) {
                arr.truncate(12)
            }
        }
    }
    Ok(report)
}
