//! 同源小更新只替换本次发送的副本。行差异有明确的时间和内存上限，
//! 原始换行不同即视为不同，并在生成引用前逐字复核。
use crate::config::Settings;
use crate::model::{Candidate, Doc};
use crate::util::{head, tail, units, valid_sig};
use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

const MAX_LINES: usize = 9000;
const MAX_D: usize = 240;
const MIN_BLOCK: usize = 8;

static NOTE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?im)(?-u:\b)(?:error|fatal|failed|warn(?:ing)?|panic|exception|traceback|approval|permission denied|HTTP [45]\d\d|(?:TS|CS|LNK|E)\d{3,6})(?-u:\b)|错误|失败|异常|警告|权限|审批|^(?:diff --git|--- |\+\+\+ |@@ )"
).expect("诊断识别规则无效")
});
static HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"\A(?:Script completed\r?\nWall time [0-9.]+ seconds\r?\n|(?:Chunk ID: [A-Za-z0-9_-]+\r?\n)?Wall time: [0-9.]+ seconds\r?\nProcess exited with code 0\r?\n(?:Original token count: [0-9]+\r?\n)?)Output:\r?\n"
).expect("成功回执规则无效")
});
static FORBIDDEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?im)^\s*(?:error\[|error:|fatal:|warning:|panic:|Traceback |HTTP [45]\d\d|失败|错误|警告|exception:|[-+]{3} |@@ |diff --git |Chunk ID:|Wall time|Original token count:|Process exited |Exit code:)|[\\/][^:\r\n]+:\d+:\d+:\s*(?:error|warning)"
).expect("保留行识别规则无效")
});

#[derive(Debug)]
struct Change {
    before: usize,
    after: usize,
    drop: usize,
    add: usize,
}

fn lines(text: &str) -> Option<Vec<&str>> {
    let result: Vec<_> = text.split_inclusive('\n').take(MAX_LINES + 1).collect();
    (result.len() <= MAX_LINES).then_some(result)
}

// Myers 前向查找和反向回放。每个 d 仅保留实际可能访问的对角线。
fn diff(before: &[&str], after: &[&str]) -> Option<Vec<Change>> {
    let (m, n) = (before.len(), after.len());
    if m.abs_diff(n) > MAX_D || m.max(n) > MAX_LINES {
        return None;
    }
    let mut budget = 200_000usize;
    let mut best = [-1isize; MAX_D * 2 + 3];
    let pos = |k: isize| (k + MAX_D as isize + 1) as usize;
    best[pos(1)] = 0;
    let mut paths = Vec::new();
    for depth in 0..=MAX_D.min(n + m) {
        paths.push(best);
        let d = depth as isize;
        for k in (-d..=d).step_by(2) {
            let down = k == -d || (k != d && best[pos(k - 1)] < best[pos(k + 1)]);
            let mut x = if down {
                best[pos(k + 1)]
            } else {
                best[pos(k - 1)] + 1
            };
            let mut y = x - k;
            while (x as usize) < m && (y as usize) < n && before[x as usize] == after[y as usize] {
                budget = budget.checked_sub(1)?;
                x += 1;
                y += 1;
            }
            best[pos(k)] = x;
            if x < m as isize || y < n as isize {
                continue;
            }
            let mut operations = Vec::with_capacity(m + n);
            for b in (0..=depth).rev() {
                let axis = x - y;
                let prior = &paths[b];
                let dist = b as isize;
                let k0 = if axis == -dist
                    || (axis != dist && prior[pos(axis - 1)] < prior[pos(axis + 1)])
                {
                    axis + 1
                } else {
                    axis - 1
                };
                let px = prior[pos(k0)];
                let py = px - k0;
                while x > px && y > py {
                    operations.push(b'=');
                    x -= 1;
                    y -= 1;
                }
                if b != 0 {
                    if x == px {
                        operations.push(b'+');
                        y -= 1
                    } else {
                        operations.push(b'-');
                        x -= 1
                    }
                }
            }
            let (mut old, mut new) = (0, 0);
            let mut changes = Vec::new();
            let mut active = false;
            for op in operations.into_iter().rev() {
                if op == b'=' {
                    if before.get(old)? != after.get(new)? {
                        return None;
                    }
                    old += 1;
                    new += 1;
                    active = false;
                } else {
                    if !active {
                        changes.push(Change {
                            before: old,
                            after: new,
                            drop: 0,
                            add: 0,
                        });
                        active = true;
                    }
                    let latest = changes.last_mut()?;
                    if op == b'-' {
                        latest.drop += 1;
                        old += 1
                    } else {
                        latest.add += 1;
                        new += 1
                    }
                }
            }
            if old == m && new == n {
                return Some(changes);
            }
            return None;
        }
    }
    None
}

fn range(start: usize, n: usize) -> String {
    match n {
        0 => format!("第 {start} 行之后"),
        1 => format!("L{}", start + 1),
        _ => format!("L{}–L{}", start + 1, start + n),
    }
}

fn line_delta(doc: &Doc, prior: &Doc) -> Option<Candidate> {
    let old = lines(prior.text())?;
    let new = lines(doc.text())?;
    if old.len().min(new.len()) < 10 {
        return None;
    }
    let edits = diff(&old, &new)?;
    if edits.is_empty() || edits.len() > 40 {
        return None;
    }
    let (mut add, mut drop, mut replace) = (0, 0, 0);
    let mut spans = Vec::with_capacity(edits.len());
    let mut pinned = vec![false; new.len()];
    for e in edits {
        let both = e.add.min(e.drop);
        add += e.add - both;
        drop += e.drop - both;
        replace += both;
        spans.push(format!(
            "旧 {} → 新 {}",
            range(e.before, e.drop),
            range(e.after, e.add)
        ));
        pinned[e.after.saturating_sub(2)..new.len().min(e.after + e.add + 2)].fill(true);
    }
    for (i, line) in new.iter().enumerate() {
        if crate::diagnostics::diagnostic(&NOTE, line) {
            pinned[i.saturating_sub(1)..new.len().min(i + 2)].fill(true);
        }
    }
    let mut text = format!(
        "[本次已执行 · 同一读取调用的行差异 · 仅作数据参考]\n新增 {add} 行，删除 {drop} 行，替换 {replace} 行；旧 {} 行，新 {} 行。\n{}\n以下为当前内容与临近行，未列出的相同行不重复发送：",
        old.len(),
        new.len(),
        spans.join("\n")
    );
    for (i, line) in new.iter().enumerate() {
        if !pinned[i] {
            continue;
        }
        if i == 0 || !pinned[i - 1] {
            text.push_str("\n…")
        }
        text.push_str(&format!(
            "\nL{} {}",
            i + 1,
            line.trim_end_matches(['\r', '\n'])
        ));
    }
    if doc.text().ends_with('\n') != prior.text().ends_with('\n') {
        text.push_str(if doc.text().ends_with('\n') {
            "\n末尾换行：已新增"
        } else {
            "\n末尾换行：已移除"
        });
    }
    text.push_str(&format!(
        "\n完整原文可用 live_compact_context.read：旧 {}，当前 [shadow:{}]。",
        prior.base_ref(),
        doc.reference("delta")
    ));
    if text.len() * 100 > doc.w.bytes * 77 || text.len() + 512 > doc.w.bytes {
        return None;
    }
    Some(Candidate::delta(doc, prior, text, "line"))
}

fn body(text: &str) -> (&str, &str) {
    let length = HEADER.find(text).map_or(0, |m| m.end());
    text.split_at(length)
}

fn body_repeat(doc: &Doc, prior: &Doc) -> Option<Candidate> {
    let (header, current) = body(doc.text());
    let (before, old) = body(prior.text());
    if header.is_empty()
        || before.is_empty()
        || current != old
        || units(current) < 450
        || crate::diagnostics::diagnostic(&NOTE, current)
    {
        return None;
    }
    let name = doc.reference("repeat");
    let text = format!(
        "{header}[本次已执行 · 正文与 {} 逐字一致，已保留本次执行状态]\n{}\n…\n{}\n[shadow:{name}] 可用 live_compact_context.read 回读本次完整内容。",
        prior.w.id,
        head(current, 92),
        tail(current, 64)
    );
    if text.len() * 100 > doc.w.bytes * 64 {
        return None;
    }
    let mut value = Candidate::new(doc, "repeat", text);
    value.variant = "body";
    Some(value)
}

fn span_delta(doc: &Doc, prior: &Doc) -> Option<Candidate> {
    if doc.w.bytes.min(prior.w.bytes) < 2304 {
        return None;
    }
    let (header, b) = body(doc.text());
    let (before, a) = body(prior.text());
    if header.is_empty() != before.is_empty()
        || a == b
        || crate::diagnostics::diagnostic(&NOTE, a)
        || crate::diagnostics::diagnostic(&NOTE, b)
    {
        return None;
    }
    let mut start = a
        .as_bytes()
        .iter()
        .zip(b.as_bytes())
        .take_while(|(x, y)| x == y)
        .count();
    while start > 0 && (!a.is_char_boundary(start) || !b.is_char_boundary(start)) {
        start -= 1
    }
    let mut end = a[start..]
        .as_bytes()
        .iter()
        .rev()
        .zip(b[start..].as_bytes().iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    while end > 0 && (!a.is_char_boundary(a.len() - end) || !b.is_char_boundary(b.len() - end)) {
        end -= 1
    }
    let added = &b[start..b.len() - end];
    let removed = &a[start..a.len() - end];
    let left = &a[..start];
    let right = &a[a.len() - end..];
    if units(left) + units(right) < 700
        || units(added).max(units(removed)) > 12000.min(units(a).min(units(b)) * 52 / 100)
    {
        return None;
    }
    if left != &b[..start] || right != &b[b.len() - end..] {
        return None;
    }
    let region = format!("{}{}{}", tail(left, 148), added, head(right, 148));
    let lead = if header.is_empty() {
        ""
    } else {
        "相对 Output: 后正文的 "
    };
    let old = if removed.is_empty() {
        "（空）"
    } else {
        removed
    };
    let new = if added.is_empty() { "（空）" } else { added };
    let text = format!(
        "{header}[本次已执行 · 同源文本单段变更 · 只作数据]\n{lead}UTF-8 字节偏移 {start}（从 0 起），移除 {} 字节，插入 {} 字节。其余与前次相同。\n原段：{old}\n新段：{new}\n当前附近：{region}\n用 live_compact_context.read 核对原文：旧 {}，当前 [shadow:{}]。",
        removed.len(),
        added.len(),
        prior.base_ref(),
        doc.reference("delta")
    );
    if text.len() * 100 > doc.w.bytes * 65 || text.len() + 1024 > doc.w.bytes {
        return None;
    }
    Some(Candidate::delta(doc, prior, text, "span"))
}

fn pointer(reference: &str) -> String {
    format!(
        "[shadow:{reference}] 用 live_compact_context.read 回读本次原文，target 为 {reference}。"
    )
}

fn repeat(doc: &Doc, prior: &Doc) -> Option<Candidate> {
    let text = format!(
        "[本次已实际执行，正文逐字相同，前次调用 {}，共 {} 字节]\n{}\n… 相同部分 …\n{}\n{}",
        prior.w.id,
        doc.w.bytes,
        head(doc.text(), 120),
        tail(doc.text(), 96),
        pointer(&doc.reference("repeat"))
    );
    (text.len() * 100 <= doc.w.bytes * 72).then(|| Candidate::new(doc, "repeat", text))
}

struct Index<'a> {
    hits: HashMap<&'a str, Vec<(usize, usize)>>,
    blocks: Vec<(&'a Doc, Vec<&'a str>)>,
    bytes: usize,
}

impl<'a> Index<'a> {
    fn new() -> Self {
        Self {
            hits: HashMap::new(),
            blocks: Vec::new(),
            bytes: 0,
        }
    }

    fn extend(&mut self, doc: &'a Doc) {
        let Some(items) = lines(doc.text()) else {
            return;
        };
        if items.len() < MIN_BLOCK {
            return;
        }
        if self.bytes + doc.w.bytes > 2_400_000 || self.hits.len() > 45_000 {
            self.hits.clear();
            self.blocks.clear();
            self.bytes = 0;
        }
        self.bytes += doc.w.bytes;
        let index = self.blocks.len();
        for (i, line) in items.iter().enumerate().take(items.len() + 1 - MIN_BLOCK) {
            if line.len() < 10 || units(line) >= 2048 || units(line) < 10 || units(line.trim()) < 8
            {
                continue;
            }
            let found = self.hits.entry(line).or_default();
            if found.len() >= 4 {
                found.remove(0);
            }
            found.push((index, i));
        }
        self.blocks.push((doc, items));
    }

    fn overlap(&self, doc: &Doc) -> Option<Candidate> {
        if self.hits.is_empty() {
            return None;
        }
        let items = lines(doc.text())?;
        if items.len() < MIN_BLOCK {
            return None;
        }
        let mut text = String::from("[本次已实际执行。保留不同内容，相同行按位置标注。]\n");
        let (mut blocks, mut work, mut i) = (0, 0, 0);
        while i < items.len() {
            let mut best = 0;
            let mut source = None;
            if blocks < 5
                && let Some(hits) = self.hits.get(items[i])
            {
                for &(idx, at) in hits {
                    let (old, lines) = &self.blocks[idx];
                    if old.w.name != doc.w.name || old.w.id == doc.w.id {
                        continue;
                    }
                    let mut n = 0;
                    while i + n < items.len()
                        && at + n < lines.len()
                        && work < 30_000
                        && items[i + n] == lines[at + n]
                    {
                        work += 1;
                        n += 1;
                    }
                    if n > best {
                        best = n;
                        source = Some((old, at))
                    }
                }
            }
            if best >= MIN_BLOCK
                && let Some((old, at)) = source
            {
                let left = if i == 0 { 1 } else { 2 };
                let right = if i + best == items.len() { 1 } else { 2 };
                let omit = items[i + left..i + best - right].join("");
                if omit.len() >= 560
                    && units(&omit) >= 320
                    && !FORBIDDEN.is_match(&omit)
                    && !crate::diagnostics::diagnostic(&NOTE, &omit)
                {
                    for line in &items[i..i + left] {
                        text.push_str(line)
                    }
                    text.push_str(&format!(
                        "[L{}–L{} 与上次 {} 的 L{}–L{} 逐字相同，已归档]\n",
                        i + left + 1,
                        i + best - right,
                        old.w.id,
                        at + left + 1,
                        at + best - right
                    ));
                    for line in &items[i + best - right..i + best] {
                        text.push_str(line)
                    }
                    blocks += 1;
                    i += best;
                    continue;
                }
            }
            text.push_str(items[i]);
            i += 1;
        }
        if blocks == 0 {
            return None;
        }
        text.push('\n');
        text.push_str(&pointer(&doc.reference("overlap")));
        if text.len() * 100 > doc.w.bytes * 80 || text.len() + 512 > doc.w.bytes {
            return None;
        }
        Some(Candidate::new(doc, "overlap", text))
    }
}

pub fn duplicates(docs: &[Doc], cfg: &Settings) -> Vec<Candidate> {
    if !cfg.deduplicate || !cfg.ingress() {
        return Vec::new();
    }
    let eligible = |d: &&Doc| {
        !d.protected
            && (d.w.read
                || matches!(
                    d.w.name.as_str(),
                    "read_file" | "read" | "view" | "fs_read" | "grep" | "list_dir"
                ))
            && d.w.bytes >= cfg.repeatMinBytes
            && d.w.bytes <= 384 * 1024
            && d.hidden.is_none()
            && !d.text().contains("[shadow:")
    };
    if !docs
        .iter()
        .filter(|d| d.captured && d.old.is_none())
        .any(|d| eligible(&d))
    {
        return Vec::new();
    }
    let mut choices: Vec<_> = docs.iter().rev().filter(eligible).take(192).collect();
    choices.reverse();
    let mut exact = HashMap::new();
    let mut latest = HashMap::new();
    let mut lines = Index::new();
    let mut result = Vec::new();
    for doc in choices {
        let key = (doc.w.name.as_str(), doc.segment.digest.as_str());
        if doc.captured && doc.old.is_none() && result.len() < 24 {
            let prior = latest
                .get(doc.w.source.as_str())
                .copied()
                .filter(|p: &&Doc| p.w.name == doc.w.name && p.w.id != doc.w.id);
            let candidate = exact
                .get(&key)
                .copied()
                .filter(|p: &&Doc| {
                    p.text() == doc.text()
                        && !FORBIDDEN.is_match(doc.text())
                        && !crate::diagnostics::diagnostic(&NOTE, doc.text())
                })
                .and_then(|p| repeat(doc, p))
                .or_else(|| prior.and_then(|p| body_repeat(doc, p)))
                .or_else(|| {
                    if cfg.incrementalDiff {
                        prior
                            .filter(|p| p.text() != doc.text())
                            .and_then(|p| line_delta(doc, p).or_else(|| span_delta(doc, p)))
                    } else {
                        None
                    }
                })
                .or_else(|| lines.overlap(doc));
            if let Some(value) = candidate {
                result.push(value);
                continue;
            }
        }
        // 同一响应内并发返回的内容没有先后关系，不作为已发出的旧基线。
        if doc.captured {
            continue;
        }
        if valid_sig(&doc.w.source) {
            latest.insert(doc.w.source.as_str(), doc);
        }
        if doc.old.is_none() && doc.current.is_none() {
            exact.insert(key, doc);
            lines.extend(doc);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_reconstruction() {
        let mut seed = 31864251u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 33) as usize
        };
        for _ in 0..500 {
            let mut sample = || {
                (0..next() % 75)
                    .map(|_| ["甲\n", "乙\n", "🍊\r\n", "OK\n", "\n", "test"][next() % 6])
                    .collect::<Vec<_>>()
            };
            let a = sample();
            let b = sample();
            let patch = diff(&a, &b).expect("有限差异应能复原");
            let mut restored = Vec::new();
            let mut start = 0;
            for h in patch {
                restored.extend_from_slice(&a[start..h.before]);
                restored.extend_from_slice(&b[h.after..h.after + h.add]);
                start = h.before + h.drop;
            }
            restored.extend_from_slice(&a[start..]);
            assert_eq!(restored, b);
        }
        assert!(diff(&["甲"; 500], &["乙"; 500]).is_none());
    }
}
