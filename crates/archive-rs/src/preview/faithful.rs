//! B16：先在原件上挑选完整字段和异常行，再从原件逐字摘录。
//! 不推测缺失的值，不重新格式化 JSON，不改变归档证据，也不向模型声称样本是全部。
mod rows;
mod score;
#[cfg(test)]
mod tests;
use super::{ERROR, WARNING};
use crate::model::{Candidate, Doc};
use crate::util::{hash, head, tail, tokens, units};
use std::collections::VecDeque;

const MAX_PIECE: usize = 1800;
const CHOICES: usize = 24;

#[derive(Clone, Copy, Default)]
struct Piece {
    begin: usize,
    end: usize,
}
impl Piece {
    fn new(begin: usize, end: usize) -> Self {
        Self { begin, end }
    }
    fn overlaps(self, other: Self) -> bool {
        self.begin < other.end && other.begin < self.end
    }
}

#[derive(Default)]
struct Picks {
    best: Vec<(u16, Piece)>,
    first: Vec<Piece>,
    recent: VecDeque<Piece>,
    meter: score::Measure,
    errors: usize,
}
impl Picks {
    fn offer(&mut self, p: Piece, score: u16) {
        if score == 0 {
            return;
        }
        if self.best.len() >= CHOICES {
            let (s, end) = self.best.last().unwrap();
            if score < *s || score == *s && p.begin >= end.begin {
                return;
            }
        }
        // 同一条原件可能同时是多个稀有数值所在的行，只占一个候选槽。
        if let Some(i) = self
            .best
            .iter()
            .position(|(_, v)| v.begin == p.begin && v.end == p.end)
        {
            if self.best[i].0 >= score {
                return;
            }
            self.best.remove(i);
        }
        let i = self
            .best
            .partition_point(|(s, prev)| *s > score || *s == score && prev.begin < p.begin);
        self.best.insert(i, (score, p));
        self.best.truncate(CHOICES)
    }
    fn visit(&mut self, src: &str, p: Piece, diagnose: bool) {
        if self.first.len() < 12 && p.begin < MAX_PIECE * 2 {
            self.first.push(p)
        }
        if src.len() - p.end < MAX_PIECE * 2 {
            if self.recent.len() == 12 {
                self.recent.pop_front();
            }
            self.recent.push_back(p);
        }
        let s = &src[p.begin..p.end];
        let score = self.meter.score(p, s);
        if diagnose && (crate::diagnostics::diagnostic(&ERROR, s) || WARNING.is_match(s)) {
            self.errors += 1;
            self.offer(
                p,
                if self.errors <= 3 {
                    990
                } else {
                    score.max(840)
                },
            );
        } else {
            self.offer(p, score);
        }
    }

    fn finish(mut self) -> Vec<Piece> {
        let meter = std::mem::take(&mut self.meter);
        meter.rare(|p, s| self.offer(p, s));
        let mut priority = Vec::with_capacity(self.best.len() + 24);
        if let Some(first) = self.first.first() {
            priority.push(*first)
        }
        for (score, p) in &self.best {
            if *score >= 850 {
                priority.push(*p)
            }
        }
        if let Some(last) = self.recent.back() {
            priority.push(*last)
        }
        priority.extend(
            self.best
                .into_iter()
                .filter(|(s, _)| *s < 850)
                .map(|(_, p)| p),
        );
        for (a, b) in self.first.into_iter().zip(self.recent.into_iter().rev()) {
            priority.extend([a, b]);
        }
        priority
    }
}

// 单一的无分隔长字符串可以展示两端，但必须避免切入数字、英文标识、转义和单位。
fn edges(src: &str, size: usize) -> Vec<Piece> {
    let mut first = head(src, size);
    let mut last = tail(src, size);
    let numeric = |c: char| {
        c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-' | '_' | '\\' | '%' | '°')
    };
    // 纯文字长串（没有数字或转义）只作局部摘录，不误作完整字段或测量值。
    let left = first.trim_end_matches(numeric);
    let right = last.trim_start_matches(numeric);
    if !left.is_empty() || first.bytes().any(|c| c.is_ascii_digit() || c == b'\\') {
        first = left
    }
    if !right.is_empty() || last.bytes().any(|c| c.is_ascii_digit() || c == b'\\') {
        last = right
    }
    [
        Piece::new(0, first.len()),
        Piece::new(src.len() - last.len(), src.len()),
    ]
    .into_iter()
    .filter(|v| v.end > v.begin)
    .collect()
}

fn excerpt(
    src: &str,
    limit: usize,
    version: &str,
    kind: &str,
    name: &str,
    diagnose: bool,
) -> Option<String> {
    let ingress = kind == "ingress";
    let title = if ingress {
        "工具预览"
    } else {
        "已完成步骤"
    };
    // 同时控制 UTF-16 显示长度与 UTF-8 发送开销，不因附加位置而放宽旧预览预算。
    let max_bytes = head(src, limit * 42 / 100).len() + tail(src, limit * 40 / 100).len() + 184;
    let mut picks = Picks::default();
    let diagnostic =
        diagnose && (crate::diagnostics::diagnostic(&ERROR, src) || WARNING.is_match(src));
    let size = MAX_PIECE
        .min(max_bytes.saturating_sub(315))
        .min(limit.saturating_sub(190))
        .max(32);
    let structured = rows::structured(src, size, |p| picks.visit(src, p, diagnostic));
    if !structured {
        picks = Picks::default();
        rows::plain(src, size, |p| picks.visit(src, p, diagnostic));
    }
    let header = format!(
        "[Live Compact · {title} · 原文摘录，非完整结果 · 原文版本 {version} · 行/UTF-16 列从 1 起]\n"
    );
    let footer =
        format!("[shadow:{name}] 用 live_compact_context 的 read 回读，target 为 {name}。");
    let note = if picks.errors > 0 {
        format!("诊断候选行 {} 处，仅供定位，请核对原文。\n", picks.errors)
    } else {
        String::new()
    };
    let mut bytes = header.len() + footer.len() + note.len();
    let mut count = units(&header) + units(&footer) + units(&note);
    let mut candidates = picks.finish();
    if candidates.is_empty() && !structured {
        candidates = edges(src, limit / 3);
    }
    let mut chosen = Vec::<Piece>::new();
    for p in candidates {
        if chosen.iter().any(|&prior| p.overlaps(prior)) {
            continue;
        }
        let value = &src[p.begin..p.end];
        let cost = value.len() + 25;
        let length = units(value) + 25;
        if count + length > limit || bytes + cost > max_bytes {
            continue;
        }
        count += length;
        bytes += cost;
        chosen.push(p);
    }
    if chosen.is_empty() {
        return None;
    }
    chosen.sort_unstable_by_key(|p| p.begin);
    let mut rendered = String::with_capacity(bytes);
    rendered.push_str(&header);
    rendered.push_str(&note);
    let (mut line, mut col, mut at) = (1usize, 1usize, 0);
    for part in chosen {
        let gap = &src[at..part.begin];
        if let Some((_, suffix)) = gap.rsplit_once('\n') {
            line += gap.as_bytes().iter().filter(|&&b| b == b'\n').count();
            col = units(suffix) + 1;
        } else {
            col += units(gap);
        }
        at = part.begin;
        rendered.push_str(&format!("[L{line}:C{col}] "));
        rendered.push_str(&src[part.begin..part.end]);
        rendered.push('\n');
    }
    rendered.push_str(&footer);
    if rendered.len() > max_bytes || units(&rendered) > limit {
        return None;
    }
    Some(rendered)
}

pub(super) fn render(
    doc: &Doc,
    kind: &'static str,
    diagnose: bool,
    limit: usize,
) -> Option<Candidate> {
    let raw = doc.raw();
    let digest;
    let identity = if raw == doc.text() {
        &doc.segment.digest
    } else {
        digest = hash(raw);
        &digest
    };
    let name = doc.reference(kind);
    let text = excerpt(raw, limit, &identity[..12], kind, &name, diagnose)?;
    if tokens(&text) * 100 > tokens(doc.text()) * 86 || text.len() >= doc.w.bytes {
        return None;
    }
    Some(Candidate::new(doc, kind, text))
}
