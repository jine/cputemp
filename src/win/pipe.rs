//! One command to MSI Center's engine, as MSI's own programs send it: a message in UTF-16 without a zero at the end.
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Storage::FileSystem::SECURITY_IDENTIFICATION,
    System::Pipes::{PIPE_NOWAIT, PIPE_READMODE_MESSAGE, PeekNamedPipe, SetNamedPipeHandleState},
};

const PIPE: &str = r"\\.\pipe\MSI_CC_Engine";
const NAP: Duration = Duration::from_millis(50);

fn connect(pipe: &str) -> Result<File, String> {
    let until = Instant::now() + Duration::from_secs(1);
    loop {
        // Any program can make a pipe with this name while MSI Center is not running. It may see who we are, but it
        // must not be able to act with our administrator rights.
        let file =
            OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(pipe);
        match file {
            Ok(f) => return Ok(f),
            // Busy with somebody else, or between two of them.
            Err(_) if Instant::now() < until => std::thread::sleep(NAP),
            Err(e) => return Err(format!("MSI Center does not listen: {e}")),
        }
    }
}

/// Waits for the answer, but not for ever: the readings must go on. What it says is no proof that it was done.
pub fn send(command: &str) -> Result<(), String> {
    send_to(PIPE, command)
}

fn send_to(pipe: &str, command: &str) -> Result<(), String> {
    let mut file = connect(pipe)?;
    let failed = |e| format!("MSI Center cannot be told anything: {e}");
    // Nor does it wait when nobody takes the message.
    let mode = PIPE_READMODE_MESSAGE | PIPE_NOWAIT;
    // SAFETY: the handle is that of the open file, and the number outlives the call.
    if unsafe { SetNamedPipeHandleState(file.as_raw_handle(), &mode, null(), null()) } == 0 {
        return Err(failed(std::io::Error::last_os_error()));
    }
    let bytes: Vec<u8> = command.encode_utf16().flat_map(u16::to_le_bytes).collect();
    file.write_all(&bytes).map_err(failed)?;
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        let mut waiting = 0;
        // SAFETY: as above; nothing is copied.
        let ok = unsafe {
            PeekNamedPipe(file.as_raw_handle(), null_mut(), 0, null_mut(), &mut waiting, null_mut())
        };
        if ok == 0 {
            return Err(failed(std::io::Error::last_os_error()));
        }
        if waiting > 0 {
            let _ = file.read(&mut [0; 4096]);
            return Ok(());
        }
        std::thread::sleep(NAP);
    }
    Err("MSI Center did not answer".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win::wide;
    use windows_sys::Win32::{Foundation::*, Storage::FileSystem::*, System::Pipes::*};

    #[test]
    fn a_command_arrives_as_it_is() {
        let name = format!(r"\\.\pipe\cputemp-test-{}", std::process::id());
        assert!(send_to(&name, "x").unwrap_err().contains("does not listen"));
        // SAFETY: a pipe of our own; the buffers have the sizes that are given.
        let pipe = unsafe {
            CreateNamedPipeW(
                wide(&name).as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE,
                1,
                4096,
                4096,
                0,
                null(),
            )
        } as usize;
        let engine = std::thread::spawn(move || unsafe {
            let pipe = pipe as HANDLE;
            ConnectNamedPipe(pipe, null_mut());
            let (mut b, mut n) = ([0u8; 200], 0);
            assert_ne!(ReadFile(pipe, b.as_mut_ptr(), 200, &mut n, null_mut()), 0);
            // While it takes the rights of the caller, it must get no more than its name.
            WriteFile(pipe, [b'S', 0].as_ptr(), 2, &mut 0, null_mut());
            FlushFileBuffers(pipe);
            CloseHandle(pipe);
            b[..n as usize].to_vec()
        });
        assert_eq!(send_to(&name, "Set;5;"), Ok(()));
        assert_eq!(engine.join().unwrap(), b"S\0e\0t\0;\x005\0;\0");
    }
}
