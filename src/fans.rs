//! Boost: the two case fans at 100 %, and back to their own curves. Runs in the reader, the only part that may send
//! MSI Center anything, and what is here is all that it sends.
use crate::reading::Reading;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// SYS Fan 2 and 3, as MSI Center numbers them.
pub const CASE_FANS: [i64; 2] = [5, 6];
const FILE: &str = "fans.json";
/// Seconds until a change must be seen. MSI Center answers "Success" even when it does nothing.
const PATIENCE: i64 = 14;
const TRIES: u32 = 3;

/// How fast a fan is to turn at which temperature, and how fast it is told to turn now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    pub id: i64,
    /// Degrees and percent.
    pub points: Vec<(i32, i32)>,
    #[serde(skip)]
    pub duty: i32,
    /// Of the sensor that it follows.
    #[serde(skip)]
    pub degrees: Option<i32>,
}

impl Curve {
    /// What the curve says for the heat that there is.
    fn wanted(&self) -> Option<i32> {
        let t = self.degrees?;
        let (first, last) = (self.points.first()?, self.points.last()?);
        let between = self.points.windows(2).find(|w| t >= w[0].0 && t < w[1].0);
        Some(match between {
            Some(w) => w[0].1 + (w[1].1 - w[0].1) * (t - w[0].0) / (w[1].0 - w[0].0),
            None if t < first.0 => first.1,
            None => last.1,
        })
    }
    /// MSI Center shows the curve also while the fan has a fixed speed, so it is the speed that tells. None: it cannot
    /// be known now, because the curve itself asks for about full speed or the sensor says nothing.
    fn is_followed(&self) -> Option<bool> {
        self.wanted().filter(|w| *w < 93).map(|w| (w - self.duty).abs() <= 6)
    }
    /// Rises with the heat, as a fan's own curve does.
    fn is_own(&self) -> bool {
        let rises = |w: &[(i32, i32)]| w[0].0 <= w[1].0 && w[0].1 <= w[1].1;
        let sane = self.points.iter().all(|(t, d)| (0..=120).contains(t) && (0..=100).contains(d));
        self.points.len() == 4
            && sane
            && self.points.windows(2).all(rises)
            && self.points[0].1 < self.points[3].1
    }
    fn command(&self) -> String {
        let points: String = self.points.iter().map(|(t, d)| format!("{t};{d};")).collect();
        format!("SetSmartFAN;{};{points}", self.id)
    }
}

fn same(a: &[Curve], b: &[Curve]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.id == b.id && a.points == b.points)
}

/// What MSI Center was told last, and when.
#[derive(Clone, Copy, PartialEq)]
enum Told {
    Nothing,
    Boost,
    Own(i64),
}

pub struct Fans {
    file: PathBuf,
    /// The fans' own curves, from before Boost until they are seen to be followed again. Also on disk, so that a new
    /// start can put them back.
    own: Option<Vec<Curve>>,
    told: Told,
    tries: u32,
    again_at: i64,
    /// Boost did not work. It is tried again when the user has switched it off in between.
    failed: bool,
    error: Option<String>,
}

impl Fans {
    pub fn new(dir: &Path) -> Self {
        let file = dir.join(FILE);
        let own = fs::read_to_string(&file)
            .ok()
            .and_then(|s| serde_json::from_str::<Vec<Curve>>(&s).ok())
            .filter(|c| c.iter().map(|c| c.id).eq(CASE_FANS) && c.iter().all(Curve::is_own));
        Self { file, own, told: Told::Nothing, tries: 0, again_at: 0, failed: false, error: None }
    }

    /// Goes one step towards what is wanted, and notes in the reading how it is.
    pub fn step(&mut self, boost: bool, r: &mut Reading, send: &mut dyn FnMut(&str) -> Result<(), String>) {
        if r.curves.iter().map(|c| c.id).ne(CASE_FANS) {
            // Another board, or MSI Center does not say.
            return;
        }
        if !boost && self.failed {
            (self.failed, self.error) = (false, None);
        }
        let full = r.curves.iter().all(|c| c.duty >= 99);
        if boost && !self.failed {
            if self.own.is_none() {
                self.keep(r);
            }
            if self.own.is_some() {
                if self.told == Told::Boost && full {
                    (self.tries, self.error) = (0, None);
                } else {
                    self.speed_up(r, send);
                }
            }
        } else if self.own.is_some() {
            self.go_back(r, send);
        }
        r.boost = Some(full && self.own.is_some());
        r.fan_error = self.error.clone();
    }

    fn give_up(&mut self, why: String) {
        (self.failed, self.tries, self.again_at) = (true, 0, 0);
        self.error = Some(why);
    }

    /// Puts the own curves on disk before anything changes. Only those that are in use: a speed that the user has fixed
    /// in MSI Center could not be put back.
    fn keep(&mut self, r: &Reading) {
        if !r.curves.iter().all(|c| c.is_own() && c.is_followed() == Some(true)) {
            // The speed may only be on its way to what the curve says.
            self.tries += 1;
            if self.tries > PATIENCE as u32 / 2 {
                self.give_up(
                    "The case fans do not follow a curve now, or are already near full speed".into(),
                );
            }
            return;
        }
        let text = serde_json::to_string(&r.curves).unwrap_or_default();
        // Through a second file, so that it is never half of one.
        let new = self.file.with_extension("json.new");
        match fs::write(&new, text).and_then(|()| fs::rename(&new, &self.file)) {
            Ok(()) => (self.own, self.tries, self.again_at) = (Some(r.curves.clone()), 0, 0),
            Err(e) => self.give_up(format!("The fan curves cannot be saved: {e}")),
        }
    }

    fn speed_up(&mut self, r: &Reading, send: &mut dyn FnMut(&str) -> Result<(), String>) {
        if self.told != Told::Boost {
            (self.tries, self.again_at) = (0, 0);
        }
        if r.time < self.again_at {
            return;
        }
        if self.tries >= TRIES {
            let why = self.error.take();
            return self.give_up(why.unwrap_or("MSI Center did not speed up the case fans".into()));
        }
        self.tries += 1;
        self.again_at = r.time + PATIENCE;
        // Before the first command, since a failure does not tell how much of it was done.
        self.told = Told::Boost;
        let commands = CASE_FANS.map(|id| format!("SetManualFAN;{id};100;"));
        self.error = tell(&commands, send).err();
    }

    /// Always sends the curves, whatever the speed is: a command may not have shown its effect yet.
    fn go_back(&mut self, r: &Reading, send: &mut dyn FnMut(&str) -> Result<(), String>) {
        let own = self.own.as_deref().unwrap_or_default();
        if let Told::Own(at) = self.told {
            if r.time < at + PATIENCE {
                return;
            }
            let followed: Vec<_> = r.curves.iter().map(Curve::is_followed).collect();
            if same(own, &r.curves) && !followed.contains(&Some(false)) {
                if !self.failed {
                    self.error = None;
                }
                // Only what is seen to be followed may be forgotten. Until it can be seen, this waits.
                if !followed.contains(&None) && fs::remove_file(&self.file).is_ok() {
                    (self.own, self.told, self.tries, self.again_at) = (None, Told::Nothing, 0, 0);
                }
                return;
            }
        } else if self.told == Told::Boost {
            (self.told, self.tries, self.again_at) = (Told::Nothing, 0, 0);
        }
        if r.time < self.again_at {
            return;
        }
        let commands: Vec<String> = own.iter().map(Curve::command).collect();
        let result = tell(&commands, send);
        self.told = if result.is_ok() { Told::Own(r.time) } else { Told::Nothing };
        self.tries += 1;
        // It is never given up, only tried less often.
        self.again_at = r.time + if self.tries < TRIES { PATIENCE } else { 60 };
        if self.tries > TRIES {
            self.error = Some("MSI Center did not take the fan curves back".into());
        } else if !self.failed {
            self.error = result.err();
        }
    }
}

/// MSI Center's lock on the fans comes first. Its engine sets it again when it starts.
fn tell(commands: &[String], send: &mut dyn FnMut(&str) -> Result<(), String>) -> Result<(), String> {
    send("SetUnlockFan;")?;
    commands.iter().try_for_each(|c| send(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MSI Center, as far as the fans go.
    struct Engine {
        curves: Vec<Curve>,
        obeys: bool,
        /// The pipe is gone.
        deaf: bool,
        /// Seconds until a new speed shows, and what is on its way.
        delay: i64,
        coming: Vec<(i64, i64, i32)>,
        heard: Vec<String>,
        time: i64,
    }

    fn own() -> Vec<Curve> {
        [50, 58]
            .iter()
            .zip(CASE_FANS)
            .map(|(d, id)| Curve {
                id,
                points: vec![(20, 33), (40, *d), (50, 83), (60, 100)],
                duty: 86,
                degrees: Some(52),
            })
            .collect()
    }

    impl Engine {
        fn new() -> Self {
            Self {
                curves: own(),
                obeys: true,
                deaf: false,
                delay: 0,
                coming: Vec::new(),
                heard: Vec::new(),
                time: 1000,
            }
        }
        fn run(&mut self, fans: &mut Fans, boost: bool, steps: usize) -> Reading {
            let mut last = None;
            for _ in 0..steps {
                self.time += 2;
                let now = self.time;
                for (_, id, duty) in self.coming.extract_if(.., |c| c.0 <= now) {
                    self.curves.iter_mut().find(|f| f.id == id).unwrap().duty = duty;
                }
                let mut r: Reading = serde_json::from_str(
                    r#"{"time":0,"cpu":1,"cores":[],"power":null,"temps":[],"fans":[]}"#,
                )
                .unwrap();
                (r.time, r.curves) = (self.time, self.curves.clone());
                fans.step(boost, &mut r, &mut |c| {
                    self.heard.push(c.into());
                    let n: Vec<i32> = c.split(';').filter_map(|s| s.parse().ok()).collect();
                    if self.deaf {
                        return Err("gone".into());
                    }
                    if self.obeys && n.len() > 1 {
                        let f = self.curves.iter_mut().find(|f| f.id == i64::from(n[0])).unwrap();
                        // As seen on a real board: a fixed speed leaves the curve as it is.
                        let duty = if c.starts_with("SetManualFAN;") {
                            n[1]
                        } else {
                            f.points = n[1..].chunks(2).map(|p| (p[0], p[1])).collect();
                            f.wanted().unwrap()
                        };
                        if self.delay == 0 {
                            f.duty = duty;
                        } else {
                            self.coming.push((now + self.delay, f.id, duty));
                        }
                    }
                    Ok(())
                });
                last = Some(r);
            }
            last.unwrap()
        }
    }

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cputemp-fans-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn full(e: &Engine) -> bool {
        e.curves.iter().all(|c| c.duty == 100)
    }

    #[test]
    fn there_and_back() {
        let d = folder("back");
        let (mut e, mut f) = (Engine::new(), Fans::new(&d));
        assert_eq!(e.run(&mut f, false, 5).boost, Some(false));
        assert!(e.heard.is_empty() && !d.join(FILE).exists());
        let r = e.run(&mut f, true, 5);
        assert_eq!((r.boost, r.fan_error), (Some(true), None));
        assert_eq!(e.heard, ["SetUnlockFan;", "SetManualFAN;5;100;", "SetManualFAN;6;100;"]);
        assert!(d.join(FILE).exists());
        e.heard.clear();
        assert_eq!(e.run(&mut f, false, 9).boost, Some(false));
        assert_eq!(
            e.heard,
            [
                "SetUnlockFan;",
                "SetSmartFAN;5;20;33;40;50;50;83;60;100;",
                "SetSmartFAN;6;20;33;40;58;50;83;60;100;"
            ]
        );
        assert!(e.curves == own() && !d.join(FILE).exists());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn switched_off_before_the_speed_has_risen() {
        let d = folder("quick");
        let (mut e, mut f) = (Engine::new(), Fans::new(&d));
        e.delay = 5;
        e.run(&mut f, true, 1);
        assert_eq!(e.heard.len(), 3);
        let r = e.run(&mut f, false, 30);
        assert_eq!((r.boost, r.fan_error), (Some(false), None));
        assert_eq!(e.heard.len(), 6);
        assert!(e.curves == own() && !d.join(FILE).exists());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_way_back_that_fails_while_it_is_hot_is_not_forgotten() {
        let d = folder("hot");
        let (mut e, mut f) = (Engine::new(), Fans::new(&d));
        e.run(&mut f, true, 5);
        let heat = |e: &mut Engine, t| e.curves.iter_mut().for_each(|c| c.degrees = Some(t));
        // The own curve asks for full speed too, so nobody can see a difference.
        heat(&mut e, 70);
        e.deaf = true;
        assert_eq!(e.run(&mut f, false, 5).fan_error, Some("gone".into()));
        assert!(d.join(FILE).exists());
        (e.deaf, e.obeys) = (false, false);
        e.run(&mut f, false, 60);
        assert!(d.join(FILE).exists());
        // Cooler: now it shows that MSI Center did not do it.
        heat(&mut e, 52);
        e.obeys = true;
        assert!(full(&e));
        e.run(&mut f, false, 60);
        assert!(e.curves == own() && !d.join(FILE).exists());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_new_reader_puts_the_curves_back() {
        let d = folder("new");
        let mut e = Engine::new();
        e.run(&mut Fans::new(&d), true, 5);
        assert!(full(&e));
        let r = e.run(&mut Fans::new(&d), false, 9);
        assert_eq!((r.boost, r.fan_error), (Some(false), None));
        assert!(e.curves == own() && !d.join(FILE).exists());
        // Boost at once again in a new reader: what was kept before still counts.
        e.run(&mut Fans::new(&d), true, 5);
        assert_eq!(e.run(&mut Fans::new(&d), true, 5).boost, Some(true));
        assert!(same(Fans::new(&d).own.as_deref().unwrap(), &own()));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn success_is_not_believed() {
        let d = folder("deaf");
        let (mut e, mut f) = (Engine::new(), Fans::new(&d));
        e.obeys = false;
        let r = e.run(&mut f, true, 60);
        assert_eq!(r.boost, Some(false));
        assert!(r.fan_error.unwrap().contains("did not speed up"));
        // Three tries, and the own curves once.
        assert_eq!(e.heard.len(), 12);
        assert!(!d.join(FILE).exists());
        // It says so until the user switches Boost off, and then it can be tried again.
        assert!(e.run(&mut f, true, 60).fan_error.is_some());
        assert_eq!(e.heard.len(), 12);
        assert_eq!(e.run(&mut f, false, 1).fan_error, None);
        e.obeys = true;
        assert_eq!(e.run(&mut f, true, 5).boost, Some(true));
        // The way back is never given up, and the curves are not forgotten.
        e.obeys = false;
        let r = e.run(&mut f, false, 200);
        assert!(r.fan_error.unwrap().contains("take the fan curves back") && d.join(FILE).exists());
        e.obeys = true;
        let r = e.run(&mut f, false, 60);
        assert_eq!((r.boost, r.fan_error), (Some(false), None));
        assert!(!d.join(FILE).exists());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_speed_tells_whether_a_curve_is_followed() {
        let mut c = own().remove(0);
        for (t, w) in [(10, 33), (20, 33), (30, 41), (52, 86), (60, 100), (90, 100)] {
            c.degrees = Some(t);
            assert_eq!(c.wanted(), Some(w), "{t}");
        }
        for (degrees, duty, is) in [
            (Some(52), 100, Some(false)),
            (Some(52), 88, Some(true)),
            (Some(61), 100, None),
            (None, 88, None),
        ] {
            (c.degrees, c.duty) = (degrees, duty);
            assert_eq!(c.is_followed(), is);
        }
    }

    #[test]
    fn no_boost_without_a_way_back() {
        let d = folder("fixed");
        type Change = fn(&mut Curve);
        let changes: [Change; 4] = [
            // Fixed by the user in MSI Center, a curve that is none, no sensor, and already near full speed.
            |c| c.duty = 40,
            |c| c.points = vec![(32, 100); 4],
            |c| c.degrees = None,
            |c| (c.degrees, c.duty) = (Some(70), 100),
        ];
        for change in changes {
            let (mut e, mut f) = (Engine::new(), Fans::new(&d));
            e.curves.iter_mut().for_each(change);
            let r = e.run(&mut f, true, 20);
            assert_eq!(r.boost, Some(false));
            assert!(r.fan_error.unwrap().contains("do not follow a curve"));
            assert_eq!(e.run(&mut f, false, 20).fan_error, None);
            assert!(e.heard.is_empty() && !d.join(FILE).exists());
        }
        // A file that is none is not used either.
        fs::write(d.join(FILE), "[{").unwrap();
        let mut e = Engine::new();
        e.run(&mut Fans::new(&d), false, 9);
        assert!(e.heard.is_empty());
        e.curves.pop();
        assert_eq!(e.run(&mut Fans::new(&d), true, 9).boost, None);
        fs::remove_dir_all(d).unwrap();
    }
}
