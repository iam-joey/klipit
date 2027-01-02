//! Security review of the YouTube proxy work (SECURITY-REVIEW-ytfetch.md). Each test states what must hold; a test fails
//! until its finding is fixed. A stand-in plays yt-dlp: no network is used.

#![cfg(unix)]

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use clipkit_engine::intake::ytdlp::details;
use clipkit_engine::logging::redact;
use clipkit_engine::problem::Problem;

/// The environment is the process's: one test at a time.
static ONE: Mutex<()> = Mutex::new(());

struct Stand {
    folder: PathBuf,
    log: PathBuf,
    _only: MutexGuard<'static, ()>,
}

impl Stand {
    fn new(name: &str, yt_dlp: &str, proxy: &str) -> Self {
        let only = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let folder = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-sec-ytfetch-{name}-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let program = |name: &str, script: &str| {
            let path = folder.join(name);
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let log = folder.join("calls.log");
        std::env::set_var("CLIPKIT_HOME", folder.join("home"));
        std::env::set_var("CLIPKIT_YTDLP", program("yt-dlp", yt_dlp));
        std::env::set_var("CLIPKIT_FFMPEG", program("ffmpeg", "#!/bin/sh\n"));
        std::env::set_var("FAKE_LOG", &log);
        std::env::set_var("CLIPKIT_YTDLP_PROXY", proxy);
        std::env::set_var("CLIPKIT_YTDLP_TRIES", "1");
        Self { folder, log, _only: only }
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        std::env::remove_var("CLIPKIT_YTDLP_PROXY");
        std::env::remove_var("CLIPKIT_YTDLP_TRIES");
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// What the log would hold.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn logged_while<T>(run: impl FnOnce() -> T) -> (T, String) {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt().with_ansi(false).with_writer(move || writer.clone()).finish();
    let out = tracing::subscriber::with_default(subscriber, run);
    let text = String::from_utf8_lossy(&captured.0.lock().unwrap()).into_owned();
    // The cloud's log goes through `redact` as well.
    (out, redact(&text))
}

/// M1. With `#`, `/` or `?` unencoded in the password, yt-dlp 2026.12.12 reads the address as ending there and prints
/// "Failed to parse: 'user:start-of-password' is not a valid host or port" (seen with the real program).
#[test]
fn m1_a_password_that_breaks_the_address_is_never_shown_even_in_part() {
    const FAKE: &str = r##"#!/bin/sh
netloc=$(printf '%s' "$http_proxy" | sed 's|^http://||; s|[#/?].*||')
echo "ERROR: Failed to parse: '$netloc' is not a valid host or port" >&2
exit 1
"##;
    for (number, mark) in ['#', '/', '?'].into_iter().enumerate() {
        let _stand = Stand::new("m1", FAKE, &format!("http://custname:Sup3rStart{mark}tail99@gate.invalid:7000"));
        let (error, log) = logged_while(|| {
            let error = details(&format!("https://www.youtube.com/watch?v=m1m1m1m1m1{number}")).unwrap_err();
            Problem::of(&error)
        });
        let shown = format!("{error:?}");
        assert!(!shown.contains("Sup3rStart"), "{mark}: the person is shown part of the password: {shown}");
        assert!(!log.contains("Sup3rStart"), "{mark}: the log holds part of the password: {log}");
    }
}

/// L1. The log cuts each stderr line at 400 characters before the proxy is taken out: a password across the cut is kept.
#[test]
fn l1_a_password_across_the_logs_line_cut_is_not_logged() {
    const FAKE: &str = r#"#!/bin/sh
printf 'WARNING: %0365d%s\n' 0 "$http_proxy" >&2
echo "ERROR: [youtube] abc: Private video" >&2
exit 1
"#;
    let _stand = Stand::new("l1", FAKE, "http://custname:Sup3rSecretPassword99@gate.invalid:7000");
    let (_, log) = logged_while(|| details("https://www.youtube.com/watch?v=l1l1l1l1l1l").unwrap_err());
    assert!(log.contains("program failed"), "the failure is logged: {log}");
    assert!(!log.contains("Sup3rS"), "part of the password is in the log: {log}");
}

/// L2. `youtube.com:x@other.host` is a link to `other.host`: it must not be taken for YouTube and sent through the paid proxy.
#[test]
fn l2_a_name_and_password_that_look_like_youtube_do_not_use_the_proxy() {
    const FAKE: &str = r#"#!/bin/sh
echo "proxy=$http_proxy" >> "$FAKE_LOG"
echo "ERROR: [generic] nothing there" >&2
exit 1
"#;
    let stand = Stand::new("l2", FAKE, "http://custname:Sup3rSecretPassword99@gate.invalid:7000");
    let _ = details("https://youtube.com:x@media.invalid/video.mp4");
    let calls = std::fs::read_to_string(&stand.log).unwrap_or_default();
    assert!(!calls.contains("Sup3rSecretPassword99"), "another host's link was fetched through the paid proxy: {calls}");
}

/// L3. Only the download needs the proxy. Every other program the engine starts (ffmpeg on a stranger's upload, the model
/// programs) inherits the whole setting, password and all.
#[test]
fn l3_other_programs_do_not_inherit_the_proxy_password() {
    let _stand = Stand::new("l3", "#!/bin/sh\n", "http://custname:Sup3rSecretPassword99@gate.invalid:7000");
    let mut command = Command::new("sh");
    command.args(["-c", "printf %s \"$CLIPKIT_YTDLP_PROXY\""]);
    let out = clipkit_engine::process::run(&mut command, None, Duration::from_secs(20)).unwrap();
    assert!(!out.stdout.contains("Sup3rSecretPassword99"), "inherited: {}", out.stdout);
}
