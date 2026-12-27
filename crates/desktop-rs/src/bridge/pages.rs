//! 原生设置页和诊断页。共用本机服务的计量、配置校验和更新路径。
use super::*;
use codex_studio_runtime::{VERSION, history::local_time, performance::Snapshot};

fn row(title: impl Into<String>, detail: impl Into<String>, buttons: Vec<Button>) -> Row {
    Row {
        title: title.into(),
        detail: detail.into(),
        buttons,
        ..Default::default()
    }
}
fn action(title: impl Into<String>, detail: impl Into<String>, command: impl Into<String>) -> Row {
    Row {
        title: title.into(),
        detail: detail.into(),
        command: command.into(),
        ..Default::default()
    }
}
fn choice(text: &str, command: impl Into<String>, selected: bool) -> Button {
    Button {
        label: text.to_string(),
        command: command.into(),
        selected,
        ..Default::default()
    }
}
fn key_text(key: &str) -> &str {
    match key {
        "full" => "完整",
        "balanced" => "均衡",
        "light" => "轻量",
        "none" => "不设对照",
        "low" => "低",
        "medium" => "中",
        "high" => "高",
        "xhigh" => "极高",
        other => other,
    }
}
fn mb(value: u64) -> String {
    format!("{:.1} MiB", value as f64 / 1048576.)
}
fn ms(n: Option<u64>) -> String {
    n.map(|n| format!("{n} ms")).unwrap_or_else(|| "—".into())
}
fn count(v: &V) -> String {
    if let Some(n) = v.as_i64() {
        n.to_string()
    } else if let Some(n) = v.as_f64() {
        format!("{n:.2}")
    } else {
        "—".into()
    }
}
fn fields(item: &V) -> String {
    item.as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| {
            if v.is_number() {
                Some(format!("{k} {}", count(v)))
            } else if let Some(s) = v.as_str().filter(|s| !s.is_empty()) {
                Some(format!("{k} {}", app::text(s, 130)))
            } else {
                None
            }
        })
        .take(16)
        .collect::<Vec<_>>()
        .join("   ·   ")
}
fn items(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn setting(config: &V, k: &str) -> Row {
    let spec = &settings::PREFS["schema"]["properties"][k];
    let val = &config[k];
    let buttons = match string(&spec["type"]) {
        "boolean" => vec![choice(
            if flag(val) { "已开启" } else { "已关闭" },
            format!("toggle:{k}"),
            flag(val),
        )],
        "integer" => vec![Button::new(count(val), format!("number:{k}"))],
        _ => items(&spec["enum"])
            .iter()
            .map(|v| {
                choice(
                    key_text(string(v)),
                    format!("set:{k}:{}", string(v)),
                    val == v,
                )
            })
            .collect(),
    };
    row(
        string(&spec["title"]),
        string(&spec["description"]),
        buttons,
    )
}
fn resources(out: &mut Sheet, snap: &Snapshot, cfg: &V, cpu_chart: bool) {
    let mut rows = vec![
        setting(cfg, "performanceMode"),
        setting(cfg, "performanceHistory"),
    ];
    let s = &snap.latest;
    if cfg["performanceHistory"] == true && s.at > 0 {
        let metric = |v: &codex_studio_runtime::performance::Usage| {
            format!(
                "{} · 提交量 {} · {} 个进程",
                mb(v.private),
                mb(v.committed),
                v.count
            )
        };
        let cpu = s
            .cpu
            .map(|c| format!("{c:.2}%"))
            .unwrap_or_else(|| "等待第二个样本".into());
        let name = if cpu_chart {
            "CPU 占整机比例（%）"
        } else if s.approx {
            "工作集估计（MiB）"
        } else {
            "专用工作集（MiB）"
        };
        let (start, end) = (snap.trend.first().map_or(s.at, |r| r.0), s.at);
        let span = end.saturating_sub(start).min(3600_000) / 1000;
        out.subtitle = format!(
            "{} · {name} · {} 分 {} 秒 · 空白表示缺样",
            local_time(s.at),
            span / 60,
            span % 60
        );
        // 同一十秒格合并刷新。后台采样较稀疏，短间隔保留上一个读数，真正的空窗断开。
        let mut prev: Option<(i64, f32)> = None;
        for (at, n, pct) in &snap.trend {
            let bucket = at.div_euclid(10_000);
            if let Some((p, v)) = prev {
                let gap = bucket.saturating_sub(p).min(360);
                for _ in 1..gap {
                    out.points.push(if gap > 7 { f32::NAN } else { v })
                }
            }
            let point = if cpu_chart {
                pct.map_or(f32::NAN, |p| p as f32)
            } else {
                *n as f32 / 1048576.
            };
            out.points.push(point);
            prev = Some((bucket, point));
        }
        rows.insert(
            0,
            row(
                if s.hidden {
                    "当前安装 · 已最小化"
                } else {
                    "当前安装"
                },
                format!("{} · CPU 占整机 {cpu}", metric(&s.total)),
                vec![
                    choice("内存", "chart-memory", !cpu_chart),
                    choice("CPU", "chart-cpu", cpu_chart),
                ],
            ),
        );
        rows.insert(1,row("内存分布",format!("Rust 界面 {}    ·    固定引擎 {}\n工具进程 {}    ·    扩展服务 {}\n官方组件 {}    ·    系统剩余 {}",
            mb(s.rust.private),mb(s.engine.private),mb(s.tools.private),mb(s.services.private),mb(s.official.private),mb(s.available)),vec![]));
        let t = &snap.timing;
        rows.insert(2,row("速度",format!("窗口首帧 {}   ·   服务就绪 {}   ·   历史加载 {}\n服务受理 {}   ·   从发送到首段正文 {}",
            ms(t.frame),ms(t.connected),ms(t.history),ms(t.accepted),ms(t.first_text)),vec![]));
        rows.insert(
            3,
            row(
                "按需加载",
                format!(
                    "最近一页 {} 条，本次延后展开 {} 项。",
                    t.history_items
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "—".into()),
                    t.saved_calls
                ),
                vec![],
            ),
        );
        if let Some(at) = t.trimmed_at {
            rows.push(row(
                "上次空闲整理",
                format!(
                    "{} · 工作集当时减少 {}，不代表提交量持续下降。",
                    local_time(at),
                    mb(t.released.unwrap_or(0))
                ),
                vec![],
            ));
        }
    } else {
        out.subtitle = if cfg["performanceHistory"] == true {
            "正在收集本机样本。"
        } else {
            "性能趋势已关闭。不会记录聊天、账号或文件路径。"
        }
        .into();
    }
    for key in ["lazyHistory", "recycleTools", "reduceIdleMemory"] {
        rows.push(setting(cfg, key))
    }
    rows.push(row(
        "整理空闲资源",
        "立即释放查询缓存；5 分钟内最小化后，在没有运行任务、录音或提问时整理窗口工作集。",
        vec![Button::new("准备整理", "trim")],
    ));
    out.rows = rows;
}
impl Host {
    pub(super) fn sheet(&self) -> Option<Sheet> {
        if self.page.is_empty() {
            return None;
        }
        let s = &self.core;
        let mut out = Sheet::default();
        let data = &self.dynamic;
        let cfg = &self.config;
        let mut waiting = false;
        let title = match self.page.as_str() {
            "settings" => {
                out.subtitle =
                    format!("Codex Studio {VERSION}  ·  Rust / DirectWrite  ·  Codex 0.177.4");
                out.rows.push(row(
                    "外观",
                    "选择明暗主题",
                    ["system", "light", "dark"]
                        .iter()
                        .zip(["跟随系统", "浅色", "深色"])
                        .map(|(k, label)| {
                            choice(
                                label,
                                format!("theme:{k}"),
                                s.preferences.theme == *k
                                    || *k == "system" && s.preferences.theme.is_empty(),
                            )
                        })
                        .collect(),
                ));
                out.rows.push(row(
                    "聊天",
                    first_choice(&s.profile.name, &s.profile.provider),
                    vec![
                        Button::new("额度", "quota"),
                        Button::new("听写", "voice"),
                        Button::new("刷新", "refresh"),
                    ],
                ));
                out.rows.push(row(
                    "Studio 统计",
                    "用量、前缀复用与路由信号使用本地记录。",
                    vec![
                        Button::new("用量", "usage"),
                        Button::new("缓存", "cache"),
                        Button::new("路由", "routes"),
                    ],
                ));
                out.rows.push(row(
                    "工作区",
                    "定位文件、继续历史任务或管理后台授权。",
                    vec![
                        Button::new("查文件", "workspace-search"),
                        Button::new("接续", "tasks"),
                        Button::new("电脑操作", "computer"),
                    ],
                ));
                for (n, section) in items(&settings::PREFS["layout"]).iter().enumerate() {
                    let helpers = items(&section["items"])
                        .iter()
                        .filter_map(|item| item["property"].as_str())
                        .take(3)
                        .map(|name| string(&settings::PREFS["schema"]["properties"][name]["title"]))
                        .collect::<Vec<_>>()
                        .join(" · ");
                    out.rows.push(action(
                        string(&section["title"]),
                        helpers,
                        format!("group:{n}"),
                    ));
                }
                out.rows.push(row(
                    "完整官方窗口",
                    "按需打开当前会话和官方专属功能，包括账号登录、连接器与平台提供的服务。",
                    vec![Button::new("打开官方窗口", "official")],
                ));
                out.rows.push(row(
                    "版本与维护",
                    first_choice(
                        &s.update_text,
                        "Studio 从 GitHub 更新；官方桌面组件单独同步。",
                    ),
                    vec![
                        Button::new("管理", "updates"),
                        Button::new("检查更新", "check"),
                    ],
                ));
                out.rows.push(row(
                    "本机维护",
                    "移除加速索引，保留用量、聊天和工具归档。",
                    vec![Button::new("清理索引", "clear-index")],
                ));
                "设置".into()
            }
            "performance" => {
                let snap = s
                    .timeline
                    .recorder
                    .as_ref()
                    .map(|v| v.snapshot())
                    .unwrap_or_default();
                resources(&mut out, &snap, cfg, self.cpu_chart);
                "性能与资源".into()
            }
            "swarm" => {
                out.subtitle = "同一任务独立协作 · 同级共享 · 主代理跨层协调".into();
                out.rows.push(row("默认同时运行 10 个子代理","主代理不占这 10 个名额。子代理默认不能继续派生。没有固定迭代轮数，仍受服务端配额与用户停止指令约束。",vec![Button::new("设置本次任务","swarm-set")]));
                out.rows.push(row("仅对当前任务授权","设置会把一行指令放入草稿，确认发送才生效。也可以把 [蜂群 并发=16 嵌套=允许] 写在第一行。共享内容不能授予权限。",vec![]));
                out.rows.push(setting(cfg, "agentSwarm"));
                if let Some(p) = s.timeline.pulse.get(&s.selected.id) {
                    let status = if s.working() {
                        "当前任务"
                    } else {
                        "上次任务"
                    };
                    let limit = p["requested"]
                        .as_u64()
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "默认".into());
                    out.rows.push(row(status,format!("申请并发 {limit}   ·   嵌套 {}\n参与共享 {}   ·   已认领 {}   ·   完成 {}   ·   阻塞 {}\n变更序号 {}",
                        if flag(&p["nested"]){"已授权"}else{"关闭"},count(&p["peers"]),count(&p["claimed"]),count(&p["done"]),count(&p["blocked"]),count(&p["revision"])),vec![]));
                } else {
                    out.rows.push(row(
                        "本窗口尚无蜂群活动",
                        "任务启动后显示聚合数量，不向其他会话暴露工作板正文。",
                        vec![],
                    ))
                }
                out.rows.push(row("任务认领与交接","同伴可发布和读取简报，独占认领一个主题，主动报告阻塞，交付或释放。认领 30 分钟过期，任务结束后工作板销毁。",vec![]));
                for k in ["subagentTools", "briefAgentReports", "scopedAgents"] {
                    out.rows.push(setting(cfg, k))
                }
                "蜂群".into()
            }
            "voice" => {
                out.subtitle = "按 Ctrl+Shift+D 开始或结束听写。前台失焦时停止录音。".into();
                for (k, name, desc) in [
                    (
                        "stream",
                        "Codex 流式听写",
                        "边说边出字，使用当前账号支持的听写服务。",
                    ),
                    ("once", "Codex 整段转写", "停止录音后一次性转写。"),
                    ("local", "Windows 离线", "使用已安装的本机语音组件。"),
                ] {
                    out.rows.push(row(
                        name,
                        desc,
                        vec![choice(
                            "使用",
                            format!("dictation:{k}"),
                            s.preferences.voice == k
                                || s.preferences.voice.is_empty() && k == "stream",
                        )],
                    ))
                }
                "听写".into()
            }
            "quota" => {
                out.subtitle = if s.cloud() {
                    first_choice(&s.profile.plan, "订阅额度")
                } else {
                    "API 或未登录模式不显示订阅额度和 Dot。".into()
                };
                for q in &s.profile.quota {
                    let until = if q.reset > 0 {
                        local_time(q.reset.saturating_mul(1000))
                    } else {
                        "待更新".into()
                    };
                    out.rows.push(row(
                        format!("剩余 {:.0}%", q.remain),
                        format!("统计周期 {} 分钟 · 重置 {until}", q.minutes),
                        vec![],
                    ))
                }
                out.rows.push(row(
                    "账号",
                    first_choice(&s.profile.name, &s.profile.provider),
                    vec![
                        Button::new("刷新额度", "quota"),
                        Button::new("管理账号", "official"),
                    ],
                ));
                "额度".into()
            }
            "git" => {
                out.subtitle = s.selected.cwd.clone();
                out.rows.push(row(
                    "当前工作区",
                    first_choice(
                        &s.current().map(|t| t.branch.clone()).unwrap_or_default(),
                        "Git 状态和文件差异",
                    ),
                    vec![
                        Button::new("刷新", "diff"),
                        Button::new("打开目录", "open-folder"),
                        Button::new("终端", "terminal"),
                    ],
                ));
                for lines in s.vcs.lines().take(1500).collect::<Vec<_>>().chunks(24) {
                    out.rows
                        .push(row("", app::text(&lines.join("\n"), 3000), vec![]))
                }
                if s.vcs.lines().count() > 1500 {
                    out.rows.push(action(
                        "查看完整变更",
                        "当前预览展示前 1,500 行。",
                        "official",
                    ))
                }
                "Git".into()
            }
            "plugins" | "skills" => {
                let skills = self.page == "skills";
                out.subtitle = if skills {
                    "选择技能以加入当前输入框。"
                } else {
                    "显示当前服务的插件。需要账号授权的操作可在完整窗口完成。"
                }
                .into();
                out.rows.push(action(
                    "管理技能与插件",
                    "在官方窗口查看、安装和配置。",
                    "official",
                ));
                for (n, e) in s.extensions.iter().enumerate().take(300) {
                    let caption = if e.enabled {
                        "已启用"
                    } else if e.installed {
                        "已安装"
                    } else {
                        "可选"
                    };
                    let buttons = if skills && e.enabled {
                        vec![Button::new("使用", format!("skill:{n}"))]
                    } else {
                        vec![]
                    };
                    out.rows
                        .push(row(&e.name, format!("{caption}   {}", e.note), buttons))
                }
                if skills {
                    "技能".into()
                } else {
                    "插件".into()
                }
            }
            "archived" => {
                out.subtitle = if s.searching {
                    "正在查询…"
                } else {
                    "仅显示已归档会话，恢复后不删除原始记录。"
                }
                .into();
                for h in &s.hits {
                    out.rows.push(row(
                        &h.title,
                        &h.target.cwd,
                        vec![Button::new("恢复", format!("unarchive:{}", h.target.id))],
                    ))
                }
                "已归档的对话".into()
            }
            "workspace" => {
                waiting = true;
                out.rows.push(action(
                    "重新搜索",
                    "结果仅显示相对路径。点击添加到当前草稿。",
                    "workspace-search",
                ));
                for (n, v) in items(&data["items"]).iter().enumerate() {
                    out.rows
                        .push(action(string(v), "加入草稿", format!("attach-found:{n}")));
                }
                if flag(&data["partial"]) {
                    out.rows.push(row(
                        "已限制查找范围",
                        "缩短目录范围或输入更具体的文件名。",
                        vec![],
                    ))
                }
                "工作区文件".into()
            }
            "usage" => {
                waiting = true;
                out.rows.push(row(
                    "时间范围",
                    "用量按真实上报结果统计，不是账单。",
                    [
                        ("今天", "today"),
                        ("昨天", "yesterday"),
                        ("7 天", "week"),
                        ("30 天", "month"),
                    ]
                    .iter()
                    .map(|(a, b)| choice(a, format!("period:{b}"), *b == self.stats_filter))
                    .collect(),
                ));
                out.rows.push(row(
                    "显示",
                    "选择分组以查看明细。",
                    [
                        ("总览", "overview"),
                        ("缓存异常", "issues"),
                        ("按模型", "models"),
                        ("按会话", "threads"),
                        ("子代理", "agents"),
                        ("单次请求", "requests"),
                    ]
                    .iter()
                    .map(|(a, b)| choice(a, format!("grouping:{b}"), *b == self.stats_view))
                    .collect(),
                ));
                if let Some(total) = data.get("总计") {
                    out.rows.push(row("总计", fields(total), vec![]))
                }
                if let Some(report) = data.as_object() {
                    for (k, v) in report {
                        if v.is_object()
                            && k != "总计"
                            && k.chars().next().is_some_and(|c| !c.is_ascii())
                        {
                            let detail = fields(v);
                            if !detail.is_empty() {
                                out.rows.push(row(k, detail, vec![]))
                            }
                        }
                        if v.is_array() && k.chars().next().is_some_and(|c| !c.is_ascii()) {
                            for rec in items(v).iter().take(25) {
                                let desc = fields(rec);
                                if !desc.is_empty() {
                                    out.rows.push(row(k, desc, vec![]))
                                }
                            }
                        }
                    }
                }
                "用量与缓存".into()
            }
            "routes" => {
                waiting = true;
                let q = &data["report"];
                let total = &q["all"];
                out.subtitle = "24 小时 · 型号标识不同占比（%） · 空白为没有可核对的读数".into();
                out.points = items(&q["buckets"])
                    .iter()
                    .map(|v| v["pct"].as_f64().map(|n| n as f32).unwrap_or(f32::NAN))
                    .collect();
                out.rows.push(row(
                    "模型路由",
                    format!(
                        "可核对 {} · 标识不同 {} · 疑似降档 {} · 首字中位数 {}",
                        count(&total["known"]),
                        count(&total["mismatch"]),
                        count(&total["lower"]),
                        ms(total["answer"]["median"].as_u64())
                    ),
                    vec![Button::new("核对本机记录", "scan")],
                ));
                for v in items(&q["models"]) {
                    out.rows.push(row(string(&v["label"]), fields(v), vec![]))
                }
                out.rows.push(action(
                    "检测设置",
                    "按需调整自动检测和用量保护。",
                    "group:1",
                ));
                "路由检测".into()
            }
            "tasks" => {
                waiting = true;
                for e in items(&data["items"]) {
                    let id = string(&e["thread"]);
                    out.rows.push(row(
                        string(&e["title"]),
                        format!("上次输入 {} Token", count(&e["hint"]["input"])),
                        vec![
                            Button::new("精简预览", format!("preview:{id}")),
                            Button::new("打开", format!("open-task:{id}")),
                        ],
                    ))
                }
                "接续任务".into()
            }
            "preview" => {
                waiting = true;
                if data["thread"].is_string() {
                    out.rows.push(row(
                        "预览",
                        string(&data["note"]),
                        vec![
                            Button::new("继续为新会话", "continue:current"),
                            Button::new(
                                "完整打开",
                                format!("open-task:{}", string(&data["thread"])),
                            ),
                        ],
                    ))
                }
                "续接预览".into()
            }
            "updates" => {
                waiting = true;
                out.rows.push(row(
                    format!("Studio {VERSION}"),
                    format!(
                        "最近检查：{} · 官方组件：{}",
                        first_choice(string(&data["latest"]), "无记录"),
                        first_choice(string(&data["official"]), "未读取")
                    ),
                    vec![
                        Button::new("检查更新", "check"),
                        Button::new("备份", "snapshots"),
                    ],
                ));
                out.rows.push(row(
                    "官方兼容组件",
                    first_choice(&s.update_text, "使用 OpenAI 官方直链独立验签。"),
                    vec![
                        Button::new("检查组件", "official-check"),
                        Button::new("回退组件", "restore"),
                    ],
                ));
                if let Some(v) = data["previous"].as_str() {
                    out.rows
                        .push(action("回退到上一版", v, format!("restore-build:{v}")))
                }
                if flag(&data["job"]["busy"]) {
                    out.rows.push(action(
                        "取消等待",
                        "尚未进入安装阶段才可取消。",
                        format!("cancel-job:{}", string(&data["job"]["id"])),
                    ))
                }
                "更新和备份".into()
            }
            "snapshots" | "verify" => {
                waiting = true;
                if self.page == "verify" && data.is_object() && data["problem"].is_null() {
                    out.rows
                        .push(row("快照核验通过", "已核对备份完整性。", vec![]))
                }
                for item in items(&data["items"]) {
                    let id = string(&item["id"]);
                    out.rows.push(row(
                        string(&item["version"]),
                        format!(
                            "{} 个文件 · 新增 {}",
                            count(&item["count"]),
                            mb(item["newBytes"].as_u64().unwrap_or(0))
                        ),
                        vec![
                            Button::new("核验", format!("verify:{id}")),
                            Button::new("导出", format!("export:{id}")),
                        ],
                    ));
                }
                "备份快照".into()
            }
            "computer" => {
                waiting = true;
                let mode = if flag(&data["paused"]) {
                    "resume"
                } else {
                    "pause"
                };
                out.rows.push(row(
                    "后台操作",
                    format!(
                        "独立网页 {} · 窗口授权：{}",
                        count(&data["web"]),
                        if data["grant"].is_object() {
                            "有效"
                        } else {
                            "无"
                        }
                    ),
                    vec![
                        Button::new(
                            if mode == "resume" { "恢复" } else { "暂停" },
                            format!("control:{mode}"),
                        ),
                        Button::new("撤销", "control:revoke"),
                        Button::new("刷新", "computer"),
                    ],
                ));
                for x in items(&data["requests"]) {
                    let code = string(&x["code"]);
                    out.rows.push(action(
                        format!("请求码 {code}"),
                        "点击后选择要授权的窗口。",
                        format!("choose-window:{code}"),
                    ));
                }
                for (i, x) in items(&data["options"]).iter().enumerate() {
                    out.rows.push(row(
                        string(&x["title"]),
                        string(&x["program"]),
                        vec![
                            Button::new("只读", format!("bind:{i}:ro")),
                            Button::new("交互", format!("bind:{i}:rw")),
                        ],
                    ));
                }
                for k in ["quietComputer", "backgroundWeb", "backgroundControls"] {
                    out.rows.push(setting(cfg, k))
                }
                "电脑操作".into()
            }
            page if page.starts_with("folders:") => {
                let id = &page[8..];
                if let Some(project) = s.projects.iter().find(|p| p.id == id) {
                    for (n, path) in project.roots.iter().enumerate() {
                        out.rows.push(action(
                            path,
                            "在此文件夹开始新会话",
                            format!("folder:{id}:{n}"),
                        ))
                    }
                }
                "选择工作目录".into()
            }
            page if page.starts_with("group:") => {
                let idx = page[6..].parse::<usize>().ok()?;
                let group = settings::PREFS["layout"].get(idx)?;
                let title = string(&group["title"]);
                out.rows
                    .push(action("‹ 所有设置", "修改后自动保存。", "settings"));
                for item in items(&group["items"]) {
                    if let Some(k) = item["property"].as_str() {
                        out.rows.push(setting(cfg, k))
                    }
                    if let Some(tool) = item["tool"].as_str() {
                        let target = match tool {
                            "studio_routes" => "routes",
                            "studio_cache" => "cache",
                            "studio_resume" => "tasks",
                            "studio_computer" => "computer",
                            "studio_performance" => "resources",
                            "studio_updates" => "updates",
                            _ => "usage",
                        };
                        out.rows
                            .push(action("查看详情", string(&item["description"]), target))
                    }
                }
                title.to_owned()
            }
            _ => return None,
        };
        out.title = title;
        if waiting && data.is_null() {
            out.rows.push(row("正在读取…", "", vec![]))
        }
        if let Some(reason) = data["problem"].as_str() {
            out.rows.insert(0, row("未能读取", reason, vec![]))
        }
        if out.rows.is_empty() {
            out.rows.push(row("暂无记录", "", vec![]))
        }
        Some(out)
    }
}
