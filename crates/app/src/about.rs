//! The About part of Settings: the version, what is inside the app and under which licence, and the testers' stats.
//! Each command is a few lines: the work is in the engine (`notices`, `stats`).

use clipkit_engine::notices::{self, Licences};
use clipkit_engine::stats;
use serde::Serialize;

use crate::{blocking, problem, Core, Reply};

#[derive(Serialize)]
pub struct About {
    pub name: &'static str,
    pub version: String,
}

impl Core {
    pub async fn about(&self) -> Reply<About> {
        Ok(About { name: clipkit_engine::brand::name(), version: self.version.clone() })
    }

    /// What is inside the app and under which licence.
    pub async fn licences(&self) -> Reply<Licences> {
        Ok(notices::read())
    }

    /// The plain text of "Copy my stats". Asks the computer what it is (a few small programs), so not on the caller's thread.
    pub async fn stats_text(&self) -> Reply<String> {
        let version = self.version.clone();
        blocking(move || Ok(stats::report(&version))).await
    }

    /// The thinking model's use (tokens, and what they would cost at API prices) over the last day, the last week and all time, from
    /// what each video saved. Reads every video's folder, so not on the caller's thread.
    pub async fn usage_report(&self) -> Reply<clipkit_engine::costs::UsageReport> {
        blocking(|| Ok(clipkit_engine::costs::report())).await
    }

    pub async fn clear_stats(&self) -> Reply<()> {
        stats::clear().map_err(problem)
    }
}
