//! 从当前的下边界或可见行锚点双向排版，仅为屏幕附近的消息保留 DirectWrite 布局。
//! Markdown 事件分组沿用 0.177.4-c13 的开源备用窗口实现，不执行 HTML 或外部图片请求。
use super::{
    api::{Action, Message, Wake},
    icons::{Icon, icon},
    paint::{Canvas, Formatting, Paragraph, Rect, blend, rect},
    render::Draw,
    state::{Target, Viewport},
};
use std::{
    collections::hash_map::DefaultHasher,
    collections::{HashMap, VecDeque},
    hash::{Hash, Hasher},
    rc::Rc,
};
mod pictures;
pub(super) mod syntax;
use pictures::Pictures;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use url::Url;

#[derive(Default)]
struct Document(Vec<Block>);
enum Block {
    Text(Vec<Span>),
    Code(String, String),
    Table(Vec<Vec<String>>),
    Line,
}
#[derive(Clone, Copy, Default)]
struct Format {
    strong: bool,
    italic: bool,
    strike: bool,
    head: u8,
    quote: bool,
    mono: bool,
    link: bool,
}
struct Span {
    format: Format,
    body: String,
    link: Option<String>,
}

pub(super) fn safe_href(s: &str) -> bool {
    s.len() <= 4096
        && !s.chars().any(char::is_control)
        && Url::parse(s).ok().is_some_and(|v| {
            matches!(v.scheme(), "https" | "http")
                && v.has_host()
                && v.username().is_empty()
                && v.password().is_none()
        })
}

impl Document {
    fn parse(s: &str) -> Self {
        let parser = Parser::new_ext(
            s,
            Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS,
        );
        let mut out = Self::default();
        let mut spans = Vec::new();
        let mut style = Format::default();
        let mut code = None::<(String, String)>;
        let mut table = None::<Vec<Vec<String>>>;
        let mut list: Vec<Option<u64>> = Vec::new();
        let mut link = None;
        let flush = |doc: &mut Self, spans: &mut Vec<Span>| {
            if !spans.is_empty() {
                doc.0.push(Block::Text(std::mem::take(spans)));
            }
        };
        for event in parser {
            match event {
                Event::Start(tag) => match tag {
                    Tag::Heading { level, .. } => {
                        flush(&mut out, &mut spans);
                        style.head = level as u8;
                    }
                    Tag::Strong => style.strong = true,
                    Tag::Emphasis => style.italic = true,
                    Tag::Strikethrough => style.strike = true,
                    Tag::BlockQuote => {
                        flush(&mut out, &mut spans);
                        style.quote = true;
                    }
                    Tag::List(start) => list.push(start),
                    Tag::Item => {
                        flush(&mut out, &mut spans);
                        let mut body = "  ".repeat(list.len().saturating_sub(1).min(16));
                        if let Some(Some(n)) = list.last_mut() {
                            body.push_str(&format!("{n}.  "));
                            *n = n.saturating_add(1);
                        } else {
                            body.push_str("•  ");
                        }
                        spans.push(Span {
                            body,
                            format: style,
                            link: None,
                        });
                    }
                    Tag::CodeBlock(kind) => {
                        flush(&mut out, &mut spans);
                        let language = match kind {
                            CodeBlockKind::Fenced(v) => v.into_string(),
                            _ => String::new(),
                        };
                        code = Some((language, String::new()));
                    }
                    Tag::Table(_) => {
                        flush(&mut out, &mut spans);
                        table = Some(Vec::new());
                    }
                    Tag::TableHead | Tag::TableRow => {
                        if let Some(t) = table.as_mut() {
                            t.push(Vec::new());
                        }
                    }
                    Tag::TableCell => {
                        if let Some(row) = table.as_mut().and_then(|t| t.last_mut()) {
                            row.push(String::new());
                        }
                    }
                    Tag::Link { dest_url, .. } => {
                        if safe_href(&dest_url) {
                            link = Some(dest_url.into_string());
                            style.link = true;
                        }
                    }
                    Tag::Image { .. } => spans.push(Span {
                        body: "〔图片〕".into(),
                        format: style,
                        link: None,
                    }),
                    _ => (),
                },
                Event::End(tag) => match tag {
                    TagEnd::Paragraph | TagEnd::Item => flush(&mut out, &mut spans),
                    TagEnd::Heading(_) => {
                        flush(&mut out, &mut spans);
                        style.head = 0;
                    }
                    TagEnd::BlockQuote => {
                        flush(&mut out, &mut spans);
                        style.quote = false;
                    }
                    TagEnd::Strong => style.strong = false,
                    TagEnd::Emphasis => style.italic = false,
                    TagEnd::Strikethrough => style.strike = false,
                    TagEnd::Link => {
                        link = None;
                        style.link = false;
                    }
                    TagEnd::List(_) => {
                        list.pop();
                    }
                    TagEnd::CodeBlock => {
                        if let Some((name, body)) = code.take() {
                            out.0.push(Block::Code(name, body));
                        }
                    }
                    TagEnd::Table => {
                        if let Some(rows) = table.take() {
                            out.0.push(Block::Table(rows));
                        }
                    }
                    _ => (),
                },
                Event::Rule => {
                    flush(&mut out, &mut spans);
                    out.0.push(Block::Line);
                }
                item => {
                    let mut fmt = style;
                    let body = match item {
                        Event::Text(v)
                        | Event::Html(v)
                        | Event::InlineHtml(v)
                        | Event::FootnoteReference(v) => v.into_string(),
                        Event::Code(v) => {
                            fmt.mono = true;
                            v.into_string()
                        }
                        Event::SoftBreak | Event::HardBreak => "\n".into(),
                        Event::TaskListMarker(done) => {
                            if done {
                                "[已完成] ".into()
                            } else {
                                "[ ] ".into()
                            }
                        }
                        _ => continue,
                    };
                    if let Some((_, raw)) = code.as_mut() {
                        raw.push_str(&body);
                    } else if let Some(cell) = table
                        .as_mut()
                        .and_then(|v| v.last_mut())
                        .and_then(|v| v.last_mut())
                    {
                        cell.push_str(&body);
                    } else {
                        spans.push(Span {
                            body,
                            format: fmt,
                            link: link.clone(),
                        });
                    }
                }
            }
        }
        flush(&mut out, &mut spans);
        out
    }
}

const PAGE_BYTES: usize = 24 * 1024;
fn user(m: &Message) -> bool {
    matches!(m.kind.as_str(), "userMessage" | "user")
}
fn tool(m: &Message) -> bool {
    !matches!(
        m.kind.as_str(),
        "userMessage" | "user" | "agentMessage" | "assistant" | "plan" | "message"
    )
}
fn key(m: &Message, index: usize) -> String {
    if !m.id.is_empty() {
        m.id.clone()
    } else {
        format!("local-{}-{index}", m.kind)
    }
}
fn section(text: &str, n: usize) -> (&str, usize, usize) {
    let count = text.len().div_ceil(PAGE_BYTES).max(1);
    let part = n.min(count - 1);
    // 各段以相同的确定性边界切分，尽量选前一个完整行尾；不会截断 UTF-8。
    let at = |index: usize| {
        let stop = text.floor_char_boundary(index * PAGE_BYTES);
        if stop == 0 || stop == text.len() {
            return stop;
        }
        let start = text.floor_char_boundary(stop.saturating_sub(1024));
        text[start..stop]
            .rfind('\n')
            .map_or(stop, |n| start + n + 1)
    };
    let left = at(part);
    let right = at(part + 1);
    (&text[left..right], part, count)
}
fn continuous_code(text: &str) -> Option<(&str, usize, usize, usize)> {
    let start = text.trim_start();
    let fence = if start.starts_with("```") {
        "```"
    } else if start.starts_with("~~~") {
        "~~~"
    } else {
        return None;
    };
    let (header, rest) = start.split_once('\n')?;
    if header.len() > 180 {
        return None;
    }
    let lang = header.strip_prefix(fence)?.trim();
    let body = text.len() - rest.len();
    let mut at = body;
    for row in rest.split_inclusive('\n') {
        if row.trim() == fence {
            return Some((lang, body, at, at + row.len()));
        }
        at += row.len();
    }
    Some((lang, body, text.len(), text.len()))
}
struct Text {
    paragraph: Paragraph,
    links: Vec<(Rect, String)>,
    inline_code: Vec<Rect>,
    quote: bool,
}
enum Piece {
    Text(Text),
    Separator,
    Code {
        language: String,
        paragraph: Paragraph,
        source: Rc<str>,
    },
    Cells(Vec<(Paragraph, f32)>, bool),
    Bubble(Paragraph),
    Tool,
    Images(usize, bool),
    Page(usize, usize),
    Load,
    Actions,
}
struct Part {
    top: f32,
    height: f32,
    kind: Piece,
}
#[derive(Default)]
struct Plan {
    parts: Vec<Part>,
    height: f32,
    dark: bool,
    whole_code: Option<(usize, usize)>,
    pager: Option<(usize, usize)>,
}
fn code_language(language: &str) -> String {
    let name = language.split_whitespace().next().unwrap_or("");
    match name.to_ascii_lowercase().as_str() {
        "rust" | "rs" => "Rust".into(),
        "javascript" | "js" => "JavaScript".into(),
        "typescript" | "ts" => "TypeScript".into(),
        "py" | "python" => "Python".into(),
        "sh" | "bash" => "Shell".into(),
        "json" => "JSON".into(),
        "powershell" | "ps1" => "PowerShell".into(),
        "" => "代码".into(),
        _ => name.chars().take(54).collect(),
    }
}
impl Plan {
    fn push(&mut self, piece: Piece, height: f32, gap: f32) {
        if !self.parts.is_empty() {
            self.height += gap
        }
        self.parts.push(Part {
            top: self.height,
            height,
            kind: piece,
        });
        self.height += height;
    }
    fn code(&mut self, c: &Canvas, width: f32, label: &str, source: &str, gap: f32) {
        let trimmed = source.trim_end_matches(['\r', '\n']);
        if let Some(paragraph) = c.text_block(trimmed, width - 42., 12., 19.5, 400, true, &[]) {
            syntax::paint(c, &paragraph, label, self.dark);
            let h = paragraph.height + 62.;
            self.push(
                Piece::Code {
                    paragraph,
                    source: Rc::from(source),
                    language: code_language(label),
                },
                h,
                gap,
            );
        }
    }
    fn block(&mut self, c: &Canvas, w: f32, runs: Vec<Span>) {
        let Some(first) = runs.first() else { return };
        let hh = first.format.head;
        let quote = first.format.quote;
        let (size, line) = match hh {
            1 => (23., 32.),
            2 => (19., 28.),
            3..=6 => (16., 24.),
            _ => (14., 22.70),
        };
        let mut flat = String::new();
        let mut ranges = Vec::new();
        let mut links = Vec::new();
        let mut idx = 0;
        for span in runs {
            let length = span.body.encode_utf16().count() as u32;
            flat.push_str(&span.body);
            let fmt = span.format;
            if fmt.strong || fmt.italic || fmt.strike || fmt.mono || fmt.link {
                ranges.push(Formatting {
                    bold: fmt.strong,
                    italic: fmt.italic,
                    strike: fmt.strike,
                    mono: fmt.mono,
                    link: fmt.link,
                    start: idx,
                    len: length,
                });
            }
            if let Some(href) = span.link {
                links.push((idx, length, href))
            }
            idx += length
        }
        let Some(p) = c.text_block(
            &flat,
            w - if quote { 17. } else { 0. },
            size,
            line,
            if hh > 0 { 600 } else { 400 },
            false,
            &ranges,
        ) else {
            return;
        };
        let h = p.height;
        let mut underlines = vec![];
        for (start, length, dest) in links {
            for r in p.boxes(start, length) {
                underlines.push((r, dest.clone()))
            }
        }
        let mut gray = vec![];
        for r in ranges {
            if r.mono {
                gray.extend(p.boxes(r.start, r.len))
            }
        }
        let mut gap = if hh > 0 {
            18.
        } else if matches!(self.parts.last().map(|p| &p.kind), Some(Piece::Code { .. })) {
            18.1
        } else {
            14.67
        };
        if flat.starts_with('•') {
            gap = 5.
        }
        self.push(
            Piece::Text(Text {
                paragraph: p,
                links: underlines,
                inline_code: gray,
                quote,
            }),
            h,
            gap,
        );
    }
    fn markdown(&mut self, c: &Canvas, w: f32, raw: &str) {
        let mut cells = 0;
        // 事件极度密集时退回可复制的源文本；避免为每个单字符创建一份系统布局对象。
        let document = Document::parse(raw);
        for block in &document.0 {
            if let Block::Table(rows) = block {
                for row in rows {
                    cells += row.len()
                }
            }
            if let Block::Text(runs) = block {
                cells += runs.len()
            }
        }
        if document.0.len() > 450 || cells > 950 {
            self.code(c, w, "Markdown", raw, 10.);
            return;
        }
        for b in document.0 {
            match b {
                Block::Text(runs) => self.block(c, w, runs),
                Block::Line => self.push(Piece::Separator, 1., 13.),
                Block::Code(lang, src) => self.code(c, w, &lang, &src, 13.),
                Block::Table(lines) => {
                    let n = lines.iter().map(Vec::len).max().unwrap_or(0).max(1);
                    if n > 11 || w / (n as f32) < 42. {
                        let raw = lines
                            .iter()
                            .map(|r| r.join(" │ "))
                            .collect::<Vec<_>>()
                            .join("\n");
                        self.code(c, w, "表格", &raw, 12.);
                        continue;
                    }
                    let mut weights = vec![1f32; n];
                    for line in &lines {
                        for (i, cell) in line.iter().enumerate() {
                            weights[i] =
                                weights[i].max((cell.chars().take(50).count() as f32).powf(0.57))
                        }
                    }
                    let usable = (w - 29. * n as f32).max(0.);
                    let total: f32 = weights.iter().sum();
                    for (n, line) in lines.into_iter().enumerate() {
                        let mut cols = Vec::new();
                        let mut h = 29f32;
                        for (i, field) in line.iter().enumerate() {
                            let width = 29. + usable * weights[i] / total;
                            if let Some(txt) = c.text_block(
                                field,
                                width - 15.,
                                13.3,
                                19.3,
                                if n == 0 { 600 } else { 400 },
                                false,
                                &[],
                            ) {
                                h = h.max(txt.height + 10.);
                                cols.push((txt, width))
                            }
                        }
                        self.push(Piece::Cells(cols, n == 0), h, if n == 0 { 12. } else { 0. })
                    }
                }
            }
        }
    }
    fn build(d: &Draw<'_>, i: usize, id: &str) -> Self {
        let c = d.c;
        let s = d.s;
        let m = &s.data.messages[i];
        let (raw, page, count) = section(&m.text, *s.unfolded.get(id).unwrap_or(&0));
        let mut p = Self {
            dark: d.t.dark,
            ..Default::default()
        };
        let width = d.l.input.w;
        if !m.images.is_empty() {
            let preview = !s.data.light || s.expanded.contains(id);
            let cols = (width / 149.).floor().max(1.) as usize;
            let rows = m.images.len().min(24).div_ceil(cols);
            p.push(
                Piece::Images(cols, preview),
                rows as f32 * if preview { 112. } else { 34. },
                0.,
            );
        }
        let open = s.expanded.contains(id);
        if user(m) {
            if !raw.is_empty()
                && let Some(text) = c.text_block(
                    raw,
                    (width * 0.81 - 31.).max(50.),
                    14.,
                    22.2,
                    400,
                    false,
                    &[],
                )
            {
                let h = text.height + 17.;
                p.push(Piece::Bubble(text), h, 6.);
            }
        } else if tool(m) {
            p.push(Piece::Tool, 28., 6.);
            if open && !raw.is_empty() {
                p.code(
                    c,
                    width,
                    if m.kind == "fileChange" {
                        "Diff"
                    } else {
                        "输出"
                    },
                    raw,
                    4.,
                )
            }
        } else if count > 1
            && let Some((language, start, end, next)) = continuous_code(&m.text)
        {
            let offset = (raw.as_ptr() as usize).saturating_sub(m.text.as_ptr() as usize);
            let tail = offset + raw.len();
            let a = offset.max(start);
            let b = tail.min(end);
            if a < b {
                p.code(c, width, language, &m.text[a..b], 0.);
                p.whole_code = Some((start, end));
            }
            if tail > next {
                p.markdown(c, width, &m.text[offset.max(next)..tail])
            }
        } else {
            p.markdown(c, width, raw)
        }
        if count > 1 {
            p.pager = Some((page, count))
        }
        if m.expandable && (!tool(m) || open) {
            p.push(Piece::Load, 29., 6.)
        }
        if count > 1 && (!tool(m) || open) {
            p.push(Piece::Page(page, count), 30., 8.)
        }
        if !m.text.is_empty() && (!tool(m) || open) {
            p.push(Piece::Actions, 22., if user(m) { 3. } else { 7.2 })
        }
        if p.height == 0. {
            p.push(Piece::Tool, 27., 0.)
        }
        p
    }
}

#[derive(Clone, Hash, PartialEq, Eq)]
struct Key {
    row_id: String,
    hash: u64,
    part: usize,
    width: i32,
    open: bool,
    compact: bool,
    dark: bool,
}
struct Visible {
    index: usize,
    id: String,
    y: f32,
    plan: Rc<Plan>,
}
impl Visible {
    fn bottom(&self) -> f32 {
        self.y + self.plan.height
    }
}
#[derive(Default)]
pub struct History {
    cached: HashMap<Key, (Rc<Plan>, u64)>,
    tick: u64,
    next: Option<Viewport>,
    pictures: Pictures,
}
impl History {
    pub fn bind(&mut self, wake: Wake) {
        self.pictures.bind(wake)
    }
    pub fn poll(&mut self) -> bool {
        self.pictures.poll()
    }
    pub fn reset(&mut self) {
        self.cached.clear();
        self.pictures.reset();
        self.next = None
    }
    pub fn finish(&mut self, out: &mut Viewport) {
        if let Some(new) = self.next.take() {
            *out = new
        }
    }
    fn plan(&mut self, d: &Draw<'_>, idx: usize) -> Visible {
        let m = &d.s.data.messages[idx];
        let id = key(m, idx);
        let part = *d.s.unfolded.get(&id).unwrap_or(&0);
        let mut hasher = DefaultHasher::new();
        section(&m.text, part).0.hash(&mut hasher);
        m.text.len().hash(&mut hasher);
        m.kind.hash(&mut hasher);
        m.images.len().hash(&mut hasher);
        m.expandable.hash(&mut hasher);
        let key = Key {
            row_id: id.clone(),
            hash: hasher.finish(),
            part,
            width: (d.l.input.w * 64.).round() as i32,
            open: d.s.expanded.contains(&id),
            compact: d.s.data.light,
            dark: d.t.dark,
        };
        let plan = self
            .cached
            .entry(key)
            .or_insert_with(|| (Rc::new(Plan::build(d, idx, &id)), self.tick));
        plan.1 = self.tick;
        Visible {
            index: idx,
            id,
            y: 0.,
            plan: plan.0.clone(),
        }
    }
    fn neighbors(&mut self, d: &Draw<'_>, rows: &mut VecDeque<Visible>, r: Rect) {
        while let Some(first) = rows.front()
            && first.index > 0
            && first.y > r.y - 12.
        {
            let mut row = self.plan(d, first.index - 1);
            row.y = first.y - 18. - row.plan.height;
            rows.push_front(row);
        }
        while let Some(last) = rows.back()
            && last.index + 1 < d.s.data.messages.len()
            && last.bottom() < r.bottom() + 12.
        {
            let mut row = self.plan(d, last.index + 1);
            row.y = last.bottom() + 18.;
            rows.push_back(row)
        }
    }
    fn place(&mut self, d: &Draw<'_>, r: Rect) -> VecDeque<Visible> {
        let ms = &d.s.data.messages;
        let viewport = &d.s.history;
        if ms.is_empty() {
            return VecDeque::new();
        }
        let older = d.s.data.can_older;
        let first_y = r.y + if older { 46. } else { 10. };
        let last_y = r.bottom() - 26.;
        let mut anchor = if let Some(idx) = viewport.jump {
            let mut item = self.plan(d, idx.min(ms.len() - 1));
            item.y = first_y
                - (item.plan.height - r.h + 52.).max(0.) * viewport.jump_fraction.clamp(0., 1.);
            item
        } else if !viewport.at_end
            && let Some((id, oy)) = &viewport.anchor
            && let Some(idx) = ms.iter().enumerate().find_map(|(n, x)| {
                if (!x.id.is_empty() && x.id == *id) || (x.id.is_empty() && key(x, n) == *id) {
                    Some(n)
                } else {
                    None
                }
            })
        {
            let mut item = self.plan(d, idx);
            item.y = r.y + oy;
            item
        } else {
            let mut item = self.plan(d, ms.len() - 1);
            item.y = last_y - item.plan.height;
            item
        };
        anchor.y += viewport.delta.clamp(-r.h * 2., r.h * 2.);
        let mut rows = VecDeque::from([anchor]);
        for _ in 0..3 {
            self.neighbors(d, &mut rows, r);
            let head = &rows[0];
            let tail = &rows[rows.len() - 1];
            let shift = if head.index == 0 && head.y > first_y {
                first_y - head.y
            } else if tail.index == ms.len() - 1 && tail.bottom() < last_y - 0.2 {
                if head.index == 0 {
                    (last_y - tail.bottom()).min(first_y - head.y)
                } else {
                    last_y - tail.bottom()
                }
            } else {
                0.
            };
            if shift.abs() < 0.125 {
                break;
            }
            for row in &mut rows {
                row.y += shift
            }
        }
        let head = rows
            .iter()
            .find(|it| it.bottom() >= r.y)
            .unwrap_or(&rows[0]);
        let tail = rows
            .iter()
            .rev()
            .find(|it| it.y <= r.bottom())
            .unwrap_or(&rows[rows.len() - 1]);
        let start = head.index == 0 && head.y >= first_y - 0.5;
        let end = tail.index + 1 == ms.len() && tail.bottom() <= last_y + 0.5;
        self.next = Some(Viewport {
            offset: if head.y < r.y {
                (r.y - head.y) / head.plan.height.max(1.)
            } else {
                0.
            },
            at_start: start,
            at_end: end,
            anchor: Some((head.id.clone(), head.y - r.y)),
            jump: None,
            jump_fraction: 0.,
            delta: 0.,
            leading: head.index,
            trailing: tail.index,
        });
        rows
    }
    pub fn draw(&mut self, d: &mut Draw<'_>, view: Rect) {
        self.tick = self.tick.wrapping_add(1);
        let rows = self.place(d, view);
        let c = d.c;
        let t = d.t;
        let s = d.s;
        c.clip(view);
        if rows.is_empty() {
            self.next = Some(Viewport {
                at_end: true,
                at_start: true,
                ..Default::default()
            });
            if s.data.loading {
                c.center("正在读取历史记录…", view.cx(), view.cy(), 14., t.muted, 400)
            }
        }
        if s.data.can_older
            && let Some(first) = rows.front()
            && first.index == 0
            && first.y >= view.y - 2.
        {
            let r = rect(view.cx() - 76., first.y - 39., 152., 27.);
            c.fill(r, 14., t.field);
            c.center(
                if s.data.loading {
                    "正在读取…"
                } else {
                    "加载更早的消息"
                },
                r.cx(),
                r.cy(),
                13.,
                t.muted,
                400,
            );
            d.f.add(
                r,
                if s.data.loading {
                    Target::Quiet
                } else {
                    Target::Fire(Action::Older)
                },
                "",
            )
        }
        for row in &rows {
            if row.bottom() >= view.y && row.y <= view.bottom() {
                self.draw_one(d, row, view)
            }
        }
        c.pop();
        if let Some(v) = &self.next {
            self.position(d, v, view, &rows);
        }
        let soft = if s.data.light { 7 } else { 25 };
        if self.cached.len() > soft {
            let mut age = self
                .cached
                .iter()
                .map(|(k, (_, at))| (k.clone(), *at))
                .collect::<Vec<_>>();
            age.sort_by_key(|v| v.1);
            for (k, last) in age {
                if self.cached.len() <= soft || last == self.tick {
                    break;
                }
                self.cached.remove(&k);
            }
        }
    }
    fn position(&self, d: &mut Draw<'_>, v: &Viewport, r: Rect, visible: &VecDeque<Visible>) {
        let c = d.c;
        let s = d.s;
        let t = d.t;
        let w = d.l.input.w;
        let ms = &s.data.messages;
        let users = ms
            .iter()
            .enumerate()
            .filter_map(|(i, m)| user(m).then_some(i))
            .collect::<Vec<_>>();
        if d.l.body.w - w > 87. && users.len() > 1 {
            let x = d.l.body.x + 19.7;
            let top = d.l.body.y + 128.;
            let last = (d.l.h - 79.).max(top);
            let max = ((last - top) / 10.).floor() as usize + 1;
            let count = users.len().min(max);
            let first = if count == users.len() {
                top + (max - count) as f32 * 5.
            } else {
                top
            };
            for n in 0..count {
                let i = users[n * (users.len() - 1) / (count - 1).max(1)];
                let y = first + n as f32 * 10.;
                let row = rect(x - 8., y - 4.6, 16., 9.2);
                let hover = row.contains(s.cursor) && s.menu == super::state::Menu::None;
                let width = if hover { 10. } else { 6. };
                let alpha = if hover || i == v.leading.saturating_sub(1) {
                    0.86
                } else {
                    0.35 * ((n + 1) as f32 / 4.).min(1.)
                };
                c.fill(
                    rect(x - width / 2., y, width, 1.95),
                    0.,
                    blend(t.bg, t.muted, alpha),
                );
                d.f.add(
                    row,
                    Target::Jump(i),
                    &ms[i]
                        .text
                        .chars()
                        .take(43)
                        .map(|x| if x.is_control() { ' ' } else { x })
                        .collect::<String>(),
                );
            }
        }
        if ms.len() > 2 || !v.at_start || !v.at_end {
            let track = rect(r.right() - 8., r.y + 13., 6., (d.l.h - r.y - 24.).max(40.));
            d.f.timeline_track = track.inset(-2.);
            let coverage = visible
                .iter()
                .filter(|it| it.index >= v.leading && it.index <= v.trailing)
                .map(|it| {
                    ((it.bottom().min(r.bottom()) - it.y.max(r.y)) / it.plan.height.max(1.))
                        .clamp(0., 1.)
                })
                .sum::<f32>();
            let shown = coverage / ms.len().max(1) as f32;
            let th = (track.h * shown).clamp(39., (track.h - 3.).max(39.));
            let pct = if v.at_end {
                1.
            } else {
                (v.leading as f32 + v.offset) / ms.len().max(1) as f32
            };
            c.fill(
                rect(
                    track.x,
                    track.y + pct.clamp(0., 1.) * (track.h - th),
                    track.w,
                    th,
                ),
                3.,
                blend(t.bg, t.muted, 0.56),
            );
        }
        if !v.at_end {
            let b = rect(d.l.input.cx() - 12., r.bottom() - 36., 24., 24.);
            c.shadow(b, 12., t.dark, true);
            c.fill(b, 12., t.pop);
            c.edge(b, 12., t.edge, 0.7);
            icon(c, Icon::Down, b.mid(), 14., t.secondary);
            d.f.add(b, Target::ReturnBottom, "回到底部")
        }
    }
    fn selectable(&self, d: &mut Draw<'_>, body: &Paragraph, x: f32, y: f32, idx: usize) {
        let n = d.f.runs.len();
        let zone = rect(x, y, body.width + 1., body.height);
        d.f.add(zone, Target::SelectText(n), "");
        if let Some(choice) = &d.s.selection
            && let Some((start, length)) =
                choice.range(n, body.source.encode_utf16().count() as u32)
        {
            for r in body.boxes(start, length) {
                d.c.fill(
                    r.shift(x, y),
                    1.,
                    blend(d.t.bg, d.t.accent, if d.t.dark { 0.37 } else { 0.20 }),
                );
            }
        }
        d.f.runs.push(super::state::Run {
            para: body.clone(),
            origin: (x, y),
            message: idx,
        });
    }
    fn draw_one(&mut self, d: &mut Draw<'_>, row: &Visible, view: Rect) {
        let c = d.c;
        let s = d.s;
        let t = d.t;
        let m = &s.data.messages[row.index];
        let l = d.l;
        let x = l.input.x;
        let w = l.input.w;
        let open = s.expanded.contains(&row.id);
        let is_user = user(m);
        for part in &row.plan.parts {
            let y = row.y + part.top;
            if y + part.height < view.y || y > view.bottom() {
                continue;
            }
            let r = rect(x, y, w, part.height);
            match &part.kind {
                Piece::Text(text) => {
                    let x = x + if text.quote { 17. } else { 0. };
                    if text.quote {
                        c.fill(rect(x - 16., y, 2.4, r.h), 1.2, t.faint)
                    }
                    for mark in &text.inline_code {
                        let box_r = mark.shift(x, y);
                        c.fill(
                            rect(
                                box_r.x - 1.4,
                                box_r.y + 2.4,
                                box_r.w + 2.8,
                                (box_r.h - 4.8).max(2.),
                            ),
                            4.,
                            t.field,
                        )
                    }
                    self.selectable(d, &text.paragraph, x, y, row.index);
                    c.paragraph(
                        &text.paragraph,
                        x,
                        y,
                        if text.quote { t.secondary } else { t.primary },
                    );
                    for (pos, link) in &text.links {
                        let area = pos.shift(x, y);
                        c.fill(rect(area.x, area.bottom() - 2.1, area.w, 0.9), 0., t.strong);
                        d.f.add(area, Target::Web(link.clone()), link)
                    }
                }
                Piece::Separator => c.fill(r, 0., t.edge),
                Piece::Cells(cols, head) => {
                    let mut at = x;
                    if *head {
                        c.fill(r, 3., t.field)
                    }
                    for (cell, width) in cols {
                        self.selectable(d, cell, at + 7.5, y + 5., row.index);
                        c.paragraph(cell, at + 7.5, y + 5., t.primary);
                        at += width;
                    }
                    c.fill(rect(x, r.bottom() - 0.5, w, 0.7), 0., t.edge);
                }
                Piece::Code {
                    language,
                    paragraph,
                    source,
                } => {
                    let fill = if t.dark { 0x252525 } else { 0xf3f3f3 };
                    c.fill(r, 19., fill);
                    c.edge(r, 19., t.edge, 0.5);
                    let header_y = r.y.max(view.y).min(r.bottom() - 48.);
                    let body_start = (header_y + 46.).max(r.y + 46.);
                    if body_start < r.bottom() - 8. {
                        c.clip(rect(
                            x + 6.,
                            body_start,
                            r.w - 12.,
                            r.bottom() - body_start - 8.,
                        ));
                        self.selectable(d, paragraph, x + 21., y + 47., row.index);
                        if let Some(last) = d.f.nodes.last_mut()
                            && last.r.y < body_start
                        {
                            let end = last.r.bottom();
                            last.r.y = body_start;
                            last.r.h = (end - body_start).max(0.);
                        }
                        c.paragraph(paragraph, x + 21., y + 47., t.primary);
                        c.pop()
                    }
                    if header_y == view.y {
                        for n in 0..22 {
                            let fade = 1. - n as f32 / 22.;
                            c.alpha(
                                rect(x, header_y + n as f32 * 1.4, w, 1.45),
                                0.,
                                t.bg,
                                fade * fade,
                            );
                        }
                    }
                    let cy = header_y + 23.5;
                    if cy >= view.y {
                        icon(c, Icon::Code, (x + 30.5, cy), 16., t.secondary);
                        c.label(
                            &c.truncate(language, w - 106., 13., 600),
                            x + 48.,
                            cy,
                            13.,
                            t.primary,
                            600,
                        );
                        let copy = rect(r.right() - 37., cy - 12., 24., 24.);
                        let target = if let Some((a, b)) = row.plan.whole_code {
                            Target::Copy(row.index, a, b)
                        } else {
                            Target::CopyBlock(source.clone())
                        };
                        if s.hover.as_ref() == Some(&target) && copy.contains(s.cursor) {
                            c.fill(copy, 7., t.active)
                        }
                        icon(c, Icon::Copy, copy.mid(), 16., t.secondary);
                        d.f.add(copy, target, "复制代码");
                        if let Some((page, total)) = row.plan.pager
                            && w > 325.
                        {
                            let center = r.cx();
                            c.center(
                                &format!("{} / {total}", page + 1),
                                center,
                                cy,
                                12.5,
                                t.muted,
                                400,
                            );
                            if page > 0 {
                                let button = rect(center - 66., cy - 13., 26., 26.);
                                icon(c, Icon::Left, button.mid(), 15., t.secondary);
                                d.f.add(
                                    button,
                                    Target::TextLimit(row.id.clone(), page - 1),
                                    "上一段",
                                );
                            }
                            if page + 1 < total {
                                let button = rect(center + 40., cy - 13., 26., 26.);
                                icon(c, Icon::Right, button.mid(), 15., t.secondary);
                                d.f.add(
                                    button,
                                    Target::TextLimit(row.id.clone(), page + 1),
                                    "下一段",
                                );
                            }
                        }
                        if r.contains(s.cursor) {
                            let detail = copy.shift(-36., 0.);
                            icon(c, Icon::Expand, detail.mid(), 15., t.secondary);
                            d.f.add(
                                detail,
                                Target::Copy(row.index, 0, m.text.len()),
                                "复制整条消息",
                            )
                        }
                    }
                }
                Piece::Bubble(text) => {
                    let width = (text.width + 30.).min(w);
                    let b = rect(r.right() - width, y, width, r.h);
                    c.fill(b, 17., if t.dark { 0x303030 } else { 0xf1f1f1 });
                    self.selectable(d, text, b.x + 15., y + 8.5, row.index);
                    c.paragraph(text, b.x + 15., y + 8.5, t.primary);
                }
                Piece::Tool => {
                    let fold = if m.title.is_empty() {
                        if m.pending {
                            "正在处理…"
                        } else {
                            "工具记录"
                        }
                    } else {
                        &m.title
                    };
                    let label = c.truncate(fold, w - 50., 13., 500);
                    let tw = c.measure(&label, 13., 500);
                    let trigger = rect(x - 4., y, (tw + 51.).min(w), r.h);
                    let more = !m.text.is_empty() || m.expandable || !m.images.is_empty();
                    if more && trigger.contains(s.cursor) {
                        c.fill(trigger, 7., t.field)
                    }
                    let ic = match m.kind.as_str() {
                        "fileChange" => Icon::File,
                        "webSearch" => Icon::Globe,
                        "imageGeneration" | "imageView" => Icon::Image,
                        "commandExecution" => Icon::Terminal,
                        "collabAgentToolCall" => Icon::Grid,
                        _ => Icon::Tools,
                    };
                    icon(
                        c,
                        ic,
                        (x + 8., r.cy()),
                        15.,
                        if m.pending { t.accent } else { t.muted },
                    );
                    c.label(&label, x + 22., r.cy(), 13., t.muted, 500);
                    if more {
                        icon(
                            c,
                            if open { Icon::Down } else { Icon::Right },
                            (x + tw + 34., r.cy()),
                            12.,
                            t.muted,
                        );
                        d.f.add(
                            trigger,
                            Target::Tool(row.id.clone()),
                            if open {
                                "折叠工具结果"
                            } else {
                                "展开工具结果"
                            },
                        )
                    }
                }
                Piece::Images(cols, preview) => {
                    let width = (r.w / (*cols as f32)).min(181.);
                    let shift = if is_user {
                        (r.w - width * m.images.len().min(*cols) as f32).max(0.)
                    } else {
                        0.
                    };
                    for (j, path) in m.images.iter().take(24).enumerate() {
                        let height = if *preview { 112. } else { 34. };
                        let tile = rect(
                            x + shift + (j % cols) as f32 * width,
                            y + (j / cols) as f32 * height,
                            width - 7.,
                            height - 7.,
                        );
                        if tile.bottom() < view.y || tile.y > view.bottom() {
                            continue;
                        }
                        c.fill(tile, 10., t.field);
                        let mut shown = false;
                        if *preview && let Some(img) = self.pictures.get(path, c, s.data.light) {
                            c.bitmap(img, tile.inset(3.));
                            shown = true;
                        }
                        if !shown {
                            icon(c, Icon::Image, (tile.x + 14., tile.cy()), 15., t.muted);
                            let label = path.file_name().and_then(|p| p.to_str()).unwrap_or("图片");
                            c.label(
                                &c.truncate(label, tile.w - 36., 12., 400),
                                tile.x + 25.,
                                tile.cy(),
                                12.,
                                t.muted,
                                400,
                            );
                        }
                        let action = if *preview {
                            Target::Image(row.index, j)
                        } else {
                            Target::Tool(row.id.clone())
                        };
                        d.f.add(
                            tile,
                            action,
                            if *preview {
                                "打开图片"
                            } else {
                                "加载本条消息的缩略图"
                            },
                        );
                    }
                }
                Piece::Page(num, total) => {
                    let before = rect(x, y, 77., r.h);
                    let after = rect(x + 175., y, 77., r.h);
                    if *num > 0 {
                        c.fill(before, 11., t.field);
                        c.center("上一段", before.cx(), before.cy(), 13., t.primary, 400);
                        d.f.add(before, Target::TextLimit(row.id.clone(), num - 1), "")
                    }
                    c.center(
                        &format!("{} / {}", num + 1, total),
                        x + 126.,
                        r.cy(),
                        12.5,
                        t.muted,
                        400,
                    );
                    if num + 1 < *total {
                        c.fill(after, 11., t.field);
                        c.center("下一段", after.cx(), after.cy(), 13., t.primary, 400);
                        d.f.add(after, Target::TextLimit(row.id.clone(), num + 1), "")
                    }
                }
                Piece::Load => {
                    let a = rect(x, y, 120., r.h);
                    c.fill(a, 12., t.field);
                    c.center("读取完整结果", a.cx(), a.cy(), 13., t.primary, 400);
                    d.f.add(a, Target::Expand(row.id.clone()), "按需获取原文");
                }
                Piece::Actions => {
                    let yy = r.cy();
                    let start = if is_user { r.right() - 10. } else { x + 9. };
                    let copy = rect(start - 11., yy - 11., 22., 22.);
                    if copy.contains(s.cursor) {
                        c.fill(copy, 6., t.active)
                    }
                    icon(c, Icon::Copy, copy.mid(), 15.5, t.muted);
                    d.f.add(
                        copy,
                        Target::Copy(row.index, 0, m.text.len()),
                        "复制完整消息",
                    );
                    if !is_user {
                        let more = copy.shift(27., 0.);
                        icon(c, Icon::More, more.mid(), 15., t.muted);
                        d.f.add(
                            more,
                            Target::ThreadMenu(s.data.active_id.clone()),
                            "对话操作",
                        )
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pagination_does_not_drop_utf8() {
        let text = format!("{}👨‍💻{}你好", "声".repeat(8191), "文".repeat(19333));
        let (_, _, n) = section(&text, 0);
        let back = (0..n).map(|i| section(&text, i).0).collect::<String>();
        assert_eq!(back, text);
        assert!(section(&text, n + 1).0.len() <= PAGE_BYTES + 1027);
    }
    #[test]
    fn large_code_preserves_whole_source() {
        let code = (0..3200)
            .map(|i| format!("let value_{i} = {i}; // 测试\n"))
            .collect::<String>();
        let s = format!("~~~rust\n{code}~~~\n正文");
        let (lang, start, finish, tail) = continuous_code(&s).unwrap();
        assert_eq!(lang, "rust");
        assert_eq!(&s[start..finish], code);
        assert_eq!(&s[tail..], "正文");
        let (_, _, n) = section(&s, 0);
        assert!(n > 2);
        assert_eq!((0..n).map(|i| section(&s, i).0).collect::<String>(), s);
        assert!((0..n - 1).all(|i| section(&s, i).0.ends_with('\n')));
    }
    #[test]
    fn source_links_are_non_executable() {
        for s in [
            "javascript:alert(1)",
            "data:x",
            "file:///C:/temp/a",
            "https://a:b@invalid.test",
            "https://example.com\nx",
        ] {
            assert!(!safe_href(s))
        }
        assert!(safe_href("https://example.org/demo?q=中文"));
    }
    #[test]
    fn markdown_components() {
        let doc = Document::parse(
            "## 进度\n\n- **结果**\n\n~~~rust\nlet n=42;\n~~~\n\n|a|b|\n|-|-|\n|c|d|",
        );
        assert!(
            doc.0
                .iter()
                .any(|b| matches!(b,Block::Code(lang,src)if lang=="rust"&&src.contains("42")))
        );
        assert!(
            doc.0
                .iter()
                .any(|b| matches!(b,Block::Table(rows)if rows.len()==2))
        );
    }
}
