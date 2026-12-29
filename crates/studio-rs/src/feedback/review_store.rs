// 官方与备用引擎、Studio 宿主共用同一份格式。记录按天、按内置工具聚合，
// 没有线程号、调用号、用户内容、参数、路径、工具输出或可填写文字的字段。
// 任何存储失败只影响可选统计，不能改变实际工具的执行结果。
use chrono::{Local, NaiveDate};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};
use uuid::Uuid;

// 索引是 v1 固定格式的一部分，不得复用或重排。
pub(crate) const TOOLS: &[&str] = &[
    "exec_command", "write_stdin", "apply_patch", "studio_read",
    "live_compact_context", "studio_background", "studio_swarm", "view_image",
];
pub(crate) const ISSUES: &[&str] = &[
    "useful", "slow", "too_long", "incomplete", "inaccurate",
    "confusing", "failed", "false_block", "missed_block",
];
pub(crate) const IMPROVE: &[&str] = &[
    "keep", "faster", "trim", "more_context", "precision",
    "simplify", "explain", "stability", "boundary",
];
pub(crate) const DAYS: usize = 30;
const LIMIT: u64 = 512 * 1024;
const DATA: &str = "totals.json";
const MAX_CALLS: u32 = 10_000_000;
const INVALID: &str = "工具评价记录异常，已停止读写这份统计。";
const BUSY: &str = "工具评价统计暂时不可用，请稍后重试。";
const UNSAFE: &str = "无法核实工具评价目录或文件的归属，已保留原件。";
type Checked<T> = Result<T, &'static str>;

#[derive(Debug)]
pub(crate) struct Ticket {
    epoch: Uuid,
    date: NaiveDate,
    tool: u8,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Daily {
    pub(crate) date: NaiveDate,
    pub(crate) tool: u8,
    pub(crate) calls: u32,
    pub(crate) failed: u32,
    pub(crate) slow: u32,
    pub(crate) scores: [u32; 5],
    pub(crate) pairs: [[u32; IMPROVE.len()]; ISSUES.len()],
}

impl Daily {
    fn empty(date: NaiveDate, tool: u8) -> Self {
        Self {
            date, tool, calls: 0, failed: 0, slow: 0, scores: [0; 5],
            pairs: [[0; IMPROVE.len()]; ISSUES.len()],
        }
    }
    pub(crate) fn rated(&self) -> u64 {
        self.scores.iter().map(|&n| u64::from(n)).sum()
    }
    fn valid(&self) -> bool {
        let votes = self.rated();
        usize::from(self.tool) < TOOLS.len() && (1..=MAX_CALLS).contains(&self.calls)
            && self.failed <= self.calls && self.slow <= self.calls && votes <= u64::from(self.calls)
            && votes == self.pairs.iter().flatten().map(|&n| u64::from(n)).sum::<u64>()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Book {
    v: u8,
    epoch: Uuid,
    rows: Vec<Daily>,
}

impl Book {
    fn new() -> Self {
        Self { v: 1, epoch: Uuid::new_v4(), rows: Vec::new() }
    }
    fn validate(&self) -> Checked<()> {
        let mut keys = BTreeSet::new();
        if self.v != 1 || self.epoch.is_nil() || self.rows.len() > TOOLS.len() * DAYS
            || self.rows.iter().any(|x| !x.valid() || !keys.insert((x.date,x.tool)))
        {
            return Err(INVALID);
        }
        Ok(())
    }
    fn retain(&mut self, today: NaiveDate) {
        self.rows.retain(|r| (0..DAYS as i64).contains(&today.signed_duration_since(r.date).num_days()));
    }
}

// 先检查每级目录。遇到链接、短暂不可读或已有的同名普通文件时不做自修复。
fn ordinary(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 { return false; }
    }
    !meta.file_type().is_symlink()
}

fn directory(home: &Path, create: bool) -> Checked<Option<PathBuf>> {
    if !home.is_absolute() || !home.ends_with("live-compact")
        || home.components().any(|p| matches!(p, Component::ParentDir))
    {
        return Err(UNSAFE);
    }
    let dir = home.join("tool-reviews-v1");
    for p in dir.ancestors().collect::<Vec<_>>().into_iter().rev() {
        match fs::symlink_metadata(p) {
            Ok(m) if m.is_dir() && ordinary(&m) => (),
            Err(e) if e.kind() == ErrorKind::NotFound && !create => return Ok(None),
            Err(e) if e.kind() == ErrorKind::NotFound && p == dir => {
                if let Err(err) = fs::create_dir(p) && err.kind() != ErrorKind::AlreadyExists {
                    return Err(BUSY);
                }
                let m = fs::symlink_metadata(p).map_err(|_| UNSAFE)?;
                if !m.is_dir() || !ordinary(&m) { return Err(UNSAFE); }
            }
            _ => return Err(UNSAFE),
        }
    }
    Ok(Some(dir))
}

fn opened(path: &Path, for_lock: bool) -> Checked<Option<File>> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() && ordinary(&m) => (),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if !for_lock { return Ok(None); }
        }
        _ => return Err(UNSAFE),
    }
    let mut mode = OpenOptions::new();
    mode.read(true).write(for_lock).create(for_lock);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::*;
        mode.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        if for_lock { mode.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE); }
    }
    let handle = mode.open(path).map_err(|_| BUSY)?;
    let meta = handle.metadata().map_err(|_| UNSAFE)?;
    if !ordinary(&meta) || !meta.is_file() { return Err(UNSAFE); }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::*;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // 仅取当前只读数据句柄或锁句柄的链接数，不跟随另一个名字。
        if unsafe { GetFileInformationByHandle(handle.as_raw_handle(), &mut info) } == 0
            || info.nNumberOfLinks != 1 { return Err(UNSAFE); }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 { return Err(UNSAFE); }
    }
    Ok(Some(handle))
}

fn lock(dir: &Path) -> Checked<File> {
    let lock = opened(&dir.join("writer.lock"), true)?.ok_or(BUSY)?;
    let start = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(std::fs::TryLockError::WouldBlock) if start.elapsed() < Duration::from_millis(35) => {
                std::thread::sleep(Duration::from_millis(1));
            }
            _ => return Err(BUSY),
        }
    }
}

fn load(dir: &Path) -> Checked<Book> {
    let Some(file) = opened(&dir.join(DATA), false)? else { return Ok(Book::new()) };
    if file.metadata().map_err(|_| BUSY)?.len() > LIMIT { return Err(INVALID); }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes).map_err(|_| BUSY)?;
    if bytes.len() as u64 > LIMIT { return Err(INVALID); }
    let mut book: Book = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    book.validate()?;
    book.retain(Local::now().date_naive());
    Ok(book)
}

fn save(dir: &Path, book: &Book) -> Checked<()> {
    book.validate()?;
    let bytes = serde_json::to_vec(book).map_err(|_| INVALID)?;
    if bytes.len() as u64 > LIMIT { return Err(INVALID); }
    let mut tmp = tempfile::Builder::new().prefix(".review-").tempfile_in(dir).map_err(|_| BUSY)?;
    tmp.write_all(&bytes).map_err(|_| BUSY)?;
    tmp.flush().map_err(|_| BUSY)?;
    // 同卷原子替换。未通过核对时只回收本次临时文件，不覆盖旧报表。
    let target = dir.join(DATA);
    drop(opened(&target, false)?);
    tmp.persist(&target).map_err(|_| BUSY)?;
    Ok(())
}

fn edit<T>(home: &Path, create: bool, change: impl FnOnce(&mut Book) -> Checked<T>) -> Checked<T> {
    let dir = directory(home, create)?.ok_or(BUSY)?;
    let _lock = lock(&dir)?;
    let mut book = load(&dir)?;
    let answer = change(&mut book)?;
    save(&dir, &book)?;
    Ok(answer)
}

// 只存计数。单次票据由实际工具完成后生成，仅在当前引擎内存中使用。
pub(crate) fn record_if(
    home: &Path, tool: &str, failed: bool, slow: bool, ready: impl FnOnce() -> bool,
) -> Option<Ticket> {
    let tool = u8::try_from(TOOLS.iter().position(|s| *s == tool)?).ok()?;
    edit(home, true, |book| {
        if !ready() { return Err(BUSY); }
        let date = Local::now().date_naive();
        let index = if let Some(i) = book.rows.iter().position(|r| r.date == date && r.tool == tool) {
            i
        } else {
            book.retain(date);
            book.rows.push(Daily::empty(date,tool));
            book.rows.len() - 1
        };
        let row = &mut book.rows[index];
        if row.calls >= MAX_CALLS { return Err(BUSY); }
        row.calls += 1;
        row.failed += u32::from(failed);
        row.slow += u32::from(slow);
        Ok(Ticket { epoch: book.epoch, date, tool })
    }).ok()
}

pub(crate) fn rate_if(
    home: &Path, ticket: Ticket, score: u8, issue: &str, improve: &str, ready: impl FnOnce() -> bool,
) -> bool {
    let Some(i) = ISSUES.iter().position(|s| *s == issue) else { return false };
    let Some(j) = IMPROVE.iter().position(|s| *s == improve) else { return false };
    if !(1..=5).contains(&score) { return false; }
    edit(home, false, |book| {
        if !ready() || book.epoch != ticket.epoch { return Err(INVALID); }
        let row = book.rows.iter_mut().find(|r| r.tool == ticket.tool && r.date == ticket.date)
            .ok_or(INVALID)?;
        if row.rated() >= u64::from(row.calls) { return Err(INVALID); }
        row.scores[usize::from(score-1)] += 1;
        row.pairs[i][j] += 1;
        Ok(())
    }).is_ok()
}

pub(crate) fn snapshot(home: &Path) -> Checked<Vec<Daily>> {
    let Some(dir) = directory(home, false)? else { return Ok(Vec::new()) };
    let _lock = lock(&dir)?;
    Ok(load(&dir)?.rows)
}

// 清空时轮换本地批次，旧任务不能用尚未提交的评价复活旧数据。
pub(crate) fn clear(home: &Path) -> Checked<()> {
    let Some(dir) = directory(home, false)? else { return Ok(()) };
    let _lock = lock(&dir)?;
    drop(opened(&dir.join(DATA), false)?);
    save(&dir, &Book::new())
}

pub(crate) fn invalidate(home: &Path) -> Checked<()> {
    if directory(home, false)?.is_none() { return Ok(()); }
    edit(home, false, |book| {
        book.epoch = Uuid::new_v4();
        Ok(())
    })
}
