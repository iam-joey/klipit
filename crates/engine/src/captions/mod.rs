//! Captions: the pictures of each clip's captions and hook title, ready to lay over the video.
//!
//! The drawing is done by the TypeScript library in `packages/captions`, which the editor's live preview
//! uses too, so that what is previewed is what is exported. This is the engine's side of it: it checks
//! the clip files, runs that library's program (with Node) over them, and tells what came out. For each
//! clip it leaves a folder in the video's `captions` folder with a transparent picture for each time the
//! text on screen changes and `list.json`, which says when each is on screen.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::Result;
use serde::Deserialize;

use crate::clips::{self, ClipFile};
use crate::problem::{Code, Problem};
use crate::process;

/// The folder of a video's work folder that holds the caption pictures, one folder for each clip.
pub const CAPTIONS_FOLDER: &str = "captions";
/// The folder of the Clipkit home folder with a person's own caption styles, one JSON file each.
pub const STYLES_FOLDER: &str = "caption-styles";
/// The caption style that stood in until the styles were built: it is replaced by the kind of video's own.
const PLACEHOLDER_STYLE: &str = "house";
/// Drawing a long clip takes seconds; this is only for a program that hangs.
const LIMIT: Duration = Duration::from_secs(600);

pub struct Options<'a> {
    /// The kind of video: "podcast" or "gaming".
    pub content_type: &'a str,
    /// A style to draw every clip in, instead of the one its file names.
    pub style: Option<&'a str>,
    /// Frames per second of the picture the text goes over; the program's own when `None`.
    pub fps: Option<u32>,
}

/// What was drawn for one clip.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Done {
    #[serde(rename = "clip")]
    pub id: String,
    pub style: String,
    /// How long the clip is.
    pub seconds: f64,
    /// Pictures with text in them, and the stretches of the clip there are with the same picture.
    pub images: usize,
    pub changes: usize,
    /// How long the drawing took.
    pub ms: u64,
}

/// Where the caption program is: `CLIPKIT_CAPTIONS` when set, otherwise the package next to the engine's sources.
pub fn program_dir() -> PathBuf {
    std::env::var_os("CLIPKIT_CAPTIONS").map(PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/captions"))
}

/// The clip files of `folder` drawn into its captions folder. `on_done` hears of each clip as it is finished.
pub fn run(home: &Path, folder: &Path, files: &[PathBuf], options: &Options, on_done: &mut dyn FnMut(&Done)) -> Result<Vec<Done>> {
    for file in files {
        let clip = clips::load(file)?;
        if let Some(layout) = unplanned(&clip) {
            return Err(Problem::new(Code::NoLayouts, format!("The clip {} has no room planned for its captions: its layout \"{layout}\" has no safe zones.", clip.id)).fix("Plan the layouts first.").about(clip.id).into());
        }
        replace_placeholder(file, clip, options.content_type)?;
    }
    let dir = program_dir();
    if !dir.join("node_modules").is_dir() {
        return Err(Problem::new(Code::NotInstalled, "The program that draws captions is not set up yet.").fix(format!("Run `npm install` in {}.", dir.display())).about("captions").into());
    }
    let node = process::find_binary("node").ok_or_else(|| Problem::not_installed("Node.js", "node"))?;
    let mut command = Command::new(node);
    command.arg(dir.join("src/cli.ts")).arg("--out").arg(folder.join(CAPTIONS_FOLDER));
    if let Some(style) = options.style {
        command.args(["--style", style]);
    }
    if let Some(fps) = options.fps {
        command.args(["--fps", &fps.to_string()]);
    }
    let own_styles = home.join(STYLES_FOLDER);
    if own_styles.is_dir() {
        command.arg("--styles").arg(own_styles);
    }
    command.args(files);

    let mut done = Vec::new();
    let output = process::run_streaming(&mut command, LIMIT, |line| {
        if let Ok(finished) = serde_json::from_str::<Done>(line) {
            on_done(&finished);
            done.push(finished);
        }
    })?;
    if !output.success {
        return Err(failure(&output).into());
    }
    Ok(done)
}

/// The first layout of the clip that has no safe zones for the title and captions, if there is one.
fn unplanned(clip: &ClipFile) -> Option<&str> {
    clip.parts.iter().map(|part| part.layout.as_str()).find(|layout| clip.layout_settings.get(*layout).is_none_or(|settings| !settings.contains_key("safe_zones")))
}

/// A clip file made before there were styles says "house". It gets the style of its kind of video.
fn replace_placeholder(file: &Path, mut clip: ClipFile, content_type: &str) -> Result<()> {
    if clip.captions.style == PLACEHOLDER_STYLE {
        clip.captions.style = clips::default_style(content_type).to_string();
        clips::save(file, &clip)?;
    }
    Ok(())
}

/// What the program said was wrong: the problem it printed, or what it printed.
fn failure(output: &process::Output) -> Problem {
    let line = output.last_error_line();
    serde_json::from_str(line).unwrap_or_else(|_| Problem::new(Code::Unexpected, "The program that draws captions stopped.").detail(if line.is_empty() { output.stdout.trim() } else { line }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::process::scratch;
    use serde_json::json;

    fn planned() -> ClipFile {
        let mut clip = made();
        clip.parts[0].layout = "speaker_focus".into();
        let zone = json!({"x": 60, "y": 1400, "width": 960, "height": 300});
        clip.layout_settings.entry("speaker_focus".into()).or_default().insert("safe_zones".into(), json!({"title": zone, "captions": zone}));
        clip
    }

    #[test]
    fn a_clip_whose_layout_has_no_safe_zones_is_unplanned() {
        let mut clip = planned();
        assert_eq!(unplanned(&clip), None);
        clip.layout_settings.clear();
        assert_eq!(unplanned(&clip), Some("speaker_focus"));
        assert_eq!(unplanned(&made()), Some("auto"));
    }

    #[test]
    fn captions_are_refused_for_clips_with_no_layouts_before_anything_runs() {
        let folder = scratch("captions-unplanned");
        let file = folder.join("clip.json");
        clips::save(&file, &made()).unwrap();
        let problem = Problem::of(&run(&scratch("captions-home"), &folder, &[file], &Options { content_type: "podcast", style: None, fps: None }, &mut |_| {}).unwrap_err());
        assert_eq!(problem.code, Code::NoLayouts);
        assert!(problem.fix.unwrap().contains("layouts"));
    }

    #[test]
    fn the_placeholder_style_becomes_the_style_of_the_kind_of_video() {
        let folder = scratch("captions-placeholder");
        let file = folder.join("clip.json");
        let mut clip = planned();
        clip.captions.style = PLACEHOLDER_STYLE.into();
        replace_placeholder(&file, clip.clone(), "gaming").unwrap();
        assert_eq!(clips::load(&file).unwrap().captions.style, "bold");
        clip.captions.style = "minimal".into();
        std::fs::remove_file(&file).unwrap();
        replace_placeholder(&file, clip, "gaming").unwrap();
        assert!(!file.exists(), "a style a person chose is left as it is");
    }

    #[test]
    fn a_problem_the_program_printed_is_passed_on_whole() {
        let output = process::Output { success: false, stdout: String::new(), stderr: "{\"code\":\"bad_input\",\"message\":\"\\\"x\\\" is not a caption style.\",\"fix\":\"Use one of: bold.\",\"subject\":null,\"detail\":null}\n".into() };
        let problem = failure(&output);
        assert_eq!((problem.code, problem.fix.as_deref()), (Code::BadInput, Some("Use one of: bold.")));
        let odd = process::Output { success: false, stdout: String::new(), stderr: "boom\n".into() };
        assert_eq!(failure(&odd).code, Code::Unexpected);
    }
}
