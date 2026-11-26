//! What can be set by hand, kept in `autopilot.json` in the autopilot's home folder. A missing file is the defaults.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

const FILE: &str = "autopilot.json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The timezone times are understood and shown in.
    pub timezone: String,
    /// The one Telegram user who may use the bot, when it is given here instead of being paired with a code.
    pub owner_user_id: Option<i64>,
    /// A post whose time passed while the Mac was off or asleep is still posted when it wakes if it is less late than this; later, the bot asks.
    pub late_hours: f64,
    /// The Meta app's id (its secret is in the Keychain), for keeping Instagram tokens fresh.
    pub meta_app_id: Option<String>,
    /// The version of Meta's Graph API.
    pub graph_version: String,
    /// The folder of songs the clips' music comes from (what the engine's own "My music folder" setting is).
    pub music_folder: Option<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            timezone: "Asia/Kolkata".into(),
            owner_user_id: None,
            late_hours: 2.0,
            meta_app_id: None,
            graph_version: "v23.0".into(),
            music_folder: None,
        }
    }
}

impl Config {
    pub fn path(home: &Path) -> PathBuf {
        home.join(FILE)
    }

    /// The saved configuration, or the defaults when there is none (or it cannot be read).
    pub fn load(home: &Path) -> Self {
        std::fs::read_to_string(Self::path(home))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, home: &Path) -> Result<()> {
        self.zone()?;
        if !(self.late_hours >= 0.0 && self.late_hours <= 72.0) {
            bail!("late_hours must be between 0 and 72.");
        }
        clipkit_engine::paths::write_atomic(&Self::path(home), &serde_json::to_string_pretty(self)?)
    }

    pub fn zone(&self) -> Result<chrono_tz::Tz> {
        self.timezone
            .parse::<chrono_tz::Tz>()
            .map_err(|_| anyhow::anyhow!("\"{}\" is not a timezone name: use one like Asia/Kolkata.", self.timezone))
    }

    pub fn late_seconds(&self) -> i64 {
        (self.late_hours * 3600.0) as i64
    }

    /// Sets one value by its name, as `clipkit-autopilot config set` does.
    pub fn set(&mut self, key: &str, value: &str) -> Result<()> {
        match key {
            "timezone" => self.timezone = value.to_string(),
            "owner_user_id" => self.owner_user_id = Some(value.parse().context("the owner id is a number")?),
            "late_hours" => self.late_hours = value.parse().context("late_hours is a number of hours")?,
            "meta_app_id" => self.meta_app_id = Some(value.to_string()),
            "graph_version" => self.graph_version = value.to_string(),
            "music_folder" => self.music_folder = Some(PathBuf::from(value)),
            _ => bail!("There is no setting called \"{key}\". They are: timezone, owner_user_id, late_hours, meta_app_id, graph_version, music_folder."),
        }
        self.zone()?;
        Ok(())
    }
}
