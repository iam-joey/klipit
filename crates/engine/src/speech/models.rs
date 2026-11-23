//! The speech models a user can download, and where they live on disk.
//! This is what the app's Library screen lists.

use std::path::PathBuf;

use anyhow::{Context, Result};

use super::whisper_cpp::WhisperCpp;
use crate::export::Cancel;
use super::SpeechModel;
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
}

const SOURCE: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";

/// Where the models are downloaded from: `CLIPKIT_MODEL_SOURCE` when set (a mirror, or a test server), otherwise Hugging Face.
fn source() -> String {
    std::env::var("CLIPKIT_MODEL_SOURCE").ok().filter(|url| !url.is_empty()).map(|url| url.trim_end_matches('/').to_string()).unwrap_or_else(|| SOURCE.to_string())
}

/// One model for now. Others are added here once they have been compared.
pub const CATALOGUE: &[ModelSpec] = &[
    ModelSpec {
        id: "whisper-turbo-compressed",
        label: "Whisper turbo, compressed",
        file: "ggml-large-v3-turbo-q5_0.bin",
        approx_mb: 574,
        timing_preset: "large.v3.turbo",
        good_for: "English and about 100 other languages",
    },
];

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
    pub fn download_until(&self, cancel: &Cancel, on_progress: &mut dyn FnMut(u64, u64)) -> Result<PathBuf> {
        let path = self.path();
        if !self.installed() {
            download::to_file_until(&format!("{}/{}", source(), self.file), "Hugging Face", &path, cancel, on_progress).with_context(|| format!("could not download {}", self.label))?;
        }
        Ok(path)
    }

    /// How many bytes of a download that stopped part-way are already on this Mac.
    pub fn partial_bytes(&self) -> u64 {
        paths::partial(&self.path()).metadata().map(|meta| meta.len()).unwrap_or(0)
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
        assert_eq!(find("whisper-turbo-compressed").unwrap().file, "ggml-large-v3-turbo-q5_0.bin");
        assert!(find("nope").is_none());
    }
}
