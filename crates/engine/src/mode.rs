//! Which way the engine is run: on one person's own computer (the desktop app, a self-hosted server), or as a worker of Clipkit Cloud
//! (`CLIPKIT_MODE=cloud`), where many people share one machine and each has a home folder of their own.
//!
//! Everything that only applies in the cloud asks [`mode`] (or [`is_cloud`]); with the variable unset, nothing changes.

use std::path::{Component, Path, PathBuf};

use crate::paths;
use crate::problem::{Code, Problem};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Cloud,
    Local,
}

impl Mode {
    /// The word the web UI reads (`mode` in the settings).
    pub fn name(self) -> &'static str {
        match self {
            Mode::Cloud => "cloud",
            Mode::Local => "local",
        }
    }
}

/// The mode this process runs in: `CLIPKIT_MODE=cloud` is the cloud; anything else (or nothing) is local. Read at every call, so a test can change it.
pub fn mode() -> Mode {
    match std::env::var("CLIPKIT_MODE") {
        Ok(value) if value.trim().eq_ignore_ascii_case("cloud") => Mode::Cloud,
        _ => Mode::Local,
    }
}

pub fn is_cloud() -> bool {
    mode() == Mode::Cloud
}

/// Whether this process works for other people on a server: Clipkit Cloud, or a job step, which names who its saved answers
/// are shared with. There a service's own error words are not logged or passed on, and there is a limit on what a job spends.
pub fn on_a_server() -> bool {
    is_cloud() || std::env::var_os("CLIPKIT_ANSWER_SCOPE").is_some()
}

/// The answer for a command that cannot work in the cloud (a folder of the server's disk, a native dialog, the operator's own keys).
pub fn refused(what: &str) -> Problem {
    Problem::new(Code::BadInput, format!("{what} is not available in Clipkit Cloud."))
        .fix("Use the upload button or paste a link; your clips can be downloaded from the page.")
}

/// `Ok` in the local mode; in the cloud the problem for a command that must not run there.
pub fn not_in_cloud(what: &str) -> Result<(), Problem> {
    if is_cloud() {
        Err(refused(what))
    } else {
        Ok(())
    }
}

/// The path to use for `requested` in the cloud: it must be a full path with no `..` that, once links are followed, is inside the home folder
/// ([`paths::home`]). A file that does not exist yet is judged by the nearest folder that does, so a link in the way is still seen.
/// In the local mode every path is taken as it is.
pub fn confine(requested: &Path) -> Result<PathBuf, Problem> {
    if !is_cloud() {
        return Ok(requested.to_path_buf());
    }
    let outside = || Problem::new(Code::BadInput, "That file or folder is outside your Clipkit space.").fix("Upload the file instead of pointing at a place on the server.");
    let text = requested.to_string_lossy();
    if text.contains('\0') || !requested.is_absolute() || requested.components().any(|part| part == Component::ParentDir) {
        return Err(outside());
    }
    let home = paths::home().canonicalize().map_err(|_| outside())?;
    // Follow links as far as the path exists; what is left (not made yet) has no links and, with no `..`, cannot climb out.
    let mut existing = requested.to_path_buf();
    let mut rest = Vec::new();
    let real = loop {
        match existing.canonicalize() {
            Ok(real) => break real,
            Err(_) => {
                let Some(name) = existing.file_name().map(|name| name.to_os_string()) else { return Err(outside()) };
                rest.push(name);
                if !existing.pop() {
                    return Err(outside());
                }
            }
        }
    };
    let full = rest.iter().rev().fold(real, |path, name| path.join(name));
    if full.starts_with(&home) {
        Ok(full)
    } else {
        Err(outside())
    }
}

/// [`confine`] for a path written as text.
pub fn confine_text(requested: &str) -> Result<String, Problem> {
    confine(Path::new(requested)).map(|path| path.to_string_lossy().into_owned())
}

/// Whether `input` of "Find clips" is a web link (`http(s)://`) and not a file on disk.
pub fn is_link(input: &str) -> bool {
    let input = input.trim();
    input.starts_with("https://") || input.starts_with("http://")
}

fn link_refused(why: &str) -> Problem {
    Problem::new(Code::BadInput, why).fix("Paste the link of a public video from a website, or upload the file.")
}

/// Whether an address belongs to this machine or a private network (loopback, private, link-local, unique-local, shared, unspecified).
pub fn is_private_address(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_documentation()
                || o[0] == 0
                || (o[0] == 100 && (o[1] & 0xc0) == 0x40) // 100.64.0.0/10, shared address space
                || o[0] >= 240
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || (first & 0xfe00) == 0xfc00 // fc00::/7 unique local
                || (first & 0xffc0) == 0xfe80 // fe80::/10 link-local
                || (first & 0xffc0) == 0xfec0 // fec0::/10 site-local
                || v6.to_ipv4().is_some_and(|v4| is_private_address(IpAddr::V4(v4)))
                || (v6.segments()[..6] == [0x64, 0xff9b, 0, 0, 0, 0] && is_private_address(IpAddr::V4(std::net::Ipv4Addr::new((v6.segments()[6] >> 8) as u8, v6.segments()[6] as u8, (v6.segments()[7] >> 8) as u8, v6.segments()[7] as u8))))
        }
    }
}

/// The host (without user name or port) of an `http(s)://` link, as written.
fn link_host(input: &str) -> Option<String> {
    let rest = input.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?;
    let host = if let Some(inner) = host_port.strip_prefix('[') { inner.split(']').next()? } else { host_port.split(':').next()? };
    (!host.is_empty()).then(|| host.to_string())
}

/// Cloud only: a link given to "Find clips" must be a public `http(s)` address. Refuses other kinds of address (`file://`, `ftp://`), `localhost`,
/// and any name or number that leads (after looking it up) to this machine or a private network, so that the server cannot be made to
/// fetch what only it can reach. In the local mode every link is let through. Looks the name up, so call it off the main thread.
pub fn check_link(input: &str) -> Result<(), Problem> {
    use std::net::ToSocketAddrs;
    let input = input.trim();
    if !is_cloud() {
        return Ok(());
    }
    let has_scheme = input.split_once("://").is_some_and(|(scheme, _)| !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c)));
    if has_scheme && !is_link(input) {
        return Err(link_refused("Only web links (starting with http:// or https://) can be used here."));
    }
    if !is_link(input) {
        return Ok(());
    }
    let private = || link_refused("That link points to a private address, not a public website, so Clipkit cannot use it.");
    if input.contains('\\') || input.chars().any(char::is_control) {
        return Err(link_refused("That link is not written correctly."));
    }
    let Some(host) = link_host(input) else { return Err(link_refused("That link is not written correctly.")) };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") || host.ends_with(".internal") {
        return Err(private());
    }
    let addresses: Vec<_> = (host.as_str(), 443).to_socket_addrs().map_err(|_| link_refused("Clipkit could not find that website. Check the link."))?.collect();
    if addresses.is_empty() || addresses.iter().any(|address| is_private_address(address.ip())) {
        return Err(private());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::with_home;

    #[test]
    fn a_path_inside_the_home_is_kept_and_everything_else_is_refused_in_the_cloud_only() {
        with_home("mode-confine", || {
            let home = paths::home();
            std::fs::create_dir_all(home.join("uploads")).unwrap();
            std::fs::write(home.join("uploads/a.mp4"), b"x").unwrap();
            let outside = home.parent().unwrap().join("mode-confine-outside");
            std::fs::create_dir_all(&outside).unwrap();
            std::fs::write(outside.join("secret.mp4"), b"x").unwrap();
            std::os::unix::fs::symlink(&outside, home.join("uploads/escape")).unwrap();

            std::env::set_var("CLIPKIT_MODE", "cloud");
            assert!(confine(&home.join("uploads/a.mp4")).is_ok());
            assert!(confine(&home.join("uploads/new-file.mp4")).is_ok(), "a file not made yet");
            assert!(confine(Path::new("/etc/passwd")).is_err());
            assert!(confine(Path::new("uploads/a.mp4")).is_err(), "not a full path");
            assert!(confine(&home.join("uploads/../../mode-confine-outside/secret.mp4")).is_err(), "a ..");
            assert!(confine(&home.join("uploads/escape/secret.mp4")).is_err(), "a link that leads out");
            assert!(confine(&home.join("uploads/escape/not-yet.mp4")).is_err(), "a new file below a link that leads out");
            assert!(confine(&outside.join("secret.mp4")).is_err());

            std::env::remove_var("CLIPKIT_MODE");
            assert_eq!(confine(Path::new("/etc/passwd")).unwrap(), PathBuf::from("/etc/passwd"), "local: as it was");
            std::fs::remove_dir_all(&outside).unwrap();
        });
    }

    #[test]
    fn only_the_word_cloud_makes_the_cloud() {
        with_home("mode-name", || {
            for (value, expected) in [(None, Mode::Local), (Some(""), Mode::Local), (Some("local"), Mode::Local), (Some("Cloud"), Mode::Cloud), (Some(" cloud "), Mode::Cloud)] {
                match value {
                    Some(value) => std::env::set_var("CLIPKIT_MODE", value),
                    None => std::env::remove_var("CLIPKIT_MODE"),
                }
                assert_eq!(mode(), expected, "{value:?}");
            }
            std::env::remove_var("CLIPKIT_MODE");
            assert_eq!(Mode::Cloud.name(), "cloud");
        });
    }

    #[test]
    fn in_the_cloud_a_link_must_lead_to_a_public_website_and_locally_every_link_is_let_through() {
        // Under the home turn, like every test that sets CLIPKIT_MODE: the tests run side by side and share the environment.
        with_home("mode-link", || {
            std::env::set_var("CLIPKIT_MODE", "cloud");
            for link in [
                "http://localhost/x",
                "http://LOCALHOST:8080/x",
                "https://app.localhost/",
                "http://127.0.0.1/",
                "http://127.1/",
                "http://2130706433/",
                "http://0x7f.0.0.1/",
                "http://0.0.0.0:3000/",
                "http://10.0.0.5/",
                "http://192.168.1.1/",
                "http://172.16.0.9/",
                "http://169.254.169.254/latest/meta-data/",
                "http://100.64.1.1/",
                "http://[::1]/",
                "http://[::]/",
                "http://[fe80::1]/",
                "http://[fd00::1]/",
                "http://[::ffff:127.0.0.1]/",
                "http://[::ffff:10.1.2.3]:80/",
                "http://user:pw@127.0.0.1/",
                "http://example.com@127.0.0.1/",
                "http://127.0.0.1\\@example.com/",
                "file:///etc/passwd",
                "ftp://example.com/video.mp4",
                "gopher://127.0.0.1/",
            ] {
                let problem = check_link(link).err().unwrap_or_else(|| panic!("{link} was let through"));
                assert_eq!(problem.code, Code::BadInput, "{link}");
            }
            assert!(check_link("http://8.8.8.8/watch").is_ok());
            assert!(check_link("https://[2606:4700:4700::1111]/watch").is_ok());
            assert!(check_link("/some/file.mp4").is_ok(), "a path is for the file check, not this one");
            std::env::remove_var("CLIPKIT_MODE");
            for link in ["http://localhost/x", "http://127.0.0.1/", "file:///etc/passwd"] {
                assert!(check_link(link).is_ok(), "{link}: local mode is unchanged");
            }
        });
    }
}
