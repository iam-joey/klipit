//! The speech models a user can download, and where they live on disk.
//! This is what the app's Library screen lists.

use std::path::PathBuf;

use anyhow::{Context, Result};

use super::whisper_cpp::WhisperCpp;
use super::SpeechModel;
use crate::export::Cancel;
use crate::{download, paths};

pub struct ModelSpec {
    /// Short stable name used in settings and on the command line.
    pub id: &'static str,
    pub label: &'static str,
    pub file: &'static str,
    /// Download size, to show before downloading. The exact size comes from the server.
    pub approx_mb: u32,
    /// Which of whisper.cpp's word-timing presets matches this model.
    pub timing_preset: &'static str,
    pub good_for: &'static str,
    /// The SHA-256 of the file (lowercase hex). What is downloaded from Hugging Face must hash to it, or it is thrown away:
    /// the speech model is read by a program written in C, so a swapped file is not harmless.
    pub sha256: &'static str,
}

const SOURCE: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";

/// Where the models are downloaded from: `CLIPKIT_MODEL_SOURCE` when set (a developer's mirror or test server, whose file is
/// not checked against the pinned hash), otherwise Hugging Face. The second is whether the file must match the pinned hash.
fn source() -> (String, bool) {
    match std::env::var("CLIPKIT_MODEL_SOURCE")
        .ok()
        .filter(|url| !url.is_empty())
    {
        Some(url) => (url.trim_end_matches('/').to_string(), false),
        None => (SOURCE.to_string(), true),
    }
}

/// One model for now. Others are added here once they have been compared.
pub const CATALOGUE: &[ModelSpec] = &[ModelSpec {
    id: "whisper-turbo-compressed",
    label: "Whisper turbo, compressed",
    file: "ggml-large-v3-turbo-q5_0.bin",
    approx_mb: 574,
    timing_preset: "large.v3.turbo",
    good_for: "English and about 100 other languages",
    // Hugging Face's own record of the file's hash (its LFS object id), and the file on the maintainer's Mac agrees.
    sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
}];

pub fn find(id: &str) -> Option<&'static ModelSpec> {
    CATALOGUE.iter().find(|spec| spec.id == id)
}

/// The program that runs a model from the catalogue. Every model so far is a
/// Whisper one; a different kind of model gets its own case here.
pub fn open(spec: &'static ModelSpec) -> Box<dyn SpeechModel> {
    Box::new(WhisperCpp { spec })
}

impl ModelSpec {
    pub fn path(&self) -> PathBuf {
        paths::speech_models_dir().join(self.file)
    }

    pub fn installed(&self) -> bool {
        self.path().is_file()
    }

    /// Downloads the model, carrying on from a partial download if there is one.
    /// `on_progress` gets the bytes saved so far and the total.
    pub fn download(&self, on_progress: &mut dyn FnMut(u64, u64)) -> Result<PathBuf> {
        self.download_until(&Cancel::default(), on_progress)
    }

    /// Like [`download`](Self::download), and `cancel` pauses it (the partial download is kept).
    pub fn download_until(
        &self,
        cancel: &Cancel,
        on_progress: &mut dyn FnMut(u64, u64),
    ) -> Result<PathBuf> {
        let path = self.path();
        if !self.installed() {
            let (base, pinned) = source();
            download::to_file_until(
                &format!("{base}/{}", self.file),
                "Hugging Face",
                &path,
                pinned.then_some(self.sha256),
                cancel,
                on_progress,
            )
            .with_context(|| format!("could not download {}", self.label))?;
        }
        Ok(path)
    }

    /// How many bytes of a download that stopped part-way are already on this Mac.
    pub fn partial_bytes(&self) -> u64 {
        paths::partial(&self.path())
            .metadata()
            .map(|meta| meta.len())
            .unwrap_or(0)
    }

    /// Deletes the model and any partial download. Says whether anything was there.
    pub fn remove(&self) -> Result<bool> {
        let mut removed = false;
        for path in [self.path(), paths::partial(&self.path())] {
            if path.is_file() {
                std::fs::remove_file(&path)?;
                removed = true;
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_found_by_its_id() {
        assert_eq!(
            find("whisper-turbo-compressed").unwrap().file,
            "ggml-large-v3-turbo-q5_0.bin"
        );
        assert!(find("nope").is_none());
    }

    #[test]
    fn every_model_is_pinned_to_a_sha256() {
        for spec in CATALOGUE {
            assert!(
                spec.sha256.len() == 64
                    && spec
                        .sha256
                        .chars()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                "{}",
                spec.id
            );
        }
    }
}
