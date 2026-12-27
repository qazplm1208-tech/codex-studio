//! 仅在原版窗口的性能页显示当前安装的数值与趋势。
use super::*;
fn size(v: &V) -> String {
    v.as_u64()
        .map(|n| format!("{:.1} MiB", n as f64 / 1048576.))
        .unwrap_or_else(|| "—".into())
}
fn sample_time(at: i64) -> String {
    let stamp = history::local_time(at);
    stamp
        .rsplit_once(' ')
        .map_or(stamp.as_str(), |(_, time)| time)
        .to_owned()
}
// 曲线保留真实时间间隔。过长的未采样时段留空，不把断点连成连续观测。
fn annotated_trend(trend: &[V], segments: &str, width: f64) -> String {
    let first = millis(&trend[0][0]);
    let x = |v: &V| 5. + 630. * (millis(&v[0]) - first).max(0) as f64 / width;
    let last = &trend[trend.len() - 1];
    let summary = format!(
        "{} · {} 至 {} · {}",
        sample_time(first),
        size(&trend[0][1]),
        sample_time(millis(&last[0])),
        size(&last[1])
    );
    let mut svg = format!(
        r#"<div class="memory-trend"><p class="caption">专用工作集 · MiB</p><svg viewBox="0 0 640 128" width="100%" role="group" aria-label="内存趋势，{summary}"><path d="M5 12H635 M5 66H635 M5 120H635" fill="none" stroke="var(--line)" stroke-dasharray="3 3"/><path d="{segments}" fill="none" stroke="var(--ring)" stroke-width="2.8" stroke-linecap="round" stroke-linejoin="round"/><g>"#
    );
    let mut left = 0.;
    for (index, current) in trend.iter().enumerate() {
        let right = trend
            .get(index + 1)
            .map_or(640., |next| (x(current) + x(next)) / 2.);
        let tip = format!(
            "{} · {}",
            sample_time(millis(&current[0])),
            size(&current[1])
        );
        let tab = if index + 1 == trend.len() { 0 } else { -1 };
        let _ = write!(
            svg,
            r#"<rect x="{left:.2}" y="4" width="{:.2}" height="120" data-tip="{tip}" aria-label="{tip}" tabindex="{tab}"/>"#,
            (right - left).max(0.)
        );
        left = right;
    }
    let _ = write!(
        svg,
        r#"</g></svg><div class="between caption"><span>{}</span><span>{}</span></div><p id="chart-tip" role="status">最近采样 · {} · {}</p></div>"#,
        sample_time(first),
        sample_time(millis(&last[0])),
        sample_time(millis(&last[0])),
        size(&last[1])
    );
    svg
}
pub(super) fn view(ctx: &App, refresh: &mut i32, enhanced: bool) -> Res<String> {
    let snapshot = crate::performance::read(ctx)?;
    let mut output = heading("桌面性能", "最近一小时 · 仅统计本次安装的进程", "");
    if snapshot["enabled"] != true {
        output += &empty(
            "性能趋势已关闭",
            "可在 Studio 设置中的“性能与协作”重新启用。",
        );
        return Ok(output);
    }
    *refresh = 3000;
    if snapshot["missing"] == true {
        output += &empty("尚无桌面样本", "原版窗口就绪后自动采样，无需发送消息。");
        return Ok(output);
    }
    let data = &snapshot["latest"];
    let cpu = data["cpu"]
        .as_f64()
        .map(|p| format!("{p:.2}%"))
        .unwrap_or_else(|| esc(label(&data["cpuReason"], "等待第二个样本")));
    let mut rows = vec![
        ("专用工作集", size(&data["total"]["private"])),
        ("提交量", size(&data["total"]["committed"])),
        ("占整机 CPU", cpu),
    ];
    for (key, title) in [
        ("official", "官方界面与 Skydive"),
        ("engine", "应用服务"),
        ("tools", "工具"),
        ("services", "其他 Studio 组件"),
    ] {
        rows.push((
            title,
            format!(
                "{} 个进程 · {}",
                num(&data[key]["count"]),
                size(&data[key]["private"])
            ),
        ));
    }
    if snapshot["stale"] == true {
        output += &note("以下为上次采样，并非实时读数。", true)
    }
    output += &group(
        "本次安装",
        &card(&pairs(&rows)),
        &chip(&history::local_time(millis(&data["at"])), ""),
    );
    let trend = array(&snapshot["trend"]);
    if trend.len() >= 2 {
        // 趋势记录的是时间桶的末次读数，只有旧版本缺少独立峰值时才从这些点估算。
        let peak = snapshot["peakPrivate"].as_u64().unwrap_or_else(|| {
            trend
                .iter()
                .filter_map(|v| v[1].as_u64())
                .max()
                .unwrap_or_default()
        });
        let first = millis(&trend[0][0]);
        let width = (millis(&data["at"]) - first).max(1) as f64;
        let mut segments = String::new();
        let mut prev = 0;
        for p in trend {
            let at = millis(&p[0]);
            let x = 5. + 630. * (at - first).max(0) as f64 / width;
            let y = 120. - 108. * p[1].as_u64().unwrap_or(0) as f64 / peak.max(1) as f64;
            let cmd = if prev == 0 || at.saturating_sub(prev) > 75000 {
                "M"
            } else {
                "L"
            };
            let _ = write!(segments, "{cmd}{x:.1},{y:.1} ");
            prev = at;
        }
        let svg = if enhanced {
            annotated_trend(trend, &segments, width)
        } else {
            format!(
                "<svg viewBox=\"0 0 640 128\" width=\"100%\" role=\"img\" aria-label=\"内存趋势\"><path d=\"{segments}\" fill=\"none\" stroke=\"#448aff\" stroke-width=\"2.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/></svg>"
            )
        };
        let mut caption = format!("峰值 {}", size(&json!(peak)));
        if snapshot["peakPrivate"].is_u64() && millis(&snapshot["peakAt"]) > 0 {
            let _ = write!(caption, " · {}", sample_time(millis(&snapshot["peakAt"])));
        }
        output += &group("内存趋势", &card(&svg), &chip(&caption, ""));
    }
    let t = &snapshot["timing"];
    let lat = |k: &str| {
        t[k].as_u64()
            .map(|x| format!("{x} ms"))
            .unwrap_or_else(|| "尚无样本".into())
    };
    let cfg = ctx.config()?;
    let profile = match string(&cfg["performanceMode"]) {
        _ if !crate::revisions::enabled(ctx, "B01") => "原样（B01 已关闭）",
        "light" => "轻量",
        "full" => "原样",
        _ => "均衡",
    };
    output += &group(
        "窗口设置",
        &card(&pairs(&[
            ("下次启动的资源模式", profile.to_owned()),
            ("首次挂载侧栏", lat("frame")),
            (
                "后台内存回收",
                if flag(&cfg["reduceIdleMemory"]) && flag(&cfg["usageStats"]) {
                    "内存紧张且窗口空闲时".into()
                } else {
                    "未启用".into()
                },
            ),
        ])),
        &apply("settings", json!({}), "调整设置"),
    );
    output += &note(
        if flag(&data["approx"]) {
            "系统未提供完整专用工作集数据，部分进程使用工作集近似值。"
        } else {
            "内存为进程专用工作集，不含显存。提交量单独计算。"
        },
        false,
    );
    Ok(output)
}
