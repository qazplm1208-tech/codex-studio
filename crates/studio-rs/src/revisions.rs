//! 单项回退只控制独立功能，不允许恢复已修复的故障、插件注册或旧版权限。
use crate::{App, Res, V, json, parse_json, settings};

const FIELD: &str = "studioRevisions";
const BAD_STATE: &str = "单项回退设置格式无效，未覆盖原配置。";
const BAD_ID: &str = "没有这个迭代编号，请先查看单项回退列表。";
const HELP: &str = "用法：--revision list、--revision off F01 或 --revision on F01。";
const RECOVERY: &str = r#"要恢复左侧入口，请在安装目录的 desktop 文件夹中打开 PowerShell，运行 & '.\Codex Studio.exe' --revision on F01，然后完全退出并重新打开 Studio。"#;

struct Entry {
    id: &'static str,
    default_on: bool,
    title: &'static str,
    description: &'static str,
    restart: bool,
}
const CATALOG: &[Entry] = &[
    Entry {
        id: "F01",
        default_on: true,
        title: "原版窗口内 Studio",
        description: "在官方窗口左侧显示 Studio。关闭后，用下方命令恢复。",
        restart: true,
    },
    Entry {
        id: "B01",
        default_on: true,
        title: "原版窗口调优",
        description: "关闭后使用官方默认参数，保留你选择的窗口模式。",
        restart: true,
    },
    Entry {
        id: "F02",
        default_on: true,
        title: "接续与用量易用性",
        description: "提示如何填写会话编号，保留笔记摘录换行并标明删节，为性能图标注时间与单位。",
        restart: false,
    },
    Entry {
        id: "B02",
        default_on: true,
        title: "用量页按需统计",
        description: "只计算当前要看的分组，减少打开用量页的等待。关闭后恢复完整统计流程。",
        restart: false,
    },
    Entry {
        id: "B07",
        default_on: true,
        title: "缓存异常按页统计",
        description: "查看缓存异常时只计算本页所需的分组，仍会重新读取用量和额度。关闭后恢复完整统计。",
        restart: false,
    },
    Entry {
        id: "B09",
        default_on: true,
        title: "内置网页操作",
        description: "开启不打扰工作时，仅允许通过核验的内置网页操作。关闭后不再提供此例外。不影响独立网页。",
        restart: false,
    },
    Entry {
        id: "B10",
        default_on: true,
        title: "本轮调整推理强度",
        description: "内置 OpenAI 通道支持保留缓存时，从本轮下一次模型请求起调整强度。换模型、切加速或无法保留缓存时，留到下一轮。",
        restart: false,
    },
    Entry {
        id: "B11",
        default_on: true,
        title: "阶段笔记与局部折叠",
        description: "主会话在复杂任务换阶段时记下结果、证据和待办。只有预计节省超过重建成本时，才精简后续请求中的旧工具输出。可按需回读原文。",
        restart: false,
    },
    Entry {
        id: "B12",
        default_on: true,
        title: "子代理独立预算",
        description: "独立任务优先交接目标、约束和证据位置。普通子代理按自己的进度和预算记录阶段，只精简本线程的工具输出，保留指定的继承方式。",
        restart: false,
    },
    Entry {
        id: "B13",
        default_on: true,
        title: "长命令按需等待",
        description: "模型可让本机等待已启动的非交互命令。结束、发现错误提示、命中指定文字、收到消息或到达上限时返回，最长 5 分钟。不改变普通命令。",
        restart: false,
    },
    Entry {
        id: "B14",
        default_on: true,
        title: "压缩收益观察",
        description: "在缓存诊断里分别查看主会话和子代理的缩短量、跳过原因与估算回本。只记录计数和原因分类，不记录正文或路径。",
        restart: false,
    },
    Entry {
        id: "B15",
        default_on: true,
        title: "精确回读与去重",
        description: "长行首屏显示匹配位置。同一轮内重复回读或翻阅同一份原文，只计一次压缩反馈，仍按请求返回原文。",
        restart: false,
    },
    Entry {
        id: "B16",
        default_on: true,
        title: "证据保真预览",
        description: "工具预览从原文中段摘录异常行、数值、单位和坐标，标明所在位置。已发出的预览不变。",
        restart: false,
    },
    Entry {
        id: "B17",
        default_on: true,
        title: "工具读写识别",
        description: "只精简能确认是只读的工具结果。读写混合或无法判断时保留原文，不改变执行权限。",
        restart: false,
    },
    Entry {
        id: "B18",
        default_on: true,
        title: "无效整理退避与前缀保护",
        description: "连续整理没有收益时减少重试。改动会影响较长的缓存前缀时，优先保留已有内容。",
        restart: false,
    },
    Entry {
        id: "B19",
        default_on: true,
        title: "原生压缩前证据回查",
        description: "原生压缩前，在本机加密保留当前线程已完成的工具原件，供压缩后按需回查。",
        restart: false,
    },
    Entry {
        id: "B20",
        default_on: true,
        title: "反馈调节整理策略",
        description: "用同一路由的连续用量观察调整后续整理。缺少可比样本时不放宽保护。",
        restart: false,
    },
    Entry {
        id: "B21",
        default_on: true,
        title: "项目内工作与收尾",
        description: "要求主代理和子代理把文件优先放在项目内，复用已有资源，及时清理本次临时产物。不扫描或清理其他目录。",
        restart: true,
    },
    Entry {
        id: "B22",
        default_on: true,
        title: "后台网页临时目录回收",
        description: "独立后台浏览器意外中断时，等该会话的进程退出后，尝试回收它自己创建的临时目录。不会扫描旧目录。",
        restart: false,
    },
    Entry {
        id: "B23",
        default_on: true,
        title: "归档余量利用",
        description: "整批长读取放不下时，优先为能独立回读的结果生成预览。其余结果保留全文，不删除已有归档。",
        restart: false,
    },
    Entry {
        id: "B24",
        default_on: true,
        title: "连续阅读去重",
        description: "连续翻页时，逐行核对上一份结果末尾已经显示的原文。相同段落标注出处，保留新内容和诊断行。",
        restart: false,
    },
    Entry {
        id: "B25",
        default_on: true,
        title: "中文读取乱码校正",
        description: "本机受限 PowerShell 读取 UTF-8 文件却按中文代码页输出时，尝试校正模型看到的文字。已被替换成问号的字符不能还原。",
        restart: false,
    },
    Entry {
        id: "B26",
        default_on: true,
        title: "工作区连续翻页去重",
        description: "同一轮分段阅读工作区文件时，只复用仍能核对的重叠行。保留新行、变化和明确要求的全文。",
        restart: false,
    },
    Entry {
        id: "B27",
        default_on: true,
        title: "补丁改动保护",
        description: "拦住越界补丁和覆盖已有修改的操作，其他工作继续。在消息中单独写「仅修改：src/app.rs」或「不要动 docs/」。",
        restart: false,
    },
    Entry {
        id: "B28",
        default_on: true,
        title: "高影响命令保护",
        description: "拦住能识别的越界写入、整库格式化、批量修复和覆盖还原命令。不会改系统权限，也不隔离任意脚本。",
        restart: false,
    },
    #[cfg(feature = "storage")]
    Entry {
        id: "B29",
        default_on: false,
        title: "AI 工具评价",
        description: "允许 AI 评价本轮实际用过的工具，可能增加少量工具调用。近 30 天只在本机统计次数、结果、耗时分组、分数和固定标签；可预览后手动提交。",
        restart: false,
    },
    Entry {
        id: "B30",
        default_on: true,
        title: "工具列表增量更新",
        description: "仅用于兼容通道的 Studio 主会话。首次或上下文丢失时发送完整工具列表，之后只发变化。原版已开启或你已明确关闭时，以原配置为准。关闭本项恢复原版机制。",
        restart: false,
    },
    Entry {
        id: "B31",
        default_on: false,
        title: "审查前同步项目背景",
        description: "默认关闭，不会替你开启会话审查。审查时附上相关模块、已有约束和主代理补充的简报。简报不扩大授权。关闭后恢复原有审查依据。",
        restart: false,
    },
    Entry {
        id: "B32",
        default_on: false,
        title: "拦截后申请复核",
        description: "默认关闭，不会替你开启会话审查。本地只读操作被拦后，主代理可按需申请一次复核，须说明理由。复核会消耗模型用量。通过后只能继续原操作，不扩大授权。",
        restart: false,
    },
    Entry {
        id: "B03",
        default_on: true,
        title: "工作区原页复用",
        description: "每次仍按原权限重新读取。同一轮内已有完整相同页面时，用标记代替重复正文。显式要求全文仍可重发。",
        restart: false,
    },
    Entry {
        id: "B04",
        default_on: false,
        title: "长任务答复风格（实验）",
        description: "仅对默认风格的长任务或压缩检查点加短提示，不修改引文。样本每次触发多 19 个输入 Token，效果尚未证实。默认关闭。",
        restart: false,
    },
    Entry {
        id: "B05",
        default_on: false,
        title: "追问时回查原话（实验）",
        description: "只在已压缩的本机主会话中，明确要求“回查原话：关键词”后才可检索。匹配短句作为工具结果发给当前模型，并留在本机聊天中。默认关闭。",
        restart: false,
    },
    #[cfg(feature = "storage")]
    Entry {
        id: "F03",
        default_on: true,
        title: "反馈与建议",
        description: "关闭后隐藏反馈入口，不删除本机草稿、查询码或已提交记录。",
        restart: false,
    },
    #[cfg(feature = "storage")]
    Entry {
        id: "N01",
        default_on: true,
        title: "反馈联网",
        description: "关闭后不再提交或查询，可继续保存草稿、预览和导出。重新开启不会自动补传。",
        restart: false,
    },
    #[cfg(feature = "storage")]
    Entry {
        id: "V01",
        default_on: false,
        title: "浅色背景",
        description: "默认使用原版外观。选择本机图片后可启用，关闭后保留图片供恢复。",
        restart: false,
    },
    #[cfg(feature = "storage")]
    Entry {
        id: "V02",
        default_on: true,
        title: "浅色背景衔接与调节",
        description: "仅在已开启 V01 时生效。关闭后恢复 V01 原样与 42% / 13 px，保留图片和已调数值。",
        restart: false,
    },
    #[cfg(feature = "storage")]
    Entry {
        id: "V03",
        default_on: true,
        title: "浅色背景柔和过渡",
        description: "在正文与壁纸交界处柔化过渡。关闭后恢复 V02 原交界，不改变透明度或模糊。",
        restart: false,
    },
    #[cfg(feature = "storage")]
    Entry {
        id: "F04",
        default_on: true,
        title: "窗口阅读宽度",
        description: "开启浅色背景后，避免窗口变宽时反而挤压输入框、表格或批准方式。关闭后恢复原来的背景留白。",
        restart: false,
    },
    #[cfg(feature = "storage")]
    Entry {
        id: "F05",
        default_on: true,
        title: "记住上次页签",
        description: "仅当前窗口记住用量、缓存、性能或设置及滚动位置，不保存输入和筛选。重新启动仍从用量打开。",
        restart: false,
    },
    #[cfg(feature = "storage")]
    Entry {
        id: "F06",
        default_on: true,
        title: "入口状态与窄窗读数",
        description: "主区域未就绪时说明如何重试，窄窗完整显示缓存开销。",
        restart: false,
    },
    #[cfg(feature = "storage")]
    Entry {
        id: "F07",
        default_on: true,
        title: "分项回退筛选",
        description: "按编号或关键词筛选，也可只看非默认项。设置页打开后，在齿轮按钮上按 Enter 定位搜索框；关闭后定位本开关。",
        restart: false,
    },
    #[cfg(feature = "storage")]
    Entry {
        id: "F08",
        default_on: true,
        title: "分项依赖提示",
        description: "已打开的功能受其他设置限制时，说明原因并可定位相关开关。不会代你更改设置。",
        restart: false,
    },
    #[cfg(feature = "storage")]
    Entry {
        id: "F09",
        default_on: true,
        title: "普通设置定位",
        description: "在分项回退搜索框中查找设置名称，直接跳到原来的控件。定位不保存或更改设置。",
        restart: false,
    },
    #[cfg(feature = "storage")]
    Entry {
        id: "F10",
        default_on: true,
        title: "大额未命中占比",
        description: "在缓存诊断中查看单次未命中超过 5 万 Token 的请求，占有明确读数的未命中输入的比例。不改变原有记录方式。",
        restart: false,
    },
];

fn entry(id: &str) -> Res<&'static Entry> {
    CATALOG
        .iter()
        .find(|item| item.id == id)
        .ok_or_else(|| BAD_ID.into())
}
fn state(all: &V, item: &Entry) -> Res<bool> {
    let Some(overrides) = all.get(FIELD) else {
        return Ok(item.default_on);
    };
    let Some(data) = overrides.as_object() else {
        return Err(BAD_STATE.into());
    };
    match data.get(item.id) {
        None => Ok(item.default_on),
        Some(value) => value.as_bool().ok_or_else(|| BAD_STATE.into()),
    }
}
pub(crate) fn configured(all: &V, id: &str) -> Res<bool> {
    state(all, entry(id)?)
}
pub fn enabled(ctx: &App, id: &str) -> bool {
    let read = || configured(&settings::original(ctx)?, id);
    read().unwrap_or(false)
}
fn effect(item: &Entry) -> &'static str {
    match item.id {
        _ if item.restart => "完全退出并重新打开 Studio 后生效。",
        "V01" | "V02" | "V03" | "F04" => "仅用于浅色窗口。",
        "F05" | "F06" => "下次打开 Studio 页时生效。",
        "F07" | "F08" => "当前窗口保存后立即生效，其他窗口下次打开设置时生效。",
        "F09" => "需开启 F07。当前窗口保存后立即生效，其他窗口下次打开设置时生效。",
        "F10" => "下次进入缓存诊断时生效。",
        "B03" => "从下一次读取生效，已发送的内容不改写。",
        "B04" => "下一次压缩、新会话或重新打开会话后生效。",
        "B05" => "下一次任务生效。",
        "B09" => "关闭后下一次调用生效；开启后请新开对话。",
        "B10" => "从下一次修改生效。关闭后恢复原版生效时机。",
        "B11" => "需开启任务记忆和轮内精简。下次任务生效，不删除已有笔记。",
        "B12" => "阶段记录需开启子代理工具、任务记忆和轮内精简。下次任务生效。",
        "B13" => "关闭后不再接受新的长等待；开启后下次任务可用。",
        "B14" => "需开启用量统计、缓存诊断和对应的阶段功能。关闭后保留已有记录，暂停 B20。",
        "B15" => "需开启归档。下次回读生效。",
        "B16" => "需开启归档和预览。下次生成预览时生效。",
        "B17" => "下次判断工具结果时生效。",
        "B18" => "下次评估整理时生效，不依赖反馈调节。",
        "B19" => "需开启归档。下次原生压缩时生效。",
        "B20" => "需开启 B14、用量统计、缓存诊断和路由监测。关闭 B14 时暂停，不更改本开关。",
        "B22" => "下次打开独立后台网页时生效，已打开的会话不受影响。",
        "B23" => "需开启 B17。下次归档新结果时生效。关闭后，超出容量的整批新结果保留全文。",
        "B24" => "需开启 B17、归档和去重。下次读取生效，已发结果和原文回读不变。",
        "B25" => "需开启 B17 和归档。下次执行读取命令时生效，不改变系统或终端编码。",
        "B26" => "需启用工作区阅读、去重和混合或入站归档模式。下次读取生效，与 B03、B24 独立。",
        "B27" => "下一次主任务开始时生效。限制范围只接受用户更改，关闭本项时 B28 暂停。",
        "B28" => "需开启 B27。下一次主任务开始时生效。",
        "B29" => "需开启 F03。下次任务开始后可评；关闭即停止采集，已有统计可在反馈页清空。",
        "B30" => "下次模型请求构建工具列表时生效。不改变可用工具和权限。",
        "B31" => "仅限开启审查的主会话。下次审查生效，不额外调用模型。",
        "B32" => "仅限开启审查的主会话。「直接实现」不申请复核。下次拦截生效，关闭后保留本地保护。",
        _ => "下次打开相关页面时生效。",
    }
}
fn describe(_ctx: &App, all: &V) -> Res<V> {
    let mut items = Vec::with_capacity(CATALOG.len());
    for item in CATALOG {
        let on = state(all, item)?;
        #[cfg(feature = "storage")]
        let on = on && (item.id != "V01" || crate::appearance::available(_ctx, all));
        items.push(json!({
            "id":item.id, "title":item.title, "description":item.description,
            "restart":item.restart, "enabled":on,"defaultEnabled":item.default_on,"effect":effect(item)
        }));
    }
    Ok(json!({"items":items,"recovery":RECOVERY}))
}
pub fn list(ctx: &App) -> Res<V> {
    describe(ctx, &settings::original(ctx)?)
}
// 仅设置页需要隐藏配置的生效条件。与分项状态只取同一份快照，不输出原配置或额外权限。
pub(crate) fn page_data(ctx: &App) -> Res<V> {
    let all = settings::original(ctx)?;
    let mut data = describe(ctx, &all)?;
    let mode = all["mode"].as_str();
    data["conditions"] = json!({
        "archive": all["mode"] != "off",
        "ingress": all.get("mode").is_none() || matches!(mode, Some("hybrid" | "penro")),
        "explicitMode": matches!(mode, Some("hybrid" | "penro" | "classic" | "off")),
        "midTurn": all.get("midTurn").is_none_or(|v| v == true),
        // 引擎需要用量记录被明确开启。普通控件兼容缺省值，不是写入成功的证据。
        "usageRecorded": all["usageStats"] == true
    });
    Ok(data)
}
pub(crate) fn assign(all: &mut V, id: &str, on: bool) -> Res<()> {
    let item = entry(id)?;
    // 完整校验所有已知项后再写入，不覆盖未知版本的配置。
    for known in CATALOG {
        state(all, known)?;
    }
    if state(all, item)? == on {
        return Ok(());
    }
    if on == item.default_on {
        let flags = all[FIELD].as_object_mut().ok_or(BAD_STATE)?;
        flags.remove(id);
        if flags.is_empty() {
            all.as_object_mut().ok_or(BAD_STATE)?.remove(FIELD);
        }
    } else {
        all[FIELD][id] = V::Bool(on);
    }
    Ok(())
}
pub(crate) fn change(ctx: &App, id: &str, on: bool) -> Res<V> {
    let item = entry(id)?;
    let bytes = settings::edit(ctx, |all| {
        #[cfg(feature = "storage")]
        if id == "V01" && on {
            crate::appearance::validate(ctx, all)?;
        }
        assign(all, id, on)
    })?;
    let all = parse_json(&bytes)?;
    #[cfg(feature = "storage")]
    if matches!(id, "B29" | "F03") {
        // 已保存的关闭选择必须立即生效。历史统计不可用时，不能让关开关也失败。
        crate::feedback::expire_tickets(ctx);
    }
    let mut result = describe(ctx, &all)?;
    #[cfg(feature = "storage")]
    if matches!(id, "V02" | "V03" | "F04") {
        // 已载入的窗口只更新数值和遮罩，不重复读取、发送和解码整张本机显示图。
        result = crate::appearance::controls(&all, result)?;
    }
    let action = if on { "已启用" } else { "已关闭" };
    let effect = effect(item);
    result["notice"] = json!(format!("{id} {}{action}。{effect}", item.title));
    Ok(result)
}
pub(crate) fn sidebar(ctx: &App, args: &V) -> Res<V> {
    if !args.as_object().is_some_and(|data| data.len() == 2) {
        return Err("请指定一个迭代编号和开关状态。".into());
    }
    let id = args["id"].as_str().ok_or(BAD_ID)?;
    let on = args["enabled"].as_bool().ok_or("开关状态无效。")?;
    change(ctx, id, on)
}
pub fn cli(ctx: &App, args: &[String]) -> Res<V> {
    match args {
        [action] if action == "list" => list(ctx),
        [action, id] if matches!(action.as_str(), "on" | "off") => change(ctx, id, action == "on"),
        _ => Err(HELP.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn fixture() -> (tempfile::TempDir, App) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_owned();
        let app = App {
            root: root.clone(),
            home: root.clone(),
            sqlite: root.clone(),
            local: root.clone(),
            store: root,
        };
        fs::write(app.prefs(),br#"{"custom":[2,1],"performanceMode":"light","studioRevisions":{"Z01":{"choice":"unknown"}}}"#).unwrap();
        (temp, app)
    }
    #[test]
    fn switches_are_independent_and_can_restore_the_sidebar_without_a_window() {
        let (_temp, app) = fixture();
        let before = settings::original(&app).unwrap();
        for id in ["F01", "B01", "F02"] {
            assert!(enabled(&app, id));
            sidebar(&app, &json!({"id":id,"enabled":false})).unwrap();
            assert!(!enabled(&app, id));
            let bytes = fs::read(app.prefs()).unwrap();
            cli(&app, &["off".to_owned(), id.to_owned()]).unwrap();
            assert_eq!(fs::read(app.prefs()).unwrap(), bytes);
        }
        settings::change(&app, &json!({"set":{"quotaFloor":22}})).unwrap();
        for (step, id) in ["F01", "F02", "B01"].iter().enumerate() {
            cli(&app, &["on".to_owned(), id.to_string()]).unwrap();
            assert!(enabled(&app, id));
            assert_eq!(enabled(&app, "B01"), step == 2);
        }
        let mut after = settings::original(&app).unwrap();
        assert_eq!(
            after.as_object_mut().unwrap().remove("quotaFloor").unwrap(),
            22
        );
        assert_eq!(after, before);
    }
    #[test]
    #[cfg(feature = "storage")]
    fn page_conditions_are_private_and_never_enable_missing_recording() {
        let (_temp, app) = fixture();
        for (raw, archive, ingress, explicit, mid_turn, usage) in [
            (json!({}), true, true, false, true, false),
            (json!({"mode":"hybrid","midTurn":false,"usageStats":true}), true, true, true, false, true),
            (json!({"mode":"penro","usageStats":false}), true, true, true, true, false),
            (json!({"mode":"off"}), false, false, true, true, false),
            (json!({"mode":"classic"}), true, false, true, true, false),
            (json!({"mode":null,"usageStats":"true","midTurn":null}), true, false, false, false, false),
        ] {
            let mut input = raw;
            input["other"] = json!("测试数据不得进入设置页");
            fs::write(app.prefs(), input.to_string()).unwrap();
            let shown = page_data(&app).unwrap();
            assert_eq!(shown["conditions"], json!({
                "archive":archive, "ingress":ingress, "explicitMode":explicit,
                "midTurn":mid_turn, "usageRecorded":usage
            }));
            assert!(!shown.to_string().contains("测试数据不得进入设置页"));
            assert!(list(&app).unwrap().get("conditions").is_none());
            assert!(change(&app, "F08", false).unwrap().get("conditions").is_none());
            change(&app, "F08", true).unwrap();
            assert_eq!(settings::original(&app).unwrap(), input);
        }
    }
    #[test]
    fn review_extensions_require_explicit_true_in_new_and_existing_settings() {
        let (_temp, app) = fixture();
        for initial in [
            json!({}),
            json!({"studioRevisions":{"B29":true,"Z01":{"choice":"unknown"}}}),
        ] {
            fs::write(app.prefs(), initial.to_string()).unwrap();
            for id in ["B31", "B32"] {
                assert!(!enabled(&app, id));
                change(&app, id, true).unwrap();
                let mut expected = initial.clone();
                expected[FIELD][id] = json!(true);
                assert_eq!(settings::original(&app).unwrap(), expected);
                assert!(enabled(&app, id));
                change(&app, id, false).unwrap();
                assert_eq!(settings::original(&app).unwrap(), initial);
            }
        }
        for id in ["B31", "B32"] {
            let mut raw = json!({"studioRevisions":{"B31":false,"B32":false}});
            assert!(!configured(&raw, id).unwrap());
            for invalid in [json!("true"), json!(1), V::Null, json!({})] {
                raw[FIELD][id] = invalid;
                fs::write(app.prefs(), raw.to_string()).unwrap();
                assert!(!enabled(&app, id));
                assert!(list(&app).is_err());
                assert!(change(&app, id, true).is_err());
                assert_eq!(fs::read_to_string(app.prefs()).unwrap(), raw.to_string());
            }
        }
    }
    #[test]
    #[cfg(feature = "storage")]
    fn settings_updates_keep_confirmation_and_return_the_feedback_entry_locally() {
        let (_temp, app) = fixture();
        let update = |id: &str, enabled: bool| {
            crate::operations::sidebar_call(
                &app,
                "studio_revision",
                &json!({"id":id,"enabled":enabled}),
            )
            .unwrap()
        };
        let controls = || crate::page::revision_controls(&app);
        assert!(controls().contains("&quot;confirm&quot;:[&quot;关闭左侧的 Studio 入口"));
        assert!(update("F01", false).get("feedbackEntry").is_none());
        assert!(controls().contains("&quot;confirmOff&quot;:[&quot;关闭左侧的 Studio 入口"));
        assert_eq!(update("F03", false)["feedbackEntry"], "");
        let shown = update("F03", true);
        assert_eq!(shown["feedbackEntry"], crate::page::feedback_entry(false));
        assert_eq!(shown["items"].as_array().unwrap().len(), 44);
        let html = controls();
        for id in [
            "B14", "B15", "B16", "B17", "B18", "B19", "B20", "B21", "B22", "B23", "B24",
            "B25", "B26", "B27", "B28", "B29", "B30", "B31", "B32", "F07", "F08", "F09", "F10",
        ] {
            assert_eq!(html.matches(&format!(r#"id="revision-{id}""#)).count(), 1);
            assert!(html.contains(&format!("{id} · {}", entry(id).unwrap().title)));
        }
        let before = settings::original(&app).unwrap();
        update("B30", false);
        assert_eq!(settings::original(&app).unwrap()[FIELD]["B30"], false);
        assert!(!enabled(&app, "B29"));
        update("B30", true);
        assert_eq!(settings::original(&app).unwrap(), before);
        for (id, other) in [("B31", "B32"), ("B32", "B31")] {
            assert!(html.contains(&format!(r#"data-revision="{id}" data-default="false""#)));
            assert!(!enabled(&app, id));
            update(id, true);
            assert!(enabled(&app, id));
            assert!(!enabled(&app, other));
            assert!(!enabled(&app, "B29"));
            assert!(enabled(&app, "B27") && enabled(&app, "B28"));
            update(id, false);
            assert_eq!(settings::original(&app).unwrap(), before);
        }
        update("B14", false);
        assert!(enabled(&app, "B20"));
        assert!(!enabled(&app, "B14"));
        update("B14", true);
        assert!(enabled(&app, "B21"));
        update("B21", false);
        assert!(!enabled(&app, "B21"));
        assert!(enabled(&app, "B20"));
        update("B21", true);
        assert!(!enabled(&app, "F01"));
        assert!(enabled(&app, "F03"));
    }
    #[test]
    fn invalid_or_busy_settings_are_not_rewritten() {
        let (_temp, app) = fixture();
        let original = fs::read(app.prefs()).unwrap();
        for args in [
            json!({"id":"F01","enabled":true,"key":1}),
            json!({"id":"F01","enabled":1}),
            json!({"id":"../F01","enabled":true}),
            json!({"id":"F99","enabled":false}),
        ] {
            assert!(sidebar(&app, &args).is_err());
        }
        assert!(
            crate::operations::call(
                &app,
                "studio_revision",
                &json!({"id":"F01","enabled":false})
            )
            .is_err()
        );
        assert!(settings::change(&app, &json!({"set":{"studioRevisions":{"F01":false}}})).is_err());
        let lock = crate::file_lock(&app.root.join(".studio-settings.lock")).unwrap();
        assert!(change(&app, "F01", false).is_err());
        drop(lock);
        assert_eq!(fs::read(app.prefs()).unwrap(), original);
        for bad in [
            r#"{"studioRevisions":null}"#,
            r#"{"studioRevisions":{"B01":"0"}}"#,
            "[]",
        ] {
            fs::write(app.prefs(), bad).unwrap();
            assert!(list(&app).is_err());
            assert!(change(&app, "F01", false).is_err());
            assert_eq!(fs::read_to_string(app.prefs()).unwrap(), bad);
        }
    }
}
