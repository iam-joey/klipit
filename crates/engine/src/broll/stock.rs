//! Searching the stock services (Pexels, Pixabay: `docs/integrations/broll.md`) and ranking what they find for the
//! frame of a video. A search answer is kept for a day, which Pixabay requires.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::fetch::{Allowed, MOST_BYTES};
use crate::model::untrusted;
use crate::problem::{Code, Problem};

const KEPT: Duration = Duration::from_secs(24 * 60 * 60);
/// The keys, for the machine that runs the step (operator keys, never a person's).
pub const PEXELS_KEY: &str = "CLIPKIT_PEXELS_KEY";
pub const PIXABAY_KEY: &str = "CLIPKIT_PIXABAY_KEY";

/// One size of a found video.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct File {
    pub url: String,
    pub width: u32,
    pub height: u32,
    /// Bytes, 0 when the service does not say.
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Found {
    /// "pexels" or "pixabay".
    pub source: String,
    pub id: u64,
    /// The video's page on the service and who made it, for the credit.
    pub page: String,
    pub author: String,
    pub duration: f64,
    /// What the service says is in it.
    pub words: String,
    pub files: Vec<File>,
}

pub trait Stock {
    /// "pexels" or "pixabay".
    fn name(&self) -> &'static str;
    /// Videos for `query`, most relevant first, for a `frame` of this width and height.
    fn search(&self, query: &str, frame: (u32, u32)) -> Result<Vec<Found>>;
}

pub struct Pexels {
    pub key: String,
    pub base: String,
}

pub struct Pixabay {
    pub key: String,
    pub base: String,
}

/// The services that have a key on this machine.
pub fn from_env() -> Vec<Box<dyn Stock>> {
    let key = |name: &str| std::env::var(name).ok().map(|key| key.trim().to_string()).filter(|key| !key.is_empty());
    let mut stocks: Vec<Box<dyn Stock>> = Vec::new();
    if let Some(key) = key(PEXELS_KEY) {
        stocks.push(Box::new(Pexels { key, base: "https://api.pexels.com".into() }));
    }
    if let Some(key) = key(PIXABAY_KEY) {
        stocks.push(Box::new(Pixabay { key, base: "https://pixabay.com".into() }));
    }
    stocks
}

/// Sends a search. The library's error is not passed on: it quotes the address, which holds Pixabay's key.
fn ask(service: &str, request: ureq::Request) -> Result<Value> {
    match request.timeout(Duration::from_secs(30)).call() {
        Ok(response) => response.into_json().map_err(|_| Problem::new(Code::BadReply, format!("{service} sent an answer that could not be read.")).into()),
        Err(error) => {
            let (code, said, detail) = match error {
                ureq::Error::Status(429, _) => (Code::Busy, "is being asked too much", "HTTP 429".to_string()),
                ureq::Error::Status(status @ (401 | 403), _) => (Code::KeyRefused, "refused the key", format!("HTTP {status}")),
                ureq::Error::Status(status, _) => (Code::ServiceDown, "could not be searched", format!("HTTP {status}")),
                ureq::Error::Transport(transport) => (Code::ServiceDown, "could not be reached", transport.kind().to_string()),
            };
            Err(Problem::new(code, format!("{service} {said}.")).detail(detail).into())
        }
    }
}

/// Text of a reply, as far as it is kept: seen characters only, and not long.
fn text(value: &Value, most: usize) -> String {
    untrusted::visible(value.as_str().unwrap_or_default()).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect()
}

/// The page of a video, only when it is one on the service itself.
fn page(value: &Value, home: &str) -> String {
    Some(text(value, 300)).filter(|url| url.starts_with(home)).unwrap_or_default()
}

fn file(value: &Value, url: &str) -> Option<File> {
    let side = |name: &str| value[name].as_u64().and_then(|side| u32::try_from(side).ok()).filter(|side| *side > 0);
    let url = value[url].as_str().filter(|url| !url.is_empty())?.to_string();
    Some(File { url, width: side("width")?, height: side("height")?, size: value["size"].as_u64().unwrap_or(0) })
}

fn orientation((width, height): (u32, u32)) -> &'static str {
    match width.cmp(&height) {
        std::cmp::Ordering::Less => "portrait",
        std::cmp::Ordering::Greater => "landscape",
        std::cmp::Ordering::Equal => "square",
    }
}

impl Stock for Pexels {
    fn name(&self) -> &'static str {
        "pexels"
    }

    fn search(&self, query: &str, frame: (u32, u32)) -> Result<Vec<Found>> {
        let request = ureq::get(&format!("{}/v1/videos/search", self.base)).set("Authorization", &self.key).query("query", query).query("orientation", orientation(frame)).query("per_page", "15");
        let reply = ask("Pexels", request)?;
        let videos = reply["videos"].as_array().into_iter().flatten();
        Ok(videos
            .filter_map(|video| {
                let page = page(&video["url"], "https://www.pexels.com/");
                Some(Found {
                    source: self.name().into(),
                    id: video["id"].as_u64()?,
                    // The page's address is the only description Pexels gives of a video.
                    words: page.trim_start_matches("https://www.pexels.com/video/").replace(['-', '/'], " "),
                    page,
                    author: text(&video["user"]["name"], 80),
                    duration: video["duration"].as_f64()?,
                    files: video["video_files"].as_array()?.iter().filter(|one| one["file_type"] == "video/mp4").filter_map(|one| file(one, "link")).collect(),
                })
            })
            .collect())
    }
}

impl Stock for Pixabay {
    fn name(&self) -> &'static str {
        "pixabay"
    }

    /// Pixabay cannot be asked for an orientation.
    fn search(&self, query: &str, _frame: (u32, u32)) -> Result<Vec<Found>> {
        let request = ureq::get(&format!("{}/api/videos/", self.base)).query("key", &self.key).query("q", query).query("safesearch", "true").query("per_page", "20");
        let reply = ask("Pixabay", request)?;
        let hits = reply["hits"].as_array().into_iter().flatten();
        Ok(hits
            .filter_map(|hit| {
                Some(Found {
                    source: self.name().into(),
                    id: hit["id"].as_u64()?,
                    page: page(&hit["pageURL"], "https://pixabay.com/"),
                    author: text(&hit["user"], 80),
                    duration: hit["duration"].as_f64()?,
                    words: text(&hit["tags"], 300),
                    files: ["large", "medium", "small", "tiny"].iter().filter_map(|size| file(&hit["videos"][size], "url")).collect(),
                })
            })
            .collect())
    }
}

/// [`Stock::search`], answered from `cache` when the same was asked in the last day.
pub fn search(stock: &dyn Stock, query: &str, frame: (u32, u32), cache: &Path) -> Result<Vec<Found>> {
    let name: String = Sha256::digest(format!("{} {query}", orientation(frame)).as_bytes()).iter().take(16).map(|byte| format!("{byte:02x}")).collect();
    let kept = cache.join(format!("{}-{name}.json", stock.name()));
    let fresh = kept.metadata().and_then(|meta| meta.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age < KEPT));
    if let Some(found) = fresh.then(|| std::fs::read(&kept).ok()).flatten().and_then(|bytes| serde_json::from_slice(&bytes).ok()) {
        return Ok(found);
    }
    let found = stock.search(query, frame)?;
    // The cache is a help: a search whose answer cannot be kept still has its answer.
    if std::fs::create_dir_all(cache).is_ok() {
        let _ = std::fs::write(&kept, serde_json::to_vec(&found)?);
    }
    Ok(found)
}

/// The size of a video to take for a `frame` it must fill: the smallest that is hardly enlarged, else the one enlarged
/// least. Nothing that would be blown up more than twice, or is too big to download, or is elsewhere.
pub fn pick_file<'a>(found: &'a Found, frame: (u32, u32), allowed: &Allowed) -> Option<&'a File> {
    let enlarged = |file: &File| (f64::from(frame.0) / f64::from(file.width)).max(f64::from(frame.1) / f64::from(file.height));
    let area = |file: &File| u64::from(file.width) * u64::from(file.height);
    let usable = || found.files.iter().filter(|file| file.size <= MOST_BYTES && allowed.permits(&file.url) && enlarged(file) <= 2.0);
    usable().filter(|file| enlarged(file) <= 1.25).min_by_key(|file| area(file)).or_else(|| usable().min_by(|a, b| enlarged(a).total_cmp(&enlarged(b))))
}

/// The videos worth trying for `query`, best first: long enough, with a size to take, not used yet; then by how much of
/// the query the service says is in them, those turned as the frame is before the rest, and the service's own order.
pub fn rank<'a>(found: &'a [Found], query: &str, seconds: f64, frame: (u32, u32), used: &BTreeSet<(String, u64)>, allowed: &Allowed) -> Vec<(&'a Found, &'a File)> {
    let wanted: BTreeSet<&str> = query.split_whitespace().collect();
    let mut ranked: Vec<(i64, &Found, &File)> = found
        .iter()
        .enumerate()
        .filter(|(_, one)| one.duration >= seconds + 0.3 && !used.contains(&(one.source.clone(), one.id)))
        .filter_map(|(place, one)| {
            let file = pick_file(one, frame, allowed)?;
            let said = one.words.to_lowercase();
            let said: BTreeSet<&str> = said.split(|c: char| !c.is_alphanumeric()).collect();
            let score = wanted.intersection(&said).count() as i64 * 10 + i64::from(super::turned(file.width, file.height, frame)) * 8 - place as i64;
            Some((score, one, file))
        })
        .collect();
    ranked.sort_by_key(|(score, _, _)| -score);
    ranked.into_iter().map(|(_, one, file)| (one, file)).collect()
}
