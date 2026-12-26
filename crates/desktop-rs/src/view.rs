//! 备用窗口。空白页只保留侧栏和输入框，消息流按批刷新。
use crate::app::{self, Message, Modal, Studio, Target, Topic, tier};
use crate::icons::{self, Icon, icon, large_button};
use eframe::egui::{self, *};
use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

#[derive(Clone, Copy)]
pub struct Color {
    pub bg: Color32,
    pub rail: Color32,
    pub ink: Color32,
    pub dim: Color32,
    pub border: Color32,
    pub soft: Color32,
    pub active: Color32,
    pub accent: Color32,
    pub warn: Color32,
    pub button: Color32,
}
pub fn color(ctx: &Context) -> Color {
    let rgb = Color32::from_rgb;
    if ctx.style().visuals.dark_mode {
        Color {
            bg: rgb(31, 31, 34),
            rail: rgb(25, 25, 28),
            ink: rgb(241, 241, 244),
            dim: rgb(165, 166, 175),
            border: rgb(65, 65, 71),
            soft: rgb(43, 43, 47),
            active: rgb(52, 53, 59),
            accent: rgb(129, 170, 255),
            warn: rgb(255, 171, 117),
            button: rgb(232, 234, 241),
        }
    } else {
        Color {
            bg: rgb(255, 255, 255),
            rail: rgb(248, 248, 249),
            ink: rgb(36, 37, 41),
            dim: rgb(112, 114, 124),
            border: rgb(227, 228, 232),
            soft: rgb(244, 244, 246),
            active: rgb(232, 233, 237),
            accent: rgb(39, 98, 197),
            warn: rgb(184, 75, 24),
            button: rgb(36, 37, 41),
        }
    }
}

pub fn styles(ctx: &Context) {
    for theme in [Theme::Light, Theme::Dark] {
        let dark = theme == Theme::Dark;
        let mut style = (*ctx.style_of(theme)).clone();
        let v = &mut style.visuals;
        let rgb = Color32::from_rgb;
        let main = if dark {
            rgb(31, 31, 34)
        } else {
            rgb(255, 255, 255)
        };
        let dim = if dark {
            rgb(166, 168, 176)
        } else {
            rgb(109, 111, 121)
        };
        let ink = if dark {
            rgb(241, 241, 244)
        } else {
            rgb(38, 39, 44)
        };
        let soft = if dark {
            rgb(44, 44, 49)
        } else {
            rgb(244, 244, 246)
        };
        let active = if dark {
            rgb(53, 53, 59)
        } else {
            rgb(232, 233, 237)
        };
        let border = if dark {
            rgb(68, 68, 76)
        } else {
            rgb(226, 227, 232)
        };
        v.panel_fill = main;
        v.window_fill = main;
        v.extreme_bg_color = main;
        v.faint_bg_color = soft;
        v.code_bg_color = soft;
        v.hyperlink_color = if dark {
            rgb(133, 170, 245)
        } else {
            rgb(44, 103, 202)
        };
        v.window_corner_radius = CornerRadius::same(16);
        v.window_stroke = Stroke::new(1_f32, border);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, border);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1_f32, ink);
        v.weak_text_color = Some(dim);
        for (entry, bg) in [
            (&mut v.widgets.inactive, soft),
            (&mut v.widgets.hovered, active),
            (&mut v.widgets.active, active),
            (&mut v.widgets.open, active),
        ] {
            entry.bg_fill = bg;
            entry.weak_bg_fill = bg;
            entry.bg_stroke = Stroke::NONE;
            entry.corner_radius = CornerRadius::same(8);
            entry.fg_stroke = Stroke::new(1.2_f32, ink);
            entry.expansion = 0.;
        }
        style.spacing.item_spacing = vec2(6., 5.);
        style.spacing.button_padding = vec2(10., 6.);
        style.spacing.interact_size = vec2(30., 28.);
        style.spacing.scroll = egui::style::ScrollStyle::thin();
        style
            .text_styles
            .insert(TextStyle::Body, FontId::proportional(14.));
        style
            .text_styles
            .insert(TextStyle::Button, FontId::proportional(13.5));
        style
            .text_styles
            .insert(TextStyle::Small, FontId::proportional(12.));
        style
            .text_styles
            .insert(TextStyle::Monospace, FontId::monospace(13.));
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(20., FontFamily::Name("studio-bold".into())),
        );
        ctx.set_style_of(theme, style);
    }
}

pub fn strong(s: impl Into<String>, size: f32) -> RichText {
    RichText::new(s).font(FontId::new(size, FontFamily::Name("studio-bold".into())))
}
pub fn short(s: &str, n: usize) -> String {
    let v = app::text(s, n);
    if v.len() < s.len() {
        format!("{}…", v.trim_end())
    } else {
        v
    }
}
pub fn effort_name(s: &str) -> &str {
    match s {
        "none" => "关闭",
        "minimal" => "极低",
        "low" => "低",
        "medium" => "中",
        "high" => "高",
        "xhigh" => "极高",
        "max" => "Max",
        "ultra" => "Ultra",
        "persistent" => "持续",
        "" => "默认",
        x => x,
    }
}
pub fn speed_name(s: &str) -> &str {
    match s {
        "ultrafast" => "Ultrafast",
        "priority" => "Fast",
        _ => "标准",
    }
}
pub fn access_name(s: &str) -> &str {
    match s {
        "workspace-write" => "请求批准",
        "auto-review" => "帮我批准",
        "read-only" => "只读",
        "danger-full-access" => "完全访问权限",
        _ => "自定义",
    }
}
pub fn time_ago(timestamp: i64) -> String {
    if timestamp <= 0 {
        return String::new();
    }
    let time = if timestamp > 10_000_000_000 {
        timestamp / 1000
    } else {
        timestamp
    };
    let age = (chrono::Local::now().timestamp() - time).max(0);
    if age < 60 {
        "刚刚".into()
    } else if age < 3600 {
        format!("{}分", age / 60)
    } else if age < 86400 {
        format!("{}时", age / 3600)
    } else if age < 2_592_000 {
        format!("{}天", age / 86400)
    } else {
        chrono::DateTime::from_timestamp(time, 0)
            .map(|v| v.format("%m/%d").to_string())
            .unwrap_or_default()
    }
}
fn spinner(ui: &mut Ui) {
    ui.add(Spinner::new().size(13.));
}
fn drag(ui: &mut Ui) {
    let max = ui.input(|i| i.viewport().maximized).unwrap_or(false);
    let r = ui.allocate_response(ui.available_size(), Sense::click_and_drag());
    if r.double_clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
    } else if r.drag_started() {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}
fn pill(ui: &mut Ui, icon: Icon, label: &str, tint: Color32, tip: &str) -> Response {
    let width = ui.fonts_mut(|f| {
        f.layout_no_wrap(label.to_string(), FontId::proportional(13.), tint)
            .size()
            .x
    }) + 45.;
    let (r, res) = ui.allocate_exact_size(vec2(width, 30.), Sense::click());
    if res.hovered() {
        ui.painter()
            .rect_filled(r, 14., ui.visuals().widgets.hovered.bg_fill);
    }
    icons::draw(ui, icon, pos2(r.left() + 14., r.center().y), 16., tint);
    ui.painter().text(
        pos2(r.left() + 27., r.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.),
        tint,
    );
    icons::draw(
        ui,
        Icon::Down,
        pos2(r.right() - 8., r.center().y),
        11.,
        tint,
    );
    res.on_hover_text(tip)
}
fn render_message(ui: &mut Ui, message: &Message, c: Color) {
    match message.kind.as_str() {
        "userMessage" => {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                let max = (ui.available_width() * 0.84).max(110.);
                let width = ui
                    .painter()
                    .layout(message.text.clone(), FontId::proportional(15.), c.ink, max)
                    .size()
                    .x
                    .clamp(12., max);
                Frame::new()
                    .fill(c.soft)
                    .corner_radius(18.)
                    .inner_margin(Margin::symmetric(15, 10))
                    .show(ui, |ui| {
                        ui.set_max_width(width);
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.add(
                                Label::new(RichText::new(&message.text).size(15.))
                                    .wrap()
                                    .selectable(true),
                            );
                        });
                    });
            });
            ui.add_space(10.);
        }
        "agentMessage" | "plan" => {
            if message.text.is_empty() {
                return;
            }
            if message.pending {
                ui.add(
                    Label::new(RichText::new(&message.text).size(15.))
                        .wrap()
                        .selectable(true),
                );
            } else {
                message
                    .formatted
                    .get_or_init(|| crate::markdown::Document::parse(&message.text))
                    .show(ui);
                if icon(ui, Icon::Copy, 25., "复制回复").clicked() {
                    ui.ctx().copy_text(message.text.clone());
                }
            }
            ui.add_space(8.);
        }
        "error" => {
            ui.colored_label(c.warn, &message.text);
        }
        _ => {
            let title = if message.title.is_empty() {
                "工具"
            } else {
                &message.title
            };
            if message.text.is_empty() {
                ui.label(RichText::new(title).color(c.dim).size(13.));
            } else {
                CollapsingHeader::new(RichText::new(title).color(c.dim).size(13.))
                    .id_salt(&message.id)
                    .show(ui, |ui| {
                        Frame::new()
                            .fill(c.soft)
                            .corner_radius(8.)
                            .inner_margin(10.)
                            .show(ui, |ui| {
                                ui.add(
                                    Label::new(RichText::new(&message.text).monospace().size(12.5))
                                        .wrap()
                                        .selectable(true),
                                );
                            });
                    });
            }
        }
    }
}

impl Studio {
    fn shortcuts(&mut self, ctx: &Context) {
        let focused = ctx.input(|i| i.focused);
        if focused
            && !self.last_focus
            && self.online
            && self.last_refresh.elapsed() > Duration::from_secs(20)
        {
            self.refresh();
            self.reload_profile();
            self.rpc(
                "config/read",
                serde_json::json!({}),
                crate::app::Job::Config,
            );
        }
        self.last_focus = focused;
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quitting
            && (!self.active.is_empty() || self.inflight.is_some() || self.voice.active())
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.cancel_voice();
            self.modal = Modal::Close;
        }
        if !focused || !self.approvals.is_empty() || self.modal != Modal::Closed {
            return;
        }
        if self.voice.active() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.cancel_voice();
            return;
        }
        let grabbed = |k: Key| ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, k));
        if grabbed(Key::B) {
            self.preferences.folded = !self.preferences.folded;
            self.save();
        }
        if grabbed(Key::N) {
            self.select(Target::default(), true);
            self.draft = Default::default();
        }
        if grabbed(Key::K) {
            self.query.clear();
            self.modal = Modal::Search(false);
            self.search(false);
        }
        if grabbed(Key::R) {
            self.refresh();
        }
        if grabbed(Key::Comma) {
            self.show_settings();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::ArrowLeft)) {
            self.navigate(-1);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::ArrowRight)) {
            self.navigate(1);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::D)) {
            self.toggle_voice();
        }
        let dropped = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect::<Vec<_>>()
        });
        if !dropped.is_empty() && !self.voice.active() {
            self.attachments(dropped);
        }
    }
    fn quota_ring(&mut self, ui: &mut Ui, c: Color) {
        let (r, response) = ui.allocate_exact_size(vec2(32., 32.), Sense::click());
        let center = r.center();
        let p = ui.painter();
        let remain = self.profile.quota.iter().map(|q| q.remain).reduce(f64::min);
        let tint = if remain.is_some_and(|x| x <= 10.) {
            c.warn
        } else {
            c.dim
        };
        p.circle_stroke(center, 11., Stroke::new(2_f32, c.border));
        if let Some(value) = remain {
            let steps = ((value * 0.6).ceil() as usize).max(1);
            let arc = (0..=steps)
                .map(|i| {
                    let a = std::f32::consts::TAU
                        * (i as f32 / steps as f32 * value as f32 / 100. - 0.25);
                    center + 11. * vec2(a.cos(), a.sin())
                })
                .collect();
            p.add(Shape::line(arc, Stroke::new(2_f32, tint)));
        }
        p.add(Shape::convex_polygon(
            [vec2(0., -4.8), vec2(4.8, 0.), vec2(0., 4.8), vec2(-4.8, 0.)]
                .iter()
                .map(|v| center + *v)
                .collect(),
            tint.gamma_multiply(0.52),
            Stroke::NONE,
        ));
        if response.hovered()
            && self
                .last_allowance
                .is_none_or(|time| time.elapsed() > Duration::from_secs(15))
        {
            self.limits(false);
        }
        if response
            .on_hover_text(
                remain
                    .map(|n| format!("最低剩余额度 {n:.1}%"))
                    .unwrap_or_else(|| "查看额度".into()),
            )
            .clicked()
        {
            self.limits(true);
        }
    }
    fn sidebar(&mut self, ctx: &Context, c: Color) {
        if self.preferences.folded {
            return;
        }
        let width = self.preferences.width.clamp(204., 400.);
        let pane = SidePanel::left("studio-side")
            .resizable(true)
            .default_width(width)
            .width_range(204.0..=400.0)
            .frame(
                Frame::new()
                    .fill(c.rail)
                    .inner_margin(Margin::symmetric(10, 8)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = vec2(3., 2.);
                ui.horizontal(|ui| {
                    if icon(ui, Icon::Panel, 30., "收起侧边栏  Ctrl+B").clicked() {
                        self.preferences.folded = true;
                        self.save();
                    }
                    if icon(ui, Icon::Back, 30., "后退  Alt+←").clicked() {
                        self.navigate(-1);
                    }
                    if icon(ui, Icon::Forward, 30., "前进  Alt+→").clicked() {
                        self.navigate(1);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon(ui, Icon::Refresh, 30., "刷新  Ctrl+R").clicked() {
                            self.refresh();
                        }
                        drag(ui);
                    });
                });
                ui.add_space(10.);
                if large_button(ui, Icon::New, "新对话", "Ctrl N", false).clicked() {
                    self.select(Target::default(), true);
                    self.draft = Default::default();
                }
                if large_button(ui, Icon::Search, "搜索", "Ctrl K", false).clicked() {
                    self.query.clear();
                    self.modal = Modal::Search(false);
                    self.search(false);
                }
                if large_button(ui, Icon::Voice, "Skydive", "", false).clicked() {
                    self.launch("--skydive");
                }
                if self.cloud() {
                    let dot = large_button(ui, Icon::Dot, "dot", "", false);
                    if dot.clicked() {
                        self.launch("--dot");
                    }
                    dot.context_menu(|ui| {
                        if ui.button("用官方界面打开").clicked() {
                            ui.close();
                            self.launch("--dot");
                        }
                        if ui.button("在浏览器中打开").clicked() {
                            ui.close();
                            self.launch("--dot-web");
                        }
                    });
                }
                if large_button(ui, Icon::Plugin, "插件", "", false).clicked() {
                    self.open_panel(false);
                }
                ui.add_space(16.);
                let height = (ui.available_height() - 55.).max(40.);
                ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
                    ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .id_salt("sidebar-list")
                        .show(ui, |ui| {
                            self.thread_list(ui, c);
                        });
                });
                ui.add_space(5.);
                ui.horizontal(|ui| {
                    let name = if self.profile.name.is_empty() {
                        "Codex"
                    } else {
                        &self.profile.name
                    };
                    let initials = name
                        .chars()
                        .filter(|c| !c.is_whitespace())
                        .take(2)
                        .collect::<String>()
                        .to_uppercase();
                    let (r, res) = ui.allocate_exact_size(vec2(31., 32.), Sense::click());
                    ui.painter()
                        .circle_filled(r.center(), 11.6, Color32::from_rgb(128, 140, 153));
                    ui.painter().text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        &initials,
                        FontId::proportional(10.),
                        Color32::WHITE,
                    );
                    let max =
                        (ui.available_width() - if self.cloud() { 70. } else { 35. }).max(46.);
                    if ui
                        .add_sized(
                            [max, 31.],
                            Button::new(
                                RichText::new(short(name, (max / 12.) as usize)).color(c.dim),
                            )
                            .frame(false),
                        )
                        .clicked()
                        || res.clicked()
                    {
                        self.show_settings();
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon(ui, Icon::Settings, 30., "设置  Ctrl+,").clicked() {
                            self.show_settings();
                        }
                        if self.cloud() {
                            self.quota_ring(ui, c);
                        }
                    });
                });
            });
        let current = pane.response.rect.width();
        if (current - width).abs() > 1. && ctx.input(|i| i.pointer.any_down()) {
            self.preferences.width = current;
            self.save();
        }
    }
    fn heading_row(&mut self, ui: &mut Ui, title: &str, c: Color, project: bool) {
        ui.horizontal(|ui| {
            ui.add_space(8.);
            ui.label(RichText::new(title).color(c.dim).size(12.5));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if project && icon(ui, Icon::Plus, 25., "添加项目").clicked() {
                    if let Some(dir) = rfd::FileDialog::new()
                        .set_title("选择项目文件夹")
                        .pick_folder()
                    {
                        self.add_project(dir);
                    }
                }
                if !project && title == "对话" && icon(ui, Icon::Archive, 25., "已归档").clicked()
                {
                    self.query.clear();
                    self.modal = Modal::Search(true);
                    self.search(true);
                }
            });
        });
    }
    fn thread_list(&mut self, ui: &mut Ui, c: Color) {
        let mut handled = HashSet::new();
        if !self.preferences.pinned.is_empty() {
            self.heading_row(ui, "置顶", c, false);
            let ordered = {
                let map = self
                    .rows
                    .iter()
                    .map(|t| (t.target.id.as_str(), t))
                    .collect::<std::collections::HashMap<_, _>>();
                self.preferences
                    .pinned
                    .iter()
                    .filter_map(|id| map.get(id.as_str()).copied().cloned())
                    .collect::<Vec<_>>()
            };
            for t in ordered {
                handled.insert(t.target.id.clone());
                self.thread_row(ui, &t, c, false);
            }
            ui.add_space(10.);
        }
        self.heading_row(ui, "项目", c, true);
        for project in self.projects.clone() {
            let id = project.id.clone();
            let items = self
                .rows
                .iter()
                .filter(|t| {
                    !handled.contains(&t.target.id)
                        && (t.target.project == id
                            || t.target.project.is_empty()
                                && project
                                    .roots
                                    .iter()
                                    .any(|p| p.eq_ignore_ascii_case(&t.target.cwd)))
                })
                .cloned()
                .collect::<Vec<_>>();
            let collapsed = self.preferences.collapsed.contains(&id)
                || (items.is_empty()
                    && self.selected.project != id
                    && !self.preferences.expanded.contains(&id));
            ui.push_id(&id, |ui| {
                ui.horizontal(|ui| {
                    let width = ui.available_width();
                    let (r, x) =
                        ui.allocate_exact_size(vec2((width - 33.).max(80.), 31.), Sense::click());
                    if x.hovered() {
                        ui.painter().rect_filled(r, 8., c.soft);
                    }
                    icons::draw(
                        ui,
                        if x.hovered() {
                            if collapsed { Icon::Right } else { Icon::Down }
                        } else {
                            Icon::Folder
                        },
                        pos2(r.left() + 17., r.center().y),
                        16.,
                        c.dim,
                    );
                    ui.painter().text(
                        pos2(r.left() + 32., r.center().y),
                        Align2::LEFT_CENTER,
                        short(&project.name, ((r.width() - 36.) / 13.) as usize),
                        FontId::proportional(13.8),
                        c.ink,
                    );
                    if x.clicked() {
                        if collapsed {
                            self.preferences.collapsed.remove(&id);
                            self.preferences.expanded.insert(id.clone());
                        } else {
                            self.preferences.expanded.remove(&id);
                            self.preferences.collapsed.insert(id.clone());
                        }
                        self.save();
                    }
                    if icon(ui, Icon::New, 27., "在这个项目中新建对话").clicked() {
                        if let Some(dir) = project.roots.first() {
                            self.select(
                                Target {
                                    project: id.clone(),
                                    cwd: dir.clone(),
                                    id: String::new(),
                                },
                                true,
                            );
                        }
                    }
                });
            });
            for topic in items {
                handled.insert(topic.target.id.clone());
                if !collapsed {
                    self.thread_row(ui, &topic, c, true);
                }
            }
        }
        ui.add_space(14.);
        self.heading_row(ui, "对话", c, false);
        let rest: Vec<_> = self
            .rows
            .iter()
            .filter(|r| !handled.contains(&r.target.id))
            .cloned()
            .collect();
        for topic in rest {
            self.thread_row(ui, &topic, c, false);
        }
        if !self.list_cursor.is_empty() && ui.button("加载更多").clicked() {
            self.list(true);
        }
        if self.rows.is_empty() && !self.online {
            ui.horizontal(|ui| {
                spinner(ui);
                ui.weak("正在连接本地引擎");
            });
        }
    }
    fn thread_row(&mut self, ui: &mut Ui, t: &Topic, c: Color, indent: bool) {
        let width = ui.available_width().max(96.);
        let (r, res) = ui.allocate_exact_size(vec2(width, 31.), Sense::click());
        if !ui.is_rect_visible(r) {
            return;
        }
        let selected = self.selected.id == t.target.id;
        if selected || res.hovered() {
            ui.painter()
                .rect_filled(r, 8., if selected { c.active } else { c.soft });
        }
        let x = r.left() + if indent { 31. } else { 12. };
        let line = Rect::from_min_max(pos2(x, r.top()), pos2(r.right() - 47., r.bottom()));
        let font = FontId::proportional(13.5);
        let p = ui.painter().with_clip_rect(line.intersect(ui.clip_rect()));
        p.text(
            pos2(x, r.center().y),
            Align2::LEFT_CENTER,
            &t.title,
            font,
            c.ink,
        );
        let more = ui.interact(
            Rect::from_center_size(pos2(r.right() - 16., r.center().y), vec2(27., 29.)),
            res.id.with("more"),
            Sense::click(),
        );
        if self.active.contains_key(&t.target.id) {
            ui.painter()
                .circle_filled(pos2(r.right() - 19., r.center().y), 3.8, c.accent);
        } else if res.hovered() || more.hovered() {
            icons::draw(ui, Icon::More, more.rect.center(), 15., c.dim);
        } else {
            ui.painter().text(
                pos2(r.right() - 10., r.center().y),
                Align2::RIGHT_CENTER,
                time_ago(t.recency),
                FontId::proportional(11.5),
                c.dim,
            );
        }
        if more.clicked() || res.secondary_clicked() {
            self.modal = Modal::Resume(t.target.id.clone());
        } else if res.clicked() {
            self.select(t.target.clone(), true);
        }
        res.on_hover_text(&t.title);
    }

    fn toolbar(&mut self, ctx: &Context, c: Color) {
        TopBottomPanel::top("title")
            .show_separator_line(false)
            .exact_height(50.)
            .frame(
                Frame::new()
                    .fill(c.bg)
                    .inner_margin(Margin::symmetric(13, 7)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if self.preferences.folded
                        && icon(ui, Icon::Panel, 31., "展开侧栏  Ctrl+B").clicked()
                    {
                        self.preferences.folded = false;
                        self.save();
                    }
                    let title = self
                        .current()
                        .map(|t| t.title.clone())
                        .unwrap_or_else(|| "新对话".into());
                    let width = (ui.available_width() - 320.).clamp(58., 350.);
                    let res = ui.add_sized(
                        [
                            width.min((title.chars().count() as f32 * 15. + 25.).max(80.)),
                            32.,
                        ],
                        Button::new(strong(short(&title, ((width - 20.) / 14.) as usize), 14.))
                            .frame(false)
                            .truncate(),
                    );
                    if res.clicked() && !self.selected.id.is_empty() {
                        self.modal = Modal::Resume(self.selected.id.clone());
                    }
                    if !self.selected.id.is_empty() {
                        icons::draw(
                            ui,
                            Icon::Down,
                            pos2(res.rect.right() + 2., res.rect.center().y),
                            11.,
                            c.dim,
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 3.;
                        if icon(ui, Icon::Close, 33., "关闭").clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }
                        let maximized = ctx.input(|i| i.viewport().maximized).unwrap_or(false);
                        if icon(
                            ui,
                            if maximized {
                                Icon::Restore
                            } else {
                                Icon::Maximize
                            },
                            32.,
                            "最大化或还原",
                        )
                        .clicked()
                        {
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                        }
                        if icon(ui, Icon::Minimize, 32., "最小化").clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                        }
                        ui.add_space(13.);
                        if !self.selected.cwd.is_empty() {
                            if icon(ui, Icon::Git, 32., "查看 Git 变更").clicked() {
                                self.vcs_open = !self.vcs_open;
                                if self.vcs_open {
                                    self.git();
                                }
                            }
                            if icon(ui, Icon::Folder, 32., "打开所在文件夹").clicked() {
                                crate::jobs::open_dir(Path::new(&self.selected.cwd));
                            }
                        }
                        if ui.available_width() > 197. {
                            if pill(ui, Icon::Official, "官方界面", c.dim, "在原版窗口打开")
                                .clicked()
                            {
                                self.launch("--official");
                            }
                        } else if icon(ui, Icon::Official, 30., "打开原版界面").clicked() {
                            self.launch("--official");
                        }
                        drag(ui);
                    });
                });
            });
        if self.vcs_open {
            SidePanel::right("git")
                .default_width(345.)
                .width_range(240.0..=600.0)
                .resizable(true)
                .frame(Frame::new().fill(c.bg).inner_margin(14.))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(strong("变更", 15.));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon(ui, Icon::Close, 27., "关闭").clicked() {
                                self.vcs_open = false;
                            }
                            if icon(ui, Icon::Refresh, 27., "刷新").clicked() {
                                self.git();
                            }
                        });
                    });
                    ui.separator();
                    ScrollArea::vertical().id_salt("git-output").show(ui, |ui| {
                        ui.add(
                            Label::new(RichText::new(&self.vcs).monospace().size(12.5))
                                .wrap()
                                .selectable(true),
                        );
                    });
                });
        }
    }
    fn composer(&mut self, ctx: &Context, c: Color) {
        TopBottomPanel::bottom("compose").show_separator_line(false).resizable(false).frame(Frame::new().fill(c.bg).inner_margin(Margin::symmetric(18,10))).show(ctx,|ui|{
            let col=ui.available_width().min(790.);
            ui.vertical_centered(|ui|{
                ui.set_max_width(col);
                ui.with_layout(Layout::top_down(Align::Min),|ui|{
                    ui.set_width(col);
                    if !self.error.is_empty(){
                        Frame::new().fill(c.warn.gamma_multiply(0.12)).inner_margin(11.).corner_radius(9.).show(ui,|ui|{
                            ui.horizontal(|ui|{
                                let w=(ui.available_width()-46.).max(120.);
                                ui.allocate_ui(vec2(w,20.),|ui|{ui.add(Label::new(RichText::new(&self.error).size(13.).color(c.warn)).wrap());});
                                if icon(ui,Icon::Close,24.,"关闭提示").clicked(){self.error.clear();}
                            });
                        });
                        ui.add_space(2.);
                    }
                    if self.working(){
                        ui.horizontal(|ui|{
                            spinner(ui);
                            ui.label(RichText::new(if self.plan.is_empty(){"正在处理…".into()}else{short(&self.plan,65)}).size(13.).color(c.dim));
                        });
                    }
                    Frame::new().fill(c.bg).stroke(Stroke::new(1_f32,c.border)).corner_radius(23.)
                        .shadow(egui::epaint::Shadow{offset:[0,3],blur:15,spread:0,color:Color32::from_black_alpha(if ui.visuals().dark_mode{30}else{14})})
                        .inner_margin(Margin::symmetric(13,12)).show(ui,|ui|{
                        ui.set_min_width(ui.available_width());
                        if !self.draft.files.is_empty(){
                            let mut remove=None;
                            ui.horizontal_wrapped(|ui|{
                                for (i,file)in self.draft.files.iter().enumerate(){
                                    let name=short(&file.file_name().unwrap_or_default().to_string_lossy(),28);
                                    if ui.button(format!("{name}   ×")).on_hover_text("移除附件").clicked(){remove=Some(i);}
                                }
                            });
                            if let Some(i)=remove{self.draft.files.remove(i);}
                        }
                        let height=(ctx.content_rect().height()*0.26).clamp(84.,210.);
                        let id=Id::new("studio-prompt");
                        let writable=self.inflight.is_none()&&!self.voice.active()&&self.modal==Modal::Closed&&self.approvals.is_empty();
                        let focus=ctx.memory(|m|m.has_focus(id));
                        let mut submit_after_edit=false;
                        if writable&&focus{
                            let has_ime=ctx.input(|i|i.events.iter().any(|x|matches!(x,Event::Ime(_))));
                            if !has_ime&&!self.composing{
                                // egui 的快捷键匹配会忽略多余的 Shift；这里必须严格区分换行和发送。
                                ctx.input_mut(|i|i.events.retain(|ev|{
                                    if let Event::Key{key:Key::Enter,pressed:true,modifiers,repeat,..}=ev&&modifiers.is_none(){
                                        submit_after_edit|=!*repeat;return false;
                                    }
                                    true
                                }));
                            }
                            if !has_ime&&!self.composing&&self.draft.text.is_empty(){
                                let mut action=None;
                                ctx.input_mut(|i|{
                                    i.events.retain(|ev|{
                                        match ev{Event::Text(s)if s=="/"||s=="@"=>{action=Some(s.clone());false},_=>true}
                                    });
                                });
                                if let Some(trigger)=action{
                                    if trigger=="/"{self.open_panel(true);}
                                    else{self.pick_files();}
                                }
                            }
                        }
                        if self.voice.active(){
                            ui.horizontal(|ui|{
                                spinner(ui);
                                ui.label(RichText::new(format!("{}  {:02}:{:02}",self.voice.label,self.voice.elapsed()/60,self.voice.elapsed()%60)).size(13.).color(c.accent));
                                ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                                    if icon(ui,Icon::Close,26.,"取消听写  Esc").clicked(){self.cancel_voice();}
                                });
                            });
                        }
                        ScrollArea::vertical().max_height(height).id_salt("prompt-scroll").show(ui,|ui|{
                            let pending=if self.voice.active(){format!("{}{}",self.draft.text,self.voice.partial)}else{String::new()};
                            if self.voice.active(){
                                ui.add(Label::new(RichText::new(if pending.is_empty(){"请说话…"}else{&pending}).size(15.)).wrap());
                            }else{
                                let result=ui.add_enabled(writable,TextEdit::multiline(&mut self.draft.text)
                                    .id(id).desired_rows(2).desired_width(f32::INFINITY).frame(false)
                                    .font(FontId::proportional(15.)).margin(Margin::symmetric(5,4))
                                    .hint_text("向 Codex 提问，输入 @ 添加文件，输入 / 使用技能")
                                    .return_key(KeyboardShortcut::new(Modifiers::SHIFT,Key::Enter)));
                                if writable&&self.focus{result.request_focus();self.focus=false;}
                                if submit_after_edit{self.submit();}
                            }
                        });
                        ui.add_space(5.);
                        ui.horizontal(|ui|{
                            ui.spacing_mut().item_spacing.x=3.;
                            let small=ui.available_width()<520.;
                            if icon(ui,Icon::Plus,32.,"添加附件或技能").clicked(){self.modal=Modal::Folder;}
                            let custom_full=self.options.access.is_empty()&&self.custom_full;
                            let tint=if self.options.access=="danger-full-access"||custom_full{c.warn}else{c.dim};
                            let access=if small{""}else{access_name(&self.options.access)};
                            if pill(ui,if self.options.access=="read-only"{Icon::Lock}else{Icon::Shield},access,tint,if custom_full{"配置已启用完全访问"}else{"权限模式"}).clicked(){self.modal=Modal::Access;}
                            ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                                let voice=self.voice.active();
                                let ready=!self.draft.files.is_empty()||!self.draft.text.trim().is_empty();
                                let working=self.working();
                                let enabled=if voice{!self.voice.ending}else{self.online&&self.inflight.is_none()&&(ready||working)};
                                let (r,x)=ui.allocate_exact_size(vec2(34.,34.),Sense::click());
                                let bg=if !enabled{c.active}else if voice||ready{Color32::from_rgb(44,99,197)}else{c.button};
                                ui.painter().circle_filled(r.center(),16.3,bg);
                                let symbol=if voice{Icon::Check}else if !ready&&working{Icon::Stop}else{Icon::ArrowUp};
                                let glyph=if !enabled{c.dim}else if !ready&&working&&!voice{c.bg}else{Color32::WHITE};
                                icons::draw(ui,symbol,r.center(),18.,glyph);
                                if x.on_hover_text(if voice{"完成听写"}else if !ready&&working{"停止生成"}else if working{"补充到当前任务"}else{"发送  Enter"}).clicked()&&enabled{
                                    if voice{self.toggle_voice();}else{self.submit();}
                                }
                                if !voice&&icon(ui,Icon::Mic,32.,"听写   Ctrl+Shift+D").clicked(){self.toggle_voice();}
                                if !voice{
                                    let name=self.current_model().map(|m|m.label.as_str()).unwrap_or(if self.options.model.is_empty(){"默认模型"}else{&self.options.model});
                                    let speed=tier(&self.options.speed);
                                    let caption=if ui.available_width()<124.{short(name,8)}else{format!("{}  {}",short(name,20),effort_name(&self.options.effort))};
                                    let natural=ui.fonts_mut(|f|f.layout_no_wrap(caption.clone(),FontId::proportional(13.2),c.ink).size().x)+24.;
                                    let size=ui.available_width().min(natural).clamp(54.,222.);
                                    let key=ui.add_sized([size,30.],Button::new(RichText::new(caption).size(13.2).color(c.ink)).truncate().corner_radius(16.));
                                    if key.on_hover_text("模型、推理强度与加速").clicked(){self.modal=Modal::Model;self.model_filter.clear();}
                                    if speed!="default"&&ui.available_width()>21.{
                                        let (r,x)=ui.allocate_exact_size(vec2(20.,30.),Sense::click());
                                        icons::draw(ui,Icon::Fast,r.center(),16.,c.accent);
                                        if x.on_hover_text(speed_name(speed)).clicked(){self.modal=Modal::Model;}
                                    }
                                }
                            });
                        });
                    });
                    ui.horizontal(|ui|{
                        let short_path=if self.selected.cwd.is_empty(){"选择文件夹".into()}else{app::basename(&self.selected.cwd)};
                        if pill(ui,Icon::Folder,&short(&short_path,18),c.dim,if self.selected.cwd.is_empty(){"当前工作目录"}else{&self.selected.cwd}).clicked(){if self.selected.id.is_empty(){self.modal=Modal::ProjectRoots;}else{self.choose_directory();}}
                        if let Some(t)=self.current()&& !t.branch.is_empty()&&ui.available_width()>350.{
                            if pill(ui,Icon::Git,&short(&t.branch,18),c.dim,"查看变更").clicked(){self.vcs_open=true;self.git();}
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                            if ui.small_button(if self.online{"0.177.4"}else{"重新连接"}).clicked(){
                                if self.online{self.show_settings();}else{self.refresh();}
                            }
                            if !self.token_usage.is_empty()&&ui.available_width()>116.{ui.label(RichText::new(&self.token_usage).size(12.).color(c.dim));}
                        });
                    });
                });
            });
        });
    }
    pub fn choose_directory(&mut self) {
        if !self.selected.id.is_empty() {
            crate::jobs::open_dir(Path::new(&self.selected.cwd));
            return;
        }
        if let Some(folder) = rfd::FileDialog::new()
            .set_title("选择当前对话的工作目录")
            .pick_folder()
        {
            let cwd = folder.to_string_lossy().to_string();
            let project = self
                .projects
                .iter()
                .find(|p| p.roots.iter().any(|x| x.eq_ignore_ascii_case(&cwd)))
                .map(|p| p.id.clone())
                .unwrap_or_default();
            self.selected.cwd = cwd;
            self.selected.project = project;
            self.focus = true;
        }
    }
    pub fn pick_files(&mut self) {
        if self.voice.active() {
            return;
        }
        if let Some(list) = rfd::FileDialog::new().set_title("添加附件").pick_files() {
            self.attachments(list);
        }
        self.focus = true;
    }
    fn stage(&mut self, ctx: &Context, c: Color) {
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(c.bg)
                    .inner_margin(Margin::symmetric(12, 6)),
            )
            .show(ctx, |ui| {
                let available = (ui.available_width() - 22.).clamp(180., 790.);
                let mut more = false;
                let current = ScrollArea::vertical()
                    .id_salt(("history", &self.selected.id))
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.set_max_width(available);
                            if self.loading {
                                spinner(ui);
                            } else if !self.history_cursor.is_empty()
                                && ui.button("读取更早消息").clicked()
                            {
                                more = true;
                            }
                            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                ui.set_width(available);
                                for (index, msg) in self.messages.iter_mut().enumerate() {
                                    // 未变的屏外消息沿用上次实测高度；窗口宽度或消息变动会自动重新布局。
                                    let (width, height) = msg.height.get();
                                    let here = ui.next_widget_position().y;
                                    let clip = ui.clip_rect().expand(140.);
                                    if height > 0.
                                        && (width - available).abs() < 0.5
                                        && !msg.pending
                                        && (here + height < clip.top() || here > clip.bottom())
                                    {
                                        // 屏外只留原文和高度，滚回时再解析，避免保留整段历史的第二份文本。
                                        if msg.formatted.get().is_some() {
                                            let _ = msg.formatted.take();
                                        }
                                        ui.allocate_space(vec2(available, height));
                                    } else {
                                        let actual = ui.push_id((&msg.id, index), |ui| {
                                            render_message(ui, msg, c)
                                        });
                                        msg.height.set((available, actual.response.rect.height()));
                                    }
                                }
                                if self.scroll {
                                    ui.scroll_to_cursor(Some(Align::BOTTOM));
                                    self.scroll = false;
                                }
                            });
                        });
                    });
                if more {
                    self.load_history(true);
                }
                let remain =
                    current.content_size.y - current.inner_rect.height() - current.state.offset.y;
                if remain > 140. {
                    Area::new(Id::new("scroll-bottom"))
                        .fixed_pos(current.inner_rect.center_bottom() - vec2(15., 38.))
                        .show(ctx, |ui| {
                            if ui
                                .add(Button::new("↓").min_size(vec2(30., 30.)).corner_radius(15.))
                                .on_hover_text("回到底部")
                                .clicked()
                            {
                                self.scroll = true;
                            }
                        });
                }
            });
    }
}

fn resize_edges(ctx: &Context) {
    if ctx.input(|i| i.viewport().maximized).unwrap_or(false) {
        return;
    }
    let Some(point) = ctx.pointer_hover_pos() else {
        return;
    };
    let rect = ctx.content_rect();
    let left = point.x - rect.left() < 4.;
    let right = rect.right() - point.x < 4.;
    let top = point.y - rect.top() < 4.;
    let bottom = rect.bottom() - point.y < 4.;
    use ResizeDirection::*;
    let (direction, cursor) = match (left, right, top, bottom) {
        (true, _, true, _) => (NorthWest, CursorIcon::ResizeNwSe),
        (_, true, true, _) => (NorthEast, CursorIcon::ResizeNeSw),
        (true, _, _, true) => (SouthWest, CursorIcon::ResizeNeSw),
        (_, true, _, true) => (SouthEast, CursorIcon::ResizeNwSe),
        (true, _, _, _) => (West, CursorIcon::ResizeHorizontal),
        (_, true, _, _) => (East, CursorIcon::ResizeHorizontal),
        (_, _, true, _) => (North, CursorIcon::ResizeVertical),
        (_, _, _, true) => (South, CursorIcon::ResizeVertical),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
    }
}
impl Studio {
    pub fn draw(&mut self, ctx: &Context) {
        self.pump();
        self.voice_tick();
        self.shortcuts(ctx);
        let c = color(ctx);
        ctx.input(|i| {
            for event in &i.events {
                match event {
                    Event::Ime(ImeEvent::Enabled | ImeEvent::Preedit(_)) => self.composing = true,
                    Event::Ime(ImeEvent::Disabled | ImeEvent::Commit(_)) => self.composing = false,
                    _ => (),
                }
            }
        });
        self.sidebar(ctx, c);
        self.toolbar(ctx, c);
        self.composer(ctx, c);
        self.stage(ctx, c);
        if self.approvals.is_empty() && self.modal == Modal::Closed {
            resize_edges(ctx);
        }
        self.panels(ctx, c);
        if let Some((msg, _)) = &self.toast {
            Area::new(Id::new("toast"))
                .anchor(Align2::CENTER_TOP, [0., 65.])
                .order(Order::Tooltip)
                .show(ctx, |ui| {
                    Frame::new()
                        .corner_radius(13.)
                        .fill(c.ink)
                        .inner_margin(Margin::symmetric(16, 10))
                        .show(ui, |ui| {
                            ui.set_max_width(535.);
                            ui.label(RichText::new(msg).color(c.bg).size(13.5));
                        });
                });
        }
    }
}

impl eframe::App for Studio {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.draw(ctx);
    }
}
