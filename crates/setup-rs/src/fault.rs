//! 错误信息保持原向导的退出码。对外只给受控阶段、系统代码和简短的处理建议。
use std::{fmt, io};

pub type Result<T> = std::result::Result<T, Fault>;

#[derive(Debug)]
pub struct Fault {
    pub code: i32,
    pub message: String,
    pub phase: &'static str,
    pub status: Option<u32>,
    pub transient: bool,
}

impl Fault {
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            phase: "",
            status: None,
            transient: false,
        }
    }

    pub fn official(phase: &'static str, message: impl Into<String>) -> Self {
        Self::new(10, message).at(phase)
    }

    pub fn at(mut self, phase: &'static str) -> Self {
        self.phase = phase;
        self
    }

    pub fn with(mut self, status: u32) -> Self {
        self.status = Some(status);
        self
    }

    pub fn retry(mut self) -> Self {
        self.transient = true;
        self
    }

    pub fn io(code: i32, phase: &'static str, error: io::Error) -> Self {
        let n = error.raw_os_error();
        let cause = match n {
            Some(32 | 33 | 1224) => "文件仍被其他程序占用，请关闭正在使用该文件的窗口后再试。",
            Some(39 | 112 | 1295) => "磁盘空间或磁盘配额不足，请核对安装盘和缓存盘。",
            Some(80 | 183) => "已有同名文件，已停止以保护原文件。",
            Some(2 | 3) => "所需文件或目录不存在，请检查系统保护记录。",
            Some(23 | 1392) => "磁盘读取或校验失败，请检查磁盘和文件。",
            Some(123 | 267) => "路径或目录无效，请改用本地目录。",
            Some(225 | 226) => "Windows 安全防护已阻止文件访问。请查看保护历史，勿关闭防护。",
            Some(206) => "路径过长，请改用更短的本地安装位置。",
            Some(5) => "文件或目录访问被拒绝，请检查当前用户的访问权限。",
            _ if error.kind() == io::ErrorKind::UnexpectedEof => "读取到的文件数据不完整，已停止。",
            _ => "文件读写失败，请根据错误阶段和系统代码排查。",
        };
        let mut out = Self::new(code, cause).at(phase);
        out.status = n.map(|n| {
            if n > 0 {
                0x80070000 | n as u32 & 0xffff
            } else {
                n as u32
            }
        });
        if out.status.is_none() && error.kind() == io::ErrorKind::UnexpectedEof {
            out.status = Some(0x80070026);
        }
        out.transient = matches!(n, Some(5 | 32 | 33 | 1224));
        out
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)?;
        if !self.phase.is_empty() || self.status.is_some() {
            write!(
                f,
                " [{}{}",
                self.phase,
                if self.phase.is_empty() || self.status.is_none() {
                    ""
                } else {
                    " · "
                }
            )?;
            if let Some(hr) = self.status {
                write!(f, "0x{hr:08X}")?;
            }
            write!(f, "]")?;
        }
        Ok(())
    }
}

impl std::error::Error for Fault {}

pub fn check(valid: bool, code: i32, message: &'static str) -> Result<()> {
    if valid {
        Ok(())
    } else {
        Err(Fault::new(code, message))
    }
}

pub trait IoResult<T> {
    fn stage(self, code: i32, operation: &'static str) -> Result<T>;
}

impl<T> IoResult<T> for io::Result<T> {
    fn stage(self, code: i32, operation: &'static str) -> Result<T> {
        self.map_err(|why| Fault::io(code, operation, why))
    }
}

pub fn retry_io<T>(mut call: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for n in 0..=5 {
        match call() {
            Err(e) if n < 5 && matches!(e.raw_os_error(), Some(5 | 32 | 33 | 1224)) => {
                std::thread::sleep(std::time::Duration::from_millis(140 << n));
            }
            other => return other,
        }
    }
    unreachable!()
}
