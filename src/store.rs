//! The history on disk: written by the reader, read by the tray. See docs/design.md for the format.
use crate::reading::Reading;
use std::{
    fmt::Write as _,
    fs, io,
    io::Write as _,
    path::{Path, PathBuf},
};

const HOUR: i64 = 3600;
const DAY: i64 = 86400;
/// Files older than this many hours, or days, are deleted.
const HOURS_KEPT: i64 = 1;
const DAYS_KEPT: i64 = 7;

/// The columns of a reading. The first letter is the kind: Temperature, core temperature, Speed, Watts, Fan.
pub fn values(r: &Reading) -> Vec<(String, Option<f32>)> {
    let mut all: Vec<(String, Option<f32>)> = Vec::new();
    let mut add = |kind: char, name: &str, v: Option<f32>| {
        let mut key = format!("{kind} {name}");
        let mut n = 2;
        while all.iter().any(|(k, _)| *k == key) {
            key = format!("{kind} {name} ({n})");
            n += 1;
        }
        all.push((key, v));
    };
    add('T', "CPU", r.cpu.map(|c| c as f32));
    for t in &r.temps {
        add('T', &t.name, t.c.map(|c| c as f32));
    }
    for (i, c) in r.cores.iter().enumerate() {
        add('C', &r.core_name(i), c.map(|c| c as f32));
    }
    for (i, s) in r.speeds.iter().enumerate() {
        add('S', &r.core_name(i), s.map(|s| s as f32));
    }
    add('W', "Power", r.power);
    for f in &r.fans {
        add('F', &f.name, Some(f.rpm as f32));
    }
    all
}

#[derive(Default, Clone, Copy)]
struct Sum {
    sum: f64,
    n: u32,
    max: f32,
}

impl Sum {
    fn add(&mut self, average: f32, max: f32) {
        self.max = if self.n == 0 { max } else { self.max.max(max) };
        self.sum += f64::from(average);
        self.n += 1;
    }
    fn get(&self) -> Option<Value> {
        (self.n > 0).then(|| Value { average: (self.sum / f64::from(self.n)) as f32, max: self.max })
    }
}

/// One of the two files that are written now: its name, and the header that is already in it.
type Open = Option<(String, String)>;

pub struct Store {
    dir: PathBuf,
    last: Option<i64>,
    header: String,
    minute: i64,
    sums: Vec<Sum>,
    hour_file: Open,
    day_file: Open,
}

/// Without trailing zeros, one digit after the point.
fn short(v: f32) -> String {
    let s = format!("{v:.1}");
    s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
}

impl Store {
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.into(),
            last: None,
            header: String::new(),
            minute: 0,
            sums: Vec::new(),
            hour_file: None,
            day_file: None,
        }
    }

    /// The same reading twice counts once.
    pub fn add(&mut self, r: &Reading) -> io::Result<()> {
        if self.last == Some(r.time) {
            return Ok(());
        }
        self.last = Some(r.time);
        let values = values(r);
        let names: Vec<&str> = values.iter().map(|(k, _)| k.as_str()).collect();
        let header = format!("#{};", serde_json::to_string(&names).map_err(io::Error::other)?);
        let minute = r.time.div_euclid(60);
        let mut result = Ok(());
        if minute != self.minute || header != self.header {
            result = self.end_minute();
            (self.minute, self.header) = (minute, header);
            self.sums = vec![Sum::default(); values.len()];
        }
        let mut line = r.time.to_string();
        for (sum, (_, v)) in self.sums.iter_mut().zip(&values) {
            match v {
                Some(v) => {
                    sum.add(*v, *v);
                    let _ = write!(line, " {}", short(*v));
                }
                None => line += " -",
            }
        }
        let name = |n| format!("hour-{n}.txt");
        result.and(append(&self.dir, &mut self.hour_file, r.time.div_euclid(HOUR), name, &self.header, &line))
    }

    fn end_minute(&mut self) -> io::Result<()> {
        if self.sums.iter().all(|s| s.n == 0) {
            return Ok(());
        }
        let time = self.minute * 60;
        let mut line = time.to_string();
        for s in &self.sums {
            match s.get() {
                Some(v) => _ = write!(line, " {}/{}", short(v.average), short(v.max)),
                None => line += " -",
            }
        }
        let name = |n| format!("day-{n}.txt");
        append(&self.dir, &mut self.day_file, time.div_euclid(DAY), name, &self.header, &line)
    }
}

fn append(
    dir: &Path,
    open: &mut Open,
    number: i64,
    name: impl Fn(i64) -> String,
    header: &str,
    line: &str,
) -> io::Result<()> {
    let file = name(number);
    let mut text = String::new();
    // Taken out, so that the header is written again after a failure.
    let before = open.take();
    if before.as_ref().is_none_or(|(f, _)| *f != file) {
        clean(dir, number, &file);
    }
    if before.as_ref().is_none_or(|(f, h)| *f != file || h != header) {
        // The line end first: the last line may have been cut off.
        let _ = write!(text, "\n{header}\n");
    }
    let _ = writeln!(text, "{line};");
    fs::OpenOptions::new().append(true).create(true).open(dir.join(&file))?.write_all(text.as_bytes())?;
    *open = Some((file, header.into()));
    Ok(())
}

/// Deletes the files of this kind that are too old. What cannot be deleted now is tried again with the next file.
fn clean(dir: &Path, number: i64, file: &str) {
    let (kind, keep) = if file.starts_with("hour-") { ("hour-", HOURS_KEPT) } else { ("day-", DAYS_KEPT) };
    for f in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = f.file_name();
        let n = name.to_str().and_then(|n| n.strip_prefix(kind)?.strip_suffix(".txt")?.parse::<i64>().ok());
        if n.is_some_and(|n| n < number - keep) {
            let _ = fs::remove_file(f.path());
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Value {
    pub average: f32,
    pub max: f32,
}

#[derive(Default)]
pub struct Data {
    /// Kind and name, as `values` makes them.
    pub names: Vec<String>,
    /// By time. A row can be shorter than `names`.
    pub rows: Vec<(i64, Vec<Option<Value>>)>,
}

fn value(s: &str) -> Option<Option<Value>> {
    if s == "-" {
        return Some(None);
    }
    let number = |s: &str| s.parse::<f32>().ok().filter(|v| v.is_finite());
    let (average, max) = s.split_once('/').unwrap_or((s, s));
    Some(Some(Value { average: number(average)?, max: number(max)? }))
}

/// Whether every reading since `from` is still kept, and not only one row per minute.
pub fn every_reading(from: i64, now: i64) -> bool {
    from.div_euclid(HOUR) >= now.div_euclid(HOUR) - HOURS_KEPT
}

/// What was measured from `from` to `to`: every reading, or one row per minute.
pub fn load(dir: &Path, from: i64, to: i64, minutes: bool) -> Data {
    let mut data = Data::default();
    let (kind, length) = if minutes { ("day", DAY) } else { ("hour", HOUR) };
    for n in from.div_euclid(length)..=to.div_euclid(length) {
        let Ok(bytes) = fs::read(dir.join(format!("{kind}-{n}.txt"))) else { continue };
        data.read(&String::from_utf8_lossy(&bytes), from, to);
    }
    // They are out of order only if the clock was set back.
    data.rows.sort_by_key(|(t, _)| *t);
    data
}

impl Data {
    fn read(&mut self, text: &str, from: i64, to: i64) {
        // Where each column of the file goes.
        let mut columns: Vec<usize> = Vec::new();
        for line in text.lines().filter_map(|l| l.strip_suffix(';')) {
            if let Some(header) = line.strip_prefix('#') {
                let names: Vec<String> = serde_json::from_str(header).unwrap_or_default();
                columns = names
                    .into_iter()
                    .map(|n| {
                        self.names.iter().position(|m| *m == n).unwrap_or_else(|| {
                            self.names.push(n);
                            self.names.len() - 1
                        })
                    })
                    .collect();
                continue;
            }
            let mut parts = line.split(' ');
            let Some(time) = parts.next().and_then(|t| t.parse::<i64>().ok()) else { continue };
            if time < from || time > to {
                continue;
            }
            let Some(values) = parts.map(value).collect::<Option<Vec<_>>>() else { continue };
            if columns.is_empty() || values.len() != columns.len() {
                continue;
            }
            let mut row = vec![None; self.names.len()];
            for (c, v) in columns.iter().zip(values) {
                row[*c] = v;
            }
            self.rows.push((time, row));
        }
    }

    /// One column for a graph that is `width` points wide: the points, and None where there is a gap.
    pub fn line(
        &self,
        column: usize,
        from: i64,
        to: i64,
        width: usize,
        gap: i64,
    ) -> Vec<Option<(f32, Value)>> {
        let span = (to - from).max(1);
        let width = width.max(1);
        let mut points = Vec::new();
        let mut last: Option<i64> = None;
        let mut bucket = (0, Sum::default());
        let end = |(at, sum): (usize, Sum)| sum.get().map(|v| (at as f32, v));
        for (t, row) in &self.rows {
            let Some(v) = row.get(column).copied().flatten() else { continue };
            let at = ((t - from).clamp(0, span) * (width as i64 - 1) / span) as usize;
            let broken = last.is_some_and(|l| t - l > gap);
            if broken || at != bucket.0 {
                points.extend(end(bucket).map(Some));
                bucket = (at, Sum::default());
            }
            if broken {
                points.push(None);
            }
            bucket.1.add(v.average, v.max);
            last = Some(*t);
        }
        points.extend(end(bucket).map(Some));
        points
    }

    /// Everything as a table for a spreadsheet, which wants the separator and the decimal sign of the country.
    pub fn csv(&self, minutes: bool, separator: &str, point: &str, time: impl Fn(i64) -> String) -> String {
        let mut text = String::from("Time");
        for key in &self.names {
            let unit = match key.as_bytes()[..] {
                [b'S', ..] => "MHz",
                [b'W', ..] => "W",
                [b'F', ..] => "RPM",
                _ => "°C",
            };
            let name = format!("{} {unit}", key.get(2..).unwrap_or(""));
            for what in if minutes { &[" average", " highest"][..] } else { &[""] } {
                let _ = write!(text, "{separator}\"{}{what}\"", name.replace('"', "\"\""));
            }
        }
        for (t, row) in &self.rows {
            let _ = write!(text, "\r\n{}", time(*t));
            for column in 0..self.names.len() {
                let v = row.get(column).copied().flatten();
                let of = |v: Option<f32>| v.map_or(String::new(), |v| short(v).replace('.', point));
                let _ = write!(text, "{separator}{}", of(v.map(|v| v.average)));
                if minutes {
                    let _ = write!(text, "{separator}{}", of(v.map(|v| v.max)));
                }
            }
        }
        text + "\r\n"
    }

    /// The row nearest to this time, if it is not further away than `reach`.
    pub fn nearest(&self, time: i64, reach: i64) -> Option<&(i64, Vec<Option<Value>>)> {
        let i = self.rows.partition_point(|(t, _)| *t < time);
        let near = [i.checked_sub(1), Some(i)].into_iter().flatten().filter_map(|i| self.rows.get(i));
        near.min_by_key(|(t, _)| (t - time).abs()).filter(|(t, _)| (t - time).abs() <= reach)
    }
}

/// Lower end, upper end and step of an axis with three to six round marks.
pub fn axis(low: f32, high: f32) -> (f32, f32, f32) {
    let rough = ((high - low) / 4.0).max(0.01);
    let power = 10f32.powf(rough.log10().floor());
    let step =
        [1.0, 2.0, 5.0, 10.0].into_iter().map(|m| m * power).find(|s| *s >= rough * 0.999).unwrap_or(rough);
    let (low, mut high) = ((low / step).floor() * step, (high / step).ceil() * step);
    if high <= low {
        high = low + step;
    }
    (low, high, step)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reading::{Fan, Temp};

    fn reading(time: i64, cpu: Option<i32>) -> Reading {
        Reading {
            time,
            cpu,
            cores: vec![Some(70), None],
            big: 1,
            speeds: vec![Some(5251), Some(4000)],
            power: Some(160.55),
            temps: vec![Temp { name: "System".into(), c: Some(40) }],
            fans: vec![
                Fan { name: "Fan".into(), rpm: 900, duty: None },
                Fan { name: "Fan".into(), rpm: 0, duty: None },
            ],
            boost: None,
            fan_error: None,
            curves: Vec::new(),
        }
    }

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("msitemp-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn cpu(d: &Data) -> Vec<(i64, f32, f32)> {
        let c = d.names.iter().position(|n| n == "T CPU").unwrap();
        d.rows.iter().filter_map(|(t, r)| r[c].map(|v| (*t, v.average, v.max))).collect()
    }

    #[test]
    fn comes_back_as_it_was() {
        let d = folder("back");
        let mut s = Store::new(&d);
        s.add(&reading(7198, Some(80))).unwrap();
        s.add(&reading(7198, Some(81))).unwrap();
        s.add(&reading(7200, None)).unwrap();
        s.add(&reading(7202, Some(90))).unwrap();
        let data = load(&d, 7000, 8000, false);
        assert_eq!(
            data.names,
            ["T CPU", "T System", "C P1", "C E1", "S P1", "S E1", "W Power", "F Fan", "F Fan (2)"]
        );
        assert_eq!(cpu(&data), [(7198, 80.0, 80.0), (7202, 90.0, 90.0)]);
        assert_eq!(data.rows.len(), 3);
        assert_eq!(data.rows[0].1[6], Some(Value { average: 160.6, max: 160.6 }));
        assert_eq!(data.rows[0].1[3], None);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_minute_has_its_average_and_its_peak() {
        let d = folder("minute");
        let mut s = Store::new(&d);
        for (t, c) in [(600, 80), (602, 80), (604, 98), (660, 50)] {
            s.add(&reading(t, Some(c))).unwrap();
        }
        assert_eq!(cpu(&load(&d, 0, 1000, true)), [(600, 86.0, 98.0)]);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_cut_line_does_not_count_and_a_restart_goes_on() {
        let d = folder("cut");
        Store::new(&d).add(&reading(100, Some(80))).unwrap();
        let mut f = fs::OpenOptions::new().append(true).open(d.join("hour-0.txt")).unwrap();
        f.write_all(b"102 8").unwrap();
        let mut other = reading(104, Some(82));
        other.temps.clear();
        Store::new(&d).add(&other).unwrap();
        let data = load(&d, 0, 1000, false);
        assert_eq!(cpu(&data), [(100, 80.0, 80.0), (104, 82.0, 82.0)]);
        assert_eq!(data.rows[1].1[1], None);
        assert_eq!(data.rows[1].1[2].unwrap().average, 70.0);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn every_reading_is_kept_for_this_hour_and_the_one_before() {
        assert!(every_reading(8 * HOUR, 10 * HOUR - 1));
        assert!(!every_reading(8 * HOUR - 1, 9 * HOUR));
    }

    #[test]
    fn old_files_go_and_others_stay() {
        let d = folder("old");
        for f in ["hour-7.txt", "hour-8.txt", "hour-9.txt", "day-0.txt", "now.json", "hour-x.txt"] {
            fs::write(d.join(f), "").unwrap();
        }
        Store::new(&d).add(&reading(9 * HOUR, Some(1))).unwrap();
        let mut left: Vec<_> =
            fs::read_dir(&d).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["day-0.txt", "hour-8.txt", "hour-9.txt", "hour-x.txt", "now.json"]);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn lines_keep_peaks_and_gaps() {
        let row = |t, c: f32| (t, vec![Some(Value { average: c, max: c + 1.0 })]);
        let d = Data {
            names: vec!["T CPU".into()],
            rows: vec![row(0, 10.0), row(1, 20.0), row(50, 30.0), row(100, 40.0)],
        };
        let v = |average, max| Value { average, max };
        assert_eq!(
            d.line(0, 0, 100, 11, 60),
            [Some((0.0, v(15.0, 21.0))), Some((5.0, v(30.0, 31.0))), Some((10.0, v(40.0, 41.0)))]
        );
        // 49 s from 1 to 50 is no gap yet, 50 s from 50 to 100 is one
        assert_eq!(d.line(0, 0, 100, 11, 49)[2], None);
        assert!(d.line(3, 0, 100, 11, 60).is_empty());
        assert_eq!(d.nearest(48, 5).unwrap().0, 50);
        assert!(d.nearest(30, 5).is_none());
        assert!(Data::default().nearest(1, 5).is_none());
    }

    #[test]
    fn a_table_for_a_spreadsheet() {
        let v = |average, max| Some(Value { average, max });
        let d = Data {
            names: vec!["T CPU".into(), "S P1".into(), "F \"A\"; B".into()],
            // The first row is from before the fan was there.
            rows: vec![
                (5, vec![v(80.0, 91.0), None]),
                (7, vec![v(80.5, 80.5), v(5251.0, 5300.0), v(0.0, 0.0)]),
            ],
        };
        assert_eq!(
            d.csv(false, ";", ",", |t| format!("t{t}")),
            "Time;\"CPU °C\";\"P1 MHz\";\"\"\"A\"\"; B RPM\"\r\nt5;80;;\r\nt7;80,5;5251;0\r\n"
        );
        let minutes = d.csv(true, ",", ".", |t| t.to_string());
        assert!(minutes.starts_with("Time,\"CPU °C average\",\"CPU °C highest\",\"P1 MHz average\""));
        assert!(minutes.ends_with("\r\n5,80,91,,,,\r\n7,80.5,80.5,5251,5300,0,0\r\n"));
    }

    #[test]
    fn axes_are_round() {
        assert_eq!(axis(38.0, 99.0), (20.0, 100.0, 20.0));
        assert_eq!(axis(0.0, 212.0), (0.0, 300.0, 100.0));
        assert_eq!(axis(0.0, 0.0).0, 0.0);
        assert!(axis(5.0, 5.0).1 > 5.0);
    }
}
