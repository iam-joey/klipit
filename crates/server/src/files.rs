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

/// The real file for `requested`, when it is a file of a kind that is shown inside one of `roots`.
pub fn resolve(requested: &str, roots: &[PathBuf]) -> Result<PathBuf, Problem> {
    let refuse = || Problem::new(Code::NotFound, "That file is not one the app shows.");
    let path = Path::new(requested);
    if requested.contains('\0') || !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
        return Err(refuse());
    }
    // Links are followed before the check, so that one inside a folder that leads outside it does not get through.
    let real = path.canonicalize().map_err(|_| refuse())?;
    if !real.is_file() || content_type(&real).is_none() {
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
    let path = match resolve(&query.path, &roots) {
        Ok(path) => path,
        Err(problem) => return problem_response(&problem),
    };
    match send(&path, &headers, query.download.as_deref().is_some_and(|value| value != "0" && !value.is_empty())).await {
        Ok(response) => response,
        Err(error) => problem_response(&Problem::new(Code::NotFound, "That file could not be read.").detail(error.to_string())),
    }
}

async fn send(path: &Path, headers: &HeaderMap, download: bool) -> std::io::Result<Response> {
    let mut file = tokio::fs::File::open(path).await?;
    let len = file.metadata().await?.len();
    let kind = content_type(path).unwrap_or("application/octet-stream");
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
    let plain: String = name.chars().map(|c| if c.is_ascii() && !c.is_control() && c != '"' && c != '\\' { c } else { '_' }).collect();
    let mut encoded = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    HeaderValue::from_str(&format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{encoded}")).unwrap_or_else(|_| HeaderValue::from_static("attachment"))
}
