//! 只能通过系统另存窗口选择新建的本机 Markdown，不接受页面传入的文件路径。
use crate::{Res, V, guard, id, json, wide};
use std::{
    ffi::OsString,
    fs,
    io::Write,
    os::windows::ffi::OsStringExt,
    path::{Component, Path, PathBuf, Prefix},
};
use windows_sys::Win32::{
    Storage::FileSystem::{GetDriveTypeW, MoveFileW},
    System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE},
    UI::Controls::Dialogs::*,
};
const FAIL: &str = "无法写入本机 Markdown 文件，请另选一个新文件名。";
fn choose() -> Res<Option<PathBuf>> {
    let mut buffer = vec![0u16; 32768];
    let suggested = wide("Codex Studio 反馈.md");
    buffer[..suggested.len()].copy_from_slice(&suggested);
    let caption = wide("将预览另存为本机 Markdown");
    let filter = wide("Markdown 文件\0*.md\0");
    let extension = wide("md");
    let mut dlg = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        nFilterIndex: 1,
        lpstrTitle: caption.as_ptr(),
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        lpstrFilter: filter.as_ptr(),
        lpstrDefExt: extension.as_ptr(),
        Flags: OFN_EXPLORER
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_HIDEREADONLY
            | OFN_NODEREFERENCELINKS,
        ..Default::default()
    };
    if unsafe { GetSaveFileNameW(&mut dlg) } == 0 {
        return if unsafe { CommDlgExtendedError() } == 0 {
            Ok(None)
        } else {
            Err("无法打开另存窗口。".into())
        };
    }
    let n = buffer.iter().position(|v| *v == 0).ok_or(FAIL)?;
    Ok(Some(PathBuf::from(OsString::from_wide(&buffer[..n]))))
}
pub(super) fn write(path: &Path, markdown: &str) -> Res<()> {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return Err(FAIL.into());
    };
    let (Prefix::Disk(drive) | Prefix::VerbatimDisk(drive)) = prefix.kind() else {
        return Err(FAIL.into());
    };
    if !matches!(
        unsafe { GetDriveTypeW(wide(format!("{}:\\", drive as char)).as_ptr()) },
        DRIVE_FIXED | DRIVE_REMOVABLE
    ) || parts.next() != Some(Component::RootDir)
        || parts
            .any(|v| !matches!(v,Component::Normal(part)if !part.to_string_lossy().contains(':')))
        || !path
            .extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("md"))
        || path.exists()
    {
        return Err(FAIL.into());
    }
    let dir = path.parent().ok_or(FAIL)?;
    guard(dir)?;
    let tmp = dir.join(format!(".studio-md-{}.tmp", id()));
    let mut file = fs::File::create_new(&tmp).map_err(|_| FAIL)?;
    let result = file
        .write_all(markdown.as_bytes())
        .and_then(|_| file.sync_all());
    drop(file);
    if result.is_err() || unsafe { MoveFileW(wide(&tmp).as_ptr(), wide(path).as_ptr()) } == 0 {
        let _ = fs::remove_file(&tmp);
        return Err(FAIL.into());
    }
    Ok(())
}
pub(super) fn save(markdown: &str) -> Res<V> {
    let Some(path) = choose()? else {
        return Ok(json!({"cancelled":true,"notice":"已取消导出，未发送反馈。"}));
    };
    write(&path, markdown)?;
    Ok(json!({"exported":true,"notice":"已保存本机 Markdown，未发送反馈。"}))
}
