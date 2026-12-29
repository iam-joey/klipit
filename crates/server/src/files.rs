//! `GET /api/file?path=<abs path>`: a file the app made, to the browser. This replaces the desktop's asset protocol.
//!
//! Only files inside the app's own folders are served (the work folder of each video, the export folders, the uploads, the
//! studio's pictures), only the kinds of file a screen shows (video, sound, picture), and only after the path is resolved: a `..`,
//! or a link that leads out of a folder, is refused. Videos are served in ranges, so that the player can seek.

use std::io::SeekFrom;
use std::path::{Component, Path, PathBuf};

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use clipkit_engine::problem::{Code, Problem};
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use crate::{problem_response, AppState};

/// The kinds of file a screen shows, and what they are called on the wire. (No SVG: a picture that can carry a script is not a picture.)
pub fn content_type(path: &Path) -> Option<&'static str> {
    clipkit_engine::objects::media_type(path)
}

/// What a download is called on the wire: the kinds a screen shows, and the zip of "Send report" (served for download only; it is not an upload kind).
fn served_type(path: &Path) -> Option<&'static str> {
    content_type(path).or_else(|| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip")).then_some("application/zip"))
}

/// The real file for `requested`, when it is a file of a kind that is shown inside one of `roots`.
pub fn resolve(requested: &str, roots: &[PathBuf]) -> Result<PathBuf, Problem> {
    let refuse = || Problem::new(Code::NotFound, "That file is not one the app shows.");
    let path = Path::new(requested);
    if requested.contains('\0') || !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
        return Err(refuse());
    }
    // Links are followed before the check, so that one inside a folder that leads outside it does not get through.
    let real = path.canonicalize().map_err(|_| refuse())?;
    if !real.is_file() || served_type(&real).is_none() {
        return Err(refuse());
    }
    // Cloud: whatever the folders are, nothing outside the person's own home folder is served.
    if clipkit_engine::mode::is_cloud() && clipkit_engine::mode::confine(&real).is_err() {
        return Err(refuse());
    }
    let inside = roots.iter().filter_map(|root| root.canonicalize().ok()).any(|root| real.starts_with(&root));
    if inside {
        Ok(real)
    } else {
        Err(refuse())
    }
}

/// The path `requested` names when it is a file of a shown kind inside one of `roots`, whether or not it is on the disk now (a file that
/// object storage keeps only in the bucket is not). Nothing is read; the same refusals as [`resolve`], with links followed as far as the
/// path exists.
fn resolve_stored(requested: &str, roots: &[PathBuf]) -> Option<PathBuf> {
    let path = Path::new(requested);
    if requested.contains('\0') || !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) || served_type(path).is_none() {
        return None;
    }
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
    if clipkit_engine::mode::is_cloud() && clipkit_engine::mode::confine(&full).is_err() {
        return None;
    }
    roots.iter().filter_map(|root| root.canonicalize().ok()).any(|root| full.starts_with(&root)).then_some(full)
}

/// `bytes=a-b`, `bytes=a-` or `bytes=-n` of a file of `len` bytes: the first and last byte to send. `Err` is not satisfiable.
/// (Only the first range of a list is served.)
pub fn parse_range(header: &str, len: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(spec) = header.trim().strip_prefix("bytes=") else { return Ok(None) };
    let first = spec.split(',').next().unwrap_or_default().trim();
    let Some((from, to)) = first.split_once('-') else { return Ok(None) };
    let (start, end) = match (from.trim(), to.trim()) {
        ("", "") => return Ok(None),
        ("", suffix) => {
            let n: u64 = suffix.parse().map_err(|_| ())?;
            if n == 0 {
                return Err(());
            }
            (len.saturating_sub(n), len.saturating_sub(1))
        }
        (from, "") => (from.parse().map_err(|_| ())?, len.saturating_sub(1)),
        (from, to) => (from.parse().map_err(|_| ())?, to.parse::<u64>().map_err(|_| ())?.min(len.saturating_sub(1))),
    };
    if len == 0 || start >= len || start > end {
        return Err(());
    }
    Ok(Some((start, end)))
}

#[derive(Deserialize)]
pub struct FileQuery {
    path: String,
    /// `1`: ask the browser to save the file instead of showing it.
    download: Option<String>,
}

pub async fn serve(State(state): State<AppState>, Query(query): Query<FileQuery>, headers: HeaderMap) -> Response {
    let roots = (state.roots)();
    let download = query.download.as_deref().is_some_and(|value| value != "0" && !value.is_empty());
    // Object storage: a file the bucket has is not sent through this server; the browser is sent to the bucket for it, with a link that
    // is good for a while and that carries the download name when asked (Range requests then go straight to the bucket).
    if clipkit_engine::objects::active().is_some() {
        let found = tokio::task::spawn_blocking({
            let (requested, roots) = (query.path.clone(), roots.clone());
            move || {
                let path = resolve_stored(&requested, &roots)?;
                let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
                clipkit_engine::objects::redirect_url(&path, name.as_deref().filter(|_| download))
            }
        })
        .await
        .ok()
        .flatten();
        if let Some(url) = found {
            return redirect_response(&url);
        }
    }
    let path = match resolve(&query.path, &roots) {
        Ok(path) => path,
        Err(problem) => return problem_response(&problem),
    };
    match send(&path, &headers, download).await {
        Ok(response) => response,
        Err(error) => problem_response(&Problem::new(Code::NotFound, "That file could not be read.").detail(error.to_string())),
    }
}

/// 302 to the bucket. Never kept by a cache: the link ends.
fn redirect_response(url: &str) -> Response {
    let mut response = Response::builder().status(StatusCode::FOUND).header(header::CACHE_CONTROL, "no-store").header(header::REFERRER_POLICY, "no-referrer").header("X-Content-Type-Options", "nosniff");
    match HeaderValue::from_str(url) {
        Ok(location) => response = response.header(header::LOCATION, location),
        Err(_) => return problem_response(&Problem::new(Code::NotFound, "That file could not be read.")),
    }
    response.body(Body::empty()).expect("a response")
}

async fn send(path: &Path, headers: &HeaderMap, download: bool) -> std::io::Result<Response> {
    let mut file = tokio::fs::File::open(path).await?;
    let len = file.metadata().await?.len();
    let kind = served_type(path).unwrap_or("application/octet-stream");
    let range = headers.get(header::RANGE).and_then(|value| value.to_str().ok()).map(|value| parse_range(value, len));
    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, kind)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "no-cache")
        .header("X-Content-Type-Options", "nosniff");
    if download {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
        response = response.header(header::CONTENT_DISPOSITION, disposition(&name));
    }
    let (status, start, count) = match range {
        Some(Err(())) => {
            return Ok(Response::builder().status(StatusCode::RANGE_NOT_SATISFIABLE).header(header::CONTENT_RANGE, format!("bytes */{len}")).body(Body::empty()).expect("a response"));
        }
        Some(Ok(Some((start, end)))) => {
            response = response.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
            (StatusCode::PARTIAL_CONTENT, start, end - start + 1)
        }
        _ => (StatusCode::OK, 0, len),
    };
    if start > 0 {
        file.seek(SeekFrom::Start(start)).await?;
    }
    let body = Body::from_stream(ReaderStream::new(file.take(count)));
    Ok(response.status(status).header(header::CONTENT_LENGTH, count).body(body).expect("a response"))
}

/// `attachment; filename="name"` with the name safe to put in a header, and the exact one for browsers that read `filename*`.
fn disposition(name: &str) -> HeaderValue {
    HeaderValue::from_str(&clipkit_engine::objects::content_disposition(name)).unwrap_or_else(|_| HeaderValue::from_static("attachment"))
}
