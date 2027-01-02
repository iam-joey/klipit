//! A link fetched the way a server does it, through a proxy, with a stand-in for yt-dlp: no network is used. One test only:
//! it sets environment variables, and this file is a process of its own.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;

use clipkit_engine::intake::ytdlp::details;
use clipkit_engine::problem::{Code, Problem};

/// Writes down its arguments and proxy, one line a call. Refuses as a robot the first time, naming the proxy as programs do.
/// The `private` video is refused for good.
const FAKE: &str = r#"#!/bin/sh
echo "$http_proxy|${CLIPKIT_YTDLP_PROXY:-unset}|$*" >> "$FAKE_LOG"
case "$*" in
  *private*) echo "ERROR: [youtube] private: Private video. Sign in if you've been granted access" >&2; exit 1 ;;
esac
if [ "$(wc -l < "$FAKE_LOG")" -eq 1 ]; then
  echo "ERROR: [youtube] abc: Sign in to confirm you're not a bot (proxy $http_proxy)" >&2; exit 1
fi
echo '{"id":"abc","extractor_key":"Youtube","title":"T","duration":19}'
"#;

#[test]
fn a_blocked_link_is_tried_again_from_a_new_address_and_the_password_stays_out_of_sight() {
    let folder = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-ytfetch-route-{}", std::process::id())));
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
    std::env::set_var("CLIPKIT_YTDLP", program("yt-dlp", FAKE));
    std::env::set_var("CLIPKIT_FFMPEG", program("ffmpeg", "#!/bin/sh\n"));
    std::env::set_var("FAKE_LOG", &log);
    std::env::set_var("CLIPKIT_YTDLP_PROXY", "http://customer-{session}:hunter2pass@gate.invalid:7000");

    let value = details("https://www.youtube.com/watch?v=abc").expect("the second try works");
    assert_eq!(value["id"], "abc");

    let calls = std::fs::read_to_string(&log).unwrap();
    let calls: Vec<Vec<&str>> = calls.lines().map(|line| line.splitn(3, '|').collect()).collect();
    assert_eq!(calls.len(), 2, "{calls:?}");
    for call in &calls {
        assert!(call[0].starts_with("http://customer-") && call[0].ends_with("@gate.invalid:7000"), "{call:?}");
        assert_eq!(call[1], "unset", "the whole setting is not handed on");
        assert!(!call[2].contains("hunter2pass"), "never on the command line: {call:?}");
    }
    assert_ne!(calls[0][0], calls[1][0], "a new session, so a new address");
    assert!(calls[1][2].contains("player_client=android_vr,web_safari"), "{calls:?}");

    std::fs::remove_file(&log).unwrap();
    let error = details("https://www.youtube.com/watch?v=private").unwrap_err();
    assert_eq!(Problem::of(&error).code, Code::Private);
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1, "not tried again");

    let _ = std::fs::remove_dir_all(&folder);
}
