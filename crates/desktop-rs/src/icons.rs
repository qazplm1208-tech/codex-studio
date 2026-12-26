//! 简洁线性图标，不需要外部字体、图片或网络。
use eframe::egui::{self, Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, pos2, vec2};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub enum Icon {
    Panel,
    Back,
    Forward,
    Refresh,
    New,
    Search,
    Voice,
    Dot,
    Plugin,
    Folder,
    Plus,
    Settings,
    Check,
    More,
    Shield,
    Lock,
    ArrowUp,
    Stop,
    Mic,
    Fast,
    Copy,
    Git,
    Right,
    Down,
    Close,
    Minimize,
    Maximize,
    Restore,
    Archive,
    Official,
    Paperclip,
    Book,
    Pin,
    Infinity,
}
pub fn app_icon() -> Arc<egui::IconData> {
    let mut rgba = Vec::with_capacity(64 * 64 * 4);
    for y in 0..64 {
        for x in 0..64 {
            let a = x as f32 - 31.5;
            let b = y as f32 - 31.5;
            let r = a.hypot(b);
            let line = (r > 15. && r < 21. && (a < 8. || b.abs() > 11.))
                || (a >= 2. && a <= 24. && b.abs() < 2.6);
            rgba.extend_from_slice(if line {
                &[255, 255, 255, 255]
            } else if r < 31. {
                &[45, 103, 227, 255]
            } else {
                &[0, 0, 0, 0]
            });
        }
    }
    Arc::new(egui::IconData {
        rgba,
        width: 64,
        height: 64,
    })
}
pub fn draw(ui: &Ui, icon: Icon, center: Pos2, size: f32, color: Color32) {
    let p = ui.painter();
    let scale = size / 24.;
    let pt = |x: f32, y: f32| center + vec2((x - 12.) * scale, (y - 12.) * scale);
    let stroke = Stroke::new((size * 0.085).clamp(1.15, 2.), color);
    let line = |xy: &[(f32, f32)]| {
        p.add(Shape::line(
            xy.iter().map(|&(x, y)| pt(x, y)).collect(),
            stroke,
        ))
    };
    let segment =
        |x0: f32, y0: f32, x1: f32, y1: f32| p.line_segment([pt(x0, y0), pt(x1, y1)], stroke);
    let rect = |x: f32, y: f32, w: f32, h: f32| {
        p.rect_stroke(
            Rect::from_min_max(pt(x, y), pt(x + w, y + h)),
            2.,
            stroke,
            egui::StrokeKind::Middle,
        )
    };
    let circle = |x: f32, y: f32, r: f32| p.circle_stroke(pt(x, y), scale * r, stroke);
    match icon {
        Icon::Panel => {
            rect(2., 4., 20., 16.);
            segment(9., 4., 9., 20.);
        }
        Icon::Back => {
            line(&[(11., 5.), (4., 12.), (11., 19.)]);
            segment(4., 12., 21., 12.);
        }
        Icon::Forward => {
            line(&[(13., 5.), (20., 12.), (13., 19.)]);
            segment(20., 12., 3., 12.);
        }
        Icon::New => {
            line(&[
                (13., 4.),
                (5., 4.),
                (3., 6.),
                (3., 19.),
                (5., 21.),
                (18., 21.),
                (20., 19.),
                (20., 11.),
            ]);
            line(&[
                (9., 15.),
                (10., 11.),
                (19., 2.),
                (22., 5.),
                (13., 14.),
                (9., 15.),
            ]);
        }
        Icon::Search => {
            circle(10., 10., 7.2);
            segment(15., 15., 22., 22.);
        }
        Icon::Voice => {
            for (n, h) in [3., 6., 9., 5., 2.].into_iter().enumerate() {
                let x = 4. + n as f32 * 4.;
                segment(x, 12. - h, x, 12. + h);
            }
        }
        Icon::Dot => {
            let curve = (0..=60)
                .map(|i| {
                    let a = std::f32::consts::TAU * i as f32 / 60.;
                    let r = 9.7 + 0.65 * (a * 6.).cos();
                    center + scale * r * vec2(a.cos(), a.sin())
                })
                .collect();
            p.add(Shape::line(curve, stroke));
            line(&[(6., 12.), (8., 10.5), (10., 12.)]);
            line(&[(14., 12.), (16., 10.5), (18., 12.)]);
        }
        Icon::Plugin => {
            rect(3., 3., 7., 7.);
            rect(3., 14., 7., 7.);
            rect(14., 14., 7., 7.);
            segment(17.5, 3., 17.5, 10.);
            segment(14., 6.5, 21., 6.5);
        }
        Icon::Folder => {
            line(&[
                (2., 6.),
                (3., 4.),
                (9., 4.),
                (12., 7.),
                (21., 7.),
                (22., 9.),
                (22., 18.),
                (20., 20.),
                (4., 20.),
                (2., 18.),
                (2., 6.),
            ]);
            segment(2., 10., 22., 10.);
        }
        Icon::Plus => {
            segment(5., 12., 19., 12.);
            segment(12., 5., 12., 19.);
        }
        Icon::Settings => {
            circle(12., 12., 3.);
            circle(12., 12., 8.);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.;
                let d = scale * vec2(a.sin(), a.cos());
                p.line_segment([center + d * 7.8, center + d * 10.6], stroke);
            }
        }
        Icon::Check => {
            line(&[(4., 12.), (9., 17.), (21., 5.)]);
        }
        Icon::More => {
            for x in [5., 12., 19.] {
                p.circle_filled(pt(x, 12.), 1.55 * scale, color);
            }
        }
        Icon::Shield => {
            line(&[
                (12., 2.),
                (21., 6.),
                (20., 14.),
                (17., 19.),
                (12., 22.),
                (7., 19.),
                (4., 14.),
                (3., 6.),
                (12., 2.),
            ]);
            line(&[(8., 12.), (11., 15.), (16., 9.)]);
        }
        Icon::Lock => {
            rect(5., 10., 14., 11.);
            line(&[
                (8., 10.),
                (8., 6.),
                (10., 3.),
                (14., 3.),
                (16., 6.),
                (16., 10.),
            ]);
        }
        Icon::ArrowUp => {
            segment(12., 21., 12., 4.);
            line(&[(4., 12.), (12., 4.), (20., 12.)]);
        }
        Icon::Stop => {
            p.rect_filled(
                Rect::from_center_size(center, vec2(size * 0.56, size * 0.56)),
                2.,
                color,
            );
        }
        Icon::Mic => {
            p.rect_stroke(
                Rect::from_min_max(pt(9., 2.), pt(15., 14.)),
                4.,
                stroke,
                egui::StrokeKind::Middle,
            );
            line(&[
                (5., 10.),
                (5.5, 13.5),
                (8., 16.5),
                (12., 18.),
                (16., 16.5),
                (18.5, 13.5),
                (19., 10.),
            ]);
            segment(12., 18., 12., 22.);
        }
        Icon::Fast => {
            line(&[
                (14., 2.),
                (4., 14.),
                (11., 14.),
                (10., 22.),
                (20., 10.),
                (13., 10.),
                (14., 2.),
            ]);
        }
        Icon::Copy => {
            rect(8., 7., 13., 14.);
            line(&[(5., 17.), (3., 17.), (3., 3.), (16., 3.), (16., 5.)]);
        }
        Icon::Git => {
            circle(6., 5., 2.6);
            circle(6., 19., 2.6);
            circle(18., 5., 2.6);
            segment(6., 8., 6., 16.);
            line(&[(18., 8.), (18., 11.), (15., 14.), (8., 15.)]);
        }
        Icon::Right => {
            line(&[(9., 6.), (15., 12.), (9., 18.)]);
        }
        Icon::Down => {
            line(&[(6., 9.), (12., 15.), (18., 9.)]);
        }
        Icon::Close => {
            segment(5., 5., 19., 19.);
            segment(5., 19., 19., 5.);
        }
        Icon::Minimize => {
            segment(4., 12., 20., 12.);
        }
        Icon::Maximize => {
            rect(4., 4., 16., 16.);
        }
        Icon::Restore => {
            rect(3., 7., 14., 14.);
            line(&[(7., 5.), (7., 3.), (21., 3.), (21., 17.), (19., 17.)]);
        }
        Icon::Archive => {
            rect(2., 4., 20., 4.);
            rect(4., 8., 16., 13.);
            segment(9., 12., 15., 12.);
        }
        Icon::Official => {
            rect(3., 4., 18., 16.);
            segment(3., 9., 21., 9.);
            segment(8., 9., 8., 20.);
        }
        Icon::Refresh => {
            line(&[(20., 4.), (20., 10.), (14., 10.)]);
            line(&[
                (20., 10.),
                (18., 6.),
                (13., 3.5),
                (8., 4.),
                (4., 8.),
                (3.5, 13.),
                (6., 18.),
                (11., 20.5),
                (16., 19.5),
                (20., 16.),
            ]);
        }
        Icon::Paperclip => {
            line(&[
                (18., 10.),
                (10., 18.),
                (7., 18.),
                (6., 16.),
                (7., 14.),
                (17., 4.),
                (20., 4.),
                (22., 6.),
                (22., 9.),
                (10., 21.),
                (6., 21.),
                (2., 18.),
                (2., 14.),
                (13., 3.),
            ]);
        }
        Icon::Book => {
            rect(3., 4., 18., 16.);
            segment(12., 4., 12., 20.);
        }
        Icon::Pin => {
            line(&[
                (14., 3.),
                (21., 10.),
                (17., 11.),
                (12., 17.),
                (7., 12.),
                (13., 7.),
                (14., 3.),
            ]);
            segment(3., 21., 9., 15.);
        }
        Icon::Infinity => {
            let pts = (0..=32)
                .map(|i| {
                    let a = i as f32 * std::f32::consts::TAU / 32.;
                    pt(12. + 9. * a.sin(), 12. + 4. * (2. * a).sin())
                })
                .collect();
            p.add(Shape::line(pts, stroke));
        }
    }
}

pub fn icon(ui: &mut Ui, kind: Icon, size: f32, tip: &str) -> Response {
    let (rect, res) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    if res.hovered() {
        ui.painter()
            .rect_filled(rect, 8., ui.visuals().widgets.hovered.bg_fill);
    }
    draw(
        ui,
        kind,
        rect.center(),
        size * 0.55,
        ui.visuals().text_color(),
    );
    res.on_hover_text(tip)
}
pub fn large_button(ui: &mut Ui, kind: Icon, name: &str, trail: &str, selected: bool) -> Response {
    let width = ui.available_width().max(96.);
    let (r, response) = ui.allocate_exact_size(vec2(width, 35.), Sense::click());
    let p = ui.painter();
    if selected || response.hovered() {
        p.rect_filled(
            r,
            9.,
            if selected {
                ui.visuals().widgets.active.bg_fill
            } else {
                ui.visuals().widgets.hovered.bg_fill
            },
        );
    }
    draw(
        ui,
        kind,
        pos2(r.left() + 19., r.center().y),
        18.,
        ui.visuals().text_color(),
    );
    p.text(
        pos2(r.left() + 38., r.center().y),
        egui::Align2::LEFT_CENTER,
        name,
        egui::FontId::proportional(14.),
        ui.visuals().text_color(),
    );
    if !trail.is_empty() {
        p.text(
            pos2(r.right() - 10., r.center().y),
            egui::Align2::RIGHT_CENTER,
            trail,
            egui::FontId::proportional(12.),
            ui.visuals().weak_text_color(),
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}
