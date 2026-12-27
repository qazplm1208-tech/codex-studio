//! 先独立生成可重复的 Zstandard ZIP，再追加至按本次宿主和清单编译的 Rust 引导器。
//! 不修改 PE 文件头，不依赖外部压缩器，也不把临时文件或解压工具带入安装包。
use super::*;
use std::io::{self, BufWriter};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

pub(super) const LIMIT: u64 = 1024 * 1024 * 1024;
pub(super) const BOOTSTRAP: &str = "StudioInstaller.exe";
pub(super) const HOST: &str = "SetupHost.exe";
pub(super) const INDEX: &str = "payload.json";

pub(super) fn names(manifest: &Manifest) -> Vec<String> {
    [HOST.to_string(), INDEX.to_string()]
        .into_iter()
        .chain(manifest.files.keys().map(|v| format!("payload/{v}")))
        .collect()
}

pub(super) fn bound_stub(stage: &Path) -> Result<Vec<u8>> {
    let file = stage.join(BOOTSTRAP);
    privacy::Check::new()?.file(&file)?;
    pe_x64(&file)?;
    let code = bytes(&file)?;
    for rel in [HOST, INDEX] {
        let required = digest(&stage.join(rel))?;
        check(
            code.windows(64).any(|s| s == required.as_bytes()),
            "引导器未绑定本次宿主或载荷清单的摘要。",
        )?;
    }
    Ok(code)
}

fn archive(stage: &Path, entries: &[String], out: &Path) -> Result<u64> {
    let file = File::create_new(out).map_err(|_| "无法创建独立 ZIP。")?;
    let mut stream = ZipWriter::new(BufWriter::with_capacity(256 * 1024, file));
    // 固定默认时间与权限，不把本机文件时间、绝对路径带入归档。
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Zstd)
        .compression_level(Some(18))
        .unix_permissions(0o644);
    check(
        (3..=512).contains(&entries.len()),
        "ZIP 文件数量超出引导器限制。",
    )?;
    let mut total = 0u64;
    for name in entries {
        let mut source = plain(&stage.join(name))?;
        let size = source
            .metadata()
            .map_err(|_| "无法读取 ZIP 条目大小。")?
            .len();
        total = total.checked_add(size).ok_or("ZIP 原始长度溢出。")?;
        check(
            size < LIMIT && total <= 3 * LIMIT,
            "载荷大小超出引导器限制。",
        )?;
        stream
            .start_file(name, options)
            .map_err(|_| "创建 ZIP 条目失败。")?;
        let n = io::copy(&mut source, &mut stream)
            .map_err(|_| "Zstandard 压缩失败，请检查磁盘余量。")?;
        check(n == size, "压缩期间载荷大小改变。")?;
    }
    let mut writer = stream.finish().map_err(|_| "生成 ZIP 中央目录失败。")?;
    writer
        .flush()
        .and_then(|_| writer.get_ref().sync_all())
        .map_err(|_| "完整写入 ZIP 失败。")?;
    let len = writer
        .get_ref()
        .metadata()
        .map_err(|_| "核对 ZIP 长度失败。")?
        .len();
    check(len > 22 && len < LIMIT, "压缩后的 ZIP 过大或不完整。")?;
    Ok(len)
}

fn append(stub: &[u8], zip: &Path, zip_len: u64, destination: &Path) -> Result<()> {
    let expected = (stub.len() as u64)
        .checked_add(zip_len)
        .ok_or("安装包总大小溢出。")?;
    check(expected < LIMIT, "安装包必须小于 1 GiB，已停止生成。")?;
    let mut input = plain(zip)?;
    let mut out = File::create_new(destination).map_err(|_| "目标安装包已存在或无法创建。")?;
    out.write_all(stub).map_err(|_| "引导器写入失败。")?;
    let copied = io::copy(&mut input, &mut out).map_err(|_| "追加 ZIP 失败。")?;
    out.sync_all().map_err(|_| "写入安装包失败。")?;
    let size = out.metadata().map_err(|_| "核验安装文件大小失败。")?.len();
    check(
        copied == zip_len && expected == size,
        "安装包长度或 ZIP 复制结果异常。",
    )
}

// 独立核对可执行文件前缀、ZIP 实际偏移、项目顺序和压缩方式。随后再交给 7-Zip 独立解压。
pub(super) fn structure(file: &Path, stub: &[u8], entries: &[String]) -> Result<()> {
    let mut source = plain(file)?;
    let total = source.metadata().map_err(|_| "核验安装器长度失败。")?.len();
    let offset = stub.len() as u64;
    check(
        total > offset + 22 && total < LIMIT,
        "安装文件被截断或达到 1 GiB。",
    )?;
    let mut header = vec![0u8; stub.len()];
    source
        .read_exact(&mut header)
        .map_err(|_| "无法读取引导器。")?;
    check(header == stub, "安装器中的引导程序已被改动。")?;
    let mut tail = [0u8; 22];
    source
        .seek(SeekFrom::End(-22))
        .and_then(|_| source.read_exact(&mut tail))
        .map_err(|_| "无法读取 ZIP 结束标记。")?;
    let dword = |i| u32::from_le_bytes(tail[i..i + 4].try_into().unwrap()) as u64;
    let word = |i| u16::from_le_bytes(tail[i..i + 2].try_into().unwrap()) as usize;
    check(
        tail.starts_with(b"PK\x05\x06")
            && word(4) == 0
            && word(6) == 0
            && word(8) == entries.len()
            && word(10) == entries.len()
            && word(20) == 0
            && offset + dword(12) + dword(16) + 22 == total,
        "ZIP 目录位置不符或存在额外尾部内容。",
    )?;
    let mut archive = ZipArchive::new(source).map_err(|_| "无法识别安装器的 ZIP 结构。")?;
    check(
        archive.offset() == offset
            && archive.len() == entries.len()
            && archive.comment().is_empty(),
        "ZIP 项数、起始位置或归档注释不符合预期。",
    )?;
    let mut next = offset;
    for (id, name) in entries.iter().enumerate() {
        let entry = archive
            .by_index(id)
            .map_err(|_| "无法读取安装器的 ZIP 表项。")?;
        check(
            entry.name_raw() == name.as_bytes()
                && entry.is_file()
                && entry.comment().is_empty()
                && !entry.encrypted()
                && entry.compression() == CompressionMethod::Zstd
                && entry.header_start() == next,
            "ZIP 存在未授权、重叠或不受支持的条目。",
        )?;
        let start = entry.data_start().ok_or("ZIP 缺少数据位置。")?;
        next = start
            .checked_add(entry.compressed_size())
            .ok_or("ZIP 数据长度溢出。")?;
    }
    check(
        next == offset + dword(16),
        "ZIP 中央目录和数据区之间含有额外内容。",
    )
}

pub(super) fn run(plan: &Plan, values: &Input) -> Result<()> {
    let stage = &values["--stage"];
    let destination = &values["--installer"];
    folder(stage)?;
    folder(destination.parent().ok_or("缺少输出目录。")?)?;
    check(
        destination.file_name().and_then(|s| s.to_str())
            == Some(format!("Codex-Studio-Setup-{}-x64.exe", plan.version).as_str()),
        "安装文件名称与版本不一致。",
    )?;
    let manifest = verify::validate_manifest(plan, stage)?;
    let stub = bound_stub(stage)?;
    let entries = names(&manifest);
    let temp = verify::Temp::prepare(stage)?;
    let zip = temp.dir.join("payload.zip");
    let count = archive(stage, &entries, &zip)?;
    append(&stub, &zip, count, destination)?;
    structure(destination, &stub, &entries)?;
    temp.empty()?;
    println!(
        "Rust 引导器 {} 字节，Zstandard 归档 {count} 字节，共 {} 个文件。",
        stub.len(),
        entries.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detached_zip_with_arbitrary_stub() {
        let parent = env::temp_dir().join("unused-stage");
        let temp = verify::Temp::prepare(&parent).unwrap();
        let dir = &temp.dir;
        let names = vec![
            HOST.to_string(),
            INDEX.to_string(),
            "payload/中文 样本.txt".to_string(),
        ];
        fs::create_dir(dir.join("payload")).unwrap();
        for n in &names {
            fs::write(dir.join(n), "仅有测试字节，无程序或用户数据。").unwrap();
        }
        let zip = dir.join("temp.zip");
        let exe = dir.join("测试 合并.bin");
        let stub = vec![0x55; 128 * 1024 + 3];
        let size = archive(dir, &names, &zip).unwrap();
        append(&stub, &zip, size, &exe).unwrap();
        structure(&exe, &stub, &names).unwrap();
        assert!(structure(&exe, &stub, &names[..2]).is_err());
        let mut shifted = names.clone();
        shifted.swap(0, 1);
        assert!(structure(&exe, &stub, &shifted).is_err());
        let mut wrong = stub.clone();
        wrong[0] = 0;
        assert!(structure(&exe, &wrong, &names).is_err());
        assert!(append(&stub, &zip, LIMIT, &dir.join("过大.bin")).is_err());
        assert!(!dir.join("过大.bin").exists());
        let mut out = OpenOptions::new().append(true).open(&exe).unwrap();
        out.write_all(b"x").unwrap();
        drop(out);
        assert!(structure(&exe, &stub, &names).is_err());
        temp.empty().unwrap();
    }
}

#[cfg(test)]
mod integration {
    use super::*;

    fn placeholder(seals: &[&str]) -> Vec<u8> {
        // 只有供打包器辨认的架构标识和摘要字节，明确不是可运行的 Windows 程序。
        let mut data = vec![0u8; 1536 * 1024];
        data[..2].copy_from_slice(b"MZ");
        data[60..64].copy_from_slice(&128u32.to_le_bytes());
        data[128..134].copy_from_slice(b"PE\0\0\x64\x86");
        for s in seals {
            data.extend_from_slice(s.as_bytes());
        }
        data
    }

    #[test]
    #[ignore = "显式指定可信 7-Zip 文件后，以普通样本独立核对 ZIP、摘要和解压结果"]
    fn synthetic_verify() {
        let seven = PathBuf::from(env::var_os("STUDIO_QA_7Z").unwrap());
        let folder = verify::Temp::prepare(&env::temp_dir().join("fictional")).unwrap();
        let dir = &folder.dir;
        let stage = dir.join("演练 空目录");
        let payload = stage.join("payload");
        let mut files = BTreeMap::new();
        let mut add = |name: String, data: &[u8]| -> String {
            let file = payload.join(&name);
            ensure_folder(file.parent().unwrap()).unwrap();
            write_new(&file, data).unwrap();
            let seal = digest(&file).unwrap();
            files.insert(name, seal.clone());
            seal
        };
        let mut native = BTreeMap::new();
        for name in BINARIES {
            let hash = add(format!("{APP}/{name}"), "原生程序标记占位".as_bytes());
            native.insert(name, hash);
        }
        add(
            format!("{APP}/native-files.json"),
            &encode(&serde_json::json!({"files":native})).unwrap(),
        );
        let version = "0.177.4-c8".to_string();
        add(
            format!("{APP}/package.json"),
            &encode(&serde_json::json!({"version":version})).unwrap(),
        );
        for (exe, short) in SERVICES {
            let hash = add(format!("engine/bin/{exe}"), b"sample service");
            add(format!("{APP}/compact/{short}.sha256"), hash.as_bytes());
        }
        add(
            "资料/说明 文档.md".into(),
            "文本，没有安装行为。".as_bytes(),
        );
        // 文档也属于被绑定的发行载荷。构造完整的源文件和暂存副本，不能跳过文档校验。
        let note = "这是一份合成发行说明。".as_bytes();
        for name in DOCS {
            let original = dir.join(name);
            ensure_folder(original.parent().unwrap()).unwrap();
            write_new(&original, note).unwrap();
            add(name.to_owned(), note);
        }
        let required = files.keys().cloned().collect();
        let fixed = Manifest {
            version: ENGINE.into(),
            files: BTreeMap::new(),
            pins: BTreeMap::new(),
        };
        let plan = Plan {
            root: dir.clone(),
            version: version.clone(),
            fixed,
            required,
        };
        let manifest = Manifest {
            version: version.clone(),
            files,
            pins: BTreeMap::new(),
        };
        write_new(&stage.join(INDEX), &encode(&manifest).unwrap()).unwrap();
        let seal = digest(&stage.join(INDEX)).unwrap();
        write_new(&stage.join("payload.sha256"), seal.as_bytes()).unwrap();
        write_new(&stage.join(HOST), &placeholder(&[&seal])).unwrap();
        let host = digest(&stage.join(HOST)).unwrap();
        write_new(&stage.join(BOOTSTRAP), &placeholder(&[&host, &seal])).unwrap();
        let installer = dir.join(format!("Codex-Studio-Setup-{version}-x64.exe"));
        let values = Input::from([
            ("--stage".into(), stage.clone()),
            ("--installer".into(), installer),
            ("--sevenzip".into(), seven),
        ]);
        run(&plan, &values).unwrap();
        verify::run(&plan, &values).unwrap();
        // 生成清单后修改下载说明也必须拒绝通过。
        fs::write(dir.join("README.md"), b"stale").unwrap();
        assert!(
            verify::run(&plan, &values)
                .unwrap_err()
                .contains("随包文档")
        );
        fs::write(dir.join("README.md"), note).unwrap();
        // 编译后更换引导程序或宿主必须失败，原安装文件本身不变。
        fs::write(stage.join(BOOTSTRAP), placeholder(&[&seal])).unwrap();
        assert!(verify::run(&plan, &values).is_err());
        fs::write(stage.join(BOOTSTRAP), placeholder(&[&host, &seal])).unwrap();
        fs::write(stage.join(HOST), placeholder(&[&seal, &host])).unwrap();
        assert!(verify::run(&plan, &values).is_err());
        folder.empty().unwrap();
    }
}
