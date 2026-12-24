//! "Send report": one zip a person can send to the team when something goes wrong, with what is needed to see why and nothing that
//! is theirs.
//!
//! In the zip, all plain text:
//!
//! * `about.txt`: the app's version, this Mac, the free disk room, whether each program inside the app starts, which thinking model
//!   and speech source are ready (never a key, an account name or an e-mail address) and what the music folder holds (counts);
//! * `settings.json`: the settings, with folders written as `~/…`;
//! * `jobs.txt`: the last jobs, each with its kind, how it ended and the problem's code and words, but no video name or link;
//! * `stats.txt`: the same numbers "Copy my stats" gives;
//! * `logs/`: the last few days of the log, cut to a size;
//! * `note.txt`: what the person wrote in the note box.
//!
//! Every piece of text goes through [`logging::tidy`] (keys, tokens, web-address queries and the home folder taken out) on its way
//! in. No transcript or caption text is ever gathered: the pieces above never hold any.
//!
//! [`send`] is the whole of what the button does: [`build`] the zip, then [`deliver`] it. There is no server yet, so `deliver` saves
//! the file on the Desktop and shows it in Finder. When there is one, `deliver` is the one function that changes.

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Serialize;

use crate::library::{now, Library};
use crate::logging::{self, tidy};
use crate::{health, machine, music, paths, settings, setup, speech, stats};

/// How many days of logs go in.
const LOG_DAYS: usize = 3;
/// The most log text in the zip, in bytes.
const LOGS_AT_MOST: usize = 3 << 20;
/// How many jobs are listed.
const JOBS: usize = 30;
/// The longest note taken, in characters.
const NOTE_AT_MOST: usize = 4000;

/// What `send` did: where the report is, and what to tell the person.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sent {
    pub path: PathBuf,
    /// "saved": the file is on this Mac and the person sends it; a later version that uploads says "uploaded".
    pub how: &'static str,
}

/// Builds the report and hands it over.
pub fn send(app_version: &str, note: &str) -> Result<Sent> {
    let folder = paths::private_dir(&paths::home().join("tmp/report"))?;
    let zip = folder.join(file_name());
    build(app_version, note, &zip)?;
    let sent = deliver(&zip);
    // `deliver` copied it where it goes; the scratch copy is not needed.
    let _ = std::fs::remove_file(&zip);
    sent
}

/// The one place that decides where a finished report goes. Today: the Desktop, shown in Finder. Later: an upload.
fn deliver(zip: &Path) -> Result<Sent> {
    let desktop = paths::user_home().join("Desktop");
    let folder = if desktop.is_dir() {
        desktop
    } else {
        paths::user_home()
    };
    let to = free_name(&folder.join(zip.file_name().unwrap_or_default()));
    std::fs::copy(zip, &to)
        .with_context(|| format!("could not save the report in {}", folder.display()))?;
    // Shown, never opened: `open -R` only selects the file in Finder (there is no Finder to show it in elsewhere).
    #[cfg(target_os = "macos")]
    let _ = crate::process::run(
        std::process::Command::new("/usr/bin/open")
            .arg("-R")
            .arg(&to),
        None,
        std::time::Duration::from_secs(10),
    );
    tracing::info!("report saved on the Desktop");
    Ok(Sent {
        path: to,
        how: "saved",
    })
}

/// `Clipkit report 2026-11-26.zip`.
fn file_name() -> String {
    format!("{} report {}.zip", crate::brand::name(), date(now()))
}

/// `path`, or `path` with ` 2`, ` 3`… before its extension when a file of that name is already there.
fn free_name(path: &Path) -> PathBuf {
    let (stem, ext) = (
        path.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        path.extension()
            .map(|ext| ext.to_string_lossy().into_owned())
            .unwrap_or_default(),
    );
    (1..)
        .map(|n| match n {
            1 => path.to_path_buf(),
            n => path.with_file_name(format!("{stem} {n}.{ext}")),
        })
        .find(|candidate| !candidate.exists())
        .unwrap_or_else(|| path.to_path_buf())
}

/// Writes the report's zip to `dest`.
pub fn build(app_version: &str, note: &str, dest: &Path) -> Result<()> {
    let mut files = vec![
        ("README.txt".to_string(), readme(app_version)),
        ("about.txt".to_string(), about(app_version)),
        (
            "settings.json".to_string(),
            tidy(&serde_json::to_string_pretty(&settings::load())?),
        ),
        ("jobs.txt".to_string(), jobs()),
        ("stats.txt".to_string(), tidy(&stats::report(app_version))),
        (
            "note.txt".to_string(),
            tidy(&note.chars().take(NOTE_AT_MOST).collect::<String>()),
        ),
    ];
    files.extend(
        logging::recent_days(LOG_DAYS, LOGS_AT_MOST)
            .into_iter()
            .map(|(name, text)| (format!("logs/{name}"), text)),
    );
    write_zip(dest, &files)
}

fn write_zip(dest: &Path, files: &[(String, String)]) -> Result<()> {
    let out = std::fs::File::create(dest)
        .with_context(|| format!("could not write {}", dest.display()))?;
    let mut zip = zip::ZipWriter::new(out);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, text) in files {
        zip.start_file(name, options)?;
        zip.write_all(text.as_bytes())?;
    }
    zip.finish()?;
    Ok(())
}

fn readme(app_version: &str) -> String {
    format!(
        "{} {app_version}: a report made on {}.\n\nIt holds the app's version, what this Mac is, the settings, the last jobs and how they ended, \
         the last few days of the log, and the note you wrote. Keys and tokens, the text of videos (words and captions), video names and \
         links, and your home folder's name are left out.\n",
        crate::brand::name(),
        date(now())
    )
}

fn about(app_version: &str) -> String {
    let mac = machine::describe().line;
    let health = health::check();
    let thinking = setup::check_thinking(false);
    let speech = speech::sources::list();
    let mut text = format!(
        "{} {app_version}\nMac: {mac}\nSystem: {}\nChip: {}\n",
        crate::brand::name(),
        stats::machine(),
        std::env::consts::ARCH
    );
    text += &match health.disk.free_gb {
        Some(free) => format!(
            "Free disk room: {free:.1} GB{}\n",
            if health.disk.low { " (low)" } else { "" }
        ),
        None => "Free disk room: unknown\n".into(),
    };
    text += "\nPrograms inside the app:\n";
    for tool in &health.tools {
        text += &format!(
            "  {:12} {} {}\n",
            tool.name,
            if tool.ok { "starts" } else { "DOES NOT START" },
            tool.version
        );
    }
    text += "\nThinking models:\n";
    for option in &thinking.options {
        text += &format!(
            "  {:12} {:?}{}\n",
            option.label,
            option.state,
            option
                .plan
                .as_deref()
                .map(|plan| format!(" ({plan} plan)"))
                .unwrap_or_default()
        );
    }
    text += &format!(
        "  in use: {}\n",
        thinking.using.as_deref().unwrap_or("none")
    );
    text += "\nSpeech sources:\n";
    for source in &speech {
        text += &format!(
            "  {:12} {}\n",
            source.label,
            if source.ready { "ready" } else { "not set up" }
        );
    }
    if let Ok(status) = music::folder_status(&paths::home()) {
        text += &format!(
            "\nMusic folder: {}; {} songs found\n",
            match (&status.folder, status.found) {
                (None, _) => "none chosen",
                (Some(_), true) => "there",
                (Some(_), false) => "NOT THERE",
            },
            status.songs
        );
    }
    tidy(&text)
}

fn jobs() -> String {
    let rows = Library::open()
        .and_then(|library| library.recent_jobs(JOBS))
        .unwrap_or_default();
    if rows.is_empty() {
        return "No jobs yet.\n".into();
    }
    let mut text = String::from("Newest first. Times are UTC.\n");
    for job in rows {
        let took = job
            .finished_at
            .map(|end| format!(", {} s", end - job.started_at))
            .unwrap_or_default();
        text += &format!(
            "#{} {} {} at {}{took}",
            job.id,
            job.kind,
            job.state.name(),
            stamp(job.started_at)
        );
        if let Some(problem) = &job.problem {
            let message: String = problem.message.chars().take(200).collect();
            text += &format!(
                " · {:?}{}: {message}",
                problem.code,
                problem
                    .subject
                    .as_deref()
                    .map(|subject| format!(" ({subject})"))
                    .unwrap_or_default()
            );
        }
        text.push('\n');
    }
    tidy(&text)
}

/// `2026-11-26` for Unix seconds (UTC).
fn date(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    // Days since 1970-01-01 to a calendar date (Howard Hinnant's civil-from-days).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

fn stamp(secs: i64) -> String {
    let (h, m) = (secs.rem_euclid(86_400) / 3600, secs.rem_euclid(3600) / 60);
    format!("{} {h:02}:{m:02}", date(secs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::{scratch, with_home};
    use std::io::Read;

    fn read_zip(path: &Path) -> Vec<(String, String)> {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
        (0..zip.len())
            .map(|i| {
                let mut file = zip.by_index(i).unwrap();
                let mut text = String::new();
                file.read_to_string(&mut text).unwrap();
                (file.name().unwrap().to_string(), text)
            })
            .collect()
    }

    #[test]
    fn dates_are_written_year_month_day() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_700_000_000), "2023-11-14");
        assert_eq!(date(1_782_432_000), "2026-06-26");
        assert_eq!(stamp(1_700_000_000), "2023-11-14 22:13");
    }

    #[test]
    fn a_second_report_the_same_day_does_not_replace_the_first() {
        let folder = scratch("report-names");
        let first = folder.join("Clipkit report 2026-11-26.zip");
        assert_eq!(free_name(&first), first);
        std::fs::write(&first, "x").unwrap();
        assert_eq!(
            free_name(&first),
            folder.join("Clipkit report 2026-11-26 2.zip")
        );
    }

    #[test]
    fn the_report_holds_no_key_no_token_no_video_words_and_no_home_folder() {
        let out = scratch("report-out");
        let secret = "0123456789abcdef0123456789abcdef01234567";
        let user = paths::user_home().display().to_string();
        let zip = out.join("out.zip");
        with_home("report-home", || {
            let home = paths::home();
            // Whatever this Mac has installed is not what is tested here.
            std::env::set_var("CLIPKIT_SIMULATE_CLAUDE", "not_installed");
            std::env::set_var("CLIPKIT_SIMULATE_CODEX", "not_installed");
            // A log with a key and a path in it, and a job that failed on a video with a name.
            let logs = home.join("logs");
            std::fs::create_dir_all(&logs).unwrap();
            std::fs::write(
                logs.join(format!("{}.2026-11-25.log", crate::brand::folder())),
                format!("INFO started in {user}/Movies key={secret} Authorization: Bearer abcdefghijklmnop\n"),
            )
            .unwrap();
            let library = Library::open().unwrap();
            let id = library
                .add_job(
                    "find",
                    Some("v1"),
                    r#"{"input":"https://example.com/watch?v=SECRETVIDEO"}"#,
                )
                .unwrap();
            library
                .set_job(
                    id,
                    crate::library::JobState::Failed,
                    Some("v1"),
                    Some(
                        &crate::problem::Problem::new(
                            crate::problem::Code::Busy,
                            "Claude Code is busy.",
                        )
                        .about("claude"),
                    ),
                )
                .unwrap();
            build("1.2.3", &format!("it broke, my key is {secret}"), &zip).unwrap();
            std::env::remove_var("CLIPKIT_SIMULATE_CLAUDE");
            std::env::remove_var("CLIPKIT_SIMULATE_CODEX");
        });
        let files = read_zip(&zip);
        let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        for wanted in [
            "README.txt",
            "about.txt",
            "settings.json",
            "jobs.txt",
            "stats.txt",
            "note.txt",
        ] {
            assert!(names.contains(&wanted), "{names:?}");
        }
        assert!(
            names.iter().any(|name| name.starts_with("logs/")),
            "{names:?}"
        );
        let all: String = files.iter().map(|(_, text)| text.as_str()).collect();
        for private in [
            secret,
            "abcdefghijklmnop",
            "SECRETVIDEO",
            "example.com/watch",
        ] {
            assert!(!all.contains(private), "{private} is in the report");
        }
        if !user.is_empty() {
            assert!(!all.contains(&user), "the home folder is in the report");
        }
        let jobs = &files.iter().find(|(name, _)| name == "jobs.txt").unwrap().1;
        assert!(
            jobs.contains("find failed") && jobs.contains("Busy (claude)"),
            "{jobs}"
        );
    }
}
