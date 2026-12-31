//! How fast each core runs, from Windows' own counters. Needs no driver.
use super::wide;
use std::ptr::{null, null_mut};
use windows_sys::Win32::System::{Performance::*, SystemInformation::*};

pub struct Speeds {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    /// The threads of each core, as a mask. The faster kind of core comes first.
    cores: Vec<usize>,
}

/// Empty when Windows does not say, or when there is more than one group of processors.
fn cores() -> Vec<usize> {
    let mut size = 0;
    // SAFETY: the first call only asks for the size. The second fills at most `size` bytes of a buffer that is
    // aligned for the records, and each record says where the next one starts.
    unsafe {
        GetLogicalProcessorInformationEx(RelationProcessorCore, null_mut(), &mut size);
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        if GetLogicalProcessorInformationEx(RelationProcessorCore, buffer.as_mut_ptr().cast(), &mut size) == 0
        {
            return Vec::new();
        }
        let mut found = Vec::new();
        let mut at = 0;
        while at < size as usize {
            let record =
                buffer.as_ptr().cast::<u8>().add(at).cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
            let core = &(*record).Anonymous.Processor;
            let group = core.GroupMask[0];
            if group.Group != 0 || core.GroupCount != 1 {
                return Vec::new();
            }
            found.push((std::cmp::Reverse(core.EfficiencyClass), group.Mask.trailing_zeros(), group.Mask));
            at += ((*record).Size as usize).max(1);
        }
        found.sort();
        found.into_iter().map(|(_, _, mask)| mask).collect()
    }
}

/// The fastest thread of each core. `threads` holds the thread's number and its MHz.
fn per_core(cores: &[usize], threads: &[(u32, f64)]) -> Vec<Option<i32>> {
    let of = |mask: usize| {
        let mine = threads.iter().filter(|(n, mhz)| *n < usize::BITS && mask >> n & 1 == 1 && *mhz > 0.0);
        mine.map(|(_, mhz)| mhz.round() as i32).max()
    };
    cores.iter().map(|m| of(*m)).collect()
}

impl Speeds {
    pub fn new() -> Option<Self> {
        let cores = cores();
        if cores.is_empty() {
            return None;
        }
        let (mut query, mut counter) = (null_mut(), null_mut());
        // SAFETY: the pointers outlive the calls. The query lives as long as the process.
        unsafe {
            if PdhOpenQueryW(null(), 0, &mut query) != 0 {
                return None;
            }
            // The English name works whatever language Windows is in.
            let path = wide(r"\Processor Information(*)\Actual Frequency");
            if PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) != 0 {
                PdhCloseQuery(query);
                return None;
            }
            PdhCollectQueryData(query);
        }
        Some(Self { query, counter, cores })
    }

    /// MHz for each of `count` cores, or an empty list if Windows counts another number of them.
    pub fn read(&self, count: usize) -> Vec<Option<i32>> {
        if self.cores.len() != count {
            return Vec::new();
        }
        // One failure must not take the columns out of the history.
        let none = vec![None; count];
        let mut threads = Vec::new();
        // SAFETY: as in `cores`; the names lie in the same buffer as the items.
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return none;
            }
            let (mut size, mut n) = (0, 0);
            PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut n, null_mut());
            let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
            let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if size == 0
                || PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut n, items) != 0
            {
                return none;
            }
            for item in std::slice::from_raw_parts(items, n as usize) {
                let length = (0..32).take_while(|i| *item.szName.add(*i) != 0).count();
                let name = String::from_utf16_lossy(std::slice::from_raw_parts(item.szName, length));
                // "0,17". The others are totals.
                let number = name.strip_prefix("0,").and_then(|s| s.parse().ok());
                if let (Some(number), PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA) =
                    (number, item.FmtValue.CStatus)
                {
                    threads.push((number, item.FmtValue.Anonymous.doubleValue));
                }
            }
        }
        per_core(&self.cores, &threads)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_core_is_as_fast_as_its_fastest_thread() {
        let threads = [(0, 800.0), (1, 5250.6), (2, 0.0), (4, 3999.0), (99, 1.0)];
        assert_eq!(per_core(&[0b11, 0b1100, 0b10000], &threads), [Some(5251), None, Some(3999)]);
    }

    #[test]
    fn this_computer_has_speeds() {
        let s = Speeds::new().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let speeds = s.read(s.cores.len());
        println!("{speeds:?}");
        assert!(speeds.iter().all(|s| s.is_some_and(|s| (100..10_000).contains(&s))), "{speeds:?}");
        assert!(s.read(s.cores.len() + 1).is_empty());
    }
}
