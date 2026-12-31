//! What the tray remembers between readings.
use crate::reading::HOT;
use std::collections::VecDeque;

pub const ALERT_AT: i32 = 95;
pub const ALERT_AFTER: i64 = 30;
pub const HISTORY_SECONDS: i64 = 300;

pub struct History(VecDeque<(i64, i32)>);

impl History {
    pub const fn new() -> Self {
        Self(VecDeque::new())
    }
    /// The same reading twice counts once. If the clock was set back, what lies after the new time goes.
    pub fn add(&mut self, time: i64, c: i32) {
        while self.0.back().is_some_and(|(t, _)| *t > time) {
            self.0.pop_back();
        }
        if self.0.back().is_some_and(|(t, _)| *t == time) {
            return;
        }
        self.0.push_back((time, c));
        while self.0.front().is_some_and(|(t, _)| *t < time - HISTORY_SECONDS) {
            self.0.pop_front();
        }
    }
    pub fn points(&self) -> impl Iterator<Item = (i64, i32)> + '_ {
        self.0.iter().copied()
    }
}

pub struct Alert {
    since: Option<i64>,
    told: bool,
}

impl Alert {
    pub const fn new() -> Self {
        Self { since: None, told: false }
    }
    /// True once, when the CPU has been at ALERT_AT for ALERT_AFTER seconds. `None`: no fresh value.
    pub fn step(&mut self, cpu: Option<i32>, now: i64) -> bool {
        let Some(c) = cpu else {
            self.since = None;
            return false;
        };
        if c < HOT {
            self.told = false;
        }
        if c < ALERT_AT {
            self.since = None;
            return false;
        }
        // A start in the future means that the clock was set back: count from now.
        let since = self.since.filter(|s| *s <= now).unwrap_or(now);
        self.since = Some(since);
        if self.told || now - since < ALERT_AFTER {
            return false;
        }
        self.told = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_keeps_five_minutes_and_no_doubles() {
        let mut h = History::new();
        for t in 0..400 {
            h.add(t, 50);
            h.add(t, 51);
        }
        assert_eq!(h.points().count(), 301);
        assert_eq!(h.points().next(), Some((99, 50)));
    }

    #[test]
    fn history_goes_on_when_the_clock_is_set_back() {
        let mut h = History::new();
        for t in [5000, 5002, 5004] {
            h.add(t, 50);
        }
        h.add(5003, 60);
        assert_eq!(h.points().collect::<Vec<_>>(), [(5000, 50), (5002, 50), (5003, 60)]);
        h.add(1400, 70);
        h.add(1402, 71);
        assert_eq!(h.points().collect::<Vec<_>>(), [(1400, 70), (1402, 71)]);
    }

    #[test]
    fn alert_comes_when_the_clock_is_set_back() {
        let mut a = Alert::new();
        assert!(!a.step(Some(99), 5000));
        assert!(!a.step(Some(99), 1400));
        assert!(!a.step(Some(99), 1429));
        assert!(a.step(Some(99), 1430));
    }

    #[test]
    fn alert_once_per_hot_spell() {
        let mut a = Alert::new();
        assert!(!a.step(Some(99), 0));
        assert!(!a.step(Some(99), 29));
        assert!(a.step(Some(99), 30));
        assert!(!a.step(Some(99), 90));
        // swinging around 95 is the same spell
        assert!(!a.step(Some(92), 91));
        assert!(!a.step(Some(96), 92));
        assert!(!a.step(Some(96), 130));
        // below 90 ends it
        assert!(!a.step(Some(80), 131));
        assert!(!a.step(Some(96), 132));
        assert!(a.step(Some(96), 162));
    }

    #[test]
    fn a_short_peak_or_a_gap_does_not_count() {
        let mut a = Alert::new();
        a.step(Some(99), 0);
        a.step(Some(94), 20);
        assert!(!a.step(Some(99), 31));
        a.step(None, 40);
        assert!(!a.step(Some(99), 65));
    }
}
