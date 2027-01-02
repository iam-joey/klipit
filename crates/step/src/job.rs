//! What a step is told: the job (as the API describes it to `start_job`) and, for `render` and `finish`, which clip or
//! clips. Every id and key is checked here, so that a job can only reach its own user's files.

use std::collections::BTreeMap;

use clipkit_engine::clips;
use clipkit_engine::faceless::{self, Spec};
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::tighten;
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
    /// `render` of a whole recording made tight, when it is made in pieces: which part of the work this run does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub piece: Option<Piece>,
    /// `aiedit`: what the person wants changed, in their words.
    #[serde(default)]
    pub instruction: Option<String>,
    /// `aiedit`: motion graphics are switched on, and may be suggested.
    #[serde(default)]
    pub motion: bool,
    /// `sweep`: the job has failed or was cancelled, and what only a render in pieces had use for goes.
    #[serde(default)]
    pub ended: bool,
    /// `cache`: "take" before `fetch`, "keep" after `transcript`.
    #[serde(default)]
    pub mode: Option<String>,
    /// A video from an idea: what the job has spent so far, every step and machine of it.
    #[serde(default, rename = "spentUsd")]
    pub spent_usd: Option<f64>,
    /// `speak`: how long the machine that speaks may run (the test voice does not look).
    #[serde(default, rename = "gpuSeconds")]
    pub gpu_seconds: Option<f64>,
}

/// One part of a long render that is made in pieces (`steps/pieces.rs`): the pictures of piece `n` of `of` (from 1), the
/// whole video's sound, the editor's preview, and the join that puts the video together.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Piece {
    Picture { n: usize, of: usize },
    Sound,
    Preview,
    Join { of: usize },
}

impl Piece {
    /// Whether the numbers are ones a clip can be cut into.
    pub fn check(self) -> anyhow::Result<()> {
        let most = clipkit_engine::export::split::MOST_PIECES;
        match self {
            Piece::Picture { n, of } if (1..=of).contains(&n) && (2..=most).contains(&of) => Ok(()),
            Piece::Join { of } if (2..=most).contains(&of) => Ok(()),
            Piece::Sound | Piece::Preview => Ok(()),
            _ => Err(bad("There is no such piece.")),
        }
    }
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
    /// "edit": render an edited clip of an earlier job (`edit` says which). "edit_full": make a whole recording tight
    /// (`autoEdit` says how). "faceless_script" and "faceless": write a script from an idea, and make its video
    /// (`faceless` says of what). Not given: make clips from a video.
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub edit: Option<Edit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_edit: Option<tighten::Settings>,
    /// "edit_full": the API that asks reads where the faces are from the document. One that does not say so has an editor
    /// that refuses a document with them, so the engine may be deployed before or after it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub doc_faces: bool,
    /// A video from an idea (`docs/phase3-faceless.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faceless: Option<Spec>,
    /// A video from an idea: the most it may cost us, over all its steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_usd: Option<f64>,
}

/// The edited clip a job of kind "edit" renders (`docs/phase2-editing.md`). What the earlier job made is only read.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Edit {
    /// The earlier job's folder, the same person's: `u/<userId>/j/<id>/`.
    pub source_prefix: String,
    /// Which of its clips was edited.
    pub clip: usize,
    /// The edited clip file, in this job's own folder.
    pub clip_key: String,
    /// The stored file of each asset the edit's overlays show, by the asset's id: this user's own b-roll
    /// (`u/<userId>/broll/<asset>.mp4`, the asset's id starting `broll_`) and brand logo (`u/<userId>/brand/logo-<hex>.<ext>`, as `brand_logo`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub assets: BTreeMap<String, String>,
}

/// The asset of an edit document that is the person's brand logo.
pub const LOGO_ASSET: &str = "brand_logo";
/// The most assets an edit brings.
const MOST_ASSETS: usize = 40;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Source {
    Youtube { url: String },
    Upload {
        key: String,
        /// The person's own name for the file, when it titles what is made of it (the key is the store's own).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// "edit_full": the files that `fetch` joins, in this order, into the recording at `key`. None for one file.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        takes: Vec<String>,
    },
    /// No video at all: one is made from an idea.
    Faceless,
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
    /// The upload is one of several to be joined, so one with no sound is not refused (its part gets silence).
    #[serde(default, rename = "silentOk")]
    pub silent_ok: bool,
    #[serde(default)]
    pub grant: Option<BTreeMap<String, Access>>,
    /// `grant`: "probe". Read before this is, and named here only so that it is allowed.
    #[serde(default, rename = "for")]
    pub _for: Option<String>,
}

/// The job kinds that make a video from an idea.
pub const SCRIPT_KIND: &str = "faceless_script";
pub const VIDEO_KIND: &str = "faceless";
/// No job of one video is given more than this to spend.
const MOST_MAX_USD: f64 = 1.0;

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
            Source::Upload { key, takes, .. } => {
                let owner = upload_owner(key, user)?;
                if takes.is_empty() {
                    return Ok(());
                }
                if !(2..=tighten::most_takes()).contains(&takes.len()) {
                    return Err(bad("The number of files to join is not one."));
                }
                for (n, take) in takes.iter().enumerate() {
                    // All of one person, each once, and none of them where the joined recording is written.
                    upload_owner(take, Some(owner))?;
                    if take == key || takes[..n].contains(take) {
                        return Err(bad("A file to join is there twice."));
                    }
                }
            }
            // Nothing to fetch, and nobody's.
            Source::Faceless => {}
        }
        Ok(())
    }
}

/// Whose upload `key` is (`u/<owner>/uploads/<upload>/<name>`), who must be `user` when one is named.
fn upload_owner<'a>(key: &'a str, user: Option<&str>) -> anyhow::Result<&'a str> {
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
    Ok(owner)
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
        if !self.takes().is_empty() && !self.whole() {
            return Err(bad("Only a whole recording is joined from several files."));
        }
        self.check_edit()?;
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

    fn check_edit(&self) -> anyhow::Result<()> {
        if self.auto_edit.is_some() && !self.whole() {
            return Err(bad("The kind of job is not one."));
        }
        if matches!(self.kind.as_deref(), Some(SCRIPT_KIND | VIDEO_KIND)) {
            return self.check_faceless();
        }
        if self.faceless.is_some() || self.max_usd.is_some() || matches!(self.source, Source::Faceless) {
            return Err(bad("The kind of job is not one."));
        }
        let edit = match (self.kind.as_deref(), &self.edit) {
            (None, None) => return Ok(()),
            (Some("edit_full"), None) if matches!(self.source, Source::Upload { .. }) => return Ok(()),
            (Some("edit"), Some(edit)) => edit,
            _ => return Err(bad("The kind of job is not one.")),
        };
        if self.source_id(edit).is_none_or(|id| id == self.job_id) {
            return Err(bad("The edited clip is not of this user's earlier job."));
        }
        if edit.clip == 0 || edit.clip > MOST_CLIPS || edit.clip_key != self.key("edit.json") {
            return Err(bad("The edited clip is not one."));
        }
        if edit.assets.len() > MOST_ASSETS || !edit.assets.iter().all(|(asset, key)| self.own_asset(asset, key)) {
            return Err(bad("A picture or video of the edit is not this user's."));
        }
        if !self.max_seconds.is_some_and(|most| most.is_finite() && most > 0.0) {
            return Err(bad("How long the edit may be was not said."));
        }
        Ok(())
    }

    /// A job that makes a video from an idea says what of, how long it may run and what it may cost.
    fn check_faceless(&self) -> anyhow::Result<()> {
        let (Some(spec), None, Source::Faceless) = (&self.faceless, &self.edit, &self.source) else {
            return Err(bad("The kind of job is not one."));
        };
        let asked = match self.kind.as_deref() {
            Some(SCRIPT_KIND) => spec.idea.is_some() && spec.script_key.is_none(),
            _ => spec.idea.is_none() && spec.script_key.as_deref() == Some(self.key(faceless::SCRIPT_FILE).as_str()),
        };
        if !asked || !spec.sound() {
            return Err(bad("What the video is to be was not said."));
        }
        let within = |value: Option<f64>, most: f64| value.is_some_and(|value| value > 0.0 && value <= most);
        if !within(self.max_usd, MOST_MAX_USD) || !within(self.max_seconds, 120.0) {
            return Err(bad("How long and how dear the video may be was not said."));
        }
        Ok(())
    }

    /// Whether the job makes a whole recording tight.
    pub fn whole(&self) -> bool {
        self.kind.as_deref() == Some("edit_full")
    }

    /// The files the recording is joined from: none when it is one file.
    pub fn takes(&self) -> &[String] {
        match &self.source {
            Source::Upload { takes, .. } => takes,
            Source::Youtube { .. } | Source::Faceless => &[],
        }
    }

    /// Whether `key` is where this user's file for `asset` may be. A key, never an address.
    fn own_asset(&self, asset: &str, key: &str) -> bool {
        if !clips::is_asset_id(asset) {
            return false;
        }
        let user = &self.user_id;
        if asset == LOGO_ASSET {
            let name = key.strip_prefix(&format!("u/{user}/brand/logo-")).and_then(|name| name.split_once('.'));
            return name.is_some_and(|(hex, kind)| (8..=64).contains(&hex.len()) && hex.chars().all(|c| c.is_ascii_hexdigit()) && ["png", "jpg", "webp"].contains(&kind));
        }
        asset.starts_with("broll_") && key == format!("u/{user}/broll/{asset}.mp4")
    }

    /// The id of the earlier job an edit is of, when its folder is one of this user's jobs.
    fn source_id<'a>(&self, edit: &'a Edit) -> Option<&'a str> {
        let id = edit.source_prefix.strip_prefix(&format!("u/{}/j/", self.user_id))?.strip_suffix('/')?;
        is_id(id).then_some(id)
    }

    /// The job whose video this is: the earlier one for an edit, this one otherwise.
    pub fn video_job(&self) -> &str {
        self.edit.as_ref().and_then(|edit| self.source_id(edit)).unwrap_or(&self.job_id)
    }

    /// A key of what was made of the video (`video.json`, the sound, the words, the picks): the earlier job's for an edit.
    pub fn source_key(&self, name: &str) -> String {
        format!("u/{}/j/{}/{name}", self.user_id, self.video_job())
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
            Source::Upload { .. } | Source::Faceless => None,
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
        Job { job_id: "j1".into(), user_id: "u1".into(), r2_prefix: "u/u1/j/j1".into(), source, options: Options::default(), max_seconds: None, kind: None, edit: None, auto_edit: None, doc_faces: false, faceless: None, max_usd: None }
    }

    #[test]
    fn an_edit_brings_only_this_users_own_footage_and_logo_by_key() {
        let mut good = job(Source::Youtube { url: "https://youtu.be/dQw4w9WgXcQ".into() });
        good.kind = Some("edit".into());
        good.max_seconds = Some(60.0);
        good.edit = Some(Edit { source_prefix: "u/u1/j/j0/".into(), clip: 1, clip_key: "u/u1/j/j1/edit.json".into(), assets: BTreeMap::new() });
        let with = |asset: &str, key: &str| {
            let mut job = good.clone();
            job.edit.as_mut().unwrap().assets.insert(asset.into(), key.into());
            job.check().is_ok()
        };
        assert!(with("broll_pexels_7", "u/u1/broll/broll_pexels_7.mp4"));
        assert!(with("broll_up_0123456789abcdef", "u/u1/broll/broll_up_0123456789abcdef.mp4"));
        assert!(with("brand_logo", "u/u1/brand/logo-0123456789abcdef.png"));
        for (asset, key) in [
            ("broll_pexels_7", "u/u2/broll/broll_pexels_7.mp4"),
            ("broll_pexels_7", "u/u1/broll/other.mp4"),
            ("broll_pexels_7", "u/u1/j/../broll/broll_pexels_7.mp4"),
            ("broll_pexels_7", "u/u1/j/j9/broll/slot-1.mp4"),
            ("broll_pexels_7", "gallery/broll_pexels_7.mp4"),
            ("broll_pexels_7", "https://videos.pexels.com/7.mp4"),
            ("broll_pexels_7", "u/u1/uploads/a1/talk.mp4"),
            ("talk", "u/u1/broll/talk.mp4"),
            ("brand_logo", "u/u2/brand/logo-0123456789abcdef.png"),
            ("brand_logo", "u/u1/brand/upload"),
            ("brand_logo", "u/u1/brand/logo-0123456789abcdef.svg"),
            ("brand_logo", "u/u1/brand/logo-../../x.png"),
            ("../x", "u/u1/broll/../x.mp4"),
        ] {
            assert!(!with(asset, key), "{asset} {key}");
        }
    }

    #[test]
    fn an_edit_reads_only_its_users_earlier_job_and_its_own_clip_file() {
        let mut good = job(Source::Youtube { url: "https://youtu.be/dQw4w9WgXcQ".into() });
        good.kind = Some("edit".into());
        good.max_seconds = Some(60.0);
        good.edit = Some(Edit { source_prefix: "u/u1/j/j0/".into(), clip: 2, clip_key: "u/u1/j/j1/edit.json".into(), assets: BTreeMap::new() });
        good.check().unwrap();
        assert_eq!(good.video_job(), "j0");
        assert_eq!((good.source_key("audio"), good.key("audio")), ("u/u1/j/j0/audio".into(), "u/u1/j/j1/audio".into()));
        for prefix in ["u/u2/j/j0/", "u/u1/j/j1/", "u/u1/j/../", "u/u1/j/j0", "u/u1/j/j0/x/", "cache/yt/x/", "u/u1/uploads/a1/"] {
            let mut bad = good.clone();
            bad.edit.as_mut().unwrap().source_prefix = prefix.into();
            assert!(bad.check().is_err(), "{prefix}");
        }
        for key in ["u/u1/j/j0/edit.json", "u/u1/j/j1/clips/1.json", "u/u2/j/j1/edit.json"] {
            let mut bad = good.clone();
            bad.edit.as_mut().unwrap().clip_key = key.into();
            assert!(bad.check().is_err(), "{key}");
        }
        let change = |change: fn(&mut Job)| {
            let mut bad = good.clone();
            change(&mut bad);
            assert!(bad.check().is_err());
        };
        change(|job| job.edit.as_mut().unwrap().clip = 0);
        change(|job| job.edit.as_mut().unwrap().clip = 61);
        change(|job| job.max_seconds = None);
        change(|job| job.kind = None);
        change(|job| job.kind = Some("ai_edit".into()));
        change(|job| job.edit = None);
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
        assert!(job(Source::Upload { key: "u/u1/uploads/a1/talk.mp4".into(), name: None, takes: vec![] }).check().is_ok());
        for key in ["u/u2/uploads/a1/talk.mp4", "u/u1/uploads/../../u2/x", "u/u1/uploads/a1/b/c", "u/u1/j/other/audio"] {
            assert!(job(Source::Upload { key: key.into(), name: None, takes: vec![] }).check().is_err(), "{key}");
        }
        // Several files, joined: each this user's, each once, and only for a whole recording.
        let takes = |takes: &[&str], kind: Option<&str>| {
            let mut job = job(Source::Upload { key: "u/u1/uploads/j1/joined.mp4".into(), name: None, takes: takes.iter().map(|take| take.to_string()).collect() });
            job.kind = kind.map(String::from);
            job.check().is_ok()
        };
        let (one, two) = ("u/u1/uploads/a1/video.mp4", "u/u1/uploads/a2/video.mov");
        assert!(takes(&[one, two], Some("edit_full")));
        assert!(!takes(&[one, two], None));
        for bad in [&[one][..], &[one, one], &[one, "u/u2/uploads/a2/video.mp4"], &[one, "u/u1/j/j0/audio"], &[one, "u/u1/uploads/j1/joined.mp4"], &[one, "u/u1/uploads/../x"]] {
            assert!(!takes(bad, Some("edit_full")), "{bad:?}");
        }
        let many: Vec<String> = (0..=tighten::most_takes()).map(|n| format!("u/u1/uploads/a{n}/video.mp4")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert!(takes(&many[1..], Some("edit_full")) && !takes(&many, Some("edit_full")));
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
        let upload = |key: &str| Source::Upload { key: key.into(), name: None, takes: vec![] }.check(None).is_ok();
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
