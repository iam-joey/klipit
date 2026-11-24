//! Downloading large files so that an interrupted download can carry on.

use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use sha2::{Digest, Sha256};

use crate::export::Cancel;
use crate::paths::{finish, partial};
use crate::problem::{Code, Problem};

/// The most a download may be, whatever the server says: a server that never stops cannot fill the disk.
const MOST_BYTES: u64 = 8 * 1024 * 1024 * 1024;

/// Downloads `url` to `dest` through a `.part` file. A `.part` file left by an
/// earlier attempt is continued, not restarted, when the server allows it.
/// `host` is the name people know the server by, for when it says no. `sha256` (as hex), when given, is what the whole
/// file must hash to: a file that does not is thrown away and never gets its real name.
pub fn to_file(
    url: &str,
    host: &str,
    dest: &Path,
    sha256: Option<&str>,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<()> {
    to_file_until(url, host, dest, sha256, &Cancel::default(), on_progress)
}

/// Only https (or a server on this Mac, which the tests use) is ever asked for a file.
fn check_address(url: &str) -> Result<()> {
    if url.starts_with("https://") || is_this_computer(url) {
        return Ok(());
    }
    Err(Problem::new(
        Code::BadInput,
        "Files are only downloaded over a secure (https) connection.",
    )
    .detail(url.to_string())
    .into())
}

/// Is `url` a plain-http address of a server on this Mac? The whole host counts: "http://localhost.evil.com" is not this computer.
pub(crate) fn is_this_computer(url: &str) -> bool {
    ["http://127.0.0.1", "http://localhost", "http://[::1]"]
        .iter()
        .any(|prefix| {
            url.strip_prefix(prefix)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/']))
        })
}

/// The SHA-256 of a file, as lowercase hex.
pub fn sha256_of(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// Gives the finished `.part` file its real name, after checking it is the file that was pinned.
fn finish_checked(dest: &Path, sha256: Option<&str>) -> Result<()> {
    if let Some(wanted) = sha256 {
        let got = sha256_of(&partial(dest))?;
        if !got.eq_ignore_ascii_case(wanted) {
            let _ = std::fs::remove_file(partial(dest));
            return Err(Problem::new(Code::BadFile, "The downloaded file is not the one Clipkit expected, so it was thrown away.").fix("Try again. If it keeps happening, the download may have been tampered with: do not use it.").detail(format!("wanted {wanted}, got {got}")).into());
        }
    }
    finish(dest)
}

/// Like [`to_file`], and `cancel` stops it. What has arrived is kept, so downloading again carries on from there; the
/// error is [`Code::Cancelled`].
pub fn to_file_until(
    url: &str,
    host: &str,
    dest: &Path,
    sha256: Option<&str>,
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<()> {
    check_address(url)?;
    if let Some(folder) = dest.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let part = partial(dest);
    let have = part.metadata().map(|meta| meta.len()).unwrap_or(0);
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(30))
        .timeout_read(Duration::from_secs(120))
        .build();
    let began = std::time::Instant::now();
    let (from, name) = (
        crate::logging::host_of(url),
        dest.file_name()
            .map(|name| name.to_string_lossy().into_owned()),
    );
    tracing::info!(
        host = from,
        file = name,
        resume_from = have,
        "download started"
    );
    let mut request = agent.get(url);
    if have > 0 {
        request = request.set("Range", &format!("bytes={have}-"));
    }
    let response = match request.call() {
        Ok(response) => response,
        // "Range not satisfiable": the partial file already holds everything.
        Err(ureq::Error::Status(416, _)) if have > 0 => return finish_checked(dest, sha256),
        Err(error) => {
            tracing::warn!(host = from, "download request failed: {error}");
            return Err(Problem::from_request(host, host, error, |_| None).into());
        }
    };
    let length: u64 = response
        .header("Content-Length")
        .and_then(|text| text.parse().ok())
        .unwrap_or(0);
    // 206 means the server is sending only the missing rest; anything else is the whole file.
    let resumed = response.status() == 206;
    let (mut done, total) = if resumed {
        (have, have + length)
    } else {
        (0, length)
    };
    if total > MOST_BYTES {
        return Err(Problem::new(
            Code::BadInput,
            "That download is far bigger than anything Clipkit expects, so it was not started.",
        )
        .detail(format!("{total} bytes"))
        .into());
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(resumed)
        .truncate(!resumed)
        .open(&part)?;
    let mut reader = response.into_reader();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut dropped = false;
    loop {
        if cancel.is_cancelled() {
            file.flush()?;
            tracing::info!(host = from, done, total, "download paused");
            return Err(Problem::cancelled().into());
        }
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                file.write_all(&buffer[..count])?;
                done += count as u64;
                if done > MOST_BYTES {
                    drop(file);
                    let _ = std::fs::remove_file(&part);
                    return Err(Problem::new(
                        Code::BadInput,
                        "The download kept going past any size Clipkit expects, so it was stopped.",
                    )
                    .into());
                }
                on_progress(done, total);
            }
            // What arrived so far is kept, so the next attempt carries on from here.
            Err(_) => {
                dropped = true;
                break;
            }
        }
    }
    file.flush()?;
    if dropped || (total > 0 && done != total) {
        tracing::warn!(
            host = from,
            done,
            total,
            dropped,
            secs = crate::logging::secs(began.elapsed()),
            "download stopped part-way"
        );
        let stopped = Problem::new(Code::Interrupted, "The download stopped part-way.")
            .fix("Start it again and it carries on from where it stopped.");
        return Err(stopped
            .detail(format!("{done} of {total} bytes arrived"))
            .into());
    }
    finish_checked(dest, sha256)?;
    tracing::info!(
        host = from,
        bytes = done,
        secs = crate::logging::secs(began.elapsed()),
        "download finished"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::scratch;
    use std::thread;

    const BODY: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";

    /// The byte a request asks to carry on from, if it asks.
    fn resumes_from(request: &str) -> Option<usize> {
        let request = request.to_ascii_lowercase();
        request.lines().find_map(|line| {
            line.strip_prefix("range: bytes=")?
                .trim_end_matches('-')
                .parse()
                .ok()
        })
    }

    /// Serves `BODY` once, from where the request asks when `ranges` is true,
    /// and only half of it when `cut_short` is. Hands back the request.
    fn serve_once(ranges: bool, cut_short: bool) -> (String, thread::JoinHandle<String>) {
        let (address, server) = crate::process::serve_once(move |request| {
            let from = resumes_from(request).filter(|_| ranges).unwrap_or(0);
            let rest = &BODY[from..];
            let status = if from > 0 {
                "206 Partial Content"
            } else {
                "200 OK"
            };
            let mut reply = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                rest.len()
            )
            .into_bytes();
            reply.extend_from_slice(if cut_short {
                &rest[..rest.len() / 2]
            } else {
                rest
            });
            reply
        });
        (format!("{address}/model.bin"), server)
    }

    #[test]
    fn a_cancelled_download_keeps_what_arrived_and_carries_on_later() {
        let dest = scratch("model-cancel").join("model.bin");
        let (url, server) = serve_once(true, false);
        let cancel = Cancel::default();
        let stopped = Problem::of(
            &to_file_until(
                &url,
                "the test server",
                &dest,
                None,
                &cancel,
                &mut |_, _| cancel.cancel(),
            )
            .unwrap_err(),
        );
        server.join().unwrap();
        assert_eq!(stopped.code, Code::Cancelled);
        assert!(!dest.exists());
        let kept = std::fs::read(partial(&dest)).unwrap();
        assert!(!kept.is_empty() && BODY.starts_with(&kept));

        let (url, server) = serve_once(true, false);
        to_file(&url, "the test server", &dest, None, &mut |_, _| {}).unwrap();
        assert_eq!(resumes_from(&server.join().unwrap()), Some(kept.len()));
        assert_eq!(std::fs::read(&dest).unwrap(), BODY);
    }

    #[test]
    fn downloads_a_whole_file_and_reports_progress() {
        let dest = scratch("model-whole").join("model.bin");
        let (url, server) = serve_once(true, false);
        let mut last = (0, 0);
        to_file(&url, "the test server", &dest, None, &mut |done, total| {
            last = (done, total)
        })
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), BODY);
        assert_eq!(last, (BODY.len() as u64, BODY.len() as u64));
        assert_eq!(resumes_from(&server.join().unwrap()), None);
        assert!(!partial(&dest).exists());
    }

    #[test]
    fn carries_on_from_a_partial_download() {
        let dest = scratch("model-resume").join("model.bin");
        std::fs::write(partial(&dest), &BODY[..10]).unwrap();
        let (url, server) = serve_once(true, false);
        let mut first = None;
        to_file(&url, "the test server", &dest, None, &mut |done, total| {
            first.get_or_insert((done, total));
        })
        .unwrap();
        assert_eq!(resumes_from(&server.join().unwrap()), Some(10));
        assert_eq!(std::fs::read(&dest).unwrap(), BODY);
        assert_eq!(first.unwrap().1, BODY.len() as u64);
    }

    #[test]
    fn starts_again_when_the_server_cannot_resume() {
        let dest = scratch("model-restart").join("model.bin");
        std::fs::write(partial(&dest), b"stale bytes").unwrap();
        let (url, server) = serve_once(false, false);
        to_file(&url, "the test server", &dest, None, &mut |_, _| {}).unwrap();
        server.join().unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), BODY);
    }

    #[test]
    fn a_dropped_connection_keeps_the_partial_file() {
        let dest = scratch("model-dropped").join("model.bin");
        let (url, server) = serve_once(true, true);
        let problem = Problem::of(
            &to_file(&url, "the test server", &dest, None, &mut |_, _| {}).unwrap_err(),
        );
        server.join().unwrap();
        assert_eq!(problem.code, Code::Interrupted);
        assert!(!dest.exists());
        assert_eq!(
            std::fs::read(partial(&dest)).unwrap(),
            &BODY[..BODY.len() / 2]
        );
    }

    #[test]
    fn a_file_that_is_not_the_pinned_one_is_thrown_away_and_the_right_one_is_kept() {
        let right = {
            let file = scratch("model-pin-sum").join("body");
            std::fs::write(&file, BODY).unwrap();
            sha256_of(&file).unwrap()
        };
        let dest = scratch("model-pin").join("model.bin");
        let (url, server) = serve_once(true, false);
        let problem = Problem::of(
            &to_file(
                &url,
                "the test server",
                &dest,
                Some(&"0".repeat(64)),
                &mut |_, _| {},
            )
            .unwrap_err(),
        );
        server.join().unwrap();
        assert_eq!(problem.code, Code::BadFile);
        assert!(
            !dest.exists() && !partial(&dest).exists(),
            "a tampered file must leave nothing behind"
        );

        let (url, server) = serve_once(true, false);
        to_file(
            &url,
            "the test server",
            &dest,
            Some(&right.to_uppercase()),
            &mut |_, _| {},
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), BODY);
    }

    #[test]
    fn only_https_or_this_mac_is_ever_asked_for_a_file() {
        let dest = scratch("model-http").join("model.bin");
        for url in [
            "http://example.com/model.bin",
            "ftp://example.com/m",
            "file:///etc/passwd",
            "http://127.0.0.1.evil.com/m",
            "http://localhost.evil.com/m",
        ] {
            let problem = Problem::of(&to_file(url, "x", &dest, None, &mut |_, _| {}).unwrap_err());
            assert_eq!(problem.code, Code::BadInput, "{url}");
        }
    }
}
