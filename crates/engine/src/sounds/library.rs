//! The sound library: a folder of sound files and a `labels.json` that gives each
//! one a name, a kind and a loudness. The starter set is one of these folders
//! (`sounds/sfx` in the repository, built into the engine), and a person's own
//! folder, such as meme sounds, is the same thing.
//!
//! `loudness` is where the loudest point of the sound lands when it plays at
//! volume 1, in dB below full scale (so -13 is quiet, -4 is loud). The voice is
//! levelled to -14 LUFS, which puts its own peaks at about -2. The file's own level
//! does not matter: each sound is scaled to its label.

use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::intake::media::tool;
use crate::problem::{Code, Problem};
use crate::process::run_bytes;

pub const LABELS_FILE: &str = "labels.json";
/// The folder of the Clipkit home folder that holds a person's own library.
pub const FOLDER: &str = "sounds";
/// Every sound is played at this rate.
pub const RATE: u32 = 48_000;

/// What a sound is for. The rules ask for a kind, never for a particular sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A short low thump: the opening of a clip.
    Hit,
    /// A long low hit: a punchline.
    Boom,
    /// A sweep of air: a jump cut.
    Whoosh,
    /// A tiny blip: a highlighted word.
    Pop,
    /// A bell: a discovery or a win.
    Ding,
    /// Falling notes: a bust or a loss.
    Fail,
    /// Rising noise that ends on its peak: it leads into its moment.
    Riser,
}

impl Kind {
    pub const ALL: [Kind; 7] = [
        Kind::Hit,
        Kind::Boom,
        Kind::Whoosh,
        Kind::Pop,
        Kind::Ding,
        Kind::Fail,
        Kind::Riser,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Hit => "hit",
            Kind::Boom => "boom",
            Kind::Whoosh => "whoosh",
            Kind::Pop => "pop",
            Kind::Ding => "ding",
            Kind::Fail => "fail",
            Kind::Riser => "riser",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Label {
    name: String,
    file: String,
    kind: Kind,
    loudness: f64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Labels {
    sounds: Vec<Label>,
}

/// One sound, ready to play: mono, at [`RATE`], scaled so its loudest point is 1.
#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    pub name: String,
    pub kind: Kind,
    /// Where the loudest point lands, in dB below full scale.
    pub loudness: f64,
    pub samples: Vec<f32>,
}

impl Sound {
    pub fn seconds(&self) -> f64 {
        self.samples.len() as f64 / f64::from(RATE)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Library {
    pub sounds: Vec<Sound>,
}

/// The starter set, built into the engine: the files of `sounds/sfx`.
const STARTER_LABELS: &str = include_str!("../../../../sounds/sfx/labels.json");
const STARTER_FILES: [(&str, &[u8]); 7] = [
    (
        "impact.wav",
        include_bytes!("../../../../sounds/sfx/impact.wav"),
    ),
    (
        "boom.wav",
        include_bytes!("../../../../sounds/sfx/boom.wav"),
    ),
    (
        "whoosh.wav",
        include_bytes!("../../../../sounds/sfx/whoosh.wav"),
    ),
    ("pop.wav", include_bytes!("../../../../sounds/sfx/pop.wav")),
    (
        "ding.wav",
        include_bytes!("../../../../sounds/sfx/ding.wav"),
    ),
    (
        "fail.wav",
        include_bytes!("../../../../sounds/sfx/fail.wav"),
    ),
    (
        "riser.wav",
        include_bytes!("../../../../sounds/sfx/riser.wav"),
    ),
];

impl Library {
    /// The starter set.
    pub fn starter() -> Result<Self> {
        let labels: Labels = serde_json::from_str(STARTER_LABELS)?;
        Self::build(labels, |file| {
            let bytes = STARTER_FILES
                .iter()
                .find(|(name, _)| *name == file)
                .map(|(_, bytes)| *bytes);
            bytes.and_then(parse_wav).ok_or_else(|| {
                Problem::new(
                    Code::BadFile,
                    format!("The built-in sound {file} cannot be read."),
                )
                .into()
            })
        })
    }

    /// The library in `folder`: its labels file and the sound files it names.
    pub fn load(folder: &Path) -> Result<Self> {
        let labels_file = folder.join(LABELS_FILE);
        let text = std::fs::read_to_string(&labels_file).map_err(|error| Problem::new(Code::BadFile, format!("The sound library {} has no readable {LABELS_FILE}.", folder.display())).fix("A sound library is a folder of sound files with a labels.json that names each one and gives its kind and loudness.").detail(error.to_string()))?;
        let labels: Labels = serde_json::from_str(&text).map_err(|error| {
            Problem::new(
                Code::BadFile,
                format!(
                    "The labels file {} could not be read.",
                    labels_file.display()
                ),
            )
            .fix(format!(
                "Each sound needs a name, a file, a kind ({}) and a loudness.",
                Kind::ALL.map(Kind::name).join(", ")
            ))
            .detail(error.to_string())
        })?;
        Self::build(labels, |file| decode(&folder.join(file)))
    }

    /// The library to use: the person's own in `sounds` inside `home` when there is one, otherwise the starter set.
    pub fn open(home: &Path) -> Result<Self> {
        let own = home.join(FOLDER);
        if own.join(LABELS_FILE).is_file() {
            Self::load(&own)
        } else {
            Self::starter()
        }
    }

    fn build(labels: Labels, mut read: impl FnMut(&str) -> Result<Vec<f32>>) -> Result<Self> {
        let mut sounds: Vec<Sound> = Vec::new();
        for label in labels.sounds {
            if label.name.trim().is_empty() || sounds.iter().any(|sound| sound.name == label.name) {
                return Err(Problem::new(
                    Code::BadFile,
                    format!(
                        "Two sounds in the library are called \"{}\", or one has no name.",
                        label.name
                    ),
                )
                .fix("Give every sound its own name.")
                .into());
            }
            if !label.loudness.is_finite() || label.loudness > 0.0 {
                return Err(Problem::new(Code::BadFile, format!("The loudness of \"{}\" must be a number of dB below full scale, such as -12.", label.name)).into());
            }
            let mut samples = read(&label.file)?;
            let peak = samples
                .iter()
                .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
            if peak <= 0.0 {
                return Err(Problem::new(
                    Code::BadFile,
                    format!("The sound file {} is silent.", label.file),
                )
                .into());
            }
            samples.iter_mut().for_each(|sample| *sample /= peak);
            sounds.push(Sound {
                name: label.name,
                kind: label.kind,
                loudness: label.loudness,
                samples,
            });
        }
        Ok(Self { sounds })
    }

    pub fn find(&self, name: &str) -> Option<&Sound> {
        self.sounds.iter().find(|sound| sound.name == name)
    }

    /// The first sound of `kind`, in the order of the labels file.
    pub fn first_of(&self, kind: Kind) -> Option<&Sound> {
        self.sounds.iter().find(|sound| sound.kind == kind)
    }

    /// The sound called `name`, or a problem that names the ones there are.
    pub fn get(&self, name: &str) -> Result<&Sound> {
        self.find(name).ok_or_else(|| {
            let names: Vec<&str> = self
                .sounds
                .iter()
                .map(|sound| sound.name.as_str())
                .collect();
            Problem::new(
                Code::BadInput,
                format!("There is no sound called \"{name}\" in the sound library."),
            )
            .fix(format!("Use one of: {}.", names.join(", ")))
            .into()
        })
    }
}

/// A 16-bit PCM WAV at [`RATE`], mono or stereo (mixed to mono), which is what the starter set is.
/// Anything else is `None`, and is read by ffmpeg instead.
fn parse_wav(bytes: &[u8]) -> Option<Vec<f32>> {
    if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut channels, mut rate, mut bits, mut format) = (0u16, 0u32, 0u16, 0u16);
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().ok()?) as usize;
        let body = bytes.get(at + 8..(at + 8 + size).min(bytes.len()))?;
        match &bytes[at..at + 4] {
            b"fmt " => {
                format = u16::from_le_bytes(body.get(0..2)?.try_into().ok()?);
                channels = u16::from_le_bytes(body.get(2..4)?.try_into().ok()?);
                rate = u32::from_le_bytes(body.get(4..8)?.try_into().ok()?);
                bits = u16::from_le_bytes(body.get(14..16)?.try_into().ok()?);
            }
            b"data" => {
                if format != 1 || bits != 16 || rate != RATE || !(1..=2).contains(&channels) {
                    return None;
                }
                let frames = body.chunks_exact(2 * usize::from(channels));
                return Some(
                    frames
                        .map(|frame| {
                            frame
                                .chunks_exact(2)
                                .map(|pair| {
                                    f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.0
                                })
                                .sum::<f32>()
                                / f32::from(channels)
                        })
                        .collect(),
                );
            }
            _ => {}
        }
        at += 8 + size + size % 2;
    }
    None
}

/// A sound file as mono samples at [`RATE`]: read directly when it is a plain WAV, otherwise by ffmpeg.
fn decode(path: &Path) -> Result<Vec<f32>> {
    if let Some(samples) = std::fs::read(path).ok().and_then(|bytes| parse_wav(&bytes)) {
        return Ok(samples);
    }
    let mut command = std::process::Command::new(tool("ffmpeg")?);
    command
        .args(crate::intake::media::OPEN_ONLY)
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-vn",
            "-ac",
            "1",
            "-ar",
            &RATE.to_string(),
            "-f",
            "f32le",
            "-",
        ]);
    let (ok, bytes, stderr) = run_bytes(&mut command, None, Duration::from_secs(60))?;
    if !ok || bytes.is_empty() {
        return Err(Problem::new(
            Code::BadFile,
            format!("The sound file {} cannot be read.", path.display()),
        )
        .fix("Use a WAV, MP3 or M4A file.")
        .detail(stderr)
        .into());
    }
    Ok(bytes
        .chunks_exact(4)
        .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::scratch;

    #[test]
    fn the_starter_set_is_seven_sounds_one_of_each_kind_each_scaled_to_its_loudest_point() {
        let library = Library::starter().unwrap();
        assert_eq!(library.sounds.len(), 7);
        for kind in Kind::ALL {
            assert!(library.first_of(kind).is_some(), "{kind:?}");
        }
        for sound in &library.sounds {
            let peak = sound
                .samples
                .iter()
                .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
            assert_eq!(peak, 1.0, "{}", sound.name);
            assert!(sound.loudness < 0.0 && sound.seconds() > 0.05);
        }
        assert!((library.find("riser").unwrap().seconds() - 1.6).abs() < 1e-6);
        assert!(
            library.find("kaboom").is_none()
                && Problem::of(&library.get("kaboom").unwrap_err())
                    .fix
                    .unwrap()
                    .contains("riser")
        );
    }

    #[test]
    fn a_folder_of_a_persons_own_is_the_same_format() {
        let folder = scratch("sounds-library");
        let wav = |frames: usize| -> Vec<u8> {
            let data: Vec<u8> = (0..frames)
                .flat_map(|index| (((index % 50) as i16 - 25) * 100).to_le_bytes())
                .collect();
            let mut file = b"RIFF".to_vec();
            file.extend((36 + data.len() as u32).to_le_bytes());
            file.extend(b"WAVEfmt ");
            file.extend(
                [
                    16u32.to_le_bytes().to_vec(),
                    1u16.to_le_bytes().to_vec(),
                    1u16.to_le_bytes().to_vec(),
                    RATE.to_le_bytes().to_vec(),
                    (RATE * 2).to_le_bytes().to_vec(),
                    2u16.to_le_bytes().to_vec(),
                    16u16.to_le_bytes().to_vec(),
                ]
                .concat(),
            );
            file.extend(b"data");
            file.extend((data.len() as u32).to_le_bytes());
            file.extend(data);
            file
        };
        std::fs::write(folder.join("vine.wav"), wav(4800)).unwrap();
        std::fs::write(folder.join(LABELS_FILE), r#"{"sounds": [{"name": "vine boom", "file": "vine.wav", "kind": "boom", "loudness": -9}]}"#).unwrap();
        let library = Library::load(&folder).unwrap();
        let sound = library.first_of(Kind::Boom).unwrap();
        assert_eq!(
            (sound.name.as_str(), sound.loudness, sound.samples.len()),
            ("vine boom", -9.0, 4800)
        );
        // A person's own library in the home folder replaces the starter set.
        let home = scratch("sounds-library-home");
        std::fs::create_dir_all(home.join(FOLDER)).unwrap();
        assert_eq!(Library::open(&home).unwrap().sounds.len(), 7);
        for file in ["vine.wav", LABELS_FILE] {
            std::fs::copy(folder.join(file), home.join(FOLDER).join(file)).unwrap();
        }
        assert_eq!(Library::open(&home).unwrap().sounds.len(), 1);
    }

    #[test]
    fn a_library_with_a_missing_file_a_silent_one_or_a_bad_loudness_is_a_plain_problem() {
        let folder = scratch("sounds-library-bad");
        let labels = |text: &str| std::fs::write(folder.join(LABELS_FILE), text).unwrap();
        labels(
            r#"{"sounds": [{"name": "a", "file": "nowhere.wav", "kind": "pop", "loudness": -9}]}"#,
        );
        assert_eq!(
            Problem::of(&Library::load(&folder).unwrap_err()).code,
            Code::BadFile
        );
        labels(r#"{"sounds": [{"name": "a", "file": "a.wav", "kind": "squeak", "loudness": -9}]}"#);
        assert!(Problem::of(&Library::load(&folder).unwrap_err())
            .fix
            .unwrap()
            .contains("riser"));
        labels(r#"{"sounds": [{"name": "a", "file": "a.wav", "kind": "pop", "loudness": 3}]}"#);
        std::fs::write(folder.join("a.wav"), b"not a sound").unwrap();
        assert!(Problem::of(&Library::load(&folder).unwrap_err())
            .message
            .contains("loudness"));
        assert_eq!(
            Problem::of(&Library::load(&scratch("sounds-library-none")).unwrap_err()).code,
            Code::BadFile
        );
    }

    #[test]
    fn a_playlist_posing_as_a_sound_file_cannot_make_ffmpeg_reach_the_network() {
        if tool("ffmpeg").is_err() {
            return;
        }
        let (listener, playlist) = crate::intake::media::hostile_playlist("library-playlist");
        assert!(decode(&playlist).is_err());
        assert!(
            listener.accept().is_err(),
            "ffmpeg followed the playlist to the network"
        );
    }
}
