//! 本地 Markdown 排版。仅允许用户点击后打开 HTTPS 或 HTTP，图片和 HTML 均不会自动联网。
use crate::icons::{Icon, icon};
use eframe::egui::{self, Color32, FontId, RichText, Stroke, TextFormat, Ui, vec2};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use url::Url;

#[derive(Default)]
pub struct Document(Vec<Block>);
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

fn safe_href(s: &str) -> bool {
    Url::parse(s).ok().is_some_and(|v| {
        matches!(v.scheme(), "https" | "http")
            && v.has_host()
            && v.username().is_empty()
            && v.password().is_none()
    })
}

impl Document {
    pub fn parse(s: &str) -> Self {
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
    pub fn show(&self, ui: &mut Ui) {
        for (n, block) in self.0.iter().enumerate() {
            match block {
                Block::Line => {
                    ui.separator();
                }
                Block::Text(spans) => {
                    let mut job = egui::text::LayoutJob::default();
                    let mut links: Vec<(String, &str)> = vec![];
                    for span in spans {
                        let f = span.format;
                        let color = if f.link {
                            ui.visuals().hyperlink_color
                        } else if f.quote {
                            ui.visuals().weak_text_color()
                        } else {
                            ui.visuals().text_color()
                        };
                        let size = match f.head {
                            1 => 23.,
                            2 => 20.,
                            3 => 17.,
                            0 if f.mono => 13.,
                            _ => 15.,
                        };
                        let font_id = if f.mono {
                            FontId::monospace(size)
                        } else if f.strong || f.head > 0 {
                            FontId::new(size, egui::FontFamily::Name("studio-bold".into()))
                        } else {
                            FontId::proportional(size)
                        };
                        let background = if f.mono {
                            ui.visuals().code_bg_color
                        } else {
                            Color32::TRANSPARENT
                        };
                        let strikethrough = if f.strike {
                            Stroke::new(1_f32, color)
                        } else {
                            Stroke::NONE
                        };
                        job.append(
                            &span.body,
                            0.,
                            TextFormat {
                                font_id,
                                color,
                                background,
                                italics: f.italic,
                                strikethrough,
                                line_height: Some(size * 1.58),
                                ..Default::default()
                            },
                        );
                        if let Some(url) = &span.link {
                            if let Some((label, prev)) = links.last_mut()
                                && *prev == url
                            {
                                label.push_str(&span.body);
                            } else {
                                links.push((span.body.clone(), url));
                            }
                        }
                    }
                    ui.add(egui::Label::new(job).selectable(true).wrap());
                    if !links.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for (label, url) in links {
                                ui.hyperlink_to(format!("↗ {}", crate::app::text(&label, 45)), url);
                            }
                        });
                    }
                    ui.add_space(5.);
                }
                Block::Code(lang, body) => {
                    let bg = ui.visuals().faint_bg_color;
                    egui::Frame::new()
                        .inner_margin(12.)
                        .fill(bg)
                        .corner_radius(10.)
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(if lang.is_empty() { "代码" } else { lang })
                                        .size(12.)
                                        .weak(),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if icon(ui, Icon::Copy, 26., "复制代码").clicked() {
                                            ui.ctx().copy_text(body.clone());
                                        }
                                    },
                                );
                            });
                            egui::ScrollArea::horizontal()
                                .id_salt(("code", n))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(body.trim_end_matches('\n'))
                                                .monospace()
                                                .size(13.),
                                        )
                                        .extend()
                                        .selectable(true),
                                    );
                                });
                        });
                    ui.add_space(8.);
                }
                Block::Table(rows) => {
                    let max = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
                    let size = (ui.available_width() / max as f32 - 18.).clamp(108., 320.);
                    egui::ScrollArea::horizontal()
                        .id_salt(("table", n))
                        .show(ui, |ui| {
                            egui::Grid::new(("tbl", n))
                                .striped(true)
                                .spacing(vec2(12., 7.))
                                .max_col_width(size)
                                .show(ui, |ui| {
                                    for (i, row) in rows.iter().enumerate() {
                                        for label in row {
                                            let rich = RichText::new(label).size(14.);
                                            ui.add(
                                                egui::Label::new(if i == 0 {
                                                    rich.strong()
                                                } else {
                                                    rich
                                                })
                                                .wrap(),
                                            );
                                        }
                                        ui.end_row();
                                    }
                                });
                        });
                    ui.add_space(6.);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_automatic_external_content() {
        assert!(safe_href("https://example.invalid/a"));
        for v in [
            "javascript:alert(1)",
            "file:///C:/test.md",
            "https://name:pw@example.invalid/a",
            "data:text/example,hello",
        ] {
            assert!(!safe_href(v));
        }
        let doc = Document::parse(
            "## 例子\n\n**状态**\n\n~~~rust\nlet x=1;\n~~~\n\n|型号|状态|\n|---|---|\n|测试|好|",
        );
        assert!(
            doc.0
                .iter()
                .any(|x| matches!(x,Block::Code(_,data)if data.contains("let x")))
        );
        assert!(
            doc.0
                .iter()
                .any(|x| matches!(x,Block::Table(rows)if rows.len()==2))
        );
    }
}
