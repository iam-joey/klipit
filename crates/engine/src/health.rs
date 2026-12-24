//! The first-launch checklist's part that only the engine can know: how much room the disk has, and whether each program inside the
//! app starts. The rest of the checklist (the speech key, the thinking model, the music folder, this Mac) is asked of the pieces
//! that already answer it (`speech::sources`, `setup`, `music`, `machine`).

use serde::Serialize;

use crate::{intake, paths, tools};

/// Less free room than this (in GB) is worth a warning: a 2-hour video takes several GB while it is worked on.
pub const LOW_GB: f64 = 10.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Disk {
    /// Free room on the disk Clipkit keeps its files on; `None` when it cannot be read.
    pub free_gb: Option<f64>,
    pub low: bool,
}

/// One program of the app, and whether it was found and started.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tool {
    pub name: String,
    pub ok: bool,
    /// The first line it printed for its version; empty when it did not start.
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Health {
    pub disk: Disk,
    pub tools: Vec<Tool>,
}

impl Health {
    /// Every program started.
    pub fn tools_ok(&self) -> bool {
        self.tools.iter().all(|tool| tool.ok)
    }
}

pub fn disk(free_gb: Option<f64>) -> Disk {
    Disk {
        free_gb,
        low: free_gb.is_some_and(|free| free < LOW_GB),
    }
}

/// Asks the disk and starts each program (the same check as `clipkit-desktop --self-check`).
pub fn check() -> Health {
    let (home, user) = (paths::home(), paths::user_home());
    let mut tools: Vec<Tool> = tools::check_programs()
        .into_iter()
        .map(|program| Tool {
            name: program.name.to_string(),
            ok: program.ran,
            version: program.first_line,
        })
        .collect();
    tools.push(Tool {
        name: "captions".into(),
        ok: tools::captions_dir().is_some(),
        version: String::new(),
    });
    Health {
        disk: disk(intake::free_gb(if home.exists() { &home } else { &user })),
        tools,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn under_ten_gigabytes_free_is_low_and_unknown_is_not() {
        assert!(disk(Some(9.9)).low);
        assert!(!disk(Some(10.0)).low);
        assert!(!disk(None).low);
    }

    #[test]
    fn a_program_that_did_not_start_fails_the_check() {
        let tool = |ok| Tool {
            name: "ffmpeg".into(),
            ok,
            version: String::new(),
        };
        let health = |tools| Health {
            disk: disk(Some(50.0)),
            tools,
        };
        assert!(health(vec![tool(true)]).tools_ok());
        assert!(!health(vec![tool(true), tool(false)]).tools_ok());
    }
}
