//! 语义参考 DSH Live Compact 1.3.5 的长行首屏命中窗（MIT）。
//! 独立片段不替换顺序页。原件可以是几十 MiB 的单行，匹配时只小写转换有界块。
use crate::util::{head, tail, units};
use serde_json::{Value, json};

#[derive(Clone, Copy)]
pub(super) struct Location {
    pub start: usize,
    pub end: usize,
}

const CHUNK: usize = 32 * 1024;

// lower 的位置不一定是原文的 UTF-8 字节位置，例：İ 可以展开为 i 加组合点。
// 左侧取首个命中的原字符起点，右侧取最后一个命中字符的完整末尾。
fn edges(raw: &str, start: usize, end: usize) -> Location {
    if raw.is_ascii() {
        return Location { start, end };
    }
    let mut written = 0;
    let mut first = None;
    for (at, ch) in raw.char_indices() {
        written += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
        if first.is_none() && written > start {
            first = Some(at)
        }
        if written >= end {
            return Location {
                start: first.unwrap_or(at),
                end: at + ch.len_utf8(),
            };
        }
    }
    Location {
        start: first.unwrap_or(raw.len()),
        end: raw.len(),
    }
}

pub(super) fn locate(line: &str, term: &str) -> Option<Location> {
    locate_any(line, &[term])
}

pub(super) fn locate_any(line: &str, terms: &[impl AsRef<str>]) -> Option<Location> {
    let longest = terms.iter().map(|t| t.as_ref().len()).max()?;
    if longest == 0 {
        return None;
    }
    let mut base = 0;
    while base < line.len() {
        let stop = line.floor_char_boundary((base + CHUNK).min(line.len()));
        // 仅向后覆叠本次匹配需要的文字，最多一个原字符对应 4 字节。
        let end = line.floor_char_boundary((stop + 4 * longest + 4).min(line.len()));
        let original = &line[base..end];
        let folded = original.to_lowercase();
        let first = terms
            .iter()
            .filter_map(|t| {
                let term = t.as_ref();
                Some((folded.find(term)?, term.len()))
            })
            .min_by_key(|v| v.0);
        if let Some((pos, len)) = first {
            let loc = edges(original, pos, pos + len);
            return Some(Location {
                start: base + loc.start,
                end: base + loc.end,
            });
        }
        base = stop;
    }
    None
}

pub(super) fn window(
    line: &str,
    row: usize,
    term: &str,
    at: Location,
    cap: usize,
) -> (Value, usize) {
    let prefix = &line[..at.start];
    let mut left = tail(prefix, 128);
    let mut right = head(&line[at.end..], 192);
    let rest = &line[at.start..];
    let more = rest
        .chars()
        .next()
        .is_some_and(|ch| locate(&rest[ch.len_utf8()..], term).is_some());
    let match_column = units(prefix) + 1;
    loop {
        let begin = at.start - left.len();
        let stop = at.end + right.len();
        let snippet = &line[begin..stop];
        let column = match_column - units(left);
        let hit = json!({"line":row,"column":column,"matchColumn":match_column,"text":snippet,"more":more});
        // 除原文外也为新字段留足长度；序列化转义较多时按更长的一侧扣减。
        let cost = units(&hit.to_string()) + 8;
        if cost <= cap || left.is_empty() && right.is_empty() {
            return (hit, cost);
        }
        left = tail(left, units(left) / 2);
        right = head(right, units(right) / 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_positions_follow_source() {
        for n in [0, CHUNK - 2, CHUNK, 2 * CHUNK - 1] {
            let start = "a".repeat(n);
            let prefix = format!("{start}İ🧪测速");
            let line = format!("{prefix}KEY🐟10.0020 kg");
            let hit = locate(&line, "key🐟").unwrap();
            assert_eq!(&line[hit.start..hit.end], "KEY🐟");
            let (data, _) = window(&line, 1, "key🐟", hit, 12000);
            assert_eq!(data["matchColumn"], units(&prefix) + 1);
            assert!(!data["more"].as_bool().unwrap());
        }
        let row = format!("{}跨边界 KEY 第二处 KEY", "a".repeat(CHUNK - 1));
        let hit = locate(&row, "跨边界 key").unwrap();
        assert_eq!(&row[hit.start..hit.end], "跨边界 KEY");
        assert!(window(&row, 1, "key", locate(&row, "key").unwrap(), 12000).0["more"] == true);
    }
}
