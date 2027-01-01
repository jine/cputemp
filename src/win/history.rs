//! The window with the graphs of everything, from the files that the reader keeps.
use super::{
    dir,
    draw::{self, ACCENT, BACK, DIM, TEXT},
    paint::{Align, Area, Canvas, Colour, alpha},
    wide,
};
use crate::{
    reading::unix_now,
    store::{Data, Value, axis, every_reading, load},
};
use std::{
    cell::RefCell, collections::HashMap, ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf,
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::*,
    Globalization::{GetLocaleInfoEx, LOCALE_SDECIMAL, LOCALE_SLIST},
    Graphics::{Dwm::DwmSetWindowAttribute, Gdi::*},
    System::{LibraryLoader::GetModuleHandleW, Time::*},
    UI::{Controls::Dialogs::*, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

struct Range {
    name: &'static str,
    seconds: i64,
    /// Seconds between two looks at the files.
    again: u64,
}

const RANGES: [Range; 4] = [
    Range { name: "5 min", seconds: 300, again: 2 },
    Range { name: "Hour", seconds: 3600, again: 10 },
    Range { name: "Day", seconds: 86400, again: 30 },
    Range { name: "Week", seconds: 7 * 86400, again: 60 },
];

/// The letter in the file, the title, the unit, and how high it is compared with the others.
const PANELS: [(char, &str, &str, f32); 5] = [
    ('T', "Temperatures", "°C", 1.6),
    ('C', "Core temperatures", "°C", 1.4),
    ('S', "Core speeds", "GHz", 1.2),
    ('W', "Power", "W", 1.0),
    ('F', "Fans", "RPM", 1.0),
];

/// Tested to be told apart by colour-blind people too, in this order.
const COLOURS: [Colour; 8] =
    [ACCENT, 0xFFE7_6624, 0xFF00_A888, 0xFFD2_8E05, 0xFFE2_4D8B, 0xFF0A_AC23, 0xFF98_87EF, 0xFFEB_6263];
const MARGIN: f32 = 16.0;
const AXIS: f32 = 46.0;
const TOP: f32 = 52.0;
const CHIP: f32 = 20.0;
const BUTTON: f32 = 80.0;
/// A press that moves less than this is a click, and not a selection.
const MOVED: f32 = 4.0;

/// Everything that decides what the lines look like. The time that the mouse points at does not.
#[derive(PartialEq, Clone)]
struct Look {
    size: (i32, i32),
    from: i64,
    to: i64,
    loaded: u64,
    chosen: HashMap<String, bool>,
    pointed: Option<usize>,
}

/// A span of time and what was measured in it.
struct Shown {
    from: i64,
    to: i64,
    /// Whether there is one row per minute, and not every reading.
    minutes: bool,
    data: Data,
}

struct State {
    window: HWND,
    range: usize,
    /// Where the files are, and the clock.
    folder: PathBuf,
    now: fn() -> i64,
    shown: Shown,
    /// Whether a selected time is shown. It stays as it is then.
    zoomed: bool,
    /// What was shown before, if that was selected too.
    steps: Vec<Shown>,
    /// Where the mouse was pressed in a graph, and where it is now.
    drag: Option<(f32, f32)>,
    loaded: u64,
    /// What the user has clicked, and whether it shows now.
    chosen: HashMap<String, bool>,
    mouse: Option<(f32, f32)>,
    /// Where things were drawn, to know what is clicked.
    tabs: Vec<Area>,
    save: Area,
    all: Area,
    chips: Vec<(Area, String)>,
    graphs: Vec<Area>,
    /// The graphs as they were drawn last, since that takes the longest.
    layer: Option<(Look, Canvas)>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::new());
}

impl State {
    fn new() -> Self {
        Self {
            window: null_mut(),
            range: 1,
            folder: dir(),
            now: unix_now,
            shown: Shown { from: 0, to: 1, minutes: false, data: Data::default() },
            zoomed: false,
            steps: Vec::new(),
            drag: None,
            loaded: 0,
            chosen: HashMap::new(),
            mouse: None,
            tabs: Vec::new(),
            save: Area::default(),
            all: Area::default(),
            chips: Vec::new(),
            graphs: Vec::new(),
            layer: None,
        }
    }
    /// The whole range, up to now.
    fn read(&mut self) {
        let to = (self.now)();
        self.shown = self.load(to - RANGES[self.range].seconds, to);
        self.zoomed = false;
        self.steps.clear();
        self.loaded = super::tray::tick();
    }
    fn load(&self, from: i64, to: i64) -> Shown {
        let minutes = !every_reading(from, (self.now)());
        Shown { from, to, minutes, data: load(&self.folder, from, to, minutes) }
    }
    fn time_at(&self, x: f32) -> Option<i64> {
        let g = self.graphs.first()?;
        let Shown { from, to, .. } = self.shown;
        Some(from + (((x - g.x) / g.w).clamp(0.0, 1.0) * (to - from) as f32) as i64)
    }
    /// The time that is selected while the mouse is dragged.
    fn selected(&self) -> Option<(i64, i64)> {
        let (start, now) = self.drag?;
        let g = self.graphs.first()?;
        let now = now.clamp(g.x, g.x + g.w);
        if (now - start).abs() < MOVED {
            return None;
        }
        let (from, to) = (self.time_at(start.min(now))?, self.time_at(start.max(now))?);
        let minutes = self.shown.minutes && !every_reading(from, (self.now)());
        // At least about ten readings, on the side of the start to which the mouse went.
        let least = if minutes { 600 } else { 20 };
        let length = (to - from).max(least).min(self.shown.to - self.shown.from);
        let from = if now > start { from } else { to - length };
        let from = from.clamp(self.shown.from, self.shown.to - length);
        let whole = |t: i64| if minutes { t.div_euclid(60) * 60 } else { t };
        Some((whole(from), whole(from + length)))
    }
    fn zoom(&mut self, from: i64, to: i64) {
        if self.zoomed && (from, to) == (self.shown.from, self.shown.to) {
            return;
        }
        let old = &self.shown;
        let new = if old.minutes && every_reading(from, (self.now)()) {
            self.load(from, to)
        } else {
            // What is here is as fine as the files, and may be gone from them by now.
            let rows = old.data.rows.iter().filter(|(t, _)| (from..=to).contains(t)).cloned().collect();
            Shown { from, to, minutes: old.minutes, data: Data { names: old.data.names.clone(), rows } }
        };
        let old = std::mem::replace(&mut self.shown, new);
        if self.zoomed {
            self.steps.push(old);
        }
        self.zoomed = true;
    }
    fn shows(&self, name: &str) -> bool {
        // MSI Center does not say what these two are.
        self.chosen.get(name).copied().unwrap_or(!name.starts_with("T Sensor"))
    }
}

/// The year, month, day, weekday, hour, minute and second here at that time.
fn local(time: i64) -> SYSTEMTIME {
    let ticks = ((time + 11_644_473_600) * 10_000_000).max(0) as u64;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    // SAFETY: all-zero SYSTEMTIMEs are valid, and the pointers outlive the calls.
    unsafe {
        let (mut utc, mut here): (SYSTEMTIME, SYSTEMTIME) = std::mem::zeroed();
        FileTimeToSystemTime(&file, &mut utc);
        if SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut here) == 0 { utc } else { here }
    }
}

fn day(t: &SYSTEMTIME) -> &'static str {
    ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][t.wDayOfWeek as usize % 7]
}

fn clock(t: &SYSTEMTIME, seconds: bool) -> String {
    let minute = format!("{:02}:{:02}", t.wHour, t.wMinute);
    if seconds { format!("{minute}:{:02}", t.wSecond) } else { minute }
}

/// From when to when, with the day again only if it is another one.
fn span(from: i64, to: i64, seconds: bool) -> String {
    let (a, b) = (local(from), local(to));
    let other = if a.wDay == b.wDay { String::new() } else { format!("{} ", day(&b)) };
    format!("{} {} – {other}{}", day(&a), clock(&a, seconds), clock(&b, seconds))
}

/// The round times between `from` and `to`, at most nine, by the clock on the wall, and what to write there.
fn marks(from: i64, to: i64) -> Vec<(i64, String)> {
    const H: i64 = 3600;
    let steps = [5, 10, 30, 60, 120, 300, 600, 1800, H, 2 * H, 3 * H, 6 * H, 12 * H];
    let step = steps.into_iter().find(|s| to - from <= s * 8).unwrap_or(24 * H);
    let mut found = Vec::new();
    // Times at which the local time is a multiple of the step.
    let next = step.min(60);
    let mut t = from.div_euclid(next) * next + next;
    while t <= to {
        let l = local(t);
        let seconds = i64::from(l.wHour) * 3600 + i64::from(l.wMinute) * 60 + i64::from(l.wSecond);
        if seconds % step == 0 {
            // More than a day is shown with these steps.
            let name = if step > 3 * H && seconds == 0 {
                format!("{} {}", day(&l), l.wDay)
            } else {
                clock(&l, step < 60)
            };
            found.push((t, name));
        }
        t += next;
    }
    found
}

fn number(kind: char, v: f32) -> String {
    if kind == 'S' { format!("{v:.2}") } else { format!("{v:.0}") }
}

fn scaled(kind: char, v: Value) -> Value {
    if kind == 'S' { Value { average: v.average / 1000.0, max: v.max / 1000.0 } } else { v }
}

fn colour(kind: char, name: &str, place: usize) -> Colour {
    match (kind, name.as_bytes()) {
        ('C' | 'S', [b'E', ..]) => COLOURS[2],
        ('C' | 'S', _) => COLOURS[0],
        // Fixed, so that a sensor keeps its colour whatever else there is.
        ('T', _) => match name {
            "CPU" => COLOURS[0],
            "System" => COLOURS[1],
            "MOS" => COLOURS[2],
            "PCH" => COLOURS[3],
            "CPU 2" => COLOURS[4],
            _ => 0xFF9A_9A9A,
        },
        _ => COLOURS.get(place).copied().unwrap_or(0xFF9A_9A9A),
    }
}

struct Series<'a> {
    column: usize,
    key: &'a str,
    name: &'a str,
    colour: Colour,
    on: bool,
}

fn series(s: &State, kind: char) -> Vec<Series<'_>> {
    let all = s.shown.data.names.iter().enumerate().filter(|(_, n)| n.starts_with(kind));
    all.enumerate()
        .filter(|(_, (column, _))| {
            // Connectors without a fan report 0 all the time.
            kind != 'F'
                || s.shown
                    .data
                    .rows
                    .iter()
                    .any(|(_, r)| r.get(*column).copied().flatten().is_some_and(|v| v.max > 0.0))
        })
        .map(|(place, (column, key))| {
            let name = key.get(2..).unwrap_or("");
            Series { column, key, name, colour: colour(kind, name, place), on: s.shows(key) }
        })
        .collect()
}

fn paint(s: &mut State, width: i32, height: i32, scale: f32) -> Option<Canvas> {
    let c = Canvas::new(width, height, scale)?;
    let (w, h) = (width as f32 / scale, height as f32 / scale);
    let before = s.layer.take();
    c.fill(Area::new(0.0, 0.0, w, h), BACK);

    let mouse = s.mouse;
    let button = |name: &str, a: Area, on: bool| {
        let near = mouse.is_some_and(|m| a.has(m));
        c.round(a, 5.0, if on { ACCENT } else { alpha(0xFF_FFFF, if near { 16 } else { 7 }) });
        c.text(name, a, 13.0, on, if on { 0xFFFF_FFFF } else { TEXT }, Align::Centre);
    };
    let mut tabs = Vec::new();
    for (i, r) in RANGES.iter().enumerate() {
        let a = Area::new(MARGIN + i as f32 * 72.0, 12.0, 68.0, 28.0);
        button(r.name, a, i == s.range);
        tabs.push(a);
    }
    let mut head_x = MARGIN + 296.0;
    s.all = Area::default();
    if s.zoomed {
        s.all = Area::new(MARGIN + 288.0, 12.0, BUTTON, 28.0);
        button("Show all", s.all, false);
        head_x += BUTTON + 4.0;
    }

    // The time that the mouse points at, and the row that is nearest to it.
    let x0 = MARGIN + AXIS;
    let plot = (w - x0 - MARGIN).max(20.0);
    let step = if s.shown.minutes { 60 } else { 2 };
    let over = mouse.filter(|m| s.graphs.iter().any(|g| g.has(*m))).map(|(x, _)| x);
    let pointed = s.drag.map(|(_, x)| x).or(over).and_then(|x| s.time_at(x));
    let selected = s.selected();
    let reach = ((s.shown.to - s.shown.from) as f32 / plot * 2.0) as i64 + 3 * step;
    let row = match pointed {
        Some(t) => s.shown.data.nearest(t, reach),
        None if s.zoomed => None,
        None => s.shown.data.nearest(s.shown.to, 3 * step + 10),
    };
    let head = match (pointed, row) {
        _ if let Some((from, to)) = selected => span(from, to, !s.shown.minutes),
        (Some(_), Some((t, _))) => {
            let l = local(*t);
            let what = if s.shown.minutes { "   average / highest" } else { "" };
            format!("{} {}{what}", day(&l), clock(&l, !s.shown.minutes))
        }
        (Some(_), None) => "Nothing was measured then".into(),
        (None, _) if s.zoomed => span(s.shown.from, s.shown.to, !s.shown.minutes),
        (None, Some(_)) if s.shown.minutes => "Last minute: average / highest".into(),
        (None, Some(_)) => "Now".into(),
        (None, None) => String::new(),
    };
    c.text(
        &head,
        Area::new(head_x, 12.0, (w - MARGIN - BUTTON - 12.0 - head_x).max(1.0), 28.0),
        13.0,
        false,
        if selected.is_some() { TEXT } else { DIM },
        Align::Right,
    );

    if s.shown.data.rows.is_empty() {
        let why = if s.zoomed {
            "Nothing was measured then."
        } else {
            "Nothing here yet. The history begins when the new reader starts."
        };
        c.text(why, Area::new(0.0, TOP, w, h - TOP), 15.0, false, DIM, Align::Centre);
        (s.tabs, s.chips, s.graphs, s.save) = (tabs, Vec::new(), Vec::new(), Area::default());
        return Some(c);
    }
    s.save = Area::new(w - MARGIN - BUTTON, 12.0, BUTTON, 28.0);
    button("Save CSV", s.save, false);

    // First the names, which take as many lines as they need; the graphs share what is left.
    let mut chips: Vec<(Area, String)> = Vec::new();
    let mut panels = Vec::new();
    for (kind, title, unit, weight) in PANELS {
        let list = series(s, kind);
        if list.is_empty() {
            continue;
        }
        let both = s.shown.minutes && kind != 'S';
        let widest = match kind {
            'S' => "0.00",
            'F' => "0000",
            _ => "100",
        };
        let widest = if both { format!("{widest} / {widest}") } else { widest.into() };
        let value = c.text_width(&widest, 12.0, true);
        let label = format!("{title}, {unit}");
        let start = MARGIN + c.text_width(&label, 13.0, true) + 18.0;
        let (mut x, mut line) = (start, 0);
        let mut places = Vec::new();
        for n in &list {
            let name = c.text_width(n.name, 12.0, false);
            let wide = 16.0 + name + 6.0 + value + 10.0;
            if x + wide > w - MARGIN && x > start {
                (x, line) = (start, line + 1);
            }
            places.push((Area::new(x, line as f32 * CHIP, wide, CHIP), name));
            x += wide;
        }
        panels.push((kind, label, weight, list, places, (line + 1) as f32 * CHIP, both));
    }
    let names: f32 = panels.iter().map(|p| p.5).sum();
    let gaps = 16.0 * panels.len() as f32;
    let weights: f32 = panels.iter().map(|p| p.2).sum();
    let left = (h - TOP - 24.0 - names - gaps).max(20.0 * panels.len() as f32);

    let at = |t: i64| x0 + (t - s.shown.from) as f32 / (s.shown.to - s.shown.from) as f32 * plot;
    let marks = marks(s.shown.from, s.shown.to);
    // The name that is pointed at, from where the names will be drawn below.
    let mut pointed_name = None;
    let mut y = TOP;
    for p in &panels {
        for (n, (a, _)) in p.3.iter().zip(&p.4) {
            if s.mouse.is_some_and(|m| Area { y: a.y + y, ..*a }.has(m)) {
                pointed_name = Some(n.column);
            }
        }
        y += p.5 + 16.0 + left * p.2 / weights;
    }
    let look = Look {
        size: (width, height),
        from: s.shown.from,
        to: s.shown.to,
        loaded: s.loaded,
        chosen: s.chosen.clone(),
        pointed: pointed_name,
    };
    let old = before.filter(|(l, _)| *l == look);
    let new = if old.is_none() { Some(Canvas::new(width, height, scale)?) } else { None };
    let mut graphs = Vec::new();
    let mut y = TOP;
    for (kind, label, weight, list, places, names, both) in panels {
        c.text(&label, Area::new(MARGIN, y, 300.0, CHIP), 13.0, true, TEXT, Align::Left);
        for (n, (place, name)) in list.iter().zip(places) {
            let a = Area { y: place.y + y, ..place };
            if pointed_name == Some(n.column) {
                c.round(Area::new(a.x, a.y + 1.0, a.w - 4.0, a.h - 2.0), 4.0, alpha(0xFF_FFFF, 10));
            }
            let dot = if n.on { n.colour } else { 0xFF50_5050 };
            c.round(Area::new(a.x + 4.0, a.y + 6.0, 8.0, 8.0), 2.0, dot);
            let (ink, strong) = if n.on { (DIM, TEXT) } else { (0xFF70_7070, 0xFF70_7070) };
            c.text(n.name, Area { x: a.x + 16.0, w: name + 4.0, ..a }, 12.0, false, ink, Align::Left);
            let v = row.and_then(|(_, r)| r.get(n.column).copied().flatten()).map(|v| scaled(kind, v));
            let v = v.map_or("–".into(), |v| match both {
                true => format!("{} / {}", number(kind, v.average), number(kind, v.max)),
                false => number(kind, v.average),
            });
            c.text(&v, Area { x: a.x + 16.0 + name + 6.0, ..a }, 12.0, true, strong, Align::Left);
            chips.push((a, n.key.to_string()));
        }
        y += names + 8.0;

        let g = Area::new(x0, y, plot, left * weight / weights);
        y += g.h + 8.0;
        graphs.push(g);
        let Some(layer) = &new else { continue };
        layer.fill(g, alpha(0xFF_FFFF, 4));
        let gap = if s.shown.minutes { 150 } else { 10 };
        let gap = gap.max(((s.shown.to - s.shown.from) as f32 / plot * 2.0) as i64);
        let lines: Vec<_> = list
            .iter()
            .filter(|n| n.on)
            .map(|n| {
                let mut l = s.shown.data.line(n.column, s.shown.from, s.shown.to, plot as usize, gap);
                l.iter_mut().flatten().for_each(|(_, v)| *v = scaled(kind, *v));
                (n, l)
            })
            .collect();
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for (_, v) in lines.iter().flat_map(|(_, l)| l.iter().flatten()) {
            (low, high) = (low.min(v.average), high.max(v.max));
        }
        if low > high {
            (low, high) = (0.0, 1.0);
        }
        if matches!(kind, 'W' | 'F') {
            low = 0.0;
        }
        let (low, high, step) = axis(low, high);
        let up = |v: f32| g.y + g.h - (v - low) / (high - low) * g.h;
        let every = if g.h / ((high - low) / step) < 14.0 { 2 } else { 1 };
        for i in 0..=((high - low) / step).round() as i32 {
            let v = low + i as f32 * step;
            layer.fill(Area::new(g.x, up(v), g.w, 0.5), alpha(0xFF_FFFF, 10));
            if i % every == 0 {
                let digits = if step < 0.1 {
                    2
                } else if step < 1.0 {
                    1
                } else {
                    0
                };
                let a = Area::new(MARGIN, up(v) - 8.0, AXIS - 8.0, 16.0);
                layer.text(&format!("{v:.digits$}"), a, 11.0, false, DIM, Align::Right);
            }
        }
        for (t, _) in &marks {
            layer.fill(Area::new(at(*t), g.y, 0.5, g.h), alpha(0xFF_FFFF, 10));
        }
        // The one whose name is pointed at comes last, over the others.
        let mut order: Vec<_> = lines.iter().rev().collect();
        order.sort_by_key(|(n, _)| Some(n.column) == pointed_name);
        let many = matches!(kind, 'C' | 'S');
        for (n, line) in order {
            let mine = Some(n.column) == pointed_name;
            let strength = match (pointed_name, mine) {
                (Some(_), false) => 25,
                (None, _) if many => 75,
                _ => 100,
            };
            for part in line.split(Option::is_none) {
                let part: Vec<_> =
                    part.iter().flatten().map(|(x, v)| (g.x + x + 0.5, up(v.average), up(v.max))).collect();
                if (!many || mine) && part.len() > 1 {
                    // Up to the highest: a short peak is not lost in the average.
                    let mut band: Vec<_> = part.iter().map(|(x, _, m)| (*x, *m)).collect();
                    band.extend(part.iter().rev().map(|(x, a, _)| (*x, *a)));
                    layer.shape(&band, alpha(n.colour, strength * 35 / 100));
                }
                let part: Vec<_> = part.iter().map(|(x, a, _)| (*x, *a)).collect();
                layer.lines(
                    &part,
                    if mine {
                        2.5
                    } else if many {
                        1.0
                    } else {
                        1.8
                    },
                    alpha(n.colour, strength),
                );
            }
        }
    }
    let layer = old.or(new.map(|c| (look, c)));
    if let Some((_, l)) = &layer {
        c.put(l, 0, 0);
    }
    if let Some((from, to)) = selected {
        for g in &graphs {
            // A whole minute can begin a little before the graph.
            let (a, b) = (at(from).max(g.x), at(to));
            c.fill(Area::new(a, g.y, b - a, g.h), alpha(ACCENT, 25));
            for x in [a, b - 1.0] {
                c.fill(Area::new(x, g.y, 1.0, g.h), ACCENT);
            }
        }
    } else if let (Some(_), Some((t, _))) = (pointed, row) {
        for g in &graphs {
            c.fill(Area::new(at(*t), g.y, 1.0, g.h), alpha(0xFF_FFFF, 60));
        }
    }
    let mut free = x0 - 20.0;
    for (t, name) in &marks {
        let wide = c.text_width(name, 11.0, false);
        let x = (at(*t) - wide / 2.0).min(w - MARGIN - wide);
        if x > free {
            c.text(name, Area::new(x, y - 4.0, wide + 2.0, 18.0), 11.0, false, DIM, Align::Left);
            free = x + wide + 10.0;
        }
    }
    (s.tabs, s.chips, s.graphs, s.layer) = (tabs, chips, graphs, layer);
    Some(c)
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let point = || {
            let scale = GetDpiForWindow(window) as f32 / 96.0;
            ((l & 0xFFFF) as i16 as f32 / scale, (l >> 16 & 0xFFFF) as i16 as f32 / scale)
        };
        // Asks for WM_MOUSELEAVE, which comes at once if the mouse is outside already.
        let track = || {
            let mut t = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: window,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut t);
        };
        let redraw = || _ = InvalidateRect(window, std::ptr::null(), 0);
        match message {
            WM_TIMER => {
                let due = STATE.with_borrow_mut(|s| {
                    let due = !s.zoomed
                        && s.drag.is_none()
                        && super::tray::tick().saturating_sub(s.loaded) + 100 >= RANGES[s.range].again * 1000;
                    if due && IsIconic(window) == 0 {
                        s.read();
                    }
                    due
                });
                if due {
                    redraw();
                }
            }
            WM_MOUSEMOVE => {
                if STATE.with_borrow_mut(|s| moved(s, point())) {
                    track();
                }
                redraw();
            }
            // WM_MOUSELEAVE
            0x02A3 => {
                STATE.with_borrow_mut(|s| s.mouse = None);
                redraw();
            }
            WM_LBUTTONDOWN => {
                let (wants_file, drags) = STATE.with_borrow_mut(|s| (click(s, point()), s.drag.is_some()));
                if drags {
                    SetCapture(window);
                }
                redraw();
                if wants_file {
                    save(window);
                }
            }
            WM_LBUTTONUP => {
                if STATE.with_borrow_mut(|s| release(s, point())) {
                    // This sends WM_CAPTURECHANGED, when the selection is done already.
                    ReleaseCapture();
                    track();
                    redraw();
                }
            }
            WM_RBUTTONUP => {
                if STATE.with_borrow_mut(back) {
                    ReleaseCapture();
                    redraw();
                }
            }
            WM_CAPTURECHANGED => {
                if STATE.with_borrow_mut(|s| s.drag.take().is_some()) {
                    redraw();
                }
            }
            WM_KEYDOWN if w == 0x1B => {
                if STATE.with_borrow_mut(escape) {
                    ReleaseCapture();
                    redraw();
                } else {
                    DestroyWindow(window);
                }
            }
            WM_GETMINMAXINFO => {
                let k = GetDpiForWindow(window).max(96) as i32;
                let info = &mut *(l as *mut MINMAXINFO);
                info.ptMinTrackSize = POINT { x: 720 * k / 96, y: 560 * k / 96 };
            }
            WM_DPICHANGED => {
                let r = &*(l as *const RECT);
                let how = SWP_NOZORDER | SWP_NOACTIVATE;
                SetWindowPos(window, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, how);
            }
            WM_ERASEBKGND => return 1,
            WM_SIZE => redraw(),
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(window, &mut ps);
                let mut r: RECT = std::mem::zeroed();
                GetClientRect(window, &mut r);
                let scale = GetDpiForWindow(window) as f32 / 96.0;
                if r.right > 0
                    && r.bottom > 0
                    && let Some(c) = STATE.with_borrow_mut(|s| paint(s, r.right, r.bottom, scale))
                {
                    c.finish();
                    BitBlt(dc, 0, 0, r.right, r.bottom, c.dc, 0, 0, SRCCOPY);
                }
                EndPaint(window, &ps);
            }
            WM_DESTROY => {
                // What was read is let go; what the user has hidden stays hidden.
                STATE.with_borrow_mut(|s| {
                    *s = State { range: s.range, chosen: std::mem::take(&mut s.chosen), ..State::new() };
                });
            }
            _ => return DefWindowProcW(window, message, w, l),
        }
        0
    }
}

/// What the country's settings in Windows say.
fn locale(what: u32) -> String {
    let mut text = [0u16; 8];
    // SAFETY: the call writes at most as many characters as it is told, with a zero at the end.
    let n = unsafe { GetLocaleInfoEx(std::ptr::null(), what, text.as_mut_ptr(), text.len() as i32) };
    String::from_utf16_lossy(&text[..(n - 1).max(0) as usize])
}

/// The table, and a name for its file.
fn table(s: &State) -> (String, String) {
    let time = |t| {
        let l = local(t);
        let (h, m, s) = (l.wHour, l.wMinute, l.wSecond);
        format!("{}-{:02}-{:02} {h:02}:{m:02}:{s:02}", l.wYear, l.wMonth, l.wDay)
    };
    let (mut separator, mut point) = (locale(LOCALE_SLIST), locale(LOCALE_SDECIMAL));
    if separator.is_empty() || point.is_empty() || separator == point {
        (separator, point) = (";".into(), ",".into());
    }
    // The mark at the start tells Excel that it is UTF-8.
    let text = format!("\u{FEFF}{}", s.shown.data.csv(s.shown.minutes, &separator, &point, time));
    let name = if s.zoomed {
        format!("msitemp {} to {}.csv", time(s.shown.from), time(s.shown.to))
    } else {
        format!("msitemp {} {}.csv", time(s.shown.to), RANGES[s.range].name.to_lowercase())
    };
    (text, name.replace(':', ""))
}

/// Asks where, and writes what the window showed when it was clicked.
fn save(window: HWND) {
    // STATE is free again before the dialog opens, since this window goes on working behind it.
    let (text, name) = STATE.with_borrow(table);
    let mut path = [0u16; 1024];
    for (to, from) in path.iter_mut().zip(name.encode_utf16()) {
        *to = from;
    }
    let (filter, extension) = (wide("CSV\0*.csv\0"), wide("csv"));
    // SAFETY: an all-zero OPENFILENAMEW is valid, and everything it points to outlives the call.
    let chosen = unsafe {
        let mut ask: OPENFILENAMEW = std::mem::zeroed();
        ask.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        ask.hwndOwner = window;
        ask.lpstrFilter = filter.as_ptr();
        ask.lpstrFile = path.as_mut_ptr();
        ask.nMaxFile = path.len() as u32;
        ask.lpstrDefExt = extension.as_ptr();
        ask.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY;
        GetSaveFileNameW(&mut ask) != 0
    };
    if !chosen {
        return;
    }
    let end = path.iter().position(|c| *c == 0).unwrap_or(path.len());
    if let Err(e) = std::fs::write(OsString::from_wide(&path[..end]), text) {
        let why = wide(&format!("The file was not saved: {e}"));
        // SAFETY: both texts end with a zero and outlive the call.
        unsafe { MessageBoxW(window, why.as_ptr(), wide("msitemp").as_ptr(), MB_ICONWARNING) };
    }
}

/// True when the table is to be saved.
fn click(s: &mut State, at: (f32, f32)) -> bool {
    if s.save.has(at) {
        return true;
    }
    if let Some(i) = s.tabs.iter().position(|a| a.has(at)) {
        s.range = i;
        s.read();
    } else if s.all.has(at) {
        s.read();
    } else if let Some((_, name)) = s.chips.iter().find(|(a, _)| a.has(at)) {
        let (name, on) = (name.clone(), s.shows(name));
        s.chosen.insert(name, !on);
    } else if s.graphs.iter().any(|g| g.has(at)) {
        // Nothing else is pointed at until the button is released.
        (s.drag, s.mouse) = (Some((at.0, at.0)), None);
    }
    false
}

/// True when the mouse is new in the window.
fn moved(s: &mut State, at: (f32, f32)) -> bool {
    if let Some((_, now)) = &mut s.drag {
        *now = at.0;
        return false;
    }
    s.mouse.replace(at).is_none()
}

/// The left button is released. True when it was pressed in a graph.
fn release(s: &mut State, at: (f32, f32)) -> bool {
    if s.drag.is_none() {
        return false;
    }
    moved(s, at);
    let selected = s.selected();
    (s.drag, s.mouse) = (None, Some(at));
    if let Some((from, to)) = selected {
        s.zoom(from, to);
    }
    true
}

/// Ends the drag, or goes back to what was shown before. False when there is nothing to go back to.
fn back(s: &mut State) -> bool {
    if s.drag.take().is_some() {
        return true;
    }
    if let Some(before) = s.steps.pop() {
        s.shown = before;
        return true;
    }
    if s.zoomed {
        s.read();
        return true;
    }
    false
}

/// The same, but always to the whole range.
fn escape(s: &mut State) -> bool {
    if s.drag.is_none() {
        s.steps.clear();
    }
    back(s)
}

/// Opens the window, or brings it to the front.
pub fn open() {
    // SAFETY: the usual calls for a window; every pointer outlives its call. STATE is not borrowed while they run,
    // since they send messages to `procedure`.
    unsafe {
        let window = STATE.with_borrow(|s| s.window);
        if !window.is_null() {
            if IsIconic(window) != 0 {
                ShowWindow(window, SW_RESTORE);
            }
            SetForegroundWindow(window);
            return;
        }
        let instance = GetModuleHandleW(std::ptr::null());
        let name = wide("msitemp history");
        let mut class: WNDCLASSEXW = std::mem::zeroed();
        class.cbSize = size_of::<WNDCLASSEXW>() as u32;
        class.lpfnWndProc = Some(procedure);
        class.hInstance = instance;
        class.lpszClassName = name.as_ptr();
        class.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        class.style = CS_HREDRAW | CS_VREDRAW;
        let mut there: WNDCLASSEXW = std::mem::zeroed();
        if GetClassInfoExW(instance, name.as_ptr(), &mut there) == 0 {
            let icon = |size| draw::graph_icon(size).map_or(null_mut(), |c| c.icon());
            (class.hIcon, class.hIconSm) = (icon(32), icon(16));
            RegisterClassExW(&class);
        }
        // On the screen where the mouse is, since the menu was there.
        let mut at = POINT { x: 0, y: 0 };
        GetCursorPos(&mut at);
        let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut mi);
        let (mut dpi, mut dpi_y) = (96, 96);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        let work = mi.rcWork;
        let (width, height) = (work.right - work.left, work.bottom - work.top);
        let (w, h) = ((1060 * dpi as i32 / 96).min(width), (860 * dpi as i32 / 96).min(height));
        let window = CreateWindowExW(
            0,
            name.as_ptr(),
            wide("CPU history").as_ptr(),
            WS_OVERLAPPEDWINDOW,
            work.left + (width - w) / 2,
            work.top + (height - h) / 2,
            w,
            h,
            null_mut(),
            null_mut(),
            instance,
            std::ptr::null(),
        );
        if window.is_null() {
            return;
        }
        let dark = 1i32;
        // DWMWA_USE_IMMERSIVE_DARK_MODE
        DwmSetWindowAttribute(window, 20, (&raw const dark).cast(), 4);
        STATE.with_borrow_mut(|s| {
            s.window = window;
            s.read();
        });
        SetTimer(window, 1, 2000, None);
        ShowWindow(window, SW_SHOWNORMAL);
        SetForegroundWindow(window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_round_times() {
        let m = marks(1_798_700_000, 1_798_703_600);
        assert_eq!(m.len(), 6);
        assert!(m.iter().all(|(t, s)| t % 600 == 0 && s.ends_with('0')), "{m:?}");
        assert_eq!(marks(1_798_000_000, 1_798_000_000 + 7 * 86400).len(), 7);
        let m = marks(1_798_700_001, 1_798_700_021);
        assert_eq!(m.len(), 4);
        assert!(m.iter().all(|(t, s)| t % 5 == 0 && s.len() == 8), "{m:?}");
        // Two days: the midnights say which day it is.
        let m = marks(1_798_700_000, 1_798_700_000 + 2 * 86400);
        assert_eq!(m.iter().filter(|(_, s)| !s.contains(':')).count(), 2, "{m:?}");
        for length in (20..7 * 86400).step_by(9973) {
            assert!(marks(1_798_700_000, 1_798_700_000 + length).len() <= 9);
        }
    }

    const NOW: i64 = 1_798_715_000;

    /// There are no files, so all data is gone when it is read again.
    fn made_up(seconds: i64, minutes: bool) -> State {
        let mut s = State::new();
        (s.folder, s.now, s.shown.minutes) = ("no such folder".into(), || NOW, minutes);
        let names: Vec<String> = ["T CPU", "T CPU 2", "T System", "T MOS", "T PCH", "T Sensor 22"]
            .iter()
            .map(|n| n.to_string())
            .chain((0..32).map(|i| {
                format!(
                    "{} {}{}",
                    if i < 16 { 'C' } else { 'S' },
                    if i % 16 < 8 { 'P' } else { 'E' },
                    i % 8 + 1
                )
            }))
            .chain(
                ["W Power", "F CPU Fan 1", "F PUMP Fan 1", "F SYS Fan 2", "F SYS Fan 3"].map(str::to_string),
            )
            .collect();
        s.shown.to = NOW;
        s.shown.from = s.shown.to - seconds;
        let step = if minutes { 60 } else { 2 };
        let mut noise = 7u32;
        let mut wave = 0.5f32;
        for t in (s.shown.from..=s.shown.to).step_by(step) {
            let part = (t - s.shown.from) as f32 / seconds as f32;
            if (0.3..0.36).contains(&part) {
                continue;
            }
            let mut random = || {
                noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12345);
                (noise >> 16 & 0x7FFF) as f32 / 32768.0 - 0.5
            };
            wave = (wave + random() * 0.08 + ((part * 14.0).sin() * 0.4 + 0.5 - wave) * 0.05).clamp(0.0, 1.0);
            let row = names
                .iter()
                .map(|n| {
                    let r = random();
                    let v = match n.as_bytes() {
                        b"T CPU" => 48.0 + wave * 45.0 + r * 4.0,
                        b"T System" => 38.0 + wave * 3.0,
                        [b'T', ..] => 44.0 + n.len() as f32 + wave * 6.0,
                        [b'C', _, _, i] => 42.0 + wave * 42.0 + r * 8.0 + f32::from(*i - b'1'),
                        [b'S', _, b'P', _] => 3600.0 + wave * 1700.0 + r * 60.0,
                        [b'S', ..] => 2900.0 + wave * 1100.0 + r * 30.0,
                        [b'W', ..] => 35.0 + wave * 150.0 + r * 9.0,
                        b"F PUMP Fan 1" => 0.0,
                        [b'F', ..] => 700.0 + n.len() as f32 * 20.0 + wave * 500.0,
                        _ => 0.0,
                    };
                    let peak = if minutes { v * (1.02 + r.abs() * 0.12) } else { v };
                    Some(Value { average: v, max: peak })
                })
                .collect();
            s.shown.data.rows.push((t, row));
        }
        s.shown.data.names = names;
        s
    }

    #[test]
    fn a_click_on_a_name_hides_it() {
        let mut s = made_up(3600, false);
        paint(&mut s, 1060, 860, 1.0).unwrap();
        assert!(!s.chips.iter().any(|(_, n)| n == "F PUMP Fan 1"));
        assert!(!s.shows("T Sensor 22"));
        let (a, _) = s.chips.iter().find(|(_, n)| n == "C P3").unwrap().clone();
        click(&mut s, (a.x + 5.0, a.y + 5.0));
        assert!(!s.shows("C P3") && s.shows("C P2"));
        click(&mut s, (a.x + 5.0, a.y + 5.0));
        assert!(s.shows("C P3"));
        assert_eq!(s.graphs.len(), 5);
        assert!(s.graphs[4].y + s.graphs[4].h < 860.0);
    }

    #[test]
    fn the_button_saves_what_is_shown() {
        let mut s = made_up(3600, false);
        assert!(!click(&mut s, (1000.0, 20.0)));
        paint(&mut s, 1060, 860, 1.0).unwrap();
        let a = s.save;
        assert!(click(&mut s, (a.x + 5.0, a.y + 5.0)));
        let (text, name) = table(&s);
        assert!(
            name.starts_with("msitemp 20") && name.ends_with(" hour.csv") && !name.contains(':'),
            "{name}"
        );
        assert_eq!(text.lines().count(), s.shown.data.rows.len() + 1);
        println!("{name}\n{}", text.lines().take(3).collect::<Vec<_>>().join("\n"));
    }

    #[test]
    fn nothing_and_very_little_can_be_drawn() {
        let mut s = State::new();
        paint(&mut s, 640, 480, 1.0).unwrap();
        assert!(s.chips.is_empty());
        let mut s = made_up(3600, false);
        s.shown.data.rows.truncate(1);
        paint(&mut s, 640, 480, 1.0).unwrap();
        paint(&mut s, 30, 10, 1.5).unwrap();
    }

    /// Presses at one part of the width of the second graph, and moves to another.
    fn drag(s: &mut State, from: f32, to: f32) -> (f32, f32) {
        paint(s, 1060, 860, 1.0).unwrap();
        let g = s.graphs[1];
        assert!(!click(s, (g.x + from * g.w, g.y + 9.0)));
        let end = (g.x + to * g.w, g.y - 300.0);
        moved(s, end);
        paint(s, 1060, 860, 1.0).unwrap();
        end
    }

    fn select(s: &mut State, from: f32, to: f32) {
        let end = drag(s, from, to);
        assert!(release(s, end));
        assert!(s.drag.is_none());
        paint(s, 1060, 860, 1.0).unwrap();
    }

    fn close(a: i64, b: i64) -> bool {
        (a - b).abs() <= 5
    }

    #[test]
    fn dragging_zooms_both_ways_and_again() {
        for (a, b) in [(0.5, 0.75), (0.75, 0.5)] {
            let mut s = made_up(3600, false);
            select(&mut s, a, b);
            assert!(
                s.zoomed && close(s.shown.from, NOW - 1800) && close(s.shown.to, NOW - 900),
                "{} {}",
                s.shown.from,
                s.shown.to
            );
            assert!(s.shown.data.rows.iter().all(|(t, _)| (s.shown.from..=s.shown.to).contains(t)));
            assert!(s.shown.data.rows.len() > 440);
            select(&mut s, a, b);
            assert!(
                close(s.shown.from, NOW - 1350) && close(s.shown.to, NOW - 1125),
                "{} {}",
                s.shown.from,
                s.shown.to
            );
        }
    }

    #[test]
    fn a_tiny_movement_is_a_click() {
        let mut s = made_up(3600, false);
        select(&mut s, 0.5, 0.502);
        assert!(!s.zoomed && s.shown.to - s.shown.from == 3600);
        // Also back to where it began.
        drag(&mut s, 0.5, 0.8);
        assert!(s.selected().is_some());
        let x = s.drag.unwrap().0;
        release(&mut s, (x + 1.0, 0.0));
        assert!(!s.zoomed);
        // And a press elsewhere selects nothing.
        let a = s.chips[0].0;
        click(&mut s, (a.x + 5.0, a.y + 5.0));
        assert!(s.drag.is_none() && !release(&mut s, (900.0, 500.0)) && !s.zoomed);
    }

    #[test]
    fn a_selection_ends_at_the_edges_and_is_not_too_short() {
        let mut s = made_up(3600, false);
        select(&mut s, 0.5, 7.0);
        assert!(close(s.shown.from, NOW - 1800) && s.shown.to == NOW);
        let from = s.shown.from;
        select(&mut s, 0.5, -7.0);
        assert!(s.shown.from == from && close(s.shown.to, NOW - 900));
        // Until no shorter time can be chosen.
        for _ in 0..9 {
            select(&mut s, 0.99, 0.9);
        }
        assert_eq!(s.shown.to - s.shown.from, 20);
        // What did not change is no step to go back to.
        assert!(s.steps.len() < 9);
        let mut s = made_up(7 * 86400, true);
        for _ in 0..9 {
            select(&mut s, 0.01, 0.0);
        }
        assert_eq!((s.shown.to - s.shown.from, s.shown.from % 60), (600, 0));
    }

    #[test]
    fn there_are_ways_back_to_the_whole_range() {
        let mut s = made_up(3600, false);
        assert_eq!(s.all, Area::default());
        select(&mut s, 0.5, 0.75);
        select(&mut s, 0.5, 0.75);
        drag(&mut s, 0.2, 0.4);
        assert!(escape(&mut s) && s.drag.is_none() && s.zoomed && s.steps.len() == 1);
        assert!(!release(&mut s, (900.0, 500.0)) && s.zoomed);
        assert!(escape(&mut s));
        assert!(!s.zoomed && (s.shown.from, s.shown.to) == (NOW - 3600, NOW));
        // Now it closes the window.
        assert!(!escape(&mut s));

        for tab in [None, Some(1), Some(0)] {
            let mut s = made_up(3600, false);
            select(&mut s, 0.5, 0.75);
            select(&mut s, 0.5, 0.75);
            let a = tab.map_or(s.all, |i: usize| s.tabs[i]);
            click(&mut s, (a.x + 5.0, a.y + 5.0));
            assert!(!s.zoomed && s.steps.is_empty() && s.shown.to == NOW);
            assert_eq!(s.shown.to - s.shown.from, RANGES[tab.unwrap_or(1)].seconds);
            paint(&mut s, 1060, 860, 1.0).unwrap();
            assert_eq!(s.all, Area::default());
        }
    }

    #[test]
    fn a_right_click_goes_back_one_step() {
        let mut s = made_up(3600, false);
        select(&mut s, 0.5, 0.75);
        let (from, to, rows) = (s.shown.from, s.shown.to, s.shown.data.rows.len());
        select(&mut s, 0.5, 0.75);
        // During a drag it only ends the drag.
        drag(&mut s, 0.2, 0.4);
        let inner = s.shown.from;
        assert!(back(&mut s) && s.drag.is_none() && s.shown.from == inner);
        assert!(back(&mut s));
        assert_eq!((s.shown.from, s.shown.to, s.shown.data.rows.len(), s.zoomed), (from, to, rows, true));
        assert!(back(&mut s));
        assert!(!s.zoomed && (s.shown.from, s.shown.to) == (NOW - 3600, NOW));
        assert!(!back(&mut s));
    }

    /// The messages of Windows, in a window that nobody sees.
    #[test]
    fn the_window_selects_and_goes_back() {
        let mut s = made_up(3600, false);
        paint(&mut s, 1060, 860, 1.0).unwrap();
        let (g, zoomed) = (s.graphs[1], || STATE.with_borrow(|s| (s.zoomed, s.drag.is_some())));
        STATE.set(s);
        // SAFETY: the window is made and destroyed here, and the class is one of Windows' own.
        unsafe {
            let class = wide("STATIC");
            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                WS_POPUP,
                0,
                0,
                1060,
                860,
                null_mut(),
                null_mut(),
                null_mut(),
                std::ptr::null(),
            );
            assert!(!window.is_null());
            SetWindowLongPtrW(window, GWLP_WNDPROC, procedure as *const () as isize);
            let scale = GetDpiForWindow(window) as f32 / 96.0;
            let send = |message, part: f32| {
                let (x, y) = (((g.x + part * g.w) * scale) as i32, ((g.y + 9.0) * scale) as i32);
                SendMessageW(window, message, 0, ((y << 16) | (x & 0xFFFF)) as LPARAM);
            };
            send(WM_LBUTTONDOWN, 0.5);
            assert!(GetCapture() == window && zoomed() == (false, true));
            // Outside the window, on the left.
            send(WM_MOUSEMOVE, -3.0);
            send(WM_LBUTTONUP, -3.0);
            assert!(GetCapture().is_null() && zoomed() == (true, false));
            send(WM_LBUTTONDOWN, 0.5);
            send(WM_MOUSEMOVE, 0.7);
            // Something else takes the mouse.
            ReleaseCapture();
            assert_eq!(zoomed(), (true, false));
            send(WM_LBUTTONUP, 0.7);
            send(WM_LBUTTONDOWN, 0.5);
            send(WM_MOUSEMOVE, 0.7);
            send(WM_RBUTTONUP, 0.7);
            assert!(GetCapture().is_null() && zoomed() == (true, false));
            SendMessageW(window, WM_KEYDOWN, 0x1B, 0);
            assert!(zoomed() == (false, false) && IsWindow(window) != 0);
            SendMessageW(window, WM_KEYDOWN, 0x1B, 0);
            assert!(IsWindow(window) == 0);
        }
    }

    #[test]
    fn only_the_selection_is_saved() {
        let mut s = made_up(3600, false);
        select(&mut s, 0.5, 0.75);
        let (text, name) = table(&s);
        assert_eq!(text.lines().count(), s.shown.data.rows.len() + 1);
        assert!((440..460).contains(&s.shown.data.rows.len()));
        assert!(name.contains(" to ") && name.ends_with(".csv") && !name.contains(':'), "{name}");
    }

    #[test]
    fn a_selection_without_readings_can_be_left() {
        // Nothing was measured from 0.3 to 0.36.
        let mut s = made_up(3600, false);
        select(&mut s, 0.31, 0.35);
        assert!(s.zoomed && s.shown.data.rows.is_empty() && s.graphs.is_empty());
        assert!(!click(&mut s, (600.0, 400.0)) && s.drag.is_none());
        let a = s.all;
        click(&mut s, (a.x + 5.0, a.y + 5.0));
        assert!(!s.zoomed);
        // One reading, and columns without any.
        let mut s = made_up(3600, false);
        s.shown.data.rows.retain(|(t, _)| *t == NOW - 1800);
        s.shown.data.rows[0].1.truncate(3);
        select(&mut s, 0.45, 0.55);
        assert_eq!(s.shown.data.rows.len(), 1);
    }

    #[test]
    fn a_selection_in_the_day_shows_every_reading_that_is_kept() {
        let mut s = made_up(86400, true);
        s.folder = std::env::temp_dir().join(format!("msitemp-test-select-{}", std::process::id()));
        std::fs::create_dir_all(&s.folder).unwrap();
        for hour in [NOW / 3600 - 1, NOW / 3600] {
            let mut text = String::from("#[\"T CPU\"];\n");
            for t in (hour * 3600..(hour + 1) * 3600).step_by(2) {
                text += &format!("{t} 50;\n");
            }
            std::fs::write(s.folder.join(format!("hour-{hour}.txt")), text).unwrap();
        }
        select(&mut s, 0.99, 1.0);
        std::fs::remove_dir_all(&s.folder).unwrap();
        assert!(!s.shown.minutes && s.shown.data.rows.len() > 400, "{}", s.shown.data.rows.len());
        // Older ones are kept only by the minute.
        let mut s = made_up(86400, true);
        select(&mut s, 0.5, 0.6);
        assert!(s.shown.minutes && (140..150).contains(&s.shown.data.rows.len()));
    }

    /// See `draw::tests::pictures`.
    #[test]
    #[ignore]
    fn pictures() {
        let dir = std::path::PathBuf::from(std::env::var("MSITEMP_PICTURES").unwrap());
        for (i, r) in RANGES.iter().enumerate() {
            let mut s = made_up(r.seconds, i > 1);
            s.range = i;
            paint(&mut s, 1325, 1075, 1.25).unwrap();
            match i {
                1 => s.mouse = Some((600.0, s.graphs[1].y + 20.0)),
                3 => s.mouse = s.chips.iter().find(|(_, n)| n == "C P3").map(|(a, _)| (a.x + 3.0, a.y + 3.0)),
                _ => {}
            }
            let start = std::time::Instant::now();
            let c = paint(&mut s, 1325, 1075, 1.25).unwrap();
            c.finish();
            print!("{}: {} ms", r.name, start.elapsed().as_millis());
            s.mouse = s.mouse.map(|(x, y)| (x + 1.0, y));
            let start = std::time::Instant::now();
            paint(&mut s, 1325, 1075, 1.25).unwrap().finish();
            println!(", again {} ms", start.elapsed().as_millis());
            c.png(&dir.join(format!("history-{i}.png")));
        }
        let mut s = made_up(3600, false);
        let end = drag(&mut s, 0.55, 0.72);
        paint(&mut s, 1325, 1075, 1.25).unwrap().png(&dir.join("history-selection.png"));
        release(&mut s, end);
        s.mouse = None;
        paint(&mut s, 1325, 1075, 1.25).unwrap().png(&dir.join("history-zoomed.png"));
        // As small as the window gets.
        paint(&mut s, 704, 521, 1.0).unwrap().png(&dir.join("history-small.png"));
    }
}
