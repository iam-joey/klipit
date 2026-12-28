//! `POST /api/upload`: a video (or a picture, a sound) from the browser, kept in the app's uploads folder. Answers `{ "path": ... }`,
//! which is then what a local file path input takes.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::extract::{Multipart, State};
use axum::response::Response;
use axum::Json;
use clipkit_engine::problem::{Code, Problem};
use serde_json::json;
use tokio::io::AsyncWriteExt;

use crate::{files, problem_response, AppState};

/// A name for the saved file that cannot be anything else than a name: the letters and digits of the upload's own, a number of
/// this run's own in front so that two uploads of the same name are two files, and the kind of file it was.
fn saved_name(original: &str) -> Result<String, Problem> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let base = original.rsplit(['/', '\\']).next().unwrap_or_default();
    let (stem, extension) = base.rsplit_once('.').unwrap_or((base, ""));
    let extension = extension.to_ascii_lowercase();
    if files::content_type(&PathBuf::from(format!("x.{extension}"))).is_none() {
        return Err(Problem::new(Code::BadInput, "That is not a video, sound or picture file.").fix("Upload an MP4, MOV, WebM or MKV video (or a PNG, JPEG or WebP picture).").detail(extension));
    }
    let stem: String = stem.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).take(80).collect();
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    Ok(format!("{nanos:x}-{}-{}.{extension}", COUNT.fetch_add(1, Ordering::Relaxed), if stem.is_empty() { "upload" } else { &stem }))
}

pub async fn upload(State(state): State<AppState>, multipart: Multipart) -> Response {
    match receive(&state.uploads, multipart).await {
        Ok(path) => {
            // Object storage: the upload goes to the bucket in the background (the answer is not held up by it); a job that needs it
            // before then reads the disk, and one that ends sends what is still missing.
            if clipkit_engine::objects::active().is_some() {
                let stored = path.clone();
                tokio::task::spawn_blocking(move || clipkit_engine::objects::store_upload(&stored));
            }
            axum::response::IntoResponse::into_response(Json(json!({ "path": path })))
        }
        Err(problem) => problem_response(&problem),
    }
}

async fn receive(folder: &std::path::Path, mut multipart: Multipart) -> Result<PathBuf, Problem> {
    let bad = |error: &dyn std::fmt::Display| Problem::new(Code::BadInput, "The upload did not arrive whole.").fix("Try uploading again.").detail(error.to_string());
    tokio::fs::create_dir_all(folder).await.map_err(|error| Problem::new(Code::Unexpected, "The uploads folder could not be made.").detail(error.to_string()))?;
    while let Some(mut field) = multipart.next_field().await.map_err(|error| bad(&error))? {
        // The first part that is a file.
        let Some(original) = field.file_name().map(str::to_string) else { continue };
        let path = folder.join(saved_name(&original)?);
        let mut file = tokio::fs::File::create(&path).await.map_err(|error| Problem::new(Code::Unexpected, "The upload could not be saved.").detail(error.to_string()))?;
        let written = async {
            while let Some(chunk) = field.chunk().await.map_err(|error| bad(&error))? {
                file.write_all(&chunk).await.map_err(|error| Problem::new(Code::NoSpace, "The upload could not be saved.").detail(error.to_string()))?;
            }
            file.flush().await.map_err(|error| bad(&error))
        }
        .await;
        if let Err(problem) = written {
            drop(file);
            let _ = tokio::fs::remove_file(&path).await;
            return Err(problem);
        }
        return Ok(path);
    }
    Err(Problem::new(Code::BadInput, "There was no file in the upload.").fix("Send the video as a multipart form file."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_name_is_a_plain_name_of_a_known_kind() {
        let name = saved_name("../../etc/My Talk (1).MP4").unwrap();
        assert!(name.ends_with("-My-Talk--1-.mp4") && !name.contains('/') && !name.contains(".."), "{name}");
        assert_ne!(saved_name("a.mp4").unwrap(), saved_name("a.mp4").unwrap());
        assert!(saved_name("run.sh").is_err());
        assert!(saved_name("noextension").is_err());
        assert!(saved_name("x.svg").is_err());
    }
}
