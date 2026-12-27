//! 仅由壳层负责几何、绘图和命中区域。尺寸按原版桌面 100%/150% 的可见元素标定。
use super::{
    api::{Action, Choice},
    history::History,
    icons::{Icon, icon},
    paint::{Canvas, Color, Point, Rect, blend, rect},
    state::*,
};
use std::{
    f32::consts::{PI, TAU},
    time::Instant,
};

mod popups;
mod sheets;
#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub edge: Color,
    pub bg: Color,
    pub rail: Color,
    pub active: Color,
    pub hover: Color,
    pub primary: Color,
    pub secondary: Color,
    pub muted: Color,
    pub faint: Color,
    pub header: Color,
    pub tray: Color,
    pub card: Color,
    pub border: Color,
    pub pop: Color,
    pub field: Color,
    pub accent: Color,
    pub strong: Color,
    pub button: Color,
    pub warn: Color,
    pub brand: Color,
    pub dark: bool,
}
impl Palette {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                edge: 0x2e2e2e,
                bg: 0x181818,
                rail: 0x1c1c1c,
                active: 0x2e2e2e,
                hover: 0x262626,
                primary: 0xdfdfdf,
                secondary: 0xb4b4b4,
                muted: 0x8b8b8b,
                faint: 0x575757,
                header: 0x8f8f8f,
                tray: 0x282828,
                card: 0x363636,
                border: 0x424242,
                pop: 0x2c2c2c,
                field: 0x3f3f3f,
                accent: 0x259cff,
                strong: 0x91caff,
                button: 0x929292,
                warn: 0xff995c,
                brand: 0x545454,
                dark,
            }
        } else {
            Self {
                edge: 0xe7e7e7,
                bg: 0xffffff,
                rail: 0xf9f9f9,
                active: 0xebeced,
                hover: 0xf1f1f1,
                primary: 0x1a1c1f,
                secondary: 0x47494c,
                muted: 0x8c8d8f,
                faint: 0xc7c7c8,
                header: 0x8c8d8f,
                tray: 0xf4f4f4,
                card: 0xffffff,
                border: 0xeaeaea,
                pop: 0xffffff,
                field: 0xf3f3f3,
                accent: 0x008bff,
                strong: 0x005cbb,
                button: 0x8c8d8f,
                warn: 0xc64913,
                brand: 0xbababb,
                dark,
            }
        }
    }
}
pub(super) struct Draw<'a> {
    pub c: &'a Canvas,
    pub s: &'a State,
    pub l: Layout,
    pub t: Palette,
    pub f: Frame,
}
impl Draw<'_> {
    fn tr<'a>(&self, cn: &'a str, en: &'a str) -> &'a str {
        self.s.tr(cn, en)
    }
    fn hot(&self, a: &Target, r: Rect) -> bool {
        self.s.hover.as_ref() == Some(a) && r.contains(self.s.cursor)
    }
    fn icon_btn(&mut self, r: Rect, ic: Icon, side: f32, a: Target, help: &str, color: Color) {
        if self.hot(&a, r) {
            self.c
                .fill(r, 7., if self.t.dark { 0x383838 } else { 0xededed })
        }
        icon(self.c, ic, r.mid(), side, color);
        self.f.add(r, a, help);
    }
    fn label_limited(&self, text: &str, r: Rect, size: f32, color: Color, weight: u16) {
        if r.w < 4. {
            return;
        }
        self.c.clip(r);
        self.c.label(
            &self.c.truncate(text, r.w, size, weight),
            r.x,
            r.cy(),
            size,
            color,
            weight,
        );
        self.c.pop();
    }
    fn area(&self) {
        let c = self.c;
        let t = self.t;
        let b = self.l.body;
        let p = 1. / self.l.scale;
        let rounded = b.x > 0.;
        let r = rect(b.x - p, b.y - p, b.w + 24. + p, b.h + 2. * p);
        c.fill(r, if rounded { 13. } else { 0. }, t.edge);
        c.fill(r.inset(p), if rounded { 12. } else { 0. }, t.bg);
    }
    fn header(&mut self) {
        let l = self.l;
        let s = self.s;
        let c = self.c;
        let t = self.t;
        let has_sheet = s.data.sheet.is_some();
        let w = l.w;
        let mut base = 96.;
        if !has_sheet {
            self.icon_btn(
                rect(5., 4., 30., 28.),
                Icon::Panel,
                16.,
                Target::Rail,
                "切换侧栏    Ctrl+B",
                t.muted,
            );
            for (x, go, ic, can, help) in [
                (
                    54.,
                    Action::Back,
                    Icon::Left,
                    s.data.can_back,
                    "后退    Alt+←",
                ),
                (
                    88.,
                    Action::Forward,
                    Icon::Right,
                    s.data.can_forward,
                    "前进    Alt+→",
                ),
            ] {
                let r = rect(x - 14., 4., 28., 28.);
                if can {
                    self.icon_btn(r, ic, 15., Target::Fire(go), help, t.muted)
                } else {
                    icon(c, ic, r.mid(), 15., t.faint)
                }
            }
        } else {
            base = 0.;
        }
        let labels = if s.en {
            ["File", "Edit", "View", "Help"]
        } else {
            ["文件", "编辑", "视图", "帮助"]
        };
        for (i, &title) in labels.iter().enumerate() {
            let x = base
                + if s.en {
                    [21., 65., 112., 165.][i]
                } else {
                    [20., 65., 110., 155.][i]
                };
            if x + 34. >= w - 139. {
                break;
            }
            let text_width = c.measure(title, 14., 400);
            let r = rect(x - 9., 4., text_width + 18., 28.);
            let a = Target::Popup(Menu::Top(i as u8));
            if self.hot(&a, r) || s.menu == Menu::Top(i as u8) {
                c.fill(r, 6., t.active)
            }
            c.label(title, x, 18., 14., t.muted, 400);
            self.f.add(r, a, "")
        }
        for (i, a) in [
            Target::Fire(Action::Close),
            Target::Maximize,
            Target::Minimize,
        ]
        .into_iter()
        .enumerate()
        {
            let r = rect(w - 46. * (1 + i) as f32, 0., 46., 36.);
            let hot = self.hot(&a, r);
            if hot {
                c.fill(r, 0., if i == 0 { 0xe81123 } else { t.active })
            }
            let fg = if hot && i == 0 || s.dark() {
                0xffffff
            } else {
                0x202020
            };
            let x = l.px(r.cx());
            let y = l.px(18.7);
            match i {
                0 => {
                    c.line((x - 4.3, y - 4.3), (x + 4.3, y + 4.3), fg, 1.4);
                    c.line((x - 4.3, y + 4.3), (x + 4.3, y - 4.3), fg, 1.4);
                }
                1 => {
                    if s.maximized {
                        c.edge(rect(x - 2.7, y - 4.8, 7.6, 7.6), 1.1, fg, 1.);
                        let inner = rect(x - 4.65, y - 2.8, 7.7, 7.7);
                        c.fill(inner, 1., if hot { t.active } else { t.rail });
                        c.edge(inner, 1.1, fg, 1.);
                    } else {
                        c.edge(rect(x - 4.15, y - 4.15, 8.5, 8.5), 1.4, fg, 1.28)
                    }
                }
                _ => c.fill(rect(x - 5., y - 0.67, 10., 1.34), 0., fg),
            }
            self.f.add(r, a, "");
        }
    }
    fn row(&mut self, y: f32, text: &str, ic: Icon, action: Target, active: bool) {
        let t = self.t;
        let c = self.c;
        let r = rect(8., self.l.px(y - 15.), self.l.rail - 26., 30.);
        if active || self.hot(&action, r) {
            c.fill(r, 10., if active { t.active } else { t.hover })
        }
        let fg = if active { t.primary } else { t.secondary };
        icon(c, ic, (24., y), 16., fg);
        self.label_limited(text, rect(40., y - 15., r.right() - 44., 30.), 14., fg, 400);
        self.f.add(r, action, "")
    }
    fn rail(&mut self) {
        use Target::{Fire, Popup};
        let c = self.c;
        let l = self.l;
        let s = self.s;
        let d = &s.data;
        let t = self.t;
        let w = l.rail;
        if w < 100. {
            return;
        }
        if l.overlay {
            self.backdrop(0.26);
            c.fill(rect(0., 36., w, l.h - 36.), 0., t.rail);
        }
        if d.sheet.is_some() {
            self.sheet_rail();
            return;
        }
        let idrow = rect(10., 43., 85., 32.);
        let product = Popup(Menu::Product);
        if self.hot(&product, idrow) || s.menu == Menu::Product {
            c.fill(idrow, 8., t.active)
        }
        c.text_at("Codex", 15.5, 57.9, 18.4, t.secondary, 600, 3, 0., 57.);
        icon(c, Icon::Down, (85.5, 59.5), 13., t.muted);
        self.f.add(idrow, product, "切换到官方窗口");
        self.icon_btn(
            rect(w - 46., 45., 28., 28.),
            Icon::Search,
            16.,
            Popup(Menu::Search),
            "搜索对话    Ctrl+K",
            t.muted,
        );
        let max_y = l.h - 46.;
        let top = 81.;
        self.f.rail_view = rect(0., top, w, max_y - top);
        c.clip(self.f.rail_view);
        let clipped_start = self.f.nodes.len();
        let y = 105. - s.rail_scroll;
        self.row(
            y,
            self.tr("新对话", "New chat"),
            Icon::New,
            Fire(Action::New),
            s.is_blank(),
        );
        self.row(
            y + 31.,
            self.tr("技能", "Skills"),
            Icon::Skills,
            Fire(Action::Skills),
            false,
        );
        if d.cloud {
            self.row(y + 62., "dot", Icon::Dot, Fire(Action::Dot), false)
        }
        self.row(
            y + if d.cloud { 93. } else { 62. },
            self.tr("更多", "More"),
            Icon::Grid,
            Popup(Menu::More),
            false,
        );
        let title_y = l.railrows - s.rail_scroll;
        let r = rect(11., title_y - 14., 91., 28.);
        c.label(
            self.tr("项目", "Projects"),
            16.,
            title_y,
            14.,
            t.header,
            600,
        );
        self.f.add(r, Target::ToggleProjects, "展开或折叠项目");
        if self.f.rail_view.contains(s.cursor) && (s.cursor.1 - title_y).abs() < 19. {
            self.icon_btn(
                rect(w - 47., title_y - 12., 23., 24.),
                Icon::FolderAdd,
                14.,
                Fire(Action::ChooseFolder),
                "添加项目",
                t.muted,
            );
        }
        let mut row_y = title_y + 38.;
        if s.projects {
            if d.projects.is_empty() {
                c.label(
                    self.tr("暂无项目", "No projects"),
                    16.,
                    row_y,
                    14.,
                    t.faint,
                    400,
                );
                row_y += 31.;
            } else {
                for p in &d.projects {
                    if row_y > top - 15. && row_y < max_y + 15. {
                        self.row(
                            row_y,
                            &p.label,
                            Icon::Folder,
                            Fire(Action::Project(p.id.clone())),
                            p.id == d.project,
                        );
                    }
                    row_y += 31.;
                }
            }
        } else {
            row_y -= 8.;
        }
        row_y += 18.;
        c.label(self.tr("最近", "Recents"), 16., row_y, 14., t.header, 600);
        self.f.add(
            rect(11., row_y - 13., 84., 27.),
            Target::ToggleRecents,
            "展开或折叠最近对话",
        );
        if self.f.rail_view.contains(s.cursor) && (s.cursor.1 - row_y).abs() < 17. {
            icon(
                c,
                Icon::Down,
                (if s.en { 76. } else { 53. }, row_y),
                14.,
                t.muted,
            );
            self.icon_btn(
                rect(w - 48., row_y - 12., 24., 24.),
                Icon::More,
                14.,
                Fire(Action::Command("recents".into())),
                "对话列表选项",
                t.muted,
            )
        }
        row_y += 34.5;
        if s.recents {
            if d.threads.is_empty() {
                c.label(
                    if d.loading {
                        self.tr("正在加载…", "Loading…")
                    } else {
                        self.tr("暂无对话", "No recent chats")
                    },
                    16.,
                    row_y,
                    14.,
                    t.faint,
                    400,
                );
                row_y += 31.;
            }
            for thread in &d.threads {
                if row_y > top - 15. && row_y < max_y + 15. {
                    let active = thread.id == d.active_id;
                    let a = Fire(Action::Select(thread.id.clone()));
                    let r = rect(8., self.l.px(row_y - 15.), w - 26., 30.);
                    let hovered =
                        r.contains(s.cursor) && s.menu == Menu::None && d.prompt.is_none();
                    let fill = if active {
                        t.active
                    } else if hovered {
                        t.hover
                    } else {
                        t.rail
                    };
                    if active || hovered {
                        c.fill(r, 10., fill)
                    }
                    let ind = thread.busy || thread.unread || thread.pinned;
                    let clip_end = r.right()
                        - if hovered {
                            66.
                        } else if ind {
                            34.
                        } else {
                            11.
                        };
                    let hot = rect(16., row_y - 14., clip_end - 16., 28.);
                    c.clip(hot);
                    let title = if thread.title.is_empty() {
                        self.tr("新对话", "New chat")
                    } else {
                        &thread.title
                    };
                    let name = title.split('\n').next().unwrap_or("");
                    let mut text = name.chars().take(90).collect::<String>();
                    if text.len() != name.len() {
                        text.push('…')
                    }
                    c.label(
                        &text,
                        16.,
                        row_y,
                        14.,
                        if active { t.primary } else { t.secondary },
                        400,
                    );
                    c.pop();
                    if c.measure(&text, 14., 400) > hot.w {
                        for step in 0..12 {
                            let u = step as f32;
                            c.alpha(
                                rect(clip_end - 12. + u, row_y - 14., 1.25, 28.),
                                0.,
                                fill,
                                u / 11.,
                            )
                        }
                    }
                    self.f.add(r, a, "");
                    if hovered {
                        self.icon_btn(
                            rect(r.right() - 55., row_y - 12., 24., 24.),
                            Icon::Pin,
                            13.5,
                            Fire(Action::Pin(thread.id.clone())),
                            if thread.pinned {
                                "取消置顶"
                            } else {
                                "置顶"
                            },
                            t.muted,
                        );
                        self.icon_btn(
                            rect(r.right() - 30., row_y - 12., 24., 24.),
                            Icon::Archive,
                            13.5,
                            Fire(Action::Archive(thread.id.clone())),
                            "归档",
                            t.muted,
                        );
                    } else if thread.busy {
                        c.ring(r.right() - 18., row_y, 5., t.border, 1.6);
                        c.arc(r.right() - 18., row_y, 5., -PI / 2., PI / 4., t.accent, 1.6);
                    } else if thread.unread {
                        c.dot(r.right() - 18., row_y, 4., t.accent)
                    } else if thread.pinned {
                        icon(c, Icon::Pin, (r.right() - 18., row_y), 13., t.muted)
                    }
                }
                row_y += 31.;
            }
            if d.can_more {
                self.row(
                    row_y,
                    self.tr("显示更多", "Show more"),
                    Icon::Down,
                    Fire(Action::More),
                    false,
                );
                row_y += 31.;
            }
        }
        self.f.rail_max = (row_y + s.rail_scroll - max_y).max(0.);
        c.pop();
        self.clip_targets(clipped_start, self.f.rail_view);
        let y = l.h - 22.;
        let quota = d.cloud && d.quota.is_some();
        let profile = rect(
            8.,
            y - 16.,
            w - if d.cloud {
                if quota { 95. } else { 52. }
            } else {
                16.
            },
            32.,
        );
        if self.hot(&Popup(Menu::Profile), profile) || s.menu == Menu::Profile {
            c.fill(profile, 8., t.hover)
        }
        if d.cloud {
            c.dot(25., y, 9., if t.dark { 0x646a6d } else { 0x849194 });
            let initial = s
                .account()
                .split_whitespace()
                .filter_map(|z| z.chars().next())
                .take(2)
                .collect::<String>();
            c.center(
                &initial.to_uppercase(),
                25.,
                y - 0.25,
                if initial.is_ascii() { 7.4 } else { 9. },
                0xffffff,
                500,
            );
        } else {
            icon(c, Icon::Gear, (24., y), 16., t.muted)
        }
        self.label_limited(
            s.account(),
            rect(39., y - 14., profile.right() - 45., 28.),
            14.,
            t.muted,
            400,
        );
        self.f.add(profile, Popup(Menu::Profile), "设置和账号");
        if quota {
            let r = rect(w - 84., y - 15., 36., 30.);
            let m = d.quota.unwrap_or_default().clamp(0., 100.);
            let fg = if m < 10. {
                t.warn
            } else {
                blend(t.muted, t.primary, 0.36)
            };
            c.ring(
                r.cx(),
                y,
                11.,
                if t.dark { 0x444444 } else { 0xdddddd },
                1.9,
            );
            if m > 0. {
                c.arc(r.cx(), y, 11., -PI / 2., -PI / 2. + TAU * m / 100., fg, 1.9)
            }
            c.poly(
                &[
                    (r.cx(), y - 4.7),
                    (r.cx() + 4.7, y),
                    (r.cx(), y + 4.7),
                    (r.cx() - 4.7, y),
                ],
                t.faint,
                0.,
                true,
            );
            self.f
                .add(r, Fire(Action::Quota), &format!("剩余额度 {m:.0}%"))
        }
        if d.cloud {
            let r = rect(w - 45., y - 16., 36., 32.);
            if self.hot(&Fire(Action::Skydive), r) {
                c.dot(r.cx(), r.cy(), 17.5, t.active)
            }
            icon(
                c,
                Icon::Skydive,
                r.mid(),
                25.,
                blend(t.muted, t.faint, 0.25),
            );
            self.f.add(r, Fire(Action::Skydive), "打开 Skydive");
        }
        if !l.overlay {
            self.f.add(
                rect(w - 3., 38., 6., l.h - 38.),
                Target::ResizeRail,
                "拖动调整侧栏宽度",
            );
        }
    }
    fn clip_targets(&mut self, start: usize, clip: Rect) {
        for item in self.f.nodes.iter_mut().skip(start) {
            let x = item.r.x.max(clip.x);
            let y = item.r.y.max(clip.y);
            item.r = rect(
                x,
                y,
                item.r.right().min(clip.right()) - x,
                item.r.bottom().min(clip.bottom()) - y,
            );
        }
    }
    fn main_bar(&mut self) {
        let s = self.s;
        let c = self.c;
        let t = self.t;
        let l = self.l;
        let right = l.w - 28.5;
        if !s.is_blank() {
            let left = l.body.x + 21.3;
            let r = rect(left, 44., (right - left - 89.).max(55.), 30.);
            let title = c.truncate(&s.data.title, r.w - 6., 13., 500);
            c.label(&title, r.x, r.cy(), 13., t.primary, 500);
            let end = (r.x + c.measure(&title, 13., 500) + 17.).min(r.right() + 17.);
            icon(c, Icon::Down, (end, 59.5), 11.7, t.primary);
            self.f.add(
                rect(left - 6., 44., end - left + 19., 31.),
                Target::ThreadMenu(s.data.active_id.clone()),
                "对话选项",
            );
            self.icon_btn(
                rect(right - 48., 45., 28., 28.),
                Icon::Tools,
                16.,
                Target::Popup(Menu::Right),
                "工具和视图",
                t.primary,
            );
        }
        let git_hint = if s.data.branch.is_empty() {
            "查看 Git 与更改".to_string()
        } else {
            format!("查看 Git 与更改 · {}", s.data.branch)
        };
        self.icon_btn(
            rect(right - 14., 45., 28., 28.),
            Icon::Pane,
            16.,
            Target::Fire(Action::Git),
            &git_hint,
            t.primary,
        );
    }
    fn hero(&mut self) {
        let l = self.l;
        let t = self.t;
        let c = self.c;
        let cx = l.body.cx();
        let cy = l.h / 2.;
        if l.tray.y < cy + 25. {
            return;
        }
        let shift = (l.tray.y - cy - 92.).min(0.);
        if cy - 80. + shift > 106. {
            icon(c, Icon::Brand, (cx + 0.55, cy - 80. + shift), 49.4, t.brand)
        }
        let y = cy - 11.9 + shift;
        let size = (l.body.w * 0.067).min(28.);
        c.center(
            self.tr("我们来构建什么？", "What should we build?"),
            cx + 0.55,
            y,
            size,
            t.primary,
            400,
        );
    }
    fn composer(&mut self) {
        use Target::{Fire, Popup};
        let s = self.s;
        let d = &s.data;
        let l = self.l;
        let t = self.t;
        let c = self.c;
        let r = l.input;
        if s.is_blank() {
            let area = l.tray;
            c.fill(area, 16., t.tray);
            let btn = rect(area.x + 8., area.y + 6., if s.en { 121. } else { 88. }, 28.);
            if self.hot(&Popup(Menu::Machine), btn) {
                c.fill(btn, 7., t.active)
            }
            icon(
                c,
                Icon::Laptop,
                (area.x + 23., area.y + 20.),
                16.,
                t.primary,
            );
            c.label(
                self.tr("此电脑", "This computer"),
                area.x + 36.7,
                area.y + 20.,
                13.333,
                t.primary,
                400,
            );
            self.f.add(btn, Popup(Menu::Machine), "选择工作位置");
            let x = area.x + if s.en { 152. } else { 117. };
            icon(c, Icon::Folder, (x, area.y + 20.), 16., t.muted);
            self.label_limited(
                s.project_name(),
                rect(x + 14., area.y + 5., area.right() - x - 24., 30.),
                13.333,
                t.muted,
                400,
            );
            self.f.add(
                rect(x - 12., area.y + 5., area.right() - x + 2., 30.),
                Popup(Menu::Project),
                if d.cwd.is_empty() {
                    "选择项目"
                } else {
                    &d.cwd
                },
            );
        }
        c.shadow(r, 22., t.dark, false);
        c.edge(r.inset(-0.34), 22.4, t.border, 0.78);
        c.fill(r, 22., t.card);
        self.f.add(r, Target::Text(Input::Composer), "");
        if !d.files.is_empty() {
            let mut fx = r.x + 12.;
            let reserve = if d.files.len() > 1 { 91. } else { 10. };
            for (i, file) in d.files.iter().enumerate() {
                let name = std::path::Path::new(file)
                    .file_name()
                    .and_then(|x| x.to_str())
                    .unwrap_or(file);
                let max = (r.right() - fx - reserve - 44.)
                    .min((r.w / 2.).clamp(48., 135.))
                    .max(12.);
                let label = c.truncate(name, max, 12., 400);
                let width =
                    (c.measure(&label, 12., 400) + 44.).min((r.right() - fx - reserve).max(0.));
                if width < 55. {
                    break;
                }
                let chip = rect(fx, r.y + 8., width, 24.);
                c.fill(chip, 8., t.field);
                self.f.add(chip, Target::Popup(Menu::Attachments), file);
                icon(c, Icon::File, (chip.x + 11., chip.cy()), 13., t.muted);
                self.label_limited(
                    &label,
                    rect(chip.x + 21., chip.y, chip.w - 42., chip.h),
                    12.,
                    t.primary,
                    400,
                );
                self.icon_btn(
                    rect(chip.right() - 21., chip.y + 2., 20., 20.),
                    Icon::Close,
                    11.,
                    Fire(Action::RemoveFile(i)),
                    "移除附件",
                    t.muted,
                );
                fx = chip.right() + 5.;
            }
            if d.files.len() > 1 {
                let r = rect(r.right() - 90., r.y + 8., 78., 24.);
                c.fill(r, 8., t.field);
                c.center(
                    &format!("{} 个附件", d.files.len()),
                    r.cx(),
                    r.cy(),
                    12.,
                    t.primary,
                    400,
                );
                self.f
                    .add(r, Target::Popup(Menu::Attachments), "查看并移除附件")
            }
        }
        if s.input == Input::Composer
            && d.sheet.is_none()
            && d.prompt.is_none()
            && s.menu == Menu::None
        {
            self.f.edit = Some(l.editor);
            self.f.editor_fill = Some(t.card);
        } else if d.draft.is_empty() {
            c.label(
                if d.listening {
                    self.tr("正在听写…", "Listening…")
                } else if s.is_blank() {
                    self.tr("做任何事", "Do anything")
                } else {
                    self.tr("与 Codex 协作", "Work with Codex")
                },
                l.editor.x,
                l.editor.y + 11.5,
                14.,
                if d.listening {
                    t.accent
                } else {
                    if t.dark { 0x686868 } else { 0xc7c7c8 }
                },
                400,
            )
        } else {
            c.clip(l.editor);
            for (j, line) in d.draft.lines().take(6).enumerate() {
                let text = line.chars().take(650).collect::<String>();
                c.label(
                    &text,
                    l.editor.x,
                    l.editor.y + 11.5 + j as f32 * 20.,
                    14.,
                    t.primary,
                    400,
                )
            }
            c.pop()
        }
        let plus = rect(r.x + 8., l.tools_y - 14., 28., 28.);
        self.icon_btn(
            plus,
            Icon::Plus,
            16.,
            Popup(Menu::Add),
            "添加文件或图片",
            t.primary,
        );
        let perm = l.permission;
        let full = s.full();
        let col = if full {
            t.warn
        } else if d.permissions.is_empty() {
            blend(t.muted, t.card, 0.61)
        } else {
            t.muted
        };
        if perm.w > 19. {
            let label = s.access_label();
            let b = rect(
                perm.x + 1.5,
                perm.y,
                (c.measure(label, 13.333, 400) + 14.).min(perm.w - 1.5),
                28.,
            );
            let a = Popup(Menu::Access);
            if self.hot(&a, b) || s.menu == Menu::Access {
                c.fill(b, 15., t.field)
            }
            if perm.w < 58. {
                icon(c, Icon::Shield, (perm.x + 13., perm.cy()), 16., col)
            } else {
                self.label_limited(
                    label,
                    rect(perm.x + 6.5, perm.y, b.w - 12., perm.h),
                    13.333,
                    col,
                    400,
                )
            }
            self.f.add(b, a, "权限模式")
        }
        let button = l.model;
        let a = Popup(Menu::Effort);
        if self.hot(&a, button) || matches!(s.menu, Menu::Effort | Menu::Model | Menu::Speed) {
            c.fill(
                button,
                16.,
                blend(t.card, t.primary, if t.dark { 0.09 } else { 0.055 }),
            )
        }
        let effort = if button.w < 100. { "" } else { s.effort_name() };
        let right = button.right() - 8.05;
        let after = c.measure(effort, 13.333, 400);
        let fg = if s.forever() { t.strong } else { t.muted };
        c.right(effort, right, l.tools_y, 13.333, fg, 400);
        let end = right - after - if effort.is_empty() { 0. } else { 3.2 };
        let speed = matches!(d.speed.as_str(), "fast" | "priority" | "ultrafast");
        let name = c.truncate(
            &s.model_name(),
            (end - button.x - 3.5 - if speed { 8. } else { 0. }).max(12.),
            13.1,
            400,
        );
        c.right(&name, end, l.tools_y, 13.1, t.primary, 400);
        if speed {
            icon(
                c,
                Icon::Flash,
                (end - c.measure(&name, 13.333, 400) - 8., l.tools_y),
                13.,
                t.strong,
            )
        }
        self.f.add(button, a, "切换模型与推理强度");
        if l.mic.w > 0. {
            let action = Fire(Action::Voice);
            if d.listening || self.hot(&action, l.mic) {
                c.fill(l.mic, 15., if d.listening { t.accent } else { t.field })
            }
            icon(
                c,
                Icon::Mic,
                l.mic.mid(),
                16.,
                if d.listening { 0xffffff } else { t.primary },
            );
            self.f.add(
                l.mic,
                action,
                if d.listening {
                    "停止听写    Ctrl+Shift+D"
                } else {
                    "听写    Ctrl+Shift+D"
                },
            );
        }
        let (xx, yy) = l.send.mid();
        let has = !d.draft.trim().is_empty() || !d.files.is_empty();
        let stopping = d.busy && !has;
        let active = has || stopping;
        let fg = if active {
            if t.dark {
                0xf7f7f7
            } else if stopping {
                t.primary
            } else {
                0x245fb7
            }
        } else {
            t.button
        };
        let bg = if t.dark { t.card } else { t.bg };
        c.dot(xx, yy, 14., fg);
        if stopping {
            c.fill(rect(xx - 4.6, yy - 4.6, 9.2, 9.2), 1.55, bg)
        } else {
            icon(c, Icon::Arrow, (xx, yy), 16., bg)
        }
        self.f.add(
            l.send,
            if active {
                Fire(if stopping {
                    Action::Stop
                } else {
                    Action::Submit
                })
            } else {
                Target::Quiet
            },
            if stopping {
                "停止生成"
            } else if d.busy {
                "继续补充    Enter"
            } else {
                "发送    Enter"
            },
        );
        if !s.is_blank() && d.busy && has {
            let at = rect(button.x - 29., l.tools_y - 12., 24., 24.);
            if at.x > perm.right() {
                self.icon_btn(
                    at,
                    Icon::Cancel,
                    15.,
                    Fire(Action::Stop),
                    "停止生成",
                    t.warn,
                )
            }
        }
        let offset = if s.is_blank() { l.tray.y } else { r.y };
        if !d.error.is_empty() || !d.online {
            let hint = if d.error.is_empty() {
                self.tr("正在连接本地服务…", "Connecting…")
            } else {
                &d.error
            };
            let area = rect(r.x + 5., offset - 31., r.w - 10., 25.);
            c.fill(
                area,
                8.,
                if d.error.is_empty() {
                    t.field
                } else {
                    blend(t.bg, t.warn, 0.088)
                },
            );
            self.label_limited(
                hint,
                area.inset(4.),
                12.5,
                if d.error.is_empty() { t.muted } else { t.warn },
                400,
            );
            self.f
                .add(area, Target::Fire(Action::Official), "打开官方窗口");
        }
    }
    fn backdrop(&mut self, shade: f32) {
        let b = rect(0., 0., self.l.w, self.l.h);
        if shade > 0. {
            self.c.alpha(b, 0., 0, shade)
        }
        self.f.add(b, Target::Dismiss, "")
    }
    fn notices(&mut self) {
        let s = self.s;
        let t = self.t;
        let c = self.c;
        if let Some((text, until)) = &s.toast
            && *until > Instant::now()
        {
            let label = c.truncate(text, (self.l.body.w - 85.).max(150.), 13., 400);
            let width = c.measure(&label, 13., 400) + 26.;
            let y = self.l.h - 55.;
            let r = rect(self.l.body.cx() - width / 2., y, width, 30.);
            c.shadow(r, 15., t.dark, true);
            c.fill(r, 15., t.primary);
            c.center(&label, r.cx(), r.cy(), 13., t.bg, 400);
            self.f.hint = true;
        } else if s.tip_since.elapsed().as_millis() >= 490
            && !s.hover_help.is_empty()
            && s.pressed.is_none()
        {
            let Some(hot) = self.f.hit(s.cursor) else {
                return;
            };
            if hot.help != s.hover_help {
                return;
            }
            let parts = s.hover_help.split_once("    ");
            let label = parts.map_or(s.hover_help.as_str(), |(q, _)| q);
            let shortcut = parts.map_or("", |(_, q)| q);
            let sw = if shortcut.is_empty() {
                0.
            } else {
                c.measure(shortcut, 12.8, 600) + 16.
            };
            let label = c.truncate(label, (self.l.w - 48. - sw).max(30.), 13., 600);
            let w = c.measure(&label, 13., 600) + 26. + sw;
            let top = if hot.r.y > 44. {
                hot.r.y - 35.
            } else {
                hot.r.bottom() + 5.
            };
            let r = rect(
                (hot.r.cx() - w / 2.).clamp(5., (self.l.w - w - 5.).max(5.)),
                top,
                w,
                29.,
            );
            c.shadow(r, 15., t.dark, true);
            c.fill(r, 15., t.primary);
            c.label(&label, r.x + 13., r.cy(), 13., t.bg, 600);
            if sw > 0. {
                let k = rect(r.right() - sw - 7., r.y + 5., sw, 19.);
                c.fill(k, 10., blend(t.primary, t.bg, 0.24));
                c.center(shortcut, k.cx(), k.cy(), 12.8, t.bg, 600);
            }
            self.f.hint = true
        }
    }
}
pub fn compose(c: &Canvas, s: &State, l: Layout, history: &mut History) -> Frame {
    let t = Palette::new(s.dark());
    let mut d = Draw {
        c,
        s,
        l,
        t,
        f: Frame::default(),
    };
    d.area();
    if s.data.sheet.is_some() {
        d.sheet()
    } else {
        if s.is_blank() {
            d.hero()
        } else {
            let extra = if !s.data.error.is_empty() || !s.data.online {
                34.
            } else {
                0.
            };
            let top = 81.;
            let view = rect(
                l.body.x + 0.6,
                top,
                l.body.w - 0.6,
                l.input.y - top - 8. - extra,
            );
            d.f.message_view = view;
            let n = d.f.nodes.len();
            history.draw(&mut d, view);
            d.clip_targets(n, view);
        }
        d.main_bar();
        d.composer();
    }
    if d.f.timeline_track.w > 0. {
        d.f.add(
            d.f.timeline_track,
            Target::Scroll(ScrollArea::History),
            "拖动浏览当前历史",
        )
    }
    if d.f.sheet_max > 0. {
        let track = rect(l.w - 11., 64., 11., (l.h - 88.).max(36.));
        d.f.add(track, Target::Scroll(ScrollArea::Sheet), "")
    }
    d.rail();
    d.header();
    if d.f.rail_max > 0. && d.f.rail_view.contains(s.cursor) {
        let track = rect(l.rail - 13., d.f.rail_view.y, 8., d.f.rail_view.h);
        d.scrollbar(track, s.rail_scroll, d.f.rail_max);
        d.f.add(track, Target::Scroll(ScrollArea::Sidebar), "")
    }
    if s.data.prompt.is_some() {
        d.prompt();
        if d.f.modal_max > 0. {
            let r = d.f.modal_view;
            d.f.add(
                rect(r.right() - 2., r.y, 10., r.h),
                Target::Scroll(ScrollArea::Modal),
                "",
            )
        }
    } else if s.menu != Menu::None {
        d.popups();
        if d.f.popup_max > 0. {
            let r = d.f.popup_view;
            d.f.add(
                rect(r.right() - 10., r.y + 4., 9., r.h - 8.),
                Target::Scroll(ScrollArea::Popup),
                "",
            )
        }
    }
    d.notices();
    d.f
}
