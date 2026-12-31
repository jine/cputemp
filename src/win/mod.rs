//! `msitemp.exe`: `reader` (administrator, no window), `once`, and the tray, which is the default.
mod draw;
mod history;
mod paint;
mod pipe;
mod reader;
mod settings;
mod slider;
mod speed;
mod tray;

use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::MAX_PATH,
    UI::Shell::{CSIDL_COMMON_APPDATA, SHGetFolderPathW},
};

/// The folder of `now.json`, as install.ps1 makes it. Windows is asked and not the environment: the reader has
/// administrator rights, and any program can change the user's environment.
pub fn dir() -> PathBuf {
    let mut path = [0u16; MAX_PATH as usize];
    // SAFETY: the buffer has the MAX_PATH characters that the call may write.
    unsafe { SHGetFolderPathW(null_mut(), CSIDL_COMMON_APPDATA as i32, null_mut(), 0, path.as_mut_ptr()) };
    let base: OsString = match path.iter().position(|c| *c == 0) {
        None | Some(0) => r"C:\ProgramData".into(),
        Some(end) => OsString::from_wide(&path[..end]),
    };
    PathBuf::from(base).join("msitemp")
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn run() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["reader"] => reader::run(),
        ["once"] => reader::once(),
        [] | ["tray"] => tray::run(),
        _ => 2,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_folder_is_the_one_that_the_installer_makes() {
        let base = std::env::var("ProgramData").unwrap();
        assert_eq!(super::dir(), std::path::Path::new(&base).join("msitemp"));
    }
}
