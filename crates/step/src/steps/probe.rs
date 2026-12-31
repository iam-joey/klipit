//! `probe`: how long a video is, its title and its picture size, asked before any credits are held. Nothing of the video
//! is downloaded: what is said of a link is read by yt-dlp, and an upload is looked at through its signed address.

use anyhow::Result;
use clipkit_engine::intake::ytdlp;
use clipkit_engine::problem::{Code, Problem};
use serde_json::{json, Value};

use crate::job::{youtube_id, Source};
use crate::media;
use crate::steps::fetch;
use crate::store::Store;
use crate::work::Work;

/// `store` is only there for an upload.
pub fn run(source: &Source, store: Option<&Store>, work: &Work) -> Result<Value> {
    match source {
        Source::Youtube { url } => {
            let id = youtube_id(url).ok_or_else(|| Problem::new(Code::BadInput, "That is not a link to a YouTube video."))?;
            // Rebuilt from the id, as `fetch` does: yt-dlp is never handed anything else a person typed.
            let info = work.time("lookup", || ytdlp::details(&format!("https://www.youtube.com/watch?v={id}")))?;
            let seconds = info["duration"].as_f64().filter(|seconds| *seconds > 0.0);
            let seconds = seconds.ok_or_else(|| Problem::new(Code::LiveStream, "This video has no length yet: it is live, or has not started."))?;
            Ok(json!({ "durationSeconds": seconds, "title": info["title"], "width": info["width"], "height": info["height"] }))
        }
        Source::Upload { key } => {
            let store = store.ok_or_else(|| Problem::new(Code::BadInput, "No object store is set."))?;
            if !store.exists(key)? {
                return Err(Problem::new(Code::NotFound, "That upload is not there.").fix("Upload the file again.").into());
            }
            let look = work.time("lookup", || media::look(&store.link(key)?))?;
            fetch::acceptable(look.streams, (look.has_audio, look.has_video), (look.width, look.height))?;
            Ok(json!({ "durationSeconds": look.duration, "title": fetch::stem_of(key).0, "width": look.width, "height": look.height }))
        }
    }
}
