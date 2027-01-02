//! The folder a step works in (which is also the engine's home for that run), the settings that make the cloud's clips
//! fast, and the record of where the time and the money went.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use clipkit_engine::intake::{Manifest, Section, VideoInfo};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::checked;
use crate::job::Job;
use crate::store::Store;

/// What `fetch` leaves in `video.json` for the steps after it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Video {
    pub info: VideoInfo,
    /// The name the sound file has in a work folder (`audio.m4a`): its ending says what it is.
    pub audio: String,
    /// For an upload: the container ffmpeg found (`mov`, `matroska`...), which `render` reads the file as.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// For an upload of a whole recording to be made tight: where its picture stops, in seconds of the video, by the packets
    /// that are there. None when that was not looked for or could not be told: such a recording is rendered in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture_end: Option<f64>,
    /// For a recording joined from several files: where each of them starts, in seconds of the video.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub takes: Vec<f64>,
}

/// One cost of a step, in the shape the API's events carry.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub kind: &'static str,
    pub provider: String,
    pub units: f64,
    pub cost_usd: f64,
}

pub struct Work {
    root: PathBuf,
    /// Short-lived files.
    pub scratch: PathBuf,
    /// The engine's home for this run.
    pub home: PathBuf,
    began: Instant,
    timings: Mutex<Vec<(String, f64)>>,
    usage: Mutex<Vec<Usage>>,
}

/// The engine's built-in numbers, which the fast ones are made from.
const LAYOUT_SETTINGS: &str = include_str!("../../engine/src/layouts/settings.json");
const EXPORT_SETTINGS: &str = include_str!("../../engine/src/export/settings.json");

/// The settings files of a step, for `CLIPKIT_STEP_SPEED`: `full` is the engine as it is on a Mac; `fast` (the default)
/// looks for faces less often on a smaller picture, and encodes with a fast x264 preset.
fn speed_settings(speed: &str) -> Result<Option<(Value, Value)>> {
    if speed == "full" {
        return Ok(None);
    }
    let mut layout: Value = serde_json::from_str(LAYOUT_SETTINGS)?;
    layout["scan"]["face_fps"] = json!(3);
    layout["scan"]["blend_fps"] = json!(1);
    layout["scan"]["face_width"] = json!(960);
    let mut export: Value = serde_json::from_str(EXPORT_SETTINGS)?;
    export["final"]["preset"] = json!("veryfast");
    export["final"]["crf"] = json!(19);
    export["final"]["audio_kbps"] = json!(192);
    Ok(Some((layout, export)))
}

impl Work {
    pub fn new() -> Result<Work> {
        let base = std::env::var_os("CLIPKIT_STEP_WORK").map_or_else(std::env::temp_dir, PathBuf::from);
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos());
        let root = base.join(format!("clipkit-step-{}-{stamp}", std::process::id()));
        let (home, scratch) = (root.join("home"), root.join("scratch"));
        std::fs::create_dir_all(&home)?;
        std::fs::create_dir_all(&scratch)?;
        // Set before any thread of the engine starts. Keys come from the environment only, never from a keychain.
        std::env::set_var("CLIPKIT_HOME", &home);
        if std::env::var_os("CLIPKIT_SECRET_STORE").is_none() {
            std::env::set_var("CLIPKIT_SECRET_STORE", "env");
        }
        let speed = std::env::var("CLIPKIT_STEP_SPEED").unwrap_or_else(|_| "fast".into());
        if let Some((layout, export)) = speed_settings(&speed)? {
            std::fs::write(home.join("layout-settings.json"), layout.to_string())?;
            std::fs::write(home.join("export-settings.json"), export.to_string())?;
        }
        Ok(Work { root, home, scratch, began: Instant::now(), timings: Mutex::default(), usage: Mutex::default() })
    }

    /// Does `work` and notes how long it took under `<name>_secs`.
    pub fn time<T>(&self, name: &str, work: impl FnOnce() -> Result<T>) -> Result<T> {
        let began = Instant::now();
        let result = work();
        self.took(name, began.elapsed().as_secs_f64());
        result
    }

    /// How long the step has run.
    pub fn used_so_far(&self) -> std::time::Duration {
        self.began.elapsed()
    }

    pub fn took(&self, name: &str, secs: f64) {
        tracing::info!(part = name, secs = (secs * 100.0).round() / 100.0, "timing");
        self.timings.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push((name.to_string(), secs));
    }

    pub fn cost(&self, kind: &'static str, provider: impl Into<String>, units: f64, cost_usd: f64) {
        self.usage.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(Usage { kind, provider: provider.into(), units, cost_usd });
    }

    /// Notes what went through a proxy while this step ran, in gigabytes (the orchestrator puts the price on it). The
    /// engine counts every try of every download.
    pub fn count_proxied(&self) {
        let bytes = clipkit_engine::intake::ytdlp::take_proxied();
        if bytes > 0 {
            self.cost("proxy", "proxy", bytes as f64 / 1e9, 0.0);
        }
    }

    /// What was noted of one kind of cost.
    pub fn used(&self, kind: &str) -> Vec<Usage> {
        self.usage.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter().filter(|line| line.kind == kind).cloned().collect()
    }

    /// The step's output with its timings and usage.
    pub fn report(&self, mut output: Value) -> Value {
        let mut timings = Map::new();
        for (name, secs) in self.timings.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter() {
            let key = format!("{name}_secs");
            let total = timings.get(&key).and_then(Value::as_f64).unwrap_or(0.0) + secs;
            timings.insert(key, json!((total * 100.0).round() / 100.0));
        }
        timings.insert("total_secs".into(), json!((self.began.elapsed().as_secs_f64() * 100.0).round() / 100.0));
        output["timings"] = Value::Object(timings);
        output["usage"] = json!(*self.usage.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
        output
    }

    /// The job's `video.json`, checked: whoever wrote it is not trusted (`checked.rs`).
    pub fn video(&self, job: &Job, store: &Store) -> Result<Video> {
        checked::video(store.get_json(&job.source_key("video.json"), &self.scratch)?, job)
    }

    /// The engine's work folder for `video`, with its record, holding the parts of the picture given.
    pub fn folder(&self, video: &Video, sections: Vec<Section>) -> Result<PathBuf> {
        let folder = clipkit_engine::paths::videos_dir().join(&video.info.key);
        std::fs::create_dir_all(&folder)?;
        // `video.audio` is the small mono copy for speech to text: what is heard in a video comes from its part (`render`).
        let manifest = Manifest { info: video.info.clone(), audio: Some(video.audio.clone()), speech: clipkit_engine::intake::SPEECH_FILE.into(), sections, voice_in_parts: true };
        std::fs::write(folder.join("video.json"), serde_json::to_string_pretty(&manifest)?)?;
        Ok(folder)
    }

    /// Brings the whole sound into the work folder.
    pub fn audio(&self, job: &Job, store: &Store, video: &Video, folder: &Path) -> Result<PathBuf> {
        let file = folder.join(&video.audio);
        self.time("download_audio", || store.get(&job.source_key("audio"), &file))?;
        Ok(file)
    }

    /// Brings `name` of the job into the work folder, when the job has it. A JSON file that names a path is refused, unless
    /// it is one of words only.
    pub fn bring(&self, job: &Job, store: &Store, name: &str, folder: &Path) -> Result<bool> {
        self.bring_key(store, &job.key(name), name, folder)
    }

    /// `bring`, of what was made of the video: the earlier job's for an edit.
    pub fn bring_source(&self, job: &Job, store: &Store, name: &str, folder: &Path) -> Result<bool> {
        self.bring_key(store, &job.source_key(name), name, folder)
    }

    fn bring_key(&self, store: &Store, key: &str, name: &str, folder: &Path) -> Result<bool> {
        let there = store.exists(key)?;
        if there {
            let file = folder.join(name);
            store.get(key, &file)?;
            if name.ends_with(".json") && !checked::WORDS_ONLY.contains(&name) {
                let checked = std::fs::read(&file).map_err(anyhow::Error::from).and_then(|bytes| checked::no_paths(&serde_json::from_slice(&bytes)?));
                if let Err(error) = checked {
                    std::fs::remove_file(&file)?;
                    return Err(error);
                }
            }
        }
        Ok(there)
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fast_settings_are_the_engines_with_the_slow_parts_turned_down() {
        assert!(speed_settings("full").unwrap().is_none());
        let (layout, export) = speed_settings("fast").unwrap().unwrap();
        assert_eq!(export["final"]["preset"], "veryfast");
        assert_eq!(layout["scan"]["face_fps"], 3);
        // The engine reads them: nothing was renamed under us.
        serde_json::from_value::<clipkit_engine::layouts::settings::Settings>(layout).unwrap();
        serde_json::from_value::<clipkit_engine::export::settings::Settings>(export).unwrap();
    }

    #[test]
    fn what_was_said_or_asked_for_is_not_read_as_a_path() {
        let root = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-step-words-{}", std::process::id())));
        let (bucket, folder) = (root.join("bucket"), root.join("folder"));
        let job: Job = serde_json::from_value(json!({ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/", "source": { "type": "upload", "key": "u/u1/uploads/a1/video.mp4" } })).unwrap();
        let store = Store::Folder(bucket.clone());
        std::fs::create_dir_all(bucket.join("u/u1/j/j1")).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        let work = Work { root: root.join("work"), scratch: root.join("scratch"), home: root.join("home"), began: Instant::now(), timings: Mutex::default(), usage: Mutex::default() };
        for typed in ["~2x faster", "/etc/passwd"] {
            let said = json!({ "made_from": { "model": { "settled": { "instruction": typed }, "chapters": [[0, typed]] } }, "picks": [{ "short_title": typed }] }).to_string();
            for name in checked::WORDS_ONLY {
                std::fs::write(bucket.join(job.key(name)), &said).unwrap();
                assert!(work.bring(&job, &store, name, &folder).unwrap(), "{name}: {typed}");
            }
            // Any other file is still looked through.
            std::fs::write(bucket.join(job.key("cost.json")), json!({ "file": typed }).to_string()).unwrap();
            assert!(work.bring(&job, &store, "cost.json", &folder).is_err(), "{typed}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
