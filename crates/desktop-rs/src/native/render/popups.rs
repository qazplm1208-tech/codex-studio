//! 菜单项及推理强度滑杆，未提供的能力不做可点击占位。
use super::*;
use Target::{Fire, Popup};
type Entry = (Option<Icon>, String, Target, bool);
fn item(ic: Icon, title: &str, a: Target) -> Entry {
    (Some(ic), title.into(), a, false)
}
fn select(id: &str, text: &str, active: &str, action: Action) -> Entry {
    (None, text.into(), Fire(action), active == id)
}
fn command(id: &str) -> Target {
    Fire(Action::Command(id.to_string()))
}
impl Draw<'_> {
    pub(super) fn pop(&mut self, r: Rect, rad: f32) {
        self.c.shadow(r, rad, self.t.dark, true);
        self.c.fill(
            r.inset(-0.65),
            rad + 0.65,
            blend(
                self.t.pop,
                self.t.primary,
                if self.t.dark { 0.09 } else { 0.1 },
            ),
        );
        self.c.fill(r, rad, self.t.pop);
        self.f.add(r, Target::Quiet, "");
        self.f.popup_view = r
    }
    pub(super) fn fit(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        let w = w.min(self.l.w - 14.);
        let h = h.min(self.l.h - 18.);
        rect(
            x.clamp(7., (self.l.w - w - 7.).max(7.)),
            y.clamp(8., (self.l.h - h - 8.).max(8.)),
            w,
            h,
        )
    }
    fn item_list(&mut self, title: &str, entries: &[Entry], x: f32, y: f32, width: f32, up: bool) {
        let c = self.c;
        let t = self.t;
        let head = if title.is_empty() { 0. } else { 33. };
        let height = (entries.len() as f32 * 32. + 12. + head).clamp(44., self.l.h - 22.);
        let area = self.fit(x, if up { y - height } else { y }, width, height);
        self.pop(area, 15.);
        if head > 0. {
            self.label_limited(
                title,
                rect(area.x + 15., area.y + 5., area.w - 30., 28.),
                12.8,
                t.muted,
                500,
            );
            c.fill(
                rect(area.x + 13., area.y + head + 1., area.w - 26., 0.65),
                0.,
                t.edge,
            )
        }
        let view = rect(
            area.x + 5.,
            area.y + 6. + head,
            area.w - 10.,
            area.h - 12. - head,
        );
        self.f.popup_max = (entries.len() as f32 * 32. - view.h).max(0.);
        let offset = self.s.popup_scroll.min(self.f.popup_max);
        c.clip(view);
        let first = self.f.nodes.len();
        for (i, (ic, name, a, chosen)) in entries.iter().enumerate() {
            let r = rect(view.x, view.y + i as f32 * 32. - offset, view.w, 32.);
            if r.bottom() < view.y || r.y > view.bottom() {
                continue;
            }
            if self.hot(a, r) {
                c.fill(r, 9., t.field)
            }
            let fg = if *a == Target::Quiet {
                t.muted
            } else if matches!(a, Fire(Action::Archive(_))) {
                t.warn
            } else {
                t.primary
            };
            let mut tx = r.x + 10.;
            if let Some(i) = ic {
                icon(c, *i, (r.x + 16., r.cy()), 15.5, fg);
                tx = r.x + 31.;
            }
            let label_width = (r.right()
                - tx
                - if *chosen || matches!(a, Popup(_)) {
                    30.
                } else {
                    12.
                })
            .max(16.);
            self.label_limited(name, rect(tx, r.y, label_width, r.h), 13.333, fg, 400);
            if *chosen || matches!(a, Popup(_)) {
                icon(
                    c,
                    if *chosen { Icon::Check } else { Icon::Right },
                    (r.right() - 15., r.cy()),
                    14.,
                    fg,
                )
            }
            self.f.add(r, a.clone(), "")
        }
        self.clip_targets(first, view);
        c.pop();
        if self.f.popup_max > 0. {
            self.scrollbar(view, self.s.popup_scroll, self.f.popup_max)
        }
    }
    pub(super) fn scrollbar(&self, area: Rect, pos: f32, max: f32) {
        if max < 1. || area.h < 44. {
            return;
        }
        let b = (area.h * area.h / (area.h + max)).clamp(22., area.h);
        let y = area.y + (area.h - b) * (pos / max).clamp(0., 1.);
        self.c.fill(
            rect(area.right() - 4., y, 3.3, b),
            1.65,
            blend(self.t.pop, self.t.muted, 0.58),
        )
    }
    fn efforts(&mut self) {
        let s = self.s;
        let d = &s.data;
        let c = self.c;
        let t = self.t;
        let l = self.l;
        let r = l.effort;
        self.pop(r, 15.7);
        if d.speeds
            .iter()
            .any(|v| !matches!(v.id.as_str(), "" | "default" | "standard" | "normal"))
        {
            let a = rect(r.x + 5., r.y + 5., 24., 27.);
            self.icon_btn(
                a,
                Icon::Flash,
                15.,
                Popup(Menu::Speed),
                "速度",
                if matches!(d.speed.as_str(), "fast" | "priority" | "ultrafast") {
                    t.accent
                } else {
                    t.muted
                },
            );
        }
        let list = visible_choices(d).collect::<Vec<_>>();
        let selected = list
            .iter()
            .position(|v| v.id == d.effort)
            .unwrap_or_default();
        let forever = d.efforts.iter().find(|ch| is_persistent(&ch.id));
        let label = if s.effort_name().is_empty() {
            self.tr("推理强度", "Reasoning")
        } else {
            s.effort_name()
        };
        c.center(
            &c.truncate(label, r.w - 77., 14., 600),
            r.cx(),
            r.y + 20.,
            14.,
            t.strong,
            600,
        );
        let model = c.truncate(&s.model_name(), r.w - 76., 12., 400);
        let w = c.measure(&model, 12., 400);
        let link = rect(r.cx() - w / 2. - 12., r.y + 28., w + 24., 18.);
        c.center(&model, link.cx() - 6.8, link.cy() + 0.1, 12., t.muted, 400);
        icon(
            c,
            Icon::Right,
            (link.right() - 11., link.cy() + 0.1),
            10.6,
            t.muted,
        );
        self.f.add(link, Popup(Menu::Model), "选择模型");
        if let Some(default) = list.first()
            && !d.cloud
        {
            self.icon_btn(
                rect(r.right() - 32., r.y + 7., 24., 24.),
                Icon::Reset,
                16.,
                Fire(Action::Effort(default.id.clone())),
                "恢复首档推理强度",
                t.muted,
            );
        }
        let track = l.slider;
        let knob = l.slider_x(selected, list.len());
        let radius = 12.;
        let track_color = if t.dark { 0x404040 } else { 0xe8e8e8 };
        c.edge(
            track.inset(0.32),
            radius,
            if t.dark { 0x494949 } else { 0xdedede },
            0.7,
        );
        c.fill(track.inset(0.62), radius, track_color);
        let active = if s.forever() { track.right() } else { knob };
        if !list.is_empty() && (s.forever() || selected > 0) {
            c.clip(rect(track.x, track.y, active - track.x, track.h));
            c.fill(track, radius, t.accent);
            c.pop();
        }
        for (i, _) in list.iter().enumerate() {
            let x = l.slider_x(i, list.len());
            let color = if x < active {
                blend(t.accent, 0xffffff, 0.31)
            } else {
                if t.dark { 0x686868 } else { 0xb6b6b6 }
            };
            c.dot(x, track.cy(), 2., color);
        }
        if list.is_empty() {
            c.center(
                self.tr("无可选档位", "No effort options"),
                track.cx(),
                track.cy(),
                12.,
                t.muted,
                400,
            );
        } else {
            if !s.forever() {
                c.dot(
                    knob,
                    track.cy() + 0.2,
                    14.5,
                    if t.dark { 0x353535 } else { 0xdedede },
                );
                c.dot(knob, track.cy(), 13.9, 0xffffff);
            }
            self.f
                .add(track.inset(-3.), Target::Slider, "拖动选择推理强度")
        }
        let inf = rect(r.right() - 39.85, track.cy() - 14., 28., 28.);
        c.dot(
            inf.cx(),
            inf.cy(),
            14.5,
            if t.dark { 0x525252 } else { 0xe6e6e6 },
        );
        c.dot(
            inf.cx(),
            inf.cy(),
            14.,
            if s.forever() {
                t.accent
            } else if forever.is_some() {
                0xffffff
            } else {
                t.field
            },
        );
        icon(
            c,
            Icon::Infinity,
            inf.mid(),
            16.,
            if s.forever() {
                0xffffff
            } else if forever.is_some() {
                0x67696b
            } else {
                t.faint
            },
        );
        if let Some(i) = forever {
            let back = list.get(selected).map_or(i.id.clone(), |v| v.id.clone());
            self.f.add(
                inf,
                Fire(Action::Effort(if s.forever() {
                    back
                } else {
                    i.id.clone()
                })),
                "持续推理",
            )
        }
        self.f.add(
            rect(r.x + 35., r.y + 5., r.w - 70., 22.),
            Popup(Menu::Model),
            "切换模型",
        );
    }
    fn access(&mut self) {
        let s = self.s;
        let d = &s.data;
        let l = self.l;
        let c = self.c;
        let t = self.t;
        let total = d.permissions.len();
        if total == 0 {
            self.item_list(
                "权限模式",
                &[item(
                    Icon::Shield,
                    "打开官方窗口查看当前权限",
                    Fire(Action::Official),
                )],
                l.permission.x,
                l.permission.y - 7.,
                266.,
                true,
            );
            return;
        }
        let height = (28. + total as f32 * 43. + 7.).min(l.h - 26.);
        let pop = self.fit(l.permission.x, l.permission.y - height - 7., 302., height);
        self.pop(pop, 15.);
        c.label(
            self.tr(
                "应如何批准 ChatGPT 操作？",
                "How should actions be approved?",
            ),
            pop.x + 14.,
            pop.y + 15.,
            12.,
            t.muted,
            400,
        );
        let area = rect(pop.x + 5., pop.y + 28., pop.w - 10., pop.h - 35.);
        self.f.popup_max = (total as f32 * 43. - area.h).max(0.);
        c.clip(area);
        let start = self.f.nodes.len();
        for (i, item) in d.permissions.iter().enumerate() {
            let r = rect(
                area.x,
                area.y + i as f32 * 43. - s.popup_scroll.min(self.f.popup_max),
                area.w,
                43.,
            );
            let row = Fire(Action::Access(item.id.clone()));
            if self.hot(&row, r) {
                c.fill(r, 9., t.field)
            }
            let full = is_full(&item.id) || (item.id.is_empty() && item.label.contains("完全访问"));
            let selected = d.access == item.id;
            let fg = if full { t.warn } else { t.primary };
            let muted = if full { t.warn } else { t.muted };
            let desc = if full && item.id.is_empty() {
                "配置允许完全访问电脑和互联网"
            } else if full {
                "可不受限制地访问互联网和你电脑上的任何文件"
            } else if item.id.contains("auto") || item.label.contains("帮我") {
                "仅对检测到的风险操作请求批准"
            } else if item.id.contains("config")
                || item.id.contains("custom")
                || item.label.contains("自定义")
            {
                "使用 config.toml 中定义的权限"
            } else if item.id.contains("read-only") {
                "只读访问工作区中的文件"
            } else {
                "编辑外部文件和使用互联网时始终询问"
            };
            self.label_limited(
                &item.label,
                rect(r.x + 9., r.y + 3., r.w - 36., 19.),
                13.333,
                fg,
                400,
            );
            self.label_limited(
                desc,
                rect(r.x + 9., r.y + 20., r.w - 32., 17.),
                11.9,
                muted,
                400,
            );
            if selected {
                icon(c, Icon::Check, (r.right() - 17., r.cy()), 15., fg)
            }
            self.f.add(r, row, "")
        }
        self.clip_targets(start, area);
        c.pop();
    }
    fn search(&mut self) {
        let t = self.t;
        let c = self.c;
        let l = self.l;
        let s = self.s;
        let d = &s.data;
        let width = 485_f32.min(l.w - 26.);
        let area = self.fit(
            (l.w - width) / 2.,
            (l.h * 0.17).min(110.),
            width,
            (l.h - 113.).min(421.),
        );
        self.pop(area, 18.);
        let header = rect(area.x + 12., area.y + 10., area.w - 24., 34.);
        icon(c, Icon::Search, (header.x + 11., header.cy()), 17., t.muted);
        self.icon_btn(
            rect(header.right() - 28., header.y + 3., 28., 28.),
            Icon::Close,
            15.,
            Target::Dismiss,
            "关闭",
            t.muted,
        );
        let field = rect(header.x + 31., header.y + 4., header.w - 67., 24.);
        if s.input == Input::Search {
            self.f.edit = Some(field);
            self.f.editor_fill = Some(t.pop)
        } else {
            self.label_limited(
                if s.filter.is_empty() {
                    self.tr("搜索对话", "Search chats")
                } else {
                    &s.filter
                },
                field,
                14.,
                if s.filter.is_empty() {
                    t.faint
                } else {
                    t.primary
                },
                400,
            )
        }
        self.f.add(field, Target::Text(Input::Search), "");
        c.fill(
            rect(area.x + 1., header.bottom() + 8., area.w - 2., 0.7),
            0.,
            t.edge,
        );
        let list = if s.filter.trim().is_empty() {
            &d.threads
        } else {
            &d.search_results
        };
        let view = rect(
            area.x + 7.,
            header.bottom() + 18.,
            area.w - 14.,
            area.h - 70.,
        );
        let start = self.f.nodes.len();
        c.clip(view);
        if list.is_empty() {
            c.center(
                if d.searching {
                    "正在搜索…"
                } else {
                    "未找到匹配的对话"
                },
                view.cx(),
                view.y + 29.,
                14.,
                t.muted,
                400,
            )
        }
        self.f.popup_max = (list.len() as f32 * 42. - view.h).max(0.);
        for (i, z) in list.iter().enumerate() {
            let r = rect(
                view.x,
                view.y + i as f32 * 42. - s.popup_scroll.min(self.f.popup_max),
                view.w,
                42.,
            );
            if r.bottom() < view.y || r.y > view.bottom() {
                continue;
            }
            let action = Fire(Action::Select(z.id.clone()));
            if self.hot(&action, r) {
                c.fill(r, 9., t.field)
            }
            icon(c, Icon::Clock, (r.x + 16., r.cy()), 15., t.muted);
            self.label_limited(
                &z.title,
                rect(r.x + 33., r.y, r.w - 45., r.h),
                14.,
                t.primary,
                400,
            );
            self.f.add(r, action, "");
        }
        self.clip_targets(start, view);
        c.pop();
        self.scrollbar(view, s.popup_scroll.min(self.f.popup_max), self.f.popup_max)
    }
    pub(super) fn popups(&mut self) {
        let l = self.l;
        let s = self.s;
        let d = &s.data;
        self.backdrop(if s.menu == Menu::Search { 0.19 } else { 0. });
        self.f.edit = None;
        match s.menu {
            Menu::None => (),
            Menu::Search => self.search(),
            Menu::Effort => self.efforts(),
            Menu::Access => self.access(),
            Menu::Speed | Menu::Model => {
                let (speed, list) = if s.menu == Menu::Speed {
                    (true, &d.speeds)
                } else {
                    (false, &d.models)
                };
                let current = if speed { &d.speed } else { &d.model };
                let mut entries: Vec<_> = list
                    .iter()
                    .map(|Choice { id, label }| {
                        select(
                            id,
                            label,
                            current,
                            if speed {
                                Action::Speed(id.clone())
                            } else {
                                Action::Model(id.clone())
                            },
                        )
                    })
                    .collect();
                if entries.is_empty() {
                    entries.push(item(Icon::Clock, "正在获取可用选项…", Target::Quiet))
                }
                entries.push(item(Icon::Back, "返回推理强度", Popup(Menu::Effort)));
                self.item_list(
                    if speed { "速度" } else { "模型" },
                    &entries,
                    l.effort.x,
                    l.model.y - 8.,
                    l.effort.w,
                    true,
                )
            }
            Menu::Product => self.item_list(
                "",
                &[
                    item(
                        Icon::Computer,
                        "ChatGPT Work · 官方窗口",
                        Fire(Action::Official),
                    ),
                    (Some(Icon::Brand), "Codex".into(), Target::Dismiss, true),
                ],
                11.,
                80.,
                240.,
                false,
            ),
            Menu::More => {
                let mut entries = vec![
                    item(Icon::Plugin, "插件", Fire(Action::Plugins)),
                    item(Icon::Search, "工作区搜索", command("workspace-search")),
                    item(Icon::Tools, "性能与资源", Fire(Action::Performance)),
                    item(Icon::Grid, "蜂群", Fire(Action::Swarm)),
                    item(Icon::Terminal, "终端", command("terminal")),
                    item(Icon::Code, "查看更改", command("diff")),
                ];
                if d.cloud {
                    entries.push(item(Icon::Dot, "dot", Fire(Action::Dot)))
                }
                entries.push(item(Icon::Skydive, "打开 Skydive", Fire(Action::Skydive)));
                entries.push(item(
                    Icon::Computer,
                    "在官方窗口中打开",
                    Fire(Action::Official),
                ));
                self.item_list(
                    "",
                    &entries,
                    12.,
                    l.railrows - 28. - s.rail_scroll,
                    229.,
                    false,
                );
            }
            Menu::Machine => self.item_list(
                "",
                &[
                    (
                        Some(Icon::Laptop),
                        self.tr("此电脑", "This computer").into(),
                        Target::Dismiss,
                        true,
                    ),
                    item(
                        Icon::Computer,
                        "在官方窗口选择其他环境",
                        Fire(Action::Official),
                    ),
                ],
                l.tray.x,
                l.tray.y - 6.,
                244.,
                true,
            ),
            Menu::Project => {
                let mut entries = vec![item(
                    Icon::FolderAdd,
                    "打开文件夹…",
                    Fire(Action::ChooseFolder),
                )];
                for p in &d.projects {
                    entries.push(select(
                        &p.id,
                        &p.label,
                        &d.project,
                        Action::Project(p.id.clone()),
                    ))
                }
                self.item_list("项目", &entries, l.tray.x + 81., l.tray.y - 6., 268., true)
            }
            Menu::Profile => {
                let mut entries = vec![
                    item(Icon::Gear, "设置", Fire(Action::Settings)),
                    item(Icon::Sun, "外观", Popup(Menu::Theme)),
                    item(Icon::Tools, "性能与资源", Fire(Action::Performance)),
                    item(Icon::Grid, "蜂群", Fire(Action::Swarm)),
                    item(Icon::Archive, "已归档的对话", command("archived")),
                    item(Icon::Reset, "检查更新", Fire(Action::Update)),
                    item(Icon::Skydive, "打开 Skydive", Fire(Action::Skydive)),
                    item(Icon::Computer, "在官方窗口中打开", Fire(Action::Official)),
                ];
                if d.cloud {
                    entries.insert(0, item(Icon::Clock, "查看剩余额度", Fire(Action::Quota)));
                    entries.insert(1, item(Icon::Dot, "打开 dot", Fire(Action::Dot)))
                }
                self.item_list(
                    &format!("{}   {}", s.account(), d.plan),
                    &entries,
                    9.,
                    l.h - 43.,
                    243.,
                    true,
                )
            }
            Menu::Theme => {
                let current = if d.theme.is_empty() {
                    "system"
                } else {
                    &d.theme
                };
                self.item_list(
                    "外观",
                    &[
                        select(
                            "system",
                            "跟随系统",
                            current,
                            Action::Theme("system".into()),
                        ),
                        select("light", "浅色", current, Action::Theme("light".into())),
                        select("dark", "深色", current, Action::Theme("dark".into())),
                    ],
                    10.,
                    l.h - 43.,
                    186.,
                    true,
                )
            }
            Menu::Attachments => {
                let entries = d
                    .files
                    .iter()
                    .enumerate()
                    .map(|(i, file)| {
                        let title = std::path::Path::new(file)
                            .file_name()
                            .and_then(|p| p.to_str())
                            .unwrap_or(file);
                        item(Icon::Close, title, Fire(Action::RemoveFile(i)))
                    })
                    .collect::<Vec<_>>();
                self.item_list(
                    "已添加的附件 · 点选移除",
                    &entries,
                    l.input.x + 11.,
                    l.input.y - 7.,
                    288.,
                    true,
                )
            }
            Menu::Add => {
                let mut items = vec![
                    item(Icon::Image, "添加文件或图片", Fire(Action::AddFiles)),
                    item(Icon::Folder, "打开项目", Fire(Action::ChooseFolder)),
                    item(Icon::Skills, "技能", Fire(Action::Skills)),
                    item(Icon::Plugin, "插件", Fire(Action::Plugins)),
                    item(
                        Icon::Mic,
                        if d.listening {
                            "停止听写"
                        } else {
                            "听写"
                        },
                        Fire(Action::Voice),
                    ),
                ];
                if d.busy {
                    items.insert(0, item(Icon::Cancel, "停止生成", Fire(Action::Stop)))
                }
                self.item_list("", &items, l.input.x + 6., l.tools_y - 22., 212., true)
            }
            Menu::Right => self.item_list(
                "",
                &[
                    item(Icon::Tools, "性能与资源", Fire(Action::Performance)),
                    item(Icon::Grid, "蜂群", Fire(Action::Swarm)),
                    item(Icon::Terminal, "终端", command("terminal")),
                    item(Icon::Code, "查看更改", command("diff")),
                    item(Icon::Folder, "打开工作目录", command("open-folder")),
                    item(Icon::Computer, "在官方窗口中打开", Fire(Action::Official)),
                ],
                l.w - 238.,
                76.,
                224.,
                false,
            ),
            Menu::Selection => {
                let mut entries = vec![];
                if let Some(sel) = &s.selection
                    && sel.start != sel.end
                {
                    entries.push(item(
                        Icon::Copy,
                        "复制选中文字    Ctrl+C",
                        Target::CopySelected,
                    ))
                }
                if let Some(sel) = &s.selection
                    && let Some(run) = self.f.runs.get(sel.start.0)
                    && let Some(m) = d.messages.get(run.message)
                {
                    entries.push(item(
                        Icon::Note,
                        "复制完整消息",
                        Target::Copy(run.message, 0, m.text.len()),
                    ));
                }
                if entries.is_empty() {
                    entries.push(item(
                        Icon::Computer,
                        "在官方窗口打开",
                        Fire(Action::Official),
                    ))
                }
                self.item_list("", &entries, s.menu_origin.0, s.menu_origin.1, 209., false)
            }
            Menu::Thread => {
                let id = &s.selected_thread;
                let pinned = d
                    .threads
                    .iter()
                    .find(|v| v.id == *id)
                    .is_some_and(|v| v.pinned);
                let mut entries = vec![
                    item(
                        Icon::Pin,
                        if pinned { "取消置顶" } else { "置顶" },
                        Fire(Action::Pin(id.clone())),
                    ),
                    item(Icon::New, "重命名", command(&format!("rename:{id}"))),
                    item(Icon::Archive, "归档", Fire(Action::Archive(id.clone()))),
                ];
                if *id == d.active_id {
                    entries.push(item(
                        Icon::Computer,
                        "在官方窗口中打开",
                        Fire(Action::Official),
                    ))
                }
                self.item_list(
                    "",
                    &entries,
                    s.menu_origin.0,
                    s.menu_origin.1 + 8.,
                    210.,
                    false,
                )
            }
            Menu::Top(n) => {
                let entries = match n {
                    0 => vec![
                        item(Icon::New, "新对话    Ctrl+N", Fire(Action::New)),
                        item(Icon::Folder, "打开文件夹…", Fire(Action::ChooseFolder)),
                        item(Icon::Gear, "设置    Ctrl+,", Fire(Action::Settings)),
                        item(Icon::Close, "关闭窗口    Alt+F4", Fire(Action::Close)),
                    ],
                    1 => vec![
                        item(Icon::Search, "搜索对话    Ctrl+K", Popup(Menu::Search)),
                        item(
                            Icon::Search,
                            "工作区搜索    Ctrl+Shift+F",
                            command("workspace-search"),
                        ),
                        item(Icon::Copy, "全选输入    Ctrl+A", Target::SelectAll),
                        item(Icon::Note, "粘贴    Ctrl+V", Target::Paste),
                    ],
                    2 => vec![
                        item(Icon::Panel, "切换侧栏    Ctrl+B", Target::Rail),
                        item(Icon::Plus, "放大    Ctrl++", Target::Zoom(1)),
                        item(Icon::More, "缩小    Ctrl+-", Target::Zoom(-1)),
                        item(Icon::Reset, "重置大小    Ctrl+0", Target::Zoom(0)),
                        item(Icon::Terminal, "终端", command("terminal")),
                        item(Icon::Tools, "性能与资源", Fire(Action::Performance)),
                    ],
                    _ => vec![
                        item(Icon::Computer, "在官方窗口中打开", Fire(Action::Official)),
                        item(Icon::Reset, "检查更新", Fire(Action::Update)),
                        item(Icon::Gear, "设置", Fire(Action::Settings)),
                    ],
                };
                self.item_list(
                    "",
                    &entries,
                    (if d.sheet.is_some() { 10. } else { 106. }) + n as f32 * 45.,
                    34.,
                    220.,
                    false,
                )
            }
        }
    }
}
