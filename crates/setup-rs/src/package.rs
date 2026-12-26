//! MSIX 的包身份、受签名块表和内容核验。只允许直接部署桌面文件，不注册商店应用。
use crate::{
    fault::{Fault, IoResult, Result},
    files::{self, guard, valid_name},
    trust::{self, Subject},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use percent_encoding::percent_decode_str;
use quick_xml::{
    NsReader, XmlVersion,
    events::{BytesStart, Event},
    name::ResolveResult,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom, Write},
    path::Path,
};
use zip::ZipArchive;

pub const CHANNEL: &str = "official-msix-x64";
pub const LIMIT: u64 = 2300 * 1024 * 1024;
pub const PINNED: [&str; 6] = [
    "codex.exe",
    "codex-code-mode-host.exe",
    "codex-command-runner.exe",
    "codex-windows-sandbox-setup.exe",
    "codex-windows-sandbox-service.exe",
    "rg.exe",
];
const MAP: &str = "AppxBlockMap.xml";
const MANIFEST: &str = "AppxManifest.xml";
const MAP_NS: &[u8] = b"http://schemas.microsoft.com/appx/2010/blockmap";
const APP_NS: &[u8] = b"http://schemas.microsoft.com/appx/manifest/foundation/windows10";
const HASH: &str = "http://www.w3.org/2001/04/xmlenc#sha256";
const PHASE: &str = "核验清单与块表";
const OUT: &str = "提取官方组件";
const BLOCK: usize = 65536;
const CHUNK_LIMIT: u64 = 6500 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Receipt {
    pub source: String,
    pub version: String,
    pub bytes: u64,
    pub etag: Option<String>,
    pub sha256: String,
    pub modified: Option<String>,
}

#[derive(Debug)]
struct Row {
    name: String,
    size: u64,
    blocks: Vec<[u8; 32]>,
}

fn ok(b: bool, why: &'static str) -> Result<()> {
    if b {
        Ok(())
    } else {
        Err(Fault::official(PHASE, why))
    }
}

fn invalid() -> Fault {
    Fault::official(PHASE, "官方原包的文件清单或块表格式无效。")
}

fn member_name(raw: &str) -> Result<String> {
    let lower = raw.to_ascii_lowercase();
    ok(
        !raw.contains('\\')
            && !lower.contains("%2f")
            && !lower.contains("%5c")
            && !lower.contains("%00"),
        "官方包中的路径含无效分隔符。",
    )?;
    let text = percent_decode_str(raw)
        .decode_utf8()
        .map_err(|_| invalid())?
        .replace('/', "\\");
    ok(
        valid_name(&text) && text.encode_utf16().count() < 1024,
        "官方包中文件名或路径不受支持。",
    )?;
    Ok(text)
}

fn attr(tag: &BytesStart<'_>, name: &[u8]) -> Result<String> {
    tag.try_get_attribute(name)
        .map_err(|_| invalid())?
        .ok_or_else(invalid)?
        .normalized_value(XmlVersion::Explicit1_0)
        .map(|v| v.into_owned())
        .map_err(|_| invalid())
}

// 只读取需要的属性。拒绝文档类型声明和自定义实体，不解析外部资源。
fn visit(
    data: &[u8],
    mut start: impl FnMut(usize, &[u8], &BytesStart<'_>) -> Result<()>,
) -> Result<()> {
    let mut reader = NsReader::from_reader(data);
    let mut depth = 0usize;
    let mut roots = 0u8;
    loop {
        let (namespace, event) = reader.read_resolved_event().map_err(|_| invalid())?;
        match &event {
            Event::Start(tag) | Event::Empty(tag) => {
                let ns = match namespace {
                    ResolveResult::Bound(v) => v.as_ref().to_owned(),
                    ResolveResult::Unbound => Vec::new(),
                    _ => return Err(invalid()),
                };
                if depth == 0 {
                    roots += 1;
                    if roots != 1 {
                        return Err(invalid());
                    }
                }
                start(depth, &ns, tag)?;
                if matches!(event, Event::Start(_)) {
                    depth += 1;
                    if depth > 96 {
                        return Err(invalid());
                    }
                }
            }
            Event::End(_) => depth = depth.checked_sub(1).ok_or_else(invalid)?,
            Event::DocType(_) | Event::GeneralRef(_) => return Err(invalid()),
            Event::Eof => break,
            _ => {}
        }
    }
    ok(depth == 0 && roots == 1, "官方 XML 文件不完整。")
}

fn block_map(data: &[u8]) -> Result<Vec<Row>> {
    let mut rows = Vec::<Row>::new();
    let mut names = HashSet::new();
    let mut total = 0u64;
    let mut in_file = false;
    visit(data, |depth, ns, tag| {
        let local = tag.local_name();
        match depth {
            0 => ok(
                ns == MAP_NS && local.as_ref() == b"BlockMap" && attr(tag, b"HashMethod")? == HASH,
                "官方包不使用预期的 SHA-256 块表。",
            )?,
            1 => {
                in_file = ns == MAP_NS && local.as_ref() == b"File";
                if !in_file {
                    return Ok(());
                }
                let name = attr(tag, b"Name")?;
                let size = attr(tag, b"Size")?.parse::<u64>().map_err(|_| invalid())?;
                total = total.checked_add(size).ok_or_else(invalid)?;
                ok(
                    valid_name(&name) && !name.contains('/') && name.encode_utf16().count() < 1024,
                    "块表中包含无效的文件名。",
                )?;
                ok(
                    names.insert(name.to_lowercase()),
                    "官方块表中存在重名的文件。",
                )?;
                ok(
                    size <= LIMIT && total <= CHUNK_LIMIT && rows.len() < 50000,
                    "官方包展开体积或文件数异常。",
                )?;
                rows.push(Row {
                    name,
                    size,
                    blocks: Vec::new(),
                });
            }
            2 if in_file && ns == MAP_NS && local.as_ref() == b"Block" => {
                let row = rows.last_mut().ok_or_else(invalid)?;
                ok(
                    row.blocks.len() < row.size.div_ceil(BLOCK as u64) as usize,
                    "文件的分块数量超过预期。",
                )?;
                let hash = STANDARD
                    .decode(attr(tag, b"Hash")?)
                    .map_err(|_| invalid())?;
                row.blocks.push(hash.try_into().map_err(|_| invalid())?);
            }
            _ => {}
        }
        Ok(())
    })?;
    ok(
        !rows.is_empty()
            && rows
                .iter()
                .all(|row| row.blocks.len() == row.size.div_ceil(BLOCK as u64) as usize),
        "官方块表缺少应有的数据块。",
    )?;
    Ok(rows)
}

fn identity(data: &[u8]) -> Result<String> {
    let mut ver = None;
    visit(data, |depth, ns, tag| {
        let local = tag.local_name();
        if depth == 0 {
            ok(
                ns == APP_NS && local.as_ref() == b"Package",
                "官方包清单的根类型错误。",
            )?;
        }
        if depth == 1 && ns == APP_NS && local.as_ref() == b"Identity" {
            ok(
                ver.is_none()
                    && attr(tag, b"Name")? == "OpenAI.Codex"
                    && attr(tag, b"ProcessorArchitecture")? == "x64"
                    && attr(tag, b"Publisher")?
                        .eq_ignore_ascii_case(&format!("CN={}", trust::PUBLISHER_ID)),
                "官方包产品、发布者或处理器架构不符合要求。",
            )?;
            let version = attr(tag, b"Version")?;
            ok(files::version(&version).is_some(), "官方包版本号无效。")?;
            ver = Some(version);
        }
        Ok(())
    })?;
    ver.ok_or_else(invalid)
}

fn zip_error(_: zip::result::ZipError) -> Fault {
    Fault::official(PHASE, "官方包的 ZIP 目录或压缩数据不完整。")
}

fn verify_entry(
    mut file: impl Read,
    row: &Row,
    mut output: impl Write,
    buffer: &mut [u8],
) -> Result<()> {
    let mut remaining = row.size;
    for expected in &row.blocks {
        let n = remaining.min(BLOCK as u64) as usize;
        ok(n > 0, "组件数据块数量异常。")?;
        file.read_exact(&mut buffer[..n])
            .stage(10, "读取受签名数据块")?;
        let actual: [u8; 32] = Sha256::digest(&buffer[..n]).into();
        ok(&actual == expected, "官方组件未通过分块校验。")?;
        output.write_all(&buffer[..n]).stage(10, OUT)?;
        remaining -= n as u64;
    }
    ok(
        remaining == 0 && file.read(&mut buffer[..1]).stage(10, "核对文件尾")? == 0,
        "官方组件长度和签名块表不一致。",
    )
}

fn app_file(name: &str) -> Result<Option<&str>> {
    let Some((folder, rel)) = name.split_once('\\') else {
        return Ok(None);
    };
    if !folder.eq_ignore_ascii_case("app") {
        return Ok(None);
    }
    if let Some((dir, file)) = rel.split_once('\\') {
        if dir.eq_ignore_ascii_case("resources")
            && PINNED.iter().any(|item| item.eq_ignore_ascii_case(file))
        {
            return Ok(None);
        }
    }
    ok(
        !rel.eq_ignore_ascii_case("studio-version.json"),
        "官方包不能覆盖本地的安装记录。",
    )?;
    Ok(Some(rel))
}

fn inspect_archive(
    file: &mut File,
    output: Option<&Path>,
    floor: Option<[u32; 4]>,
    initial: bool,
) -> Result<String> {
    file.seek(SeekFrom::Start(0)).stage(10, "读取官方原包")?;
    let mut zip = ZipArchive::new(BufReader::with_capacity(256 * 1024, file)).map_err(zip_error)?;
    ok(
        !zip.is_empty() && zip.len() < 50000 && !zip.has_duplicate_names(),
        "官方包文件数量异常或存在重复项。",
    )?;
    ok(
        !zip.has_overlapping_entries().map_err(zip_error)?,
        "官方包中的文件范围重叠。",
    )?;
    let mut names = HashMap::new();
    for i in 0..zip.len() {
        let info = zip.by_index_data(i).map_err(zip_error)?;
        ok(
            !info.encrypted() && info.is_file(),
            "官方包中有意料之外的加密文件或目录。",
        )?;
        let name = member_name(info.name().map_err(zip_error)?.as_ref())?;
        ok(
            names
                .insert(name.to_lowercase(), (i, info.size()))
                .is_none(),
            "官方包存在重名文件。",
        )?;
    }
    let get = |name: &str| names.get(&name.to_lowercase()).copied().ok_or_else(invalid);
    let (block_index, block_size) = get(MAP)?;
    ok(
        get("AppxSignature.p7x")?.1 > 0 && block_size <= 16000000 && get(MANIFEST)?.1 < 1048576,
        "官方原包缺少签名、清单或块表。",
    )?;
    let mut bytes = Vec::with_capacity(block_size as usize);
    zip.by_index(block_index)
        .map_err(zip_error)?
        .take(block_size + 1)
        .read_to_end(&mut bytes)
        .stage(10, PHASE)?;
    ok(bytes.len() as u64 == block_size, "官方块表长度异常。")?;
    let rows = block_map(&bytes)?;
    let mut scratch = vec![0u8; BLOCK];
    let mut required = HashSet::from([
        r"app\ChatGPT.exe",
        r"app\resources\skydive\Skydive.exe",
        r"app\resources\app.asar",
        r"app\resources\webview.asar",
        r"app\resources\owl-app.ini",
    ]);
    let mut manifest = None;
    for row in &rows {
        let (index, size) = get(&row.name)?;
        ok(size == row.size, "官方文件长度与签名清单不一致。")?;
        if row.size > 0 {
            required.remove(row.name.as_str());
        }
        if row.name == MANIFEST {
            manifest = Some((row, index));
        }
    }
    ok(required.is_empty(), "官方桌面缺少必要组件。")?;
    let (manifest, index) = manifest.ok_or_else(invalid)?;
    bytes.clear();
    verify_entry(
        zip.by_index(index).map_err(zip_error)?,
        manifest,
        &mut bytes,
        &mut scratch,
    )?;
    let version = identity(&bytes)?;
    let parsed = files::version(&version).ok_or_else(invalid)?;
    if let Some(existing) = floor {
        if initial {
            ok(parsed >= existing, "官方原包早于现有桌面，已保留当前版本。")?;
        } else if parsed <= existing {
            return Ok(version);
        }
    }
    if let Some(dir) = output {
        guard(dir)?;
        ok(files::directory_empty(dir)?, "候选目录已改变，停止提取。")?;
        let mut dirs = HashSet::new();
        for (n, row) in rows.iter().enumerate() {
            let Some(name) = app_file(&row.name)? else {
                continue;
            };
            let path = files::under(dir, name)?;
            let result = (|| -> Result<()> {
                let parent = files::parent(&path)?;
                if dirs.insert(parent.to_owned()) {
                    files::ensure_dir(parent)?;
                } else {
                    ok(files::inspect_dir(parent)?, "候选目录发生变化。")?;
                }
                let out = files::open_new(&path).stage(10, OUT)?;
                let entry = zip.by_index(get(&row.name)?.0).map_err(zip_error)?;
                verify_entry(entry, row, out, &mut scratch)
            })();
            if let Err(mut err) = result {
                err.code = 10;
                err.message = format!(
                    "{} 第 {} 项，路径 {} 字符。",
                    err.message,
                    n + 1,
                    path.as_os_str().encode_wide().count()
                );
                return Err(err);
            }
        }
        components(dir)?;
    }
    Ok(version)
}

use std::os::windows::ffi::OsStrExt;

pub fn components(dir: &Path) -> Result<()> {
    for name in ["ChatGPT.exe", r"resources\skydive\Skydive.exe"] {
        let path = files::under(dir, name)?;
        guard(files::parent(&path)?)?;
        let held = files::unlock_read(&path).stage(10, "打开官方组件")?;
        trust::verify(&path, &held, Subject::Component)?;
    }
    Ok(())
}

pub fn inspect(
    path: &Path,
    handle: &mut File,
    output: Option<&Path>,
    tag: Option<&str>,
    floor: Option<[u32; 4]>,
    initial: bool,
) -> Result<Receipt> {
    let bytes = handle.metadata().stage(10, "读取原包长度")?.len();
    ok(bytes > 0 && bytes < LIMIT, "官方原包体积异常。")?;
    trust::verify(path, handle, Subject::Package)?;
    let version = inspect_archive(handle, output, floor, initial)?;
    let sha256 = files::digest_file(handle).stage(10, "核对官方包完整摘要")?;
    Ok(Receipt {
        source: CHANNEL.into(),
        version,
        bytes,
        etag: tag.map(String::from),
        sha256,
        modified: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_block_validation() {
        let text = b"ok";
        let row = Row {
            name: "fixture".into(),
            size: 2,
            blocks: vec![Sha256::digest(text).into()],
        };
        let mut out = Vec::new();
        let mut data = vec![0u8; BLOCK];
        verify_entry(&text[..], &row, &mut out, &mut data).unwrap();
        assert_eq!(out, text);
        assert!(verify_entry(&b"no"[..], &row, &mut out, &mut data).is_err());
        assert!(verify_entry(&b"o"[..], &row, &mut out, &mut data).is_err());
        assert!(verify_entry(&b"okx"[..], &row, &mut out, &mut data).is_err());
        assert!(member_name("app/foo%2Fabc").is_err());
        assert!(member_name("app/..%5cx").is_err());
        assert!(member_name("app/%2e%2e/x").is_err());
        assert_eq!(
            member_name("app/bin/%40vendor").unwrap(),
            r"app\bin\@vendor"
        );
        assert_eq!(app_file(r"app\resources\codex.exe").unwrap(), None);
        assert!(app_file(r"app\studio-version.json").is_err());
        assert!(identity(b"<!DOCTYPE p PUBLIC 'x' 'x'><Package/>").is_err());
    }

    #[test]
    #[ignore = "需要显式提供真实官方原包和独立试验目录"]
    fn local_msix() {
        let source = std::path::PathBuf::from(std::env::var_os("STUDIO_QA_PACKAGE").unwrap());
        let destination = std::path::PathBuf::from(std::env::var_os("STUDIO_QA_STAGE").unwrap());
        assert!(files::special(&destination, ".studio-stage-", 16));
        assert!(files::directory_empty(&destination).unwrap());
        let mut h = files::unlock_read(&source).unwrap();
        let r = inspect(&source, &mut h, Some(&destination), None, None, true).unwrap();
        assert_eq!(r.source, CHANNEL);
        assert!(!destination.join(r"resources\codex.exe").exists());
        println!(
            "官方原包通过 Windows 验签、身份、块表及提取验证：{}，{} 字节，摘要 {}",
            r.version, r.bytes, r.sha256
        );
    }
}

#[cfg(test)]
mod extraction_regression {
    use super::*;
    use std::{
        env, fs,
        io::{self, Write},
    };
    use zip::{ZipWriter, write::SimpleFileOptions};

    #[test]
    fn retry_is_specific_to_sharing() {
        let mut calls = 0;
        let n = crate::fault::retry_io(|| {
            calls += 1;
            if calls < 3 {
                Err(io::Error::from_raw_os_error(32))
            } else {
                Ok(71)
            }
        })
        .unwrap();
        assert_eq!((calls, n), (3, 71));
        calls = 0;
        let reason = crate::fault::retry_io(|| {
            calls += 1;
            Err::<(), _>(io::Error::from_raw_os_error(112))
        })
        .unwrap_err();
        assert_eq!(calls, 1);
        let disk = Fault::io(10, OUT, reason).to_string();
        assert!(disk.contains(OUT) && disk.contains("磁盘") && disk.contains("0x80070070"));
        let hidden = Fault::io(10, OUT, io::Error::other(r"C:\不应显示的私有目录")).to_string();
        assert!(!hidden.contains("私有目录"));
    }

    #[test]
    fn extraction_reports_ordinal_without_names() {
        // 仅测试底层 ZIP 提取报错。此处所有条目均为占位文字，不作为有效签名包使用。
        let parent = env::temp_dir();
        let dir = parent.join(format!("extract-{}", files::uuid(16)));
        crate::platform::private_dir(&dir, false).unwrap();
        let out = dir.join("私有目录 不应出现在错误信息里");
        fs::create_dir(&out).unwrap();
        let sample = dir.join("helper-fixture.zip");
        let manifest = format!(
            r#"<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"><Identity Name="OpenAI.Codex" ProcessorArchitecture="x64" Publisher="CN={}" Version="26.1.1.0"/></Package>"#,
            trust::PUBLISHER_ID
        );
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        let mut package = ZipWriter::new(File::create_new(&sample).unwrap());
        let mut map = format!(
            r#"<BlockMap xmlns="http://schemas.microsoft.com/appx/2010/blockmap" HashMethod="{HASH}">"#
        );
        for item in [
            MANIFEST,
            "app/ChatGPT.exe",
            "app/resources/skydive/Skydive.exe",
            "app/resources/app.asar",
            "app/resources/webview.asar",
            "app/resources/owl-app.ini",
            "app/resources",
        ] {
            // 第七项会与已经创建的普通目录重名，引出真实的系统文件错误。
            let data = if item == MANIFEST {
                manifest.as_bytes()
            } else {
                b"plain-text"
            };
            let hash = STANDARD.encode(Sha256::digest(data));
            let name = item.replace('/', "\\");
            map += &format!(
                r#"<File Name="{name}" Size="{}"><Block Hash="{hash}"/></File>"#,
                data.len()
            );
            package.start_file(item, options).unwrap();
            package.write_all(data).unwrap();
        }
        map += "</BlockMap>";
        package.start_file(MAP, options).unwrap();
        package.write_all(map.as_bytes()).unwrap();
        package.start_file("AppxSignature.p7x", options).unwrap();
        package.write_all(b"test placeholder").unwrap();
        drop(package.finish().unwrap());
        let mut file = files::unlock_read(&sample).unwrap();
        let error = inspect_archive(&mut file, Some(&out), None, true).unwrap_err();
        let info = error.to_string();
        assert_eq!(error.code, 10);
        assert!(
            info.contains(OUT)
                && info.contains("第 7 项")
                && info.contains("0x8")
                && info.contains("路径"),
            "{info}"
        );
        assert!(!info.contains("私有目录"));
        // 完整验签入口不能接纳上述合成内容。
        assert!(inspect(&sample, &mut file, None, None, None, true).is_err());
        drop(file);
        files::discard(&dir, &parent, "extract-", 16).unwrap();
    }
}
