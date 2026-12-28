//! 只对有限列维护原始词形的频次。相等不是浮点近似；1、1.0、1.00 和 1e0 分开。
//! 频率仅用来挑选摘录，不能把少见值直接断言为错误。
use super::Piece;
use std::collections::HashMap;

const COLUMNS: usize = 16;
const KEYS: usize = 12;
const SHAPES: usize = 96;

#[derive(Default, Copy, Clone)]
struct Choice {
    token: u64,
    count: usize,
    sample: Piece,
}
#[derive(Default, Copy, Clone)]
struct Column {
    values: [Choice; 4],
    full: bool,
}
impl Column {
    fn observe(&mut self, key: u64, piece: Piece) {
        if self.full {
            return;
        }
        for v in &mut self.values {
            if v.count == 0 {
                *v = Choice {
                    token: key,
                    count: 1,
                    sample: piece,
                };
                return;
            }
            if v.token == key {
                v.count += 1;
                return;
            }
        }
        self.full = true;
    }
    fn rare(&self, select: &mut impl FnMut(Piece, u16)) {
        if self.full {
            return;
        }
        let common = self.values.iter().map(|v| v.count).max().unwrap_or(0);
        if common < 4 {
            return;
        }
        for v in self
            .values
            .iter()
            .filter(|v| v.count > 0 && v.count * 6 <= common)
        {
            select(v.sample, if v.count == 1 { 970 } else { 895 });
        }
    }
}

#[derive(Default)]
pub(super) struct Measure {
    cols: [Column; COLUMNS],
    shapes: HashMap<u64, Choice>,
    overflow: bool,
}

fn feed(hash: u64, b: u8) -> u64 {
    (hash ^ u64::from(b)).wrapping_mul(1099511628211)
}
fn code(bytes: &[u8]) -> u64 {
    bytes.iter().fold(1469598103934665603, |h, &v| feed(h, v))
}

fn number(bytes: &[u8], mut i: usize) -> (usize, u16) {
    let start = i;
    let negative = bytes[i] == b'-';
    if matches!(bytes[i], b'-' | b'+') {
        i += 1
    }
    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1
    }
    let integer = i - start;
    let mut score = if negative { 785 } else { 0 };
    if integer >= 15 {
        score = 830
    }
    if bytes.get(i) == Some(&b'.') && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
        i += 1;
        let begin = i;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1
        }
        if i - begin >= 4 || bytes[i - 1] == b'0' {
            score = score.max(790)
        }
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let mut power = i + 1;
        if matches!(bytes.get(power), Some(b'-' | b'+')) {
            power += 1
        }
        if bytes.get(power).is_some_and(u8::is_ascii_digit) {
            i = power + 1;
            while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1
            }
            score = 855
        }
    }
    if i - start == 3 && matches!(bytes[start], b'4' | b'5') {
        score = score.max(500)
    }
    (i, score)
}

impl Measure {
    pub(super) fn score(&mut self, piece: Piece, s: &str) -> u16 {
        let bytes = s.as_bytes();
        let (mut i, mut n, mut rank, mut shape) = (0, 0, 0u16, 1469598103934665603u64);
        let mut keys = [&b""[..]; KEYS];
        let mut fields = 0;
        while i < bytes.len() {
            let c = bytes[i];
            if c == b'"' {
                let begin = i;
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    if bytes[i - 1] == b'"' {
                        break;
                    }
                }
                if i > bytes.len() {
                    break;
                }
                let mut colon = i;
                while bytes.get(colon).is_some_and(u8::is_ascii_whitespace) {
                    colon += 1
                }
                if bytes.get(colon) == Some(&b':') {
                    let key = &bytes[begin..i];
                    if keys[..fields].contains(&key) {
                        rank = rank.max(935)
                    } else if fields < KEYS {
                        keys[fields] = key;
                        fields += 1
                    }
                    shape ^= code(key);
                    if matches!(
                        key,
                        b"\"unit\""
                            | b"\"units\""
                            | b"\"coordinates\""
                            | b"\"bounds\""
                            | b"\"version\""
                            | b"\"width\""
                            | b"\"height\""
                    ) {
                        rank = rank.max(745)
                    }
                } else if i - begin <= 23 {
                    shape ^= code(&bytes[begin..i])
                }
                shape = feed(shape, b'"');
                continue;
            }
            let signed =
                matches!(c, b'-' | b'+') && bytes.get(i + 1).is_some_and(u8::is_ascii_digit);
            if (c.is_ascii_digit() || signed)
                && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_'))
            {
                let (end, weight) = number(bytes, i);
                // 单行日志末尾的散列、十六进制编号不属于测量列。
                if bytes.get(end).is_some_and(u8::is_ascii_hexdigit) {
                    let mut stop = end;
                    while bytes.get(stop).is_some_and(u8::is_ascii_hexdigit) {
                        stop += 1
                    }
                    if stop - i >= 12 {
                        i = stop;
                        shape = feed(shape, b'#');
                        continue;
                    }
                }
                rank = rank.max(weight);
                if n < COLUMNS {
                    self.cols[n].observe(code(&bytes[i..end]), piece)
                }
                n += 1;
                shape = feed(shape, b'0');
                i = end;
                continue;
            }
            if c.is_ascii_alphabetic() || c == b'_' {
                let start = i;
                while bytes
                    .get(i)
                    .is_some_and(|v| v.is_ascii_alphanumeric() || *v == b'_')
                {
                    i += 1
                }
                let word = &bytes[start..i];
                if word.len() < 18 {
                    let stem = word
                        .iter()
                        .position(u8::is_ascii_digit)
                        .unwrap_or(word.len());
                    shape ^= code(&word[..stem]);
                    if matches!(
                        word,
                        b"THROTTLED" | b"DENIED" | b"FAIL" | b"NaN" | b"Infinity" | b"DEGRADED"
                    ) {
                        rank = rank.max(915)
                    }
                }
                shape = feed(shape, b'A');
                continue;
            }
            if !c.is_ascii_whitespace() {
                shape = feed(shape, c)
            }
            i += 1;
        }
        // 数值表中的唯一异构行可能整条都没有数字（例如空字段、布尔值或 null）。
        // 纯文本标识不是表格，仅在有明确字段或列分隔时比较无数字行。
        let tabular = n > 0 || s.starts_with(['{', '[']) || s.contains(['=', ',', '\t']);
        if tabular && !self.overflow {
            if self.shapes.len() < SHAPES {
                let item = self.shapes.entry(shape).or_insert(Choice {
                    sample: piece,
                    ..Default::default()
                });
                item.count += 1;
            } else {
                self.overflow = true
            }
        }
        rank
    }

    pub(super) fn rare(&self, mut select: impl FnMut(Piece, u16)) {
        for col in &self.cols {
            col.rare(&mut select)
        }
        if self.overflow {
            return;
        }
        let largest = self.shapes.values().map(|c| c.count).max().unwrap_or(0);
        if largest >= 6 {
            for choice in self.shapes.values().filter(|c| c.count * 8 <= largest) {
                select(choice.sample, if choice.count == 1 { 960 } else { 890 });
            }
        }
    }
}
