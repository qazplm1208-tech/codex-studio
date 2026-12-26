//! 从 Studio 原有仪表盘图标的几何定义生成多尺寸 Windows 图标、文件属性与中文产品名。
//! 只在构建时调用 Windows SDK 资源编译器，不安装任何运行库。
use std::{env, fs, path::PathBuf, process::Command};
fn point(x: f32, y: f32) -> [u32; 4] {
    let (a, b) = ((x - 24.).abs() - 11., (y - 24.).abs() - 11.);
    if a.max(0.).hypot(b.max(0.)) > 13. {
        return [0, 0, 0, 0];
    }
    let line = |x1: f32, y1: f32, x2: f32, y2: f32| {
        let (dx, dy) = (x2 - x1, y2 - y1);
        let t = (((x - x1) * dx + (y - y1) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
        (x - x1 - t * dx).hypot(y - y1 - t * dy)
    };
    let arc = ((x - 24.).hypot(y - 23.6) - 15.).abs() < 1.52 && y <= 29.;
    if arc
        || (x - 10.).hypot(y - 29.) < 1.5
        || (x - 38.).hypot(y - 29.) < 1.5
        || line(15., 35., 33., 35.) < 1.5
        || line(24., 25., 32., 16.) < 1.5
        || (x - 24.).hypot(y - 25.) < 3.25
    {
        [255, 255, 255, 255]
    } else {
        [223, 117, 51, 255]
    }
}
fn icon() -> Vec<u8> {
    let sizes = [16u32, 24, 32, 48, 64, 96, 128, 256];
    let mut data = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut parts = Vec::new();
    for n in sizes {
        let mut bmp = Vec::new();
        for v in [40, n, n * 2, 0x00200001, 0, n * n * 4, 0, 0, 0, 0] {
            bmp.extend_from_slice(&v.to_le_bytes())
        }
        for y in (0..n).rev() {
            for x in 0..n {
                let mut rgba = [0u32; 4];
                let mut count = 0;
                for j in 0..4 {
                    for i in 0..4 {
                        let u = |v, sub| ((v * 4 + sub) as f32 + 0.5) * 12. / n as f32;
                        let c = point(u(x, i), u(y, j));
                        if c[3] > 0 {
                            count += 1
                        }
                        for k in 0..4 {
                            rgba[k] += c[k]
                        }
                    }
                }
                for k in 0..3 {
                    bmp.push((rgba[k] / count.max(1)) as u8)
                }
                bmp.push((rgba[3] / 16) as u8);
            }
        }
        bmp.resize(bmp.len() + (n.div_ceil(32) * 4 * n) as usize, 0);
        data.extend_from_slice(&[n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        data.extend_from_slice(&(bmp.len() as u32).to_le_bytes());
        data.extend_from_slice(&(6 + sizes.len() as u32 * 16 + parts.len() as u32).to_le_bytes());
        parts.extend_from_slice(&bmp);
    }
    data.extend(parts);
    data
}
pub fn windows_exe(bin: &str, title: &str, stem: &str, crate_version: &str) {
    println!("cargo:rerun-if-changed=../../desktop/resources/app/package.json");
    let release = include_str!("../desktop/resources/app/package.json");
    let version = release
        .lines()
        .find_map(|s| s.trim().strip_prefix("\"version\":"))
        .map(|v| v.trim().trim_end_matches(',').trim_matches('"'))
        .expect("产品版本声明缺失");
    assert!(
        version == crate_version
            || version
                .split_once("-c")
                .is_some_and(|(core, _)| core == crate_version),
        "模块与发行版本不一致"
    );
    println!("cargo:rerun-if-changed=../windows-brand.rs");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let target = PathBuf::from(env::var_os("OUT_DIR").expect("没有构建目录"));
    let parts: Vec<_> = version
        .replace("-c", ".")
        .split('.')
        .map(|n| n.parse::<u16>().expect("Windows 版本号无效").to_string())
        .collect();
    assert_eq!(parts.len(), 4, "Windows 文件版本须为四段");
    let numbers = parts.join(",");
    let task = target.join(format!("{bin}.res"));
    let rc = format!(
        r#"#pragma code_page(65001)
LANGUAGE 0x04, 0x02
1 ICON "studio.ico"
1 VERSIONINFO
 FILEVERSION {numbers}
 PRODUCTVERSION {numbers}
 FILEFLAGSMASK 0x3fL
 FILEFLAGS 0
 FILEOS 0x40004
 FILETYPE 0x1L
 FILESUBTYPE 0
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "080404B0"
  BEGIN
   VALUE "CompanyName", "qazplm1208-tech\0"
   VALUE "FileDescription", "{title}\0"
   VALUE "FileVersion", "{version}\0"
   VALUE "InternalName", "{bin}\0"
   VALUE "LegalCopyright", "Codex Studio 贡献者。附有第三方许可。\0"
   VALUE "OriginalFilename", "{stem}.exe\0"
   VALUE "ProductName", "Codex Studio\0"
   VALUE "ProductVersion", "{version}\0"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x0804, 1200
 END
END
"#
    );
    let ico = target.join("studio.ico");
    fs::write(ico, icon()).expect("无法创建 Studio 图标");
    let script = format!("{bin}.rc");
    fs::write(target.join(&script), rc).expect("无法保存 Windows 资源说明");
    let result = Command::new("rc.exe")
        .current_dir(&target)
        .args(["/nologo", "/c65001", "/fo"])
        .arg(&task)
        .arg(script)
        .output()
        .expect("请使用包含 Windows SDK 的 MSVC 开发环境。");
    assert!(
        result.status.success(),
        "编译 Windows 产品资源失败：{} {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    println!("cargo:rustc-link-arg-bin={bin}={}", task.display());
}
