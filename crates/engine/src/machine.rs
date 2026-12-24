//! The computer the app runs on (a Mac, or a Linux or Windows machine), and how many videos it makes at once ("Videos made at the same time" in Settings).
//!
//! Downloading, writing down what is said and picking clips wait on the network and on cloud services, so they overlap freely
//! (see `runner`). Rendering is the heavy work, so how many videos are rendered together is a choice: 1, 2, or Auto, which is
//! 2 only on a Mac with a fan and 32 GB or more of memory, and 1 on a fanless Mac (a MacBook Air) or under 16 GB. Auto also
//! stays at 1 for the run after one that made the Mac run hot or short of memory (see `perf` and `stats`).

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::settings;

/// The most videos that are ever rendered together.
pub const MOST_AT_ONCE: usize = 2;

/// The setting: how many videos are made (rendered) at the same time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum VideosAtOnce {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "1")]
    One,
    #[serde(rename = "2")]
    Two,
}

/// What a run did to the Mac, when it was too much.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strain {
    /// The Mac reported a serious or critical thermal state.
    Hot,
    /// The Mac reported memory pressure.
    Memory,
}

/// The Mac, as far as it matters here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mac {
    /// "MacBook Air", "Mac mini"; empty when it could not be told.
    pub name: String,
    /// The model identifier, such as "Mac14,2".
    pub model: String,
    pub chip: String,
    pub memory_gb: u64,
    /// Physical cores, and the performance ones of them when the chip has two kinds.
    pub cores: usize,
    pub performance_cores: Option<usize>,
    pub os: String,
}

impl Mac {
    /// A MacBook Air (and the old 12-inch MacBook) has no fan: it slows down when it is kept busy.
    pub fn fanless(&self) -> bool {
        self.name.contains("MacBook Air")
            || self.name == "MacBook"
            || self.model.starts_with("MacBookAir")
    }

    /// "MacBook Air · 24 GB · 8 cores".
    pub fn line(&self) -> String {
        let name = if self.name.is_empty() {
            "This Mac"
        } else {
            &self.name
        };
        format!("{name} · {} GB · {} cores", self.memory_gb, self.cores)
    }

    /// How many videos Auto makes at once on this Mac.
    pub fn auto(&self) -> usize {
        if self.name.is_empty() || self.fanless() || self.memory_gb < 16 {
            1
        } else if self.memory_gb >= 32 {
            2
        } else {
            1
        }
    }
}

#[cfg(target_os = "macos")]
fn sysctl(key: &str) -> Option<String> {
    use crate::process;
    use std::time::Duration;
    let mut command = std::process::Command::new("/usr/sbin/sysctl");
    command.args(["-n", key]);
    let out = process::run(&mut command, None, Duration::from_secs(5)).ok()?;
    out.success.then(|| out.stdout.trim().to_string())
}

/// The name of the model ("MacBook Air") as System Information gives it: the identifier alone does not say it for newer Macs.
#[cfg(target_os = "macos")]
fn model_name() -> Option<String> {
    use crate::process;
    use std::time::Duration;
    let mut command = std::process::Command::new("/usr/sbin/system_profiler");
    command.args(["SPHardwareDataType", "-json"]);
    let out = process::run(&mut command, None, Duration::from_secs(10)).ok()?;
    let json: serde_json::Value = serde_json::from_str(&out.stdout).ok()?;
    json["SPHardwareDataType"][0]["machine_name"]
        .as_str()
        .map(str::to_string)
}

#[cfg(target_os = "macos")]
fn detect() -> Mac {
    let model = sysctl("hw.model").unwrap_or_default();
    let name = model_name().unwrap_or_else(|| {
        if model.starts_with("MacBookAir") {
            "MacBook Air".into()
        } else {
            String::new()
        }
    });
    let number = |key: &str| sysctl(key).and_then(|text| text.parse::<u64>().ok());
    Mac {
        name,
        model,
        chip: sysctl("machdep.cpu.brand_string").unwrap_or_default(),
        memory_gb: number("hw.memsize").map_or(0, |bytes| bytes.div_ceil(1 << 30)),
        cores: number("hw.physicalcpu").unwrap_or(0) as usize,
        performance_cores: number("hw.perflevel0.physicalcpu").map(|n| n as usize),
        os: sysctl("kern.osproductversion").unwrap_or_default(),
    }
}

/// What a computer that is not a Mac tells about itself: its processor and memory (from `/proc` on Linux), and as many cores as the program may use.
/// It is called "Linux computer" or "Windows computer" so that Auto can make use of a big one (it never counts one with no name as big).
#[cfg(not(target_os = "macos"))]
fn detect() -> Mac {
    let proc = |file: &str| std::fs::read_to_string(file).unwrap_or_default();
    let memory_kb = proc("/proc/meminfo")
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))
        .and_then(|rest| rest.split_whitespace().next()?.parse::<u64>().ok())
        .unwrap_or(0);
    let chip = proc("/proc/cpuinfo")
        .lines()
        .find_map(|line| {
            line.strip_prefix("model name")
                .and_then(|rest| rest.split_once(':'))
                .map(|(_, name)| name.trim().to_string())
        })
        .unwrap_or_default();
    Mac {
        name: if cfg!(windows) {
            "Windows computer"
        } else {
            "Linux computer"
        }
        .into(),
        model: std::env::consts::OS.into(),
        chip,
        memory_gb: (memory_kb * 1024).div_ceil(1 << 30),
        cores: std::thread::available_parallelism().map_or(0, usize::from),
        performance_cores: None,
        os: std::env::consts::OS.into(),
    }
}

/// This computer. Asked once.
pub fn this() -> &'static Mac {
    static MAC: OnceLock<Mac> = OnceLock::new();
    MAC.get_or_init(detect)
}

// What the last run that was measured did to the Mac: 0 not known yet, 1 nothing, 2 hot, 3 short of memory.
static STRAIN: AtomicU8 = AtomicU8::new(0);

/// Records what the run that just ended did to the Mac.
pub fn set_strain(strain: Option<Strain>) {
    STRAIN.store(
        match strain {
            None => 1,
            Some(Strain::Hot) => 2,
            Some(Strain::Memory) => 3,
        },
        Ordering::Relaxed,
    );
}

/// What the last measured run did to the Mac (read from the stats log the first time it is asked).
pub fn strain() -> Option<Strain> {
    if STRAIN.load(Ordering::Relaxed) == 0 {
        set_strain(crate::stats::last_strain());
    }
    match STRAIN.load(Ordering::Relaxed) {
        2 => Some(Strain::Hot),
        3 => Some(Strain::Memory),
        _ => None,
    }
}

/// How many videos Auto makes at once now: one more careful after a run that was too much for the Mac.
fn auto(mac: &Mac, strain: Option<Strain>) -> usize {
    if strain.is_some() {
        1
    } else {
        mac.auto()
    }
}

/// How many videos are made at once: what Settings says, and for Auto what this Mac suits.
pub fn videos_at_once() -> usize {
    match settings::load().videos_at_once {
        VideosAtOnce::One => 1,
        VideosAtOnce::Two => 2,
        VideosAtOnce::Auto => auto(this(), strain()),
    }
}

/// What Settings shows about this Mac.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ThisMac {
    /// "MacBook Air · 24 GB · 8 cores".
    pub line: String,
    /// What Auto means now: 1 or 2.
    pub auto: usize,
    /// Why, in a sentence.
    pub auto_why: String,
    /// The warning for choosing 2 when Auto gives 1; none when Auto gives 2.
    pub warn_two: Option<String>,
}

pub fn describe() -> ThisMac {
    describe_for(this(), strain())
}

fn describe_for(mac: &Mac, strain: Option<Strain>) -> ThisMac {
    let name = if mac.name.is_empty() {
        "This Mac".to_string()
    } else {
        format!("Your {}", mac.name)
    };
    let auto = auto(mac, strain);
    let (auto_why, warn_two) = match strain {
        Some(strain) => {
            let what = match strain {
                Strain::Hot => "made the Mac run hot",
                Strain::Memory => "used nearly all of the Mac's memory",
            };
            (
                format!("The last video {what}, so Auto stays at one for now."),
                Some(format!("The last video {what}: two at once makes each one slower. One at a time finishes sooner.")),
            )
        }
        None if mac.fanless() => (
            format!("{name} has no fan, so Auto makes one video at a time."),
            Some(format!("{name} has no fan: two at once makes each one slower and the Mac warm. One at a time finishes sooner.")),
        ),
        None if mac.memory_gb < 16 && !mac.name.is_empty() => (
            format!("{name} has {} GB of memory, so Auto makes one video at a time.", mac.memory_gb),
            Some(format!("{name} has {} GB of memory: two at once can run it short and slows both down. One at a time finishes sooner.", mac.memory_gb)),
        ),
        None if auto == 2 => (
            format!("{name} has a fan and {} GB of memory, so Auto makes two at a time.", mac.memory_gb),
            None,
        ),
        None => (
            "A Mac this size does best with one video at a time.".into(),
            Some("This Mac does best with one at a time: two at once makes each one slower. One at a time finishes sooner.".into()),
        ),
    };
    ThisMac {
        line: mac.line(),
        auto,
        auto_why,
        warn_two,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac(name: &str, gb: u64) -> Mac {
        Mac {
            name: name.into(),
            model: "Mac14,2".into(),
            chip: "Apple M2".into(),
            memory_gb: gb,
            cores: 8,
            performance_cores: Some(4),
            os: "15.0".into(),
        }
    }

    #[test]
    fn auto_is_one_on_a_macbook_air_or_under_16_gb_and_two_on_a_mac_with_a_fan_and_32_gb() {
        assert_eq!(mac("MacBook Air", 24).auto(), 1);
        assert_eq!(mac("MacBook Air", 64).auto(), 1);
        assert_eq!(mac("MacBook Pro", 8).auto(), 1);
        assert_eq!(mac("Mac mini", 16).auto(), 1);
        assert_eq!(mac("MacBook Pro", 24).auto(), 1);
        assert_eq!(mac("MacBook Pro", 32).auto(), 2);
        assert_eq!(mac("Mac Studio", 64).auto(), 2);
        // A Mac that could not be told is treated with care.
        assert_eq!(mac("", 64).auto(), 1);
    }

    #[test]
    fn a_run_that_was_too_much_keeps_auto_at_one_and_settings_says_why() {
        let big = mac("Mac Studio", 64);
        assert_eq!(describe_for(&big, None).auto, 2);
        assert!(describe_for(&big, None).warn_two.is_none());
        let after = describe_for(&big, Some(Strain::Hot));
        assert_eq!(after.auto, 1);
        assert!(after.auto_why.contains("run hot"), "{}", after.auto_why);
        assert!(after.warn_two.is_some());
        let memory = describe_for(&big, Some(Strain::Memory));
        assert!(memory.auto_why.contains("memory"), "{}", memory.auto_why);
    }

    #[test]
    fn the_mac_is_described_in_a_line_and_two_at_once_is_warned_about_on_a_fanless_mac() {
        let air = mac("MacBook Air", 24);
        let described = describe_for(&air, None);
        assert_eq!(described.line, "MacBook Air · 24 GB · 8 cores");
        assert_eq!(
            described.warn_two.as_deref(),
            Some("Your MacBook Air has no fan: two at once makes each one slower and the Mac warm. One at a time finishes sooner.")
        );
    }

    #[test]
    fn the_setting_is_written_as_auto_1_or_2() {
        assert_eq!(
            serde_json::to_string(&VideosAtOnce::Auto).unwrap(),
            "\"auto\""
        );
        assert_eq!(
            serde_json::from_str::<VideosAtOnce>("\"2\"").unwrap(),
            VideosAtOnce::Two
        );
        assert_eq!(
            serde_json::from_str::<VideosAtOnce>("\"1\"").unwrap(),
            VideosAtOnce::One
        );
    }
}
