//! 只实现 C6、C7 使用的 LevelDB 字节序与表格式。只读一个键，不启动数据库、恢复日志或写入旧目录。
//! 如遇未支持的版本、未完成的记录、校验失败或目录正在被写入，整个迁移作废。
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_SHARE_READ, GetFileInformationByHandle,
};

const SETTINGS: &[u8] = b"_file://\0\x01settings";
const COMPARATOR: &[u8] = b"leveldb.BytewiseComparator";
const MAX_SEQUENCE: u64 = (1 << 56) - 1;
const MIB: usize = 1 << 20;
const MAX_ITEM: usize = 64_000;
const MAX_FILES: usize = 64;
const MAX_BLOCK: usize = 2 * MIB;
const MAX_BATCH: usize = 12 * MIB;

pub(crate) fn safe_dir(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    path.is_absolute()
        && matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_)))
        && !path.components().any(|n| matches!(n, Component::ParentDir))
        && path.ancestors().all(|dir| {
            dir.symlink_metadata().is_ok_and(|m| {
                m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            })
        })
}
fn open(file: &Path) -> Option<(File, usize)> {
    let f = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(file)
        .ok()?;
    let meta = f.metadata().ok()?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return None;
    }
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // 句柄归当前函数所有，文件元信息仅用于拒绝重解析点和多重硬链接。
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } == 0
        || info.nNumberOfLinks != 1
    {
        return None;
    }
    Some((f, usize::try_from(meta.len()).ok()?))
}

struct Snapshot {
    root: PathBuf,
    inputs: Vec<File>,
    remaining: usize,
    expanded: usize,
    steps: usize,
}
impl Snapshot {
    fn step(&mut self) -> Option<()> {
        self.steps = self.steps.checked_sub(1)?;
        Some(())
    }
    fn read(&mut self, name: &str, limit: usize) -> Option<Vec<u8>> {
        if self.inputs.len() >= MAX_FILES {
            return None;
        }
        let (mut file, size) = open(&self.root.join(name))?;
        if size > limit {
            return None;
        }
        self.remaining = self.remaining.checked_sub(size)?;
        let mut data = vec![0; size];
        file.read_exact(&mut data).ok()?;
        self.inputs.push(file);
        Some(data)
    }
}
fn take<'a>(data: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (start, rest) = data.split_at_checked(n)?;
    *data = rest;
    Some(start)
}
fn byte(input: &mut &[u8]) -> Option<u8> {
    Some(take(input, 1)?[0])
}
fn little(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}
fn number(input: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..=63).step_by(7) {
        let b = byte(input)?;
        if shift == 63 && b > 1 {
            return None;
        }
        value |= u64::from(b & 127) << shift;
        if b < 128 {
            return Some(value);
        }
    }
    None
}
fn size(input: &mut &[u8]) -> Option<usize> {
    usize::try_from(u32::try_from(number(input)?).ok()?).ok()
}
fn string<'a>(input: &mut &'a [u8]) -> Option<&'a [u8]> {
    let n = size(input)?;
    take(input, n)
}
fn masked(crc: u32) -> u32 {
    crc.rotate_right(15).wrapping_add(0xa282ead8)
}
fn frames(bytes: &[u8], mut consume: impl FnMut(&[u8]) -> Option<()>) -> Option<()> {
    let mut joining = false;
    let mut collected = vec![];
    for mut block in bytes.chunks(32768) {
        let complete = block.len() == 32768;
        while !block.is_empty() {
            if block.len() < 7 {
                if !complete || block.iter().any(|&b| b != 0) {
                    return None;
                }
                break;
            }
            let sum = little(take(&mut block, 4)?)?;
            let len = u16::from_le_bytes(take(&mut block, 2)?.try_into().ok()?) as usize;
            let checked = take(&mut block, len + 1)?;
            if sum != masked(crc32c::crc32c(checked)) {
                return None;
            }
            let payload = &checked[1..];
            match (joining, checked[0]) {
                (false, 1) => consume(payload)?,
                (false, 2) => {
                    joining = true;
                    collected.extend_from_slice(payload);
                }
                (true, t @ (3 | 4)) => {
                    if collected.len().checked_add(len)? > MAX_BATCH {
                        return None;
                    }
                    collected.extend_from_slice(payload);
                    if t == 4 {
                        consume(&collected)?;
                        collected.clear();
                        joining = false;
                    }
                }
                _ => return None,
            }
        }
    }
    (!joining).then_some(())
}

#[derive(Default)]
struct Manifest {
    byte_order: bool,
    log: Option<u64>,
    previous: u64,
    last: Option<u64>,
    tables: BTreeMap<(u64, u64), (usize, bool)>,
}
fn internal(key: &[u8]) -> Option<(&[u8], u64, u8)> {
    let (user, tail) = key.split_at(key.len().checked_sub(8)?);
    let raw = u64::from_le_bytes(tail.try_into().ok()?);
    let kind = raw as u8;
    (kind <= 1).then_some((user, raw >> 8, kind))
}
fn level(data: &mut &[u8]) -> Option<u64> {
    let x = number(data)?;
    (x <= 6).then_some(x)
}
impl Manifest {
    fn apply(&mut self, mut data: &[u8], snap: &mut Snapshot) -> Option<()> {
        while !data.is_empty() {
            snap.step()?;
            match number(&mut data)? {
                1 => {
                    if string(&mut data)? != COMPARATOR {
                        return None;
                    }
                    self.byte_order = true;
                }
                2 => self.log = Some(number(&mut data)?),
                3 => {
                    number(&mut data)?;
                }
                4 => {
                    let seq = number(&mut data)?;
                    if seq > MAX_SEQUENCE {
                        return None;
                    }
                    self.last = Some(seq);
                }
                5 => {
                    level(&mut data)?;
                    internal(string(&mut data)?)?;
                }
                6 => {
                    self.tables.remove(&(level(&mut data)?, number(&mut data)?));
                }
                7 => {
                    let tag = (level(&mut data)?, number(&mut data)?);
                    let len = size(&mut data)?;
                    let (first, _, _) = internal(string(&mut data)?)?;
                    let (last, _, _) = internal(string(&mut data)?)?;
                    if first > last || tag.1 == 0 || len < 48 || self.tables.len() >= MAX_FILES {
                        return None;
                    }
                    let needed = first <= SETTINGS && SETTINGS <= last;
                    self.tables.insert(tag, (len, needed));
                }
                9 => self.previous = number(&mut data)?,
                _ => return None,
            }
        }
        Some(())
    }
}

#[derive(Default)]
struct Latest {
    sequence: u64,
    bytes: Option<Vec<u8>>,
}
impl Latest {
    fn consider(&mut self, key: &[u8], seq: u64, kind: u8, value: &[u8]) -> Option<()> {
        if key != SETTINGS || seq < self.sequence {
            return Some(());
        }
        if seq == 0
            || seq > MAX_SEQUENCE
            || value.len() > MAX_ITEM
            || kind > 1
            || kind == 0 && !value.is_empty()
        {
            return None;
        }
        if seq == self.sequence {
            return (self.bytes.as_deref() == (kind == 1).then_some(value)).then_some(());
        }
        self.sequence = seq;
        self.bytes = (kind == 1).then(|| value.to_vec());
        Some(())
    }
    fn batch(&mut self, mut entry: &[u8], snap: &mut Snapshot, previous: &mut u64) -> Option<()> {
        let first = u64::from_le_bytes(take(&mut entry, 8)?.try_into().ok()?);
        let n = little(take(&mut entry, 4)?)? as u64;
        if n == 0 || first == 0 || first <= *previous || first.checked_add(n - 1)? > MAX_SEQUENCE {
            return None;
        }
        for seq in first..first + n {
            snap.step()?;
            let kind = byte(&mut entry)?;
            let key = string(&mut entry)?;
            let value = match kind {
                0 => &[][..],
                1 => string(&mut entry)?,
                _ => return None,
            };
            self.consider(key, seq, kind, value)?;
            *previous = seq;
        }
        entry.is_empty().then_some(())
    }
}

#[derive(Clone, Copy)]
struct Segment {
    offset: usize,
    length: usize,
}
impl Segment {
    fn parse(input: &mut &[u8]) -> Option<Self> {
        Some(Self {
            offset: size(input)?,
            length: size(input)?,
        })
    }
    fn end(self) -> Option<usize> {
        self.offset.checked_add(self.length)?.checked_add(5)
    }
    fn read(self, file: &[u8], before: usize, snap: &mut Snapshot) -> Option<Vec<u8>> {
        let end = self.end()?;
        if end > before || self.length > MAX_BLOCK {
            return None;
        }
        let data = file.get(self.offset..end)?;
        let packed = &data[..self.length];
        if little(&data[self.length + 1..])? != masked(crc32c::crc32c(&data[..self.length + 1])) {
            return None;
        }
        match data[self.length] {
            0 => {
                snap.expanded = snap.expanded.checked_sub(packed.len())?;
                Some(packed.to_vec())
            }
            1 => {
                let n = snap::raw::decompress_len(packed).ok()?;
                if n > MAX_BLOCK {
                    return None;
                }
                snap.expanded = snap.expanded.checked_sub(n)?;
                snap::raw::Decoder::new().decompress_vec(packed).ok()
            }
            _ => None,
        }
    }
}

fn entries(
    block: &[u8],
    snap: &mut Snapshot,
    mut accept: impl FnMut(&[u8], &[u8]) -> Option<()>,
) -> Option<()> {
    let count = little(block.last_chunk::<4>()?)? as usize;
    let end = block
        .len()
        .checked_sub(count.checked_add(1)?.checked_mul(4)?)?;
    if count == 0 || count > 32_768 || end == 0 {
        return None;
    }
    let (mut rest, tail) = block.split_at(end);
    let mut restart = tail[..count * 4].chunks_exact(4);
    let mut next = little(restart.next()?)? as usize;
    if next != 0 {
        return None;
    }
    let mut previous = Vec::<u8>::new();
    while !rest.is_empty() {
        snap.step()?;
        let at = end - rest.len();
        let common = size(&mut rest)?;
        let extra = size(&mut rest)?;
        let len = size(&mut rest)?;
        if common > previous.len() || common.checked_add(extra)? > 8192 || at > next {
            return None;
        }
        if at == next {
            if common != 0 {
                return None;
            }
            next = if let Some(n) = restart.next() {
                little(n)? as usize
            } else {
                end
            };
            if next <= at || next > end {
                return None;
            }
        }
        previous.truncate(common);
        previous.extend_from_slice(take(&mut rest, extra)?);
        accept(&previous, take(&mut rest, len)?)?;
    }
    (next == end && restart.next().is_none()).then_some(())
}

// 按清单范围与有序索引定位相关数据块；不枚举或还原其它源的设置值。
fn table(snap: &mut Snapshot, file: &[u8], result: &mut Latest, max_seq: u64) -> Option<()> {
    const MAGIC: &[u8] = b"\x57\xfb\x80\x8b\x24\x75\x47\xdb";
    let footer = file.len().checked_sub(48)?;
    let mut handles = file[footer..].strip_suffix(MAGIC)?;
    let meta = Segment::parse(&mut handles)?;
    let index = Segment::parse(&mut handles)?;
    if handles.iter().any(|&v| v != 0) || meta.end()? > index.offset || index.end()? != footer {
        return None;
    }
    let offsets = index.read(file, footer, snap)?;
    let mut selected = Vec::new();
    let mut past = false;
    let mut end = 0;
    entries(&offsets, snap, |key, mut raw| {
        let (upper, _, _) = internal(key)?;
        let area = Segment::parse(&mut raw)?;
        if !raw.is_empty() || area.offset < end {
            return None;
        }
        end = area.end()?;
        if end > meta.offset {
            return None;
        }
        if !past && upper >= SETTINGS {
            selected.push(area);
            if selected.len() > 128 {
                return None;
            }
        }
        past |= upper > SETTINGS;
        Some(())
    })?;
    if selected.is_empty() {
        return None;
    }
    for area in selected {
        let block = area.read(file, meta.offset, snap)?;
        entries(&block, snap, |key, value| {
            let (user, seq, ty) = internal(key)?;
            if seq > max_seq {
                return None;
            }
            result.consider(user, seq, ty, value)
        })?;
    }
    Some(())
}

fn serial(name: &str) -> Option<u64> {
    if !(6..=18).contains(&name.len()) || !name.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = name.parse::<u64>().ok()?;
    (n > 0 && format!("{n:06}") == name).then_some(n)
}

#[derive(Default, PartialEq)]
struct Files {
    tables: BTreeMap<u64, String>,
    logs: BTreeMap<u64, String>,
}
fn inventory(root: &Path) -> Option<Files> {
    let mut files = Files::default();
    for (i, e) in fs::read_dir(root).ok()?.enumerate() {
        if i >= MAX_FILES {
            return None;
        }
        let f = e.ok()?;
        let name = f.file_name().into_string().ok()?;
        if let Some(prefix) = name.strip_suffix(".log") {
            let n = serial(prefix)?;
            if files.logs.insert(n, name).is_some() {
                return None;
            }
        } else if let Some(prefix) = name
            .strip_suffix(".ldb")
            .or_else(|| name.strip_suffix(".sst"))
        {
            let n = serial(prefix)?;
            if files.tables.insert(n, name).is_some() {
                return None;
            }
        } else if !matches!(name.as_str(), "LOCK" | "CURRENT" | "LOG" | "LOG.old")
            && !name.starts_with("MANIFEST-")
        {
            return None;
        }
    }
    Some(files)
}

pub(super) fn read(custom: &Path) -> Option<Vec<u8>> {
    if custom.file_name()?.to_str()? != "custom-ui" {
        return None;
    }
    let root = custom.join("Local Storage/leveldb");
    if !safe_dir(&root) {
        return None;
    }
    // 不创建 LOCK。用现有句柄的只读共享模式排除正在写入或恢复的旧窗口。
    let (lock, len) = open(&root.join("LOCK"))?;
    if len != 0 {
        return None;
    }
    let mut snap = Snapshot {
        root,
        inputs: vec![lock],
        remaining: 24 * MIB,
        expanded: 32 * MIB,
        steps: 180_000,
    };
    let files = inventory(&snap.root)?;
    let current = snap.read("CURRENT", 64)?;
    let descriptor = std::str::from_utf8(&current).ok()?.strip_suffix('\n')?;
    serial(descriptor.strip_prefix("MANIFEST-")?)?;
    let bytes = snap.read(descriptor, 2 * MIB)?;
    let mut manifest = Manifest::default();
    frames(&bytes, |v| manifest.apply(v, &mut snap))?;
    if !manifest.byte_order {
        return None;
    }
    let base = manifest.log?;
    let last = manifest.last?;
    if base != 0 && !files.logs.contains_key(&base)
        || manifest.previous != 0 && !files.logs.contains_key(&manifest.previous)
    {
        return None;
    }
    let mut result = Latest::default();
    for ((_, n), (len, needed)) in manifest.tables {
        let name = files.tables.get(&n)?;
        if !needed {
            continue;
        }
        let data = snap.read(name, 12 * MIB)?;
        if data.len() != len {
            return None;
        }
        table(&mut snap, &data, &mut result, last)?;
    }
    let mut prior = 0;
    for (&id, name) in &files.logs {
        if id < base && id != manifest.previous {
            continue;
        }
        let bytes = snap.read(name, 16 * MIB)?;
        frames(&bytes, |batch| result.batch(batch, &mut snap, &mut prior))?;
    }
    if inventory(&snap.root)? != files || !safe_dir(&snap.root) {
        return None;
    }
    result.bytes
}

#[cfg(test)]
mod tests;
