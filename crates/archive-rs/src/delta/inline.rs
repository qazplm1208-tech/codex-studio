//! 不依赖上次调用的无损缩写。只折叠逐字相等的连续块，或给搜索的重复路径命名。
//! 行号、不同内容、普通空行、诊断和相邻行均由原文直接复制，可按引用回读完整结果。
use super::{FORBIDDEN, NOTE, body, lines, pointer};
use crate::diagnostics::diagnostic;
use crate::model::{Candidate, Doc};
use std::collections::HashMap;
use std::fmt::Write;

pub(super) fn pinned(rows: &[&str]) -> Vec<bool> {
    let mut keep = vec![false; rows.len()];
    for (i, line) in rows.iter().enumerate() {
        if FORBIDDEN.is_match(line) || diagnostic(&NOTE, line) {
            keep[i.saturating_sub(1)..(i + 2).min(rows.len())].fill(true);
        }
    }
    keep
}

fn path(line: &str) -> Option<&str> {
    let start = if line.as_bytes().get(1) == Some(&b':') && line.as_bytes()[0].is_ascii_alphabetic()
    {
        2
    } else {
        0
    };
    let split = line[start..].find(':')? + start;
    if !(18..=700).contains(&split) {
        return None;
    }
    let path = &line[..split];
    let rest = &line[split + 1..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0
        || digits > 10
        || rest.as_bytes().get(digits) != Some(&b':')
        || !path.contains(['/', '\\'])
        || path.contains(['\r', '\t', '|', '<', '>', '"', '*', '?'])
        || path.starts_with([' ', '[', '{'])
        || path.ends_with(' ')
    {
        return None;
    }
    Some(path)
}

fn aliases(rows: &[&str], keep: &[bool]) -> Option<String> {
    let mut counts = HashMap::<&str, (usize, usize)>::new();
    for (i, line) in rows.iter().enumerate() {
        if line.contains("@p") {
            return None;
        }
        if !keep[i]
            && let Some(prefix) = path(line)
        {
            counts.entry(prefix).or_insert((0, i)).0 += 1;
        }
    }
    let mut ranked: Vec<_> = counts
        .into_iter()
        .filter_map(|(s, (n, i))| {
            let saved = (s.len() - 4).saturating_mul(n).saturating_sub(s.len() + 12);
            (n >= 4 && saved >= 192).then_some((std::cmp::Reverse(saved), i, s))
        })
        .collect();
    if ranked.is_empty() {
        return None;
    }
    ranked.sort_unstable();
    let mut names = HashMap::new();
    let mut out = String::from("[路径缩写，仅替换行首路径，行号和正文不变]\n");
    for (i, (_, _, name)) in ranked.into_iter().take(24).enumerate() {
        let alias = format!("@p{}", i + 1);
        let _ = writeln!(out, "{alias}={name}");
        names.insert(name, alias);
    }
    for (i, line) in rows.iter().enumerate() {
        if !keep[i]
            && let Some(p) = path(line)
            && let Some(alias) = names.get(p)
        {
            out.push_str(alias);
            out.push_str(&line[p.len()..]);
        } else {
            out.push_str(line);
        }
    }
    Some(out)
}

fn repeated(rows: &[&str], keep: &[bool], base: usize) -> Option<String> {
    let mut out = String::new();
    let mut start = 0;
    let mut groups = 0;
    let mut work = 0usize;
    while start < rows.len() {
        let mut best = None;
        if !keep[start] && groups < 48 {
            // 限制周期和比较次数，避免对几乎重复的超长清单作平方级比较。
            for width in 1..=12.min((rows.len() - start) / 4) {
                if work >= 120_000 || keep[start..start + width].contains(&true) {
                    break;
                }
                let mut end = start + width;
                while end < rows.len() && !keep[end] && work < 120_000 {
                    work += 1;
                    if rows[end] != rows[end - width] {
                        break;
                    }
                    end += 1;
                }
                let times = (end - start) / width;
                if times < 4 {
                    continue;
                }
                let bytes: usize = rows[start..start + width].iter().map(|s| s.len()).sum();
                if bytes * (times - 2) >= 512 {
                    best = Some((width, times));
                    break;
                }
            }
        }
        if let Some((width, times)) = best {
            let end = start + times * width;
            for line in &rows[start..start + width] {
                out.push_str(line);
            }
            let _ = writeln!(
                out,
                "[L{}–L{} 为前 {} 行逐字重复 {} 次]",
                base + start + width + 1,
                base + end - width,
                width,
                times - 2
            );
            for line in &rows[end - width..end] {
                out.push_str(line);
            }
            start = end;
            groups += 1;
        } else {
            out.push_str(rows[start]);
            start += 1;
        }
    }
    (groups > 0).then_some(out)
}

pub(super) fn compact(doc: &Doc) -> Option<Candidate> {
    let (header, raw) = body(doc.text());
    if raw.len() < 1536 || raw.len() > 192 * 1024 {
        return None;
    }
    let rows = lines(raw)?;
    if rows.len() < 4 {
        return None;
    }
    let keep = pinned(&rows);
    let runs = repeated(&rows, &keep, header.matches('\n').count()).map(|s| ("runs", s));
    let paths = aliases(&rows, &keep).map(|s| ("paths", s));
    let (kind, short) = runs.into_iter().chain(paths).min_by_key(|(_, s)| s.len())?;
    let text = format!("{header}{short}\n{}", pointer(&doc.reference("overlap")));
    if text.len() * 100 > doc.w.bytes * 80 || text.len() + 512 > doc.w.bytes {
        return None;
    }
    let mut item = Candidate::new(doc, "overlap", text);
    item.variant = kind;
    Some(item)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeats_preserve_guards_and_positions() {
        let a = "源目录里有一条相同记录 🪐\r\n";
        let b = "第二行内容不能丢失。\r\n";
        let body = format!(
            "{}警告: 保留相邻行\n{}结束",
            format!("{a}{b}").repeat(22),
            format!("{a}{b}").repeat(30)
        );
        let rows = lines(&body).unwrap();
        let short = repeated(&rows, &pinned(&rows), 3).unwrap();
        assert!(short.starts_with(&format!("{a}{b}[L6–L43 为前 2 行逐字重复 19 次]")));
        assert!(short.contains(&format!("{b}警告: 保留相邻行\n{a}")));
        assert!(short.ends_with("结束"));
        assert_eq!(short.matches("逐字重复").count(), 2);
        let change = vec!["同一行\n", "相同行\r\n", "相同行\n", "相同行\r\n"];
        assert!(repeated(&change, &pinned(&change), 0).is_none());
    }

    #[test]
    fn path_aliases_round_trip() {
        let a = r"C:\src\完整目录\another-directory\example.rs";
        let b = "文档/工程/相对路径/long file name.md";
        let mut raw = String::new();
        for i in 1..100 {
            let name = if i % 2 == 1 { a } else { b };
            let _ = writeln!(raw, "{name}:{i}:第{i}处引用");
        }
        raw.push_str("Warning: 这是原始诊断\n");
        let rows = lines(&raw).unwrap();
        let short = aliases(&rows, &pinned(&rows)).unwrap();
        assert!(short.contains("Warning: 这是原始诊断"));
        let mut parts = short.splitn(4, '\n').skip(1);
        let (k1, p1) = parts.next().unwrap().split_once('=').unwrap();
        let (k2, p2) = parts.next().unwrap().split_once('=').unwrap();
        assert_eq!(parts.next().unwrap().replace(k1, p1).replace(k2, p2), raw);
        for invalid in [
            "普通文字:102:abc",
            "此处不是文件名而是一段话:321:abc",
            "src/hello/directory/example.rs:abc:row",
        ] {
            assert!(path(invalid).is_none());
        }
        raw.push_str("@p1:不会用旧标记\n");
        let occupied = lines(&raw).unwrap();
        assert!(aliases(&occupied, &pinned(&occupied)).is_none());
    }
}
