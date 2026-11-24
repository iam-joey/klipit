//! The list of what is inside the app and under which licence, read from `THIRD_PARTY_NOTICES.txt` (the file that ships
//! in the app's `Resources` folder), for the Licences page.
//!
//! The file is plain text: a few lines of introduction, then one block for each thing inside the app (its name on a line
//! of its own, the rest indented, the licence on a line that begins `Licence:`), then a closing note.

use std::path::PathBuf;

use serde::Serialize;

use crate::tools;

/// One thing inside the app.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Notice {
    /// "FFmpeg 9.1 (ffmpeg and ffprobe)".
    pub name: String,
    /// The licence, short: "GNU General Public Licence, version 3 (...)".
    pub licence: String,
    /// The rest of the block, as written (where it comes from, where its source and licence text are).
    pub details: String,
}

/// Everything the Licences page shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Licences {
    pub intro: String,
    pub notices: Vec<Notice>,
    /// The folder with the full text of each licence (None in a development build that has not fetched the tools).
    pub texts_folder: Option<PathBuf>,
}

/// The licences of what is inside this app, from the notices file in its `Resources` folder.
pub fn read() -> Licences {
    let text = tools::shipped_file("THIRD_PARTY_NOTICES.txt")
        .and_then(|file| std::fs::read_to_string(file).ok())
        .unwrap_or_default();
    Licences {
        texts_folder: tools::shipped_file("licenses"),
        ..parse(&text)
    }
}

fn indented(line: &str) -> bool {
    line.starts_with(' ')
}

fn parse(text: &str) -> Licences {
    let mut intro = Vec::new();
    let mut notices = Vec::new();
    for block in text
        .split("\n\n")
        .map(str::trim_end)
        .filter(|block| !block.is_empty())
    {
        let lines: Vec<&str> = block.lines().collect();
        // A block is one of the things inside the app when it is a name and then indented lines.
        if lines.len() > 1 && !indented(lines[0]) && lines[1..].iter().all(|line| indented(line)) {
            let rest: Vec<&str> = lines[1..].iter().map(|line| line.trim()).collect();
            let licence = rest
                .join(" ")
                .split_once("Licence:")
                .map(|(_, after)| first_sentence(after.trim()))
                .unwrap_or_default();
            notices.push(Notice {
                name: lines[0].trim().to_string(),
                licence,
                details: rest.join("\n"),
            });
        } else if notices.is_empty()
            && !lines[0].starts_with("THIRD-PARTY")
            && !lines[0].starts_with("===")
        {
            intro.push(lines.join(" "));
        }
    }
    Licences {
        intro: intro.join("\n\n"),
        notices,
        texts_folder: None,
    }
}

/// Up to the first full stop that ends a sentence (a stop followed by a space or the end), so "(MIT. ...)" stays whole.
fn first_sentence(text: &str) -> String {
    let mut depth = 0;
    for (at, character) in text.char_indices() {
        match character {
            '(' => depth += 1,
            ')' => depth -= 1,
            '.' if depth == 0
                && text[at + 1..]
                    .chars()
                    .next()
                    .is_none_or(char::is_whitespace) =>
            {
                return text[..at].to_string()
            }
            _ => {}
        }
    }
    text.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "THIRD-PARTY NOTICES\n===================\n\nThese ship inside the app.\nEach is its own program.\n\nFFmpeg 9.1 (ffmpeg)\n  Licence: GNU General Public Licence, version 3 (a GPL build, with\n  x264 and others). Licence text: licenses/ffmpeg.txt\n  Source: https://ffmpeg.org\n\nwhisper.cpp 1.9.5\n  Licence: MIT. Copyright (c) 2023 The ggml authors.\n\nClosing note about Tauri.\n";

    #[test]
    fn each_thing_inside_the_app_is_listed_with_its_licence() {
        let licences = parse(SAMPLE);
        assert_eq!(
            licences.intro,
            "These ship inside the app. Each is its own program."
        );
        let names: Vec<&str> = licences
            .notices
            .iter()
            .map(|notice| notice.name.as_str())
            .collect();
        assert_eq!(names, ["FFmpeg 9.1 (ffmpeg)", "whisper.cpp 1.9.5"]);
        assert_eq!(
            licences.notices[0].licence,
            "GNU General Public Licence, version 3 (a GPL build, with x264 and others)"
        );
        assert_eq!(licences.notices[1].licence, "MIT");
        assert!(licences.notices[0]
            .details
            .contains("Source: https://ffmpeg.org"));
    }

    #[test]
    fn the_notices_that_ship_list_every_bundled_program_with_a_licence() {
        let shipped =
            include_str!("../../../apps/desktop/src-tauri/notices/THIRD_PARTY_NOTICES.txt");
        let licences = parse(shipped);
        for needed in [
            "FFmpeg",
            "whisper.cpp",
            "Node.js",
            "yt-dlp",
            "Certificate authorities",
            "Caption drawing program",
            "Caption fonts",
            "Sticker artwork",
            "YuNet",
            "MediaPipe",
            "Starter sound",
            "Clipkit's own",
        ] {
            let notice = licences
                .notices
                .iter()
                .find(|notice| notice.name.starts_with(needed))
                .unwrap_or_else(|| panic!("{needed} is not listed"));
            assert!(!notice.licence.is_empty(), "{needed} has no licence line");
        }
    }
}
