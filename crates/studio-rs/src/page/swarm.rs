//! 用户可见的蜂群选项。只准备指令，不读取或改写聊天输入框，也不自动发送。
use super::*;

pub(super) fn view(ctx: &App) -> Res<String> {
    let config = ctx.config()?;
    let enabled = flag(&config["agentSwarm"]);
    let status = if enabled {
        "共享已开启"
    } else {
        "共享已关闭"
    };
    let mut page = heading(
        "蜂群协作",
        "同一任务中的同级代理可以共享简报、认领工作或报告阻塞。",
        &chip(status, ""),
    );
    let control = format!(
        r#"<div class="row"><div><h3><label for="agentSwarm">蜂群工作板</label></h3><p>共享当前任务的工作进展，不向同伴复制整段聊天。</p></div>
        <label class="switch"><input type="checkbox" id="agentSwarm" role="switch" aria-label="蜂群工作板" {} {}></label></div>"#,
        if enabled { "checked" } else { "" },
        bind(
            &json!({"setting":"agentSwarm","call":"studio_settings_update","notice":"蜂群设置已保存。"})
        )
    );
    page += &group("协作范围", &card(&control), "");
    page += &group(
        "下一条任务",
        &card(
            r#"<div class="studio-swarm">
        <label>并发子代理 <input id="swarm-size" type="number" inputmode="numeric" min="1" step="1" required value="10" aria-label="并发子代理数量"></label>
        <label><input type="checkbox" id="swarm-nested">允许子代理继续派生</label></div>
        <div class="swarm-order"><code id="swarm-order">[蜂群 并发=10]</code><button id="copy-swarm" class="btn primary" type="button">复制指令</button></div>
        <p class="muted swarm-help">把指令放在用户消息的第一行，下一行写任务。只有发送以后，这次授权才会生效。</p>"#,
        ),
        "",
    );
    page += &group(
        "使用规则",
        &card(&pairs(&[
            ("默认并发", "10 个子代理，主代理不计入".into()),
            ("继续派生", "默认不允许，须单独授权".into()),
            ("授权时效", "当前任务结束后恢复默认".into()),
            ("任务认领", "独占 30 分钟，可续期或主动释放".into()),
        ])),
        &btn("子代理用量", "", go("home", json!({"detail":"agents"}))),
    );
    Ok(page)
}
