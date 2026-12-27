//! 全部图形由原生几何图元构成；不加载图标字体、官方位图或 WebView 资源。
use super::paint::{
    Canvas, Color, Point,
    Step::{Curve as C, Line as L},
    rect,
};
use std::f32::consts::TAU;
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Icon {
    Brand,
    Panel,
    Pane,
    Left,
    Right,
    Down,
    Search,
    New,
    Skills,
    Grid,
    Folder,
    FolderAdd,
    Gear,
    Laptop,
    Plus,
    Arrow,
    Mic,
    Flash,
    Infinity,
    Reset,
    Check,
    Pin,
    Archive,
    Dot,
    Skydive,
    Close,
    Copy,
    More,
    Code,
    Tools,
    Sun,
    Clock,
    Cancel,
    File,
    Globe,
    Plugin,
    Back,
    Shield,
    Expand,
    Terminal,
    Note,
    Image,
    Computer,
}
pub fn icon(c: &Canvas, name: Icon, center: Point, side: f32, ink: Color) {
    let k = side / 24.;
    let (x, y) = center;
    let at = |a: f32, b: f32| (x + (a - 12.) * k, y + (b - 12.) * k);
    let line = |a, b, d, e, w| c.line(at(a, b), at(d, e), ink, w * k);
    let ring = |a, b, r, w| {
        let p = at(a, b);
        c.ring(p.0, p.1, r * k, ink, w * k)
    };
    let dot = |a, b, r| {
        let p = at(a, b);
        c.dot(p.0, p.1, r * k, ink)
    };
    let rounded = |a, b, w: f32, h: f32, r: f32, sw: f32| {
        let p = at(a, b);
        c.edge(rect(p.0, p.1, w * k, h * k), r * k, ink, sw * k);
    };
    let path = |a, b, ps: &[_], sw: f32, closed| c.path(at(a, b), ps, ink, sw * k, closed);
    let cut = |items: &[(f32, f32)], width: f32, end| {
        let pts: Vec<_> = items.iter().map(|(a, b)| at(*a, *b)).collect();
        c.poly(&pts, ink, width * k, end)
    };
    use Icon::*;
    match name {
        Brand | Dot | Skydive => {
            let filled = name == Skydive;
            let dark = if filled { 0xFFFFFF } else { ink };
            path(
                5.2,
                5.,
                &[
                    C(at(6.2, 0.9), at(11.4, -0.2), at(14.5, 2.55)),
                    C(at(18.8, 1.6), at(22., 5.1), at(21.25, 9.55)),
                    C(at(24.1, 12.4), at(23., 17.25), at(19., 18.6)),
                    C(at(17.7, 22.95), at(13.3, 24.1), at(9.7, 21.35)),
                    C(at(5.7, 22.4), at(1.9, 19.4), at(2.8, 14.65)),
                    C(at(-0.05, 11.55), at(1.1, 6.45), at(5.2, 5.)),
                ],
                if filled {
                    0.
                } else if name == Brand {
                    1.35
                } else {
                    1.8
                },
                true,
            );
            match name {
                Skydive => c.poly(&[at(9., 8.), at(16.5, 11.8), at(9., 16.)], dark, 0., true),
                Dot => {
                    path(
                        7.,
                        10.5,
                        &[C(at(7.5, 9.7), at(9., 9.7), at(9.5, 10.5))],
                        1.65,
                        false,
                    );
                    path(
                        14.5,
                        10.5,
                        &[C(at(15., 9.7), at(16.5, 9.7), at(17., 10.5))],
                        1.65,
                        false,
                    )
                }
                _ => {
                    cut(&[(6.9, 8.9), (8.55, 12.), (6.9, 15.1)], 1.5, false);
                    line(12.7, 15.1, 17.1, 15.1, 1.5)
                }
            }
        }
        Panel | Pane => {
            rounded(3., 4.25, 18., 15.5, 3.7, 1.55);
            if name == Panel {
                line(9., 5., 9., 19.2, 1.55)
            } else {
                line(17., 8.6, 17., 15.4, 1.6)
            }
        }
        Left => cut(&[(14.7, 5.6), (8.6, 12.), (14.7, 18.4)], 1.65, false),
        Right => cut(&[(9.3, 5.6), (15.4, 12.), (9.3, 18.4)], 1.65, false),
        Down => cut(&[(5.6, 9.), (12., 15.2), (18.4, 9.)], 1.6, false),
        Search => {
            ring(10.8, 10.8, 7.4, 1.6);
            line(16.1, 16.1, 20.2, 20.2, 1.6)
        }
        New => {
            path(
                10.,
                4.,
                &[
                    L(at(7.1, 4.)),
                    C(at(4.9, 4.), at(3.8, 5.1), at(3.8, 7.6)),
                    L(at(3.8, 16.5)),
                    C(at(3.8, 18.9), at(5., 20.), at(7.5, 20.)),
                    L(at(16.7, 20.)),
                    C(at(19.3, 20.), at(20.1, 18.6), at(20.1, 16.1)),
                    L(at(20.1, 13.6)),
                ],
                1.58,
                false,
            );
            path(
                9.,
                14.7,
                &[
                    L(at(9.6, 11.6)),
                    L(at(17.3, 3.85)),
                    C(at(19.3, 2.), at(22.7, 5.), at(20.1, 7.4)),
                    L(at(12.4, 14.5)),
                    L(at(9.45, 15.25)),
                ],
                1.5,
                true,
            )
        }
        Skills => {
            path(
                17.6,
                19.,
                &[
                    C(at(12.5, 23.5), at(3., 20.1), at(3., 12.)),
                    C(at(3., 5.8), at(8.5, 2.2), at(14., 3.25)),
                    C(at(20.2, 4.3), at(24., 15.7), at(18.8, 15.65)),
                    C(at(14., 15.8), at(17.8, 8.7), at(12.2, 8.7)),
                    C(at(8., 8.7), at(7.4, 15.7), at(12.1, 15.7)),
                    C(at(13.8, 15.7), at(15.2, 14.8), at(15.6, 13.)),
                ],
                1.6,
                false,
            );
            line(7.7, 9.5, 9.3, 11.8, 1.45);
            line(10.4, 6.9, 12., 8.6, 1.45);
            line(7.3, 14.1, 9.4, 13.9, 1.45)
        }
        Grid => {
            for a in [7., 17.] {
                for b in [7., 17.] {
                    ring(a, b, 3.1, 1.5)
                }
            }
        }
        Folder | FolderAdd => {
            path(
                2.9,
                7.,
                &[
                    C(at(2.9, 4.8), at(3.6, 4.2), at(5.7, 4.2)),
                    L(at(9.4, 4.2)),
                    C(at(11., 4.2), at(11.4, 6.3), at(13.1, 6.3)),
                    L(at(18.6, 6.3)),
                    C(at(20.5, 6.3), at(21.1, 7.2), at(21.1, 9.2)),
                    L(at(21.1, 16.9)),
                    C(at(21.1, 19.), at(20.2, 19.75), at(18., 19.75)),
                    L(at(6., 19.75)),
                    C(at(3.8, 19.75), at(2.9, 19.), at(2.9, 16.8)),
                ],
                1.46,
                true,
            );
            line(3., 10.1, 21., 10.1, 1.4);
            if name == FolderAdd {
                line(12., 12.2, 12., 17.2, 1.4);
                line(9.5, 14.7, 14.5, 14.7, 1.4)
            }
        }
        Gear => {
            let p: Vec<_> = (0..72)
                .map(|n| {
                    let a = n as f32 * TAU / 72.;
                    let m = 0.5 - 0.5 * (6. * a).cos();
                    let r = 8.25 + 2.05 * (m * m * (3. - 2. * m));
                    at(12. + r * a.cos(), 12. + r * a.sin())
                })
                .collect();
            c.poly(&p, ink, 1.55 * k, true);
            ring(12., 12., 3.6, 1.5)
        }
        Computer | Laptop => {
            rounded(3.35, 4.3, 17.3, 11.5, 1.9, 1.48);
            if name == Laptop {
                rounded(1.75, 15.5, 20.5, 4., 1.6, 1.48)
            } else {
                line(12., 15.8, 12., 20.3, 1.5);
                line(8.6, 20.4, 15.4, 20.4, 1.5)
            }
        }
        Plus => {
            line(12., 4., 12., 20., 2.1);
            line(4., 12., 20., 12., 2.1)
        }
        Arrow => {
            cut(&[(5.2, 10.15), (12., 3.95), (18.8, 10.15)], 1.68, false);
            line(12., 4.3, 12., 19.8, 1.65)
        }
        Mic => {
            rounded(8., 2., 8., 13., 4., 1.7);
            path(
                4.8,
                11.7,
                &[C(at(4.8, 21.), at(19.2, 21.), at(19.2, 11.7))],
                1.6,
                false,
            );
            line(12., 18.55, 12., 22., 1.7)
        }
        Flash => cut(
            &[
                (13.6, 2.7),
                (3.9, 14.1),
                (11.9, 14.1),
                (10.3, 21.3),
                (20.25, 9.7),
                (12.2, 9.7),
            ],
            1.5,
            true,
        ),
        Infinity => path(
            12.,
            12.,
            &[
                C(at(8.7, 8.3), at(6.8, 6.5), at(3.8, 8.1)),
                C(at(0.4, 10.), at(1.45, 16.5), at(5.7, 16.5)),
                C(at(10.2, 16.5), at(13.7, 7.5), at(18.1, 7.5)),
                C(at(24.1, 7.5), at(23.55, 16.5), at(18.1, 16.5)),
                C(at(16.15, 16.5), at(14.2, 14.8), at(12., 12.)),
            ],
            1.5,
            true,
        ),
        Reset => {
            c.arc(x, y, 8.65 * k, -2.62, 2.9, ink, 1.45 * k);
            cut(&[(3.7, 4.2), (3.7, 9.), (8.5, 9.)], 1.45, false)
        }
        Check => cut(&[(4., 12.5), (9.35, 17.1), (20., 6.2)], 1.75, false),
        Pin => {
            cut(
                &[
                    (3.8, 9.2),
                    (11., 8.4),
                    (15.4, 3.),
                    (21., 8.5),
                    (15.4, 13.),
                    (14.7, 20.1),
                ],
                1.35,
                true,
            );
            line(8.5, 15.5, 3., 21., 1.5)
        }
        Archive => {
            rounded(3., 4., 18., 5., 1.5, 1.45);
            rounded(4.35, 9., 15.3, 10.8, 1.5, 1.45);
            line(10., 13., 14., 13., 1.55)
        }
        Close => {
            line(6., 6., 18., 18., 1.7);
            line(6., 18., 18., 6., 1.7)
        }
        Copy => {
            rounded(3., 8., 12.7, 12.7, 2.75, 1.55);
            path(
                8.,
                7.8,
                &[
                    L(at(8., 6.)),
                    C(at(8., 4.), at(8.75, 3.2), at(11., 3.2)),
                    L(at(18., 3.2)),
                    C(at(20.5, 3.2), at(20.8, 4.5), at(20.8, 6.45)),
                    L(at(20.8, 13.)),
                    C(at(20.8, 15.4), at(19., 15.8), at(16., 15.8)),
                ],
                1.55,
                false,
            )
        }
        More => {
            for a in [5., 12., 19.] {
                dot(a, 12., 1.55)
            }
        }
        Code => {
            cut(&[(5., 7.), (1.2, 12.), (5., 17.)], 1.85, false);
            cut(&[(19., 7.), (22.8, 12.), (19., 17.)], 1.85, false);
            line(14.2, 7., 9.8, 17., 1.85)
        }
        Tools => {
            for b in [6.6, 17.4] {
                ring(6., b, 3., 1.55);
                line(13., b, 21., b, 1.55)
            }
        }
        Sun => {
            ring(12., 12., 4.55, 1.7);
            for n in 0..8 {
                let a = TAU * n as f32 / 8.;
                line(
                    12. + 7.9 * a.cos(),
                    12. + 7.9 * a.sin(),
                    12. + 10.3 * a.cos(),
                    12. + 10.3 * a.sin(),
                    1.6,
                )
            }
        }
        Clock => {
            ring(12., 12., 9., 1.55);
            cut(&[(12., 6.5), (12., 12.), (15.5, 14.2)], 1.62, false)
        }
        Cancel => {
            ring(12., 12., 9., 1.55);
            line(5.6, 18.6, 18.4, 5.4, 1.58)
        }
        File => {
            cut(
                &[(5., 3.), (14., 3.), (19., 8.), (19., 21.), (5., 21.)],
                1.6,
                true,
            );
            cut(&[(14., 3.), (14., 8.), (19., 8.)], 1.5, false);
            line(8.5, 12.6, 15.5, 12.6, 1.5);
            line(8.5, 16.6, 13.6, 16.6, 1.5)
        }
        Globe => {
            ring(12., 12., 9.5, 1.55);
            line(3., 12., 21., 12., 1.55);
            path(
                12.,
                2.5,
                &[
                    C(at(6., 5.), at(6., 19.), at(12., 21.5)),
                    C(at(18., 19.), at(18., 5.), at(12., 2.5)),
                ],
                1.5,
                true,
            )
        }
        Plugin => {
            rounded(3., 9., 18., 11.3, 2., 1.5);
            rounded(5., 5., 14., 4., 1., 1.4);
            line(7.25, 2., 16.75, 2., 1.4)
        }
        Back => {
            line(4., 12., 20., 12., 1.55);
            cut(&[(11., 4.8), (4., 12.), (11., 19.2)], 1.55, false)
        }
        Shield => {
            path(
                12.,
                2.,
                &[
                    L(at(20., 5.5)),
                    L(at(20., 12.)),
                    C(at(20., 17.2), at(15.7, 20.4), at(12., 22.)),
                    C(at(8.3, 20.4), at(4., 17.2), at(4., 12.)),
                    L(at(4., 5.5)),
                ],
                1.55,
                true,
            );
            cut(&[(8.5, 11.8), (11., 14.2), (15.5, 9.6)], 1.5, false)
        }
        Expand => {
            line(4., 12., 20., 12., 1.5);
            cut(&[(16., 8.), (20., 12.), (16., 16.)], 1.55, false);
            line(12., 4., 12., 7., 1.55);
            line(12., 17., 12., 20., 1.55)
        }
        Terminal => {
            rounded(2.5, 4., 19., 16., 3.1, 1.55);
            cut(&[(6., 9.), (9., 12.), (6., 15.)], 1.6, false);
            line(12., 15., 16., 15., 1.6)
        }
        Note => {
            rounded(4., 3., 16., 18., 2., 1.5);
            for b in [8., 12., 16.] {
                line(8., b, 16., b, 1.5)
            }
        }
        Image => {
            rounded(2.85, 3.95, 18.3, 16.1, 2.2, 1.55);
            ring(15.8, 8.3, 1.6, 1.5);
            cut(&[(3.2, 16.8), (9.1, 10.7), (17.8, 19.7)], 1.55, false)
        }
    }
}
