//! 兼容 c7 的归档格式：DPAPI 当前用户密钥、原始 DEFLATE 和 AES-256-GCM。
//! 明文密钥只在当前进程中使用。无命令行密钥、调试导出或跨进程传递。
use crate::util::{Error, Result, directory_check, home_check, regular};
use aes_gcm::aead::{AeadInPlace, KeyInit, OsRng, rand_core::RngCore};
use aes_gcm::{Aes256Gcm, Nonce};
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use hmac::{Hmac, Mac};
use serde::{Serialize, de::DeserializeOwned};
use sha2::Sha256;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows_sys::Win32::Storage::FileSystem::MoveFileW;
use zeroize::{Zeroize, Zeroizing};

const ENTROPY: &[u8] = b"CodexStudio.LiveCompact.v1";
const MAX_BYTES: u64 = 64 * 1024 * 1024;
const OPEN_FAILED: Error = Error("Windows 无法打开本机归档密钥，已保留原文");
const AUTH_FAILED: Error = Error("归档原件验证未通过，已保留原文");
const WRITE_FAILED: Error = Error("无法写入本地加密归档，已保留原文");

fn random(buf: &mut [u8]) -> Result<()> {
    OsRng.try_fill_bytes(buf).map_err(|_| WRITE_FAILED)
}

fn dpapi(input: &[u8], entropy: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>> {
    fn descriptor(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB> {
        Ok(CRYPT_INTEGER_BLOB {
            cbData: bytes.len().try_into().map_err(|_| OPEN_FAILED)?,
            pbData: bytes.as_ptr().cast_mut(),
        })
    }
    let source = descriptor(input)?;
    let extra = descriptor(entropy)?;
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // 两个输入切片在调用期间保持有效。系统分配的缓冲区只在调用成功后访问并立即释放。
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &source,
                null(),
                &extra,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &source,
                null_mut(),
                &extra,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
    };
    if ok == 0 || out.pbData.is_null() {
        return Err(OPEN_FAILED);
    }
    // 成功时 DPAPI 返回 LocalAlloc 分配的 cbData 字节，可在 LocalFree 前擦除。
    unsafe {
        let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let result = Zeroizing::new(bytes.to_vec());
        bytes.zeroize();
        LocalFree(out.pbData.cast());
        Ok(result)
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn create(home: &Path, path: &Path) -> Result<()> {
    let mut key = Zeroizing::new([0u8; 32]);
    random(key.as_mut())?;
    let bytes = dpapi(key.as_ref(), ENTROPY, true)?;
    let temp = home.join(format!("archive.key.{}.tmp", uuid::Uuid::new_v4().simple()));
    let mut out = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    let published = (|| -> Result<bool> {
        out.write_all(&bytes)?;
        out.sync_all()?;
        drop(out);
        // MoveFileW 的目标存在时返回失败。并发启动的另一个进程先发布时只读它的文件。
        let (source, dest) = (wide(&temp), wide(path));
        Ok(unsafe { MoveFileW(source.as_ptr(), dest.as_ptr()) } != 0)
    })();
    if !matches!(published, Ok(true)) {
        let _ = fs::remove_file(temp);
    }
    if !published? && regular(path)?.is_none() {
        return Err(WRITE_FAILED);
    }
    Ok(())
}

pub struct VaultKey(Zeroizing<Vec<u8>>);

impl VaultKey {
    pub fn open(home: &Path) -> Result<Self> {
        home_check(home)?;
        fs::create_dir_all(home)?;
        home_check(home)?;
        let path = home.join("archive.key");
        if regular(&path)?.is_none() {
            if regular(&home.join("history.sqlite"))?.is_some() && regular(&path)?.is_none() {
                return Err(Error("原有归档缺少配套密钥，未创建替代文件"));
            }
            create(home, &path)?;
        }
        Self::load(&path)
    }

    fn load(path: &Path) -> Result<Self> {
        let size = regular(path)?.ok_or(OPEN_FAILED)?.len();
        if !(1..=4096).contains(&size) {
            return Err(OPEN_FAILED);
        }
        let mut sealed = Vec::new();
        File::open(path)?.take(4097).read_to_end(&mut sealed)?;
        if sealed.len() as u64 != size {
            return Err(OPEN_FAILED);
        }
        let decoded = dpapi(&sealed, ENTROPY, false)?;
        if decoded.len() != 32 {
            return Err(OPEN_FAILED);
        }
        Ok(Self(decoded))
    }

    pub fn pack<T: Serialize + ?Sized>(&self, value: &T, aad: &str) -> Result<Vec<u8>> {
        let mut compressor = DeflateEncoder::new(Vec::new(), Compression::new(2));
        serde_json::to_writer(&mut compressor, value)?;
        let mut bytes = compressor.finish()?;
        let mut nonce = [0u8; 12];
        random(&mut nonce)?;
        let cipher = Aes256Gcm::new_from_slice(&self.0).map_err(|_| WRITE_FAILED)?;
        cipher
            .encrypt_in_place(Nonce::from_slice(&nonce), aad.as_bytes(), &mut bytes)
            .map_err(|_| WRITE_FAILED)?;
        let mut result = Vec::with_capacity(bytes.len() + nonce.len());
        result.extend_from_slice(&nonce);
        result.extend_from_slice(&bytes);
        Ok(result)
    }

    pub fn unpack<T: DeserializeOwned>(&self, data: &[u8], aad: &str) -> Result<T> {
        if !(28..=MAX_BYTES as usize + 65536).contains(&data.len()) {
            return Err(AUTH_FAILED);
        }
        let (nonce, encrypted) = data.split_at(12);
        let mut bytes = Zeroizing::new(encrypted.to_vec());
        let cipher = Aes256Gcm::new_from_slice(&self.0).map_err(|_| AUTH_FAILED)?;
        cipher
            .decrypt_in_place(Nonce::from_slice(nonce), aad.as_bytes(), &mut *bytes)
            .map_err(|_| AUTH_FAILED)?;
        let mut raw = Zeroizing::new(Vec::new());
        DeflateDecoder::new(bytes.as_slice())
            .take(MAX_BYTES + 1)
            .read_to_end(&mut raw)
            .map_err(|_| AUTH_FAILED)?;
        if raw.len() > MAX_BYTES as usize {
            return Err(AUTH_FAILED);
        }
        serde_json::from_slice(&raw).map_err(|_| AUTH_FAILED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopens_and_rejects_wrong_identity() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("live-compact");
        let value = "仅限临时测试🟦".repeat(3000);
        let bytes = VaultKey::open(&home)
            .unwrap()
            .pack(&value, "sample/ref")
            .unwrap();
        let vault = VaultKey::open(&home).unwrap();
        assert_eq!(vault.unpack::<String>(&bytes, "sample/ref").unwrap(), value);
        assert!(vault.unpack::<String>(&bytes, "other/ref").is_err());
        assert!(vault.unpack::<String>(&bytes[..19], "sample/ref").is_err());
    }

    #[test]
    fn missing_key_preserves_old_database() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("live-compact");
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join("history.sqlite"), b"sample").unwrap();
        assert!(VaultKey::open(&home).is_err());
        assert!(!home.join("archive.key").exists());
    }
}

// 升级快照与会话归档共用密钥封装方式。快照的认证标签在密文前面，与历史工具正文的布局不同。
impl VaultKey {
    pub fn open_backup(home: &Path, allow_create: bool) -> Result<Self> {
        directory_check(home)?;
        if allow_create {
            fs::create_dir_all(home)?;
            directory_check(home)?;
        }
        let path = home.join("archive.key");
        if regular(&path)?.is_none() {
            if !allow_create {
                return Err(Error("尚无可用的本地备份密钥"));
            }
            for entry in fs::read_dir(home)? {
                let name = entry?.file_name().to_string_lossy().to_lowercase();
                if name == "objects" || name.ends_with(".snapshot") || name == "history.sqlite" {
                    return Err(Error("原有备份缺少配套密钥，未创建替代文件"));
                }
            }
            create(home, &path)?;
        }
        Self::load(&path)
    }

    pub fn object_id(&self, data: &[u8]) -> String {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&self.0).expect("本地密钥长度已验证");
        mac.update(data);
        hex::encode(mac.finalize().into_bytes())
    }

    pub fn seal_backup(&self, bytes: &[u8], label: &str) -> Result<Vec<u8>> {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::new(1));
        encoder.write_all(bytes)?;
        let mut data = encoder.finish()?;
        let mut iv = [0u8; 12];
        random(&mut iv)?;
        let cipher = Aes256Gcm::new_from_slice(&self.0).map_err(|_| WRITE_FAILED)?;
        let aad = format!("studio-upgrade/1/{label}");
        let tag = cipher
            .encrypt_in_place_detached(Nonce::from_slice(&iv), aad.as_bytes(), &mut data)
            .map_err(|_| WRITE_FAILED)?;
        let mut result = Vec::with_capacity(28 + data.len());
        result.extend_from_slice(&iv);
        result.extend_from_slice(&tag);
        result.extend_from_slice(&data);
        Ok(result)
    }

    pub fn unseal_backup(&self, data: &[u8], label: &str, max: usize) -> Result<Vec<u8>> {
        if !(28..=MAX_BYTES as usize + 65536).contains(&data.len()) || max > MAX_BYTES as usize {
            return Err(AUTH_FAILED);
        }
        let mut body = Zeroizing::new(data[28..].to_vec());
        let aad = format!("studio-upgrade/1/{label}");
        let cipher = Aes256Gcm::new_from_slice(&self.0).map_err(|_| AUTH_FAILED)?;
        cipher
            .decrypt_in_place_detached(
                Nonce::from_slice(&data[..12]),
                aad.as_bytes(),
                &mut body,
                aes_gcm::Tag::from_slice(&data[12..28]),
            )
            .map_err(|_| AUTH_FAILED)?;
        let mut plain = Vec::new();
        DeflateDecoder::new(body.as_slice())
            .take(max as u64 + 1)
            .read_to_end(&mut plain)
            .map_err(|_| AUTH_FAILED)?;
        if plain.len() > max {
            plain.zeroize();
            return Err(AUTH_FAILED);
        }
        Ok(plain)
    }
}
