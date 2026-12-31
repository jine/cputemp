//! The number in the tray, and the small window.
use super::paint::{Align, Area, Canvas, Colour, alpha};
use crate::{
    reading::{Level, Reading, level},
    watch::{HISTORY_SECONDS, History},
};

/// Width of the window at 96 DPI.
pub const WIDTH: f32 = 290.0;
const MARGIN: f32 = 16.0;
/// Where the lines with fans and temperatures begin.
const LINES: f32 = 134.0;
const LINE: f32 = 22.0;
const ROW: f32 = 19.0;

pub const BACK: Colour = 0xFF20_2020;
pub const TEXT: Colour = 0xFFF3_F3F3;
pub const DIM: Colour = 0xFFB4_B4B4;
pub const ACCENT: Colour = 0xFF33_8CED;

fn colour(c: Option<i32>) -> Colour {
    match c.map(level) {
        None => 0xFF8C_8C8C,
        Some(Level::Fine) => 0xFF22_C55E,
        Some(Level::Warm) => 0xFFF9_8A16,
        Some(Level::Hot) => 0xFFF4_3F3F,
    }
}

/// The CPU's temperature over a bar in its colour; a dash when there is no fresh one.
pub fn icon(cpu: Option<i32>, size: i32, light: bool) -> Option<Canvas> {
    let mut c = Canvas::new(size, size, 1.0)?;
    c.heavy = true;
    let s = cpu.map_or("–".into(), |c| c.to_string());
    let size = size as f32;
    let bar = (size / 6.0).round().max(2.0);
    // As large as fits. The digits are 0.7 of the letter size high.
    let room = size - bar - 1.0;
    let mut px = (room / 0.7).floor();
    // The same size for every number with as many digits. The space beside the digits may be cut.
    let widest = "8".repeat(s.chars().count());
    while px > 6.0 && c.text_width(&widest, px, true) > size + size / 16.0 {
        px -= 0.5;
    }
    let ink = if light { 0xFF1A_1A1A } else { 0xFFFF_FFFF };
    // The digits lie a little below the middle of the line.
    c.text(&s, Area::new(-size, -px * 0.07, size * 3.0, room), px, true, ink, Align::Centre);
    c.round(Area::new(0.0, size - bar, size, bar), bar / 2.0, colour(cpu));
    Some(c)
}

/// For the title bar of the history: a small graph.
pub fn graph_icon(size: i32) -> Option<Canvas> {
    let c = Canvas::new(size, size, size as f32 / 16.0)?;
    c.round(Area::new(0.0, 0.0, 16.0, 16.0), 3.0, 0xFF2B_2B2B);
    c.lines(&[(2.0, 11.0), (5.0, 8.0), (8.0, 10.0), (11.0, 4.0), (14.0, 6.0)], 1.8, ACCENT);
    Some(c)
}

/// How much there is to show. It only grows, so that the window does not jump when a fan stops.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shape {
    lines: usize,
    rows: usize,
}

impl Shape {
    pub const START: Self = Self { lines: 4, rows: 0 };
    pub fn grow(&mut self, r: &Reading) {
        self.lines = self.lines.max(r.turning().count().clamp(1, 3) + 1);
        self.rows = self.rows.max(r.core_rows().len());
    }
    fn cores(self) -> f32 {
        LINES + self.lines as f32 * LINE + 10.0
    }
    pub fn height(self) -> f32 {
        self.cores() + if self.rows > 0 { self.rows as f32 * ROW + 6.0 } else { 0.0 }
    }
}

pub fn popup(now: Result<&Reading, &str>, history: &History, shape: Shape, scale: f32) -> Option<Canvas> {
    let height = shape.height();
    let c = Canvas::new((WIDTH * scale).round() as i32, (height * scale).round() as i32, scale)?;
    c.round(Area::new(0.0, 0.0, WIDTH, height), 8.0, BACK);
    let inner = WIDTH - 2.0 * MARGIN;
    let row = |top: f32, height: f32| Area::new(MARGIN, top, inner, height);
    let separator = |y: f32| c.fill(row(y, 1.0), 0x30FF_FFFF);

    let r = now.ok();
    let cpu = r.and_then(|r| r.cpu);
    c.round(Area::new(5.0, 14.0, 4.0, 32.0), 2.0, colour(cpu));
    let head = cpu.map_or("CPU  –".into(), |c| format!("CPU  {c} °C"));
    c.text(&head, row(8.0, 42.0), 30.0, true, TEXT, Align::Left);
    if let Some(p) = r.and_then(|r| r.power) {
        c.text(&format!("{p:.0} W"), row(12.0, 38.0), 14.0, false, DIM, Align::Right);
    }

    let g = row(56.0, 56.0);
    c.round(g, 4.0, alpha(0xFF_FFFF, 6));
    graph(&c, g, cpu, history);
    c.text("last 5 minutes, 30 to 100 °C", row(113.0, 16.0), 11.0, false, DIM, Align::Left);

    match now {
        Err(why) => c.text(
            why,
            row(LINES + 4.0, (shape.height() - LINES - 8.0).max(LINE)),
            14.0,
            false,
            TEXT,
            Align::Wrap,
        ),
        Ok(r) => {
            let mut top = LINES;
            let mut line = |name: &str, value: &str| {
                c.text(name, Area::new(MARGIN, top, 160.0, LINE), 14.0, false, DIM, Align::Left);
                c.text(value, row(top, LINE), 14.0, false, TEXT, Align::Right);
                top += LINE;
            };
            for f in r.turning().take(3) {
                line(&f.name, &format!("{} RPM", f.rpm));
            }
            if r.fans.is_empty() {
                line("No fans are reported", "");
            } else if r.turning().next().is_none() {
                line("No fan turns", "");
            }
            let t = |n| r.temp(n).map_or("–".into(), |c| format!("{c} °C"));
            line("System / MOS", &format!("{} / {}", t("System"), t("MOS")));

            if shape.rows > 0 {
                separator(shape.cores() - 5.0);
            }
            let half = (inner - 18.0) / 2.0;
            for (i, pair) in r.core_rows().into_iter().enumerate() {
                let y = shape.cores() + i as f32 * ROW;
                for (side, core) in pair.into_iter().enumerate() {
                    let Some(core) = core else { continue };
                    let a = Area::new(MARGIN + side as f32 * (half + 18.0), y, half, ROW);
                    c.text(&r.core_name(core), a, 12.0, false, DIM, Align::Left);
                    let t = r.cores[core].map_or("–".into(), |c| format!("{c}°"));
                    let speed = r.speeds.get(core).copied().flatten();
                    let left = if r.big > 0 { 50.0 } else { 70.0 };
                    let at = if r.speeds.is_empty() { a } else { Area { w: left, ..a } };
                    c.text(&t, at, 12.0, true, TEXT, Align::Right);
                    if let Some(mhz) = speed {
                        c.text(
                            &format!("{:.2} GHz", mhz as f32 / 1000.0),
                            a,
                            12.0,
                            false,
                            TEXT,
                            Align::Right,
                        );
                    }
                }
            }
        }
    }
    Some(c)
}

fn graph(c: &Canvas, g: Area, cpu: Option<i32>, history: &History) {
    let Some((end, _)) = history.points().last() else { return };
    let ink = if cpu.is_some() { ACCENT } else { DIM };
    let mut line: Vec<(f32, f32)> = Vec::new();
    let mut last = None;
    for (t, v) in history.points() {
        // A gap in the readings is a gap in the line.
        if last.is_some_and(|l| t - l > 10) {
            c.lines(&line, 2.0, ink);
            line.clear();
        }
        let x = g.x + g.w - 2.0 - (end - t) as f32 * (g.w - 4.0) / HISTORY_SECONDS as f32;
        let y = g.y + g.h - 3.0 - (v.clamp(30, 100) - 30) as f32 * (g.h - 6.0) / 70.0;
        line.push((x, y));
        last = Some(t);
    }
    c.lines(&line, 2.0, ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn sample() -> Reading {
        let mut r: Reading = serde_json::from_str(
            r#"{"time":1000,"cpu":85,"cores":[74,78,83,83,83,85,76,83,71,71,70,70,70,79,79,79],"power":159.1,
            "temps":[{"name":"System","c":40},{"name":"MOS","c":49}],"big":8,
            "fans":[{"name":"CPU Fan 1","rpm":1470,"duty":100},{"name":"SYS Fan 2","rpm":968,"duty":90},
            {"name":"SYS Fan 3","rpm":974,"duty":90}]}"#,
        )
        .unwrap();
        r.speeds = (0..16).map(|i| Some(if i < 8 { 5220 + i * 7 } else { 3996 + i % 3 })).collect();
        r
    }

    #[test]
    fn the_window_only_grows() {
        let mut s = Shape::START;
        s.grow(&sample());
        let tall = s;
        let mut fewer = sample();
        fewer.fans.clear();
        fewer.cores.clear();
        s.grow(&fewer);
        assert_eq!(s, tall);
        assert!(s.height() > Shape::START.height());
    }

    /// Not a test of anything: pictures to look at. `MSITEMP_PICTURES` names the folder.
    #[test]
    #[ignore]
    fn pictures() {
        let dir = std::path::PathBuf::from(std::env::var("MSITEMP_PICTURES").unwrap());
        let sheet = Canvas::new(1000, 330, 1.0).unwrap();
        for (row, light) in [false, true].into_iter().enumerate() {
            let y = row as i32 * 165;
            sheet
                .fill(Area::new(0.0, y as f32, 1000.0, 165.0), if light { 0xFFEE_EEEE } else { 0xFF1C_1C1C });
            let mut x = 12;
            for size in [16, 20, 24, 32] {
                for v in [Some(38), Some(62), Some(81), Some(97), Some(100), None] {
                    let i = icon(v, size, light).unwrap();
                    sheet.put(&i, x, y + 12);
                    x += size + 12;
                }
                x += 14;
            }
            // Large, to judge the pixels: the 16 and 24 pixel ones, four times.
            let mut x = 12;
            for (size, v) in [(16, 62), (16, 81), (16, 97), (16, 100), (24, 62), (24, 97), (24, 100)] {
                let i = icon(Some(v), size, light).unwrap();
                sheet.put_large(&i, x, y + 58, 4);
                x += size * 4 + 16;
            }
        }
        sheet.png(&dir.join("icons.png"));

        let mut h = History::new();
        for t in 0..150 {
            h.add(t * 2, 70 + (14.0 * (t as f32 / 9.0).sin()) as i32);
        }
        let r = sample();
        let mut shape = Shape::START;
        shape.grow(&r);
        let sheet = Canvas::new(1520, 740, 1.0).unwrap();
        sheet.fill(Area::new(0.0, 0.0, 760.0, 740.0), 0xFF2F_5D8A);
        sheet.fill(Area::new(760.0, 0.0, 760.0, 740.0), 0xFFFF_FFFF);
        for i in 0..4 {
            let now = if i == 3 {
                Err("The last reading is 45 s old. MSI Center's engine is not running")
            } else {
                Ok(&r)
            };
            sheet.put(&popup(now, &h, shape, 1.25).unwrap(), 10 + 378 * i, 20);
        }
        sheet.png(&dir.join("popup.png"));
    }
}
