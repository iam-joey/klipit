//! The speech models a user can download, and where they live on disk.
//! This is what the app's Library screen lists.

use std::path::PathBuf;

use anyhow::{anyhow, Context, Result};

use super::whisper_cpp::WhisperCpp;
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
pub const DEFAULT: &str = "whisper-turbo-compressed";

/// One model for now. Others are added here once they have been compared.
pub const CATALOGUE: &[ModelSpec] = &[
    ModelSpec {
        id: "whisper-turbo-compressed",
        label: "Whisper turbo, compressed",
        file: "ggml-large-v3-turbo-q5_0.bin",
        approx_mb: 574,
        timing_preset: "large.v3.turbo",
        good_for: "The default. English and about 100 other languages",
    },
];

pub fn find(id: &str) -> Result<&'static ModelSpec> {
    CATALOGUE.iter().find(|spec| spec.id == id).ok_or_else(|| anyhow!("there is no speech model called \"{id}\""))
}

/// The program that runs a model from the catalogue. Every model so far is a
/// Whisper one; a different kind of model gets its own case here.
pub fn open(spec: &'static ModelSpec) -> Box<dyn SpeechModel> {
    Box::new(WhisperCpp { spec })
}

impl ModelSpec {
    pub fn path(&self) -> PathBuf {
        paths::home().join("models/speech").join(self.file)
    }

    pub fn installed(&self) -> bool {
        self.path().is_file()
    }

    /// Downloads the model, carrying on from a partial download if there is one.
    /// `on_progress` gets the bytes saved so far and the total.
    pub fn download(&self, on_progress: &mut dyn FnMut(u64, u64)) -> Result<PathBuf> {
        let path = self.path();
        if !self.installed() {
            download::to_file(&format!("{SOURCE}/{}", self.file), &path, on_progress).with_context(|| format!("could not download {}", self.label))?;
        }
        Ok(path)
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
    fn the_default_model_is_in_the_catalogue() {
        assert_eq!(find(DEFAULT).unwrap().file, "ggml-large-v3-turbo-q5_0.bin");
        assert!(find("nope").is_err());
    }
}
