//! 所有场景都在临时根生成合成文件，不读取真实账户、应用或浏览器目录。
use super::*;
use crate::app::Preferences;
use crate::protocol::Paths;
use std::io::Write;
use tempfile::TempDir;

const INITIAL:&[u8]=br#"{"theme":"dark","model":"gpt-6.3-astra","effort":"high","fold":true,"width":305.5,"pins":["t3","t1"],"collapse":{"project-a":false,"project-b":true},"voiceMode":"clip"}"#;
fn encoded(txt: &[u8]) -> Vec<u8> {
    [b"\x01".as_slice(), txt].concat()
}
fn put(out: &mut Vec<u8>, mut n: u64) {
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
}
fn slice(out: &mut Vec<u8>, data: &[u8]) {
    put(out, data.len() as u64);
    out.extend(data);
}
fn frame(bytes: &[u8], kind: u8) -> Vec<u8> {
    let mut payload = vec![kind];
    payload.extend(bytes);
    let mut data = masked(crc32c::crc32c(&payload)).to_le_bytes().to_vec();
    data.extend((bytes.len() as u16).to_le_bytes());
    data.extend(payload);
    data
}
fn write_batch(seq: u64, key: &[u8], data: Option<&[u8]>) -> Vec<u8> {
    let mut out = seq.to_le_bytes().to_vec();
    out.extend(1u32.to_le_bytes());
    out.push(u8::from(data.is_some()));
    slice(&mut out, key);
    if let Some(v) = data {
        slice(&mut out, v);
    }
    frame(&out, 1)
}
fn add_block(file: &mut Vec<u8>, input: &[u8], compressed: bool) -> Vec<u8> {
    let mut handle = Vec::new();
    put(&mut handle, file.len() as u64);
    let mut block = if compressed {
        snap::raw::Encoder::new().compress_vec(input).unwrap()
    } else {
        input.to_vec()
    };
    put(&mut handle, block.len() as u64);
    block.push(compressed as u8);
    file.extend(&block);
    file.extend(masked(crc32c::crc32c(&block)).to_le_bytes());
    handle
}
fn one_entry(key: &[u8], value: &[u8]) -> Vec<u8> {
    let mut body = vec![0];
    put(&mut body, key.len() as u64);
    put(&mut body, value.len() as u64);
    body.extend(key);
    body.extend(value);
    body.extend(0u32.to_le_bytes());
    body.extend(1u32.to_le_bytes());
    body
}
fn fixture() -> (TempDir, Paths, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().to_owned();
    let paths = Paths {
        root: base.clone(),
        home: base.join("test-home"),
        documents: base.join("work"),
        app: base.join("app"),
        sqlite: base.join("unused"),
        store: base.join("test-local"),
        context: base.join("context"),
    };
    let db = paths.store.join("custom-ui/Local Storage/leveldb");
    fs::create_dir_all(&db).unwrap();
    let mut table = Vec::new();
    let internal = [SETTINGS, &257u64.to_le_bytes()].concat();
    let data = add_block(&mut table, &one_entry(&internal, &encoded(INITIAL)), true);
    let meta = add_block(&mut table, &[0, 0, 0, 0, 1, 0, 0, 0], false);
    let index = add_block(&mut table, &one_entry(&internal, &data), false);
    let mark = table.len();
    table.extend(meta);
    table.extend(index);
    table.resize(mark + 40, 0);
    table.extend(b"\x57\xfb\x80\x8b\x24\x75\x47\xdb");
    let mut record = vec![1];
    slice(&mut record, COMPARATOR);
    record.extend([2, 4, 3, 5, 4, 1, 7, 0, 3]);
    put(&mut record, table.len() as u64);
    slice(&mut record, &internal);
    slice(&mut record, &internal);
    fs::write(db.join("CURRENT"), b"MANIFEST-000001\n").unwrap();
    fs::write(db.join("MANIFEST-000001"), frame(&record, 1)).unwrap();
    fs::write(db.join("LOCK"), []).unwrap();
    fs::write(db.join("000003.ldb"), table).unwrap();
    fs::write(
        db.join("000004.log"),
        write_batch(
            2,
            b"_https://example.invalid\0\x01settings",
            Some(&encoded(br#"{"theme":"light"}"#)),
        ),
    )
    .unwrap();
    (temp, paths, db)
}
fn image(db: &Path) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(db)
        .unwrap()
        .map(|x| {
            let item = x.unwrap();
            (
                item.file_name().into_string().unwrap(),
                fs::read(item.path()).unwrap(),
            )
        })
        .collect()
}
#[test]
fn first_open_copies_only_ui_preferences_once() {
    let (_dir, paths, db) = fixture();
    let before = image(&db);
    let loaded = Preferences::load(&paths);
    assert_eq!(before, image(&db));
    let dest = paths.store.join("custom-ui/rust-ui.json");
    let bytes = fs::read(&dest).unwrap();
    assert_eq!(loaded.pinned, ["t3", "t1"]);
    assert_eq!(loaded.theme, "dark");
    assert!(loaded.folded);
    assert!(loaded.expanded.contains("project-a") && loaded.collapsed.contains("project-b"));
    assert_eq!(loaded.effort, "high");
    assert_eq!(loaded.voice, "once");
    let custom = paths.store.join("custom-ui");
    assert!(crate::legacy::migrate(&custom).is_none());
    let log = db.join("000004.log");
    fs::write(
        log,
        write_batch(4, SETTINGS, Some(&encoded(br#"{"theme":"light"}"#))),
    )
    .unwrap();
    assert_eq!(Preferences::load(&paths).theme, "dark");
    assert_eq!(fs::read(&dest).unwrap(), bytes);
    fs::write(&dest, b"{").unwrap();
    assert!(crate::legacy::migrate(&custom).is_none());
    assert_eq!(Preferences::load(&paths).theme, "system");
    assert_eq!(fs::read(dest).unwrap(), b"{");
}
#[test]
fn table_and_journal_follow_sequence_and_deletion() {
    let (_dir, paths, db) = fixture();
    let custom = paths.store.join("custom-ui");
    assert_eq!(read(&custom).unwrap(), encoded(INITIAL));
    let mut file = OpenOptions::new()
        .append(true)
        .open(db.join("000004.log"))
        .unwrap();
    let next = encoded(br#"{"theme":"light"}"#);
    file.write_all(&write_batch(3, SETTINGS, Some(&next)))
        .unwrap();
    drop(file);
    assert_eq!(read(&custom).unwrap(), next);
    let mut file = OpenOptions::new()
        .append(true)
        .open(db.join("000004.log"))
        .unwrap();
    file.write_all(&write_batch(4, SETTINGS, None)).unwrap();
    drop(file);
    assert!(read(&custom).is_none());
    assert!(!custom.join("rust-ui.json").exists());
}
#[test]
fn refuse_busy_corrupt_ambiguous_and_oversize_stores() {
    let (_dir, paths, db) = fixture();
    let custom = paths.store.join("custom-ui");
    let lock = OpenOptions::new()
        .write(true)
        .open(db.join("LOCK"))
        .unwrap();
    assert!(read(&custom).is_none());
    drop(lock);
    assert!(read(&custom).is_some());
    for name in ["000003.ldb", "MANIFEST-000001", "000004.log", "CURRENT"] {
        let path = db.join(name);
        let base = fs::read(&path).unwrap();
        let mut bad = base.clone();
        bad[0] ^= 1;
        fs::write(&path, bad).unwrap();
        assert!(read(&custom).is_none());
        fs::write(&path, &base[..base.len() - 1]).unwrap();
        assert!(read(&custom).is_none());
        fs::write(&path, base).unwrap();
        assert!(read(&custom).is_some());
    }
    let log = db.join("000004.log");
    let dup = db.join("000003.sst");
    fs::write(&dup, b"duplicate").unwrap();
    assert!(read(&custom).is_none());
    fs::remove_file(dup).unwrap();
    if fs::hard_link(&log, paths.store.join("test-link")).is_ok() {
        assert!(read(&custom).is_none());
        fs::remove_file(paths.store.join("test-link")).unwrap();
    }
    fs::write(
        &log,
        [
            write_batch(3, SETTINGS, None),
            write_batch(2, SETTINGS, Some(&encoded(INITIAL))),
        ]
        .concat(),
    )
    .unwrap();
    assert!(read(&custom).is_none());
    OpenOptions::new()
        .write(true)
        .open(&log)
        .unwrap()
        .set_len(16 * MIB as u64 + 1)
        .unwrap();
    assert!(read(&custom).is_none());
    assert!(!custom.join("rust-ui.json").exists());
}
#[test]
fn journal_fragments_require_a_complete_record() {
    let head = vec![7; 32768 - 7];
    let source = [frame(&head, 2), frame(&head, 3), frame(&[1, 2, 3], 4)].concat();
    let mut n = 0;
    assert_eq!(
        frames(&source, |v| {
            n += 1;
            assert_eq!(v.len(), head.len() * 2 + 3);
            Some(())
        }),
        Some(())
    );
    assert_eq!(n, 1);
    for size in [1, 5, 7, 32767, 32768, 65536, source.len() - 1] {
        assert!(frames(&source[..size], |_| Some(())).is_none());
    }
    assert!(number(&mut [0xff; 12].as_slice()).is_none());
}
