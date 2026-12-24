//! A light look at how hard the app works the Mac while it makes videos: the memory and processor the app and the programs it runs
//! (ffmpeg, the speech model, the downloader) use, how hot the Mac says it is, and whether it is short of memory.
//!
//! One thread looks every [`EVERY`] while a job is running and not at all otherwise; a look is one `ps` and one `sysctl`, a few
//! thousandths of a second, so it does not slow the work. Numbers only, kept on this Mac (see `stats`); nothing is sent anywhere.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::process;

/// How often the Mac is looked at while a job runs.
const EVERY: Duration = Duration::from_millis(1500);
/// The looks kept: about an hour and a half.
const KEEP: usize = 3600;

/// How hot the Mac says it is (the system's own four levels).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Thermal {
    Nominal,
    Fair,
    Serious,
    Critical,
}

impl Thermal {
    pub fn name(self) -> &'static str {
        match self {
            Thermal::Nominal => "nominal",
            Thermal::Fair => "fair",
            Thermal::Serious => "serious",
            Thermal::Critical => "critical",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        [
            Thermal::Nominal,
            Thermal::Fair,
            Thermal::Serious,
            Thermal::Critical,
        ]
        .into_iter()
        .find(|state| state.name() == name)
    }

    /// Serious or worse: the Mac is slowing itself down to cool off.
    pub fn is_hot(self) -> bool {
        self >= Thermal::Serious
    }
}

/// The Mac's thermal state now (`ProcessInfo.thermalState`), when it can be told.
#[cfg(target_os = "macos")]
pub fn thermal() -> Option<Thermal> {
    use objc2_foundation::NSProcessInfo;
    Some(match NSProcessInfo::processInfo().thermalState().0 {
        0 => Thermal::Nominal,
        1 => Thermal::Fair,
        2 => Thermal::Serious,
        _ => Thermal::Critical,
    })
}

#[cfg(not(target_os = "macos"))]
pub fn thermal() -> Option<Thermal> {
    None
}

/// The system's memory pressure: 1 normal, 2 warning, 4 critical (0 when it cannot be told: only a Mac says it).
#[cfg(not(target_os = "macos"))]
fn pressure() -> u8 {
    0
}

/// The system's memory pressure: 1 normal, 2 warning, 4 critical (0 when it cannot be told).
#[cfg(target_os = "macos")]
fn pressure() -> u8 {
    let mut command = std::process::Command::new("/usr/sbin/sysctl");
    command.args(["-n", "kern.memorystatus_vm_pressure_level"]);
    process::run(&mut command, None, Duration::from_secs(2))
        .ok()
        .and_then(|out| out.stdout.trim().parse().ok())
        .unwrap_or(0)
}

/// What the app and everything it started use, from `ps -axo pid=,ppid=,rss=,pcpu=`: resident memory in bytes and processor time
/// as a share of one core, added up over the process `root` and all that descend from it.
pub(crate) fn tree_totals(ps: &str, root: u32) -> (u64, f64) {
    let rows: Vec<(u32, u32, u64, f64)> = ps
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            Some((
                parts.next()?.parse().ok()?,
                parts.next()?.parse().ok()?,
                parts.next()?.parse().ok()?,
                parts.next()?.parse().ok()?,
            ))
        })
        .collect();
    let mut children: HashMap<u32, Vec<usize>> = HashMap::new();
    for (index, row) in rows.iter().enumerate() {
        children.entry(row.1).or_default().push(index);
    }
    let (mut rss, mut cpu) = (0, 0.0);
    let mut next: Vec<u32> = vec![root];
    let mut seen = std::collections::HashSet::new();
    while let Some(pid) = next.pop() {
        if !seen.insert(pid) {
            continue;
        }
        if let Some(row) = rows.iter().find(|row| row.0 == pid) {
            rss += row.2 * 1024;
            cpu += row.3;
        }
        next.extend(
            children
                .get(&pid)
                .into_iter()
                .flatten()
                .map(|index| rows[*index].0),
        );
    }
    (rss, cpu)
}

#[derive(Debug, Clone, Copy)]
struct Look {
    at: Instant,
    rss: u64,
    /// The processor, as a share of the whole Mac (all cores), 0 to 100.
    cpu: f64,
    thermal: Option<Thermal>,
    pressure: u8,
}

/// What the looks within one stretch of time add up to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub peak_rss: u64,
    /// The processor, averaged, as a share of the whole Mac.
    pub cpu: f64,
    /// The hottest the Mac said it was.
    pub thermal: Option<Thermal>,
    /// The worst memory pressure seen (1 normal, 2 warning, 4 critical).
    pub pressure: u8,
    pub looks: usize,
}

impl Window {
    /// Memory pressure at warning or worse.
    pub fn short_of_memory(&self) -> bool {
        self.pressure >= 2
    }
}

/// Looks at the Mac while jobs run. Cheap to clone.
#[derive(Clone)]
pub struct Sampler {
    looks: Arc<Mutex<VecDeque<Look>>>,
    active: Arc<AtomicUsize>,
}

impl Sampler {
    pub fn start() -> Self {
        let sampler = Self {
            looks: Arc::new(Mutex::new(VecDeque::new())),
            active: Arc::new(AtomicUsize::new(0)),
        };
        let thread = sampler.clone();
        let _ = std::thread::Builder::new()
            .name("perf-sampler".into())
            .spawn(move || thread.run());
        sampler
    }

    /// A job began (or ended): the looks are taken only while some job runs.
    pub fn working(&self, more: bool) {
        if more {
            self.active.fetch_add(1, Ordering::Relaxed);
        } else {
            let _ = self
                .active
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
        }
    }

    fn run(&self) {
        let cores = crate::machine::this().cores.max(1) as f64;
        loop {
            std::thread::sleep(EVERY);
            if self.active.load(Ordering::Relaxed) == 0 {
                continue;
            }
            let mut command = std::process::Command::new("/bin/ps");
            command.args(["-axo", "pid=,ppid=,rss=,pcpu="]);
            let Some(out) = process::run(&mut command, None, Duration::from_secs(3))
                .ok()
                .filter(|out| out.success)
            else {
                continue;
            };
            let (rss, cpu) = tree_totals(&out.stdout, std::process::id());
            let look = Look {
                at: Instant::now(),
                rss,
                cpu: (cpu / cores).min(100.0),
                thermal: thermal(),
                pressure: pressure(),
            };
            let mut looks = self
                .looks
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            looks.push_back(look);
            while looks.len() > KEEP {
                looks.pop_front();
            }
        }
    }

    /// Adds a look taken at `at`, for the tests.
    #[cfg(test)]
    pub(crate) fn add_look(&self, at: Instant, rss: u64, cpu: f64, thermal: Thermal, pressure: u8) {
        self.looks.lock().unwrap().push_back(Look {
            at,
            rss,
            cpu,
            thermal: Some(thermal),
            pressure,
        });
    }

    /// What the looks between `from` and `to` come to; none when there was no look in that time (a step of a second or two).
    pub fn window(&self, from: Instant, to: Instant) -> Option<Window> {
        let looks = self
            .looks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let inside: Vec<&Look> = looks
            .iter()
            .filter(|look| look.at >= from && look.at <= to)
            .collect();
        if inside.is_empty() {
            return None;
        }
        Some(Window {
            peak_rss: inside.iter().map(|look| look.rss).max().unwrap_or(0),
            cpu: inside.iter().map(|look| look.cpu).sum::<f64>() / inside.len() as f64,
            thermal: inside.iter().filter_map(|look| look.thermal).max(),
            pressure: inside.iter().map(|look| look.pressure).max().unwrap_or(0),
            looks: inside.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_and_everything_it_started_are_added_up_and_nothing_else() {
        let ps = "  1     0  1000  1.0\n 10     1  2048  5.5\n 11    10  4096 20.0\n 12    11  1024 10.0\n 13     1  9999 50.0\n";
        // From process 10: itself, its child 11 and the grandchild 12 (process 13 belongs to someone else).
        let (rss, cpu) = tree_totals(ps, 10);
        assert_eq!(rss, (2048 + 4096 + 1024) * 1024);
        assert!((cpu - 35.5).abs() < 1e-9);
        assert_eq!(tree_totals(ps, 99), (0, 0.0));
    }

    #[test]
    fn a_window_has_the_peak_memory_the_average_processor_and_the_hottest_state() {
        let sampler = Sampler {
            looks: Arc::new(Mutex::new(VecDeque::new())),
            active: Arc::new(AtomicUsize::new(0)),
        };
        let start = Instant::now();
        {
            let mut looks = sampler.looks.lock().unwrap();
            for (offset, rss, cpu, thermal, pressure) in [
                (1, 100, 20.0, Thermal::Nominal, 1),
                (2, 300, 40.0, Thermal::Serious, 1),
                (3, 200, 60.0, Thermal::Fair, 2),
                (20, 900, 99.0, Thermal::Critical, 4),
            ] {
                looks.push_back(Look {
                    at: start + Duration::from_secs(offset),
                    rss,
                    cpu,
                    thermal: Some(thermal),
                    pressure,
                });
            }
        }
        let window = sampler
            .window(start, start + Duration::from_secs(5))
            .unwrap();
        assert_eq!(window.peak_rss, 300);
        assert!((window.cpu - 40.0).abs() < 1e-9);
        assert_eq!(window.thermal, Some(Thermal::Serious));
        assert!(window.short_of_memory());
        assert_eq!(window.looks, 3);
        assert!(sampler
            .window(
                start + Duration::from_secs(5),
                start + Duration::from_secs(9)
            )
            .is_none());
        assert!(Thermal::Serious.is_hot() && !Thermal::Fair.is_hot());
    }

    #[test]
    fn this_mac_says_how_hot_it_is() {
        #[cfg(target_os = "macos")]
        assert!(thermal().is_some());
    }
}
