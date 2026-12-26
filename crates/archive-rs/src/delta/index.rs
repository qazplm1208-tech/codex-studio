//! 只为本批实际出现的行找旧位置。每份不可变原文最多缓存一次行尾和短指纹，
//! 不复制正文。在输出任何“相同”标记前仍逐字比较原文，短指纹不作为相等证明。
use super::{MAX_LINES, body, inline, lines};
use crate::model::{Candidate, Doc};
use crate::util::units;
use std::collections::HashMap;
use std::fmt::Write;
use std::hash::{BuildHasher, RandomState};
use std::sync::LazyLock;

const MIN_BLOCK: usize = 3;
const FILTER: usize = 8192;
static KEY: LazyLock<RandomState> = LazyLock::new(RandomState::new);

#[derive(Clone, Copy)]
struct Anchor {
    hash: u32,
    end: u32,
}

pub(crate) struct LineMap(Vec<Anchor>);

impl LineMap {
    fn build(text: &str) -> Option<Self> {
        let mut index = Vec::new();
        let mut end = 0;
        let mut any = false;
        for line in text.split_inclusive('\n') {
            if index.len() >= MAX_LINES {
                return None;
            }
            end += line.len();
            let hash = if (8..=4096).contains(&line.len()) && line.trim().len() >= 6 {
                any = true;
                (KEY.hash_one(line) as u32).max(1)
            } else {
                0
            };
            index.push(Anchor {
                hash,
                end: end as u32,
            });
        }
        // 全空行或高度碎片化的内容不值得保存行表。
        if !any || index.len() < MIN_BLOCK || index.len() * 8 > text.len() / 2 + 256 {
            return None;
        }
        index.shrink_to_fit();
        Some(Self(index))
    }

    pub(crate) fn bytes(&self) -> usize {
        self.0.capacity() * size_of::<Anchor>()
    }

    fn get(doc: &Doc) -> Option<&Self> {
        doc.segment
            .index
            .get_or_init(|| Self::build(doc.text()))
            .as_ref()
    }

    fn line<'a>(&self, doc: &'a Doc, n: usize) -> &'a str {
        let start = if n == 0 {
            0
        } else {
            self.0[n - 1].end as usize
        };
        &doc.text()[start..self.0[n].end as usize]
    }
}

struct Source<'a> {
    doc: &'a Doc,
    lines: &'a LineMap,
}

pub(super) struct Index<'a> {
    wanted: [u8; FILTER],
    hits: HashMap<u32, Vec<(usize, usize)>>,
    sources: Vec<Source<'a>>,
}

impl<'a> Index<'a> {
    pub(super) fn new(docs: &[&Doc]) -> Self {
        let mut map = Self {
            wanted: [0; FILTER],
            hits: HashMap::new(),
            sources: Vec::new(),
        };
        for doc in docs
            .iter()
            .filter(|d| d.captured && d.old.is_none())
            .take(24)
        {
            let Some(lines) = LineMap::get(doc) else {
                continue;
            };
            for point in &lines.0 {
                if point.hash == 0 {
                    continue;
                }
                if map.hits.len() >= 12000 {
                    return map;
                }
                map.wanted[point.hash as usize % FILTER] = 1;
                map.hits.entry(point.hash).or_default();
            }
        }
        map
    }

    pub(super) fn extend(&mut self, doc: &'a Doc) {
        if self.hits.is_empty() {
            return;
        }
        let Some(lines) = LineMap::get(doc) else {
            return;
        };
        let index = self.sources.len();
        let mut found = false;
        for (n, point) in lines
            .0
            .iter()
            .enumerate()
            .take(lines.0.len() + 1 - MIN_BLOCK)
        {
            if point.hash == 0 || self.wanted[point.hash as usize % FILTER] == 0 {
                continue;
            }
            let Some(set) = self.hits.get_mut(&point.hash) else {
                continue;
            };
            if set.len() >= 8 {
                set.remove(0);
            }
            set.push((index, n));
            found = true;
        }
        if found {
            self.sources.push(Source { doc, lines });
        }
    }

    pub(super) fn overlap(&self, doc: &Doc) -> Option<Candidate> {
        if self.sources.is_empty() {
            return None;
        }
        let lookup = LineMap::get(doc)?;
        let items = lines(doc.text())?;
        let keep = inline::pinned(&items);
        let (header, _) = body(doc.text());
        let mut text = format!(
            "{header}[已执行 · 重复行标注原调用及行号；本次全文 [shadow:{}]]\n",
            doc.reference("overlap")
        );
        let mut i = header.matches('\n').count();
        let (mut blocks, mut work, mut bytes) = (0, 0, 0usize);
        while i < items.len() {
            let mut best = 0;
            let mut source = None;
            if !keep[i]
                && blocks < 10
                && work < 48000
                && bytes < 16 * 1024 * 1024
                && let Some(hits) = self.hits.get(&lookup.0[i].hash)
            {
                for &(idx, at) in hits.iter().rev() {
                    let Source { doc: old, lines } = &self.sources[idx];
                    if old.w.name != doc.w.name || old.w.id == doc.w.id {
                        continue;
                    }
                    let mut n = 0;
                    while i + n < items.len()
                        && !keep[i + n]
                        && at + n < lines.0.len()
                        && work < 48000
                        && bytes < 16 * 1024 * 1024
                    {
                        work += 1;
                        let old_line = lines.line(old, at + n);
                        bytes += old_line.len().min(items[i + n].len());
                        if old_line != items[i + n] {
                            break;
                        }
                        n += 1;
                    }
                    if n > best {
                        best = n;
                        source = Some((*old, at));
                    }
                    if i + n == items.len() {
                        break;
                    }
                }
            }
            if best >= MIN_BLOCK
                && let Some((old, at)) = source
            {
                // 保留块的首尾行作为阅读锚点。诊断及其邻行已经在查找时分割成独立的保留区。
                let omit = &items[i + 1..i + best - 1];
                let size = omit.iter().map(|s| s.len()).sum::<usize>();
                if size >= 320 && omit.iter().map(|s| units(s)).sum::<usize>() >= 112 {
                    text.push_str(items[i]);
                    let _ = writeln!(
                        text,
                        "[L{}–L{} = {}:L{}–L{}]",
                        i + 2,
                        i + best - 1,
                        old.w.id,
                        at + 2,
                        at + best - 1
                    );
                    text.push_str(items[i + best - 1]);
                    blocks += 1;
                    i += best;
                    continue;
                }
            }
            text.push_str(items[i]);
            i += 1;
        }
        if blocks == 0 || text.len() * 100 > doc.w.bytes * 88 || text.len() + 288 > doc.w.bytes {
            return None;
        }
        Some(Candidate::new(doc, "overlap", text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_are_exact_and_bounded() {
        let text = "工作区 A\r\n工作区 A\n结束 👋".repeat(110);
        let table = LineMap::build(&text).unwrap();
        let mut offset = 0;
        for (row, point) in text.split_inclusive('\n').zip(table.0) {
            assert_eq!(row, &text[offset..point.end as usize]);
            offset = point.end as usize;
        }
        assert_eq!(offset, text.len());
        assert!(LineMap::build(&"这一行足够长了。\n".repeat(MAX_LINES + 1)).is_none());
        assert!(LineMap::build(&"\n".repeat(5000)).is_none());
    }
}

#[cfg(test)]
mod data_checks {
    use super::*;
    use crate::bank::{Bank, Packet};
    use crate::model::Wire;
    use regex::Regex;

    fn make(text: String, seq: usize) -> Doc {
        let r = Wire {
            id: format!("p{seq}"),
            name: "read_file".into(),
            text: Some(text),
            read: true,
            ..Wire::default()
        };
        let Packet::Ready(mut list, ..) = Bank::default()
            .hydrate("test", 0, 1, vec![r], true)
            .unwrap()
        else {
            unreachable!()
        };
        let item = list.pop().unwrap();
        let key = Doc::new_key("test", &item.row.id, &item.segment.digest);
        Doc {
            w: item.row,
            segment: item.segment,
            seq,
            key,
            hidden: None,
            old: None,
            current: None,
            captured: seq > 0,
            fresh: seq > 0,
            protected: false,
            count: 5000,
            keep: None,
            rate: 1.,
        }
    }

    #[test]
    fn edits_cross_boundaries_and_expand_verbatim() {
        let mark = Regex::new(r"^\[L(\d+)–L(\d+) = p0:L(\d+)–L(\d+)\]").unwrap();
        let mut total = 0;
        for seed in 0..120 {
            let all: Vec<String> = (0..164)
                .map(|i| {
                    let eol = if i % 2 == 0 { "\n" } else { "\r\n" };
                    if i == 79 {
                        format!("错误 E0456：测试用例 {seed}。{eol}")
                    } else {
                        format!(
                            "行 {i} · 测试多字节 📘 和任意行末 {seed} : {}{eol}",
                            (i + 17) * 31
                        )
                    }
                })
                .collect();
            let mut revised = all.clone();
            revised[2 + seed] = "有改动，不能当成重复行。\n".into();
            revised.drain(12..12 + seed % 9);
            revised.insert(56, format!("保留插入位置 {seed}\r\n"));
            revised[128].push_str("还要保留这一行\n");
            let raw = revised.concat();
            let a = make(all.concat(), 0);
            let b = make(raw.clone(), 1);
            let mut index = Index::new(&[&a, &b]);
            index.extend(&a);
            let preview = index.overlap(&b).unwrap().text;
            // 部分组合会先替换再删除同一行。既不可丢掉现有变更，也不可复活已删文字。
            for marker in [
                "有改动，不能当成重复行。",
                "还要保留这一行",
                "保留插入位置",
                "错误 E0456：测试用例",
            ] {
                assert_eq!(
                    preview.contains(marker),
                    raw.contains(marker),
                    "组合 {seed}"
                );
            }
            let mut expanded = Vec::new();
            for row in preview.split_inclusive('\n').skip(1) {
                if let Some(caps) = mark.captures(row) {
                    let n = |k: usize| caps[k].parse::<usize>().unwrap();
                    assert_eq!(n(1), expanded.len() + 1);
                    assert_eq!(n(2) - n(1), n(4) - n(3));
                    expanded.extend(all[n(3) - 1..n(4)].iter().map(String::as_str));
                    total += 1;
                } else {
                    expanded.push(row);
                }
            }
            assert_eq!(expanded.concat(), raw);
        }
        assert!(total >= 240);
    }

    #[test]
    fn a_filter_hit_alone_can_never_elide_a_line() {
        let a = make("过去结果中的一行，没有变动。\n".repeat(100), 0);
        let b = make("新返回的内容有不同的文字。\n".repeat(100), 1);
        let mut index = Index::new(&[&a, &b]);
        // 直接给定一条错误候选，验证最后一步始终比较完整字符串。
        index.sources.push(Source {
            doc: &a,
            lines: LineMap::get(&a).unwrap(),
        });
        for slots in index.hits.values_mut() {
            slots.push((0, 0));
        }
        assert!(index.overlap(&b).is_none());
    }
}
