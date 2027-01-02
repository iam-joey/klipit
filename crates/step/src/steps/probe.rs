//! `probe`: how long a video is, its title and its picture size, asked before any credits are held. Nothing of a link is
//! downloaded (yt-dlp reads what is said of it); an upload is read through its signed address, and nothing of it is kept.

use std::time::Duration;

use anyhow::Result;
use clipkit_engine::intake::ytdlp;
use clipkit_engine::problem::{Code, Problem};
use serde_json::{json, Value};

use crate::job::{youtube_id, Source};
use crate::media;
use crate::steps::fetch;
use crate::store::Store;
use crate::work::Work;

/// The longest the packets are read for: `probe` as a whole has under 20 s.
const SCAN_WITHIN: Duration = Duration::from_secs(10);
/// The longest one frame is tried for.
const DECODE_WITHIN: Duration = Duration::from_secs(4);

/// `store` is only there for an upload. `silent_ok`: one file of several to be joined, which may have no sound.
pub fn run(source: &Source, silent_ok: bool, store: Option<&Store>, work: &Work) -> Result<Value> {
    match source {
        Source::Youtube { url } => {
            let id = youtube_id(url).ok_or_else(|| Problem::new(Code::BadInput, "That is not a link to a YouTube video."))?;
            // Rebuilt from the id, as `fetch` does: yt-dlp is never handed anything else a person typed.
            let info = work.time("lookup", || ytdlp::details(&format!("https://www.youtube.com/watch?v={id}")))?;
            let seconds = info["duration"].as_f64().filter(|seconds| *seconds > 0.0);
            let seconds = seconds.ok_or_else(|| Problem::new(Code::LiveStream, "This video has no length yet: it is live, or has not started."))?;
            Ok(json!({ "durationSeconds": seconds, "title": info["title"], "width": info["width"], "height": info["height"] }))
        }
        Source::Faceless => Err(Problem::new(Code::BadInput, "There is no video to look at.").into()),
        Source::Upload { key, .. } => {
            let store = store.ok_or_else(|| Problem::new(Code::BadInput, "No object store is set."))?;
            if !store.exists(key)? {
                return Err(Problem::new(Code::NotFound, "That upload is not there.").fix("Upload the file again.").into());
            }
            let address = store.link(key)?;
            let look = work.time("lookup", || media::look(&address))?;
            fetch::acceptable(look.streams, (look.has_audio || silent_ok, look.has_video), (look.width, look.height))?;
            work.time("decode", || media::decodes(&address, DECODE_WITHIN))?;
            // The header's length is the uploader's claim: the sound's packets are counted too, and the longer is the price.
            // A file too big to read through in time is priced by its header, and `fetch` refuses it if that was a lie.
            let real = work.time("scan", || Ok(media::scan(&address, SCAN_WITHIN)))?;
            let seconds = real.map_or(look.duration, |real| real.max(look.duration));
            Ok(json!({ "durationSeconds": seconds, "title": fetch::stem_of(key).0, "width": look.width, "height": look.height, "sound": look.has_audio, "hdr": look.hdr }))
        }
    }
}
