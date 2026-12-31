//! Reads MSI Center's shared memory, read-only, and writes `now.json`. Sends MSI Center only what `fans` says.
use super::{dir, pipe, settings, speed::Speeds, wide};
use crate::{fans::Fans, msi, reading::Reading, store::Store};
use std::{fs, io, path::Path, ptr::null, time::Duration};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError},
    System::{
        Console::{ATTACH_PARENT_PROCESS, AttachConsole},
        Memory::{
            FILE_MAP_READ, MEMORY_BASIC_INFORMATION, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile,
            VirtualQuery,
        },
        Threading::CreateMutexW,
    },
};

const EVERY: Duration = Duration::from_secs(2);

/// A copy of the whole block.
fn copy_memory(name: &str) -> io::Result<Vec<u8>> {
    // SAFETY: plain Win32 calls; the copy stays inside the region that VirtualQuery reports,
    // and the view and the handle are released on every way out.
    unsafe {
        let mapping = OpenFileMappingW(FILE_MAP_READ, 0, wide(name).as_ptr());
        if mapping.is_null() {
            return Err(io::Error::last_os_error());
        }
        let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
        let result = if view.Value.is_null() {
            Err(io::Error::last_os_error())
        } else {
            let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            let r = if VirtualQuery(view.Value, &mut info, size_of_val(&info)) == 0 {
                Err(io::Error::last_os_error())
            } else {
                let mut copy = vec![0u8; info.RegionSize];
                std::ptr::copy_nonoverlapping(view.Value as *const u8, copy.as_mut_ptr(), copy.len());
                Ok(copy)
            };
            UnmapViewOfFile(view);
            r
        };
        CloseHandle(mapping);
        result
    }
}

/// MSI's own programs take a lock for this. We do not: if we died with it, the engine would notice.
fn read(speeds: Option<&Speeds>) -> Result<Reading, String> {
    let copy = || {
        copy_memory(msi::MEMORY).map_err(|e| match e.raw_os_error() {
            Some(2) => "MSI Center's engine is not running".to_string(),
            Some(5) => "No access to MSI Center's data: administrator rights are needed".to_string(),
            _ => format!("MSI Center's data cannot be opened: {e}"),
        })
    };
    let mut r = msi::settled(copy, || std::thread::sleep(Duration::from_millis(30)))?;
    if let Some(s) = speeds {
        r.speeds = s.read(r.cores.len());
    }
    Ok(r)
}

fn replace(dir: &Path, name: &str, text: &str) -> io::Result<()> {
    let new = dir.join(format!("{name}.new"));
    fs::write(&new, text)?;
    fs::rename(&new, dir.join(name))
}

pub fn run() -> i32 {
    // SAFETY: the handle is meant to live as long as the process.
    unsafe {
        CreateMutexW(null(), 0, wide(r"Local\msitemp-reader").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return 0;
        }
    }
    let dir = &dir();
    let speeds = Speeds::new();
    let mut history = Store::new(dir);
    // Boost is for now, not for ever: every start begins with the fans' own curves.
    settings::set_boost(false);
    let mut fans = Fans::new(dir);
    let mut said = None;
    loop {
        // A write can fail while somebody reads the file. The next one is two seconds away.
        let error = match read(speeds.as_ref()) {
            Ok(mut r) => {
                fans.step(settings::boost(), &mut r, &mut pipe::send);
                let now = serde_json::to_string(&r)
                    .map_err(io::Error::other)
                    .and_then(|s| replace(dir, "now.json", &s))
                    .map_err(|e| format!("now.json cannot be written: {e}"));
                let history = history.add(&r).map_err(|e| format!("The history cannot be written: {e}"));
                now.and(history).err()
            }
            Err(e) => Some(e),
        };
        if said.as_ref() != Some(&error) {
            match &error {
                Some(e) => _ = replace(dir, "error.txt", e),
                None => _ = fs::remove_file(dir.join("error.txt")),
            }
            said = Some(error);
        }
        std::thread::sleep(EVERY);
    }
}

/// One reading to the console it was started from, or to where the output is sent.
pub fn once() -> i32 {
    // SAFETY: no arguments that can be wrong. It fails harmlessly without a console.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    let speeds = Speeds::new();
    // The speeds are measured between two looks.
    std::thread::sleep(Duration::from_secs(1));
    match read(speeds.as_ref()) {
        Ok(r) => {
            println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
            0
        }
        Err(e) => {
            eprintln!("{e}");
            2
        }
    }
}
