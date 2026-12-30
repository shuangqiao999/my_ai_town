//! 程序里的 Windows 资源：清单（app.manifest）、版本信息，打包时再加上图标。编成
//! 目标文件链进去。图标由 scripts/windows/build.mjs 画好，经 AI_TOWN_WINDOWS_ICON 传进来。
//!
//! windres 按顺序找：环境变量 WINDRES → x86_64-w64-mingw32-windres（Mac 交叉编译，
//! brew install mingw-w64）→ PATH 里的 windres（Windows 本机装 MSYS2/mingw-w64 后有）。
//! 没有 windres 时，MSVC 目标退回 Windows SDK 的 rc.exe（link.exe 直接认它产的 .res）。
use std::{env, fs, path::PathBuf, process::Command};

/// 依次试候选的 windres，第一个能跑的胜出；都找不到返回 None。
fn find_windres() -> Option<String> {
    let candidates: Vec<String> = env::var("WINDRES")
        .ok()
        .into_iter()
        .chain([
            "x86_64-w64-mingw32-windres".to_string(),
            "windres".to_string(),
        ])
        .collect();
    candidates
        .into_iter()
        .find(|tool| Command::new(tool).arg("--version").status().is_ok())
}

/// 没有 windres 时的替代：Windows SDK 的 rc.exe。按顺序找：环境变量 RC →
/// PATH 里的 rc.exe → Windows Kits 各版本里最高的一个 x64\rc.exe。
fn find_rc() -> Option<String> {
    if let Ok(rc) = env::var("RC") {
        if PathBuf::from(&rc).exists() {
            return Some(rc);
        }
    }
    if Command::new("rc.exe")
        .arg("/nologo")
        .arg("?")
        .status()
        .is_ok()
    {
        return Some("rc.exe".into());
    }
    let mut best: Option<(String, String)> = None;
    for kit in [
        r"C:\Program Files (x86)\Windows Kits\10\bin",
        r"C:\Program Files\Windows Kits\10\bin",
    ] {
        let Ok(versions) = fs::read_dir(kit) else {
            continue;
        };
        for dir in versions.flatten() {
            let rc = dir.path().join("x64").join("rc.exe");
            if !rc.exists() {
                continue;
            }
            let name = dir.file_name().to_string_lossy().into_owned();
            if best.as_ref().is_none_or(|(seen, _)| name > *seen) {
                best = Some((name, rc.display().to_string()));
            }
        }
    }
    best.map(|(_, rc)| rc)
}

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-env-changed=AI_TOWN_WINDOWS_ICON");
    println!("cargo:rerun-if-env-changed=AI_TOWN_VERSION");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let here = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let version = env::var("AI_TOWN_VERSION").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").into());
    let mut numbers: Vec<u16> = version
        .split(['.', '-', '+'])
        .filter_map(|part| part.parse().ok())
        .take(4)
        .collect();
    numbers.resize(4, 0);
    let numbers = numbers
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(",");
    // windres 认 / 分隔的路径；资源文件按 UTF-8 读，中文写进版本信息
    let path = |p: PathBuf| p.display().to_string().replace('\\', "/");
    let mut rc = String::from("#pragma code_page(65001)\n");
    if let Ok(icon) = env::var("AI_TOWN_WINDOWS_ICON") {
        println!("cargo:rerun-if-changed={icon}");
        rc += &format!("1 ICON \"{}\"\n", path(icon.into()));
    }
    rc += &format!("1 24 \"{}\"\n", path(here.join("app.manifest")));
    rc += &format!(
        r#"1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "080404B0"
    BEGIN
      VALUE "FileDescription", "AI小镇"
      VALUE "ProductName", "AI小镇"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
      VALUE "OriginalFilename", "AI小镇.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0804, 1200
  END
END
"#
    );
    fs::write(out.join("app.rc"), rc).unwrap();
    // 清单是必需的（tao 按名字导入 SetWindowSubclass，没有它程序打不开）。
    // windres 产 .o；没有它时 MSVC 目标用 SDK 的 rc.exe 产 .res（link.exe 直接认），
    // GNU 目标不认 .res，仍然只要 windres。
    let windres = find_windres();
    let rc = if windres.is_none() && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        find_rc()
    } else {
        None
    };
    let via_rc = windres.is_none();
    let Some(tool) = windres.or(rc) else {
        panic!(
            "找不到资源编译器 windres：Mac 交叉编译请先 brew install mingw-w64；\
             Windows 本机请安装 MSYS2 的 mingw-w64 工具链，或设环境变量 WINDRES 指向它"
        );
    };
    let object = out.join(if via_rc {
        "app-resources.res"
    } else {
        "app-resources.o"
    });
    let mut command = Command::new(&tool);
    let failed = |e: std::io::Error| panic!("运行 {tool} 失败：{e}");
    let status = if !via_rc {
        command
            .args(["-c", "65001", "-O", "coff", "-i"])
            .arg(out.join("app.rc"))
            .arg("-o")
            .arg(&object)
            .status()
            .unwrap_or_else(&failed)
    } else {
        // rc.exe 的顺序是 /fo <输出> <输入>
        command
            .args(["/nologo", "/fo"])
            .arg(&object)
            .arg(out.join("app.rc"))
            .status()
            .unwrap_or_else(&failed)
    };
    assert!(status.success(), "{tool} 没能编译资源");
    println!("cargo:rustc-link-arg-bins={}", object.display());
}
