use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_AUTHORS");

    if env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() != "windows" {
        return;
    }

    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string());
    let author = env::var("CARGO_PKG_AUTHORS")
        .ok()
        .map(|s| s.split(':').next().unwrap_or("").trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Lunqasd1337".to_string());

    let mut nums = version
        .split(['.', '-', '+'])
        .filter_map(|p| p.parse::<u16>().ok());
    let major = nums.next().unwrap_or(0);
    let minor = nums.next().unwrap_or(0);
    let patch = nums.next().unwrap_or(0);
    let file_ver_num = format!("{major},{minor},{patch},0");
    let file_ver_str = format!("{major}.{minor}.{patch}.0");

    let description = format!(
        "LunqDebloater v{version} - Native Windows 11 26H2 UWP/MSIX Debloater by {author}"
    );
    let copyright = format!("Copyright (c) 2026 {author}");

    let rc_content = format!(
        r#"#pragma code_page(65001)

1 VERSIONINFO
FILEVERSION {file_ver_num}
PRODUCTVERSION {file_ver_num}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "{author}\0"
            VALUE "FileDescription", "{description}\0"
            VALUE "FileVersion", "{file_ver_str}\0"
            VALUE "InternalName", "lunq-debloater\0"
            VALUE "LegalCopyright", "{copyright}\0"
            VALUE "OriginalFilename", "lunq-debloater.exe\0"
            VALUE "ProductName", "LunqDebloater\0"
            VALUE "ProductVersion", "{version}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let rc_path = out_dir.join("version_info.rc");
    let res_path = out_dir.join("version_info.res");

    fs::write(&rc_path, rc_content).expect("failed to write version_info.rc");

    let rc_bin = locate_rc_exe();
    let status = Command::new(&rc_bin)
        .args(["/nologo", "/fo"])
        .arg(&res_path)
        .arg(&rc_path)
        .status()
        .unwrap_or_else(|e| panic!("failed to invoke {}: {e}", rc_bin.display()));

    if !status.success() {
        panic!("rc.exe failed with status {status}");
    }

    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}

fn locate_rc_exe() -> PathBuf {
    if Command::new("rc.exe")
        .arg("/?")
        .output()
        .is_ok()
    {
        return PathBuf::from("rc.exe");
    }

    let fallback = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\rc.exe");
    if fallback.is_file() {
        return fallback.to_path_buf();
    }

    PathBuf::from("rc.exe")
}
