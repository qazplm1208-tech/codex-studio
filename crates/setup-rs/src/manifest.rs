//! 安装包白名单、运行时摘要和已安装程序登记。清单中的相对路径经过检查后才能使用。
use crate::{
    build_version,
    fault::{Fault, IoResult, Result, check},
    files::{
        self, copy_checked, decode, digest, encode, guard, hex, inspect_file, label, parent,
        small_file, under, version,
    },
    package::{CHANNEL, PINNED, Receipt},
    register::{DESKTOP, UNINSTALL},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
};

pub const PRODUCT: &str = "CodexStudio.Windows.x64.01774";
pub const MARKER: &str = ".codex-studio-install.json";
pub const SETTINGS: &str = "live-compact.json";
pub const ROLLBACK: &str = r"desktop\resources\app\StudioRollback.exe";
pub const ROLLBACK_BIN: &str = "StudioRollback.exe";
pub const RUNTIME: &str = r"desktop\resources\app\StudioRuntime.exe";
pub const NATIVE: &str = "engine/bin/codex-studio-native.exe";
pub const APP_CLI: &str = "engine/bin/codex.exe";
pub const MCP: &str = r"desktop\resources\app\studio\registry\plugins\codex-studio\.mcp.json";
pub const HELPERS: [&str; 7] = [
    "StudioRuntime.exe",
    "StudioArchive.exe",
    "StudioDesktop.exe",
    "StudioVoice.exe",
    "OfficialDesktop.exe",
    "studio-dictation-stream.exe",
    "studio-transcribe.exe",
];
const PIN_MANIFEST: &[u8] = include_bytes!("../../../desktop/resources/app/pin.json");

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Pin {
    pub p: String,
    pub sha: String,
}
#[derive(Deserialize)]
pub struct Payload {
    pub version: String,
    pub files: BTreeMap<String, String>,
    pub pins: BTreeMap<String, Pin>,
}
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub product: String,
    pub version: String,
    pub root: String,
    pub source_version: String,
    pub source: String,
    pub source_sha256: String,
    pub portable: bool,
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maintenance_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ownership_sha256: Option<String>,
    pub rollback: Option<String>,
    pub rollback_version: Option<String>,
    pub rollback_seal: Option<String>,
}

impl Installed {
    // 记录本次实际安装的文件名，检测手工编辑或损坏的登记。它不代替发布包的签名验收。
    // 上一版指针可独立撤下，因此不参与本版本所有权记录的摘要。
    fn owned_digest(&self) -> Result<String> {
        let data = encode(&(
            &self.product,
            &self.version,
            &self.root,
            &self.source_version,
            &self.source,
            &self.source_sha256,
            self.portable,
            &self.files,
            &self.maintenance_sha256,
        ))?;
        Ok(format!("{:x}", Sha256::digest(&data)))
    }

    pub fn register(
        target: &Path,
        portable: bool,
        source: Receipt,
        original: Option<&Installed>,
        previous: &Path,
    ) -> Result<Self> {
        let mut item = Self {
            product: PRODUCT.into(),
            version: build_version().into(),
            root: label(target)?.into(),
            source_version: source.version,
            source: source.source,
            source_sha256: source.sha256,
            portable,
            files: files::walk(target)?.0,
            maintenance_sha256: Some(digest(&under(target, UNINSTALL)?)?),
            ownership_sha256: None,
            rollback: None,
            rollback_version: None,
            rollback_seal: None,
        };
        item.files.sort_unstable();
        item.ownership_sha256 = Some(item.owned_digest()?);
        if let Some(prior) = original {
            if prior.version == item.version {
                item.rollback = prior.rollback.clone();
                item.rollback_version = prior.rollback_version.clone();
                item.rollback_seal = prior.rollback_seal.clone();
            } else {
                item.rollback = Some(
                    previous
                        .file_name()
                        .and_then(|v| v.to_str())
                        .ok_or_else(|| Fault::new(12, "暂存目录无效。"))?
                        .into(),
                );
                item.rollback_version = Some(prior.version.clone());
                item.rollback_seal = Some(seal(previous)?);
            }
        }
        files::save_new(&under(target, MARKER)?, &encode(&item)?).stage(17, "登记安装记录")?;
        Ok(item)
    }

    // 回退目录刻意保留原来的 root 字段。验收时分别核对物理位置和逻辑安装位置。
    pub fn read(dir: &Path, root: &Path, portable: bool) -> Result<Self> {
        guard(dir)?;
        let marker = under(dir, MARKER)?;
        let err = "安装记录缺失或已变化，请保留现有目录。";
        check(
            inspect_file(&marker)?.is_some_and(|n| n < 8_000_000),
            12,
            err,
        )?;
        let data = small_file(&marker, 8_000_000)?;
        let item: Self = decode(&data, 12, err)?;
        check(
            item.product == PRODUCT
                && files::same(Path::new(&item.root), root)
                && item.portable == portable
                && files::build_number(&item.version).is_some()
                && version(&item.source_version).is_some()
                && (files::build_number(&item.version).is_some_and(|n| n < 6)
                    || (item.source == CHANNEL && hex(&item.source_sha256, 64)))
                && item.files.iter().any(|s| s == DESKTOP)
                && item.files.iter().any(|s| s == UNINSTALL),
            12,
            err,
        )?;
        if files::build_number(&item.version).is_some_and(|n| n >= 8) {
            check(
                item.maintenance_sha256
                    .as_deref()
                    .is_some_and(|s| hex(s, 64))
                    && item.ownership_sha256.as_deref() == Some(item.owned_digest()?.as_str()),
                12,
                "程序文件登记已改变，已保留当前目录。",
            )?;
        }
        let mut names = HashSet::new();
        for rel in &item.files {
            under(dir, rel)?;
            check(
                !rel.contains('/') && !rel.eq_ignore_ascii_case(MARKER),
                12,
                "安装记录中出现非法的所属路径。",
            )?;
            check(
                names.insert(rel.to_lowercase()),
                12,
                "安装清单中出现重名文件。",
            )?;
        }
        Ok(item)
    }

    pub fn floor(&self, root: &Path) -> Result<String> {
        let file = under(root, r"app\studio-version.json")?;
        guard(parent(&file)?)?;
        let mut preferred = self.source_version.as_str();
        let value: Value;
        if inspect_file(&file)?.is_some() {
            value = decode(&small_file(&file, 32767)?, 12, "原界面版本记录无效。")?;
            let v = value["version"]
                .as_str()
                .ok_or_else(|| Fault::new(12, "缺少原界面版本。"))?;
            check(version(v).is_some(), 12, "界面版本号无效。")?;
            if version(v) > version(preferred) {
                preferred = v;
            }
        }
        Ok(preferred.to_owned())
    }

    pub fn previous(&self, target: &Path) -> Result<(PathBuf, Self)> {
        let err = "未找到通过校验的上一个程序版本。";
        let name = self
            .rollback
            .as_deref()
            .ok_or_else(|| Fault::new(26, err))?;
        let expected = self
            .rollback_seal
            .as_deref()
            .ok_or_else(|| Fault::new(26, err))?;
        let version = self
            .rollback_version
            .as_deref()
            .ok_or_else(|| Fault::new(26, err))?;
        check(
            name.strip_prefix(".cs-old-").is_some_and(|s| hex(s, 12))
                && hex(expected, 64)
                && files::build_number(version).is_some(),
            26,
            err,
        )?;
        let path = under(parent(target)?, name)?;
        check(
            parent(&path)? == parent(target)? && files::inspect_dir(&path)?,
            26,
            err,
        )?;
        let item = Self::read(&path, target, self.portable).map_err(|_| Fault::new(26, err))?;
        check(
            item.version == version
                && inspect_file(&under(&path, DESKTOP)?)?.is_some()
                && seal(&path)? == expected,
            26,
            "上一个版本的清单或程序已变更，停止回退。",
        )?;
        Ok((path, item))
    }
}

pub fn seal(dir: &Path) -> Result<String> {
    let (mut entries, _) = files::walk(dir)?;
    // 旧版按 .NET UTF-16 序数顺序计算。继续使用相同顺序，便于识别已有回退记录。
    entries.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let mut hash = Sha256::new();
    for s in entries {
        hash.update(s.as_bytes());
        hash.update([0]);
        hash.update(digest(&under(dir, &s)?)?.as_bytes());
        hash.update(b"\n");
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub fn pins() -> Result<Payload> {
    let info: Payload = decode(PIN_MANIFEST, 14, "固定引擎索引异常。")?;
    check(
        info.version == "0.177.4" && info.files.len() == 46 && info.pins.len() == 6,
        14,
        "固定引擎版本或数量不符。",
    )?;
    for name in PINNED {
        let e = info
            .pins
            .get(name)
            .ok_or_else(|| Fault::new(14, "固定程序映射缺失。"))?;
        check(
            info.files.get(&e.p) == Some(&e.sha) && hex(&e.sha, 64),
            14,
            "固定程序名称或摘要错误。",
        )?;
    }
    Ok(info)
}

pub fn check_candidate(dir: &Path) -> Result<()> {
    let resources = dir.join("resources");
    guard(&resources)?;
    for (name, pin) in pins()?.pins {
        check(
            digest(&under(&resources, &name)?)? == pin.sha,
            16,
            "候选窗口引用的固定文件校验失败。",
        )?;
    }
    for relative in [
        r"resources\app.asar",
        r"resources\webview.asar",
        r"resources\owl-app.ini",
    ] {
        check(
            inspect_file(&under(dir, relative)?)?.is_some_and(|n| n > 0),
            16,
            "候选界面组件缺失。",
        )?;
    }
    Ok(())
}

pub fn overlay(root: &Path, candidate: &Path, record: &Receipt) -> Result<()> {
    for (name, pin) in pins()?.pins {
        let source = under(&root.join("engine"), &pin.p)?;
        guard(parent(&source)?)?;
        copy_checked(
            &source,
            &under(&candidate.join("resources"), &name)?,
            Some(&pin.sha),
        )?;
    }
    let info = json!({"version":record.version,"source":CHANNEL,"sha256":record.sha256,
                    "initial":true,"at":chrono::Utc::now().to_rfc3339()});
    files::save_new(&candidate.join("studio-version.json"), &encode(&info)?)
        .stage(14, "记录候选界面版本")?;
    Ok(())
}

impl Payload {
    pub fn load(parent_dir: &Path) -> Result<Self> {
        let required = option_env!("STUDIO_PAYLOAD_SHA256").unwrap_or("");
        check(hex(required, 64), 14, "本安装助手没有绑定正式的载荷索引。")?;
        let bytes = small_file(&under(parent_dir, "payload.json")?, 8_000_000)?;
        check(
            format!("{:x}", Sha256::digest(&bytes)) == required,
            14,
            "安装文件清单校验失败。",
        )?;
        let data: Self = decode(&bytes, 14, "无法解析安装清单。")?;
        let upstream = pins()?;
        check(
            data.version == build_version()
                && data.pins == upstream.pins
                && files::build_number(&data.version).is_some(),
            14,
            "版本或运行时覆盖项不一致。",
        )?;
        for (name, digest) in upstream.files {
            check(
                data.files.get(&format!("engine/{name}")) == Some(&digest),
                14,
                "安装包中的固定引擎不匹配。",
            )?;
        }
        for rel in [
            "desktop/Codex Studio.exe",
            "desktop/resources/app/native-files.json",
            NATIVE,
            SETTINGS,
            "engine/bin/codex-studio-app-server.exe",
            "desktop/resources/app/package.json",
            "desktop/resources/app/studio/registry/plugins/codex-studio/.codex-plugin/plugin.json",
        ] {
            check(data.files.contains_key(rel), 14, "缺少必要的安装材料。")?;
        }
        let mut seen = HashSet::new();
        for (rel, hash) in &data.files {
            let name = rel.to_lowercase();
            check(
                files::valid_name(rel)
                    && !rel.contains('\\')
                    && seen.insert(name.clone())
                    && hex(hash, 64)
                    && !name.starts_with("app/")
                    && !name.starts_with("previous/")
                    && !name.ends_with(".mcp.json")
                    && !name.ends_with(".msix")
                    && !name.ends_with(".asar")
                    && !name.ends_with(".p7x"),
                14,
                "安装材料包含非法项目或官方打包文件。",
            )?;
        }
        Ok(data)
    }

    pub fn install(&self, base: &Path, stage: &Path, target: &Path, exe: &Path) -> Result<()> {
        let source = base.join("payload");
        guard(&source)?;
        for (rel, sha) in &self.files {
            let from = under(&source, rel)?;
            guard(parent(&from)?)?;
            copy_checked(&from, &under(stage, rel)?, Some(sha))?;
        }
        for (short, rel) in [
            ("native", NATIVE),
            ("server", "engine/bin/codex-studio-app-server.exe"),
        ] {
            let path = under(
                stage,
                &format!("desktop/resources/app/compact/{short}.sha256"),
            )?;
            let recorded = String::from_utf8(small_file(&path, 128)?)
                .map_err(|_| Fault::new(14, "服务摘要格式错误。"))?;
            check(
                self.files.get(rel).is_some_and(|s| s == recorded.trim()),
                14,
                "专用服务与启动器记录不符。",
            )?;
        }
        let values: Value = decode(
            &small_file(
                &under(stage, "desktop/resources/app/native-files.json")?,
                8192,
            )?,
            14,
            "辅助程序清单无效。",
        )?;
        let listed = values["files"]
            .as_object()
            .ok_or_else(|| Fault::new(14, "辅助程序索引缺失。"))?;
        check(listed.len() == HELPERS.len(), 14, "辅助程序数量不符。")?;
        for name in HELPERS {
            let rel = format!("desktop/resources/app/{name}");
            check(
                listed
                    .get(name)
                    .and_then(Value::as_str)
                    .is_some_and(|h| hex(h, 64) && self.files.get(&rel).is_some_and(|v| v == h)),
                14,
                "辅助程序名称或完整摘要不匹配。",
            )?;
        }
        let host = digest(exe)?;
        copy_checked(
            &under(base, UNINSTALL)?,
            &under(stage, UNINSTALL)?,
            Some(&host),
        )?;
        copy_checked(exe, &under(stage, ROLLBACK)?, Some(&host))?;
        let mcp = json!({"mcpServers":{"codex_studio_ui":{
            "command":label(&under(target,RUNTIME)?)?,"args":["mcp"],"cwd":label(&target.join("desktop"))?,
            "env_vars":["CODEX_HOME","CODEX_SQLITE_HOME","LOCALAPPDATA","APPDATA","USERPROFILE","SystemRoot","PROGRAMFILES"],
            "startup_timeout_sec":12,"tool_timeout_sec":1500,"required":false
        }}});
        let file = under(stage, MCP)?;
        guard(parent(&file)?)?;
        files::save_new(&file, &encode(&mcp)?).stage(14, "创建本机插件入口")?;
        Ok(())
    }
}

pub fn read_settings(root: &Path) -> Result<Option<Vec<u8>>> {
    let path = under(root, SETTINGS)?;
    if inspect_file(&path)?.is_none() {
        return Ok(None);
    }
    let data = small_file(&path, 32768)?;
    let value: Value = decode(&data, 12, "当前设置格式无效，已保留原版。")?;
    check(value.is_object(), 12, "当前设置内容不是有效的配置对象。")?;
    Ok(Some(data))
}

#[cfg(test)]
mod tests {
    #[test]
    fn runtime_identity() {
        let pin = super::pins().unwrap();
        assert_eq!(pin.files.len(), 46);
        assert_eq!(pin.pins.len(), 6);
    }
}
