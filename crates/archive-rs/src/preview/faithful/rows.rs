//! 只记录原件的连续字节区间，不把 JSON 交给数字解析器、键值字典或格式化器。
//! 引号和转义决定字段边界；不把数字、转义和单位拆碎后再拼接为样本。
use super::{MAX_PIECE, Piece};

#[derive(Default, Clone, Copy)]
struct Frame {
    begin: usize,
    item: usize,
    object: bool,
    streaming: bool,
}

fn piece(text: &str, from: usize, to: usize, max: usize) -> Option<Piece> {
    if from >= to || to - from > max {
        return None;
    }
    let token = &text[from..to];
    let left = token.trim_start();
    let value = left.trim_end();
    if value.is_empty() {
        return None;
    }
    let begin = from + token.len() - left.len();
    Some(Piece::new(begin, begin + value.len()))
}

// 整行能放下就只展示整行。超长对象或数组按完整的直接子项流式挑选，缓冲只保留
// 当前层开头不超过一条记录的字节区间；不会把坐标对拆成两个失去上下文的数字。
fn json(text: &str, start: usize, max: usize, emit: &mut impl FnMut(Piece)) -> bool {
    let mut stack = [Frame::default(); 64];
    let mut pending: [Vec<Piece>; 64] = std::array::from_fn(|_| Vec::new());
    let mut depth = 0;
    let mut quoted = false;
    let mut escape = false;
    let mut got = false;
    for (offset, &b) in text.as_bytes()[start..].iter().enumerate() {
        let pos = start + offset;
        if quoted {
            if escape {
                escape = false
            } else if b == b'\\' {
                escape = true
            } else if b == b'"' {
                quoted = false
            }
            continue;
        }
        match b {
            b'"' if depth > 0 => quoted = true,
            b'{' | b'[' => {
                if depth == stack.len() {
                    return false;
                }
                stack[depth] = Frame {
                    begin: pos,
                    item: pos + 1,
                    object: b == b'{',
                    streaming: false,
                };
                pending[depth].clear();
                depth += 1
            }
            b',' | b'}' | b']' => {
                if depth == 0 {
                    return false;
                }
                let frame = &mut stack[depth - 1];
                let batch = &mut pending[depth - 1];
                let closing = b != b',';
                if closing && ((b == b'}') != frame.object) {
                    return false;
                }
                if !frame.streaming && pos + 1 - frame.begin > max {
                    frame.streaming = true;
                    for part in batch.drain(..) {
                        emit(part)
                    }
                }
                if let Some(part) = piece(text, frame.item, pos, max) {
                    if frame.streaming {
                        emit(part)
                    } else {
                        batch.push(part)
                    }
                }
                if closing {
                    depth -= 1;
                    if depth == 0 && !frame.streaming {
                        emit(Piece::new(frame.begin, pos + 1));
                    }
                    got = true;
                } else {
                    frame.item = pos + 1
                }
            }
            _ if depth == 0 && !b.is_ascii_whitespace() => return false,
            _ => {}
        }
    }
    depth == 0 && !quoted && got
}

fn measurements(part: &str, pos: usize, max: usize, emit: &mut impl FnMut(Piece)) {
    let mut first = 0;
    let mut last = 0;
    for at in part
        .match_indices([' ', '\t'])
        .map(|(p, _)| p)
        .chain(std::iter::once(part.len()))
    {
        if at - first > max {
            if let Some(p) = piece(part, first, last, max) {
                emit(Piece::new(pos + p.begin, pos + p.end))
            }
            first = last;
            if at - first > max {
                // 极长无空格串不提供半截数值。普通文字两端只显示局部，位置标注为原件坐标。
                if first == 0 || at == part.len() {
                    for p in super::edges(&part[first..at], 420.min(max / 2)) {
                        emit(Piece::new(pos + first + p.begin, pos + first + p.end));
                    }
                }
                first = at;
                last = at;
                continue;
            }
        }
        // 数值后有空格的单位与前值同组，若无法容纳，整组留给按需回读。
        if !part
            .as_bytes()
            .get(at.wrapping_sub(1))
            .is_some_and(u8::is_ascii_digit)
        {
            last = at;
        } else if at - first < max / 2 {
            last = at;
        }
    }
    if let Some(p) = piece(part, first, part.len(), max) {
        emit(Piece::new(pos + p.begin, pos + p.end))
    }
}

pub(super) fn plain(text: &str, max: usize, mut emit: impl FnMut(Piece)) {
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        let part = line.trim_end_matches(['\r', '\n']);
        if part.len() <= max {
            if !part.trim().is_empty() {
                emit(Piece::new(pos, pos + part.len()))
            }
        } else {
            measurements(part, pos, max, &mut emit)
        }
        pos += line.len();
    }
}

pub(super) fn structured(text: &str, max: usize, mut emit: impl FnMut(Piece)) -> bool {
    let sample = &text[..text.floor_char_boundary(text.len().min(1024))];
    let body = sample
        .find("Output:\n")
        .map(|i| i + 8)
        .or_else(|| sample.find("Output:\r\n").map(|i| i + 9))
        .filter(|_| {
            sample.starts_with("Script completed")
                || sample.starts_with("Wall time")
                || sample.starts_with("Chunk ID:")
        })
        .unwrap_or(0);
    let start = text.len() - text[body..].trim_start().len();
    if !text[start..].starts_with(['[', '{']) {
        return false;
    }
    if let Some(p) = piece(text, 0, body, MAX_PIECE) {
        emit(p)
    }
    json(text, start, max, &mut emit)
}
