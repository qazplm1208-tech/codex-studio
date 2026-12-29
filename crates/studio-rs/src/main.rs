//! 系统以标准输入输出连接插件、查询报表和运行备份，不对外监听。
use codex_studio_runtime::{App, Res, V, VERSION, history, json, mcp, official, usage};
use std::{
    env,
    io::{self, Write},
};

const HELP: &str = "用量：usage --today / --yesterday / --days 7 / --days 30 / --date 年-月-日 / --from 年-月-日 --to 年-月-日；--merged / --history / --native；--thread 匿名编号 [--family]、--build c9、--brief（简报）、--uncached（按未命中降序）、--turns、--requests、--issues、--study、--top 10、--no-index、--json。";
fn usage_args(args: &[String]) -> Res<V> {
    let study = args.iter().any(|x| x == "--study");
    let mut q = json!({"mode":if study{"history"}else{"native"},"period":"today","study":study});
    let mut iter = args.iter();
    let (mut range, mut from, mut to) = (false, false, false);
    while let Some(k) = iter.next() {
        match k.as_str() {
            "--native" | "--merged" | "--history" => q["mode"] = json!(&k[2..]),
            "--today" | "--yesterday" => {
                range = true;
                q["period"] = json!(&k[2..]);
                q.as_object_mut().unwrap().remove("to");
            }
            "--from" | "--to" | "--thread" | "--build" => {
                from |= k == "--from";
                to |= k == "--to";
                let value = iter.next().ok_or("缺少参数。")?;
                if k == "--thread" && !codex_studio_runtime::hex_id(value, 8, 32) {
                    return Err("请输入统计中的匿名会话编号。".into());
                }
                if k == "--build" && !history::valid_build(value) {
                    return Err("请选择 c 数字、完整版本、upstream 或 history。".into());
                }
                q[&k[2..]] = json!(value)
            }
            "--date" => {
                range = true;
                q["to"] = json!(iter.next().ok_or("缺少日期。")?)
            }
            "--days" | "--top" => {
                let max = if k == "--days" {
                    range = true;
                    365usize
                } else {
                    200
                };
                let n = iter
                    .next()
                    .and_then(|x| x.parse::<usize>().ok())
                    .filter(|x| (1..=max).contains(x))
                    .ok_or_else(|| format!("数量应为 1 至 {max} 之间的整数。"))?;
                q[&k[2..]] = json!(n)
            }
            "--json" | "--study" => (),
            "--no-index" => q["noIndex"] = json!(true),
            "--requests" => q["detail"] = json!("requests"),
            "--uncached" => q["detail"] = json!("uncached"),
            "--brief" => q["brief"] = json!(true),
            "--issues" => q["issues"] = json!(true),
            "--turns" => q["turns"] = json!(true),
            "--family" => q["family"] = json!(true),
            "--if-empty-history" => q["fallback"] = json!(true),
            _ => return Err("不支持的用量参数，使用 usage --help 查看选项。".into()),
        }
    }
    if study && (q["thread"].is_string() || q["build"].is_string()) {
        return Err("分析新增片段不能限定单个会话或构建版本。".into());
    }
    if study && q["mode"] == "native" {
        return Err("分析新增片段需要读取历史，请使用 --history 或 --merged。".into());
    }
    if q["family"] == true && !q["thread"].is_string() {
        return Err("连同子代理统计需要指定 --thread。".into());
    }
    if (from || to) && (range || !from || !to) {
        return Err("自定义时间段须成对指定 --from 和 --to，不能混用其他日期。".into());
    }
    if q["brief"] == true
        && args.iter().any(|k| {
            matches!(
                k.as_str(),
                "--requests" | "--turns" | "--study" | "--issues"
            )
        })
    {
        return Err(
            "简报只包含概要。需要查看大额请求可用 --brief --uncached；导出全部明细请去掉 --brief。"
                .into(),
        );
    }
    Ok(q)
}
fn readable(report: &V) -> String {
    use std::fmt::Write;
    if report["简报"] == true {
        return short_report(report);
    }
    let top = report["显示上限"].as_u64().unwrap_or(10) as usize;
    let mut out = format!(
        "用量统计 · {} 至 {} · {}\n",
        report["开始日期"].as_str().unwrap_or("—"),
        report["结束日期"].as_str().unwrap_or("—"),
        report["读取来源"].as_str().unwrap_or("—")
    );
    let row = |v: &V| {
        let rate = v["缓存命中率百分比"]
            .as_f64()
            .map(|n| format!("{n:.2}%"))
            .unwrap_or("—".into());
        format!(
            "{} 次响应 · 输入 {} · 缓存读取 {} · 缓存写入 {} · 平均缓存读取 {} · 未命中 {} · 输出 {} · 命中率 {rate}",
            v["请求"],
            v["输入"],
            v["缓存读取"],
            v["缓存写入"],
            v["平均每次缓存读取"],
            v["未命中输入"],
            v["输出"]
        )
    };
    for key in ["总计", "压缩合计", "压缩后首条"] {
        let _ = writeln!(out, "{key}：{}", row(&report[key]));
    }
    let missing = report["总计"]["缺少缓存读数"].as_u64().unwrap_or_default();
    if missing > 0 {
        let _ = writeln!(
            out,
            "其中 {missing} 条未提供缓存读数，{} 个输入 Token 不参与命中或未命中归类。",
            report["总计"]["未知缓存输入"]
        );
    }
    for (k, label) in [
        ("按日期", "日期"),
        ("按模型", "模型"),
        ("按推理强度", "模型与强度"),
        ("按服务档位", "档位"),
        ("按请求类型", "类型"),
        ("按执行者", "执行者"),
        ("按版本", "版本"),
        ("按会话", "编号"),
        ("按子代理", "编号"),
        ("按主会话归集", "编号"),
        ("按任务", "轮次"),
        ("按轮次", "轮次"),
    ] {
        if let Some(rows) = report[k].as_array().filter(|l| !l.is_empty()) {
            let _ = writeln!(out, "\n{k}");
            let limit = if matches!(k, "按会话" | "按子代理" | "按主会话归集" | "按任务")
            {
                top
            } else {
                usize::MAX
            };
            for r in rows.iter().take(limit) {
                let _ = writeln!(out, "  {}：{}", r[label].as_str().unwrap_or("—"), row(r));
            }
        }
    }
    for k in [
        "缓存健康",
        "新增输入",
        "未命中会话排行",
        "统计覆盖",
        "历史加速",
        "本地上下文估算",
        "指令增量研究",
        "工具输入估算",
        "额度快照",
        "额度历史",
        "缓存异常",
        "逐响应",
    ] {
        let v = &report[k];
        if v.is_null() || v.as_array().is_some_and(Vec::is_empty) {
            continue;
        }
        let _ = writeln!(out, "\n{k}");
        if let Some(rows) = v.as_array() {
            let start = if k == "额度历史" {
                rows.len().saturating_sub(top)
            } else {
                0
            };
            for entry in &rows[start..] {
                let _ = writeln!(out, "  {entry}");
            }
        } else if let Some(m) = v.as_object() {
            for (k, x) in m {
                if !x.is_array() {
                    let _ = writeln!(out, "  {k}：{x}");
                }
            }
        }
    }
    out
}
fn cli() -> Res<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.iter().any(|s| s == "--help" || s == "-h") {
        println!("{HELP}");
        println!("单项回退：revision list、revision off 编号、revision on 编号。");
        return Ok(());
    }
    if args.first().is_some_and(|x| x == "--version") {
        println!("Codex Studio {VERSION}");
        return Ok(());
    }
    if args.len() == 1 && args[0] == "--studio-web-owner" {
        return codex_studio_runtime::background::own_profile();
    }
    let app = App::discover()?;
    if args.len() == 1 && args[0] == "background" {
        return codex_studio_runtime::background::serve(&app);
    }
    if args.len() == 1 && args[0] == "mcp" {
        return mcp::serve(&app);
    }
    #[cfg(feature = "storage")]
    if args.len() == 5 && args[0] == "backup" && args[1] == "upgrade" {
        let old = std::path::Path::new(&args[2]);
        let dest = std::path::Path::new(&args[3]);
        if !old.is_absolute() || !dest.is_absolute() {
            return Err("备份必须使用完整目录。".into());
        }
        let meta = codex_studio_runtime::read_json(old.join("live-compact.json"), 32768)?;
        if meta["autoBackup"] == false {
            println!("STUDIO_BACKUP_DISABLED");
            return Ok(());
        }
        studio_storage::upgrade(old, dest, &args[4])?;
        println!("STUDIO_BACKUP_OK 已验证备份");
        return Ok(());
    }
    let mut out = io::BufWriter::new(io::stdout().lock());
    let result = match args.first().map(String::as_str) {
        Some("revision" | "--revision") => codex_studio_runtime::revisions::cli(&app, &args[1..])?,
        Some("usage" | "--usage") => {
            let mut query = usage_args(&args[1..])?;
            let plain = !args.iter().any(|s| s == "--json");
            query["plainText"] = json!(plain);
            let mut data = usage::collect(&app, &query, true)?;
            if query["fallback"] == true && query["mode"] == "native" && data["总计"]["请求"] == 0
            {
                query["mode"] = json!("history");
                data = usage::collect(&app, &query, true)?
            }
            if plain {
                return out
                    .write_all(readable(&data).as_bytes())
                    .map_err(|_| "无法输出本机报告。".into());
            }
            data
        }
        Some("gui")
            if args.len() == 2
                && matches!(
                    args[1].as_str(),
                    "manual" | "verify" | "info" | "rollback" | "auto"
                ) =>
        {
            official::update(&app, &args[1])?
        }
        Some("clear-index") if args.get(1).is_some_and(|s| s == "--confirm") => {
            history::clear(&app)?
        }
        Some("version") => json!({"version":VERSION,"engine":"0.177.4"}),
        _ => return Err("请指定 mcp、usage、gui、backup 或 revision。".into()),
    };
    serde_json::to_writer(&mut out, &result).map_err(|_| "无法输出本机报告。")?;
    writeln!(&mut out).map_err(|_| "本机管道已关闭。".into())
}
fn main() {
    if let Err(e) = cli() {
        eprintln!("Studio 操作未完成：{e}");
        std::process::exit(1)
    }
}

fn short_report(report: &V) -> String {
    use std::fmt::Write;
    let get = |k: &str| report[k].as_str().unwrap_or("—");
    let t = &report["总计"];
    let rate = t["缓存命中率百分比"]
        .as_f64()
        .map(|n| format!("{n:.2}%"))
        .unwrap_or_else(|| "—".into());
    let mut text = format!(
        "用量简报 · {} 至 {} · {}\n{} 次响应 · 输入 {} · 缓存读取 {}（{}） · 未命中 {} · 输出 {}（含推理 {}）\n",
        get("开始日期"),
        get("结束日期"),
        get("读取来源"),
        t["请求"],
        t["输入"],
        t["缓存读取"],
        rate,
        t["未命中输入"],
        t["输出"],
        t["其中推理"]
    );
    let _ = writeln!(
        text,
        "未命中：增长内 {} · 旧前缀差额 {} · 无法拆分 {}。压缩 {} 次，其中零读取 {} 次。",
        report["增长内未命中"],
        report["原前缀差额"],
        report["无法拆分"],
        report["压缩合计"]["请求"],
        report["压缩合计"]["零命中"]
    );
    if t["缺少缓存读数"].as_u64().unwrap_or_default() > 0 {
        let _ = writeln!(
            text,
            "有 {} 条未报告缓存读数，{} 个输入 Token 状态未知。",
            t["缺少缓存读数"], t["未知缓存输入"]
        );
    }
    let v = &report["新增输入"];
    if v.is_object() {
        let _ = writeln!(
            text,
            "连续请求 {} 条 · 新增工具结果 {} 字节 · 预览缩短 {} 字节 · 保护前缀 {} 次（字节不等于 Token）。",
            v["样本"], v["工具结果字节"], v["预览缩短字节"], v["前缀保护请求"]
        );
    }
    if let Some(items) = report["逐响应"].as_array() {
        for row in items {
            let _ = writeln!(
                text,
                "{} · {} · 未命中 {} · {}",
                row["时间"].as_str().unwrap_or("—"),
                row["会话"].as_str().unwrap_or("—"),
                row["未命中输入"],
                row["判断"].as_str().unwrap_or("—")
            );
        }
    } else if let Some(first) = report["未命中会话排行"].get(0) {
        let _ = writeln!(
            text,
            "未命中最多：{} {} · {} Token",
            first["执行者"].as_str().unwrap_or("—"),
            first["编号"].as_str().unwrap_or("—"),
            first["未命中输入"]
        );
    }
    if report["忽略异常"] != 0 || report["无法读取的文件"] != 0 {
        let _ = writeln!(
            text,
            "统计不完整：忽略异常 {} 条，无法读取 {} 个文件。",
            report["忽略异常"], report["无法读取的文件"]
        );
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args(v: &[&str]) -> Res<V> {
        usage_args(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }
    #[test]
    fn cli_options() {
        for list in [["--study", "--merged"], ["--merged", "--study"]] {
            assert_eq!(args(&list).unwrap()["mode"], "merged")
        }
        assert_eq!(args(&["--study"]).unwrap()["mode"], "history");
        assert!(args(&["--date", "2026-12-18", "--days", "7"]).is_ok());
        for v in [
            &["--study", "--native"][..],
            &["--top", "0"],
            &["--top", "201"],
            &["--from", "2026-12-18"],
            &["--family"],
            &["--study", "--build", "c3"],
            &["--build", "c0"],
        ] {
            assert!(args(v).is_err())
        }
    }
}
