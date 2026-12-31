//! The user's choices for the small window, in the registry.
use super::wide;
use std::ptr::null_mut;
use windows_sys::Win32::System::Registry::*;

const KEY: &str = if cfg!(test) { r"Software\msitemp-test-settings" } else { r"Software\msitemp" };

const BOOST: &str = "Boost";

pub fn number(key: &str, name: &str) -> Option<i32> {
    let (mut v, mut size) = (0i32, 4u32);
    // SAFETY: the buffer has the four bytes that `size` says.
    let error = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut v).cast(),
            &mut size,
        )
    };
    (error == 0).then_some(v)
}

fn set(name: &str, v: i32) {
    // SAFETY: the pointers outlive the call, and the size is that of the number.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(KEY).as_ptr(),
            wide(name).as_ptr(),
            REG_DWORD,
            (&raw const v).cast(),
            4,
        )
    };
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub on_top: bool,
    /// Whether the small window was showing, for the next start.
    pub open: bool,
    /// Of the whole small window, in percent.
    pub opacity: i32,
    /// Where the user dragged the window.
    pub at: Option<(i32, i32)>,
}

/// Whether the user wants the case fans at 100 %. The tray sets it, and the reader looks at it. Any program of the user can write this, so it is only ever yes or no.
pub fn boost() -> bool {
    number(KEY, BOOST) == Some(1)
}

pub fn set_boost(on: bool) {
    set(BOOST, on as i32);
}

impl Settings {
    pub const LEAST: i32 = 20;
    pub const fn new() -> Self {
        Self { on_top: false, open: false, opacity: 100, at: None }
    }
    pub fn load() -> Self {
        let n = |name| number(KEY, name);
        Self {
            on_top: n("OnTop") == Some(1),
            open: n("Open") == Some(1),
            opacity: n("Background").unwrap_or(100).clamp(Self::LEAST, 100),
            at: n("X").zip(n("Y")),
        }
    }
    pub fn save(&self) {
        set("OnTop", self.on_top as i32);
        set("Open", self.open as i32);
        set("Background", self.opacity);
        if let Some((x, y)) = self.at {
            set("X", x);
            set("Y", y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_come_back() {
        assert_eq!(Settings::load(), Settings::new());
        let s = Settings { on_top: true, open: true, opacity: 35, at: Some((-1200, 40)) };
        s.save();
        assert!(!boost());
        set_boost(true);
        assert!(boost());
        assert_eq!(Settings::load(), s);
        set("Background", 0);
        assert_eq!(Settings::load().opacity, 20);
        // SAFETY: a key that only this test uses.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(KEY).as_ptr()) };
    }
}
