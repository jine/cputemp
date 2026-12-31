//! Puts the name and version in the file properties of `msitemp.exe`. Only with mingw, which makes the releases.
use std::{env, fs, path::Path, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let var = |name: &str| env::var(name).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") != "windows" || var("CARGO_CFG_TARGET_ENV") != "gnu" {
        return;
    }
    let version = var("CARGO_PKG_VERSION");
    let numbers = format!("{},0", version.replace('.', ","));
    // 0409 is American English, 04b0 (1200) Unicode.
    let text = format!(
        r#"1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Jim Nelin"
      VALUE "FileDescription", "msitemp"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "msitemp"
      VALUE "LegalCopyright", "Copyright (c) 2026 Jim Nelin, MIT License"
      VALUE "OriginalFilename", "msitemp.exe"
      VALUE "ProductName", "msitemp"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let out = var("OUT_DIR");
    let (rc, object) = (Path::new(&out).join("version.rc"), Path::new(&out).join("version.o"));
    fs::write(&rc, text).unwrap();
    let done = Command::new("x86_64-w64-mingw32-windres").arg(&rc).arg(&object).status();
    assert!(done.is_ok_and(|s| s.success()), "x86_64-w64-mingw32-windres failed; it comes with mingw-w64");
    println!("cargo:rustc-link-arg-bins={}", object.display());
}
