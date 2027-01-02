//! One shape for every failure a person can be shown.
//!
//! Every part of the engine reports what went wrong as a [`Problem`]: a code
//! the app can act on, one plain sentence saying what happened, and what the
//! person can do about it. The wording for the things that can go wrong with
//! any outside service (no key, key refused, no credit, no internet, too
//! busy, too slow) lives here once, so every service says it the same way.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    /// The video site refused the download, taking it for a robot.
    Blocked,
    Private,
    /// A video that only the channel's subscribers can watch.
    SubscribersOnly,
    /// A live stream, which cannot be clipped yet.
    LiveStream,
    AgeRestricted,
    /// The video is not shown in the country this Mac is in.
    GeoBlocked,
    NotAVideo,
    /// A video longer than is taken.
    TooLong,
    NotFound,
    NoSpace,
    NoInternet,
    /// A download or upload stopped part-way.
    Interrupted,
    /// A program the engine runs is not on this Mac.
    NotInstalled,
    /// A model the engine needs has not been downloaded.
    NotDownloaded,
    NotSignedIn,
    NoKey,
    /// No cloud key is saved and no local model is downloaded, so there is
    /// nothing to turn speech into words with.
    NoSpeechSource,
    KeyRefused,
    /// The account behind the key has run out of credit.
    NoCredit,
    /// Clipkit Cloud: the user's own credits ran out (or the day's limit was reached).
    OutOfCredits,
    /// The service is turning requests away for now: too many, or a usage limit.
    Busy,
    TookTooLong,
    /// The trouble is at the service's end.
    ServiceDown,
    /// The service understood the request and said no, in its own words.
    Refused,
    /// The video reached the most that may be spent on it (`CLIPKIT_JOB_MAX_USD`). Asking again would only spend again, so
    /// nothing offers to.
    SpendLimit,
    /// A video or sound file that cannot be read.
    BadFile,
    /// A file has next to no picture for the clip to be made of.
    CutShort,
    /// A model or service answered with something that cannot be used.
    BadReply,
    NoSpeech,
    /// A step that works from the transcript was asked for before there is one.
    NoTranscript,
    /// Clips were asked for before there are saved picks that fit the transcript.
    NoPicks,
    /// Something the person typed or chose cannot be used.
    BadInput,
    /// Captions were asked for before the clips have layouts, so there is nowhere planned to put the text.
    NoLayouts,
    /// The person (or the app) stopped what was running.
    Cancelled,
    /// A video was asked for before its clips have caption pictures to lay over it.
    NoCaptions,
    /// A gaming clip has no streamer camera that could be found cleanly, so the
    /// person has to say where it is.
    NoFacecam,
    /// The words ask for something Clipkit does not make (`faceless::safety`).
    NotAllowed,
    /// Anything else. The message says what is known. A code this engine does not know reads as this too.
    #[serde(other)]
    Unexpected,
}

/// The `subject` of a [`Code::BadFile`] about a file Clipkit wrote itself. On a Mac the person may have changed it; in the
/// cloud nobody but us touches one, so there it is our fault and not their video's.
pub const OWN_FILE: &str = "own_file";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    pub code: Code,
    /// What went wrong, in one plain sentence.
    pub message: String,
    /// What the person can do about it, when there is something.
    pub fix: Option<String>,
    /// The id of the model, service or program it is about, so a screen can
    /// offer the right button and the command line the right command.
    pub subject: Option<String>,
    /// The technical reason, for a log. The message never relies on it.
    pub detail: Option<String>,
}

impl Problem {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            fix: None,
            subject: None,
            detail: None,
        }
    }

    pub fn fix(mut self, fix: impl Into<String>) -> Self {
        self.fix = Some(fix.into());
        self
    }

    pub fn about(mut self, subject: impl Into<String>) -> Self {
        self.subject = Some(subject.into());
        self
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        self.detail = (!detail.trim().is_empty()).then_some(detail);
        self
    }

    /// The problem inside any error the engine returns. An error that was
    /// not written as one becomes [`Code::Unexpected`], with its own words.
    ///
    /// This is where an error becomes what a person is shown, so it is also where the log gets the whole story: the error's
    /// full chain, which the person's message leaves out. A stop the person asked for is not a fault and is logged quietly.
    pub fn of(error: &anyhow::Error) -> Self {
        let problem = Self::find(error)
            .unwrap_or_else(|| Self::new(Code::Unexpected, format!("{error:#}")))
            .or_disk_full();
        // What a model or service answered that could not be read may quote the transcript, so only its size is logged.
        let detail = problem.detail.as_deref().map(|text| match problem.code {
            Code::BadReply => format!("{} characters, not logged", text.chars().count()),
            _ => text.to_string(),
        });
        let (code, subject) = (format!("{:?}", problem.code), problem.subject.as_deref());
        if problem.code == Code::Cancelled {
            tracing::debug!(code, "stopped: {error:#}");
        } else {
            tracing::warn!(code, subject, detail, "{error:#}");
        }
        problem
    }

    /// A failure that was not given a code, whose own words say the disk is full (a write failing, or ffmpeg saying so).
    fn or_disk_full(self) -> Self {
        let says = |text: &str| text.contains("No space left on device") || text.contains("os error 28");
        let full = self.code == Code::Unexpected
            && (says(&self.message) || self.detail.as_deref().is_some_and(says));
        if !full {
            return self;
        }
        let mut problem = Self::disk_full();
        problem.detail = self.detail.or(Some(self.message));
        problem
    }

    fn find(error: &anyhow::Error) -> Option<Self> {
        error
            .chain()
            .find_map(|cause| cause.downcast_ref::<Self>())
            .cloned()
    }

    /// Whether `error` is a stop the person (or the app) asked for.
    pub fn is_cancelled(error: &anyhow::Error) -> bool {
        Self::find(error).is_some_and(|problem| problem.code == Code::Cancelled)
    }

    /// The person (or the app) stopped what was running.
    pub fn cancelled() -> Self {
        Self::new(Code::Cancelled, "Stopped.")
    }

    /// A program the engine runs is missing. `label` is how people know it. A program that ships inside the app is a damaged
    /// app, and the fix is to put it back.
    pub fn not_installed(label: &str, id: &str) -> Self {
        let problem = Self::new(Code::NotInstalled, format!("{label} is not installed.")).about(id);
        if crate::tools::SHIPPED.contains(&id) {
            problem.fix("A part of the app is missing. Download the app again and replace this copy, then try again.")
        } else {
            problem
        }
    }

    /// The disk has no room left for what was being written.
    pub fn disk_full() -> Self {
        Self::new(Code::NoSpace, "This Mac's disk is full.")
            .fix("Free some space (empty the Trash, delete big files), then try again.")
    }

    /// Claude Code's plan has run out of what it allows for now. `resets` is when it comes back, in the words Claude Code used.
    pub fn plan_limit(label: &str, id: &str, resets: Option<&str>) -> Self {
        let fix = match resets {
            Some(when) => format!("The limit resets {when}. Try again then, or press Try again after that."),
            None => "Wait a while (the limit usually resets within hours) and try again.".to_string(),
        };
        Self::new(
            Code::Busy,
            format!("Your {label} plan has hit its usage limit."),
        )
        .fix(fix)
        .about(id)
    }

    /// There is nothing said to work from. `message` says in what way.
    pub fn no_speech(message: &str) -> Self {
        Self::new(Code::NoSpeech, message)
            .fix("Clipkit picks clips from what is said, so it needs a video with talking in it.")
    }

    /// A model that runs on this Mac has not been downloaded yet.
    pub fn not_downloaded(label: &str, id: &str) -> Self {
        Self::new(
            Code::NotDownloaded,
            format!("The speech model \"{label}\" is not downloaded yet."),
        )
        .fix("Download it first.")
        .about(id)
    }

    // What can go wrong with any outside service. `label` is the service's
    // name as people know it and `id` is the name the engine knows it by.

    pub fn no_key(label: &str, id: &str) -> Self {
        Self::new(Code::NoKey, format!("No {label} key is saved yet."))
            .fix(format!("Add your {label} key."))
            .about(id)
    }

    pub fn key_refused(label: &str, id: &str) -> Self {
        Self::new(Code::KeyRefused, format!("{label} did not accept the key."))
            .fix("Check the key, or save a new one.")
            .about(id)
    }

    pub fn no_credit(label: &str, id: &str) -> Self {
        Self::new(
            Code::NoCredit,
            format!("The {label} account has no credit left."),
        )
        .fix(format!(
            "Add credit to the {label} account, or switch to another one."
        ))
        .about(id)
    }

    pub fn busy(label: &str, id: &str) -> Self {
        Self::new(Code::Busy, format!("{label} is not taking more requests right now.")).fix(format!("Wait a minute and try again. If it keeps happening, check the limits on the {label} account.")).about(id)
    }

    /// The service is up but has more work than it can take right now.
    pub fn overloaded(label: &str, id: &str) -> Self {
        Self::new(Code::ServiceDown, format!("{label} is overloaded right now."))
            .fix("This passes. Wait a few minutes and try again.")
            .about(id)
    }

    pub fn took_too_long(label: &str, id: &str) -> Self {
        Self::new(
            Code::TookTooLong,
            format!("{label} took too long and gave up."),
        )
        .fix("Try again.")
        .about(id)
    }

    pub fn service_down(label: &str, id: &str) -> Self {
        Self::new(
            Code::ServiceDown,
            format!("{label} is having trouble at its end."),
        )
        .fix("Try again in a few minutes.")
        .about(id)
    }

    pub fn unreachable(label: &str, id: &str) -> Self {
        Self::new(Code::NoInternet, format!("Could not reach {label}."))
            .fix("Check the internet connection and try again.")
            .about(id)
    }

    pub fn bad_reply(label: &str, id: &str) -> Self {
        Self::new(
            Code::BadReply,
            format!("{label} answered with something that could not be read."),
        )
        .fix("Try again.")
        .about(id)
    }

    /// What a service's refusal means. `said` is the reason in the service's
    /// own words, when its reply gave one.
    pub fn from_http(label: &str, id: &str, status: u16, said: Option<String>) -> Self {
        let problem = match status {
            401 => Self::key_refused(label, id),
            402 => Self::no_credit(label, id),
            403 => Self::new(
                Code::KeyRefused,
                format!("This {label} key is not allowed to do that."),
            )
            .fix(format!(
                "Check what the key may be used for in the {label} account."
            ))
            .about(id),
            408 | 504 => Self::took_too_long(label, id),
            429 => Self::busy(label, id),
            500..=599 => Self::service_down(label, id),
            _ => match &said {
                Some(said) => Self::new(
                    Code::Refused,
                    format!("{label} refused the request: {said}"),
                )
                .about(id),
                None => Self::new(Code::Refused, format!("{label} refused the request.")).about(id),
            },
        };
        problem.detail(format!("HTTP {status} {}", said.unwrap_or_default()).trim_end())
    }

    /// What a failed request to a service means. `reason` picks the service's
    /// own explanation out of the body of its reply.
    pub fn from_request(
        label: &str,
        id: &str,
        error: ureq::Error,
        reason: impl Fn(&Value) -> Option<&str>,
    ) -> Self {
        match error {
            ureq::Error::Status(status, response) => {
                let body: Value = response.into_json().unwrap_or(Value::Null);
                Self::from_http(label, id, status, reason(&body).map(str::to_owned))
            }
            ureq::Error::Transport(transport) => {
                // A request that got through and then went quiet is the service being slow, not the line being down.
                let went_quiet = transport.kind() == ureq::ErrorKind::Io
                    && std::error::Error::source(&transport)
                        .and_then(|cause| cause.downcast_ref::<std::io::Error>())
                        .is_some_and(|cause| cause.kind() == std::io::ErrorKind::TimedOut);
                let problem = if went_quiet {
                    Self::took_too_long(label, id)
                } else {
                    Self::unreachable(label, id)
                };
                problem.detail(transport.to_string())
            }
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.fix {
            Some(fix) => write!(f, "{} {fix}", self.message),
            None => write!(f, "{}", self.message),
        }
    }
}

impl std::error::Error for Problem {}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn reads_as_what_happened_then_what_to_do() {
        let problem = Problem::no_credit("Deepgram", "deepgram");
        assert_eq!(problem.to_string(), "The Deepgram account has no credit left. Add credit to the Deepgram account, or switch to another one.");
        assert_eq!(
            (problem.code, problem.subject.as_deref()),
            (Code::NoCredit, Some("deepgram"))
        );
        assert_eq!(
            Problem::not_installed("Claude Code", "claude").to_string(),
            "Claude Code is not installed."
        );
    }

    #[test]
    fn is_found_inside_any_error_and_other_errors_become_unexpected() {
        let wrapped = anyhow::Error::new(Problem::key_refused("Deepgram", "deepgram"))
            .context("while transcribing");
        assert_eq!(Problem::of(&wrapped).code, Code::KeyRefused);

        let plain = std::fs::read("/no/such/file")
            .context("could not open the settings")
            .unwrap_err();
        let problem = Problem::of(&plain);
        assert_eq!(problem.code, Code::Unexpected);
        assert!(
            problem.message.starts_with("could not open the settings: "),
            "{}",
            problem.message
        );
    }

    #[test]
    fn a_full_disk_is_said_plainly_wherever_it_was_noticed() {
        let write = std::io::Error::from_raw_os_error(28);
        let from_a_write = anyhow::Error::new(write).context("could not save the clip");
        let from_ffmpeg = anyhow::Error::new(
            Problem::new(Code::Unexpected, "The video could not be made.")
                .detail("ffmpeg: av_interleaved_write_frame(): No space left on device"),
        );
        for error in [from_a_write, from_ffmpeg] {
            let problem = Problem::of(&error);
            assert_eq!(
                (problem.code, problem.message.as_str()),
                (Code::NoSpace, "This Mac's disk is full.")
            );
            assert!(problem.fix.is_some() && problem.detail.is_some());
        }
        // A problem that has a code of its own is left as it is.
        let other = anyhow::Error::new(Problem::new(Code::Busy, "Busy.").detail("No space left on device"));
        assert_eq!(Problem::of(&other).code, Code::Busy);
    }

    #[test]
    fn a_program_missing_from_the_app_says_to_reinstall_it() {
        let ffmpeg = Problem::not_installed("ffmpeg", "ffmpeg");
        assert!(ffmpeg.fix.as_deref().unwrap().contains("Download the app again"));
    }

    #[test]
    fn says_what_each_refusal_means() {
        let code = |status, said: Option<&str>| {
            Problem::from_http("Deepgram", "deepgram", status, said.map(str::to_owned)).code
        };
        assert_eq!(code(401, None), Code::KeyRefused);
        assert_eq!(code(402, None), Code::NoCredit);
        assert_eq!(code(403, None), Code::KeyRefused);
        assert_eq!(code(429, None), Code::Busy);
        assert_eq!(code(504, None), Code::TookTooLong);
        assert_eq!(code(503, None), Code::ServiceDown);
        let refused = Problem::from_http(
            "Deepgram",
            "deepgram",
            400,
            Some("corrupt or unsupported data".into()),
        );
        assert_eq!(
            (refused.code, refused.message.as_str()),
            (
                Code::Refused,
                "Deepgram refused the request: corrupt or unsupported data"
            )
        );
        assert_eq!(
            refused.detail.as_deref(),
            Some("HTTP 400 corrupt or unsupported data")
        );
    }

    #[test]
    fn goes_to_the_app_as_plain_fields() {
        let json = serde_json::to_value(Problem::no_key("Deepgram", "deepgram")).unwrap();
        assert_eq!(json["code"], "no_key");
        assert_eq!(json["message"], "No Deepgram key is saved yet.");
        assert_eq!(json["fix"], "Add your Deepgram key.");
        assert_eq!(json["subject"], "deepgram");
    }
}
