//! 同步 WinHTTP 只处理一个 HTTPS 请求。来源检查和每一次跳转交给上层。
//! 窗口和应用工作线程只调用固定目标，不传递 Cookie、环境令牌、自动认证或自定义证书。
use std::{ffi::c_void, ptr};
use windows_sys::Win32::{Foundation::GetLastError, Networking::WinHttp::*};

// 将 Windows 会话策略放在同一处，匿名请求与离线协议回归引用同一组值。
pub(crate) const SYSTEM_PROXY: u32 = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
pub(crate) const DISABLE: u32 =
    WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_COOKIES;
pub(crate) const AUTOLOGON: u32 = WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH;
pub(crate) const REQUEST_FLAGS: u32 =
    WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH | WINHTTP_FLAG_ESCAPE_DISABLE;

#[derive(Debug)]
pub(crate) struct NetworkError(pub(crate) u32);

type Result<T> = std::result::Result<T, NetworkError>;

fn last() -> NetworkError {
    NetworkError(unsafe { GetLastError() })
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

struct Handle(*mut c_void);
impl Handle {
    fn wrap(ptr: *mut c_void) -> Result<Self> {
        if ptr.is_null() {
            Err(last())
        } else {
            Ok(Self(ptr))
        }
    }

    fn set(&self, option: u32, value: u32) -> Result<()> {
        if unsafe { WinHttpSetOption(self.0, option, ptr::from_ref(&value).cast(), 4) } == 0 {
            return Err(last());
        }
        Ok(())
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

pub(crate) struct Reply {
    request: Handle,
    _connection: Handle,
    _session: Handle,
}

impl Reply {
    pub(crate) fn query(
        host: &str,
        object: &str,
        agent: &str,
        headers: &str,
        timeout: i32,
    ) -> Result<Self> {
        Self::request(host, object, agent, headers, timeout, None)
    }

    pub(crate) fn post(host: &str, object: &str, agent: &str, data: &[u8]) -> Result<Self> {
        Self::request(
            host,
            object,
            agent,
            "Content-Type: application/json; charset=utf-8\r\nAccept: application/json\r\nX-Studio-Action: 1\r\n",
            6500,
            Some(data),
        )
    }
    fn request(
        host: &str,
        object: &str,
        agent: &str,
        headers: &str,
        timeout: i32,
        body: Option<&[u8]>,
    ) -> Result<Self> {
        let method = if body.is_some() { "POST" } else { "GET" };
        let len = body.map_or(0, |bytes| bytes.len()) as u32;
        let session = Handle::wrap(unsafe {
            WinHttpOpen(
                wide(agent).as_ptr(),
                SYSTEM_PROXY,
                ptr::null(),
                ptr::null(),
                0,
            )
        })?;
        let connection =
            Handle::wrap(unsafe { WinHttpConnect(session.0, wide(host).as_ptr(), 443, 0) })?;
        let request = Handle::wrap(unsafe {
            WinHttpOpenRequest(
                connection.0,
                wide(method).as_ptr(),
                wide(object).as_ptr(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                REQUEST_FLAGS,
            )
        })?;
        request.set(WINHTTP_OPTION_DISABLE_FEATURE, DISABLE)?;
        request.set(WINHTTP_OPTION_AUTOLOGON_POLICY, AUTOLOGON)?;
        let extra = wide(&format!(
            "Accept-Encoding: identity\r\nCache-Control: no-cache, no-store\r\n{headers}"
        ));
        if unsafe {
            WinHttpSetTimeouts(request.0, timeout, timeout, timeout, timeout) == 0
                || WinHttpSendRequest(
                    request.0,
                    extra.as_ptr(),
                    (extra.len() - 1) as u32,
                    body.map_or(ptr::null(), |bytes| bytes.as_ptr().cast()),
                    len,
                    len,
                    0,
                ) == 0
                || WinHttpReceiveResponse(request.0, ptr::null_mut()) == 0
        } {
            return Err(last());
        }
        Ok(Self {
            request,
            _connection: connection,
            _session: session,
        })
    }

    pub(crate) fn header(&self, field: u32) -> Result<Option<String>> {
        let mut data = vec![0u16; 16384];
        let mut size = (data.len() * 2) as u32;
        if unsafe {
            WinHttpQueryHeaders(
                self.request.0,
                field,
                ptr::null(),
                data.as_mut_ptr().cast(),
                &mut size,
                ptr::null_mut(),
            )
        } == 0
        {
            let error = last();
            if error.0 == ERROR_WINHTTP_HEADER_NOT_FOUND {
                return Ok(None);
            }
            return Err(error);
        }
        let count = size as usize / 2;
        if count > data.len() {
            return Err(NetworkError(122));
        }
        String::from_utf16(&data[..count])
            .map(|s| Some(s.trim().to_owned()))
            .map_err(|_| NetworkError(13))
    }

    pub(crate) fn status(&self) -> Result<u16> {
        self.header(WINHTTP_QUERY_STATUS_CODE)?
            .and_then(|s| s.parse().ok())
            .ok_or(NetworkError(13))
    }

    pub(crate) fn length(&self) -> Result<Option<u64>> {
        self.header(WINHTTP_QUERY_CONTENT_LENGTH)?
            .map(|v| v.parse().map_err(|_| NetworkError(13)))
            .transpose()
    }

    pub(crate) fn read_chunk(&self, buf: &mut [u8]) -> Result<usize> {
        let mut read = 0;
        if unsafe {
            WinHttpReadData(
                self.request.0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut read,
            )
        } == 0
        {
            return Err(last());
        }
        if read as usize > buf.len() {
            return Err(NetworkError(13));
        }
        Ok(read as usize)
    }
}
