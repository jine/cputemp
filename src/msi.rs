//! The JSON that MSI Center's engine keeps in shared memory.
use crate::{
    fans::{CASE_FANS, Curve},
    reading::{Fan, Reading, Temp},
};
use serde::Deserialize;

#[cfg(windows)]
pub const MEMORY: &str = r"Global\SharedMemory_CC_Engine";

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Raw {
    #[serde(rename = "CurTempID")]
    temp_id: Vec<i64>,
    temperature_value: Vec<f64>,
    current_tick: u64,
    #[serde(default, rename = "CurT")]
    cores: Vec<f64>,
    #[serde(default)]
    real_big_core_no: usize,
    #[serde(default)]
    real_atom_core_no: usize,
    #[serde(default, rename = "CurFanID")]
    fan_id: Vec<i64>,
    #[serde(default)]
    cur_fan_speed: Vec<f64>,
    #[serde(default)]
    cur_fan_duty: Vec<f64>,
    #[serde(default)]
    fan_name: Vec<RawName>,
    #[serde(default, rename = "CurCPUPower")]
    power: Option<f64>,
    /// Looked into with care: if it is not as expected, only the fan control is lost.
    #[serde(default, rename = "SmartFAN_Info")]
    curves: serde_json::Value,
    #[serde(default, rename = "SmartFAN_Level_Count")]
    curve_points: serde_json::Value,
    /// The sensor that each fan follows.
    #[serde(default, rename = "DefFan_TempID")]
    follows: serde_json::Value,
}

impl Raw {
    fn fan_name(&self, i: usize) -> Option<String> {
        let n = self.fan_name.get(i)?;
        let name = String::from_utf8_lossy(n.bytes.get(..n.len)?).trim().to_string();
        (!name.is_empty()).then_some(name)
    }
    /// Only what is as on the board where it was tried: elsewhere the same number may be a pump, and a curve with more
    /// points would come back cut.
    fn curve(&self, id: i64) -> Option<Curve> {
        let i = self.fan_id.iter().position(|f| *f == id)?;
        if self.fan_name(i)? != format!("SYS Fan {}", id - 3) || self.curve_points.as_i64() != Some(4) {
            return None;
        }
        let list = |name| {
            let four = self.curves.get(i)?.get(name)?.as_array()?.get(..4)?;
            four.iter().map(|v| v.as_f64().map(|v| v.round() as i32)).collect::<Option<Vec<_>>>()
        };
        let points = list("Level_T")?.into_iter().zip(list("Level_D")?).collect();
        let sensor = self.follows.get(i).and_then(|v| v.as_i64());
        let place = self.temp_id.iter().position(|t| Some(*t) == sensor);
        let degrees = place.and_then(|p| celsius(*self.temperature_value.get(p)?));
        Some(Curve { id, points, duty: self.cur_fan_duty.get(i)?.round() as i32, degrees })
    }
}

#[derive(Deserialize)]
struct RawName {
    #[serde(default, rename = "byFan_Name")]
    bytes: Vec<u8>,
    #[serde(default, rename = "FanNameLenth")]
    len: usize,
}

/// A temperature that cannot be true is no temperature.
fn celsius(v: f64) -> Option<i32> {
    (v > 0.0 && v < 150.0).then(|| v.round() as i32)
}

fn temp_name(id: i64) -> String {
    match id {
        2 => "CPU 2".into(),
        3 => "System".into(),
        4 => "MOS".into(),
        5 => "PCH".into(),
        6..=10 => format!("PCIe {}", id - 5),
        11..=13 => format!("M.2 {}", id - 10),
        14..=16 => format!("T_SEN {}", id - 13),
        17 => "Chipset".into(),
        _ => format!("Sensor {id}"),
    }
}

pub fn parse(memory: &[u8]) -> Result<Reading, String> {
    let text: Vec<u8> = memory.iter().copied().filter(|b| *b != 0).collect();
    // Only the first value: something longer may have been there before.
    let raw: Raw = serde_json::Deserializer::from_slice(&text)
        .into_iter()
        .next()
        .ok_or("MSI Center's shared memory is empty")?
        .map_err(|e| format!("MSI Center's data is not as expected: {e}"))?;

    let temps = || raw.temp_id.iter().copied().zip(raw.temperature_value.iter().copied());
    let fans = raw
        .fan_id
        .iter()
        .zip(&raw.cur_fan_speed)
        .enumerate()
        .filter(|(_, (id, rpm))| **id > 0 && (0.0..100_000.0).contains(*rpm))
        .map(|(i, (id, rpm))| Fan {
            name: raw.fan_name(i).unwrap_or_else(|| format!("Fan {id}")),
            rpm: rpm.round() as i32,
            duty: raw.cur_fan_duty.get(i).map(|d| d.round() as i32),
        })
        .collect();

    // Without a count, which may be so for CPUs with one kind of core, those that have a temperature.
    let cores = match raw.real_big_core_no.saturating_add(raw.real_atom_core_no) {
        0 => raw.cores.iter().rposition(|v| *v > 0.0).map_or(0, |i| i + 1),
        n => n,
    };

    Ok(Reading {
        time: (raw.current_tick / 1000) as i64,
        cpu: temps().find(|(id, _)| *id == 1).and_then(|(_, v)| celsius(v)),
        cores: raw.cores.iter().take(cores).map(|v| celsius(*v)).collect(),
        big: raw.real_big_core_no,
        speeds: Vec::new(),
        power: raw.power.filter(|w| *w > 0.0 && *w < 2000.0).map(|w| w as f32),
        temps: temps()
            .filter(|(id, _)| *id > 1)
            .map(|(id, v)| Temp { name: temp_name(id), c: celsius(v) })
            .collect(),
        fans,
        boost: None,
        fan_error: None,
        curves: CASE_FANS.iter().filter_map(|id| raw.curve(*id)).collect(),
    })
}

/// The engine may write while its memory is copied, and half of one reading with half of another can look
/// whole. So a reading counts only when it comes out the same twice in a row.
pub fn settled(
    mut copy: impl FnMut() -> Result<Vec<u8>, String>,
    pause: impl Fn(),
) -> Result<Reading, String> {
    let mut before = None;
    let mut why = "MSI Center's data was different at every try".to_string();
    for _ in 0..8 {
        match parse(&copy()?) {
            Ok(r) if before.as_ref() == Some(&r) => return Ok(r),
            Ok(r) => before = Some(r),
            Err(e) => (before, why) = (None, e),
        }
        pause();
    }
    Err(why)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Same shape and numbers as measured on 2026-12-31, cut down.
    const SAMPLE: &str = r#"{ "MBSupport": 5, "RealBigCoreNo": 1, "RealAtomCoreNo": 1,
      "CurT": [74, 69, 0, 0], "CurFanID": [1, 2, 5, 0], "CurFanSpeed": [1458.000000, 0.000000, 930.000000, 0.000000],
      "CurFanDuty": [100, 100, 88, 0],
      "FanName": [{"byFan_Name": [67,80,85,32,70,97,110,32,49,0,0], "FanNameLenth": 9}, {"byFan_Name": [], "FanNameLenth": 4}],
      "CurTempID": [1, 2, 3, 4, 22, 0], "TemperatureValue": [86, 49, 40, 48, 44, 0],
      "CurCPUPower": 160.552795, "CurrentTick": 1798672963000 }"#;

    #[test]
    fn reads_a_sample() {
        let r = parse(SAMPLE.as_bytes()).unwrap();
        assert_eq!(r.time, 1798672963);
        assert_eq!(r.cpu, Some(86));
        assert_eq!(r.cores, [Some(74), Some(69)]);
        assert_eq!((r.core_name(0), r.core_name(1)), ("P1".into(), "E1".into()));
        assert_eq!(r.power, Some(160.552_8));
        assert_eq!((r.temp("System"), r.temp("MOS"), r.temp("PCH")), (Some(40), Some(48), None));
        assert_eq!(r.fans.len(), 3);
        assert_eq!(r.fans[0], Fan { name: "CPU Fan 1".into(), rpm: 1458, duty: Some(100) });
        assert_eq!(r.fans[1].name, "Fan 2");
        assert_eq!(r.turning().count(), 2);
        assert!(r.curves.is_empty());
    }

    #[test]
    fn reads_the_curves_of_the_case_fans() {
        let names = SAMPLE.replace(
            r#"{"byFan_Name": [], "FanNameLenth": 4}]"#,
            r#"{}, {"byFan_Name": [83,89,83,32,70,97,110,32,50,0], "FanNameLenth": 9}]"#,
        );
        let with = |info: &str| {
            let more = r#""SmartFAN_Level_Count": 4, "DefFan_TempID": [1, 1, 4], "SmartFAN_Info": "#;
            names.replace(r#""CurTempID""#, &format!(r#"{more}{info}, "CurTempID""#))
        };
        let one = r#"{"Level_T": [20, 40, 50, 60, 0], "Level_D": [33.0, 50, 83, 100, 0]}"#;
        let r = parse(with(&format!("[{one}, {one}, {one}]")).as_bytes()).unwrap();
        assert_eq!(
            r.curves,
            [Curve {
                id: 5,
                points: vec![(20, 33), (40, 50), (50, 83), (60, 100)],
                duty: 88,
                degrees: Some(48)
            }]
        );
        // Another board: another name, or more points.
        let all = with(&format!("[{one}, {one}, {one}]"));
        for (a, b) in [("83,89,83", "80,85,77"), (r#"Count": 4"#, r#"Count": 6"#)] {
            assert!(all.contains(a) && parse(all.replace(a, b).as_bytes()).unwrap().curves.is_empty());
        }
        for odd in ["7", "[]", r#"[1, 2, {"Level_T": "x"}]"#] {
            let r = parse(with(odd).as_bytes()).unwrap();
            assert_eq!((r.cpu, r.curves.len()), (Some(86), 0), "{odd}");
        }
    }

    #[test]
    fn one_kind_of_core() {
        let s = SAMPLE.replace("RealBigCoreNo", "x").replace("RealAtomCoreNo", "y");
        let r = parse(s.as_bytes()).unwrap();
        assert_eq!((r.cores.len(), r.big, r.core_name(1)), (2, 0, "Core 2".into()));
    }

    #[test]
    fn padding_and_leftovers_do_not_matter() {
        let mut b = SAMPLE.as_bytes().to_vec();
        b.extend([0; 50]);
        b.extend(br#", "old": 1 }"#);
        assert_eq!(parse(&b).unwrap().cpu, Some(86));
    }

    #[test]
    fn cut_or_empty_is_an_error() {
        assert!(parse(&SAMPLE.as_bytes()[..SAMPLE.len() - 40]).is_err());
        assert!(parse(&[0; 64]).is_err());
        assert!(parse(b"").is_err());
        assert!(parse(b"{}").is_err());
    }

    #[test]
    fn a_reading_counts_when_it_is_seen_twice() {
        let new = SAMPLE.replace("[86,", "[100,");
        let mixed = SAMPLE.replace("[86,", "[16,");
        let cut = &SAMPLE[..200];
        let run = |copies: &[&str]| {
            let mut c = copies.iter().cycle();
            settled(|| Ok(c.next().unwrap().as_bytes().to_vec()), || ()).map(|r| r.cpu)
        };
        assert_eq!(run(&[SAMPLE]), Ok(Some(86)));
        assert_eq!(run(&[&mixed, &new, &new]), Ok(Some(100)));
        assert_eq!(run(&[SAMPLE, cut, SAMPLE, &new, &new]), Ok(Some(100)));
        assert!(run(&[SAMPLE, &new]).unwrap_err().contains("every try"));
        assert!(run(&[cut]).unwrap_err().contains("not as expected"));
        assert_eq!(settled(|| Err("gone".into()), || ()), Err("gone".into()));
    }

    #[test]
    fn impossible_temperature_is_none_not_zero() {
        for bad in ["0", "-5", "255"] {
            let s = SAMPLE.replace("[86,", &format!("[{bad},"));
            assert_eq!(parse(s.as_bytes()).unwrap().cpu, None, "{bad}");
        }
        let s = SAMPLE.replace(r#""CurTempID": [1,"#, r#""CurTempID": [7,"#);
        assert_eq!(parse(s.as_bytes()).unwrap().cpu, None);
    }
}
