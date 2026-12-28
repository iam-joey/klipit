//! Object storage: where videos live in Clipkit Cloud instead of the server's disk.
//!
//! One small [`ObjectStore`] trait (put, get, presigned link, delete, list) with two ways to run:
//!
//! * `CLIPKIT_STORAGE` unset or `local`: nothing here is active. Files stay on the disk exactly as before (desktop, self-hosted).
//! * `CLIPKIT_STORAGE=s3`: any S3-compatible service ([`s3::S3Store`]: Cloudflare R2, Backblaze B2, AWS S3, MinIO).
//!
//! With `s3` the engine still reads and writes its files in the home folder (every tool it runs wants a file), but the home folder
//! becomes a cache of the bucket: [`sync`] copies a video's finished files to the bucket when a job ends, removes the big source
//! files from the disk, brings them back when a job needs them again, answers `/api/file` with a link to the bucket, keeps the cache
//! under a size cap and deletes sources after a while. See `docs/cloud-foundation.md`, "Storage".
//!
//! Keys: `[CLIPKIT_S3_PREFIX/]<home id>/<path of the file inside the home folder>`. The home id is `CLIPKIT_STORAGE_PREFIX` (Clipkit
//! Cloud's gateway sets `users/<user id>` for every worker) or, when that is not set, a random id kept in `<home>/.storage-id`.
//! The keys are only ever made from this process's own home, so one home cannot name another's objects.

pub mod fs;
mod index;
pub mod s3;
pub mod sync;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, Result};

use crate::paths;
use crate::problem::{Code, Problem};

pub use sync::{
    after_job, before_job, cleanup, ensure_path, forget_video, holds_sources, redirect_url, start_maintenance, store_upload, Policy, Report,
};

/// One stored object, as a listing shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectInfo {
    pub key: String,
    pub size: u64,
}

/// What a service of objects must do. Keys are full keys (prefix included); the caller makes them.
pub trait ObjectStore: Send + Sync {
    /// Stores the file at `file` under `key` (a big file is sent in parts, read from the disk as it goes).
    fn put(&self, key: &str, file: &Path) -> Result<()>;
    /// Downloads `key` into `dest` (written whole or not at all). Returns its size.
    fn get(&self, key: &str, dest: &Path) -> Result<u64>;
    /// A link anyone who has it can read the object from until `ttl` is over. With `download_name` the browser saves it under that name.
    fn presigned_get(&self, key: &str, ttl: Duration, download_name: Option<&str>) -> Result<String>;
    /// Removes the object; one that is not there is not an error.
    fn delete(&self, key: &str) -> Result<()>;
    /// Every object whose key starts with `prefix`.
    fn list(&self, prefix: &str) -> Result<Vec<ObjectInfo>>;
}

/// The kinds of file that go to the bucket, and what they are called on the wire.
pub fn media_type(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "mp3" => "audio/mpeg",
        "m4a" | "aac" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => return None,
    })
}

/// `attachment; filename="name"` with the name safe to put in a header, and the exact one for browsers that read `filename*`.
pub fn content_disposition(name: &str) -> String {
    let plain: String = name.chars().map(|c| if c.is_ascii() && !c.is_control() && c != '"' && c != '\\' { c } else { '_' }).collect();
    let mut encoded = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{encoded}")
}

// ---- settings ----

/// Where the bucket is and how to sign in to it. The keys are never shown: `Debug` hides them.
#[derive(Clone, PartialEq, Eq)]
pub struct S3Config {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    /// A folder inside the bucket every key goes in (`CLIPKIT_S3_PREFIX`), without slashes at the ends. May be empty.
    pub prefix: String,
    /// `https://endpoint/bucket/key` instead of `https://bucket.endpoint/key` (MinIO).
    pub path_style: bool,
}

impl std::fmt::Debug for S3Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("S3Config")
            .field("endpoint", &self.endpoint)
            .field("region", &self.region)
            .field("bucket", &self.bucket)
            .field("prefix", &self.prefix)
            .field("path_style", &self.path_style)
            .field("access_key_id", &"<hidden>")
            .field("secret_access_key", &"<hidden>")
            .finish()
    }
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|value| value.trim().to_string()).filter(|value| !value.is_empty())
}

fn flag(value: &str) -> bool {
    matches!(value.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")
}

fn misconfigured(what: impl Into<String>) -> Problem {
    Problem::new(Code::BadInput, what).fix("Set the CLIPKIT_S3_* variables (see docs/cloud-foundation.md, Storage), or CLIPKIT_STORAGE=local.")
}

/// The settings from the environment: `None` for local files; an error when `s3` is asked for and something is missing (the server then
/// refuses to start, rather than quietly keeping videos on its disk).
pub fn config_from_env() -> Result<Option<S3Config>, Problem> {
    match env("CLIPKIT_STORAGE").map(|value| value.to_ascii_lowercase()).as_deref() {
        None | Some("local") => return Ok(None),
        Some("s3") => {}
        Some(other) => return Err(misconfigured(format!("CLIPKIT_STORAGE={other} is not a kind of storage (local or s3)."))),
    }
    let need = |name: &str| env(name).ok_or_else(|| misconfigured(format!("CLIPKIT_STORAGE=s3 needs {name}.")));
    let endpoint = need("CLIPKIT_S3_ENDPOINT")?;
    if !(endpoint.starts_with("https://") || endpoint.starts_with("http://")) {
        return Err(misconfigured("CLIPKIT_S3_ENDPOINT must start with https:// (or http:// for a local MinIO)."));
    }
    Ok(Some(S3Config {
        endpoint,
        region: env("CLIPKIT_S3_REGION").unwrap_or_else(|| "auto".into()),
        bucket: need("CLIPKIT_S3_BUCKET")?,
        access_key_id: need("CLIPKIT_S3_ACCESS_KEY_ID")?,
        secret_access_key: need("CLIPKIT_S3_SECRET_ACCESS_KEY")?,
        prefix: clean_prefix(&env("CLIPKIT_S3_PREFIX").unwrap_or_default()),
        path_style: env("CLIPKIT_S3_PATH_STYLE").is_some_and(|value| flag(&value)),
    }))
}

/// A prefix made of plain path pieces only (letters, digits, `- _ .`), joined with `/`, no empty or `..` piece.
pub fn clean_prefix(text: &str) -> String {
    text.split('/')
        .map(|piece| piece.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')).collect::<String>())
        .filter(|piece| !piece.is_empty() && piece != "." && piece != "..")
        .collect::<Vec<_>>()
        .join("/")
}

/// Checked when the server starts: is `CLIPKIT_STORAGE` set so that it can work?
pub fn check_config() -> Result<(), Problem> {
    config_from_env().map(|_| ())
}

/// This home folder's id in the bucket: `CLIPKIT_STORAGE_PREFIX` when set, otherwise a random one kept with the home (`.storage-id`).
pub fn home_id(home: &Path) -> Result<String> {
    if let Some(id) = env("CLIPKIT_STORAGE_PREFIX").map(|value| clean_prefix(&value)).filter(|value| !value.is_empty()) {
        return Ok(id);
    }
    let file = home.join(".storage-id");
    if let Ok(text) = std::fs::read_to_string(&file) {
        let id = clean_prefix(&text);
        if !id.is_empty() {
            return Ok(id);
        }
    }
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).map_err(|error| anyhow!("no random numbers: {error}"))?;
    let id = format!("h-{}", bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>());
    std::fs::create_dir_all(home)?;
    paths::write_atomic(&file, &id)?;
    Ok(id)
}

// ---- the active storage ----

/// Storage with a bucket and the policy for this home folder.
pub struct Objects {
    pub(crate) store: Arc<dyn ObjectStore>,
    /// Every key starts with this (the bucket prefix and the home id), no slash at the end.
    pub(crate) prefix: String,
    pub(crate) home: PathBuf,
    pub(crate) policy: Policy,
}

impl Objects {
    /// Storage on `store` for the home folder `home`; every key starts with `prefix`.
    pub fn new(store: Arc<dyn ObjectStore>, prefix: impl Into<String>, home: PathBuf, policy: Policy) -> Objects {
        Objects { store, prefix: prefix.into().trim_matches('/').to_string(), home, policy }
    }

    /// The full key of a file named by its path inside the home folder (`videos/<key>/previews/c1.mp4`).
    pub fn key_of(&self, relative: &str) -> String {
        if self.prefix.is_empty() {
            relative.to_string()
        } else {
            format!("{}/{relative}", self.prefix)
        }
    }

    pub fn store(&self) -> &dyn ObjectStore {
        &*self.store
    }

    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    /// The local file for the object with the path `relative` inside the home folder: brought from the bucket when it is not on the disk.
    pub fn get(&self, relative: &str) -> Result<PathBuf> {
        sync::get(self, relative)
    }
}

/// What the current environment makes: kept while the settings do not change, so a test that changes the environment gets its own.
static ACTIVE: Mutex<Option<(String, Option<Arc<Objects>>)>> = Mutex::new(None);

fn fingerprint(home: &Path) -> String {
    [
        "CLIPKIT_STORAGE", "CLIPKIT_S3_ENDPOINT", "CLIPKIT_S3_REGION", "CLIPKIT_S3_BUCKET", "CLIPKIT_S3_ACCESS_KEY_ID", "CLIPKIT_S3_SECRET_ACCESS_KEY",
        "CLIPKIT_S3_PREFIX", "CLIPKIT_S3_PATH_STYLE", "CLIPKIT_STORAGE_PREFIX", "CLIPKIT_KEEP_SOURCES_DAYS", "CLIPKIT_CACHE_GB", "CLIPKIT_URL_TTL",
    ]
    .iter()
    .map(|name| std::env::var(name).unwrap_or_default())
    .chain([home.to_string_lossy().into_owned()])
    .collect::<Vec<_>>()
    .join("\u{1f}")
}

/// The storage in use, or `None` when files stay on the disk (the default). Cheap to ask at every request.
pub fn active() -> Option<Arc<Objects>> {
    // Nothing set: no work at all.
    std::env::var_os("CLIPKIT_STORAGE")?;
    let home = paths::home();
    let finger = fingerprint(&home);
    let mut slot = ACTIVE.lock().unwrap_or_else(|taken| taken.into_inner());
    if let Some((same, objects)) = slot.as_ref() {
        if *same == finger {
            return objects.clone();
        }
    }
    let made = match build(&home) {
        Ok(objects) => objects,
        Err(error) => {
            tracing::error!("object storage is not usable, files stay on the disk: {error:#}");
            None
        }
    };
    *slot = Some((finger, made.clone()));
    made
}

fn build(home: &Path) -> Result<Option<Arc<Objects>>> {
    let Some(config) = config_from_env().map_err(|problem| anyhow!("{}", problem.message))? else { return Ok(None) };
    let store = s3::S3Store::new(&config)?;
    let prefix = [config.prefix.clone(), home_id(home)?].into_iter().filter(|piece| !piece.is_empty()).collect::<Vec<_>>().join("/");
    tracing::info!(bucket = config.bucket, endpoint = config.endpoint, prefix, "object storage on");
    Ok(Some(Arc::new(Objects::new(Arc::new(store), prefix, home.to_path_buf(), Policy::from_env()))))
}
