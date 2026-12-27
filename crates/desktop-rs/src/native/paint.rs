//! 使用 Windows 原生 Direct2D 与 DirectWrite。坐标按 96 DPI 的逻辑像素，图标及圆角均实时绘制。
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    rc::Rc,
};
use windows::Win32::{
    Foundation::RECT,
    Graphics::{
        Direct2D::{Common::*, *},
        DirectWrite::*,
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        Gdi::HDC,
    },
};
use windows::core::{Result, w};
use windows_numerics::{Matrix3x2, Vector2};

pub type Color = u32;
pub type Point = (f32, f32);
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect {
        x,
        y,
        w: w.max(0.),
        h: h.max(0.),
    }
}
pub fn blend(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0., 1.);
    let ch = |n: u32| {
        ((((a >> n) & 255) as f32) * (1. - t) + (((b >> n) & 255) as f32) * t).round() as u32
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}
impl Rect {
    pub fn right(self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
    pub fn cx(self) -> f32 {
        self.x + self.w / 2.
    }
    pub fn cy(self) -> f32 {
        self.y + self.h / 2.
    }
    pub fn mid(self) -> Point {
        (self.cx(), self.cy())
    }
    pub fn inset(self, m: f32) -> Self {
        rect(self.x + m, self.y + m, self.w - m * 2., self.h - m * 2.)
    }
    pub fn shift(self, dx: f32, dy: f32) -> Self {
        rect(self.x + dx, self.y + dy, self.w, self.h)
    }
    pub fn contains(self, p: Point) -> bool {
        self.x <= p.0 && p.0 < self.right() && self.y <= p.1 && p.1 < self.bottom()
    }
    fn d2(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.right(),
            bottom: self.bottom(),
        }
    }
    fn rounded(self, r: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT {
            rect: self.d2(),
            radiusX: r,
            radiusY: r,
        }
    }
}
fn rgba(c: Color, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((c >> 16) & 255) as f32 / 255.,
        g: ((c >> 8) & 255) as f32 / 255.,
        b: (c & 255) as f32 / 255.,
        a,
    }
}
fn pt((x, y): Point) -> Vector2 {
    Vector2 { X: x, Y: y }
}
pub enum Step {
    Line(Point),
    Curve(Point, Point, Point),
}
type StyleKey = (u16, u16, u8);
type Label = (StyleKey, String, IDWriteTextLayout, DWRITE_TEXT_METRICS);
type WrapEntry = (u32, u32, String, Rc<[String]>);
pub struct Canvas {
    labels: RefCell<VecDeque<Label>>,
    lines: RefCell<VecDeque<WrapEntry>>,
    light: Cell<bool>,
    factory: ID2D1Factory,
    text: IDWriteFactory,
    rt: ID2D1DCRenderTarget,
    pen: ID2D1SolidColorBrush,
    style: ID2D1StrokeStyle,
    formats: RefCell<HashMap<(u16, u16, u8), IDWriteTextFormat>>,
}
impl Canvas {
    pub fn new() -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let text: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let rt = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            })?;
            if let Ok(params) = text.CreateCustomRenderingParams(
                1.8,
                0.0,
                0.0,
                DWRITE_PIXEL_GEOMETRY_FLAT,
                DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
            ) {
                rt.SetTextRenderingParams(&params);
            }
            let pen = rt.CreateSolidColorBrush(&rgba(0, 1.), None)?;
            let style = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.,
                    ..Default::default()
                },
                None,
            )?;
            Ok(Self {
                factory,
                text,
                rt,
                pen,
                style,
                formats: RefCell::new(HashMap::new()),
                labels: RefCell::default(),
                lines: RefCell::default(),
                light: Cell::new(false),
            })
        }
    }
    pub fn compact(&self, value: bool) {
        if value && !self.light.replace(value) {
            self.labels.borrow_mut().truncate(56);
            self.lines.borrow_mut().clear();
        }
        self.light.set(value);
    }
    pub fn begin(&self, dc: HDC, viewport: &RECT, dpi: u32, background: Color) -> Result<()> {
        unsafe {
            self.rt.BindDC(dc, viewport)?;
            self.rt.SetDpi(dpi as f32, dpi as f32);
            self.rt.BeginDraw();
            self.rt
                .SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            self.rt.Clear(Some(&rgba(background, 1.)));
        }
        Ok(())
    }
    pub fn finish(&self) -> Result<()> {
        unsafe { self.rt.EndDraw(None, None) }
    }
    pub fn clip(&self, r: Rect) {
        unsafe {
            self.rt
                .PushAxisAlignedClip(&r.d2(), D2D1_ANTIALIAS_MODE_ALIASED)
        }
    }
    pub fn pop(&self) {
        unsafe { self.rt.PopAxisAlignedClip() }
    }
    fn ink(&self, c: Color, a: f32) {
        unsafe { self.pen.SetColor(&rgba(c, a)) }
    }
    pub fn fill(&self, r: Rect, rad: f32, c: Color) {
        self.alpha(r, rad, c, 1.)
    }
    pub fn alpha(&self, r: Rect, rad: f32, c: Color, a: f32) {
        if r.w <= 0. || r.h <= 0. || a <= 0. {
            return;
        }
        self.ink(c, a.min(1.));
        unsafe {
            if rad > 0. {
                self.rt.FillRoundedRectangle(&r.rounded(rad), &self.pen)
            } else {
                self.rt.FillRectangle(&r.d2(), &self.pen)
            }
        }
    }
    pub fn edge(&self, r: Rect, rad: f32, c: Color, size: f32) {
        self.ink(c, 1.);
        unsafe {
            self.rt
                .DrawRoundedRectangle(&r.rounded(rad), &self.pen, size, &self.style)
        }
    }
    pub fn dot(&self, x: f32, y: f32, r: f32, c: Color) {
        self.ink(c, 1.);
        unsafe {
            self.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt((x, y)),
                    radiusX: r,
                    radiusY: r,
                },
                &self.pen,
            )
        }
    }
    pub fn ring(&self, x: f32, y: f32, r: f32, c: Color, size: f32) {
        self.ink(c, 1.);
        unsafe {
            self.rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: pt((x, y)),
                    radiusX: r,
                    radiusY: r,
                },
                &self.pen,
                size,
                &self.style,
            )
        }
    }
    pub fn line(&self, a: Point, b: Point, c: Color, size: f32) {
        self.ink(c, 1.);
        unsafe { self.rt.DrawLine(pt(a), pt(b), &self.pen, size, &self.style) }
    }
    pub fn path(&self, p: Point, steps: &[Step], c: Color, size: f32, closed: bool) {
        if steps.is_empty() {
            return;
        }
        self.ink(c, 1.);
        unsafe {
            let Ok(geo) = self.factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = geo.Open() else { return };
            sink.BeginFigure(
                pt(p),
                if size == 0. {
                    D2D1_FIGURE_BEGIN_FILLED
                } else {
                    D2D1_FIGURE_BEGIN_HOLLOW
                },
            );
            for item in steps {
                match *item {
                    Step::Line(p) => sink.AddLine(pt(p)),
                    Step::Curve(a, b, d) => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: pt(a),
                        point2: pt(b),
                        point3: pt(d),
                    }),
                }
            }
            sink.EndFigure(if closed {
                D2D1_FIGURE_END_CLOSED
            } else {
                D2D1_FIGURE_END_OPEN
            });
            if sink.Close().is_ok() {
                if size == 0. {
                    self.rt.FillGeometry(&geo, &self.pen, None)
                } else {
                    self.rt.DrawGeometry(&geo, &self.pen, size, &self.style)
                }
            }
        }
    }
    pub fn poly(&self, points: &[Point], c: Color, size: f32, closed: bool) {
        if let Some((start, other)) = points.split_first() {
            let steps: Vec<_> = other.iter().copied().map(Step::Line).collect();
            self.path(*start, &steps, c, size, closed);
        }
    }
    pub fn arc(&self, x: f32, y: f32, r: f32, start: f32, end: f32, c: Color, width: f32) {
        let count = (((end - start).abs() * r * 1.3).ceil() as usize).clamp(3, 110);
        let points: Vec<_> = (0..=count)
            .map(|k| {
                let a = start + (end - start) * (k as f32 / count as f32);
                (x + r * a.cos(), y + r * a.sin())
            })
            .collect();
        self.poly(&points, c, width, false)
    }
    pub fn shadow(&self, r: Rect, rad: f32, dark: bool, popup: bool) {
        if !dark || popup {
            // 几层低透明度的圆角轮廓，让输入框比浮层更轻。无需纹理或截图。
            let levels: &[(f32, f32, f32)] = if popup {
                &[
                    (1., 1., 0.008),
                    (2., 2., 0.008),
                    (3., 3., 0.008),
                    (4., 4., 0.008),
                    (5., 5., 0.008),
                    (6., 6., 0.007),
                    (7., 7., 0.006),
                    (8., 8., 0.005),
                    (9., 9., 0.005),
                    (10., 10., 0.004),
                    (11., 10., 0.004),
                    (13., 11., 0.004),
                    (15., 11., 0.004),
                    (18., 12., 0.003),
                ]
            } else {
                &[
                    (1., 1., 0.011),
                    (2., 1.25, 0.007),
                    (4., 1.5, 0.004),
                    (7., 3., 0.004),
                    (12., 2., 0.003),
                    (20., 2., 0.002),
                    (31., 0., 0.002),
                    (42., 0., 0.002),
                ]
            };
            for (a, y, t) in levels.iter().rev() {
                self.alpha(
                    r.inset(-a).shift(0., *y),
                    rad + a,
                    0,
                    *t * if dark { 1.6 } else { 1. },
                )
            }
        }
    }
    fn format(&self, size: f32, weight: u16, face: u8) -> Option<IDWriteTextFormat> {
        let key = ((size * 100.).round() as u16, weight, face);
        if let Some(t) = self.formats.borrow().get(&key) {
            return Some(t.clone());
        }
        let family = match face {
            1 => w!("Consolas"),
            2 => w!("Microsoft YaHei UI"),
            3 => w!("Segoe UI Variable Display"),
            _ => w!("Segoe UI"),
        };
        let fmt = unsafe {
            self.text
                .CreateTextFormat(
                    family,
                    None,
                    DWRITE_FONT_WEIGHT(weight as i32),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("zh-CN"),
                )
                .ok()?
        };
        unsafe {
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP).ok()?;
        }
        self.formats.borrow_mut().insert(key, fmt.clone());
        Some(fmt)
    }
    fn layout(
        &self,
        value: &str,
        size: f32,
        weight: u16,
        face: u8,
    ) -> Option<(IDWriteTextLayout, DWRITE_TEXT_METRICS)> {
        let key = ((size * 100.).round() as u16, weight, face);
        let reusable = value.len() <= 220 && !value.is_empty();
        if reusable {
            let mut history = self.labels.borrow_mut();
            if let Some(pos) = history
                .iter()
                .position(|(k, v, _, _)| *k == key && v == value)
            {
                let entry = history.remove(pos)?;
                let pair = (entry.2.clone(), entry.3);
                history.push_front(entry);
                return Some(pair);
            }
        }
        let fmt = self.format(size, weight, face)?;
        let utf: Vec<_> = value.encode_utf16().collect();
        unsafe {
            let layout = self
                .text
                .CreateTextLayout(&utf, &fmt, 100000., 2000.)
                .ok()?;
            let mut metric = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metric).ok()?;
            if reusable {
                let mut history = self.labels.borrow_mut();
                history.push_front((key, value.to_owned(), layout.clone(), metric));
                history.truncate(if self.light.get() { 56 } else { 172 });
            }
            Some((layout, metric))
        }
    }
    /// 整段交给系统断行，而非对每个字符重复测宽。按块限制单个布局的长度。
    pub fn wrap(&self, text: &str, width: f32, size: f32) -> Rc<[String]> {
        if text.is_empty() {
            return Rc::from([]);
        }
        let width = width.max(8.);
        let k = width.to_bits();
        let v = size.to_bits();
        let mut cache = self.lines.borrow_mut();
        if let Some(index) = cache
            .iter()
            .position(|(w, h, s, _)| *w == k && *h == v && s == text)
            && let Some(old) = cache.remove(index)
        {
            let output = old.3.clone();
            cache.push_front(old);
            return output;
        }
        let mut out = Vec::new();
        if let Some(fmt) = self.format(size, 400, 0) {
            let mut rest = text;
            while !rest.is_empty() {
                let split = rest.floor_char_boundary(8192);
                let endpoint = if split < rest.len() {
                    rest[..split]
                        .rfind('\n')
                        .filter(|i| *i > 0)
                        .map_or(split, |i| i + 1)
                } else {
                    split
                };
                let piece = &rest[..endpoint];
                rest = &rest[endpoint..];
                let utf: Vec<_> = piece.encode_utf16().collect();
                let ok = || -> Option<Vec<String>> {
                    unsafe {
                        let layout = self
                            .text
                            .CreateTextLayout(&utf, &fmt, width, 4_000_000.)
                            .ok()?;
                        layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP).ok()?;
                        let mut n = 0;
                        let _ = layout.GetLineMetrics(None, &mut n);
                        if n == 0 || n as usize > utf.len() + 1 {
                            return None;
                        }
                        let mut metrics = vec![DWRITE_LINE_METRICS::default(); n as usize];
                        layout.GetLineMetrics(Some(&mut metrics), &mut n).ok()?;
                        let mut offset = 0;
                        let mut lines = Vec::with_capacity(n as usize);
                        for line in metrics.iter().take(n as usize) {
                            let length = line.length as usize;
                            if length == 0 {
                                continue;
                            }
                            let slice = utf.get(offset..offset + length)?;
                            let row = String::from_utf16_lossy(slice);
                            lines.push(row.trim_end_matches(['\r', '\n']).to_owned());
                            offset += length;
                        }
                        (offset == utf.len()).then_some(lines)
                    }
                };
                if let Some(lines) = ok() {
                    out.extend(lines)
                } else {
                    out.extend(piece.lines().map(String::from))
                }
            }
        }
        if out.is_empty() {
            out.extend(text.lines().map(String::from))
        }
        let lines: Rc<[String]> = Rc::from(out);
        if text.len() <= 256 * 1024 {
            let mut used = text.len();
            let limit = if self.light.get() {
                256 * 1024
            } else {
                1200 * 1024
            };
            let count = cache
                .iter()
                .take_while(|(_, _, s, _)| {
                    used += s.len();
                    used <= limit
                })
                .count();
            cache.truncate(count.min(if self.light.get() { 80 } else { 288 }));
            cache.push_front((k, v, text.into(), lines.clone()));
        }
        lines
    }
    pub fn measure(&self, value: &str, size: f32, weight: u16) -> f32 {
        self.layout(value, size, weight, 0)
            .map_or(0., |(_, m)| m.widthIncludingTrailingWhitespace)
    }
    pub fn label(&self, value: &str, x: f32, y: f32, size: f32, c: Color, w: u16) {
        self.text_at(value, x, y, size, c, w, 0, 0., 0.);
    }
    pub fn center(&self, value: &str, x: f32, y: f32, size: f32, c: Color, w: u16) {
        self.text_at(value, x, y, size, c, w, 0, 0.5, 0.);
    }
    pub fn right(&self, value: &str, x: f32, y: f32, size: f32, c: Color, w: u16) {
        self.text_at(value, x, y, size, c, w, 0, 1., 0.);
    }
    pub fn text_at(
        &self,
        value: &str,
        x: f32,
        y: f32,
        size: f32,
        c: Color,
        w: u16,
        face: u8,
        anchor: f32,
        width: f32,
    ) {
        if value.is_empty() {
            return;
        }
        let Some((layout, m)) = self.layout(value, size, w, face) else {
            return;
        };
        let natural = m.widthIncludingTrailingWhitespace;
        let scale = if natural > 0. && width > 0. {
            (width / natural).clamp(0.80, 1.20)
        } else {
            1.
        };
        let px = x - anchor * natural * scale;
        let py = y - m.height * 0.5;
        self.ink(c, 1.);
        unsafe {
            if scale != 1. {
                self.rt.SetTransform(&Matrix3x2 {
                    M11: scale,
                    M22: 1.,
                    M31: px,
                    M32: py,
                    ..Default::default()
                });
                self.rt.DrawTextLayout(
                    pt((0., 0.)),
                    &layout,
                    &self.pen,
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
                self.rt.SetTransform(&Matrix3x2 {
                    M11: 1.,
                    M22: 1.,
                    ..Default::default()
                });
            } else {
                self.rt.DrawTextLayout(
                    pt((px, py)),
                    &layout,
                    &self.pen,
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
            }
        }
    }
    pub fn truncate(&self, s: &str, max_width: f32, size: f32, weight: u16) -> String {
        if s.len() > 3072 {
            let cut = s.char_indices().nth(600).map_or(s.len(), |(i, _)| i);
            return self.truncate(&format!("{}…", &s[..cut]), max_width, size, weight);
        }
        if self.measure(s, size, weight) <= max_width {
            return s.to_string();
        }
        let limit = (max_width - self.measure("…", size, weight)).max(0.);
        let idx: Vec<_> = s.char_indices().map(|(i, _)| i).collect();
        let mut lo = 0;
        let mut hi = idx.len();
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.measure(&s[..idx[mid]], size, weight) <= limit {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        format!("{}…", &s[..idx[lo.saturating_sub(1)]])
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Formatting {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub mono: bool,
    pub link: bool,
    pub start: u32,
    pub len: u32,
}
#[derive(Clone)]
pub struct Paragraph {
    raw: IDWriteTextLayout,
    pub source: Rc<str>,
    pub width: f32,
    pub height: f32,
}
impl Paragraph {
    pub fn at(&self, x: f32, y: f32) -> u32 {
        let mut metric = DWRITE_HIT_TEST_METRICS::default();
        let (mut trail, mut inside) = (windows::core::BOOL(0), windows::core::BOOL(0));
        if unsafe {
            self.raw
                .HitTestPoint(x, y, &mut trail, &mut inside, &mut metric)
        }
        .is_err()
        {
            return 0;
        }
        metric.textPosition + if trail.as_bool() { metric.length } else { 0 }
    }
    pub fn boxes(&self, start: u32, len: u32) -> Vec<Rect> {
        if len == 0 {
            return Vec::new();
        }
        let mut size = 0;
        unsafe {
            let _ = self
                .raw
                .HitTestTextRange(start, len, 0., 0., None, &mut size);
            if size == 0 || size > 4000 {
                return Vec::new();
            }
            let mut ranges = vec![DWRITE_HIT_TEST_METRICS::default(); size as usize];
            if self
                .raw
                .HitTestTextRange(start, len, 0., 0., Some(&mut ranges), &mut size)
                .is_err()
            {
                return Vec::new();
            }
            ranges
                .iter()
                .map(|v| rect(v.left, v.top, v.width, v.height))
                .collect()
        }
    }
}
pub struct Image {
    pub(crate) raw: ID2D1Bitmap,
    pub w: f32,
    pub h: f32,
}
impl Canvas {
    pub fn text_block(
        &self,
        text: &str,
        width: f32,
        size: f32,
        line: f32,
        base_weight: u16,
        code: bool,
        runs: &[Formatting],
    ) -> Option<Paragraph> {
        let font = self.format(size, base_weight, u8::from(code))?;
        let raw: Vec<_> = text.encode_utf16().collect();
        unsafe {
            let layout = self
                .text
                .CreateTextLayout(&raw, &font, width.max(8.), 4_000_000.)
                .ok()?;
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP).ok()?;
            layout
                .SetLineSpacing(
                    DWRITE_LINE_SPACING_METHOD_UNIFORM,
                    line,
                    (line * 0.5 + size * 0.307).round(),
                )
                .ok()?;
            for s in runs {
                if s.len == 0 {
                    continue;
                }
                let range = DWRITE_TEXT_RANGE {
                    startPosition: s.start,
                    length: s.len,
                };
                if s.bold {
                    let _ = layout.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, range);
                }
                if s.italic {
                    let _ = layout.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, range);
                }
                if s.strike {
                    let _ = layout.SetStrikethrough(true, range);
                }
                if s.link {
                    let _ = layout.SetUnderline(true, range);
                }
                if s.mono {
                    let _ = layout.SetFontFamilyName(w!("Consolas"), range);
                    let _ = layout.SetFontSize((size - 0.5).max(10.), range);
                }
            }
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics).ok()?;
            Some(Paragraph {
                raw: layout,
                source: Rc::from(text),
                width: metrics.width,
                height: metrics.height.max(line),
            })
        }
    }
    pub fn paragraph(&self, body: &Paragraph, x: f32, y: f32, c: Color) {
        self.ink(c, 1.);
        unsafe {
            self.rt.DrawTextLayout(
                pt((x, y)),
                &body.raw,
                &self.pen,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
    }
    pub fn image(&self, bytes: &[u8], w: u32, h: u32) -> Option<Image> {
        if w == 0 || h == 0 || w > 512 || h > 512 || bytes.len() != w as usize * h as usize * 4 {
            return None;
        }
        let raw = unsafe {
            self.rt
                .CreateBitmap(
                    D2D_SIZE_U {
                        width: w,
                        height: h,
                    },
                    Some(bytes.as_ptr().cast()),
                    w * 4,
                    &D2D1_BITMAP_PROPERTIES {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        dpiX: 96.,
                        dpiY: 96.,
                    },
                )
                .ok()?
        };
        Some(Image {
            raw,
            w: w as f32,
            h: h as f32,
        })
    }
    pub fn bitmap(&self, image: &Image, dest: Rect) {
        let scale = (dest.w / image.w).min(dest.h / image.h).min(1.);
        let target = rect(
            dest.cx() - image.w * scale / 2.,
            dest.cy() - image.h * scale / 2.,
            image.w * scale,
            image.h * scale,
        );
        unsafe {
            self.rt.DrawBitmap(
                &image.raw,
                Some(&target.d2()),
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }
}

impl Canvas {
    pub fn highlight(
        &self,
        layout: &Paragraph,
        groups: &[super::history::syntax::Token],
        dark: bool,
    ) {
        use super::history::syntax::Style::*;
        let mut brushes = HashMap::<Color, ID2D1SolidColorBrush>::new();
        for token in groups {
            let (a, b) = match token.kind {
                Keyword | Op => (0xc72d66, 0xff88b6),
                Value | Add => (0x1462ae, 0x8ccaff),
                Number => (0xc14b19, 0xffb88a),
                Comment => (0x6c6c70, 0xaaaaae),
                Name | Patch => (0x753bd1, 0xc6a5ff),
                Remove => (0xb92c38, 0xff989c),
            };
            let tint = if dark { b } else { a };
            let range = DWRITE_TEXT_RANGE {
                startPosition: token.start,
                length: token.len,
            };
            unsafe {
                let brush = match brushes.entry(tint) {
                    std::collections::hash_map::Entry::Occupied(it) => it.into_mut(),
                    std::collections::hash_map::Entry::Vacant(it) => {
                        let Ok(value) = self.rt.CreateSolidColorBrush(&rgba(tint, 1.), None) else {
                            continue;
                        };
                        it.insert(value)
                    }
                };
                let _ = layout.raw.SetDrawingEffect(&*brush, range);
                if token.kind == Comment {
                    let _ = layout.raw.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, range);
                }
            }
        }
    }
}
