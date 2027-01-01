//! What goes through a paid proxy is counted in full, with a stand-in for yt-dlp: no network is used. One test only: it
//! sets environment variables and reads a count the whole process shares, and this file is a process of its own.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;

use clipkit_engine::intake::ytdlp::{take_proxied, YtDlp};
use clipkit_engine::intake::Downloader;

/// Fetches the sound in three tries: 3 MB and a refusal; the site will not carry on, so 2 MB from the start and a refusal;
/// then it carries on with the last 0.5 MB.
const FAKE: &str = r#"#!/bin/sh
case "$*" in *progress.downloaded_bytes*) ;; *) exit 2 ;; esac
while [ "$1" != "-o" ]; do shift; done
file="${2%.*}.m4a"
echo x >> "$FAKE_LOG"
say() { echo "CLIPKIT|50.0%|1.00MiB/s|00:01|$1"; }
refuse() { echo "ERROR: [youtube] abc: Sign in to confirm you're not a bot" >&2; exit 1; }
case "$(wc -l < "$FAKE_LOG" | tr -d ' ')" in
  1) head -c 3000000 /dev/zero > "$file.part"; say 3000000; refuse ;;
  2) say 1024; head -c 2000000 /dev/zero > "$file.part"; say 2000000; refuse ;;
esac
say 2001024
head -c 500000 /dev/zero >> "$file.part"
say 2500000
mv "$file.part" "$file"
echo "CLIPKIT_FILE|$file"
"#;

#[test]
fn a_sound_download_that_starts_over_is_counted_with_every_byte_of_every_try() {
    let folder = std::env::temp_dir().join(format!("clipkit-ytfetch-count-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let program = |name: &str, script: &str| {
        let path = folder.join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    std::env::set_var("CLIPKIT_HOME", folder.join("home"));
    std::env::set_var("CLIPKIT_YTDLP", program("yt-dlp", FAKE));
    std::env::set_var("CLIPKIT_FFMPEG", program("ffmpeg", "#!/bin/sh\n"));
    std::env::set_var("FAKE_LOG", folder.join("calls.log"));
    std::env::set_var("CLIPKIT_YTDLP_PROXY", "http://customer-{session}:pass@gate.invalid:7000");

    let sound = YtDlp.audio("https://www.youtube.com/watch?v=abc", &folder, &mut |_| {}).expect("the third try works");
    assert_eq!(std::fs::metadata(sound).unwrap().len(), 2_500_000);
    // Three pages of about 1.5 MB, and 3 + 2 + 0.5 MB of sound.
    assert_eq!(take_proxied(), 3 * 1_500_000 + 5_500_000);

    let _ = std::fs::remove_dir_all(&folder);
}
