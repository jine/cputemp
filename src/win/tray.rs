//! The icon in the tray and what happens when it is clicked. Runs without administrator rights.
use super::{
    dir,
    draw::{self, Shape},
    history,
    settings::{self, Settings},
    slider, wide,
};
use crate::{
    reading::{Freshness, Reading, freshness, unix_now},
    watch::{ALERT_AT, Alert, History},
};
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
    sync::atomic::{AtomicU32, Ordering},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{LibraryLoader::GetModuleHandleW, Registry::*, Threading::CreateMutexW},
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

const CLICKED: u32 = WM_APP + 1;
const AUTOSTART: usize = 1;
const EXIT: usize = 2;
const HISTORY: usize = 3;
const ON_TOP: usize = 4;
const BOOST: usize = 5;
const OPACITY: usize = 6;
const GITHUB: usize = 7;
/// What Windows starts at logon.
const RUN: &str = "Run";
/// Where Windows notes that the user has switched such a program off. The value in `RUN` stays.
const APPROVED: &str = r"Explorer\StartupApproved\Run";
/// Whether the taskbar is light.
const THEME: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
/// Explorer sends this when it has restarted and lost all icons.
static TASKBAR: AtomicU32 = AtomicU32::new(0);

struct State {
    now: Result<Reading, String>,
    history: History,
    alert: Alert,
    icon: HICON,
    /// What the icon shows: temperature, size, and whether the taskbar is light.
    shown: Option<(Option<i32>, i32, bool)>,
    hidden_at: u64,
    set: Settings,
    shape: Shape,
    /// Of the screen that the small window is on, 1 at 96 DPI.
    scale: f32,
    /// Where the window was when the user began to drag it.
    dragged_from: (i32, i32),
}

thread_local! {
    static STATE: RefCell<State> = const {
        RefCell::new(State {
            now: Err(String::new()),
            history: History::new(),
            alert: Alert::new(),
            icon: null_mut(),
            shown: None,
            hidden_at: 0,
            set: Settings::new(),
            shape: Shape::START,
            scale: 1.0,
            dragged_from: (0, 0),
        })
    };
}

fn load() -> Result<Reading, String> {
    let dir = dir();
    let why = match std::fs::read_to_string(dir.join("now.json")) {
        Err(_) => "No reading yet. Is the task \"msitemp reader\" running?".into(),
        Ok(s) => match serde_json::from_str::<Reading>(&s) {
            Err(e) => format!("now.json cannot be read: {e}"),
            Ok(r) => match freshness(r.time, unix_now()) {
                Freshness::Fresh => return Ok(r),
                Freshness::Old(s) => format!("The last reading is {s} s old."),
                Freshness::Future(_) => "The last reading is from the future.".into(),
            },
        },
    };
    Err(match std::fs::read_to_string(dir.join("error.txt")) {
        Ok(e) => format!("{why} {}", e.trim()),
        Err(_) => why,
    })
}

fn copy_to(to: &mut [u16], s: &str) {
    let mut w: Vec<u16> = s.encode_utf16().take(to.len() - 1).collect();
    w.push(0);
    to[..w.len()].copy_from_slice(&w);
}

fn notify_data(window: HWND) -> NOTIFYICONDATAW {
    // SAFETY: an all-zero NOTIFYICONDATAW is valid.
    let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = window;
    d.uID = 1;
    d
}

/// Reads again, and brings the icon, the tip and the window up to date.
fn refresh(window: HWND) {
    // Shell_NotifyIconW can send messages back to us, so STATE is not borrowed while it runs.
    let (data, old_icon) = STATE.with_borrow_mut(|s| {
        s.now = load();
        let cpu = s.now.as_ref().ok().and_then(|r| r.cpu);
        if let Ok(r) = &s.now {
            s.shape.grow(r);
            if let Some(c) = cpu {
                s.history.add(r.time, c);
            }
        }
        let mut d = notify_data(window);
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        d.uCallbackMessage = CLICKED;
        // SAFETY: plain Win32 calls with a window of our own.
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(window)) }.max(16);
        let mut old = null_mut();
        let light = settings::number(THEME, "SystemUsesLightTheme") == Some(1);
        if s.shown != Some((cpu, size, light))
            && let Some(c) = draw::icon(cpu, size, light)
        {
            old = std::mem::replace(&mut s.icon, c.icon());
            s.shown = Some((cpu, size, light));
        }
        d.hIcon = s.icon;
        let tip = match (&s.now, cpu) {
            (Err(why), _) => why.clone(),
            (Ok(_), None) => "MSI Center reports no CPU temperature".into(),
            (Ok(r), Some(c)) => {
                let power = r.power.map_or(String::new(), |p| format!(", {p:.0} W"));
                format!("CPU {c} °C{power}")
            }
        };
        copy_to(&mut d.szTip, &tip);
        if s.alert.step(cpu, unix_now()) {
            d.uFlags |= NIF_INFO;
            d.dwInfoFlags = NIIF_WARNING;
            copy_to(&mut d.szInfoTitle, &format!("The CPU is at {} °C", cpu.unwrap_or(ALERT_AT)));
            copy_to(&mut d.szInfo, "It has been this hot for half a minute.");
        }
        (d, old)
    });
    // SAFETY: `data` is filled in above; the old icon is no longer used once the new one is set.
    unsafe {
        // A failure does not tell whether Explorer has the icon: it may only have been too busy to answer.
        // So both are tried, every time.
        let ok = Shell_NotifyIconW(NIM_MODIFY, &data) != 0 || Shell_NotifyIconW(NIM_ADD, &data) != 0;
        if !ok && data.uFlags & NIF_INFO != 0 {
            // Nobody saw the notification, so it is still to be given.
            STATE.with_borrow_mut(|s| s.alert = Alert::new());
        }
        if !old_icon.is_null() {
            DestroyIcon(old_icon);
        }
        if IsWindowVisible(window) != 0 {
            paint(window);
        }
    }
}

/// Draws the small window anew. It also gets the size that it needs, but stays where it is.
fn paint(window: HWND) {
    let (picture, opacity) = STATE.with_borrow(|s| {
        let now = s.now.as_ref().map_err(String::as_str);
        (draw::popup(now, &s.history, s.shape, s.scale), s.set.opacity)
    });
    let Some(c) = picture else { return };
    c.finish();
    let size = SIZE { cx: c.width, cy: c.height };
    let from = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: (255 * opacity / 100) as u8,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    // SAFETY: everything pointed to outlives the call.
    unsafe {
        UpdateLayeredWindow(window, null_mut(), null(), &size, c.dc, &from, 0, &blend, ULW_ALPHA);
    }
}

fn change(work: impl FnOnce(&mut Settings)) {
    let set = STATE.with_borrow_mut(|s| {
        work(&mut s.set);
        s.set
    });
    set.save();
}

unsafe fn hide(window: HWND) {
    unsafe { ShowWindow(window, SW_HIDE) };
    change(|s| s.open = false);
}

/// Shows the small window where the user has dragged it, or else at the mouse.
unsafe fn show(window: HWND, take_focus: bool) {
    unsafe {
        let (at, shape) = STATE.with_borrow(|s| (s.set.at, s.shape));
        let mut mouse = POINT { x: 0, y: 0 };
        GetCursorPos(&mut mouse);
        let near = at.map_or(mouse, |(x, y)| POINT { x: x + 40, y: y + 20 });
        let monitor = MonitorFromPoint(near, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut mi);
        let (mut dpi, mut dpi_y) = (96, 96);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        let scale = dpi as f32 / 96.0;
        let (w, h) = ((draw::WIDTH * scale).round() as i32, (shape.height() * scale).round() as i32);
        let work = mi.rcWork;
        // A window that was dragged may touch the edge; one of ours keeps a distance.
        let gap = if at.is_some() { 0 } else { 10 };
        let (x, y) = at.unwrap_or((mouse.x - w / 2, mouse.y - h - gap));
        let x = x.min(work.right - w - gap).max(work.left + gap);
        let y = y.min(work.bottom - h - gap).max(work.top + gap);
        SetWindowPos(window, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
        // After the move, which can bring a WM_DPICHANGED.
        STATE.with_borrow_mut(|s| s.scale = scale);
        paint(window);
        ShowWindow(window, if take_focus { SW_SHOW } else { SW_SHOWNOACTIVATE });
        if take_focus {
            SetForegroundWindow(window);
        }
    }
    change(|s| s.open = true);
}

fn position(window: HWND) -> (i32, i32) {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: a window of our own.
    unsafe { GetWindowRect(window, &mut r) };
    (r.left, r.top)
}

unsafe fn toggle(window: HWND) {
    unsafe {
        // The click on the icon has already hidden the window by taking the focus from it.
        let just_hidden = STATE.with_borrow(|s| tick().saturating_sub(s.hidden_at) < 300);
        if IsWindowVisible(window) != 0 || just_hidden {
            hide(window);
        } else {
            show(window, true);
        }
    }
}

pub fn tick() -> u64 {
    // SAFETY: takes nothing and cannot fail.
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

fn key(name: &str) -> Vec<u16> {
    let base = if cfg!(test) { TEST_KEY } else { r"Software\Microsoft\Windows\CurrentVersion" };
    wide(&format!(r"{base}\{name}"))
}

/// Our value under this key, if it is there and of this kind.
fn value(name: &str, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u16>> {
    let mut v = vec![0u16; 0x8000];
    let mut size = (v.len() * 2) as u32;
    // SAFETY: `size` is that of the buffer, in bytes, and says afterwards how much was written.
    let error = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key(name).as_ptr(),
            wide("msitemp").as_ptr(),
            kind,
            null_mut(),
            v.as_mut_ptr().cast(),
            &mut size,
        )
    };
    v.truncate(size as usize / 2);
    (error == 0).then_some(v)
}

fn command() -> Option<Vec<u16>> {
    std::env::current_exe().ok().map(|exe| wide(&format!("\"{}\" tray", exe.display())))
}

/// Whether Windows will start this very program. It will not if the value names another file, or if the first
/// byte of the note is odd: then the user has switched it off, in Task Manager for example.
fn autostart() -> bool {
    let run = value(RUN, RRF_RT_REG_SZ);
    let off = value(APPROVED, RRF_RT_REG_BINARY).is_some_and(|v| v.first().is_some_and(|b| b & 1 == 1));
    run.is_some() && run == command() && !off
}

fn set_autostart(on: bool) {
    let (key, name, approved) = (key(RUN), wide("msitemp"), key(APPROVED));
    // SAFETY: the pointers outlive the calls, and the size is that of the text with its zero.
    unsafe {
        // The choice made here is the newest one.
        RegDeleteKeyValueW(HKEY_CURRENT_USER, approved.as_ptr(), name.as_ptr());
        if !on {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
        } else if let Some(v) = command() {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                v.as_ptr().cast(),
                (v.len() * 2) as u32,
            );
        }
    }
}

unsafe fn menu(window: HWND) {
    unsafe {
        let on = autostart();
        let (set, boost, why) = STATE.with_borrow(|s| {
            let r = s.now.as_ref().ok();
            (s.set, r.and_then(|r| r.boost), r.and_then(|r| r.fan_error.clone()))
        });
        let wanted = settings::boost();
        let tick = |on| if on { MF_CHECKED } else { 0 };
        let m = CreatePopupMenu();
        AppendMenuW(m, 0, HISTORY, wide("History").as_ptr());
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        AppendMenuW(m, tick(set.on_top), ON_TOP, wide("Show on top").as_ptr());
        slider::add(m, OPACITY);
        if boost.is_some() {
            AppendMenuW(m, tick(wanted), BOOST, wide("Boost case fans").as_ptr());
            if let Some(why) = why {
                AppendMenuW(m, MF_GRAYED, 0, wide(&why).as_ptr());
            }
        }
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        AppendMenuW(m, if on { MF_CHECKED } else { 0 }, AUTOSTART, wide("Start with Windows").as_ptr());
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        AppendMenuW(m, 0, GITHUB, wide("Go to GitHub").as_ptr());
        AppendMenuW(m, 0, EXIT, wide("Exit").as_ptr());
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        let version = wide(concat!("msitemp ", env!("CARGO_PKG_VERSION")));
        AppendMenuW(m, MF_GRAYED, 0, version.as_ptr());
        // Without this the menu stays when one clicks beside it.
        SetForegroundWindow(window);
        let chosen = slider::track(m, OPACITY, window, set.opacity, |window, percent| {
            STATE.with_borrow_mut(|s| s.set.opacity = percent);
            paint(window);
        });
        // The opacity, which is not saved at every move.
        change(|_| ());
        DestroyMenu(m);
        match chosen {
            HISTORY => history::open(),
            AUTOSTART => set_autostart(!on),
            ON_TOP => {
                change(|s| s.on_top = !s.on_top);
                // From the icon the window may be hidden, and then this is to see it.
                if !set.on_top && IsWindowVisible(window) == 0 {
                    show(window, false);
                }
                paint(window);
            }
            BOOST => settings::set_boost(!wanted),
            GITHUB => {
                let page = wide(env!("CARGO_PKG_REPOSITORY"));
                ShellExecuteW(window, wide("open").as_ptr(), page.as_ptr(), null(), null(), SW_SHOWNORMAL);
            }
            EXIT => _ = DestroyWindow(window),
            _ => {}
        }
    }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_TIMER => refresh(window),
            CLICKED => match l as u32 {
                WM_LBUTTONUP => toggle(window),
                WM_RBUTTONUP => menu(window),
                _ => {}
            },
            WM_ACTIVATE if w & 0xFFFF == WA_INACTIVE as usize => {
                if IsWindowVisible(window) != 0 && !STATE.with_borrow(|s| s.set.on_top) {
                    ShowWindow(window, SW_HIDE);
                    STATE.with_borrow_mut(|s| s.hidden_at = tick());
                }
            }
            WM_LBUTTONDOWN => {
                // As if it were the title: Windows does the rest.
                ReleaseCapture();
                SendMessageW(window, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
            }
            WM_RBUTTONUP => menu(window),
            WM_MEASUREITEM => slider::measure(l),
            WM_DRAWITEM => slider::draw(l),
            WM_ENTERSIZEMOVE => {
                let at = position(window);
                STATE.with_borrow_mut(|s| s.dragged_from = at);
            }
            WM_EXITSIZEMOVE => {
                let at = position(window);
                if STATE.with_borrow(|s| s.dragged_from) != at {
                    change(|s| s.at = Some(at));
                }
            }
            // Dragged to a screen with another scale.
            WM_DPICHANGED => {
                STATE.with_borrow_mut(|s| s.scale = (w & 0xFFFF) as f32 / 96.0);
                if IsWindowVisible(window) != 0 {
                    paint(window);
                }
            }
            WM_KEYDOWN if w == 0x1B => hide(window),
            // Alt+F4 closes the small window, not the program.
            WM_CLOSE => hide(window),
            WM_DESTROY => {
                Shell_NotifyIconW(NIM_DELETE, &notify_data(window));
                PostQuitMessage(0);
            }
            m if m != 0 && m == TASKBAR.load(Ordering::Relaxed) => refresh(window),
            _ => return DefWindowProcW(window, message, w, l),
        }
        0
    }
}

pub fn run() -> i32 {
    // SAFETY: the usual start of a Win32 program; every pointer outlives its call.
    unsafe {
        CreateMutexW(null(), 0, wide(r"Local\msitemp-tray").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return 0;
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        TASKBAR.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Ordering::Relaxed);
        let instance = GetModuleHandleW(null());
        let name = wide("msitemp");
        let mut class: WNDCLASSW = std::mem::zeroed();
        class.lpfnWndProc = Some(procedure);
        class.hInstance = instance;
        class.lpszClassName = name.as_ptr();
        class.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
            name.as_ptr(),
            name.as_ptr(),
            WS_POPUP,
            0,
            0,
            draw::WIDTH as i32,
            100,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            return 1;
        }
        STATE.with_borrow_mut(|s| s.set = Settings::load());
        refresh(window);
        if STATE.with_borrow(|s| s.set.on_top && s.set.open) {
            show(window, false);
        }
        SetTimer(window, 1, 2000, None);
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        0
    }
}

/// The tests must not touch what Windows really starts.
const TEST_KEY: &str = r"Software\msitemp-test";

#[cfg(test)]
mod tests {
    use super::*;

    fn write(name: &str, kind: REG_VALUE_TYPE, bytes: &[u8]) {
        let (key, value) = (key(name), wide("msitemp"));
        // SAFETY: the pointers outlive the call, and the size is that of the bytes.
        let error = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                kind,
                bytes.as_ptr().cast(),
                bytes.len() as u32,
            )
        };
        assert_eq!(error, 0);
    }

    #[test]
    fn the_menu_says_what_windows_will_do() {
        assert!(!autostart());
        set_autostart(true);
        assert!(autostart());
        // switched off in Task Manager, and on again there
        write(APPROVED, REG_BINARY, &[3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(!autostart());
        write(APPROVED, REG_BINARY, &[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(autostart());
        // switched off there, and on again here
        write(APPROVED, REG_BINARY, &[3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
        set_autostart(true);
        assert!(autostart());
        // another file, which may be gone
        let other: Vec<u8> =
            wide(r#""C:\Old\msitemp.exe" tray"#).iter().flat_map(|c| c.to_le_bytes()).collect();
        write(RUN, REG_SZ, &other);
        assert!(!autostart());
        set_autostart(true);
        assert!(autostart());
        set_autostart(false);
        assert!(!autostart());
        // SAFETY: a key that only this test uses.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(TEST_KEY).as_ptr()) };
    }
}
