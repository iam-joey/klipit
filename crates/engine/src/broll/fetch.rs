//! Downloading one stock video. The address comes from a search reply, so it is not trusted: only https on the stock
//! services' own file hosts is asked (redirects too), never a private address, never more than [`MOST_BYTES`], and what
//! arrives must be an MP4 that ffprobe reads.

use std::io::{Read, Write};
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;

use anyhow::{bail, Result};

use crate::export::Cancel;
use crate::intake::media;
use crate::mode::is_private_address;
use crate::paths::{finish, partial};
use crate::problem::Problem;

/// The most one stock video may be.
pub const MOST_BYTES: u64 = 80 * 1024 * 1024;
const MOST_REDIRECTS: usize = 2;
/// The longest a stock video may run, and the widest it may be: what is wanted is a few seconds of one.
const MOST_SECONDS: f64 = 600.0;
const MOST_SIDE: u32 = 4096;

/// The hosts a video may be downloaded from.
pub struct Allowed {
    hosts: Vec<String>,
    /// A test server on this computer, over plain http.
    local: bool,
}

impl Allowed {
    /// The file hosts of Pixabay and Pexels (`docs/integrations/broll.md`).
    pub fn stock() -> Self {
        Self { hosts: ["cdn.pixabay.com", "videos.pexels.com", "player.vimeo.com"].map(String::from).to_vec(), local: false }
    }

    #[cfg(test)]
    pub(crate) fn test(address: &str) -> Self {
        Self { hosts: vec![address.trim_start_matches("http://").to_string()], local: true }
    }

    /// Whether `url` is on one of the hosts. The host must be written exactly: no user, no port, nothing before or after.
    pub fn permits(&self, url: &str) -> bool {
        let scheme = if self.local { "http://" } else { "https://" };
        let Some(rest) = url.strip_prefix(scheme) else { return false };
        if url.len() > 2000 || url.chars().any(|c| c == '\\' || c.is_whitespace() || c.is_control()) {
            return false;
        }
        rest.split_once('/').is_some_and(|(host, _)| self.hosts.iter().any(|allowed| allowed == host))
    }
}

/// Downloads the video at `url` to `dest` and gives what ffprobe says of it.
pub fn video(url: &str, allowed: &Allowed, dest: &Path, cancel: &Cancel) -> Result<media::Probe> {
    if let Some(folder) = dest.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let part = partial(dest);
    let done = receive(url, allowed, &part, cancel).and_then(|()| check(&part));
    match done {
        Ok(probe) => {
            finish(dest)?;
            Ok(probe)
        }
        Err(error) => {
            let _ = std::fs::remove_file(&part);
            Err(error)
        }
    }
}

fn receive(url: &str, allowed: &Allowed, part: &Path, cancel: &Cancel) -> Result<()> {
    let local = allowed.local;
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        // A name that leads to a private address is not connected to, whatever the name.
        .resolver(move |place: &str| {
            let found: Vec<SocketAddr> = place.to_socket_addrs()?.filter(|address| local || !is_private_address(address.ip())).collect();
            Ok(found)
        })
        .build();
    let mut url = url.to_string();
    for _ in 0..=MOST_REDIRECTS {
        if !allowed.permits(&url) {
            bail!("that video is not on a stock service's own file host");
        }
        // The error is not passed on: it quotes the address, which may hold a signature.
        let response = match agent.get(&url).call() {
            Ok(response) => response,
            Err(ureq::Error::Status(status, _)) => bail!("the file host answered {status}"),
            Err(ureq::Error::Transport(transport)) => bail!("the file host could not be reached ({})", transport.kind()),
        };
        if (300..400).contains(&response.status()) {
            url = response.header("location").unwrap_or_default().to_string();
            continue;
        }
        if response.status() != 200 || response.content_type() != "video/mp4" {
            bail!("that is not an MP4 video");
        }
        let said: Option<u64> = response.header("content-length").and_then(|length| length.parse().ok());
        if said.is_some_and(|length| length > MOST_BYTES) {
            bail!("that video is too big");
        }
        let mut reader = response.into_reader().take(MOST_BYTES + 1);
        let mut file = std::fs::File::create(part)?;
        let mut buffer = vec![0u8; 256 * 1024];
        let mut total = 0u64;
        loop {
            if cancel.is_cancelled() {
                return Err(Problem::cancelled().into());
            }
            let count = reader.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            total += count as u64;
            if total > MOST_BYTES {
                bail!("that video is too big");
            }
            file.write_all(&buffer[..count])?;
        }
        if said.is_some_and(|length| length != total) {
            bail!("the download stopped part-way");
        }
        file.flush()?;
        return Ok(());
    }
    bail!("the file host sent the download on too many times")
}

/// The file must begin as an MP4 does, so that nothing else is handed to ffmpeg's readers, and probe as a video.
fn check(path: &Path) -> Result<media::Probe> {
    let mut start = [0u8; 12];
    std::fs::File::open(path)?.read_exact(&mut start)?;
    if &start[4..8] != b"ftyp" {
        bail!("that is not an MP4 video");
    }
    let probe = media::probe(path)?;
    let side = 1..=MOST_SIDE;
    if !probe.has_video || !side.contains(&probe.width) || !side.contains(&probe.height) || !(probe.duration > 0.0 && probe.duration <= MOST_SECONDS) || !(probe.fps >= 1.0 && probe.fps <= 240.0) {
        bail!("that video cannot be used");
    }
    Ok(probe)
}
