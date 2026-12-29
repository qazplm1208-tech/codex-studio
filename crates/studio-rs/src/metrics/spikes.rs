//! 大额指单条响应的未命中输入严格超过门槛。这里只保存匿名计数，不再解析或保存原始记录。
use super::{Difference, Row, V, after, flag, json, percent, string};
use std::{cmp::Ordering, collections::BTreeMap};

const LIMIT: u64 = 50_000;
const WINDOW: &str = "上下文窗口变化";

#[derive(Default)]
struct Count {
    rows: u64,
    tokens: u64,
}
impl Count {
    fn add(&mut self, tokens: u64) {
        self.rows += 1;
        self.tokens += tokens;
    }
}

#[derive(Default)]
pub(super) struct Report {
    known: Count,
    missing: Count,
    legacy: Count,
    large: Count,
    scenes: BTreeMap<&'static str, Count>,
    window_tool: Count,
}

// 同一响应可能同时带有多个信号。按固定优先级只归一类，计整条未命中量，不把信号当作原因。
fn scene(x: &Row, c: &V, prev: Option<&Row>, status: &str, delta: Option<&Difference>) -> &'static str {
    if x.kind != "sample" {
        return "压缩请求";
    }
    if (c["schema"] == 1 || c.is_null()) && after(c, prev) {
        return "压缩后首条";
    }
    if c["schema"] != 1 || x.incomplete || matches!(status, "failed" | "interrupted") {
        return "未知";
    }
    if flag(&c["first"]) {
        return "首次观测或重开";
    }
    if flag(&c["windowChanged"]) {
        return WINDOW;
    }
    if let Some(d) = delta {
        return match d.lost.cmp(&d.inside) {
            Ordering::Greater => "完整前缀，旧段差额为主",
            Ordering::Less => "完整前缀，增长为主",
            Ordering::Equal => "完整前缀，旧段与增长各半",
        };
    }
    match string(&c["change"]) {
        "tool_output" => "首差为工具结果",
        "model" | "format" | "base" | "tools" | "developer" | "tool_call" | "user"
        | "checkpoint" | "shorter" | "message" | "reasoning" | "trigger" => "其他前缀或参数变化",
        _ => "未知",
    }
}

impl Report {
    pub(super) fn push(
        &mut self,
        x: &Row,
        c: &V,
        prev: Option<&Row>,
        status: &str,
        delta: Option<&Difference>,
    ) {
        if x.cache_reported == Some(false) {
            self.missing.add(x.input);
            return;
        }
        // 旧原生记录的 0 可能只是缺字段。共享历史入库时已强制核验 cached_input_tokens。
        if x.native() && x.input > 0 && x.cached == 0 && x.cache_reported.is_none() {
            self.legacy.add(x.input);
            return;
        }
        let missed = x.input.saturating_sub(x.cached);
        self.known.add(missed);
        if missed <= LIMIT {
            return;
        }
        self.large.add(missed);
        let key = scene(x, c, prev, status, delta);
        self.scenes.entry(key).or_default().add(missed);
        // 工具结果首差是窗口变化中的子集，不再计入第二个场景。
        if key == WINDOW && c["change"] == "tool_output" && c["firstDiff"] != 0 {
            self.window_tool.add(missed);
        }
    }

    pub(super) fn result(&self) -> V {
        // 只排序固定种类的计数，等量时沿用静态名称的次序，翻页不会改变顺序。
        let mut groups: Vec<_> = self.scenes.iter().collect();
        groups.sort_by_key(|(_, n)| std::cmp::Reverse(n.tokens));
        let rows: Vec<_> = groups
            .into_iter()
            .map(|(&label, count)| {
                let mut row = json!({
                    "场景":label,"响应":count.rows,"未命中输入":count.tokens,
                    "占大额百分比":percent(count.tokens,self.large.tokens,2)
                });
                if label == WINDOW {
                    row["其中首差为工具结果"] = json!({
                        "响应":self.window_tool.rows,"未命中输入":self.window_tool.tokens
                    });
                }
                row
            })
            .collect();
        json!({
            "门槛":LIMIT,"有读数响应":self.known.rows,"已知未命中输入":self.known.tokens,
            "缺少缓存读数":self.missing.rows,"未知缓存输入":self.missing.tokens,
            "旧版零值响应":self.legacy.rows,"旧版零值输入":self.legacy.tokens,
            "响应":self.large.rows,"未命中输入":self.large.tokens,
            "占已知未命中百分比":percent(self.large.tokens,self.known.tokens,2),
            "场景":rows
        })
    }
}
