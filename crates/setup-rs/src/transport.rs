//! 固定 OpenAI 官方地址，使用 Windows 原生代理配置、系统 TLS 和匿名 GET/HEAD。
//! 不允许跳转、账号、Cookie 或外部自定义 URL。分段失败只能在同一版本下重试。
use crate::{
    fault::{Fault, IoResult, Result},
    files::{self, wide},
    package::LIMIT,
};
use std::{
    ffi::c_void,
    fs::File,
    io::{Seek, SeekFrom, Write},
    path::Path,
    ptr,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::GetLastError, Networking::WinHttp::*};

const SERVER: &str = "persistent.oaistatic.com";
const URI: &str = "/codex-app-prod/ChatGPT-x64.msix";
const PHASE: &str = "接收官方包数据";
const PIECE: u64 = 8 * 1024 * 1024;
const NO_RANGES: &str = "完整重读官方包";

#[derive(Clone, Debug)]
pub struct Remote {
    pub size: u64,
    pub tag: String,
    pub ranges: bool,
}

pub fn valid_etag(s: &str) -> bool {
    s.len() >= 3
        && s.len() < 256
        && s.starts_with('"')
        && s.ends_with('"')
        && s.as_bytes()[1..s.len() - 1]
            .iter()
            .all(|b| *b >= 0x21 && *b <= 0x7e && *b != b'"')
}

fn last_error(phase: &'static str) -> Fault {
    let n = unsafe { GetLastError() };
    let text = match n {
        12002 => "连接官方服务器超时，请检查网络和 Windows 系统代理。",
        12007 => "无法解析 OpenAI 官方原包地址，请检查网络。",
        12175 | 12037 | 12038 | 12045 | 12057 => {
            "HTTPS 证书校验失败，请检查系统时间和证书信任状态。"
        }
        12029 | 12030 | 12031 => "与官方服务器的连接中断，请检查网络或系统代理。",
        _ => "未能通过 Windows 网络服务取得官方原包。",
    };
    let err = Fault::official(phase, text).with(0x80070000 | n);
    if matches!(n, 12002 | 12007 | 12029 | 12030 | 12031 | 12032 | 12152) {
        err.retry()
    } else {
        err
    }
}

struct Internet(*mut c_void);
impl Internet {
    fn new(ptr: *mut c_void, phase: &'static str) -> Result<Self> {
        if ptr.is_null() {
            Err(last_error(phase))
        } else {
            Ok(Self(ptr))
        }
    }
}

impl Drop for Internet {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

struct Client {
    // 按字段顺序释放。必须先关闭连接，再关闭会话。
    connection: Internet,
    _session: Internet,
}

fn option(handle: &Internet, name: u32, v: u32) -> Result<()> {
    let ok = unsafe { WinHttpSetOption(handle.0, name, ptr::from_ref(&v).cast(), 4) };
    if ok == 0 {
        return Err(last_error("配置官方源网络请求"));
    }
    Ok(())
}

impl Client {
    fn new() -> Result<Self> {
        let session = Internet::new(
            unsafe {
                WinHttpOpen(
                    wide("CodexStudio-Official-X64/2").as_ptr(),
                    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                    ptr::null(),
                    ptr::null(),
                    0,
                )
            },
            "创建匿名下载会话",
        )?;
        let connection = Internet::new(
            unsafe { WinHttpConnect(session.0, wide(SERVER).as_ptr(), 443, 0) },
            "连接官方服务器",
        )?;
        Ok(Self {
            connection,
            _session: session,
        })
    }

    fn send(&self, verb: &str, extra: &str, timeout: i32, phase: &'static str) -> Result<Internet> {
        let req = Internet::new(
            unsafe {
                WinHttpOpenRequest(
                    self.connection.0,
                    wide(verb).as_ptr(),
                    wide(URI).as_ptr(),
                    ptr::null(),
                    ptr::null(),
                    ptr::null(),
                    WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH,
                )
            },
            phase,
        )?;
        option(
            &req,
            WINHTTP_OPTION_DISABLE_FEATURE,
            WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_COOKIES,
        )?;
        option(
            &req,
            WINHTTP_OPTION_AUTOLOGON_POLICY,
            WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
        )?;
        let headers = wide(format!(
            "Accept-Encoding: identity\r\nCache-Control: no-cache, no-store\r\n{extra}"
        ));
        if unsafe {
            WinHttpSetTimeouts(req.0, timeout, timeout, timeout, timeout) == 0
                || WinHttpSendRequest(
                    req.0,
                    headers.as_ptr(),
                    (headers.len() - 1) as u32,
                    ptr::null(),
                    0,
                    0,
                    0,
                ) == 0
                || WinHttpReceiveResponse(req.0, ptr::null_mut()) == 0
        } {
            return Err(last_error(phase));
        }
        Ok(req)
    }
}

fn header(req: &Internet, field: u32) -> Result<Option<String>> {
    let mut buf = [0u16; 1024];
    let mut len = (buf.len() * 2) as u32;
    if unsafe {
        WinHttpQueryHeaders(
            req.0,
            field,
            ptr::null(),
            buf.as_mut_ptr().cast(),
            &mut len,
            ptr::null_mut(),
        )
    } == 0
    {
        if unsafe { GetLastError() } == ERROR_WINHTTP_HEADER_NOT_FOUND {
            return Ok(None);
        }
        return Err(last_error("读取官方源响应头"));
    }
    let units = len as usize / 2;
    if units > buf.len() {
        return Err(Fault::official(PHASE, "响应头长度异常。"));
    }
    String::from_utf16(&buf[..units])
        .map(|s| Some(s.trim().to_owned()))
        .map_err(|_| Fault::official(PHASE, "无法识别响应头。"))
}

fn status(req: &Internet, phase: &'static str) -> Result<u16> {
    let code = header(req, WINHTTP_QUERY_STATUS_CODE)?
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| Fault::official(phase, "服务器未返回有效的状态码。"))?;
    match code {
        200 | 206 => Ok(code),
        300..=399 => Err(Fault::official(
            phase,
            "官方地址发生跳转，已停止以防来源改变。",
        )),
        412 => Err(Fault::official(phase, "下载期间官方原包已更新，请重试。")),
        408 | 500 | 502 | 503 | 504 => {
            Err(Fault::official(phase, format!("官方源暂未正常响应，HTTP {code}。")).retry())
        }
        _ => Err(Fault::official(
            phase,
            format!("官方源拒绝了请求，HTTP {code}。"),
        )),
    }
}

fn metadata(req: &Internet, phase: &'static str) -> Result<(u64, String)> {
    let len = header(req, WINHTTP_QUERY_CONTENT_LENGTH)?
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|n| *n > 0 && *n < LIMIT)
        .ok_or_else(|| Fault::official(phase, "官方原包长度无效。"))?;
    let tag = header(req, WINHTTP_QUERY_ETAG)?
        .filter(|s| valid_etag(s))
        .ok_or_else(|| Fault::official(phase, "缺少有效的官方文件标记。"))?;
    if header(req, WINHTTP_QUERY_CONTENT_ENCODING)?
        .is_some_and(|s| !s.eq_ignore_ascii_case("identity"))
    {
        return Err(Fault::official(phase, "原包传输编码不符合要求。"));
    }
    Ok((len, tag))
}

fn probe() -> Result<Remote> {
    let phase = "在线确认版本";
    let client = Client::new()?;
    let req = client.send("HEAD", "", 16000, phase)?;
    if status(&req, phase)? != 200 {
        return Err(Fault::official(phase, "无法核对官方文件元数据。"));
    }
    let (size, tag) = metadata(&req, phase)?;
    let ranges =
        header(&req, WINHTTP_QUERY_ACCEPT_RANGES)?.is_some_and(|s| s.eq_ignore_ascii_case("bytes"));
    Ok(Remote { size, tag, ranges })
}

pub fn head() -> Result<Remote> {
    for n in 0..=2 {
        match probe() {
            Err(e) if e.transient && n < 2 => thread::sleep(Duration::from_millis(600 * (1 + n))),
            other => return other,
        }
    }
    unreachable!()
}

fn read(req: &Internet, output: &mut [u8], phase: &'static str) -> Result<usize> {
    let mut bytes = 0;
    if unsafe {
        WinHttpReadData(
            req.0,
            output.as_mut_ptr().cast(),
            output.len() as u32,
            &mut bytes,
        )
    } == 0
    {
        return Err(last_error(phase));
    }
    if bytes as usize > output.len() {
        return Err(Fault::official(phase, "原包数据长度超出预期。"));
    }
    Ok(bytes as usize)
}

struct Transfer<'a> {
    remote: &'a Remote,
    output: Mutex<File>,
    started: Instant,
    cancelled: AtomicBool,
}

impl Transfer<'_> {
    fn segment(&self, client: &Client, start: u64, end: u64, partial: bool) -> Result<()> {
        let mut cursor = start;
        let mut buf = vec![0u8; 256 * 1024];
        let phase = if partial { PHASE } else { NO_RANGES };
        let mut retry = || -> Result<()> {
            if self.started.elapsed() >= Duration::from_secs(28 * 60) {
                return Err(Fault::official(phase, "官方安装包下载超时。"));
            }
            if !partial {
                cursor = start;
            }
            let mut headers = format!("If-Match: {}\r\n", self.remote.tag);
            if partial {
                headers.push_str(&format!("Range: bytes={cursor}-{end}\r\n"));
            }
            let req = client.send("GET", &headers, 45000, phase)?;
            let code = status(&req, phase)?;
            let (size, tag) = metadata(&req, phase)?;
            if tag != self.remote.tag {
                return Err(Fault::official(
                    phase,
                    "下载期间官方文件标记发生变化，请稍后重试。",
                ));
            }
            if partial {
                if code == 200 && size == self.remote.size {
                    return Err(Fault::official(NO_RANGES, "当前网络不支持分段下载。"));
                }
                let expected = format!("bytes {cursor}-{end}/{}", self.remote.size);
                if code != 206
                    || header(&req, WINHTTP_QUERY_CONTENT_RANGE)?.as_deref()
                        != Some(expected.as_str())
                {
                    return Err(Fault::official(PHASE, "服务器返回的分段范围不正确。"));
                }
            } else if code != 200 {
                return Err(Fault::official(phase, "完整下载请求返回了意料之外的分段。"));
            }
            if size != end - cursor + 1 {
                return Err(Fault::official(phase, "服务器返回的原包长度不匹配。"));
            }
            while cursor <= end {
                if self.cancelled.load(Ordering::Relaxed) {
                    return Ok(());
                }
                if self.started.elapsed() >= Duration::from_secs(28 * 60) {
                    return Err(Fault::official(phase, "官方安装包下载超时。"));
                }
                let limit = buf.len().min((end - cursor + 1) as usize);
                let n = read(&req, &mut buf[..limit], phase)?;
                if n == 0 {
                    return Err(Fault::official(phase, "原包数据传输提前结束。").retry());
                }
                let mut file = self
                    .output
                    .lock()
                    .map_err(|_| Fault::official(phase, "原包写入中断。"))?;
                file.seek(SeekFrom::Start(cursor))
                    .stage(10, "定位下载文件")?;
                file.write_all(&buf[..n]).stage(10, "写入下载文件")?;
                cursor += n as u64;
            }
            Ok(())
        };
        for n in 0..5 {
            if self.cancelled.load(Ordering::Relaxed) {
                return Ok(());
            }
            match retry() {
                Err(e) if e.transient && e.phase == phase && n < 4 => {
                    thread::sleep(Duration::from_millis(400 * (n + 1)))
                }
                result => return result,
            }
        }
        unreachable!()
    }

    fn segments(&self) -> Result<()> {
        let pieces = self.remote.size.div_ceil(PIECE) as usize;
        let next = AtomicUsize::new(0);
        let mut errors = Vec::new();
        thread::scope(|scope| {
            let mut children = Vec::new();
            for _ in 0..6.min(pieces) {
                children.push(scope.spawn(|| -> Result<()> {
                    let client = Client::new()?;
                    loop {
                        if self.cancelled.load(Ordering::Relaxed) {
                            break;
                        }
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= pieces {
                            break;
                        }
                        let from = i as u64 * PIECE;
                        let to = (from + PIECE).min(self.remote.size) - 1;
                        if let Err(e) = self.segment(&client, from, to, true) {
                            self.cancelled.store(true, Ordering::Relaxed);
                            return Err(e);
                        }
                    }
                    Ok(())
                }));
            }
            for child in children {
                match child.join() {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => errors.push(e),
                    Err(_) => errors.push(Fault::official(PHASE, "下载线程未完整结束。")),
                }
            }
        });
        if errors.is_empty() {
            return Ok(());
        }
        if let Some(err) = errors
            .into_iter()
            .find(|e| e.phase != NO_RANGES && !(e.phase == PHASE && e.transient))
        {
            return Err(err);
        }
        // 只对明确不支持分段或可重试的传输中断进行一次完整重读，绝不沿用分段残片。
        self.cancelled.store(false, Ordering::Relaxed);
        self.segment(&Client::new()?, 0, self.remote.size - 1, false)
    }
}

pub fn download(remote: &Remote, pending: &Path) -> Result<()> {
    if !valid_etag(&remote.tag) || remote.size == 0 || remote.size >= LIMIT {
        return Err(Fault::official(PHASE, "下载元数据无效。"));
    }
    let phase = "创建下载文件";
    if files::capacity(pending)? <= remote.size + 128 * 1024 * 1024 {
        return Err(Fault::official(phase, "下载盘空间不足。"));
    }
    let file = files::open_new(pending).stage(10, phase)?;
    file.set_len(remote.size).stage(10, phase)?;
    let t = Transfer {
        remote,
        output: Mutex::new(file),
        started: Instant::now(),
        cancelled: AtomicBool::new(false),
    };
    if remote.ranges {
        t.segments()?;
    } else {
        t.segment(&Client::new()?, 0, remote.size - 1, false)?;
    }
    t.output
        .into_inner()
        .map_err(|_| Fault::official(phase, "下载文件未完整写入。"))?
        .sync_all()
        .stage(10, "提交下载文件")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_etag() {
        assert!(valid_etag("\"0x8DF614B1C6697CB\""));
        for bad in ["", "\"\"", "W/\"tag\"", "\"error\n\"", "\"tag\" ", "abc"] {
            assert!(!valid_etag(bad));
        }
    }

    #[test]
    #[ignore = "只对固定 HTTPS 官方原包做匿名 HEAD，不下载文件"]
    fn metadata_only() {
        let meta = head().unwrap();
        println!(
            "原生网络栈已核对官方源，字节 {}，支持分段 {}",
            meta.size, meta.ranges
        );
    }
}
