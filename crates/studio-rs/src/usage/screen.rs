//! 用量页只计算当前需要的分组。仍逐次读取、核验和去重，不依赖上一页或进程内的旧报告。
use super::*;

pub(super) fn supports(detail: &str) -> bool {
    matches!(
        detail,
        "models" | "builds" | "quota" | "speed" | "type" | "model"
    )
}
#[derive(Default)]
pub(super) struct Counts {
    // 只计数量，无需为每一轮分配整行累计值和明细。
    tasks: HashSet<String>,
    threads: HashSet<String>,
    groups: Totals,
}

#[derive(serde::Deserialize)]
struct Diagnostic {
    #[serde(default)]
    schema: Option<u64>,
}
fn diagnostic(row: &Row) -> bool {
    let Some(raw) = row.cache.as_deref() else {
        return false;
    };
    // 只用顶层标记统计覆盖；遇到旧格式或重复字段时按完整报表的解释处理。
    match serde_json::from_str::<Diagnostic>(raw.get()) {
        Ok(p) => p.schema == Some(1),
        Err(_) => Row::raw(&row.cache)["schema"] == 1,
    }
}

impl Statistics {
    pub(super) fn accept_screen(&mut self, r: &Range, rows: &[Combined], parent: &str) {
        let mut previous_day = (i64::MIN, String::new());
        for item in rows {
            let x = &item.row;
            if !r.version(x) {
                continue;
            }
            self.count(item);
            self.counts[4] += u64::from(diagnostic(x));
            let counts = self.screen.as_mut().expect("已选择用量页统计");
            if !counts.threads.contains(&x.thread) {
                counts.threads.insert(x.thread.clone());
            }
            counts.tasks.insert(format!("{parent}/{}", x.root));
            let k = x.at / 3600000;
            if previous_day.0 != k {
                previous_day = (k, day(x.at));
            }
            push(&mut self.dates, &previous_day.1, x);
            push(&mut self.by_build, &version(x), x);
            match r.detail.as_str() {
                "models" => push(
                    &mut counts.groups,
                    &format!("{} · {}", x.model, x.effort),
                    x,
                ),
                "model" => push(&mut counts.groups, &x.model, x),
                "type" => push(&mut counts.groups, kind(x), x),
                "speed" => push(&mut counts.groups, market(x), x),
                _ => (),
            }
        }
    }

    pub(super) fn summary_screen(
        self,
        counts: Counts,
        r: &Range,
        coverage: V,
        failures: &history::Errors,
        index: Option<Index>,
        limits: Vec<Limit>,
    ) -> V {
        let mut dates = simple(&self.dates, "日期", usize::MAX);
        dates.sort_unstable_by(|a, b| string(&a["日期"]).cmp(string(&b["日期"])));
        let builds = simple(
            &self.by_build,
            "版本",
            if r.detail == "builds" { usize::MAX } else { 12 },
        );
        let (windows, mut readings) = quota_entries(limits);
        let mut report = json!({
            "总计":self.all.totals(),"会话数":counts.threads.len(),"任务轮数":counts.tasks.len(),
            "开始日期":r.from,"结束日期":r.to,"按日期":dates,"额度快照":bounded(windows,12),
            "统计覆盖":coverage,"忽略异常":failures.malformed,"无法读取的文件":failures.unreadable
        });
        self.add_review_breakdown(&mut report);
        if let Some(idx) = index {
            report["历史加速"] = idx.count.json();
        }
        match r.detail.as_str() {
            "models" => {
                let items = simple(&counts.groups, "模型与强度", usize::MAX);
                report["records"] = page(&items, r.page, items.len());
            }
            "builds" => report["records"] = page(&builds, r.page, builds.len()),
            "quota" => {
                readings.reverse();
                report["records"] = page(&readings, r.page, readings.len());
            }
            "model" => report["按模型"] = V::Array(simple(&counts.groups, "模型", 12)),
            "type" => report["按请求类型"] = V::Array(simple(&counts.groups, "类型", 12)),
            "speed" => report["按服务档位"] = V::Array(simple(&counts.groups, "档位", 12)),
            _ => unreachable!("未支持的视图应走完整统计"),
        }
        report["按版本"] = bounded(builds, 12);
        report
    }
}
