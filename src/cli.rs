//! `msitemp` in WSL.
use crate::reading::{Freshness, HOT, Reading, WARM, freshness, unix_now};
use std::{fmt::Write, io::Write as _, path::Path, time::Duration};

const DIR: &str = "/mnt/c/ProgramData/msitemp";
const HELP: &str = "\
msitemp: the CPU's temperature, fans and power, seen from WSL

  msitemp          once
  msitemp -w [s]   again every s seconds (2), until Ctrl-C
  msitemp -n       only the number, for scripts

The numbers come from MSI Center on Windows, through the task \"msitemp reader\".
Exit code: 0 fine, 1 the CPU is at 90 degrees or more, 2 cannot be read.
Another folder than /mnt/c/ProgramData/msitemp: MSITEMP_DIR=<folder> msitemp";

#[derive(Debug, PartialEq)]
pub enum Mode {
    Once,
    Number,
    Watch(f64),
    Help,
}

pub fn parse_args(args: &[&str]) -> Result<Mode, String> {
    match args {
        [] => Ok(Mode::Once),
        ["-n"] => Ok(Mode::Number),
        ["-w"] => Ok(Mode::Watch(2.0)),
        ["-w", s] => match s.parse::<f64>() {
            Ok(v) if (0.1..=86400.0).contains(&v) => Ok(Mode::Watch(v)),
            _ => Err(format!("Not a number of seconds: {s}")),
        },
        ["-h" | "--help"] => Ok(Mode::Help),
        _ => Err(format!("Unknown arguments: {}\n\n{HELP}", args.join(" "))),
    }
}

/// A fresh reading and its CPU temperature, or why there is none.
fn check(json: &str, now: i64) -> Result<(Reading, i32), String> {
    let r: Reading = serde_json::from_str(json).map_err(|e| format!("now.json cannot be read: {e}"))?;
    match freshness(r.time, now) {
        Freshness::Old(s) => Err(format!("The last reading is {s} s old")),
        Freshness::Future(s) => {
            Err(format!("The last reading is {s} s in the future: the clocks of WSL and Windows differ"))
        }
        Freshness::Fresh => match r.cpu {
            Some(c) => Ok((r, c)),
            None => Err("MSI Center reports no CPU temperature".into()),
        },
    }
}

fn load(dir: &Path) -> Result<(Reading, i32), String> {
    let result = std::fs::read_to_string(dir.join("now.json"))
        .map_err(|e| format!("No reading in {}: {e}", dir.display()))
        .and_then(|s| check(&s, unix_now()));
    result.map_err(|mut why| {
        if let Ok(e) = std::fs::read_to_string(dir.join("error.txt")) {
            let _ = write!(why, "\nThe reader on Windows says: {}", e.trim());
        }
        why
    })
}

fn render(r: &Reading, cpu: i32) -> String {
    let word = if cpu >= 99 {
        "at its limit"
    } else if cpu >= HOT {
        "too warm if it stays"
    } else if cpu >= WARM {
        "warm"
    } else {
        "fine"
    };
    let mut s = format!("CPU  {cpu} °C  {word}\n");
    if let Some(max) = r.cores.iter().flatten().max() {
        let _ = writeln!(s, "Warmest core  {max} °C");
    }
    if let Some(w) = r.power {
        let _ = writeln!(s, "Power  {w:.0} W");
    }
    for n in ["System", "MOS", "PCH"] {
        if let Some(c) = r.temp(n) {
            let _ = writeln!(s, "{n}  {c} °C");
        }
    }
    for f in r.turning() {
        let _ = write!(s, "{}  {} RPM", f.name, f.rpm);
        let _ = f.duty.map(|d| write!(s, "  {d}%"));
        s.push('\n');
    }
    if r.fans.is_empty() {
        s += "No fans are reported\n";
    } else if r.turning().next().is_none() {
        s += if cpu >= 70 { "No fan turns: look inside the computer\n" } else { "No fan turns\n" };
    }
    if r.boost == Some(true) {
        s += "Case fans  boost\n";
    }
    if let Some(why) = &r.fan_error {
        let _ = writeln!(s, "Case fans  {why}");
    }
    let core = |i: usize| {
        let c = r.cores[i].map_or("–".into(), |c| c.to_string());
        let mut s = format!("{:<7}{c:>3} °C", r.core_name(i));
        if let Some(mhz) = r.speeds.get(i).copied().flatten() {
            let _ = write!(s, "  {:.2} GHz", f64::from(mhz) / 1000.0);
        }
        s
    };
    for (i, [left, right]) in r.core_rows().into_iter().enumerate() {
        let (left, right) = (left.map_or(String::new(), core), right.map_or(String::new(), core));
        let _ = writeln!(s, "{}{}", if i == 0 { "\n" } else { "" }, format!("{left:<27}{right}").trim_end());
    }
    s
}

/// False when nobody reads any more, as after `| head`. `print!` would panic.
fn out(text: &str) -> bool {
    let mut to = std::io::stdout();
    to.write_all(text.as_bytes()).and_then(|()| to.flush()).is_ok()
}

pub fn run() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = match parse_args(&args.iter().map(String::as_str).collect::<Vec<_>>()) {
        Ok(Mode::Help) => {
            out(&format!("{HELP}\n"));
            return 0;
        }
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    let dir = std::env::var("MSITEMP_DIR").unwrap_or_else(|_| DIR.into());
    let dir = Path::new(&dir);
    let mut shown = false;
    loop {
        let result = load(dir);
        if let Mode::Watch(s) = mode
            && (shown || result.is_ok())
        {
            // Once it has worked, a gap is shown and waited out.
            shown = true;
            let text = result.map_or_else(|e| e + "\n", |(r, c)| render(&r, c));
            if !out(&format!("\x1b[H\x1b[2J{text}")) {
                return 0;
            }
            std::thread::sleep(Duration::from_secs_f64(s));
            continue;
        }
        return match result {
            Ok((r, c)) => {
                out(&if mode == Mode::Number { format!("{c}\n") } else { render(&r, c) });
                (c >= HOT) as i32
            }
            Err(why) => {
                eprintln!("{why}");
                2
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = r#"{"time":1000,"cpu":86,"cores":[74,89,null],"power":160.55,
      "temps":[{"name":"System","c":40},{"name":"MOS","c":48}],
      "fans":[{"name":"CPU Fan 1","rpm":1458,"duty":100},{"name":"PUMP Fan 1","rpm":0,"duty":100}]}"#;

    #[test]
    fn arguments() {
        assert_eq!(parse_args(&[]), Ok(Mode::Once));
        assert_eq!(parse_args(&["-w"]), Ok(Mode::Watch(2.0)));
        assert_eq!(parse_args(&["-w", "5"]), Ok(Mode::Watch(5.0)));
        for bad in [&["-w", "0"][..], &["-w", "NaN"], &["-w", "-1"], &["-x"], &["-n", "3"]] {
            assert!(parse_args(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn shows_a_fresh_reading() {
        let (r, c) = check(NOW, 1005).unwrap();
        assert_eq!(
            render(&r, c),
            "CPU  86 °C  warm\nWarmest core  89 °C\nPower  161 W\nSystem  40 °C\nMOS  48 °C\nCPU Fan 1  1458 RPM  100%\n\
             \nCore 1  74 °C              Core 3   – °C\nCore 2  89 °C\n"
        );
        let mut r = r;
        (r.boost, r.fan_error) = (Some(true), Some("why".into()));
        assert!(render(&r, c).contains("100%\nCase fans  boost\nCase fans  why\n\n"));
        (r.big, r.speeds) = (1, vec![Some(5251), None, Some(3996)]);
        assert!(render(&r, c).ends_with(
            "\n\nP1      74 °C  5.25 GHz    E1      89 °C\n                           E2       – °C  4.00 GHz\n"
        ));
    }

    #[test]
    fn no_fan_data_is_not_a_fan_that_stands_still() {
        let (mut r, c) = check(NOW, 1005).unwrap();
        r.fans.remove(0);
        r.cores.clear();
        assert!(render(&r, c).ends_with("No fan turns: look inside the computer\n"));
        r.fans.clear();
        assert!(render(&r, c).ends_with("No fans are reported\n"));
    }

    #[test]
    fn never_shows_what_is_old_wrong_or_missing() {
        assert!(check(NOW, 1011).unwrap_err().contains("11 s old"));
        assert!(check(NOW, 900).unwrap_err().contains("clocks"));
        assert!(check(&NOW.replace("86", "null"), 1000).unwrap_err().contains("no CPU"));
        assert!(check(&NOW[..60], 1000).is_err());
    }
}
