//! The music library: folders of tracks with a `tracks.json` that says what each is (title, family, the moods it fits, tempo,
//! licence, where it came from), and the choice of a track by id or by any sound file a person picks.
//!
//! The clips' music is chosen from the person's music folder (the `music_folder` setting) and only from it: its audio files, those
//! `tracks.json` lists with the moods it gives them, the others taken as songs for hype and inspiring clips under the name the file
//! gives itself. A development build reads `CLIPKIT_MUSIC_TEST` as that folder when it is set. With no folder there is no music.
//!
//! Also known by id, for a person who names one: the beds that ship with the app (`music` in its `Resources`; a development build
//! also knows `sounds/music` in the repository) and `music` in Clipkit's home folder. They are never chosen for a clip.
//! The app ships only tracks that may be redistributed (`check-bundle` refuses an app that holds a private one); the
//! person's own songs are never shipped.

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::beats::{analyse, Analysis, LISTEN_SECONDS};
use super::dsp::{decode, mono, RATE};
use super::mood::Mood;
#[cfg(feature = "private-music")]
use super::songs;
use crate::clips::ClipFile;
use crate::problem::{Code, Problem};
use crate::tools;
use crate::{paths, settings};

pub const FOLDER: &str = "music";
pub const TRACKS_FILE: &str = "tracks.json";
/// The licence of a track that may only be listened to on the machine of the person who made the test library.
pub const PRIVATE_TEST: &str = "private test only";
/// The variable that names a private test library (development builds only).
#[cfg(debug_assertions)]
pub const TEST_ENV: &str = "CLIPKIT_MUSIC_TEST";
/// The sound files a music folder is read for.
const SOUND_FILES: [&str; 6] = ["m4a", "mp3", "wav", "aac", "flac", "aiff"];
/// The licence of a song that is in the person's folder without a list entry.
const OWN: &str = "the person's own";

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
    /// Who made it, when known (a list may say, else the file's own tags).
    #[serde(default)]
    pub artist: Option<String>,
    /// One of [`FAMILIES`], or another word the person's own library uses. Older lists call it `mood`.
    #[serde(alias = "mood", default = "unknown")]
    pub family: String,
    /// The moods of a clip the track fits (a track can fit several). A track with none is never picked by mood.
    #[serde(default)]
    pub moods: Vec<Mood>,
    pub bpm: Option<f64>,
    /// The licence the track may be used under, such as "CC0 1.0" or "CC BY 4.0 (credit the artist)".
    #[serde(default)]
    pub licence: String,
    /// Where it came from: a link, or how it was made.
    #[serde(default)]
    pub source: String,
    /// The sound file, in the same folder.
    pub file: String,
}

fn unknown() -> String {
    "unknown".into()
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
    /// From the person's music folder: the only tracks that are chosen for a clip.
    pub mine: bool,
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
            library.tracks.push(Listed {
                track,
                path,
                mine: false,
            });
        }
        Ok(library)
    }

    /// The person's music folder and whether it is the development test library: the one the settings name, or in a development
    /// build `CLIPKIT_MUSIC_TEST` when it is set. `None`: no music.
    pub fn music_folder(home: &Path) -> Option<(PathBuf, bool)> {
        // The public build has no music: no folder is ever read.
        if !cfg!(feature = "private-music") {
            return None;
        }
        // Unit tests see only what they are given, whatever the shell they run from has set.
        #[cfg(debug_assertions)]
        if let Some(test) = std::env::var_os(TEST_ENV).filter(|_| !cfg!(test)) {
            return Some((PathBuf::from(test), true));
        }
        settings::music_folder(home).map(|folder| (folder, false))
    }

    /// The tracks that ship with the app, the person's own in `home` (which replace a shipped one of the same id) and the music folder's
    /// songs; only the last are `mine`, the ones chosen for a clip.
    pub fn open(home: &Path) -> Result<Self> {
        // The public build has no music: an empty library, so no bed or song is ever found.
        if !cfg!(feature = "private-music") {
            return Ok(Self::default());
        }
        let folder = Self::music_folder(home);
        Self::open_with(
            home,
            folder
                .as_ref()
                .map(|(folder, test)| (folder.as_path(), *test)),
        )
    }

    fn open_with(home: &Path, mine: Option<(&Path, bool)>) -> Result<Self> {
        let mut library = Self::default();
        let shipped = if cfg!(test) {
            dev_folder()
        } else {
            tools::shipped_file(FOLDER).or_else(dev_folder)
        };
        let mut found = Vec::new();
        for folder in shipped.into_iter().chain([home.join(FOLDER)]) {
            found.extend(Self::load(&folder)?.tracks);
        }
        if let Some((folder, test)) = mine {
            found.extend(Self::songs_in(home, folder, test)?);
        }
        for listed in found {
            library
                .tracks
                .retain(|have| have.track.id != listed.track.id);
            library.tracks.push(listed);
        }
        Ok(library)
    }

    /// The songs of a music folder: what its `tracks.json` lists, then each sound file it does not list, as a song for hype and inspiring
    /// clips named by the file's own tags or its name. In the development test library, only the songs the founder approved.
    fn songs_in(home: &Path, folder: &Path, test: bool) -> Result<Vec<Listed>> {
        let mut songs = Self::load(folder)?.tracks;
        let listed: Vec<String> = songs
            .iter()
            .map(|listed| listed.track.file.clone())
            .collect();
        #[cfg(feature = "private-music")]
        if test {
            songs.retain(|listed| {
                !listed.track.is_private() || songs::find(&listed.track.id).is_some()
            });
        }
        #[cfg(not(feature = "private-music"))]
        let _ = test;
        let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| SOUND_FILES.contains(&ext.to_lowercase().as_str()))
            })
            .collect();
        files.sort();
        for path in files {
            let name = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            if name.starts_with('.') || listed.contains(&name) {
                continue;
            }
            let stem = path
                .file_stem()
                .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
            let mut id = slug(&stem);
            while songs.iter().any(|have| have.track.id == id) {
                id.push_str("-2");
            }
            let tags = tags_of(home, &path);
            songs.push(Listed {
                track: Track {
                    id,
                    title: tags.title.unwrap_or_else(|| stem.replace(['-', '_'], " ")),
                    artist: tags.artist,
                    family: unknown(),
                    moods: vec![Mood::Hype, Mood::Inspiring],
                    bpm: None,
                    licence: OWN.into(),
                    source: folder.display().to_string(),
                    file: name,
                },
                path,
                mine: false,
            });
        }
        for listed in &mut songs {
            listed.mine = true;
        }
        Ok(songs)
    }

    /// The songs of the music folder, which are all that is chosen for a clip.
    pub fn mine(&self) -> impl Iterator<Item = &Listed> {
        self.tracks.iter().filter(|listed| listed.mine)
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

    /// The clip as it is heard: without its music when the track is not to be found (the music folder was taken away or the song moved), so that
    /// it is made with no music instead of not at all.
    pub fn heard(&self, clip: &ClipFile) -> ClipFile {
        let mut heard = clip.clone();
        if heard
            .music
            .as_ref()
            .is_some_and(|music| self.file(&music.track).is_err())
        {
            heard.music = None;
        }
        heard
    }

    /// The file a clip's `track` setting names (an id or a full path).
    pub fn file(&self, track: &str) -> Result<PathBuf> {
        self.resolve(track).map(|(_, file)| file)
    }
}

/// A file name as an id: lower case letters and digits, one dash between the words.
fn slug(name: &str) -> String {
    let words: Vec<String> = name
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(String::from)
        .collect();
    if words.is_empty() {
        "song".into()
    } else {
        words.join("-")
    }
}

/// What a sound file says about itself.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Tags {
    title: Option<String>,
    artist: Option<String>,
}

/// The title and artist in a sound file's tags, read once and kept in `home` by where the file is and when it was last changed.
fn tags_of(home: &Path, file: &Path) -> Tags {
    use sha2::{Digest, Sha256};
    let Ok(meta) = std::fs::metadata(file) else {
        return Tags::default();
    };
    let changed = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok());
    let key = format!("{}|{}|{:?}", file.display(), meta.len(), changed);
    let kept = home.join("music-cache").join(format!(
        "{}-tags.json",
        hex(&Sha256::digest(key.as_bytes())[..8])
    ));
    if let Some(known) = paths::read_json::<Tags>(&kept) {
        return known;
    }
    let found = read_tags(file).unwrap_or_default();
    if let Ok(text) = serde_json::to_string(&found) {
        let _ = paths::write_atomic(&kept, &text);
    }
    found
}

fn read_tags(file: &Path) -> Option<Tags> {
    let mut command = std::process::Command::new(crate::intake::media::tool("ffprobe").ok()?);
    command
        .args([
            "-v",
            "error",
            "-show_entries",
            "format_tags=title,artist",
            "-of",
            "json",
        ])
        .arg(file);
    let output =
        crate::process::run(&mut command, None, std::time::Duration::from_secs(30)).ok()?;
    let json: serde_json::Value = serde_json::from_str(&output.stdout).ok()?;
    let tags = json.pointer("/format/tags")?.as_object()?;
    let tag = |name: &str| {
        tags.iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .and_then(|(_, value)| value.as_str())
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
    };
    Some(Tags {
        title: tag("title"),
        artist: tag("artist"),
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn stamp(file: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(std::fs::read(file)?);
    Ok(hex(&digest[..8]))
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

#[cfg(all(test, feature = "private-music"))]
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
    fn a_music_folder_gives_the_songs_it_lists_and_the_other_sound_files_as_hype_and_inspiring_songs(
    ) {
        let (home, folder) = (scratch("music-own-home"), scratch("music-own"));
        for file in ["a.wav", "Mixed Case_Song.MP3", ".hidden.m4a", "notes.txt"] {
            std::fs::write(folder.join(file), b"x").unwrap();
        }
        let listed = entry("a", "a.wav")
            .replace("\"chill\"", "\"chill\",\"funny\"")
            .replace(
                "\"title\":\"T\"",
                "\"title\":\"Real Title\",\"artist\":\"Ann\"",
            );
        std::fs::write(
            folder.join(TRACKS_FILE),
            format!(r#"{{"tracks":[{listed}]}}"#),
        )
        .unwrap();
        let library = Library::open_with(&home, Some((&folder, false))).unwrap();
        let mine: Vec<&str> = library
            .mine()
            .map(|listed| listed.track.id.as_str())
            .collect();
        assert_eq!(mine, ["a", "mixed-case-song"]);
        let a = &library.find("a").unwrap().track;
        assert_eq!(
            (a.title.as_str(), a.artist.as_deref(), a.moods.clone()),
            ("Real Title", Some("Ann"), vec![Mood::Chill, Mood::Funny])
        );
        let other = &library.find("mixed-case-song").unwrap().track;
        assert_eq!(
            (
                other.title.as_str(),
                other.artist.as_deref(),
                other.family.as_str()
            ),
            ("Mixed Case Song", None, "unknown")
        );
        assert_eq!(other.moods, [Mood::Hype, Mood::Inspiring]);
        // The beds that ship are known by id but are not the person's songs.
        assert!(library.tracks.iter().any(|listed| !listed.mine));
        assert!(library
            .find("dance-floor")
            .is_some_and(|listed| !listed.mine));
        // Without a folder there are no songs of the person's.
        assert_eq!(Library::open_with(&home, None).unwrap().mine().count(), 0);
    }

    #[test]
    fn a_clip_whose_song_is_gone_is_heard_without_music() {
        let home = scratch("music-heard");
        let folder = crate::music::testing::own_songs(
            &home,
            "music-heard-songs",
            &[("a", "A", None, "hype")],
        );
        let mut clip = crate::clips::tests::made();
        clip.set_music(crate::clips::Music::new("a")).unwrap();
        let library = Library::open(&home).unwrap();
        assert!(library.heard(&clip).music.is_some());
        std::fs::remove_dir_all(&folder).unwrap();
        let library = Library::open(&home).unwrap();
        assert!(library.heard(&clip).music.is_none());
        assert!(clip.music.is_some(), "the clip itself is not changed");
        // A sound file of the person's own is a track too.
        clip.set_music(crate::clips::Music::new(
            home.join("settings.json").to_str().unwrap(),
        ))
        .unwrap();
        assert!(library.heard(&clip).music.is_some());
    }

    #[test]
    fn a_song_without_a_list_entry_is_named_by_the_tags_in_its_file_and_they_are_read_once() {
        let Ok(ffmpeg) = crate::intake::media::tool("ffmpeg") else {
            return;
        };
        let (home, folder) = (scratch("music-tags-home"), scratch("music-tags"));
        let made = std::process::Command::new(ffmpeg)
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
                "-metadata",
                "title=Tagged Title",
                "-metadata",
                "artist=Tagged Artist",
            ])
            .arg(folder.join("some-file.m4a"))
            .status()
            .unwrap();
        assert!(made.success());
        let library = Library::open_with(&home, Some((&folder, false))).unwrap();
        let song = &library.find("some-file").unwrap().track;
        assert_eq!(
            (song.title.as_str(), song.artist.as_deref()),
            ("Tagged Title", Some("Tagged Artist"))
        );
        // The tags are kept: read again, the file is not asked.
        assert_eq!(
            std::fs::read_dir(home.join("music-cache")).unwrap().count(),
            1
        );
        assert_eq!(
            Library::open_with(&home, Some((&folder, false)))
                .unwrap()
                .find("some-file")
                .unwrap()
                .track,
            *song
        );
    }

    #[test]
    fn the_folder_is_the_one_the_settings_name_and_a_folder_that_is_gone_has_no_songs() {
        let home = scratch("music-setting");
        assert_eq!(Library::open(&home).unwrap().mine().count(), 0);
        let folder = crate::music::testing::own_songs(
            &home,
            "music-setting-songs",
            &[("a", "A", None, "hype")],
        );
        assert_eq!(Library::music_folder(&home), Some((folder.clone(), false)));
        assert_eq!(Library::open(&home).unwrap().mine().count(), 1);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(Library::open(&home).unwrap().mine().count(), 0);
    }

    #[test]
    fn the_development_test_library_gives_only_the_songs_the_founder_liked() {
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
        let with = Library::open_with(&home, Some((&test, true))).unwrap();
        // A liked song is there; a song nobody liked is left out of the library altogether (and its file is not taken up as an unlisted one).
        assert!(with.find("go-style-knoa").is_some_and(|listed| listed.mine));
        assert!(with.find("experience-einaudi").is_none());
        // The shipped tracks stay shippable; the private one is not among them.
        assert!(with
            .shippable()
            .all(|listed| listed.track.id != "go-style-knoa"));
        assert_eq!(with.shippable().count(), without.tracks.len());
        // A folder the person chose is theirs: nothing is left out.
        let own = Library::open_with(&home, Some((&test, false))).unwrap();
        assert!(own.find("experience-einaudi").is_some());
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
