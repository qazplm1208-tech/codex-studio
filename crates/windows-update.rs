//! 仅在同一登录桌面、同一份安装之间协调启动和更新。名称中不携带原始路径。
use sha2::{Digest, Sha256};
use std::path::Path;

pub fn channel(root: &Path, purpose: &str) -> Vec<u16> {
    let path = root.to_string_lossy().replace('/', "\\");
    let path = path
        .trim_start_matches(r"\\?\")
        .trim_end_matches('\\')
        .to_lowercase();
    let key = Sha256::digest(path.as_bytes());
    format!(r"Local\CodexStudio-01774-{purpose}-{key:x}")
        .encode_utf16()
        .chain(Some(0))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_are_per_install_and_role() {
        let key = |s: &str, k: &str| super::channel(std::path::Path::new(s), k);
        assert_eq!(
            key(r"\\?\C:\实验\Codex Studio", "install"),
            key("c:/实验/codex studio/", "install")
        );
        assert_ne!(key("c:/a", "request"), key("c:/b", "request"));
        assert_ne!(key("c:/a", "install"), key("c:/a", "request"));
    }
}
