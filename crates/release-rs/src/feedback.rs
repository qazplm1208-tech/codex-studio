//! 用户确认后才调用的固定 HTTPS 目标。不接受客户端自定义地址、请求头、登录信息或重定向。
use crate::winhttp::Reply;
use windows_sys::Win32::Networking::WinHttp::WINHTTP_QUERY_CONTENT_TYPE;

pub const HOST: &str = "codex-studio-feedback.infinitenacre257.chatgpt.site";
const ERROR: &str = "没有收到反馈服务的有效确认。";
const CAP: usize = 8192;
#[derive(Clone, Copy)]
pub enum Action {
    Send,
    Lookup,
    Result,
}
impl Action {
    pub fn path(self) -> &'static str {
        match self {
            Self::Send => "/api/feedback",
            Self::Lookup => "/api/status",
            Self::Result => "/api/result",
        }
    }
}

pub fn post(action: Action, data: &[u8]) -> Result<(u16, Vec<u8>), String> {
    if data.is_empty() || data.len() > 24576 {
        return Err("请缩短反馈内容。".into());
    }
    let reply =
        Reply::post(HOST, action.path(), "CodexStudio-Feedback/1", data).map_err(|_| ERROR)?;
    let status = reply.status().map_err(|_| ERROR)?;
    if !(200..300).contains(&status) {
        return Ok((status, vec![]));
    }
    if !reply
        .header(WINHTTP_QUERY_CONTENT_TYPE)
        .map_err(|_| ERROR)?
        .is_some_and(|v| {
            v.split(';')
                .next()
                .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"))
        })
        || reply
            .length()
            .map_err(|_| ERROR)?
            .is_some_and(|n| n > CAP as u64)
    {
        return Err(ERROR.into());
    }
    let mut body = Vec::new();
    let mut chunk = [0u8; 2048];
    loop {
        let n = reply.read_chunk(&mut chunk).map_err(|_| ERROR)?;
        if n == 0 {
            break;
        }
        if body.len() + n > CAP {
            return Err(ERROR.into());
        }
        body.extend_from_slice(&chunk[..n]);
    }
    Ok((status, body))
}
