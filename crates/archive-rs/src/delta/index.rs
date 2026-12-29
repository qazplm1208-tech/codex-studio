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
    reference: Option<&'a str>,
}

// 先按元数据限定额外开销，只考察最近的 64 个重叠预览，原件加预览共不超过 2 MiB。
// 不为较早的历史建立行表，也不需要读取旧预览指向的其他原件。
pub(super) fn tail_floor(docs: &[&Doc]) -> usize {
    let mut budget = 2 * 1024 * 1024usize;
    let mut floor = usize::MAX;
    for doc in docs
        .iter()
        .rev()
        .filter(|d| d.old_kind() == "overlap")
        .take(64)
    {
        let bytes = doc.w.bytes + doc.current.as_ref().map_or(0, |t| t.len());
        let Some(left) = budget.checked_sub(bytes) else {
            break;
        };
        budget = left;
        floor = doc.seq;
    }
    floor
}

type Hits = HashMap<u32, Vec<(usize, usize)>>;

#[derive(Default)]
pub(super) struct Work {
    calls: usize,
    lines: usize,
    bytes: usize,
}
impl Work {
    const MAX_BYTES: usize = 16 * 1024 * 1024;

    fn available(&self) -> bool {
        self.lines < 48_000 && self.bytes < Self::MAX_BYTES
    }
}

pub(super) struct Index<'a> {
    wanted: [u8; FILTER],
    hits: Hits,
    visible: Hits,
    ordinary: bool,
    sources: Vec<Source<'a>>,
}

impl<'a> Index<'a> {
    pub(super) fn new(docs: &[&Doc]) -> Self {
        let mut map = Self {
            wanted: [0; FILTER],
            hits: HashMap::new(),
            visible: HashMap::new(),
            ordinary: false,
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
        self.insert(doc, lines, 0, None);
    }

    pub(super) fn extend_visible(&mut self, doc: &'a Doc) {
        let (Some(old), Some(current)) = (&doc.old, &doc.current) else {
            return;
        };
        // 只认当前线程、调用、参数和可见原文共同签发的加密预览。工具文字里自称
        // 的标注不构成凭据；阶段恢复重新渲染过的内容也不再是这里验证过的预览。
        if self.hits.is_empty()
            || doc.captured
            || doc.fresh
            || doc.protected
            || doc.hidden.is_some()
            || !doc.w.verified_read()
            || old.kind != "overlap"
            || old.phase.is_some()
            || old.raw.is_some()
            || !std::rc::Rc::ptr_eq(current, &old.preview)
            || old.name != doc.reference("overlap")
        {
            return;
        }
        let Some(lines) = LineMap::get(doc) else {
            return;
        };
        // 逐行比较，包含原始行尾。第一次不一致或遇到标注立即停止，不解析、展开或越过它。
        let tail = (0..lines.0.len())
            .rev()
            .zip(current.split_inclusive('\n').rev())
            .take(4096)
            .take_while(|(n, row)| !row.starts_with("[L") && lines.line(doc, *n) == *row)
            .count();
        if tail >= MIN_BLOCK {
            self.insert(doc, lines, lines.0.len() - tail, Some(&old.name));
        }
    }

    fn insert(
        &mut self,
        doc: &'a Doc,
        lines: &'a LineMap,
        first: usize,
        reference: Option<&'a str>,
    ) {
        let index = self.sources.len();
        let mut found = false;
        for (n, point) in lines
            .0
            .iter()
            .enumerate()
            .take(lines.0.len() + 1 - MIN_BLOCK)
            .skip(first)
        {
            if point.hash == 0 || self.wanted[point.hash as usize % FILTER] == 0 {
                continue;
            }
            let Some(original) = self.hits.get_mut(&point.hash) else {
                continue;
            };
            if reference.is_some() {
                let set = self.visible.entry(point.hash).or_default();
                if set.len() >= 8 {
                    // 同首行的新短尾段不能挤掉已有长尾段。当前页可能也有重复行，
                    // 此时 index 对应的来源要等本次循环结束才加入 sources。
                    let (slot, span) = set
                        .iter()
                        .enumerate()
                        .map(|(slot, &(idx, at))| {
                            let rows = self.sources.get(idx).map_or(lines, |s| s.lines);
                            (slot, rows.0.len() - at)
                        })
                        .min_by_key(|&(_, span)| span)
                        .unwrap();
                    if lines.0.len() - n < span {
                        continue;
                    }
                    set.remove(slot);
                }
                set.push((index, n));
            } else {
                if original.len() >= 8 {
                    original.remove(0);
                }
                original.push((index, n));
                self.ordinary = true;
            }
            found = true;
        }
        if found {
            self.sources.push(Source {
                doc,
                lines,
                reference,
            });
        }
    }

    pub(super) fn overlap(&self, doc: &Doc) -> Option<Candidate> {
        if !self.ordinary {
            return None;
        }
        self.lookup(doc, &self.hits, &mut Work::default())
    }

    pub(super) fn visible_overlap(&self, doc: &Doc, work: &mut Work) -> Option<Candidate> {
        // 普通匹配的工作量上限保持不变。整批的新匹配共用一份限额，不按页重复发放。
        if self.visible.is_empty()
            || !doc.w.verified_read()
            || work.calls >= 24
            || !work.available()
        {
            return None;
        }
        work.calls += 1;
        self.lookup(doc, &self.visible, work)
    }

    fn lookup(&self, doc: &Doc, map: &Hits, work: &mut Work) -> Option<Candidate> {
        let lookup = LineMap::get(doc)?;
        let items = lines(doc.text())?;
        let keep = inline::pinned(&items);
        let (header, _) = body(doc.text());
        let mut text = format!(
            "{header}[已执行 · 重复行标注原调用及行号；本次全文 [shadow:{}]]\n",
            doc.reference("overlap")
        );
        let mut i = header.matches('\n').count();
        let mut blocks = 0;
        while i < items.len() {
            let mut best = 0;
            let mut source = None;
            if !keep[i]
                && blocks < 10
                && work.available()
                && let Some(hits) = map.get(&lookup.0[i].hash)
            {
                for &(idx, at) in hits.iter().rev() {
                    let Source {
                        doc: old,
                        lines,
                        reference,
                    } = &self.sources[idx];
                    if old.w.name != doc.w.name
                        || old.w.id == doc.w.id
                        || reference.is_some()
                            && (old.w.index >= doc.w.index
                                || (old.w.group, old.w.round) >= (doc.w.group, doc.w.round))
                    {
                        continue;
                    }
                    let mut n = 0;
                    let mut page = 0;
                    while i + n < items.len()
                        && !keep[i + n]
                        && at + n < lines.0.len()
                        && work.available()
                    {
                        // 再匹配一行会把前一行从尾锚点变成引用正文。每段必须能用
                        // 一次 #L 回读；按 UTF-8 字节保守覆盖码元、行号前缀及分页余量。
                        if reference.is_some() && n >= 2 {
                            page += items[i + n - 1].len() + 8;
                            if n - 1 > 200 || page > 12_000 - 30 {
                                break;
                            }
                        }
                        let old_line = lines.line(old, at + n);
                        let cost = old_line.len().min(items[i + n].len());
                        if reference.is_some() && cost > Work::MAX_BYTES - work.bytes {
                            work.bytes = Work::MAX_BYTES;
                            break;
                        }
                        work.lines += 1;
                        work.bytes += cost;
                        if old_line != items[i + n] {
                            break;
                        }
                        n += 1;
                    }
                    if n > best {
                        best = n;
                        source = Some((*old, at, *reference));
                    }
                    if i + n == items.len() {
                        break;
                    }
                }
            }
            if best >= MIN_BLOCK
                && let Some((old, at, reference)) = source
            {
                // 保留块的首尾行作为阅读锚点。诊断及其邻行已经在查找时分割成独立的保留区。
                let omit = &items[i + 1..i + best - 1];
                let size = omit.iter().map(|s| s.len()).sum::<usize>();
                if size >= 320 && omit.iter().map(|s| units(s)).sum::<usize>() >= 112 {
                    text.push_str(items[i]);
                    let first = i + 2;
                    let last = i + best - 1;
                    let start = at + 2;
                    let end = at + best - 1;
                    if let Some(name) = reference {
                        let _ = writeln!(text, "[L{first}–L{last} = {name}#L{start}-L{end}]");
                    } else {
                        let id = &old.w.id;
                        let _ = writeln!(text, "[L{first}–L{last} = {id}:L{start}–L{end}]");
                    }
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
    fn only_recent_overlap_metadata_fits_the_extra_budget() {
        use crate::model::Previous;
        use std::rc::Rc;
        let mut docs: Vec<_> = (0..70)
            .map(|i| {
                let mut doc = make("合成历史原文\n".repeat(100), i);
                let preview = Rc::new("既有预览".to_owned());
                doc.current = Some(preview.clone());
                doc.old = Some(Previous {
                    name: doc.reference("overlap"),
                    kind: "overlap".into(),
                    preview,
                    raw: None,
                    phase: None,
                });
                doc
            })
            .collect();
        let floor = |docs: &[Doc]| tail_floor(&docs.iter().collect::<Vec<_>>());
        assert_eq!(floor(&docs), 6);
        for doc in &mut docs {
            doc.w.bytes = 256 * 1024;
        }
        assert_eq!(floor(&docs), 63, "预览本身也必须计入 2 MiB 上限");
        assert!(docs.iter().all(|d| d.segment.index.get().is_none()));
    }

    #[test]
    fn short_tails_do_not_push_out_a_full_or_longer_source() {
        use crate::model::Previous;
        use std::rc::Rc;
        let rows: Vec<_> = (0..72)
            .map(|i| format!("独立合成行 {i}，需要保留完全相同的普通来源和行号。\n"))
            .collect();
        let fresh = |mut doc: Doc| {
            doc.w.index = doc.seq;
            doc.w.round = doc.seq as u32 + 1;
            doc.w.source = "f".repeat(32);
            doc.w.verified = true;
            doc
        };
        let original = make(rows.concat(), 0);
        let target = fresh(make(rows.concat() + "额外的一行\n", 15));
        let tails: Vec<_> = (1..=10)
            .map(|i| {
                let shown = if i == 1 { rows.concat() } else { rows[..3].concat() };
                let mut doc = fresh(make(format!("不可引用的前半页 {i}\n{shown}"), i));
                doc.captured = false;
                doc.fresh = false;
                let preview = Rc::new(format!("本段已缩写\n{shown}"));
                doc.current = Some(preview.clone());
                doc.old = Some(Previous {
                    name: doc.reference("overlap"),
                    kind: "overlap".into(),
                    preview,
                    raw: None,
                    phase: None,
                });
                doc
            })
            .collect();
        let mut index = Index::new(&[&target]);
        index.extend(&original);
        let before = index.overlap(&target).unwrap().text;
        for doc in &tails {
            index.extend_visible(doc);
        }
        let anchor = LineMap::get(&target).unwrap().0[0].hash;
        assert_eq!(index.hits[&anchor].len(), 1);
        assert_eq!(index.visible[&anchor].len(), 8);
        assert_eq!(index.overlap(&target).unwrap().text, before);
        let mut budget = Work::default();
        let extra = index.visible_overlap(&target, &mut budget).unwrap();
        assert!(extra.text.contains(&tails[0].reference("overlap")));
        budget.lines = 48_000;
        assert!(index.visible_overlap(&target, &mut budget).is_none());
        budget.lines = 0;
        budget.bytes = Work::MAX_BYTES - 1;
        assert!(index.visible_overlap(&target, &mut budget).is_none());
        assert_eq!(budget.lines, 0);
        assert_eq!(budget.bytes, Work::MAX_BYTES);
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
            reference: None,
        });
        index.ordinary = true;
        for slots in index.hits.values_mut() {
            slots.push((0, 0));
        }
        assert!(index.overlap(&b).is_none());
    }
}
