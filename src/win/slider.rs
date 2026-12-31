//! A menu with a slider in it. Windows has none, so the item is drawn here, and the mouse is taken from the menu
//! while it is on the slider: that also keeps the menu open.
use super::{
    paint::{Align, Area, Canvas, Colour},
    settings::Settings,
    wide,
};
use std::{cell::Cell, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::Threading::GetCurrentThreadId,
    UI::{Controls::*, HiDpi::*, WindowsAndMessaging::*},
};

/// What the item needs, at 96 DPI. Windows makes it wider when the others are.
const SIZE: (f32, f32) = (198.0, 28.0);
/// From the item's left side, in line with the other names, and to the slider.
const NAME: f32 = 19.0;
const BAR: Area = Area::new(82.0, 0.0, 84.0, SIZE.1);
const ACCENT: Colour = 0xFF33_8CED;

#[derive(Clone, Copy)]
struct Open {
    menu: HMENU,
    id: u32,
    owner: HWND,
    value: i32,
    sliding: bool,
    /// The colour of the menu, taken from it before anything is drawn.
    back: Option<COLORREF>,
    changed: fn(HWND, i32),
}

thread_local! {
    static OPEN: Cell<Option<Open>> = const { Cell::new(None) };
}

fn at(x: f32) -> i32 {
    let part = ((x - BAR.x) / BAR.w).clamp(0.0, 1.0);
    Settings::LEAST + (part * (100 - Settings::LEAST) as f32).round() as i32
}

pub unsafe fn add(menu: HMENU, id: usize) {
    unsafe { AppendMenuW(menu, MF_OWNERDRAW, id, std::ptr::null()) };
}

/// Shows the menu and says what was chosen. `changed` hears every move of the slider.
pub unsafe fn track(menu: HMENU, id: usize, owner: HWND, value: i32, changed: fn(HWND, i32)) -> usize {
    unsafe {
        OPEN.set(Some(Open { menu, id: id as u32, owner, value, sliding: false, back: None, changed }));
        let mut at = POINT { x: 0, y: 0 };
        GetCursorPos(&mut at);
        let hook = SetWindowsHookExW(WH_MSGFILTER, Some(filter), null_mut(), GetCurrentThreadId());
        let how = TPM_RETURNCMD | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, how, at.x, at.y, 0, owner, std::ptr::null());
        UnhookWindowsHookEx(hook);
        OPEN.set(None);
        chosen as usize
    }
}

fn scale(owner: HWND) -> f32 {
    // SAFETY: a window of our own.
    unsafe { GetDpiForWindow(owner).max(96) as f32 / 96.0 }
}

pub unsafe fn measure(l: LPARAM) {
    let Some(o) = OPEN.get() else { return };
    // SAFETY: what WM_MEASUREITEM brings.
    let m = unsafe { &mut *(l as *mut MEASUREITEMSTRUCT) };
    let k = scale(o.owner);
    (m.itemWidth, m.itemHeight) = ((SIZE.0 * k) as u32, (SIZE.1 * k) as u32);
}

pub unsafe fn draw(l: LPARAM) {
    // SAFETY: what WM_DRAWITEM brings.
    let d = unsafe { &*(l as *const DRAWITEMSTRUCT) };
    let Some(mut o) = OPEN.get().filter(|o| o.id == d.itemID) else { return };
    if o.back.is_none() {
        // SAFETY: the device context is that of the menu.
        let c = unsafe { GetPixel(d.hDC, d.rcItem.left + 2, d.rcItem.top + 2) };
        o.back = Some(if c == CLR_INVALID { unsafe { GetSysColor(COLOR_MENU) } } else { c });
        OPEN.set(Some(o));
    }
    paint(&o, d.hDC, d.rcItem);
}

fn paint(o: &Open, dc: HDC, r: RECT) {
    let k = scale(o.owner);
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let Some(c) = Canvas::new(w, h, k) else { return };
    let b = o.back.unwrap_or(0xF0_F0F0);
    let back = 0xFF00_0000 | (b & 0xFF) << 16 | b & 0xFF00 | b >> 16 & 0xFF;
    let light = (b & 0xFF) + (b >> 8 & 0xFF) + (b >> 16 & 0xFF) > 380;
    let ink = if light { 0xFF1A_1A1A } else { 0xFFF3_F3F3 };
    c.fill(Area::new(0.0, 0.0, w as f32 / k, h as f32 / k), back);
    c.text("Opacity", Area::new(NAME, 0.0, 70.0, SIZE.1), 12.0, false, ink, Align::Left);
    let part = (o.value - Settings::LEAST) as f32 / (100 - Settings::LEAST) as f32;
    let (middle, knob) = (SIZE.1 / 2.0, BAR.x + part * BAR.w);
    c.round(Area::new(BAR.x, middle - 2.0, BAR.w, 4.0), 2.0, 0xFF9A_9A9A);
    c.round(Area::new(BAR.x, middle - 2.0, knob - BAR.x + 0.1, 4.0), 2.0, ACCENT);
    c.round(Area::new(knob - 7.0, middle - 7.0, 14.0, 14.0), 7.0, ACCENT);
    c.round(Area::new(knob - 4.0, middle - 4.0, 8.0, 8.0), 4.0, 0xFFFF_FFFF);
    let label = Area::new(BAR.x + BAR.w + 4.0, 0.0, 38.0, SIZE.1);
    c.text(&format!("{}%", o.value), label, 12.0, false, ink, Align::Right);
    c.finish();
    // SAFETY: both device contexts are alive.
    unsafe { BitBlt(dc, r.left, r.top, w, h, c.dc, 0, 0, SRCCOPY) };
}

/// Sees every message before the menu does. True keeps it from the menu.
fn mouse(m: &MSG) -> bool {
    let Some(mut o) = OPEN.get() else { return false };
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: the menu is open, and Windows finds its window.
    let found = unsafe {
        let n = GetMenuItemCount(o.menu);
        (0..n)
            .find(|i| GetMenuItemID(o.menu, *i) == o.id)
            .is_some_and(|i| GetMenuItemRect(null_mut(), o.menu, i as u32, &mut r) != 0)
    };
    // SAFETY: takes values only.
    let on = found && unsafe { PtInRect(&r, m.pt) } != 0;
    match m.message {
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if on => o.sliding = true,
        WM_MOUSEMOVE if o.sliding => {}
        WM_LBUTTONUP if o.sliding => o.sliding = false,
        // Would choose the item and close the menu.
        WM_LBUTTONUP | WM_RBUTTONUP => return on,
        _ => return false,
    }
    let value = at((m.pt.x - r.left) as f32 / scale(o.owner));
    let new = value != o.value;
    o.value = value;
    OPEN.set(Some(o));
    if new {
        (o.changed)(o.owner, value);
        // SAFETY: the window of the menu, which lies under the middle of the item.
        unsafe {
            let window = WindowFromPoint(POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 });
            let mut w = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            // The class of all menus. Something else may lie above it.
            let mut class = [0u16; 7];
            GetClassNameW(window, class.as_mut_ptr(), 7);
            if class[..] == wide("#32768")[..] && GetWindowRect(window, &mut w) != 0 {
                let dc = GetWindowDC(window);
                let r = RECT {
                    left: r.left - w.left,
                    top: r.top - w.top,
                    right: r.right - w.left,
                    bottom: r.bottom - w.top,
                };
                paint(&o, dc, r);
                ReleaseDC(window, dc);
            }
        }
    }
    true
}

unsafe extern "system" fn filter(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: with this code, `l` points to a message.
    unsafe {
        if code == MSGF_MENU as i32 && mouse(&*(l as *const MSG)) {
            return 1;
        }
        CallNextHookEx(null_mut(), code, w, l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "system" fn procedure(window: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe {
            match m {
                WM_MEASUREITEM => measure(l),
                WM_DRAWITEM => draw(l),
                WM_TIMER => photograph(window, w),
                _ => return DefWindowProcW(window, m, w, l),
            }
            1
        }
    }

    thread_local!(static HEARD: Cell<i32> = const { Cell::new(0) });

    unsafe fn photograph(window: HWND, step: usize) {
        unsafe {
            KillTimer(window, step);
            let o = OPEN.get().unwrap();
            let mut r: RECT = std::mem::zeroed();
            assert_ne!(GetMenuItemRect(null_mut(), o.menu, 2, &mut r), 0);
            if step == 2 {
                let mut m: MSG = std::mem::zeroed();
                m.pt = POINT { x: r.left + (120.0 * scale(window)) as i32, y: r.top + 9 };
                for kind in [WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_LBUTTONUP] {
                    m.message = kind;
                    assert!(mouse(&m));
                }
                // Let go: the menu has the mouse again.
                m.message = WM_MOUSEMOVE;
                assert!(!mouse(&m));
            }
            let menu = WindowFromPoint(POINT { x: r.left + 9, y: r.top + 9 });
            let mut w: RECT = std::mem::zeroed();
            GetWindowRect(menu, &mut w);
            let (wide, high) = (w.right - w.left, w.bottom - w.top);
            let (dc, c) = (GetWindowDC(menu), Canvas::new(wide, high, 1.0).unwrap());
            for (x, y) in (0..high).flat_map(|y| (0..wide).map(move |x| (x, y))) {
                let p = GetPixel(dc, x, y);
                let p = 0xFF00_0000 | (p & 0xFF) << 16 | p & 0xFF00 | p >> 16 & 0xFF;
                c.fill(Area::new(x as f32, y as f32, 1.0, 1.0), p);
            }
            ReleaseDC(menu, dc);
            let dir = std::path::PathBuf::from(std::env::var("CPUTEMP_PICTURES").unwrap());
            c.png(&dir.join(format!("menu-{step}.png")));
            if step == 2 {
                EndMenu();
            } else {
                SetTimer(window, 2, 200, None);
            }
        }
    }

    /// Shows the menu for a moment. See `draw::tests::pictures`.
    #[test]
    #[ignore]
    fn pictures() {
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let name = wide("cputemp slider test");
            let mut class: WNDCLASSW = std::mem::zeroed();
            class.lpfnWndProc = Some(procedure);
            class.lpszClassName = name.as_ptr();
            RegisterClassW(&class);
            let (none, nothing) = (null_mut(), std::ptr::null());
            let window = CreateWindowExW(
                0,
                name.as_ptr(),
                nothing,
                WS_POPUP,
                0,
                0,
                9,
                9,
                none,
                none,
                none,
                nothing.cast(),
            );
            let m = CreatePopupMenu();
            AppendMenuW(m, 0, 1, wide("History").as_ptr());
            AppendMenuW(m, MF_CHECKED, 2, wide("Show on top").as_ptr());
            add(m, 3);
            AppendMenuW(m, 0, 4, wide("Boost case fans").as_ptr());
            AppendMenuW(m, MF_SEPARATOR, 0, nothing.cast());
            AppendMenuW(m, 0, 5, wide("Exit").as_ptr());
            SetTimer(window, 1, 400, None);
            assert_eq!(track(m, 3, window, 100, |_, v| HEARD.set(v)), 0);
            assert!((25..75).contains(&HEARD.get()), "{}", HEARD.get());
            DestroyMenu(m);
            DestroyWindow(window);
        }
    }

    #[test]
    fn the_ends_can_be_reached() {
        assert_eq!((at(0.0), at(BAR.x), at(BAR.x + BAR.w), at(999.0)), (20, 20, 100, 100));
        assert_eq!(at(BAR.x + BAR.w / 2.0), 60);
    }
}
