//! 调用系统 Authenticode 验证器，并从本次验证的签名链读取发布者。
//! 信任状态只在所有权守卫存活期间有效，任何失败都不信任目标文件。
use crate::fault::{Fault, Result};
use std::{
    ffi::OsStr,
    fs::File,
    mem::size_of,
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
    path::Path,
    ptr,
};
use windows_sys::Win32::Security::{Cryptography::*, WinTrust::*};

pub const PUBLISHER_ID: &str = "50BDFD77-8903-4850-9FFE-6E8522F64D5B";

#[derive(Clone, Copy)]
pub enum Subject {
    Package,
    Component,
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

struct State(WINTRUST_DATA);
impl Drop for State {
    fn drop(&mut self) {
        if !self.0.hWVTStateData.is_null() {
            let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
            self.0.dwStateAction = WTD_STATEACTION_CLOSE;
            // 结构和文件信息由外层作用域持有，释放 WinTrust 内部状态。
            unsafe { WinVerifyTrust(-1isize as _, &mut action, ptr::from_mut(&mut self.0).cast()) };
        }
    }
}

fn attribute(cert: *const CERT_CONTEXT, issuer: bool, oid: *const u8) -> String {
    let mut buf = [0u16; 512];
    // 证书指针来自已验证的签名链，调用前已确认非空。
    let n = unsafe {
        CertGetNameStringW(
            cert,
            CERT_NAME_ATTR_TYPE,
            if issuer { CERT_NAME_ISSUER_FLAG } else { 0 },
            oid.cast(),
            buf.as_mut_ptr(),
            buf.len() as u32,
        )
    } as usize;
    if n < 2 || n > buf.len() {
        return String::new();
    }
    String::from_utf16(&buf[..n - 1]).unwrap_or_default()
}

fn expected(cert: *const CERT_CONTEXT, subject: Subject) -> bool {
    match subject {
        Subject::Package => {
            attribute(cert, false, szOID_COMMON_NAME).eq_ignore_ascii_case(PUBLISHER_ID)
                && attribute(cert, true, szOID_ORGANIZATION_NAME)
                    .eq_ignore_ascii_case("Microsoft Corporation")
        }
        Subject::Component => {
            let org = attribute(cert, false, szOID_ORGANIZATION_NAME);
            org == "OpenAI" || org.starts_with("OpenAI ") || org.starts_with("OpenAI,")
        }
    }
}

pub fn verify(path: &Path, handle: &File, what: Subject) -> Result<()> {
    let phase = match what {
        Subject::Package => "核验 MSIX 签名",
        Subject::Component => "核验官方桌面签名",
    };
    let filename = wide(path.as_os_str());
    let mut input = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: filename.as_ptr(),
        hFile: handle.as_raw_handle(),
        ..Default::default()
    };
    let mut state = State(WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut input },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT | WTD_DISABLE_MD2_MD4,
        ..Default::default()
    });
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // 只有 WinVerifyTrust 明确返回零才能继续，时间戳、吊销与信任链由 Windows 验证。
    let status = unsafe {
        WinVerifyTrust(
            -1isize as _,
            &mut action,
            ptr::from_mut(&mut state.0).cast(),
        )
    };
    if status != 0 {
        return Err(Fault::official(
            phase,
            "官方文件未通过 Windows 数字签名校验。请检查系统时间、网络和证书信任状态。",
        )
        .with(status as u32));
    }
    let missing = || Fault::official(phase, "没有取得经过验证的发布者证书。");
    if state.0.hWVTStateData.is_null() {
        return Err(missing());
    }
    let prov = unsafe { WTHelperProvDataFromStateData(state.0.hWVTStateData) };
    if prov.is_null() {
        return Err(missing());
    }
    // 签名链归系统所有，不复制句柄，不延长证书对象的生命周期。
    let signer =
        unsafe { WTHelperGetProvSignerFromChain(prov, 0, 0, 0).as_ref() }.ok_or_else(missing)?;
    if signer.dwError != 0 || signer.csCertChain < 1 {
        return Err(missing());
    }
    let leaf = unsafe { signer.pasCertChain.as_ref() }.ok_or_else(missing)?;
    if leaf.pCert.is_null() || !expected(leaf.pCert, what) {
        return Err(Fault::official(phase, "官方文件的发布者身份不符合要求。"));
    }
    Ok(())
}
