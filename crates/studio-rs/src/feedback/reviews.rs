//! 仅由现有反馈页明确发起。不给模型读汇总、清空或发往站点的接口。
use super::{App, Letter, Res, V, VERSION, confirmed, fields, json, revisions, string};
use super::review_store::{self as store, DAYS, IMPROVE, ISSUES, TOOLS};
use std::cmp::Reverse;
use std::fmt::Write;

const LABELS: [&str; TOOLS.len()] = [
    "终端命令", "等待与输入", "修改文件", "工作区阅读", "上下文回读", "后台操作", "蜂群工作板", "查看图片",
];
const REASONS: [&str; ISSUES.len()] = [
    "有帮助", "等待过长", "结果太长", "缺少信息", "结果不准",
    "用法不清", "执行失败", "误拦正常操作", "该拦的操作未拦住",
];
const IDEAS: [&str; IMPROVE.len()] = [
    "保留现有做法", "缩短等待时间", "精简重复内容", "补充关键上下文", "提高结果准确性",
    "减少操作步骤", "说明原因和下一步", "提高执行稳定性", "改进范围判断",
];

#[derive(Default)]
struct Stats {
    calls: u64,
    failed: u64,
    slow: u64,
    scores: [u64;5],
    pairs: [[u64; IMPROVE.len()]; ISSUES.len()],
}
impl Stats {
    fn add(&mut self, row: &store::Daily) {
        self.calls += u64::from(row.calls);
        self.failed += u64::from(row.failed);
        self.slow += u64::from(row.slow);
        for (sum, n) in self.scores.iter_mut().zip(row.scores) { *sum += u64::from(n); }
        for (sum, pair) in self.pairs.iter_mut().flatten().zip(row.pairs.iter().flatten()) {
            *sum += u64::from(*pair);
        }
    }
    fn low(&self) -> u64 { self.scores[0] + self.scores[1] }
    fn rated(&self) -> u64 { self.scores.iter().sum() }
    fn average(&self) -> Option<f64> {
        let n = self.rated();
        if n == 0 { return None; }
        let points: u64 = self.scores.iter().enumerate().map(|(i, &v)| (i as u64 + 1) * v).sum();
        Some(((10 * points + n / 2) / n) as f64 / 10.0)
    }
    fn basic(&self) -> V {
        json!({"calls":self.calls,"failed":self.failed,"slow":self.slow,
            "rated":self.rated(),"low":self.low(),"average":self.average()})
    }
    // 优先显示真实出现的问题。建议只从给这个问题的评价里选，不拼接两个独立排行。
    fn top(&self) -> (usize,usize,u64,u64) {
        let (i,n) = self.pairs.iter().enumerate()
            .map(|(i,row)| (i,row.iter().sum::<u64>()))
            .max_by_key(|&(i,n)| (n>0 && ISSUES[i]!="useful",n,Reverse(i)))
            .unwrap_or_default();
        let (j,count) = self.pairs[i].iter().copied().enumerate()
            .max_by_key(|&(j,c)| (c,Reverse(j))).unwrap_or_default();
        (i,j,n,count)
    }
    fn item(&self, key: usize) -> V {
        let mut value = self.basic();
        let (i,j,n,count) = self.top();
        value["tool"] = json!(TOOLS[key]);
        value["label"] = json!(LABELS[key]);
        value["issue"] = json!(if n == 0 { "" } else { REASONS[i] });
        value["issueCount"] = json!(n);
        value["suggestion"] = json!(if count == 0 { "" } else { IDEAS[j] });
        value["suggestionCount"] = json!(count);
        value
    }
}

#[derive(Default)]
struct Report {
    total: Stats,
    by_tool: [Stats; TOOLS.len()],
}
impl Report {
    fn load(ctx: &App) -> Res<Self> {
        let mut report = Self::default();
        for row in store::snapshot(&ctx.live())? {
            report.by_tool[usize::from(row.tool)].add(&row);
            report.total.add(&row);
        }
        Ok(report)
    }
    fn order(&self) -> Vec<(usize,&Stats)> {
        let mut rows = self.by_tool.iter().enumerate().filter(|(_,s)| s.calls > 0).collect::<Vec<_>>();
        rows.sort_by_key(|&(k,s)| (Reverse(s.low()), Reverse(s.failed), Reverse(s.slow), Reverse(s.calls), k));
        rows
    }
    fn view(&self, on: bool) -> V {
        let mut result = self.total.basic();
        result["enabled"] = json!(on);
        result["days"] = json!(DAYS);
        result["items"] = V::Array(self.order().into_iter().map(|(key,s)| s.item(key)).collect());
        result
    }
    fn draft(&self) -> Res<V> {
        if self.total.calls == 0 { return Err("还没有可整理的工具记录。".into()); }
        let s = &self.total;
        let mut body = format!(
            "近 {DAYS} 天的本机工具统计（由 Studio {VERSION} 生成）\n\
             实际调用 {} 次，未成功 {} 次，耗时至少 5 秒 {} 次。AI 评价 {} 次，其中 1–2 分 {} 次。未评价不计入均分。\n",
            s.calls, s.failed, s.slow, s.rated(), s.low()
        );
        for (key,s) in self.order() {
            let _ = write!(body, "\n{}（{}）：调用 {}，未成功 {}，至少 5 秒 {}；",
                LABELS[key], TOOLS[key], s.calls, s.failed, s.slow);
            if let Some(avg) = s.average() {
                let (i,j,n,count) = s.top();
                let _ = writeln!(body,
                    "已评 {}，均分 {avg:.1}/5，低分 {}。{}（{n} 次），其中建议：{}（{count} 次）。",
                    s.rated(),s.low(),REASONS[i],IDEAS[j]);
            } else {
                body.push_str("未评价。\n");
            }
        }
        body.push_str("\n失败和等待是运行记录，评价和改进方向由 AI 选择。未成功不一定是工具故障。");
        let draft = json!({"kind":"feature","title":"AI 工具评价与改进建议","body":body});
        // 与普通反馈使用同样的长度边界。这里只准备可编辑内容，不创建发送凭据。
        Letter::parse(&draft)?;
        Ok(draft)
    }
}

pub(super) fn action(ctx: &App, args: &V) -> Res<V> {
    let op = string(&args["action"]);
    let mut note = None;
    match op {
        "reviews" => fields(args,&[])?,
        "reviewToggle" => {
            fields(args,&["enabled"])?;
            let on = args["enabled"].as_bool().ok_or(super::INVALID)?;
            revisions::change(ctx,"B29",on)?;
            note = Some(if on {
                "已开启。下次任务开始后可评，仅在本机统计。"
            } else {
                "已停止采集。已有统计仍可查看或清空。"
            });
        }
        "clearReviews" => {
            fields(args,&["accept"])?;
            confirmed(args)?;
            store::clear(&ctx.live())?;
            note = Some("已清空本机工具评价及调用统计，未改动普通反馈或凭条。");
        }
        "reviewDraft" => {
            fields(args,&[])?;
            return Report::load(ctx)?.draft();
        }
        _ => return Err(super::INVALID.into()),
    }
    let on = revisions::enabled(ctx,"B29") && revisions::enabled(ctx,"F03");
    let mut view = match Report::load(ctx) {
        Ok(report) => report.view(on),
        Err(e) => {
            // 受损记录不伪装成有效零样本；保留停用和清空入口。
            let mut value = Report::default().view(on);
            value["unavailable"] = json!(true);
            value["notice"] = json!(format!("{}{}", note.unwrap_or(""),e));
            return Ok(value);
        }
    };
    if let Some(n) = note { view["notice"] = json!(n); }
    Ok(view)
}
