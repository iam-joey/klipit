//! The music library: a folder of tracks with a `tracks.json` that says what each is (title, family, the moods it fits, tempo,
//! licence, where it came from), and the choice of a track by id or by any sound file a person picks.
//!
//! Two folders are read: the one that ships with the app (`music` in its `Resources`; a development build also knows
//! `sounds/music` in the repository) and the person's own, `music` in Clipkit's home folder. A track of the person's own
//! folder with the same id wins. The app ships only tracks that may be redistributed, and each one's licence is in its entry.
//!
//! A development build also reads a folder of commercial songs for private listening when `CLIPKIT_MUSIC_TEST` names it (its
//! tracks are licensed [`PRIVATE_TEST`]). A release build never looks at that variable, the folder is outside the repository,
//! and `check-bundle` refuses an app that holds such a track, so none of it can ship.

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::beats::{analyse, Analysis, LISTEN_SECONDS};
use super::dsp::{decode, mono, RATE};
use super::mood::Mood;
use super::songs;
use crate::paths;
use crate::problem::{Code, Problem};
use crate::tools;

pub const FOLDER: &str = "music";
pub const TRACKS_FILE: &str = "tracks.json";
/// The licence of a track that may only be listened to on the machine of the person who made the test library.
pub const PRIVATE_TEST: &str = "private test only";
/// The variable that names a private test library (development builds only).
pub const TEST_ENV: &str = "CLIPKIT_MUSIC_TEST";

/// The families the study found the top reels' music falls in (what kind of music a track is; the moods it fits are separate).
pub const FAMILIES: [&str; 5] = [
    "slowed-phonk",
    "hip-hop",
    "pop-dance",
    "piano-strings",
    "cinematic",
];

/// One track of a library, as `tracks.json` lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub id: String,
    pub title: String,
    /// One of [`FAMILIES`], or another word the person's own library uses. Older lists call it `mood`.
    #[serde(alias = "mood")]
    pub family: String,
    /// The moods of a clip the track fits (a track can fit several). A track with none is never picked by mood.
    #[serde(default)]
    pub moods: Vec<Mood>,
    pub bpm: Option<f64>,
    /// The licence the track may be used under, such as "CC0 1.0" or "CC BY 4.0 (credit the artist)".
    pub licence: String,
    /// Where it came from: a link, or how it was made.
    pub source: String,
    /// The sound file, in the same folder.
    pub file: String,
}

impl Track {
    /// Whether this is a commercial song of a private test library, which is only for listening on the Mac that has it.
    pub fn is_private(&self) -> bool {
        self.licence.starts_with(PRIVATE_TEST)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Tracks {
    tracks: Vec<Track>,
}

/// A track found in a library, with where its file is.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub track: Track,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Library {
    pub tracks: Vec<Listed>,
}

fn dev_folder() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    return Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sounds/music"));
    #[cfg(not(debug_assertions))]
    None
}

impl Library {
    /// The tracks of one folder: its `tracks.json` and the files it names. A folder without one has none.
    pub fn load(folder: &Path) -> Result<Self> {
        let file = folder.join(TRACKS_FILE);
        if !file.is_file() {
            return Ok(Self::default());
        }
        let bad = |error: String| {
            Problem::new(
                Code::BadFile,
                format!("The music list {} could not be read.", file.display()),
            )
            .fix("Each track needs an id, title, family, moods (hype, inspiring, emotional, serious, chill, funny), bpm (or null), licence, source and file.")
            .detail(error)
        };
        let text = std::fs::read_to_string(&file).map_err(|error| bad(error.to_string()))?;
        let tracks: Tracks = serde_json::from_str(&text).map_err(|error| bad(error.to_string()))?;
        let mut library = Self::default();
        for track in tracks.tracks {
            if track.id.trim().is_empty() || library.find(&track.id).is_some() {
                return Err(bad(format!(
                    "two tracks are called \"{}\", or one has no id",
                    track.id
                ))
                .into());
            }
            let path = folder.join(&track.file);
            if !path.is_file() {
                return Err(bad(format!("the file {} is not there", track.file)).into());
            }
            library.tracks.push(Listed { track, path });
        }
        Ok(library)
    }

    /// The tracks that ship with the app, then the person's own in `home` (which replace a shipped one of the same id),
    /// and, in a development build, the private test library `CLIPKIT_MUSIC_TEST` names.
    pub fn open(home: &Path) -> Result<Self> {
        // Unit tests see only the repository's own beds, whatever the shell they run from has set.
        #[cfg(debug_assertions)]
        let test = std::env::var_os(TEST_ENV)
            .filter(|_| !cfg!(test))
            .map(PathBuf::from);
        #[cfg(not(debug_assertions))]
        let test: Option<PathBuf> = None;
        Self::open_with(home, test.as_deref())
    }

    fn open_with(home: &Path, test: Option<&Path>) -> Result<Self> {
        let mut library = Self::default();
        let shipped = if cfg!(test) {
            dev_folder()
        } else {
            tools::shipped_file(FOLDER).or_else(dev_folder)
        };
        for folder in shipped
            .into_iter()
            .chain([home.join(FOLDER)])
            .chain(test.map(Path::to_path_buf))
        {
            // A commercial song of the private library is only used when the founder approved it (see `songs`).
            for listed in Self::load(&folder)?.tracks.into_iter().filter(|listed| {
                !listed.track.is_private() || songs::find(&listed.track.id).is_some()
            }) {
                library
                    .tracks
                    .retain(|have| have.track.id != listed.track.id);
                library.tracks.push(listed);
            }
        }
        Ok(library)
    }

    /// The tracks that may be shipped: none that are for private testing.
    pub fn shippable(&self) -> impl Iterator<Item = &Listed> {
        self.tracks
            .iter()
            .filter(|listed| !listed.track.is_private())
    }

    pub fn find(&self, id: &str) -> Option<&Listed> {
        self.tracks.iter().find(|listed| listed.track.id == id)
    }

    /// What `choice` names: a track id of the library, or a sound file of the person's (any path that is a file).
    /// Returns the id or the file's full path as the clip should keep it, and the file.
    pub fn resolve(&self, choice: &str) -> Result<(String, PathBuf)> {
        if let Some(listed) = self.find(choice) {
            return Ok((listed.track.id.clone(), listed.path.clone()));
        }
        let path = Path::new(choice);
        if path.is_file() {
            let full = std::fs::canonicalize(path)?;
            return Ok((full.to_string_lossy().into_owned(), full));
        }
        let ids: Vec<&str> = self
            .tracks
            .iter()
            .map(|listed| listed.track.id.as_str())
            .collect();
        Err(Problem::new(
            Code::BadInput,
            format!("\"{choice}\" is neither a track in the music library nor a sound file."),
        )
        .fix(if ids.is_empty() {
            "Give the path of a sound file (WAV, MP3, M4A).".to_string()
        } else {
            format!(
                "Use one of: {}, or the path of a sound file.",
                ids.join(", ")
            )
        })
        .into())
    }

    /// The file a clip's `track` setting names (an id or a full path).
    pub fn file(&self, track: &str) -> Result<PathBuf> {
        self.resolve(track).map(|(_, file)| file)
    }
}

fn stamp(file: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(std::fs::read(file)?);
    Ok(digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// The beats and the drop of `file`, found once and kept in `home` by what the file holds, so a track is listened to a single time
/// whether it is one of the library's or one the person picked.
pub fn analysis(home: &Path, file: &Path) -> Result<Analysis> {
    let cached = home
        .join("music-cache")
        .join(format!("{}-v2.json", stamp(file)?));
    if let Some(known) = paths::read_json::<Analysis>(&cached) {
        return Ok(known);
    }
    let samples = mono(&decode(file, 0.0, LISTEN_SECONDS, 2)?);
    let found = analyse(&samples, RATE).ok_or_else(|| {
        Problem::new(
            Code::BadFile,
            format!("No beat could be found in {}.", file.display()),
        )
    })?;
    if let Some(folder) = cached.parent() {
        std::fs::create_dir_all(folder)?;
    }
    paths::write_atomic(&cached, &serde_json::to_string(&found)?)?;
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::scratch;

    fn folder_with(label: &str, tracks: &str, files: &[&str]) -> PathBuf {
        let folder = scratch(label);
        for file in files {
            std::fs::write(folder.join(file), b"not really sound").unwrap();
        }
        std::fs::write(folder.join(TRACKS_FILE), tracks).unwrap();
        folder
    }

    fn entry(id: &str, file: &str) -> String {
        format!(
            r#"{{"id":"{id}","title":"T","family":"hip-hop","moods":["chill"],"bpm":90,"licence":"CC0 1.0","source":"made here","file":"{file}"}}"#
        )
    }

    #[test]
    fn a_folder_lists_its_tracks_and_the_own_folder_wins_over_a_shipped_id() {
        let folder = folder_with(
            "music-library",
            &format!(r#"{{"tracks":[{}]}}"#, entry("a", "a.wav")),
            &["a.wav"],
        );
        let library = Library::load(&folder).unwrap();
        assert_eq!(library.find("a").unwrap().track.bpm, Some(90.0));
        // A track is chosen by id, and a person's own file by its path; anything else is named in the refusal.
        assert_eq!(library.resolve("a").unwrap().0, "a");
        let (kept, file) = library
            .resolve(folder.join("a.wav").to_str().unwrap())
            .unwrap();
        assert!(kept.ends_with("a.wav") && file.is_file() && Path::new(&kept).is_absolute());
        let problem = Problem::of(&library.resolve("nope").unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
        assert!(problem.fix.unwrap().contains("a"));
        assert!(Library::load(&scratch("music-empty"))
            .unwrap()
            .tracks
            .is_empty());
    }

    #[test]
    fn the_private_test_library_is_read_only_when_named_and_is_never_shippable() {
        let (home, test) = (scratch("music-home"), scratch("music-private"));
        std::fs::write(test.join("s.m4a"), b"x").unwrap();
        let private = |id: &str| entry(id, "s.m4a").replace("CC0 1.0", PRIVATE_TEST);
        std::fs::write(
            test.join(TRACKS_FILE),
            format!(
                r#"{{"tracks":[{},{}]}}"#,
                private("go-style-knoa"),
                private("experience-einaudi")
            ),
        )
        .unwrap();
        let without = Library::open_with(&home, None).unwrap();
        assert!(without.find("go-style-knoa").is_none());
        let with = Library::open_with(&home, Some(&test)).unwrap();
        // A liked song is there; a song nobody liked is left out of the library altogether.
        assert!(with.find("go-style-knoa").is_some());
        assert!(with.find("experience-einaudi").is_none());
        // The shipped tracks stay shippable; the private one is not among them.
        assert!(with
            .shippable()
            .all(|listed| listed.track.id != "go-style-knoa"));
        assert_eq!(with.shippable().count(), without.tracks.len());
    }

    #[test]
    fn a_list_with_a_missing_file_or_a_repeated_id_is_refused() {
        let missing = folder_with(
            "music-missing",
            &format!(r#"{{"tracks":[{}]}}"#, entry("a", "gone.wav")),
            &[],
        );
        assert!(Library::load(&missing).is_err());
        let twice = folder_with(
            "music-twice",
            &format!(
                r#"{{"tracks":[{},{}]}}"#,
                entry("a", "a.wav"),
                entry("a", "a.wav")
            ),
            &["a.wav"],
        );
        assert!(Library::load(&twice).is_err());
    }

    fn shipped() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sounds/music")
    }

    #[test]
    fn the_shipped_tracks_are_all_redistributable_and_labelled_with_a_family() {
        let library = Library::load(&shipped()).unwrap();
        assert!(library.tracks.len() >= 5);
        for listed in &library.tracks {
            let track = &listed.track;
            assert!(
                track.licence.starts_with("CC0"),
                "{}: {}",
                track.id,
                track.licence
            );
            assert!(
                !track.source.is_empty()
                    && FAMILIES.contains(&track.family.as_str())
                    && !track.moods.is_empty(),
                "{track:?}"
            );
        }
        // The study's families are all there, and every mood has a track (and more than one, so a run of clips can vary).
        for family in FAMILIES {
            assert!(
                library
                    .tracks
                    .iter()
                    .any(|listed| listed.track.family == family),
                "{family}"
            );
        }
        for mood in Mood::ALL {
            let fitting = library
                .tracks
                .iter()
                .filter(|listed| listed.track.moods.contains(&mood))
                .count();
            assert!(fitting >= 2, "{mood:?} has {fitting} track(s)");
        }
    }

    #[test]
    fn a_track_is_listened_to_once_and_the_beats_are_kept_by_what_the_file_holds() {
        if crate::intake::media::tool("ffmpeg").is_err() {
            return;
        }
        let (home, file) = (scratch("music-analysis"), shipped().join("dance-floor.m4a"));
        let found = analysis(&home, &file).unwrap();
        assert!((found.bpm - 124.0).abs() < 2.0, "{}", found.bpm);
        assert!(found.beats.len() > 80);
        let kept: Vec<_> = std::fs::read_dir(home.join("music-cache"))
            .unwrap()
            .collect();
        assert_eq!(kept.len(), 1);
        // The second time it is read back, not worked out: the same answer from the kept file.
        assert_eq!(analysis(&home, &file).unwrap(), found);
    }
}
