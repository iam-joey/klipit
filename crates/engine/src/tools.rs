//! Where the programs Clipkit runs itself are found: the one place that knows.
//!
//! The app is self-contained: Node (which draws captions), ffmpeg, ffprobe, whisper-cli and yt-dlp (a folder, with the
//! libraries it loads) all ship inside it, in `Contents/Resources/tools`, and the caption drawing program in `Contents/Resources/captions`. Each is
//! looked for in this order:
//!
//! 0. the program the person names in an environment variable, when one is set and is a file: `CLIPKIT_FFMPEG`, `CLIPKIT_FFPROBE`, `CLIPKIT_YTDLP`,
//!    `CLIPKIT_NODE`, `CLIPKIT_WHISPER_CLI` (for a Linux or Windows install, or a container, where nothing ships inside an app);
//! 1. the app's own `Resources` folder: next to the running program (`../Resources`), or the folder in
//!    `CLIPKIT_RESOURCES` when that is set. A development build (not a release one) also knows the folder
//!    `apps/desktop/src-tauri/resources` in this repository, which `npm run fetch-tools` fills;
//! 2. the `tools` folder in Clipkit's home folder (where the managed copy of yt-dlp lives);
//! 3. the programs installed on this Mac (the development command line, with `brew install ffmpeg whisper-cpp`),
//!    unless `CLIPKIT_BUNDLED_ONLY` is set, which turns this step off to prove nothing depends on the Mac.
//!
//! Programs that are not Clipkit's own (Claude Code, Codex) are not found here: see [`crate::process::find_binary`].

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::paths;
use crate::process;

/// The programs that ship inside the app.
pub const SHIPPED: [&str; 5] = ["node", "ffmpeg", "ffprobe", "whisper-cli", "yt-dlp"];
/// The folder inside `Resources` that holds the programs.
const TOOLS: &str = "tools";
/// The folder inside `Resources` that holds the caption drawing program, with its fonts and styles.
const CAPTIONS: &str = "captions";

/// True when the Mac's own programs must not be used: only what ships with the app, and what Clipkit keeps in its
/// own folders. Set `CLIPKIT_BUNDLED_ONLY=1` to test that the app really is self-contained.
fn bundled_only() -> bool {
    std::env::var_os("CLIPKIT_BUNDLED_ONLY").is_some_and(|value| !value.is_empty() && value != "0")
}

/// The folder `sub` of each of the app's `Resources` folders that exists, best first.
fn shipped_dirs(sub: &str) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("CLIPKIT_RESOURCES")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    if let Some(here) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        dirs.push(here.join("../Resources"));
    }
    #[cfg(debug_assertions)]
    dirs.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/src-tauri/resources"));
    dirs.into_iter()
        .map(|dir| dir.join(sub))
        .filter(|dir| dir.is_dir())
        .collect()
}

/// The environment variable that names the program `name`: `CLIPKIT_FFMPEG`, `CLIPKIT_YTDLP`, `CLIPKIT_WHISPER_CLI`.
pub fn variable_for(name: &str) -> String {
    let part = if name == "yt-dlp" {
        "YTDLP".to_string()
    } else {
        name.to_ascii_uppercase().replace('-', "_")
    };
    format!("CLIPKIT_{part}")
}

/// The program called `name` (`node`, `ffmpeg`, `ffprobe`, `whisper-cli` or `yt-dlp`), in the order above.
pub fn find(name: &str) -> Option<PathBuf> {
    if let Some(named) = std::env::var_os(variable_for(name))
        .map(PathBuf::from)
        .filter(|path| path.is_file())
    {
        return Some(named);
    }
    let mut dirs = shipped_dirs(TOOLS);
    dirs.push(paths::tools_dir());
    lookup(name, &dirs, !bundled_only())
}

fn lookup(name: &str, dirs: &[PathBuf], system_too: bool) -> Option<PathBuf> {
    in_dirs(name, dirs).or_else(|| system_too.then(|| process::find_binary(name)).flatten())
}

/// The first of `dirs` that holds the program `name`: a file of that name, or a folder of that name with the program inside it
/// (yt-dlp is a folder, because it comes with the libraries it loads).
fn in_dirs(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter()
        .find_map(|dir| process::find_binary_in(name, &[dir.clone(), dir.join(name)]))
}

/// The copy of `name` that ships inside the app, if this is the app (or a development build with the tools fetched).
pub fn bundled(name: &str) -> Option<PathBuf> {
    in_dirs(name, &shipped_dirs(TOOLS))
}

/// A file or folder called `name` directly inside the app's `Resources` folder (such as the licences).
pub fn shipped_file(name: &str) -> Option<PathBuf> {
    shipped_dirs("")
        .into_iter()
        .map(|dir| dir.join(name))
        .find(|path| path.exists())
}

/// Points a program that opens https links (yt-dlp, and the ffmpeg it runs) at the certificate authorities that ship
/// with the app. The static ffmpeg looks for them in a folder of the Mac that built it, which no other Mac has.
pub fn trust_shipped_certificates(command: &mut Command) {
    if let Some(file) = shipped_dirs(TOOLS)
        .into_iter()
        .map(|dir| dir.join("cacert.pem"))
        .find(|file| file.is_file())
    {
        command.env("SSL_CERT_FILE", file);
    }
}

/// The caption drawing program's folder, with its `src` script, `fonts` and `styles`: `CLIPKIT_CAPTIONS` when set,
/// else the copy inside the app, else (a development build only) the package in this repository.
pub fn captions_dir() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("CLIPKIT_CAPTIONS")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    if dirs.is_empty() {
        dirs = shipped_dirs(CAPTIONS);
        #[cfg(debug_assertions)]
        dirs.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/captions"));
    }
    dirs.into_iter().find(|dir| captions_script(dir).is_some())
}

/// The script in a caption program's folder: the app ships one bundled file; a development checkout has the TypeScript.
pub fn captions_script(dir: &Path) -> Option<PathBuf> {
    ["src/cli.mjs", "src/cli.ts"]
        .map(|name| dir.join(name))
        .into_iter()
        .find(|path| path.is_file())
}

/// One program of the app, looked for and started.
pub(crate) struct Checked {
    pub(crate) name: &'static str,
    /// "app", "NOT the app's" or "NOT FOUND".
    pub(crate) place: &'static str,
    path: String,
    /// The first line it printed when asked for its version.
    pub(crate) first_line: String,
    /// It was found and started.
    pub(crate) ran: bool,
}

/// Looks for each program, and starts it to see that it runs.
pub(crate) fn check_programs() -> Vec<Checked> {
    [
        ("node", "--version"),
        ("ffmpeg", "-version"),
        ("ffprobe", "-version"),
        ("whisper-cli", "--help"),
        ("yt-dlp", "--version"),
    ]
    .map(|(name, args)| {
        let found = find(name);
        let is_app = found.is_some() && found == bundled(name);
        let ran = found
            .as_ref()
            .and_then(|program| {
                process::run(
                    Command::new(program).arg(args),
                    None,
                    Duration::from_secs(60),
                )
                .ok()
            })
            .filter(|out| out.success);
        Checked {
            name,
            place: match (&found, is_app) {
                (None, _) => "NOT FOUND",
                (_, false) => "NOT the app's",
                _ => "app",
            },
            path: found
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            first_line: ran
                .as_ref()
                .and_then(|out| out.stdout.lines().chain(out.stderr.lines()).next())
                .unwrap_or_default()
                .to_string(),
            ran: ran.is_some(),
        }
    })
    .into()
}

/// Writes down in the log where each program was found and whether it started, and the same for the caption program. The
/// app does this each time it opens, so that a log always says what the app was working with.
pub fn log_self_check() {
    log_programs(&check_programs());
}

fn log_programs(programs: &[Checked]) {
    for program in programs {
        let Checked {
            name,
            place,
            path,
            first_line,
            ran,
        } = program;
        if *ran && *place == "app" {
            tracing::info!(
                program = name,
                place,
                path,
                version = first_line,
                "tool found"
            );
        } else {
            tracing::warn!(
                program = name,
                place,
                path,
                version = first_line,
                ran,
                "tool is not usable"
            );
        }
    }
    let captions = captions_dir();
    tracing::info!(
        found = captions.is_some(),
        path = captions.map(|dir| dir.display().to_string()),
        "caption program"
    );
    tracing::info!(bundled_only = bundled_only(), "programs of this Mac");
}

/// Prints where each program is found and that it starts, for `clipkit-desktop --self-check`: how a Mac with
/// nothing installed is shown to work. Returns the exit code, 0 when every program was found and ran.
pub fn self_check() -> i32 {
    let mut failed = false;
    let programs = check_programs();
    log_programs(&programs);
    for program in &programs {
        println!(
            "{:12} {:14} {} {}",
            program.name, program.place, program.path, program.first_line
        );
        failed |= !program.ran || program.place != "app";
    }
    let captions = captions_dir();
    println!(
        "{:12} {:14} {}",
        "captions",
        if captions.is_some() {
            "app"
        } else {
            "NOT FOUND"
        },
        captions
            .as_ref()
            .map(|dir| dir.display().to_string())
            .unwrap_or_default()
    );
    println!(
        "system programs: {}",
        if bundled_only() {
            "switched off (CLIPKIT_BUNDLED_ONLY)"
        } else {
            "allowed"
        }
    );
    let code = i32::from(failed || captions.is_none());
    tracing::info!(code, "self-check finished");
    code
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::scratch;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn tool_in(dir: &Path, name: &str) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(name), "#!/bin/sh\n").unwrap();
        fs::set_permissions(dir.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn looks_in_the_apps_folders_in_order_and_then_on_the_mac() {
        let (first, second) = (scratch("tools-first"), scratch("tools-second"));
        tool_in(&first, "thing");
        tool_in(&second, "thing");
        tool_in(&second, "managed");
        let dirs = [first.clone(), second.clone()];
        assert_eq!(lookup("thing", &dirs, true), Some(first.join("thing")));
        assert_eq!(
            lookup("managed", &dirs, false),
            Some(second.join("managed"))
        );
        // `env` is on every Mac, but is not Clipkit's own.
        assert!(lookup("env", &dirs, true).is_some());
        assert_eq!(lookup("env", &dirs, false), None);
    }

    #[test]
    fn a_program_can_be_named_in_the_environment() {
        assert_eq!(variable_for("ffmpeg"), "CLIPKIT_FFMPEG");
        assert_eq!(variable_for("yt-dlp"), "CLIPKIT_YTDLP");
        assert_eq!(variable_for("whisper-cli"), "CLIPKIT_WHISPER_CLI");
        let dir = scratch("tools-env");
        tool_in(&dir, "my-own-whisper");
        std::env::set_var("CLIPKIT_WHISPER_CLI", dir.join("my-own-whisper"));
        assert_eq!(find("whisper-cli"), Some(dir.join("my-own-whisper")));
        // A name that is not a file is no answer: the usual places are asked.
        std::env::set_var("CLIPKIT_WHISPER_CLI", dir.join("missing"));
        assert_ne!(find("whisper-cli"), Some(dir.join("missing")));
        std::env::remove_var("CLIPKIT_WHISPER_CLI");
    }

    #[test]
    fn a_program_that_comes_as_a_folder_is_found_in_its_folder() {
        let (shipped, managed) = (scratch("tools-shipped"), scratch("tools-managed"));
        // yt-dlp: tools/yt-dlp/yt-dlp, next to the libraries it loads.
        tool_in(&shipped.join("yt-dlp"), "yt-dlp");
        fs::create_dir_all(shipped.join("yt-dlp/_internal")).unwrap();
        let dirs = [shipped.clone(), managed.clone()];
        let inside = shipped.join("yt-dlp/yt-dlp");
        assert_eq!(lookup("yt-dlp", &dirs, false), Some(inside.clone()));
        // The folder itself is not the program, and a plain file of the name still is.
        assert_eq!(
            lookup("yt-dlp", std::slice::from_ref(&managed), false),
            None
        );
        tool_in(&managed, "yt-dlp");
        assert_eq!(
            lookup("yt-dlp", std::slice::from_ref(&managed), false),
            Some(managed.join("yt-dlp"))
        );
        // The app's own wins over the one kept in Clipkit's home folder.
        assert_eq!(lookup("yt-dlp", &dirs, false), Some(inside));
    }

    #[test]
    fn the_caption_program_is_found_by_its_script() {
        let dir = scratch("tools-captions");
        assert_eq!(captions_script(&dir), None);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/cli.ts"), "").unwrap();
        assert_eq!(captions_script(&dir), Some(dir.join("src/cli.ts")));
        fs::write(dir.join("src/cli.mjs"), "").unwrap();
        assert_eq!(captions_script(&dir), Some(dir.join("src/cli.mjs")));
    }
}
