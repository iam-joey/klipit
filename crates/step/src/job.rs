//! What a step is told: the job (as the API describes it to `start_job`) and, for `render` and `finish`, which clip or
//! clips. Every id and key is checked here, so that a job can only reach its own user's files.

use std::collections::BTreeMap;

use clipkit_engine::problem::{Code, Problem};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::store::Access;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub job: Job,
    /// `render`: which clip, counted from 1 in the order of the picks (best first).
    #[serde(default)]
    pub clip: Option<usize>,
    /// `finish`: what each `render` gave back.
    #[serde(default)]
    pub clips: Vec<Value>,
    /// `finish`: the clips whose `render` failed.
    #[serde(default)]
    pub failed: Vec<usize>,
    /// The files this step may use (`grant.rs`); without it, the bucket of the environment.
    #[serde(default)]
    pub grant: Option<BTreeMap<String, Access>>,
    /// `grant`: the step the addresses are for.
    #[serde(default, rename = "for")]
    pub grant_for: Option<String>,
    /// `aiedit`: what the person wants changed, in their words.
    #[serde(default)]
    pub instruction: Option<String>,
    /// `cache`: "take" before `fetch`, "keep" after `transcript`.
    #[serde(default)]
    pub mode: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Job {
    pub job_id: String,
    pub user_id: String,
    pub r2_prefix: String,
    pub source: Source,
    #[serde(default)]
    pub options: Options,
    /// The longest video the person can pay for.
    #[serde(default)]
    pub max_seconds: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Source {
    Youtube { url: String },
    Upload { key: String },
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Options {
    /// "auto", "podcast" or "gaming".
    pub content_type: Option<String>,
    /// "auto" or a two-letter code.
    pub language: Option<String>,
    pub max_clips: Option<usize>,
}

/// What `probe` is told: a video nobody has made a job of yet.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeInput {
    pub source: Source,
    /// Who asks, when the API says: an upload must then be theirs.
    #[serde(default, rename = "userId")]
    pub user_id: Option<String>,
    #[serde(default)]
    pub grant: Option<BTreeMap<String, Access>>,
    /// `grant`: "probe". Read before this is, and named here only so that it is allowed.
    #[serde(default, rename = "for")]
    pub _for: Option<String>,
}

/// The most clips a job may ask for.
pub const MOST_CLIPS: usize = 60;

fn bad(what: &str) -> anyhow::Error {
    Problem::new(Code::BadInput, what).into()
}

/// An id as the API makes them: letters, digits, `-` and `_`.
fn is_id(text: &str) -> bool {
    !text.is_empty() && text.len() <= 100 && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl Source {
    /// One YouTube video, or one upload's key: of `user` when one is named, of some user otherwise.
    pub fn check(&self, user: Option<&str>) -> anyhow::Result<()> {
        match self {
            Source::Youtube { url } => {
                youtube_id(url).ok_or_else(|| Problem::new(Code::BadInput, "That is not a link to a YouTube video.").fix("Paste the link of one video."))?;
            }
            Source::Upload { key } => {
                let pieces: Vec<&str> = key.split('/').collect();
                let ["u", owner, "uploads", upload, name] = pieces[..] else {
                    return Err(bad("That upload's key is not one."));
                };
                if !is_id(owner) || user.is_some_and(|user| user != owner) {
                    return Err(bad("That upload is not this user's."));
                }
                if [upload, name].iter().any(|piece| piece.is_empty() || *piece == "." || *piece == "..") {
                    return Err(bad("That upload's key is not one."));
                }
            }
        }
        Ok(())
    }
}

impl Job {
    pub fn check(&self) -> anyhow::Result<()> {
        if !is_id(&self.job_id) || !is_id(&self.user_id) {
            return Err(bad("The job or user id is not one."));
        }
        if self.r2_prefix.trim_end_matches('/') != self.prefix() {
            return Err(bad("The storage prefix is not this user's job."));
        }
        self.source.check(Some(&self.user_id))?;
        if let Some(kind) = self.content_type() {
            if kind != "podcast" && kind != "gaming" {
                return Err(bad("The kind of video is auto, podcast or gaming."));
            }
        }
        if let Some(language) = self.language() {
            if language.len() > 8 || !language.chars().all(|c| c.is_ascii_alphabetic() || c == '-') {
                return Err(bad("That is not a language code."));
            }
        }
        if self.options.max_clips.is_some_and(|count| count == 0 || count > MOST_CLIPS) {
            return Err(bad("The number of clips is from 1 to 60."));
        }
        Ok(())
    }

    fn prefix(&self) -> String {
        format!("u/{}/j/{}", self.user_id, self.job_id)
    }

    /// A key of this job's own: `u/<userId>/j/<jobId>/<name>`.
    pub fn key(&self, name: &str) -> String {
        format!("{}/{name}", self.prefix())
    }

    /// The kind of video asked for; `None` for auto.
    pub fn content_type(&self) -> Option<&str> {
        self.options.content_type.as_deref().filter(|kind| *kind != "auto")
    }

    /// The language asked for; `None` for auto.
    pub fn language(&self) -> Option<&str> {
        self.options.language.as_deref().filter(|code| *code != "auto")
    }

    /// The YouTube video's id, when the source is YouTube.
    pub fn youtube_id(&self) -> Option<String> {
        match &self.source {
            Source::Youtube { url } => youtube_id(url),
            Source::Upload { .. } => None,
        }
    }
}

/// The id of the one video a YouTube link points at. Anything that is not a YouTube video link is refused, so that the
/// engine never asks yt-dlp to open an address of someone's choosing.
pub fn youtube_id(url: &str) -> Option<String> {
    let rest = url.trim().strip_prefix("https://").or_else(|| url.trim().strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/')?;
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let path = path.split('#').next().unwrap_or("");
    let id = match host.to_ascii_lowercase().as_str() {
        "youtu.be" => path.trim_end_matches('/'),
        "youtube.com" | "www.youtube.com" | "m.youtube.com" => match path.split_once('/') {
            Some(("shorts" | "live" | "embed", id)) => id.trim_end_matches('/'),
            None if path == "watch" => query.split('#').next().unwrap_or("").split('&').find_map(|pair| pair.strip_prefix("v="))?,
            _ => return None,
        },
        _ => return None,
    };
    (id.len() == 11 && is_id(id)).then(|| id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(source: Source) -> Job {
        Job { job_id: "j1".into(), user_id: "u1".into(), r2_prefix: "u/u1/j/j1".into(), source, options: Options::default(), max_seconds: None }
    }

    #[test]
    fn only_one_youtube_video_is_taken_from_a_link() {
        for url in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtube.com/watch?list=x&v=dQw4w9WgXcQ&t=3",
            "https://youtu.be/dQw4w9WgXcQ?si=abc",
            "https://m.youtube.com/shorts/dQw4w9WgXcQ",
            "https://www.youtube.com/live/dQw4w9WgXcQ/",
        ] {
            assert_eq!(youtube_id(url).as_deref(), Some("dQw4w9WgXcQ"), "{url}");
        }
        for url in [
            "https://www.youtube.com/playlist?list=abc",
            "https://evil.com/watch?v=dQw4w9WgXcQ",
            "https://youtube.com.evil.com/watch?v=dQw4w9WgXcQ",
            "https://user@youtube.com/watch?v=dQw4w9WgXcQ",
            "file:///etc/passwd",
            "http://169.254.169.254/latest",
            "https://youtu.be/../x",
            "--exec=id",
        ] {
            assert_eq!(youtube_id(url), None, "{url}");
        }
    }

    #[test]
    fn a_job_only_reaches_its_own_users_files() {
        assert!(job(Source::Upload { key: "u/u1/uploads/a1/talk.mp4".into() }).check().is_ok());
        for key in ["u/u2/uploads/a1/talk.mp4", "u/u1/uploads/../../u2/x", "u/u1/uploads/a1/b/c", "u/u1/j/other/audio"] {
            assert!(job(Source::Upload { key: key.into() }).check().is_err(), "{key}");
        }
        let mut other = job(Source::Youtube { url: "https://youtu.be/dQw4w9WgXcQ".into() });
        assert!(other.check().is_ok());
        other.r2_prefix = "u/u2/j/j1".into();
        assert!(other.check().is_err());
        other.r2_prefix = "u/u1/j/j1".into();
        other.job_id = "../x".into();
        assert!(other.check().is_err());
    }

    #[test]
    fn a_probe_takes_only_one_video_or_one_upload() {
        let upload = |key: &str| Source::Upload { key: key.into() }.check(None).is_ok();
        assert!(upload("u/u9/uploads/a1/talk.mp4"));
        for key in ["u/u9/j/j1/audio", "cache/yt/x/audio", "u/../uploads/a1/x", "u/u9/uploads/../x", "u/u9/uploads/a1/b/c", ""] {
            assert!(!upload(key), "{key}");
        }
        assert!(Source::Youtube { url: "https://evil.com/watch?v=dQw4w9WgXcQ".into() }.check(None).is_err());
    }

    #[test]
    fn auto_means_no_choice() {
        let mut one = job(Source::Youtube { url: "https://youtu.be/dQw4w9WgXcQ".into() });
        one.options = Options { content_type: Some("auto".into()), language: Some("auto".into()), max_clips: Some(5) };
        assert_eq!((one.content_type(), one.language()), (None, None));
        one.options.content_type = Some("news".into());
        assert!(one.check().is_err());
    }
}
