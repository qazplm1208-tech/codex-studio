//! 原生弹层和确认表单。只有明确点击批准才发肯定答复，关闭弹层不会授予权限。
use crate::app::{self, Job, Modal, Studio};
use crate::icons::{self, Icon, icon, large_button};
use crate::protocol::command_word as word;
use crate::view::{Color, access_name, effort_name, short, speed_name, strong, time_ago};
use eframe::egui::{
    self, Align, Align2, Button, Color32, Context, CornerRadius, Frame, Id, Layout, Margin,
    RichText, ScrollArea, Sense, Stroke, TextEdit, ThemePreference, Ui, ViewportCommand, pos2,
    vec2,
};
use serde_json::json;
use std::path::Path;

fn group(ui: &mut Ui, label: &str) {
    ui.add_space(8.);
    ui.label(RichText::new(label).size(12.5).weak());
    ui.add_space(2.);
}
fn action(ui: &mut Ui, title: &str, text: &str) -> bool {
    let mut click = false;
    ui.horizontal(|ui| {
        ui.label(title);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            click = ui.button(text).clicked()
        });
    });
    click
}
fn highlighted(ui: &mut Ui, label: &str, warning: bool) -> bool {
    let bg = if warning {
        Color32::from_rgb(172, 72, 28)
    } else {
        Color32::from_rgb(42, 102, 204)
    };
    ui.add(
        Button::new(RichText::new(label).color(Color32::WHITE))
            .fill(bg)
            .min_size(vec2(86., 32.)),
    )
    .clicked()
}
fn choose(ui: &mut Ui, choices: &[(&str, &str)], selected: &str) -> Option<String> {
    let mut next = None;
    ui.horizontal_wrapped(|ui| {
        for &(k, name) in choices {
            if ui.selectable_label(k == selected, name).clicked() {
                next = Some(k.to_string());
            }
        }
    });
    next
}
impl Studio {
    pub fn apply_theme(&mut self) {
        self.ctx.set_theme(match self.preferences.theme.as_str() {
            "dark" => ThemePreference::Dark,
            "light" => ThemePreference::Light,
            _ => ThemePreference::System,
        });
    }
    fn settings(&mut self, ui: &mut Ui) {
        let label = if self.profile.name.is_empty() {
            "Codex".to_owned()
        } else {
            self.profile.name.clone()
        };
        ui.horizontal(|ui| {
            ui.label(strong(label, 16.));
            ui.weak(&self.profile.plan);
            if self.cloud() && ui.button("查看额度").clicked() {
                self.limits(true);
            }
        });
        group(ui, "外观");
        if let Some(t) = choose(
            ui,
            &[("system", "跟随系统"), ("light", "浅色"), ("dark", "深色")],
            &self.preferences.theme,
        ) {
            self.preferences.theme = t;
            self.apply_theme();
            self.save();
        }
        group(ui, "听写方式");
        if let Some(t) = choose(
            ui,
            &[
                ("stream", "Codex 流式"),
                ("once", "整段转写"),
                ("local", "Windows 离线"),
            ],
            &self.preferences.voice,
        ) {
            self.preferences.voice = t;
            self.save();
        }
        ui.weak("Ctrl+Shift+D 开始或结束。失去焦点、切换账号或按 Esc 会取消，转写只放入草稿。");
        if !self.cloud() {
            ui.weak("API 模式仅在当前供应商支持时使用整段转写，可能产生用量。");
        }
        ui.separator();
        group(ui, "项目与共享配置");
        if action(ui, "共享配置与聊天目录", "打开目录") {
            crate::jobs::open_dir(&self.paths.home);
        }
        ui.weak(self.paths.home.to_string_lossy());
        if action(ui, "已归档的对话", "查看") {
            self.query.clear();
            self.modal = Modal::Search(true);
            self.search(true);
        }
        if action(ui, "可用技能", "查看") {
            self.open_panel(true);
        }
        if action(ui, "插件", "查看") {
            self.open_panel(false);
        }
        ui.separator();
        group(ui, "版本与更新");
        ui.label(format!(
            "Codex Studio · 固定引擎 {} · {}",
            env!("CARGO_PKG_VERSION"),
            if self.online {
                "已连接"
            } else {
                "未连接"
            }
        ));
        if action(ui, "Studio 正式版", "检查更新") {
            self.launch("--studio-maintenance");
        }
        ui.add_enabled_ui(!self.busy_update, |ui| {
            if action(ui, "本机原版组件", "校验文件") {
                self.update_gui("verify");
            }
            if action(ui, "从 OpenAI 同步桌面界面", "检查更新") {
                self.update_gui("manual");
            }
            if self.paths.root.join("previous").is_dir() && action(ui, "上一个官方界面", "切换版本")
            {
                self.modal = Modal::Rollback;
            }
        });
        if !self.update_text.is_empty() {
            ui.weak(&self.update_text);
        }
        if action(ui, "官方界面、用量、缓存和维护", "打开") {
            self.launch("--official");
        }
        if action(ui, "Skydive", "打开") {
            self.launch("--skydive");
        }
        ui.weak("原版窗口与此窗口共用聊天。请避免在两个窗口同时操作同一轮任务。");
    }
    fn quota(&mut self, ui: &mut Ui, c: Color) {
        if !self.cloud() {
            ui.weak("当前会话不使用官方 ChatGPT 订阅，未读取账号额度。");
            return;
        }
        if self.profile.quota.is_empty() {
            ui.weak("暂未取得额度读数。");
        }
        for q in &self.profile.quota {
            let duration = match q.minutes {
                10080 => "每周".to_string(),
                1440 => "每日".to_string(),
                0 => "当前周期".to_string(),
                n if n % 60 == 0 => format!("{} 小时", n / 60),
                n => format!("{n} 分钟"),
            };
            ui.horizontal(|ui| {
                ui.label(strong(duration, 15.));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        strong(format!("剩余 {:.1}%", q.remain), 15.).color(if q.remain <= 10. {
                            c.warn
                        } else {
                            c.ink
                        }),
                    );
                });
            });
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.), Sense::hover());
            ui.painter().rect_filled(r, 4., c.soft);
            let mut part = r;
            part.set_width(r.width() * q.remain as f32 / 100.);
            if part.width() > 0. {
                ui.painter()
                    .rect_filled(part, 4., if q.remain <= 10. { c.warn } else { c.accent });
            }
            if q.reset > 0
                && let Some(at) = chrono::DateTime::from_timestamp(q.reset, 0)
            {
                ui.weak(format!(
                    "预计 {} 重置",
                    at.with_timezone(&chrono::Local).format("%m 月 %d 日 %H:%M")
                ));
            }
            ui.add_space(12.);
        }
        if ui.button("刷新额度").clicked() {
            self.limits(false);
        }
    }
    fn choose_model(&mut self, ui: &mut Ui, c: Color) {
        if let Some(current) = self.current_model().cloned() {
            let discrete: Vec<_> = current
                .efforts
                .iter()
                .filter(|s| s.as_str() != "persistent")
                .cloned()
                .collect();
            let persistent = current.efforts.iter().any(|v| v == "persistent");
            ui.horizontal(|ui| {
                let fast = self.options.speed != "default" && !self.options.speed.is_empty();
                ui.add_enabled_ui(current.speeds.len() > 1, |ui| {
                    if icon(ui, Icon::Fast, 30., "切换当前模型支持的加速档位").clicked()
                    {
                        self.options.speed = if fast {
                            "default".into()
                        } else {
                            current.speeds.get(1).cloned().unwrap_or("default".into())
                        };
                        self.remember_model();
                    }
                });
                ui.vertical_centered(|ui| {
                    ui.label(strong(effort_name(&self.options.effort), 18.).color(c.accent));
                    ui.label(RichText::new(&current.label).color(c.dim));
                });
            });
            ui.add_space(6.);
            ui.horizontal(|ui| {
                let width = (ui.available_width() - if persistent { 42. } else { 0. }).max(135.);
                if !discrete.is_empty() {
                    let (r, x) = ui.allocate_exact_size(vec2(width, 32.), Sense::click_and_drag());
                    let start = r.left() + 13.;
                    let step = (r.width() - 26.) / (discrete.len().max(2) - 1) as f32;
                    if (x.clicked() || x.dragged())
                        && let Some(point) = x.interact_pointer_pos()
                    {
                        let index = ((point.x - start) / step)
                            .round()
                            .clamp(0., discrete.len() as f32 - 1.)
                            as usize;
                        self.options.effort = discrete[index].clone();
                        self.remember_model();
                    }
                    let selected = discrete
                        .iter()
                        .position(|e| e == &self.options.effort)
                        .unwrap_or(discrete.len() - 1);
                    let end = start + step * selected as f32;
                    let mut rail = r.shrink2(vec2(0., 3.));
                    let p = ui.painter();
                    p.rect_filled(rail, 14., c.active);
                    rail.max.x = end + 10.;
                    p.rect_filled(rail, 14., Color32::from_rgb(38, 132, 238));
                    for i in 0..discrete.len() {
                        p.circle_filled(
                            pos2(start + i as f32 * step, r.center().y),
                            2.3,
                            if i <= selected {
                                Color32::from_white_alpha(115)
                            } else {
                                c.dim
                            },
                        );
                    }
                    if self.options.effort != "persistent" {
                        p.circle(
                            pos2(end, r.center().y),
                            13.8,
                            Color32::WHITE,
                            Stroke::new(1_f32, c.border),
                        );
                    }
                    x.on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("点击或拖动设置推理强度");
                }
                if persistent {
                    let (r, x) = ui.allocate_exact_size(vec2(33., 33.), Sense::click());
                    let on = self.options.effort == "persistent";
                    ui.painter().circle(
                        r.center(),
                        15.,
                        if on { c.accent } else { c.bg },
                        Stroke::new(1_f32, c.border),
                    );
                    icons::draw(
                        ui,
                        Icon::Infinity,
                        r.center(),
                        21.,
                        if on { c.bg } else { c.dim },
                    );
                    if x.on_hover_text("持续推理").clicked() {
                        self.options.effort = if !on {
                            "persistent".into()
                        } else if discrete.contains(&self.effort_once) {
                            self.effort_once.clone()
                        } else {
                            discrete
                                .last()
                                .cloned()
                                .unwrap_or_else(|| current.default.clone())
                        };
                        self.remember_model();
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                for effort in &current.efforts {
                    if ui
                        .selectable_label(effort == &self.options.effort, effort_name(effort))
                        .clicked()
                    {
                        self.options.effort = effort.to_owned();
                        self.remember_model();
                    }
                }
            });
            if current.speeds.len() > 1 {
                group(ui, "服务速度");
                ui.horizontal_wrapped(|ui| {
                    for speed in &current.speeds {
                        if ui
                            .selectable_label(*speed == self.options.speed, speed_name(speed))
                            .clicked()
                        {
                            self.options.speed = speed.clone();
                            self.remember_model();
                        }
                    }
                });
                if !self.options.speed.is_empty() && self.options.speed != "default" {
                    ui.weak("使用加速档位可能增加用量。");
                }
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.add_sized(
                [ui.available_width() - 35., 30.],
                TextEdit::singleline(&mut self.model_filter).hint_text("搜索模型"),
            );
            if icon(ui, Icon::Refresh, 25., "重新读取模型").clicked() {
                self.models();
            }
        });
        let q = self.model_filter.trim().to_lowercase();
        let mut select = None;
        if self.models.is_empty() {
            ui.weak("当前未取得模型清单，发送时使用配置中的默认模型。");
        }
        ScrollArea::vertical()
            .min_scrolled_height(114.)
            .max_height(238.)
            .id_salt("pick-model")
            .show(ui, |ui| {
                for m in &self.models {
                    if !q.is_empty()
                        && !m.label.to_lowercase().contains(&q)
                        && !m.slug.to_lowercase().contains(&q)
                    {
                        continue;
                    }
                    let active = self.options.model == m.slug;
                    let (r, x) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 33.), Sense::click());
                    if x.hovered() || active {
                        ui.painter().rect_filled(r, 8., c.soft);
                    }
                    ui.painter().text(
                        pos2(r.left() + 10., r.center().y),
                        Align2::LEFT_CENTER,
                        short(&m.label, 33),
                        egui::FontId::proportional(14.),
                        c.ink,
                    );
                    if active {
                        icons::draw(
                            ui,
                            Icon::Check,
                            pos2(r.right() - 16., r.center().y),
                            16.,
                            c.accent,
                        );
                    }
                    if x.on_hover_text(&m.slug).clicked() {
                        select = Some(m.slug.clone());
                    }
                }
            });
        if let Some(next) = select {
            self.options.model = next;
            if let Some(m) = self.current_model() {
                self.options.speed = m.default_speed.clone();
            }
            self.remember_model();
        }
    }
    fn choose_access(&mut self, ui: &mut Ui, c: Color) {
        ui.weak("希望怎样批准操作？");
        if self.custom_full {
            ui.colored_label(c.warn, "当前 config.toml 的自定义模式使用完全访问权限。");
        }
        for (v, detail) in [
            ("read-only", "只能读取文件，需要更多权限时询问"),
            ("workspace-write", "允许在工作区编辑，外部操作按需询问"),
            ("auto-review", "允许自动审核，仅对需要确认的操作询问"),
            (
                "danger-full-access",
                "可访问网络和工作区外文件，本机命令默认允许",
            ),
            ("", "使用 config.toml 中定义的权限"),
        ] {
            let active = self.options.access == v;
            let tint = if v == "danger-full-access" {
                c.warn
            } else {
                c.ink
            };
            let (r, res) = ui.allocate_exact_size(vec2(ui.available_width(), 55.), Sense::click());
            if res.hovered() || active {
                ui.painter().rect_filled(r, 9., c.soft);
            }
            let p = ui.painter();
            p.text(
                pos2(r.left() + 10., r.top() + 16.),
                Align2::LEFT_CENTER,
                if v.is_empty() {
                    "自定义（config.toml）"
                } else {
                    access_name(v)
                },
                egui::FontId::proportional(14.5),
                tint,
            );
            p.text(
                pos2(r.left() + 10., r.top() + 38.),
                Align2::LEFT_CENTER,
                detail,
                egui::FontId::proportional(12.7),
                if v == "danger-full-access" {
                    c.warn
                } else {
                    c.dim
                },
            );
            if active {
                icons::draw(
                    ui,
                    Icon::Check,
                    pos2(r.right() - 15., r.center().y),
                    16.,
                    tint,
                );
            }
            if res.clicked() {
                if v == "danger-full-access" && !active {
                    self.modal = Modal::FullAccess;
                } else {
                    self.options.access = v.into();
                    self.modal = Modal::Closed;
                }
            }
        }
        if self.working() {
            ui.weak("本轮工作继续使用已生效的权限。下一轮任务开始前会核对新的选择。");
        }
    }
    fn approvals(&mut self, ctx: &Context, c: Color) {
        let Some(q) = self.approvals.front_mut() else {
            return;
        };
        let mut action = None;
        let p = &q.msg["params"];
        let name = word(&q.msg, "method");
        let title = match name {
            "item/fileChange/requestApproval" => "允许修改文件吗？",
            "item/permissions/requestApproval" => "允许本轮使用以下权限吗？",
            "item/tool/requestUserInput" => "需要补充信息",
            "mcpServer/elicitation/request" => "需要外部应用授权",
            _ => "允许运行下面的命令吗？",
        };
        egui::Modal::new(Id::new(("approval", q.msg["id"].to_string())))
            .frame(dialog(c))
            .show(ctx, |ui| {
                ui.set_width(514.);
                ui.label(strong(title, 18.));
                if word(p, "threadId") != self.selected.id {
                    let source = self
                        .rows
                        .iter()
                        .find(|row| row.target.id == word(p, "threadId"))
                        .map(|t| t.title.as_str())
                        .unwrap_or("其他会话");
                    ui.colored_label(c.warn, format!("申请来自「{}」", short(source, 45)));
                }
                if !word(p, "reason").is_empty() {
                    ui.label(word(p, "reason"));
                }
                ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 216.).max(180.))
                    .show(ui, |ui| match name {
                        "item/tool/requestUserInput" => {
                            for v in p["questions"].as_array().into_iter().flatten() {
                                let key = word(v, "id");
                                ui.label(strong(word(v, "question"), 14.5));
                                let answer = q.answers.entry(key.to_owned()).or_default();
                                for o in v["options"].as_array().into_iter().flatten() {
                                    let label = word(o, "label");
                                    if ui.radio(*answer == label, label).clicked() {
                                        *answer = label.into();
                                    }
                                    if !word(o, "description").is_empty() {
                                        ui.weak(word(o, "description"));
                                    }
                                }
                                ui.add(
                                    TextEdit::singleline(answer)
                                        .password(v["isSecret"] == true)
                                        .hint_text("输入回答")
                                        .desired_width(f32::INFINITY),
                                );
                                ui.separator();
                            }
                        }
                        "mcpServer/elicitation/request" => {
                            ui.label("需要在原版窗口内处理外部登录或授权。这里可以拒绝此请求。");
                        }
                        _ => {
                            if !word(p, "cwd").is_empty() {
                                ui.weak(word(p, "cwd"));
                            }
                            let detail = if name.contains("permissions") {
                                serde_json::to_string_pretty(&p["permissions"]).unwrap_or_default()
                            } else if name.contains("commandExecution")
                                && !word(p, "command").is_empty()
                            {
                                word(p, "command").to_owned()
                            } else if !word(p, "grantRoot").is_empty() {
                                word(p, "grantRoot").to_owned()
                            } else {
                                serde_json::to_string_pretty(p).unwrap_or_default()
                            };
                            Frame::new()
                                .inner_margin(10.)
                                .corner_radius(9.)
                                .fill(c.soft)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(RichText::new(detail).monospace())
                                            .selectable(true)
                                            .wrap(),
                                    );
                                });
                        }
                    });
                ui.add_space(10.);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if name != "mcpServer/elicitation/request"
                        && highlighted(
                            ui,
                            if name == "item/tool/requestUserInput" {
                                "提交回答"
                            } else {
                                "批准一次"
                            },
                            false,
                        )
                    {
                        action = Some(true);
                    }
                    if ui
                        .button(if name == "item/tool/requestUserInput" {
                            "取消"
                        } else {
                            "拒绝"
                        })
                        .clicked()
                    {
                        action = Some(false);
                    }
                });
            });
        if let Some(accepted) = action {
            self.answer(accepted);
        }
    }

    fn search_panel(&mut self, ui: &mut Ui, archived: bool, c: Color) {
        let refresh = ui
            .horizontal(|ui| {
                let q = ui.add_sized(
                    [ui.available_width() - 83., 33.],
                    TextEdit::singleline(&mut self.query).hint_text("搜索本机会话"),
                );
                if !q.has_focus() && self.focus {
                    q.request_focus();
                    self.focus = false;
                }
                (q.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    || ui.button("查询").clicked()
            })
            .inner;
        if refresh {
            self.search(archived);
        }
        if self.searching {
            ui.spinner();
        } else if self.hits.is_empty() {
            ui.weak("没有找到匹配的会话。");
        }
        let mut chosen = None;
        for topic in &self.hits {
            let (r, res) = ui.allocate_exact_size(vec2(ui.available_width(), 51.), Sense::click());
            let p = ui.painter();
            if res.hovered() {
                p.rect_filled(r, 8., c.soft);
            }
            p.text(
                pos2(r.left() + 10., r.top() + 15.),
                Align2::LEFT_CENTER,
                short(&topic.title, 29),
                egui::FontId::proportional(14.),
                c.ink,
            );
            p.text(
                pos2(r.left() + 10., r.top() + 36.),
                Align2::LEFT_CENTER,
                format!(
                    "{}   {}",
                    short(&app::basename(&topic.target.cwd), 28),
                    time_ago(topic.recency)
                ),
                egui::FontId::proportional(12.),
                c.dim,
            );
            if archived {
                p.text(
                    pos2(r.right() - 9., r.center().y),
                    Align2::RIGHT_CENTER,
                    "恢复",
                    egui::FontId::proportional(13.5),
                    c.accent,
                );
            }
            if res.on_hover_text(&topic.title).clicked() {
                chosen = Some(topic.clone());
            }
        }
        if let Some(row) = chosen {
            if archived {
                self.rpc(
                    "thread/unarchive",
                    json!({"threadId":row.target.id}),
                    Job::Archive(row.target.id, false),
                );
            } else {
                if !self.rows.iter().any(|x| x.target.id == row.target.id) {
                    self.rows.push(row.clone());
                }
                self.select(row.target, true);
            }
        }
    }
    fn plugins(&mut self, ui: &mut Ui, skills: bool) {
        if let Some(next) = choose(
            ui,
            &[("plugins", "插件"), ("skills", "技能")],
            if skills { "skills" } else { "plugins" },
        ) {
            if (next == "skills") != skills {
                self.open_panel(!skills);
                return;
            }
        }
        ui.add(
            TextEdit::singleline(&mut self.extension_search)
                .desired_width(f32::INFINITY)
                .hint_text(if skills {
                    "搜索已启用技能"
                } else {
                    "搜索可用插件"
                }),
        );
        let query = self.extension_search.trim().to_lowercase();
        let mut add = None;
        let mut count = 0;
        for entry in self.extensions.iter().filter(|e| {
            query.is_empty()
                || e.name.to_lowercase().contains(&query)
                || e.note.to_lowercase().contains(&query)
        }) {
            count += 1;
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(strong(short(&entry.name, 38), 14.5));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if skills {
                        if ui.button("使用").clicked() {
                            add = Some(entry.name.clone());
                        }
                    } else {
                        ui.weak(if entry.enabled {
                            "已启用"
                        } else if entry.installed {
                            "已安装"
                        } else {
                            "可安装"
                        });
                    }
                });
            });
            ui.add(egui::Label::new(RichText::new(&entry.note).size(13.).weak()).wrap());
        }
        if count == 0 {
            if self
                .pending
                .values()
                .any(|p| matches!(p.job, Job::Panel(_)))
            {
                ui.spinner();
            } else {
                ui.weak("没有符合条件的项目。");
            }
        }
        if let Some(name) = add {
            self.draft.text.push('$');
            self.draft.text.push_str(&name);
            self.draft.text.push(' ');
            self.focus = true;
            self.modal = Modal::Closed;
        }
        if !skills {
            ui.separator();
            if action(ui, "添加、移除和授权插件", "打开原版界面") {
                self.launch("--official");
            }
        }
    }
    fn menu_topic(&mut self, ui: &mut Ui, id: &str) {
        let Some(t) = self.rows.iter().find(|r| r.target.id == id).cloned() else {
            self.modal = Modal::Closed;
            return;
        };
        let pinned = self.preferences.pinned.iter().any(|n| n == id);
        if large_button(
            ui,
            Icon::Pin,
            if pinned { "取消置顶" } else { "置顶" },
            "",
            false,
        )
        .clicked()
        {
            if pinned {
                self.preferences.pinned.retain(|n| n != id);
            } else {
                self.preferences.pinned.insert(0, id.to_string());
            }
            self.save();
            self.modal = Modal::Closed;
        }
        if large_button(ui, Icon::New, "重命名", "", false).clicked() {
            self.renaming = t.title;
            self.modal = Modal::Rename(id.to_owned());
            self.focus = true;
        }
        if large_button(ui, Icon::Folder, "打开所在文件夹", "", false).clicked() {
            crate::jobs::open_dir(Path::new(&t.target.cwd));
            self.modal = Modal::Closed;
        }
        if large_button(ui, Icon::Copy, "复制会话编号", "", false).clicked() {
            ui.ctx().copy_text(id.to_string());
            self.modal = Modal::Closed;
            self.toast("已复制会话编号。");
        }
        if large_button(ui, Icon::Archive, "归档", "", false).clicked() {
            if self.active.contains_key(id) {
                self.toast("本轮工作结束后才能归档。");
            } else {
                self.modal = Modal::Archive(id.to_owned());
            }
        }
    }
    fn confirm(&mut self, ui: &mut Ui, dialog: &Modal) {
        let (message, label) = match dialog {
            Modal::FullAccess => (
                "本次会话可访问网络和工作区外文件。本机命令默认执行，覆盖或删除文件时也可能不再询问。明确禁止的规则仍然有效。",
                "启用完全访问",
            ),
            Modal::Close => (
                "关闭会停止由本窗口发起且仍在进行的任务。其他官方窗口不会关闭。",
                "退出窗口",
            ),
            Modal::Archive(_) => ("对话将从最近列表移除，可在设置的已归档列表中恢复。", "归档"),
            Modal::Rollback => (
                "将切回上一份已保留的官方界面。请先退出官方窗口和 Skydive，固定引擎和共享历史保持不变。",
                "切换界面",
            ),
            _ => return,
        };
        ui.label(message);
        ui.add_space(14.);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if highlighted(
                ui,
                label,
                matches!(dialog, Modal::FullAccess | Modal::Close),
            ) {
                match dialog {
                    Modal::FullAccess => self.options.access = "danger-full-access".into(),
                    Modal::Close => {
                        self.quitting = true;
                        self.ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                    Modal::Archive(id) => {
                        if !self.active.contains_key(id) {
                            self.rpc(
                                "thread/archive",
                                json!({"threadId":id}),
                                Job::Archive(id.clone(), true),
                            );
                        }
                    }
                    Modal::Rollback => self.update_gui("rollback"),
                    _ => (),
                }
                self.modal = Modal::Closed;
            }
            if ui.button("取消").clicked() {
                self.modal = Modal::Closed;
            }
        });
    }

    pub fn panels(&mut self, ctx: &Context, c: Color) {
        if !self.approvals.is_empty() && self.modal != Modal::Close {
            self.approvals(ctx, c);
            return;
        }
        let current = self.modal.clone();
        if current == Modal::Closed {
            return;
        }
        let (title, size) = match current {
            Modal::Settings => ("设置", 530.),
            Modal::Search(false) => ("搜索对话", 540.),
            Modal::Search(true) => ("已归档", 540.),
            Modal::Plugins(true) => ("技能", 526.),
            Modal::Plugins(false) => ("插件", 526.),
            Modal::Quota => ("剩余额度", 408.),
            Modal::Access => ("权限模式", 408.),
            Modal::Model => ("模型与推理强度", 344.),
            Modal::FullAccess => ("启用完全访问权限？", 435.),
            Modal::Rename(_) => ("重命名会话", 400.),
            Modal::Resume(_) => ("对话操作", 250.),
            Modal::Archive(_) => ("归档这条对话？", 396.),
            Modal::Rollback => ("切换原版界面？", 440.),
            Modal::Folder => ("添加到对话", 264.),
            Modal::ProjectRoots => ("工作目录", 372.),
            Modal::Close => ("还有任务正在执行", 438.),
            Modal::Closed => return,
        };
        let id = Id::new(("studio-panel", title));
        let area = || {
            egui::Modal::default_area(id)
                .default_height((ctx.content_rect().height() - 75.).max(350.))
        };
        let mut native = egui::Modal::new(id).frame(dialog(c)).area(area());
        if matches!(
            current,
            Modal::Model | Modal::Access | Modal::Folder | Modal::ProjectRoots
        ) {
            let bias = if self.preferences.folded {
                0.
            } else {
                self.preferences.width * 0.5
            };
            let horizontal = if matches!(current, Modal::Model) {
                bias + 95.
            } else {
                bias - 100.
            };
            let margin = ((ctx.content_rect().width() - size - 70.) * 0.5).max(0.);
            native = native
                .area(area().anchor(
                    Align2::CENTER_BOTTOM,
                    vec2(horizontal.clamp(-margin, margin), -106.),
                ))
                .backdrop_color(Color32::from_black_alpha(20));
        }
        let response = native.show(ctx, |ui| {
            ui.set_width(size);
            ui.horizontal(|ui| {
                ui.label(strong(title, 17.));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon(ui, Icon::Close, 27., "关闭面板").clicked() {
                        self.modal = Modal::Closed;
                    }
                });
            });
            ui.add_space(8.);
            let reserve = if matches!(
                current,
                Modal::Model | Modal::Access | Modal::Folder | Modal::ProjectRoots
            ) {
                206.
            } else {
                145.
            };
            ScrollArea::vertical()
                .id_salt(("body", title))
                .max_height((ctx.content_rect().height() - reserve).max(240.))
                .show(ui, |ui| match &current {
                    Modal::Settings => self.settings(ui),
                    Modal::Quota => self.quota(ui, c),
                    Modal::Plugins(skills) => self.plugins(ui, *skills),
                    Modal::Access => self.choose_access(ui, c),
                    Modal::Model => self.choose_model(ui, c),
                    Modal::Search(archive) => self.search_panel(ui, *archive, c),
                    Modal::Folder => {
                        if large_button(ui, Icon::Paperclip, "添加文件", "@", false).clicked() {
                            self.modal = Modal::Closed;
                            self.pick_files();
                        }
                        if large_button(ui, Icon::Book, "使用技能", "/", false).clicked() {
                            self.open_panel(true);
                        }
                        if large_button(ui, Icon::Plugin, "查看插件", "", false).clicked() {
                            self.open_panel(false);
                        }
                        if large_button(ui, Icon::Folder, "在其他文件夹新建对话", "", false)
                            .clicked()
                        {
                            self.modal = Modal::Closed;
                            if let Some(dir) = rfd::FileDialog::new()
                                .set_title("选择项目文件夹")
                                .pick_folder()
                            {
                                self.add_project(dir);
                            }
                        }
                    }
                    Modal::ProjectRoots => {
                        let previous = self.selected.cwd.clone();
                        if large_button(ui, Icon::Folder, "选择其他文件夹", "", false).clicked()
                        {
                            self.modal = Modal::Closed;
                            self.choose_directory();
                        }
                        if large_button(ui, Icon::New, "新建独立对话", "", false).clicked() {
                            self.selected.cwd.clear();
                            self.selected.project.clear();
                            self.modal = Modal::Closed;
                            self.focus = true;
                        }
                        ui.separator();
                        for project in &self.projects {
                            for root in &project.roots {
                                let name = if project.roots.len() > 1 {
                                    format!("{} · {}", project.name, app::basename(root))
                                } else {
                                    project.name.clone()
                                };
                                let same = self.selected.cwd.eq_ignore_ascii_case(root);
                                if large_button(ui, Icon::Folder, &short(&name, 38), "", same)
                                    .on_hover_text(root)
                                    .clicked()
                                {
                                    self.selected.cwd = root.clone();
                                    self.selected.project = project.id.clone();
                                    self.modal = Modal::Closed;
                                    self.focus = true;
                                }
                            }
                        }
                        if self.selected.cwd != previous {
                            self.preview_policy();
                        }
                    }
                    Modal::Resume(id) => self.menu_topic(ui, id),
                    Modal::Rename(id) => {
                        let field = ui.add(
                            TextEdit::singleline(&mut self.renaming)
                                .char_limit(200)
                                .desired_width(f32::INFINITY),
                        );
                        if self.focus {
                            field.request_focus();
                            self.focus = false;
                        }
                        let enter =
                            field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (highlighted(ui, "保存", false) || enter)
                            && !self.renaming.trim().is_empty()
                        {
                            let next = self.renaming.trim().to_owned();
                            self.rpc(
                                "thread/name/set",
                                json!({"threadId":id,"name":next}),
                                Job::Rename(id.clone(), next),
                            );
                        }
                    }
                    _ => self.confirm(ui, &current),
                });
        });
        if self.modal == current && response.should_close() {
            self.modal = Modal::Closed;
            self.focus = true;
        }
    }
}
fn dialog(c: Color) -> Frame {
    Frame::new()
        .fill(c.bg)
        .stroke(Stroke::new(1_f32, c.border))
        .corner_radius(CornerRadius::same(19))
        .inner_margin(Margin::symmetric(20, 17))
        .shadow(egui::epaint::Shadow {
            offset: [0, 8],
            blur: 32,
            spread: 0,
            color: Color32::from_black_alpha(35),
        })
}
