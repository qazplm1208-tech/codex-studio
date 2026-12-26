//! 短事务开始前先让同一归档的 Rust 服务排队，避免 SQLite 默认退避下一个窗口
//! 连续抢先写、其他窗口长期等待。互斥量不替代数据库锁，仍兼容同时运行的旧版进程。
use crate::util::{Error, Result, hash};
use std::path::Path;
use std::ptr::null;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0},
    System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
};

pub struct Gate(HANDLE);

pub struct Lease<'a>(&'a Gate);

impl Gate {
    pub fn open(home: &Path) -> Self {
        let folder = home
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('/', "\\")
            .to_lowercase();
        let name = format!("Local\\CodexStudio.Archive.{}", hash(folder));
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // 名称使用目录摘要，互斥量仅存在于当前登录会话。受限环境不允许创建时
        // 仍由 SQLite 自己的事务和锁保证正确性。
        Self(unsafe { CreateMutexW(null(), 0, wide.as_ptr()) })
    }
    pub fn enter(&self) -> Result<Lease<'_>> {
        self.wait(1200)
    }
    pub fn try_enter(&self) -> Option<Lease<'_>> {
        self.wait(0).ok()
    }
    fn wait(&self, millis: u32) -> Result<Lease<'_>> {
        if self.0.is_null() {
            return Ok(Lease(self));
        }
        // WAIT_ABANDONED 表示前一个进程意外退出，本线程已经获得互斥量。
        // 下一次 BEGIN IMMEDIATE 的日志恢复与数据校验仍由 SQLite 执行。
        match unsafe { WaitForSingleObject(self.0, millis) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Lease(self)),
            _ => Err(Error("其他窗口仍在写入归档，本轮保留完整原文")),
        }
    }
}
impl Drop for Lease<'_> {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // 只在原同步线程释放成功取得的互斥量，借用确保句柄仍有效。
            unsafe {
                ReleaseMutex(self.0.0);
            }
        }
    }
}
impl Drop for Gate {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}
