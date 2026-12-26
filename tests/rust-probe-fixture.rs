//! 仅供测试目录内的 Rust 运行时回环。既不读取帐号，也不接受任意提示或联网。
use std::io::{Read, Write};
use std::{env, fs};

fn main() {
    let folder = env::current_dir().expect("测试目录无法打开");
    let bin = env::current_exe().expect("未找到离线程序");
    assert!(bin.ends_with("engine/bin/codex-studio-native.exe"));
    assert_eq!(bin.ancestors().nth(3), Some(folder.as_path()));
    assert_eq!(
        env::args().skip(1).collect::<Vec<_>>(),
        ["studio-quality-check"]
    );
    let mode = fs::read_to_string(folder.join(".synthetic-probe")).expect("缺少本机测试标记");
    assert!(matches!(
        mode.as_str(),
        "local-test" | "simulate-lower" | "bad-shape"
    ));
    let mut json = String::new();
    std::io::stdin()
        .take(512)
        .read_to_string(&mut json)
        .expect("离线请求不正确");
    assert!(json.len() < 512 && !json.contains("\"text\""));
    for field in [
        r#""mode":"run""#,
        r#""effort":"low""#,
        r#""model":"gpt-6.3-astra""#,
        r#""consent":"subscription-synthetic-v1""#,
    ] {
        assert!(json.contains(field), "请求不符合测试设定");
    }
    let part = json.split_once("\"seed\":").expect("缺少题号").1;
    let seed = part
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .expect("题号缺失")
        .parse::<u32>()
        .expect("题号无效");
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(".local-calls"))
        .expect("无法记录离线计数");
    writeln!(file, "{seed}").expect("无法写入离线计数");
    let target = if mode == "simulate-lower" {
        "gpt-6-luna"
    } else {
        "gpt-6.3-astra"
    };
    let grade = if mode == "bad-shape" {
        "3,4,5"
    } else {
        "2,2,2,1"
    };
    println!(
        r#"{{"ok":true,"sent":true,"revision":"studio-tasks-v2","model":"gpt-6.3-astra","effort":"low","seed":{seed},"usage":{{"input":100,"cached":10,"output":80,"reasoning":25,"total":180}},"grade":{{"blocks":[{grade}],"text":"SYNTHETIC_PRIVATE"}},"route":{{"v":1,"body":"{target}","headers":{{"private":"SYNTHETIC_PRIVATE"}},"text":"SYNTHETIC_PRIVATE","transport":"http","endStatus":"completed","completed":true}},"raw":"SYNTHETIC_PRIVATE"}}"#
    );
}
