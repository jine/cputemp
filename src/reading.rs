//! One reading, as it lies in `now.json`, and what it means.
use serde::{Deserialize, Serialize};

pub const OLD_AFTER: i64 = 10;
pub const WARM: i32 = 75;
pub const HOT: i32 = 90;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    /// Unix seconds, by the clock of the engine that measured it.
    pub time: i64,
    pub cpu: Option<i32>,
    pub cores: Vec<Option<i32>>,
    /// How many of the cores are P-cores. They come first. 0: not known.
    #[serde(default)]
    pub big: usize,
    /// MHz, in the order of `cores`, or empty.
    #[serde(default)]
    pub speeds: Vec<Option<i32>>,
    /// Watts.
    pub power: Option<f32>,
    pub temps: Vec<Temp>,
    pub fans: Vec<Fan>,
    /// Whether the case fans are at 100 %. None: they cannot be controlled here.
    #[serde(default)]
    pub boost: Option<bool>,
    /// Why the case fans are not as the user wants them.
    #[serde(default)]
    pub fan_error: Option<String>,
    /// Of the case fans, for the reader itself.
    #[cfg(any(windows, test))]
    #[serde(skip)]
    pub curves: Vec<crate::fans::Curve>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Temp {
    pub name: String,
    pub c: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fan {
    pub name: String,
    pub rpm: i32,
    pub duty: Option<i32>,
}

impl Reading {
    pub fn temp(&self, name: &str) -> Option<i32> {
        self.temps.iter().find(|t| t.name == name).and_then(|t| t.c)
    }
    /// As in "P1" and "E1", or "Core 1" when the kinds are not known.
    pub fn core_name(&self, i: usize) -> String {
        match i.checked_sub(self.big) {
            _ if self.big == 0 => format!("Core {}", i + 1),
            None => format!("P{}", i + 1),
            Some(e) => format!("E{}", e + 1),
        }
    }
    /// The cores as they are shown, two in a row: P-cores left and E-cores right, or simply half and half.
    pub fn core_rows(&self) -> Vec<[Option<usize>; 2]> {
        let n = self.cores.len();
        let left = if self.big > 0 && self.big < n { self.big } else { n.div_ceil(2) };
        let rows = left.max(n - left);
        (0..rows).map(|i| [(i < left).then_some(i), (left + i < n).then_some(left + i)]).collect()
    }
    pub fn turning(&self) -> impl Iterator<Item = &Fan> {
        self.fans.iter().filter(|f| f.rpm > 0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Freshness {
    Fresh,
    /// Seconds since it was measured.
    Old(i64),
    /// Seconds into the future: the clocks differ.
    Future(i64),
}

pub fn freshness(time: i64, now: i64) -> Freshness {
    let age = now.saturating_sub(time);
    if age > OLD_AFTER {
        Freshness::Old(age)
    } else if age < -OLD_AFTER {
        Freshness::Future(age.saturating_neg())
    } else {
        Freshness::Fresh
    }
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Level {
    Fine,
    Warm,
    Hot,
}

#[cfg(any(windows, test))]
pub fn level(c: i32) -> Level {
    if c >= HOT {
        Level::Hot
    } else if c >= WARM {
        Level::Warm
    } else {
        Level::Fine
    }
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_after_ten_seconds() {
        assert_eq!(freshness(100, 110), Freshness::Fresh);
        assert_eq!(freshness(100, 111), Freshness::Old(11));
        assert_eq!(freshness(110, 100), Freshness::Fresh);
        assert_eq!(freshness(160, 100), Freshness::Future(60));
        assert_eq!(freshness(i64::MIN, 100), Freshness::Old(i64::MAX));
    }

    #[test]
    fn cores_of_two_kinds_of_one_and_from_an_old_reader() {
        let old = r#"{"time":1,"cpu":1,"cores":[1,2,3],"power":null,"temps":[],"fans":[]}"#;
        let mut r: Reading = serde_json::from_str(old).unwrap();
        assert_eq!((r.big, r.speeds.len()), (0, 0));
        assert_eq!(r.core_name(2), "Core 3");
        assert_eq!(r.core_rows(), [[Some(0), Some(2)], [Some(1), None]]);
        r.big = 1;
        assert_eq!((r.core_name(0), r.core_name(1)), ("P1".into(), "E1".into()));
        assert_eq!(r.core_rows(), [[Some(0), Some(1)], [None, Some(2)]]);
        r.big = 3;
        assert_eq!(r.core_rows(), [[Some(0), Some(2)], [Some(1), None]]);
        r.cores.clear();
        assert!(r.core_rows().is_empty());
    }

    #[test]
    fn levels() {
        assert_eq!(level(74), Level::Fine);
        assert_eq!(level(75), Level::Warm);
        assert_eq!(level(89), Level::Warm);
        assert_eq!(level(90), Level::Hot);
    }
}
