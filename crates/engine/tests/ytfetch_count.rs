//! What goes through a paid proxy is counted in full, with a stand-in for yt-dlp: no network is used. One test only: it
//! sets environment variables and reads a count the whole process shares, and this file is a process of its own.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use clipkit_engine::intake::ytdlp::{take_proxied, YtDlp};
use clipkit_engine::intake::Downloader;

const PAGE: u64 = 1_500_000;

/// What every stand-in starts with: `$base` is the path asked for without its ending, `$try` the number of this call,
/// `say <bytes> <file>` is a progress line and `refuse` an error worth another try.
const COMMON: &str = r#"#!/bin/sh
case "$*" in *"progress.downloaded_bytes)s|%(progress.filename)s"*) ;; *) exit 2 ;; esac
while [ "$1" != "-o" ]; do shift; done
base="${2%.\%(ext)s}"
echo x >> "${base%/*}/calls.log"
try=$(wc -l < "${base%/*}/calls.log" | tr -d " ")
say() { echo "CLIPKIT|50.0%|1.00MiB/s|00:01|$1|$2"; }
put() { head -c "$1" /dev/zero; }
refuse() { echo "ERROR: [youtube] abc: Sign in to confirm you're not a bot" >&2; exit 1; }
done_() { mv "$1.part" "$1"; echo "CLIPKIT_FILE|$1"; exit 0; }
"#;

/// 3 MB and a refusal; the site will not carry on, so 2 MB from the start and a refusal; then it carries on with 0.5 MB.
const STARTS_OVER: &str = r#"file="$base.m4a"
case $try in
  1) put 3000000 > "$file.part"; say 3000000 "$file"; refuse ;;
  2) say 1024 "$file"; put 2000000 > "$file.part"; say 2000000 "$file"; refuse ;;
esac
say 2001024 "$file"
put 500000 >> "$file.part"
say 2500000 "$file"
done_ "$file"
"#;

/// 3 MB of one stream and a refusal; then another stream is taken, 0.5 MB under its own name.
const OTHER_NAME: &str = r#"case $try in
  1) put 3000000 > "$base.m4a.part"; say 3000000 "$base.m4a"; refuse ;;
esac
say 1024 "$base.webm"
put 500000 > "$base.webm.part"
say 500000 "$base.webm"
done_ "$base.webm"
"#;

/// 3 MB and a refusal; then, in one call, the site twice will not carry on: 2 MB from the start, then 3 MB from the start.
const TWICE_IN_ONE_TRY: &str = r#"file="$base.m4a"
case $try in
  1) put 3000000 > "$file.part"; say 3000000 "$file"; refuse ;;
esac
say 1024 "$file"
put 2000000 > "$file.part"
say 2000000 "$file"
say 1024 "$file"
put 3000000 > "$file.part"
say 3000000 "$file"
done_ "$file"
"#;

/// Two tracks of subtitles, one after the other.
const TWO_TRACKS: &str = r#"say 1024 "$base.en-orig.json3"
put 200000 > "$base.en-orig.json3"
say 200000 "$base.en-orig.json3"
say 1024 "$base.en.json3"
put 150000 > "$base.en.json3"
say 150000 "$base.en.json3"
"#;

fn program(folder: &Path, name: &str, script: &str) -> std::path::PathBuf {
    let path = folder.join(name);
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn every_byte_of_every_try_is_counted_once() {
    let folder = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-ytfetch-count-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::env::set_var("CLIPKIT_HOME", folder.join("home"));
    std::env::set_var("CLIPKIT_FFMPEG", program(&folder, "ffmpeg", "#!/bin/sh\n"));
    std::env::set_var("CLIPKIT_YTDLP_PROXY", "http://customer-{session}:pass@gate.invalid:7000");
    // A folder and a link of its own for each stand-in.
    let case = |name: &str, script: &str| {
        let own = folder.join(name);
        std::fs::create_dir_all(&own).unwrap();
        std::env::set_var("CLIPKIT_YTDLP", program(&own, "yt-dlp", &format!("{COMMON}{script}")));
        (own, format!("https://www.youtube.com/watch?v={name}"))
    };
    let sound = |name: &str, script: &str| {
        let (own, url) = case(name, script);
        let file = YtDlp.audio(&url, &own, &mut |_| {}).expect("the last try works");
        (std::fs::metadata(file).unwrap().len(), take_proxied())
    };

    // Three pages, and 3 + 2 + 0.5 MB.
    assert_eq!(sound("over", STARTS_OVER), (2_500_000, 3 * PAGE + 5_500_000));
    // Two pages, and 3 + 0.5 MB: the part left under the other name is not counted again.
    assert_eq!(sound("other", OTHER_NAME), (500_000, 2 * PAGE + 3_500_000));
    // Two pages, and 3 + 2 + 3 MB.
    assert_eq!(sound("twice", TWICE_IN_ONE_TRY), (3_000_000, 2 * PAGE + 8_000_000));

    let (own, url) = case("tracks", TWO_TRACKS);
    assert!(YtDlp.captions(&url, "en", &own.join("captions.json3")).unwrap());
    assert_eq!(take_proxied(), PAGE + 350_000);

    let _ = std::fs::remove_dir_all(&folder);
}
