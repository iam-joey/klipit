//! How the home folder and the bucket are kept together (see the module docs of `objects`).
//!
//! The functions at the top (`before_job`, `after_job`, `redirect_url`, ...) do nothing when no bucket is set (`active()` is `None`), so
//! the desktop app and a self-hosted server behave as they always did. The methods of [`Objects`] do the work.

use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};

use super::index::{Index, Kind, Row};
use super::{active, media_type, Objects};
use crate::intake;
use crate::library::now;

/// How the cache, the retention and the links behave. See `docs/cloud-foundation.md`.
#[derive(Debug, Clone)]
pub struct Policy {
    /// Sources (the upload, the downloaded picture and sound) are deleted from the bucket after this long.
    pub keep_sources: Duration,
    /// The most bytes of files that are also in the bucket kept on the disk.
    pub cache_bytes: u64,
    /// How long a link to the bucket works.
    pub url_ttl: Duration,
    /// A file used (shown, fetched, restored) this recently is never removed from the disk.
    pub in_use: Duration,
}

impl Default for Policy {
    fn default() -> Policy {
        Policy { keep_sources: Duration::from_secs(7 * 86400), cache_bytes: 5 * 1_000_000_000, url_ttl: Duration::from_secs(3600), in_use: Duration::from_secs(3600) }
    }
}

impl Policy {
    /// `CLIPKIT_KEEP_SOURCES_DAYS` (7), `CLIPKIT_CACHE_GB` (5), `CLIPKIT_URL_TTL` (seconds, 3600).
    pub fn from_env() -> Policy {
        let number = |name: &str| std::env::var(name).ok().and_then(|value| value.trim().parse::<f64>().ok()).filter(|value| value.is_finite() && *value >= 0.0);
        let base = Policy::default();
        Policy {
            keep_sources: number("CLIPKIT_KEEP_SOURCES_DAYS").map_or(base.keep_sources, |days| Duration::from_secs_f64(days * 86400.0)),
            cache_bytes: number("CLIPKIT_CACHE_GB").map_or(base.cache_bytes, |gb| (gb * 1e9) as u64),
            url_ttl: number("CLIPKIT_URL_TTL").filter(|secs| *secs >= 1.0).map_or(base.url_ttl, Duration::from_secs_f64),
            in_use: base.in_use,
        }
    }
}

/// What a cleanup did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    /// Sources deleted from the bucket because they were kept long enough.
    pub expired: usize,
    /// Local copies removed to keep the cache under its cap (or because a source was idle).
    pub evicted: usize,
    pub freed_bytes: u64,
}

// ---- the pieces of the home folder that go to the bucket ----

/// What kind of file the path (inside the home folder, with `/`) is, or `None` when it never goes to the bucket (records, models,
/// temporary pieces: only media files in the places below do).
pub fn classify(relative: &str) -> Option<Kind> {
    let parts: Vec<&str> = relative.split('/').collect();
    let last = Path::new(parts.last()?);
    media_type(last)?;
    match parts.as_slice() {
        ["uploads", _, ..] => Some(Kind::Source),
        ["videos", key, rest @ ..] if intake::is_key(key) => match rest {
            ["sections", _, ..] => Some(Kind::Source),
            [file] if file.starts_with("audio.") || file.starts_with("speech.") => Some(Kind::Source),
            [folder, _, ..] if matches!(*folder, "previews" | "covers" | "posters") => Some(Kind::Output),
            _ => None,
        },
        ["exports", _, ..] => Some(Kind::Output),
        _ => None,
    }
}

fn mtime_of(meta: &std::fs::Metadata) -> i64 {
    meta.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |since| since.as_secs() as i64)
}

fn walk(folder: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            walk(&entry.path(), out);
        } else if kind.is_file() {
            out.push(entry.path());
        }
    }
}

impl Objects {
    /// The path of `path` inside the home folder (`videos/k/previews/c1.mp4`), when it is inside it: a full path with no `..`; links are
    /// followed as far as the path exists, so one that leads out is not inside. The file need not exist.
    pub fn relative(&self, path: &Path) -> Option<String> {
        if !path.is_absolute() || path.to_string_lossy().contains('\0') || path.components().any(|part| part == Component::ParentDir) {
            return None;
        }
        let home = self.home.canonicalize().ok()?;
        let mut existing = path.to_path_buf();
        let mut rest = Vec::new();
        let real = loop {
            match existing.canonicalize() {
                Ok(real) => break real,
                Err(_) => {
                    rest.push(existing.file_name()?.to_os_string());
                    if !existing.pop() {
                        return None;
                    }
                }
            }
        };
        let full = rest.iter().rev().fold(real, |path, name| path.join(name));
        let inside = full.strip_prefix(&home).ok()?;
        let mut pieces = Vec::new();
        for part in inside.components() {
            match part {
                Component::Normal(name) => pieces.push(name.to_str()?.to_string()),
                _ => return None,
            }
        }
        (!pieces.is_empty()).then(|| pieces.join("/"))
    }

    fn local(&self, relative: &str) -> Result<PathBuf> {
        if relative.is_empty() || relative.split('/').any(|piece| piece.is_empty() || piece == "." || piece == "..") {
            bail!("not a path inside the home folder");
        }
        Ok(self.home.join(relative))
    }

    fn index(&self) -> Result<Index> {
        Index::open(&self.home)
    }

    /// Stores the file in the bucket unless the bucket already has it as it is. Returns whether it was sent.
    fn store_file(&self, index: &Index, relative: &str, kind: Kind) -> Result<bool> {
        let path = self.local(relative)?;
        let meta = path.symlink_metadata()?;
        if !meta.is_file() {
            bail!("{relative} is not a file");
        }
        let (size, mtime) = (meta.len(), mtime_of(&meta));
        if index.get(relative)?.is_some_and(|row| row.size == size && row.mtime == mtime) {
            return Ok(false);
        }
        self.store.put(&self.key_of(relative), &path)?;
        // A file that changed while it was sent is not recorded: it goes again next time.
        let after = path.symlink_metadata()?;
        if after.len() != size || mtime_of(&after) != mtime {
            bail!("{relative} changed while it was being stored");
        }
        let at = now();
        index.put(&Row { path: relative.to_string(), size, mtime, kind, stored_at: at, last_access: at })?;
        tracing::info!(path = relative, bytes = size, "stored in the bucket");
        Ok(true)
    }

    /// The upload a person just made: stored at once, so that a crash or a restart loses nothing.
    pub fn store_upload(&self, path: &Path) -> Result<()> {
        let relative = self.relative(path).ok_or_else(|| anyhow!("not a file of this home"))?;
        let kind = classify(&relative).ok_or_else(|| anyhow!("not a file that is stored"))?;
        self.store_file(&self.index()?, &relative, kind).map(|_| ())
    }

    /// The paths (inside the home folder) of the files a video keeps in the bucket: its own folder, and the upload it was made from.
    fn video_files(&self, key: &str) -> Vec<String> {
        let mut found = Vec::new();
        let folder = self.home.join("videos").join(key);
        let mut files = Vec::new();
        walk(&folder, &mut files);
        found.extend(files.iter().filter_map(|file| self.relative(file)));
        found.extend(self.origin_of(key));
        found.retain(|relative| classify(relative).is_some());
        found.sort();
        found.dedup();
        found
    }

    /// The path of the upload a video came from, inside the home folder.
    fn origin_of(&self, key: &str) -> Option<String> {
        let manifest: serde_json::Value = crate::paths::read_json(&self.home.join("videos").join(key).join("video.json"))?;
        let origin = manifest.get("info")?.get("origin")?.as_str()?;
        self.relative(Path::new(origin)).filter(|relative| relative.starts_with("uploads/"))
    }

    /// A job on the video ended: its files that are not in the bucket (or changed) are stored, and the big sources are removed from the
    /// disk. A file that could not be stored stays where it is.
    pub fn offload_video(&self, key: &str) -> Result<usize> {
        let index = self.index()?;
        let mut sent = 0;
        let mut failed = None;
        let mut candidates: Vec<String> = self.video_files(key);
        // Finished clips of every video are in `exports`.
        let mut exported = Vec::new();
        walk(&self.home.join("exports"), &mut exported);
        candidates.extend(exported.iter().filter_map(|file| self.relative(file)).filter(|relative| classify(relative).is_some()));
        // What is only in the bucket now (a source removed earlier) has nothing to send.
        candidates.retain(|relative| self.local(relative).is_ok_and(|path| path.symlink_metadata().is_ok()));
        for relative in &candidates {
            let kind = classify(relative).unwrap_or(Kind::Output);
            match self.store_file(&index, relative, kind) {
                Ok(true) => sent += 1,
                Ok(false) => {}
                Err(error) => {
                    tracing::warn!(path = relative, "could not store a file in the bucket: {error:#}");
                    failed.get_or_insert(error);
                }
            }
        }
        for relative in &candidates {
            if classify(relative) == Some(Kind::Source) {
                self.drop_local(&index, relative);
            }
        }
        match failed {
            Some(error) => Err(error),
            None => Ok(sent),
        }
    }

    /// Removes the local copy of a file when the bucket has it exactly as it is. Returns the bytes freed.
    fn drop_local(&self, index: &Index, relative: &str) -> u64 {
        let (Ok(path), Ok(Some(row))) = (self.local(relative), index.get(relative)) else { return 0 };
        let Ok(meta) = path.symlink_metadata() else { return 0 };
        if meta.is_file() && meta.len() == row.size && mtime_of(&meta) == row.mtime && std::fs::remove_file(&path).is_ok() {
            return row.size;
        }
        0
    }

    /// The local file for `relative`: brought from the bucket (into its own place in the home folder) when it is not on the disk.
    pub fn fetch(&self, relative: &str) -> Result<PathBuf> {
        let path = self.local(relative)?;
        let index = self.index()?;
        if path.is_file() {
            index.touch(relative, now())?;
            return Ok(path);
        }
        let size = self.store.get(&self.key_of(relative), &path)?;
        let meta = path.metadata()?;
        let at = now();
        match index.get(relative)? {
            Some(_) => index.fetched(relative, mtime_of(&meta), at)?,
            // The bucket had it but the index did not (the index was lost): known again.
            None => {
                let kind = classify(relative).unwrap_or(Kind::Output);
                index.put(&Row { path: relative.to_string(), size, mtime: mtime_of(&meta), kind, stored_at: at, last_access: at })?;
            }
        }
        tracing::info!(path = relative, bytes = size, "fetched from the bucket");
        Ok(path)
    }

    /// Brings back what a video's next job or screen reads and the disk no longer has: everything the bucket holds for it, and its upload.
    pub fn restore_video(&self, key: &str) -> Result<usize> {
        let index = self.index()?;
        let mut wanted: Vec<String> = index.under(&format!("videos/{key}/"))?.into_iter().map(|row| row.path).collect();
        wanted.extend(self.origin_of(key));
        wanted.sort();
        wanted.dedup();
        let mut fetched = 0;
        for relative in wanted {
            let had = self.local(&relative)?.is_file();
            self.fetch(&relative)?;
            fetched += usize::from(!had);
        }
        Ok(fetched)
    }

    /// The address to send a browser to for the file at `path`, when the bucket has it as the disk does (or the disk no longer has it).
    pub fn redirect_for(&self, path: &Path, download_name: Option<&str>) -> Option<String> {
        let relative = self.relative(path)?;
        classify(&relative)?;
        let index = self.index().ok()?;
        let row = index.get(&relative).ok()??;
        if let Ok(meta) = self.local(&relative).ok()?.symlink_metadata() {
            // A file on the disk that is not what was stored (made again since) is the one to show.
            if !meta.is_file() || meta.len() != row.size || mtime_of(&meta) != row.mtime {
                return None;
            }
        }
        let url = self.store.presigned_get(&self.key_of(&relative), self.policy.url_ttl, download_name).ok()?;
        let _ = index.touch(&relative, now());
        Some(url)
    }

    /// Deletes a video's objects from the bucket (and its index rows and the upload it came from).
    pub fn forget_video(&self, key: &str) -> Result<usize> {
        let index = self.index()?;
        let folder = format!("videos/{key}/");
        let mut keys: Vec<String> = self.store.list(&self.key_of(&folder))?.into_iter().map(|item| item.key).collect();
        let mut rows: Vec<String> = index.under(&folder)?.into_iter().map(|row| row.path).collect();
        if let Some(origin) = self.origin_of(key) {
            keys.push(self.key_of(&origin));
            rows.push(origin.clone());
            if let Ok(local) = self.local(&origin) {
                let _ = std::fs::remove_file(local);
            }
        }
        keys.sort();
        keys.dedup();
        for key in &keys {
            self.store.delete(key)?;
        }
        for row in rows {
            index.remove(&row)?;
        }
        Ok(keys.len())
    }

    /// Deletes sources kept longer than the policy says, then keeps the cache under its cap.
    pub fn cleanup_at(&self, at: i64) -> Result<Report> {
        let index = self.index()?;
        let mut report = Report::default();
        let keep = self.policy.keep_sources.as_secs() as i64;
        let idle = at - self.policy.in_use.as_secs() as i64;
        for row in index.all()? {
            if row.kind != Kind::Source {
                continue;
            }
            if row.stored_at + keep < at {
                self.store.delete(&self.key_of(&row.path))?;
                index.remove(&row.path)?;
                report.expired += 1;
                if row.last_access < idle {
                    if let Ok(path) = self.local(&row.path) {
                        if std::fs::remove_file(path).is_ok() {
                            report.freed_bytes += row.size;
                        }
                    }
                }
            } else if row.last_access < idle {
                // A source nobody used for a while goes from the disk (it is in the bucket).
                let freed = self.drop_local(&index, &row.path);
                if freed > 0 {
                    report.evicted += 1;
                    report.freed_bytes += freed;
                }
            }
        }
        let (evicted, freed) = self.evict_at(at, None)?;
        report.evicted += evicted;
        report.freed_bytes += freed;
        Ok(report)
    }

    /// Removes local copies, the least recently used first, until the files that are also in the bucket take no more than the cap. A file
    /// used within the last `in_use` seconds, one that changed since it was stored, and any of video `protect` stay.
    pub fn evict_at(&self, at: i64, protect: Option<&str>) -> Result<(usize, u64)> {
        let index = self.index()?;
        let recent = at - self.policy.in_use.as_secs() as i64;
        let mut local: Vec<Row> = index
            .all()?
            .into_iter()
            .filter(|row| self.local(&row.path).ok().and_then(|path| path.symlink_metadata().ok()).is_some_and(|meta| meta.is_file() && meta.len() == row.size && mtime_of(&meta) == row.mtime))
            .collect();
        let mut total: u64 = local.iter().map(|row| row.size).sum();
        local.sort_by_key(|row| (row.last_access, row.path.clone()));
        let (mut evicted, mut freed) = (0, 0);
        let protected = protect.map(|key| format!("videos/{key}/"));
        for row in local {
            if total <= self.policy.cache_bytes {
                break;
            }
            if row.last_access >= recent || protected.as_ref().is_some_and(|prefix| row.path.starts_with(prefix)) {
                continue;
            }
            let gone = self.drop_local(&index, &row.path);
            if gone > 0 {
                total -= gone;
                evicted += 1;
                freed += gone;
            }
        }
        if evicted > 0 {
            tracing::info!(evicted, freed, "cache trimmed");
        }
        Ok((evicted, freed))
    }
}

pub(super) fn get(objects: &Objects, relative: &str) -> Result<PathBuf> {
    objects.fetch(relative)
}

// ---- what the engine and the server call (no-ops without a bucket) ----

/// Before a job on `video` (or a screen that reads its files): brings back what the disk no longer has.
pub fn before_job(video: Option<&str>) -> Result<()> {
    if let (Some(objects), Some(key)) = (active(), video) {
        objects.restore_video(key)?;
    }
    Ok(())
}

/// A file `input` that a job is pointed at (an upload): brought back from the bucket when it is gone from the disk.
pub fn ensure_path(input: &str) -> Result<()> {
    let Some(objects) = active() else { return Ok(()) };
    let path = Path::new(input.trim());
    if let Some(relative) = objects.relative(path) {
        if classify(&relative).is_some() && !path.exists() && objects.index()?.get(&relative)?.is_some() {
            objects.fetch(&relative)?;
        }
    }
    Ok(())
}

/// A job on `video` ended: its files go to the bucket, the sources leave the disk, the cache is trimmed. Never fails the job.
pub fn after_job(video: &str) {
    let Some(objects) = active() else { return };
    if let Err(error) = objects.offload_video(video) {
        tracing::warn!(video, "storing the video's files failed (they stay on the disk): {error:#}");
    }
    if let Err(error) = objects.evict_at(now(), Some(video)) {
        tracing::warn!("trimming the cache failed: {error:#}");
    }
}

/// An upload just landed: send it to the bucket. (The caller does it off the request.)
pub fn store_upload(path: &Path) {
    let Some(objects) = active() else { return };
    if let Err(error) = objects.store_upload(path) {
        tracing::warn!("storing an upload failed (it stays on the disk): {error:#}");
    }
}

/// The address `GET /api/file` sends the browser to for `path` (already checked to be one of the person's files), when there is one.
pub fn redirect_url(path: &Path, download_name: Option<&str>) -> Option<String> {
    active()?.redirect_for(path, download_name)
}

/// A video is deleted: so are its objects. Fails when the bucket cannot be reached (the video is then not deleted, so it can be again).
pub fn forget_video(key: &str) -> Result<()> {
    if let Some(objects) = active() {
        let removed = objects.forget_video(key)?;
        tracing::info!(video = key, removed, "the video's objects deleted from the bucket");
    }
    Ok(())
}

/// Whether the bucket holds the downloaded picture of the video (so that nothing has to be downloaded from its link again).
pub fn holds_sources(video: &str) -> bool {
    let Some(objects) = active() else { return false };
    objects.index().and_then(|index| index.under(&format!("videos/{video}/sections/"))).is_ok_and(|rows| !rows.is_empty())
}

/// Retention and cache trimming now.
pub fn cleanup() -> Option<Result<Report>> {
    active().map(|objects| objects.cleanup_at(now()))
}

/// Starts the cleanup: once now and then every day. Once per process.
pub fn start_maintenance() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if active().is_none() || STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let home = crate::paths::home();
    let spawned = std::thread::Builder::new().name("storage-cleanup".into()).spawn(move || loop {
        // The home is the one this process started with.
        let _ = &home;
        match cleanup() {
            Some(Ok(report)) => tracing::info!(?report, "storage cleanup done"),
            Some(Err(error)) => tracing::warn!("storage cleanup failed: {error:#}"),
            None => {}
        }
        std::thread::sleep(Duration::from_secs(24 * 3600));
    });
    if let Err(error) = spawned {
        tracing::warn!("could not start the storage cleanup: {error}");
    }
}
