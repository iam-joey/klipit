//! The moments of every clip of a video: each clip's scan (the layouts' pass over the picture, made now if it is not saved
//! yet) and its sound are read and the moments saved in the clip's moment file.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;

use super::{find, ClipMoments, Inputs, Kind};
use crate::clips::{self, ClipFile};
use crate::intake::{self, Manifest};
use crate::layouts::faces::Faces;
use crate::layouts::run::{clip_files, select_clips, window};
use crate::layouts::scan;
use crate::layouts::settings::Settings as LayoutSettings;

pub struct Options<'a> {
    /// "podcast" or "gaming".
    pub content_type: &'a str,
    /// Only the clip whose name starts with this.
    pub clip: Option<&'a str>,
    /// The tallest picture the scan reads from the downloaded parts.
    pub quality: u32,
}

pub struct Done {
    pub clip: ClipFile,
    pub file: PathBuf,
    pub moments: ClipMoments,
    /// Seconds the moments took, with the scan if it had to be made.
    pub seconds: f64,
}

/// Finds the moments of the clips of the video in `folder`, calling `on_done` as each is ready.
pub fn run(
    home: &Path,
    folder: &Path,
    manifest: &Manifest,
    options: &Options,
    on_done: &mut dyn FnMut(&Done),
) -> Result<Vec<Done>> {
    let files = select_clips(clip_files(folder)?, options.clip)?;
    let layout = LayoutSettings::load(home)?;
    let speech = intake::speech_file(folder)?;
    let mut faces = Faces::new(layout.scan.face_finder);
    let mut done = Vec::new();
    for file in files {
        let began = Instant::now();
        let clip = clips::load(&file)?;
        let scan = scan::scan(
            folder,
            manifest,
            &clip.id,
            window(&clip),
            options.quality,
            &layout,
            &mut faces,
        )?;
        let (moments_file, moments) = find(
            folder,
            &Inputs {
                home,
                clip: &clip,
                scan: &scan,
                speech: &speech,
                content_type: options.content_type,
            },
        )?;
        let finished = Done {
            clip,
            file: moments_file,
            moments,
            seconds: began.elapsed().as_secs_f64(),
        };
        on_done(&finished);
        done.push(finished);
    }
    Ok(done)
}

/// The moments as lines of text for a person to read: when, what, how strong, whose face, and why. Stressed words
/// are shown with the words said, which the file does not hold. Only the `kinds` given, all of them when there are none.
pub fn listing(clip: &ClipFile, moments: &ClipMoments, kinds: &[Kind]) -> Vec<String> {
    let name = |kind: Kind| {
        serde_json::to_value(kind)
            .ok()
            .and_then(|value| value.as_str().map(str::to_string))
            .unwrap_or_default()
    };
    moments
        .moments
        .iter()
        .filter(|moment| kinds.is_empty() || kinds.contains(&moment.kind))
        .map(|moment| {
            let mut line = format!(
                "{:7.2}-{:7.2}  {:10} {:13} {:4.2}",
                moment.start,
                moment.end,
                name(moment.kind),
                moment.label.as_deref().unwrap_or(""),
                moment.strength
            );
            if let Some(face) = &moment.face {
                line.push_str(&format!("  {}", face.name));
            }
            if moment.kind == Kind::Emphasis {
                let said: Vec<&str> = clip
                    .words
                    .iter()
                    .filter(|word| {
                        word.start >= moment.start - 0.01 && word.end <= moment.end + 0.01
                    })
                    .map(|word| word.text.as_str())
                    .collect();
                line.push_str(&format!("  \"{}\"", said.join(" ")));
            }
            if let Some(note) = &moment.note {
                line.push_str(&format!("  ({note})"));
            }
            line
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::moments::clip::{FaceRef, Moment};

    #[test]
    fn the_listing_shows_each_moment_on_a_line_with_the_words_of_a_stressed_one() {
        let clip = made();
        let word = &clip.words[0];
        let moments = ClipMoments {
            version: 1,
            clip: clip.id.clone(),
            made_from: String::new(),
            moments: vec![
                Moment {
                    start: word.start,
                    end: word.end,
                    kind: Kind::Emphasis,
                    strength: 0.8,
                    label: None,
                    face: None,
                    note: Some("louder".into()),
                },
                Moment {
                    start: 12.0,
                    end: 13.0,
                    kind: Kind::Expression,
                    strength: 0.5,
                    label: Some("smile".into()),
                    face: Some(FaceRef {
                        person: 0,
                        people: 2,
                        name: "left".into(),
                        x: 0.3,
                        y: 0.3,
                        size: 0.2,
                    }),
                    note: None,
                },
            ],
        };
        let lines = listing(&clip, &moments, &[]);
        assert_eq!(lines.len(), 2);
        assert!(
            lines[0].contains("emphasis")
                && lines[0].contains(&format!("\"{}\"", word.text))
                && lines[0].contains("(louder)"),
            "{lines:?}"
        );
        assert!(
            lines[1].contains("expression")
                && lines[1].contains("smile")
                && lines[1].contains("left"),
            "{lines:?}"
        );
        assert_eq!(listing(&clip, &moments, &[Kind::Expression]).len(), 1);
    }
}
