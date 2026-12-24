//! Everything that can turn speech into words, in the order Clipkit prefers
//! it: cloud services on the user's own key first, then the models
//! downloaded to this Mac. The app's Library screen and the choice of what to
//! transcribe with both come from here.

use anyhow::Result;
use serde::Serialize;

use super::models::{self, ModelSpec};
use super::services::{self, ServiceSpec};
use crate::problem::{Code, Problem};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Cloud,
    Local,
}

#[derive(Debug, Serialize)]
pub struct Source {
    pub id: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    /// A cloud service is ready when its key is saved, a local model when it
    /// is downloaded. Whether the service accepts the key is not known here:
    /// finding out takes the internet.
    pub ready: bool,
    /// Why it is not ready, when it is not.
    pub problem: Option<Problem>,
    /// Whether this is the one transcribing uses when none is chosen.
    pub is_default: bool,
    /// What the command line shows beside the name.
    pub good_for: &'static str,
    /// The download size of a local model.
    pub approx_mb: Option<u32>,
}

/// Every source and whether it is ready, without going on the internet.
pub fn list() -> Vec<Source> {
    let mut sources = list_with(|service| service.key().is_some(), ModelSpec::installed);
    // Only for the browser tests (CLIPKIT_FAKE_SPEECH): a source that is always ready, and the one used.
    if super::fake::enabled() {
        for source in &mut sources {
            source.is_default = false;
        }
        sources.insert(
            0,
            Source {
                id: super::fake::ID,
                label: "Test speech",
                kind: Kind::Local,
                ready: true,
                problem: None,
                is_default: true,
                good_for: "Only for tests",
                approx_mb: None,
            },
        );
    }
    sources
}

/// The id of the source to transcribe with: the one chosen in the settings when it is ready, otherwise the first that is.
pub fn default_source() -> Result<&'static str> {
    // Only for the browser tests (CLIPKIT_FAKE_SPEECH).
    if super::fake::enabled() {
        return Ok(super::fake::ID);
    }
    let sources = list();
    let chosen = crate::settings::load().speech_model;
    let chosen = chosen.and_then(|id| {
        sources
            .iter()
            .find(|source| source.id == id && source.ready)
    });
    chosen
        .or_else(|| sources.iter().find(|source| source.is_default))
        .map(|source| source.id)
        .ok_or_else(|| no_source().into())
}

/// [`list`], told which keys are saved and which models are downloaded.
fn list_with(
    has_key: impl Fn(&ServiceSpec) -> bool,
    is_downloaded: impl Fn(&ModelSpec) -> bool,
) -> Vec<Source> {
    let services = services::CATALOGUE.iter().map(|spec| {
        let ready = has_key(spec);
        Source {
            good_for: spec.good_for,
            approx_mb: None,
            ..source(spec.id, spec.label, Kind::Cloud, ready, || {
                Problem::no_key(spec.label, spec.id)
            })
        }
    });
    let models = models::CATALOGUE.iter().map(|spec| {
        let ready = is_downloaded(spec);
        Source {
            good_for: spec.good_for,
            approx_mb: Some(spec.approx_mb),
            ..source(spec.id, spec.label, Kind::Local, ready, || {
                Problem::not_downloaded(spec.label, spec.id)
            })
        }
    });
    let mut sources: Vec<Source> = services.chain(models).collect();
    if let Some(first) = sources.iter_mut().find(|source| source.ready) {
        first.is_default = true;
    }
    sources
}

/// A source that is not the default until [`list_with`] says so. The problem is only made when it is not ready.
fn source(
    id: &'static str,
    label: &'static str,
    kind: Kind,
    ready: bool,
    problem: impl FnOnce() -> Problem,
) -> Source {
    Source {
        id,
        label,
        kind,
        ready,
        problem: (!ready).then(problem),
        is_default: false,
        good_for: "",
        approx_mb: None,
    }
}

/// The problem for when nothing is set up.
pub fn no_source() -> Problem {
    Problem::new(Code::NoSpeechSource, "No way to transcribe is set up yet.")
        .fix("Add a Deepgram key, or download Whisper from the Library.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_of(sources: &[Source]) -> Option<&str> {
        sources
            .iter()
            .find(|source| source.is_default)
            .map(|source| source.id)
    }

    #[test]
    fn a_saved_key_comes_before_a_downloaded_model() {
        let sources = list_with(|_| true, |_| true);
        let first_service = services::CATALOGUE[0].id;
        assert_eq!(default_of(&sources), Some(first_service));
        assert_eq!(sources.iter().filter(|source| source.is_default).count(), 1);
        assert!(sources
            .iter()
            .take(services::CATALOGUE.len())
            .all(|source| source.kind == Kind::Cloud));
        assert!(sources
            .iter()
            .skip(services::CATALOGUE.len())
            .all(|source| source.kind == Kind::Local));
    }

    #[test]
    fn a_downloaded_model_is_used_when_there_is_no_key() {
        let sources = list_with(|_| false, |_| true);
        assert_eq!(default_of(&sources), Some(models::CATALOGUE[0].id));
    }

    #[test]
    fn a_key_alone_is_enough() {
        let sources = list_with(|_| true, |_| false);
        assert_eq!(default_of(&sources), Some(services::CATALOGUE[0].id));
    }

    #[test]
    fn nothing_is_chosen_when_nothing_is_set_up() {
        let sources = list_with(|_| false, |_| false);
        assert_eq!(default_of(&sources), None);
        assert!(sources.iter().all(|source| !source.ready));
        let problem = no_source();
        assert_eq!(problem.code, Code::NoSpeechSource);
        assert_eq!(problem.to_string(), "No way to transcribe is set up yet. Add a Deepgram key, or download Whisper from the Library.");
    }

    #[test]
    fn a_source_that_is_not_ready_says_why() {
        let sources = list_with(|_| false, |_| false);
        let service = &sources[0];
        assert_eq!((service.id, service.kind), ("deepgram", Kind::Cloud));
        let problem = service.problem.as_ref().unwrap();
        assert_eq!(
            (problem.code, problem.subject.as_deref()),
            (Code::NoKey, Some("deepgram"))
        );
        let model = sources.last().unwrap();
        let problem = model.problem.as_ref().unwrap();
        assert_eq!(
            (model.kind, problem.code, problem.subject.as_deref()),
            (Kind::Local, Code::NotDownloaded, Some(model.id))
        );

        let ready = list_with(|_| true, |_| true);
        assert!(ready
            .iter()
            .all(|source| source.ready && source.problem.is_none()));
    }

    #[test]
    fn goes_to_the_app_as_plain_fields() {
        let json = serde_json::to_value(list_with(|_| true, |_| false)).unwrap();
        assert_eq!(json[0]["id"], "deepgram");
        assert_eq!(json[0]["kind"], "cloud");
        assert_eq!(json[0]["ready"], true);
        assert_eq!(json[0]["is_default"], true);
        assert!(json[0]["problem"].is_null());
        assert_eq!(json[1]["kind"], "local");
        assert_eq!(json[1]["ready"], false);
        assert_eq!(json[1]["is_default"], false);
        assert_eq!(json[1]["problem"]["code"], "not_downloaded");
    }
}
