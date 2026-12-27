//! 备用官方窗口插件也能查看同一安装的统计，不在这个视图启动新的监控。
use super::*;
fn size(v: &V) -> String {
    v.as_u64()
        .map(|n| format!("{:.1} MiB", n as f64 / 1048576.))
        .unwrap_or_else(|| "—".into())
}
pub(super) fn view(ctx: &App, _: &mut i32) -> Res<String> {
    let snapshot = crate::performance::read(ctx)?;
    let mut output = heading(
        "桌面性能",
        "Rust 主窗口采样 · 仅保留最近一小时的本机指标",
        "",
    );
    if snapshot["enabled"] != true {
        output += &empty(
            "性能趋势已关闭",
            "可在 Studio 设置中的“性能与协作”重新启用。",
        );
        return Ok(output);
    }
    if snapshot["missing"] == true {
        output += &empty(
            "尚无桌面样本",
            "打开 Rust 主窗口后产生首个样本，不需要发送聊天。",
        );
        return Ok(output);
    }
    let data = &snapshot["latest"];
    let cpu = data["cpu"]
        .as_f64()
        .map(|p| format!("{p:.2}%"))
        .unwrap_or_else(|| "等待第二个样本".into());
    let mut rows = vec![
        ("当前内存", size(&data["total"]["private"])),
        ("提交量", size(&data["total"]["committed"])),
        ("整机 CPU", cpu),
    ];
    for (key, title) in [
        ("rust", "Rust 界面"),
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
        let peak = trend
            .iter()
            .filter_map(|v| v[1].as_u64())
            .max()
            .unwrap_or(0)
            .max(1);
        let first = millis(&trend[0][0]);
        let width = (millis(&data["at"]) - first).max(1) as f64;
        let mut segments = String::new();
        let mut prev = 0;
        for p in trend {
            let at = millis(&p[0]);
            let x = 5. + 630. * (at - first).max(0) as f64 / width;
            let y = 120. - 108. * p[1].as_u64().unwrap_or(0) as f64 / peak as f64;
            let cmd = if prev == 0 || at.saturating_sub(prev) > 75000 {
                "M"
            } else {
                "L"
            };
            let _ = write!(segments, "{cmd}{x:.1},{y:.1} ");
            prev = at;
        }
        let svg = format!(
            "<svg viewBox=\"0 0 640 128\" width=\"100%\" role=\"img\" aria-label=\"内存趋势\"><path d=\"{segments}\" fill=\"none\" stroke=\"#448aff\" stroke-width=\"2.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/></svg>"
        );
        output += &group(
            "内存趋势",
            &card(&svg),
            &chip(&format!("峰值 {}", size(&json!(peak))), ""),
        );
    }
    let t = &snapshot["timing"];
    let lat = |k: &str| {
        t[k].as_u64()
            .map(|x| format!("{x} ms"))
            .unwrap_or_else(|| "尚无样本".into())
    };
    output += &group(
        "最近一次实测",
        &card(&pairs(&[
            ("Rust 首帧", lat("frame")),
            ("引擎就绪", lat("connected")),
            ("加载历史", lat("history")),
            ("本地受理", lat("accepted")),
            ("发送到首段正文", lat("firstText")),
        ])),
        "",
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
