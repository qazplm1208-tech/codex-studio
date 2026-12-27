//! 通用设置、状态面板和需要明确答复的问题。每个命中项都保留真实请求或命令标识。
use super::super::api::Row;
use super::*;

fn wrap(c: &Canvas, text: &str, w: f32, size: f32) -> std::rc::Rc<[String]> {
    c.wrap(text, w - 1., size)
}

impl Draw<'_> {
    pub(super) fn sheet_rail(&mut self) {
        let l = self.l;
        let s = self.s;
        let c = self.c;
        let t = self.t;
        let w = l.rail;
        let back = rect(9., 37., w - 18., 29.);
        if self.hot(&Target::CloseSheet, back) {
            c.fill(back, 9., t.hover)
        }
        icon(c, Icon::Back, (24., 51.3), 16., t.primary);
        c.label(
            self.tr("返回应用", "Back to app"),
            40.,
            51.3,
            14.,
            t.primary,
            400,
        );
        self.f.add(back, Target::CloseSheet, "返回应用    Esc");
        let view = rect(2., 77., w - 4., l.h - 87.);
        self.f.rail_view = view;
        c.clip(view);
        let n = self.f.nodes.len();
        let name = s.data.sheet.as_ref().map_or("", |q| q.title.as_str());
        let mut y = 88. - s.rail_scroll;
        let mut group = |label: &str, items: Vec<(&str, Icon, Action)>| {
            c.label(label, 16., y, 14., t.muted, 600);
            y += 33.;
            for (item, ic, a) in items {
                let active = name == item || (!name.is_empty() && item.contains(name));
                self.row(y, item, ic, Target::Fire(a), active);
                y += 31.;
            }
            y += 16.;
        };
        group(
            "应用",
            vec![
                ("设置", Icon::Gear, Action::Settings),
                ("性能与资源", Icon::Tools, Action::Performance),
                ("蜂群", Icon::Grid, Action::Swarm),
            ],
        );
        group(
            "数据与工作区",
            vec![
                (
                    "已归档的对话",
                    Icon::Archive,
                    Action::Command("archived".into()),
                ),
                (
                    "工作目录",
                    Icon::Folder,
                    Action::Command("open-folder".into()),
                ),
                ("Git", Icon::Code, Action::Git),
            ],
        );
        let mut entries = vec![
            ("技能", Icon::Skills, Action::Skills),
            ("插件", Icon::Plugin, Action::Plugins),
            ("Skydive", Icon::Skydive, Action::Skydive),
        ];
        if s.data.cloud {
            entries.push(("dot", Icon::Dot, Action::Dot))
        }
        entries.push(("官方窗口", Icon::Computer, Action::Official));
        group("集成", entries);
        group("维护", vec![("检查更新", Icon::Reset, Action::Update)]);
        self.f.rail_max = (y + s.rail_scroll - l.h).max(0.);
        self.clip_targets(n, view);
        c.pop()
    }
    fn line_plot(&mut self, r: Rect, values: &[f32]) {
        let c = self.c;
        let t = self.t;
        c.fill(r, 13., t.field);
        let mut a = f32::INFINITY;
        let mut b = f32::NEG_INFINITY;
        for &v in values.iter().filter(|v| v.is_finite()) {
            a = a.min(v);
            b = b.max(v)
        }
        if !(a.is_finite() && b.is_finite()) {
            c.center("等待新数据", r.cx(), r.cy(), 13., t.muted, 400);
            return;
        }
        if (b - a).abs() < f32::EPSILON {
            let shift = (a.abs() * 0.05).max(1.);
            a -= shift;
            b += shift;
        }
        let chart = rect(r.x + 66., r.y + 14., (r.w - 81.).max(15.), r.h - 27.);
        for i in 0..=2 {
            let y = chart.y + chart.h * i as f32 / 2.;
            c.fill(
                rect(chart.x, y, chart.w, 0.7),
                0.,
                blend(t.field, t.muted, 0.25),
            );
            c.right(
                &format!("{:.1}", b - (b - a) * i as f32 / 2.),
                chart.x - 10.,
                y,
                11.,
                t.muted,
                400,
            );
        }
        let mut line = Vec::new();
        let flush = |path: &mut Vec<Point>| {
            if path.len() > 1 {
                c.poly(path, t.accent, 1.75, false)
            }
            if let Some(&(x, y)) = path.last() {
                c.dot(x, y, 2.55, t.accent)
            }
            path.clear()
        };
        let steps = values.len().saturating_sub(1).max(1) as f32;
        for (n, &v) in values.iter().enumerate() {
            if !v.is_finite() {
                flush(&mut line);
                continue;
            }
            line.push((
                chart.x + chart.w * n as f32 / steps,
                chart.bottom() - chart.h * ((v - a) / (b - a)).clamp(0., 1.),
            ))
        }
        flush(&mut line);
        self.f.add(chart, Target::Plot, "");
        if self.s.menu == Menu::None
            && self.s.data.prompt.is_none()
            && chart.contains(self.s.cursor)
        {
            let n = (((self.s.cursor.0 - chart.x) / chart.w) * steps)
                .round()
                .max(0.) as usize;
            let n = n.min(values.len() - 1);
            let v = values[n];
            let x = chart.x + chart.w * n as f32 / steps;
            c.fill(
                rect(x, chart.y, 0.8, chart.h),
                0.,
                blend(t.muted, t.field, 0.5),
            );
            if v.is_finite() {
                let y = chart.bottom() - chart.h * ((v - a) / (b - a)).clamp(0., 1.);
                c.dot(x, y, 4., t.accent);
                c.dot(x, y, 1.8, t.bg);
            }
            let value = if v.is_finite() {
                format!("{v:.2}")
            } else {
                "未采样".to_string()
            };
            let text = format!("#{}  {value}", n + 1);
            let span = (c.measure(&text, 12., 400) + 18.).min(r.w - 16.);
            let left = (x - span * 0.5).clamp(r.x + 6., (r.right() - span - 6.).max(r.x + 6.));
            let tag = rect(left, chart.y + 4., span, 22.);
            c.fill(tag, 11., t.primary);
            c.center(&text, tag.cx(), tag.cy(), 12., t.bg, 400)
        }
    }
    fn sheet_row(&mut self, row: &Row, view: Rect, y: f32) -> f32 {
        let c = self.c;
        let t = self.t;
        let mut offset = 0.;
        let mut line = 0;
        let mut boxes = vec![];
        for button in &row.buttons {
            let w = (c.measure(&button.label, 12.9, 400) + 24.).min(view.w.max(20.));
            if offset > 0. && offset + w > view.w {
                offset = 0.;
                line += 1;
            }
            boxes.push((offset, w, line, button));
            offset += w + 7.;
        }
        let stacked =
            !row.buttons.is_empty() && (line > 0 || offset > view.w * 0.48 || view.w < 395.);
        let text_w = (if stacked {
            view.w
        } else {
            view.w - offset - 11.
        })
        .max(80.);
        let lines = wrap(c, &row.detail, text_w, 13.);
        let title_height = if row.title.is_empty() { 0. } else { 21. };
        let th = (title_height + lines.len() as f32 * 18.).max(20.);
        let h = (th
            + 28.
            + if stacked {
                (line + 1) as f32 * 33. + 8.
            } else {
                0.
            })
        .max(54.);
        let slot = rect(view.x, y, view.w, h);
        if y > view.bottom() || y + h < view.y {
            return h;
        }
        if !row.command.is_empty() {
            let a = Target::SheetButton(row.command.clone());
            if row.selected || self.hot(&a, slot) {
                c.fill(slot.inset(-4.), 8., t.field)
            }
            self.f.add(slot, a, "")
        }
        let top = y + 13.;
        self.label_limited(
            &row.title,
            rect(view.x, top, text_w, 19.),
            13.8,
            t.primary,
            600,
        );
        for (n, text) in lines.iter().enumerate() {
            let yy = top + title_height + n as f32 * 18. + 9.;
            if yy > view.y - 15. && yy < view.bottom() + 10. {
                let is_diff = self.s.data.sheet.as_ref().is_some_and(|q| {
                    ["Git", "更改", "变更", "差异", "Diff"]
                        .iter()
                        .any(|v| q.title.contains(v))
                });
                if is_diff
                    && (text.starts_with('+') || text.starts_with('-') || text.starts_with("@@"))
                {
                    let color = if text.starts_with('+') {
                        if t.dark { 0x89caff } else { 0x096ec0 }
                    } else if text.starts_with('-') {
                        if t.dark { 0xff978b } else { 0xb21c29 }
                    } else {
                        if t.dark { 0xc3a5ff } else { 0x7353bb }
                    };
                    c.fill(
                        rect(view.x, yy - 8.6, text_w, 17.5),
                        1.8,
                        blend(t.bg, color, 0.075),
                    );
                    c.label(text, view.x + 1., yy, 13., color, 400);
                } else {
                    c.label(text, view.x, yy, 13., t.muted, 400)
                }
            }
        }
        if !row.command.is_empty() && boxes.is_empty() {
            icon(
                c,
                Icon::Right,
                (view.right() - 10., slot.cy()),
                13.,
                t.muted,
            )
        }
        for (dx, w, line, b) in boxes {
            let x = if stacked {
                view.x + dx
            } else {
                view.right() - offset + 7. + dx
            };
            let y = if stacked {
                top + th + 7. + line as f32 * 33.
            } else {
                slot.cy() - 14.
            };
            let r = rect(x, y, w, 28.);
            let a = Target::SheetButton(b.command.clone());
            let fill = if b.selected {
                blend(t.bg, t.accent, 0.13)
            } else if !b.disabled && self.hot(&a, r) {
                t.active
            } else {
                t.field
            };
            c.fill(r, 10., fill);
            c.center(
                &c.truncate(&b.label, w - 13., 12.9, 400),
                r.cx(),
                r.cy(),
                12.9,
                if b.disabled {
                    t.faint
                } else if b.selected {
                    t.strong
                } else {
                    t.primary
                },
                400,
            );
            self.f.add(
                r,
                if b.disabled || b.command.is_empty() {
                    Target::Quiet
                } else {
                    a
                },
                "",
            );
        }
        c.fill(rect(view.x, slot.bottom(), view.w, 0.67), 0., t.edge);
        h
    }
    pub(super) fn sheet(&mut self) {
        let s = self.s;
        let Some(sheet) = s.data.sheet.as_ref() else {
            return;
        };
        let l = self.l;
        let t = self.t;
        let c = self.c;
        let w = (l.body.w - 64.).clamp(134., 768.);
        let x = l.body.cx() - w / 2.;
        let view = rect(x, 49., w, l.h - 62.);
        self.f.sheet_view = view;
        if l.rail == 0. || l.overlay {
            self.icon_btn(
                rect(l.body.x + 4., 43., 25., 26.),
                Icon::Back,
                16.,
                Target::CloseSheet,
                "返回    Esc",
                t.primary,
            )
        }
        c.clip(view);
        let start = self.f.nodes.len();
        let mut y = view.y + 29. - s.sheet_scroll;
        self.label_limited(
            &sheet.title,
            rect(x, y - 18., view.w, 36.),
            23.5,
            t.primary,
            400,
        );
        y += 30.;
        for text in wrap(c, &sheet.subtitle, w, 14.).iter() {
            c.label(&text, x, y, 14., t.muted, 400);
            y += 20.;
        }
        y += 22.;
        if !sheet.points.is_empty() {
            self.line_plot(rect(x, y, w, 119.), &sheet.points);
            y += 143.;
        }
        c.fill(rect(x, y, w, 0.67), 0., t.edge);
        for row in &sheet.rows {
            y += self.sheet_row(row, view, y);
        }
        self.f.sheet_max = (y + s.sheet_scroll - view.bottom() + 16.).max(0.);
        c.pop();
        self.clip_targets(start, view);
        self.scrollbar(
            rect(l.w - 9., 77., 9., l.h - 99.),
            s.sheet_scroll,
            self.f.sheet_max,
        );
    }
    pub(super) fn prompt(&mut self) {
        let c = self.c;
        let s = self.s;
        let l = self.l;
        let t = self.t;
        let Some(p) = s.data.prompt.as_ref() else {
            return;
        };
        self.backdrop(if t.dark { 0.46 } else { 0.25 });
        self.f.edit = None;
        let w = (l.w - 36.).clamp(186., 512.);
        let width = w - 43.;
        let detail = wrap(c, &p.detail, width, 13.4);
        let titles = wrap(c, &p.title, width - 12., 17.);
        let mut total = titles.len() as f32 * 23. + detail.len() as f32 * 19. + 8.;
        let mut qinfo = Vec::new();
        for q in &p.questions {
            let question = wrap(c, &q.text, width, 14.);
            let options = q
                .options
                .iter()
                .map(|v| wrap(c, &v.label, width - 35., 13.4))
                .collect::<Vec<_>>();
            total += question.len() as f32 * 20. + 50.;
            for option in &options {
                total += 11. + option.len().max(1) as f32 * 19.;
            }
            qinfo.push((question, options));
        }
        let h = (total + 94.).clamp(132., (l.h - 52.).max(132.));
        let area = self.fit((l.w - w) / 2., (l.h - h) / 2., w, h);
        self.pop(area, 18.);
        let view = rect(area.x + 21., area.y + 20., width, area.h - 85.);
        self.f.modal_view = view;
        self.f.modal_max = (total - view.h + 6.).max(0.);
        let mut y = view.y - s.modal_scroll.min(self.f.modal_max);
        c.clip(view);
        let start = self.f.nodes.len();
        for (n, text) in titles.iter().enumerate() {
            c.label(&text, view.x, y + 11.5, 17., t.primary, 600);
            y += 23.;
            if n == 0 {
                y += 2.
            }
        }
        y += 6.;
        for text in detail.iter() {
            if y >= view.y - 23. && y < view.bottom() {
                c.label(&text, view.x, y + 9.5, 13.4, t.secondary, 400)
            }
            y += 19.;
        }
        for (i, q) in p.questions.iter().enumerate() {
            let (text, options) = &qinfo[i];
            y += 7.;
            for line in text.iter() {
                c.label(line, view.x, y + 10., 14., t.primary, 600);
                y += 20.;
            }
            for (j, pick) in q.options.iter().enumerate() {
                let r = rect(view.x, y, width, options[j].len().max(1) as f32 * 19. + 9.);
                let a = Target::Answer(q.id.clone(), pick.id.clone());
                let selected = s.answers.get(&q.id) == Some(&pick.id);
                if selected || self.hot(&a, r) {
                    c.fill(
                        r,
                        7.,
                        if selected {
                            blend(t.pop, t.accent, 0.09)
                        } else {
                            t.field
                        },
                    )
                }
                c.ring(
                    r.x + 12.,
                    r.cy(),
                    5.8,
                    if selected { t.accent } else { t.muted },
                    1.1,
                );
                if selected {
                    c.dot(r.x + 12., r.cy(), 3.7, t.accent)
                }
                for (k, line) in options[j].iter().enumerate() {
                    c.label(
                        line,
                        r.x + 27.,
                        y + 14. + 19. * k as f32,
                        13.4,
                        t.primary,
                        400,
                    )
                }
                self.f.add(r, a, "");
                y = r.bottom() + 2.;
            }
            let r = rect(view.x + 1., y + 4., width - 2., 31.);
            self.f.answers.push(r);
            c.fill(r, 8., t.field);
            let active = s.input == Input::Answer(i);
            c.edge(r, 8., if active { t.accent } else { t.edge }, 1.);
            let value = s.answers.get(&q.id).map_or("", String::as_str);
            let place = rect(r.x + 9., r.y + 4., r.w - 18., 24.);
            if active && place.y >= view.y && place.bottom() <= view.bottom() {
                self.f.edit = Some(place);
                self.f.editor_fill = Some(t.field);
                self.f.secret = q.secret;
            } else {
                let hint = if value.is_empty() {
                    "输入回答"
                } else if q.secret {
                    "••••••"
                } else {
                    q.options
                        .iter()
                        .find(|v| v.id == value)
                        .map_or(value, |v| v.label.as_str())
                };
                self.label_limited(
                    hint,
                    place,
                    13.4,
                    if value.is_empty() { t.muted } else { t.primary },
                    400,
                );
            }
            self.f.add(r, Target::Text(Input::Answer(i)), "");
            y += 43.;
        }
        c.pop();
        self.clip_targets(start, view);
        self.scrollbar(view.inset(-5.), s.modal_scroll, self.f.modal_max);
        let mut end = area.right() - 17.;
        let blocked = !s.complete();
        for (yes, text) in [
            (
                true,
                if p.accept.is_empty() {
                    "确认"
                } else {
                    &p.accept
                },
            ),
            (
                false,
                if p.decline.is_empty() {
                    "取消"
                } else {
                    &p.decline
                },
            ),
        ] {
            let w = (c.measure(text, 13.5, 600) + 28.).clamp(72., (area.w / 2. - 18.).max(72.));
            let r = rect(end - w, area.bottom() - 46., w, 31.);
            let a = Target::Respond(p.id.clone(), yes);
            c.fill(
                r,
                16.,
                if yes {
                    if blocked { t.faint } else { t.primary }
                } else if self.hot(&a, r) {
                    t.active
                } else {
                    t.field
                },
            );
            c.center(
                &c.truncate(text, r.w - 14., 13.5, 600),
                r.cx(),
                r.cy(),
                13.5,
                if yes { t.bg } else { t.primary },
                600,
            );
            self.f
                .add(r, if yes && blocked { Target::Quiet } else { a }, "");
            end -= w + 7.;
        }
    }
}
