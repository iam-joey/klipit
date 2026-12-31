//! The cloud speech services a user can switch on with their own key.
//!
//! A new service is one file that implements [`SpeechModel`], and one entry
//! in the catalogue here. What every such service needs is here too: the
//! user's key, and the small copy of the sound that is sent.

use std::io::Read;
use std::path::Path;

use anyhow::Result;

use super::deepgram::Deepgram;
use super::groq::Groq;
use super::SpeechModel;
use crate::intake::media;
use crate::problem::{Code, Problem};
use crate::{paths, secrets};

pub struct ServiceSpec {
    /// Short stable name used in settings and on the command line. The user's
    /// key is kept in the Keychain under it.
    pub id: &'static str,
    pub label: &'static str,
    /// An environment variable the key can be given in instead.
    pub key_env: &'static str,
    pub good_for: &'static str,
    /// Makes the code that talks to this service.
    connect: fn(&'static ServiceSpec) -> Box<dyn SpeechModel>,
}

pub const CATALOGUE: &[ServiceSpec] = &[ServiceSpec {
    id: "groq",
    label: "Groq",
    key_env: "GROQ_API_KEY",
    good_for:
        "Cheapest and fastest. The audio is sent to Groq, on your own key; Hindi and Hinglish go to Deepgram when its key is saved too",
    connect: Groq::connect,
}, ServiceSpec {
    id: "deepgram",
    label: "Deepgram",
    key_env: "DEEPGRAM_API_KEY",
    good_for:
        "Fast: about a minute for a 2-hour video. The audio is sent to Deepgram, on your own key",
    connect: Deepgram::connect,
}];

pub fn find(id: &str) -> Option<&'static ServiceSpec> {
    CATALOGUE.iter().find(|spec| spec.id == id)
}

impl ServiceSpec {
    pub fn open(&'static self) -> Box<dyn SpeechModel> {
        (self.connect)(self)
    }

    /// The user's key for this service, if they have given one.
    pub fn key(&self) -> Option<String> {
        secrets::find(self.id, Some(self.key_env))
    }

    /// The user's key, or the problem to show when there is none.
    pub fn need_key(&self) -> Result<String> {
        self.key()
            .ok_or_else(|| Problem::no_key(self.label, self.id).into())
    }

    /// Saves `key` in the Keychain and asks the service whether it accepts
    /// it. A key the service refuses is not kept.
    pub fn save_key(&'static self, key: &str) -> Result<()> {
        secrets::save(self.id, key)?;
        let checked = self.open().ready();
        if checked
            .as_ref()
            .is_err_and(|error| Problem::of(error).code == Code::KeyRefused)
        {
            let _ = secrets::remove(self.id);
        }
        checked
    }

    /// Removes the saved key. Says whether there was one.
    pub fn remove_key(&self) -> Result<bool> {
        secrets::remove(self.id)
    }
}

/// Makes the small copy of `audio` that travels fast, hands it to `send`,
/// and clears it away afterwards.
pub(super) fn with_upload_copy<T>(
    audio: &Path,
    send: impl FnOnce(&Path) -> Result<T>,
) -> Result<T> {
    paths::in_scratch_dir("upload", |workdir| {
        let upload = workdir.join(media::UPLOAD_FILE);
        media::upload_copy(audio, &upload)?;
        send(&upload)
    })
}

/// A file being sent, which reports how many bytes have gone each time.
pub(super) struct Counted<R, F> {
    pub inner: R,
    pub on_read: F,
}

impl<R: Read, F: FnMut(usize)> Read for Counted<R, F> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let bytes = self.inner.read(buffer)?;
        (self.on_read)(bytes);
        Ok(bytes)
    }
}
