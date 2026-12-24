//! Captions: the pictures of each clip's captions and hook title, ready to lay over the video.
//!
//! The drawing is done by the TypeScript library in `packages/captions`, which the editor's live preview
//! uses too, so that what is previewed is what is exported. This is the engine's side of it: it checks
//! the clip files, runs that library's program (with Node) over them, and tells what came out. For each
//! clip it leaves a folder in the video's `captions` folder with a transparent picture for each time the
//! text on screen changes and `list.json`, which says when each is on screen.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::Result;
use serde::Deserialize;
use serde_json::json;

use crate::clips::{self, Censor, ClipFile, Ending, Fix, Recipe};
use crate::export::size::Size;
use crate::intake::{fnv1a, VideoInfo};
use crate::paths;
use crate::problem::{Code, Problem};
use crate::process;
use crate::tools;

/// The folder of a video's work folder that holds the caption pictures, one folder for each clip.
pub const CAPTIONS_FOLDER: &str = "captions";
/// The folder of a video's work folder that holds the pictures drawn for the quick look while editing: smaller, one folder for each clip.
pub const DRAFT_FOLDER: &str = "captions-draft";
/// How big the draft's pictures are, against the usual 1080 x 1920: they are drawn at 540 x 960.
pub const DRAFT_SCALE: f64 = 0.5;
/// Inside the captions folder: the clip files as the captions are drawn from them, with the swear words as the person chose to show them.
const DRAWN_FROM_FOLDER: &str = ".clips";
/// The folder of the Clipkit home folder with a person's own caption styles, one JSON file each.
pub const STYLES_FOLDER: &str = "caption-styles";
/// The caption style that stood in until the styles were built: it is replaced by the kind of video's own.
const PLACEHOLDER_STYLE: &str = "house";
/// Inside a clip's folder: what its pictures were drawn from (see [`drawn_from`]).
const DRAWN_FROM_FILE: &str = ".drawn-from";
/// Drawing a long clip takes seconds; this is only for a program that hangs.
const LIMIT: Duration = Duration::from_secs(600);

/// Which pictures are drawn: the folder they go in and how big they are against the usual 1080 x 1920.
#[derive(Clone)]
struct Look {
    folder: Cow<'static, str>,
    scale: f64,
}

const USUAL: Look = Look {
    folder: Cow::Borrowed(CAPTIONS_FOLDER),
    scale: 1.0,
};
const DRAFT: Look = Look {
    folder: Cow::Borrowed(DRAFT_FOLDER),
    scale: DRAFT_SCALE,
};

impl Look {
    /// The pictures of an export (or quick look) at `size`: as wide as its frame, so the scale is the frame's width against the 1080 they are usually drawn at.
    /// The folder is the usual one at 1080, the draft's at the quick look's 540, and one named for the width above that.
    fn for_size(size: Size) -> Self {
        match size {
            Size::P1080 => USUAL,
            Size::P540 => DRAFT,
            _ => Self {
                folder: Cow::Owned(big_folder(size)),
                scale: size.scale(),
            },
        }
    }
}

/// The folder (in a video's work folder) that holds the pictures drawn for an export at a big size: `captions-2160`. They are drawn at the frame's own size,
/// not enlarged from the usual ones, one clip at a time, and taken away by [`BigPictures`] when the export of the clip is over.
pub fn big_folder(size: Size) -> String {
    format!("captions-{}", size.width())
}

/// Takes away what an export that was cut off (the app closed in the middle of it) left of the big pictures of the video in `video_folder`.
pub fn sweep_big(video_folder: &Path) {
    for size in crate::export::size::ALL
        .into_iter()
        .filter(|size| size.is_big())
    {
        let _ = std::fs::remove_dir_all(video_folder.join(big_folder(size)));
    }
}

/// The pictures drawn for one export at a big size. They are taken away when this is dropped, whether the export finished, failed or was stopped, with the
/// file they were drawn from: nothing of them is left in the video's folder.
pub struct BigPictures {
    folder: PathBuf,
}

impl BigPictures {
    pub fn new(video_folder: &Path, size: Size) -> Self {
        Self {
            folder: video_folder.join(big_folder(size)),
        }
    }

    /// The folder of the pictures of the clip `id`, once drawn.
    pub fn of(&self, id: &str) -> PathBuf {
        self.folder.join(id)
    }
}

impl Drop for BigPictures {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

pub struct Options<'a> {
    /// The kind of video: "podcast" or "gaming".
    pub content_type: &'a str,
    /// A style to draw every clip in, instead of the one its file names.
    pub style: Option<&'a str>,
    /// Frames per second of the picture the text goes over; the program's own when `None`.
    pub fps: Option<u32>,
    /// What stops the making of a clip's matte, for a look that is drawn with one (it can take a minute or two), when the caller can be stopped.
    pub cancel: Option<&'a crate::export::Cancel>,
}

/// The frame rate the captions of a video are drawn at: that of its picture.
pub fn fps_of(info: &VideoInfo) -> u32 {
    info.fps.round().max(1.0) as u32
}

/// The built-in caption styles whose look has changed since clips were first drawn in them, by each name a clip file may say, and how many times: the fingerprint
/// holds a style's name and not what is in its file, so without this a clip already drawn would keep its old pictures. Raise the number (or add the style) when a
/// built-in style file is changed. `bold`: its title went from 86 to 62. `gaming`: its title box went from three lines to two.
const STYLE_REVISIONS: [(&str, u32); 5] = [
    ("bold", 1),
    ("bold_keyword", 1),
    ("gaming_bold", 1),
    ("gaming", 1),
    ("gaming_seam", 1),
];

fn style_revision(style: &str) -> Option<u32> {
    STYLE_REVISIONS
        .iter()
        .find(|(name, _)| *name == style)
        .map(|(_, revision)| *revision)
}

/// A fingerprint of what the captions of a clip are drawn from, kept in the clip's captions folder: the sounds of a clip
/// are planned after it and change the clip file, which must not make the captions be drawn again.
/// What the caption pictures of a clip hold of its matte, for their fingerprint: which matte it is (its poor stretches say where the words go). `None` for
/// a clip that draws with no matte.
fn stamp_of(matte: &crate::matte::State, clip: &ClipFile) -> Option<serde_json::Value> {
    matte
        .poor(clip)
        .map(|poor| json!([matte.held().map(crate::matte::Held::print), poor]))
}

#[cfg(test)]
fn drawn_from(clip: &ClipFile, style: Option<&str>, fps: Option<u32>, look: &Look) -> String {
    drawn_with(clip, style, fps, look, None)
}

/// The same for a clip whose look is drawn with its matte (`matte`: [`stamp_of`]): words that go behind the speaker go elsewhere where the
/// matte is poor, so the pictures are drawn again when the matte is another.
fn drawn_with(
    clip: &ClipFile,
    style: Option<&str>,
    fps: Option<u32>,
    look: &Look,
    matte: Option<serde_json::Value>,
) -> String {
    let mut whole = json!({"kept": clip.kept, "words": clip.words, "hook": clip.hook, "parts": clip.parts, "layout_settings": clip.layout_settings, "captions": [&clip.captions.style, &clip.captions.keywords], "stars": clip.captions.swears.stars(), "style": style, "fps": fps, "v": 2});
    // A built-in style whose look was changed draws new pictures; the clips of every other style are drawn from what they always were.
    if let Some(revision) = style_revision(style.unwrap_or(&clip.captions.style)) {
        whole["style_revision"] = json!(revision);
    }
    // Emphasis and stickers are drawn with the captions; a clip without them is drawn from what it always was.
    let drawn = clip.caption_effects();
    if !drawn.is_empty() {
        whole["effects"] = json!(drawn);
    }
    // A style preset changes how they are drawn (words, place, title bar, the text of an end card); a clip without one is drawn from what it always was.
    if let Some(recipe) = &clip.recipe {
        // Every field of the recipe and of its ending is named here, with no `..`, so that a field added later does not compile until someone has said whether it
        // changes the pictures: one left out by mistake would show a stale picture. The ones named `_` are the video's (how it is framed, opened, faded, scored) and
        // not drawn here; the frame and the shape reach the pictures through the clip's layout settings, which are above.
        // (Whether the clip opens with its best moment is not the switch alone: the lead that really plays is below.)
        let Recipe {
            name: _,
            captions,
            title,
            opening: _,
            ending,
            frame: _,
            several: _,
            size: _,
            bg: _,
            pad: _,
            music: _,
            emph: _,
            cuts,
            template,
            cutout: _,
            best_first: _,
        } = recipe;
        let Ending {
            fade_out: _,
            card,
            follow,
            logo,
            audio_fade: _,
        } = ending;
        let card_text = card
            .as_ref()
            .map(|card| (&card.text, &card.image, &card.colour));
        whole["recipe"] = json!({"captions": captions, "title": title, "card": card_text});
        // A card with a look of its own for its text says so; the others are drawn from what they always were. (How it fades is the video's.)
        if let Some(look) = card.as_ref().and_then(|card| card.look) {
            whole["recipe"]["card_look"] = json!(look);
        }
        // The follow badge and the logo are drawn with the captions too; only a clip that has them says so, so that others are not drawn again.
        if follow.is_some() || logo.is_some() {
            // (A logo where it always was is the stamp of its file, as it always was; a handle and another place say so.)
            let mark = logo.as_ref().map(|mark| {
                let stamp = mark
                    .image
                    .as_ref()
                    .map(|image| crate::export::batch::file_stamp(Path::new(image)));
                if mark.text.is_none() && mark.place.is_none() {
                    json!(stamp)
                } else {
                    json!({"image": stamp, "text": mark.text, "place": mark.place})
                }
            });
            whole["moves"] = json!({"follow": follow, "logo": mark});
        }
        // A card or sticker is drawn with the captions too (its words, its colours); a clip without one is drawn from what it always was.
        if let Some(template) = template {
            whole["recipe"]["template"] = json!(template);
        }
        // So is a light leak over the cuts, and it goes where the picture jumps (the parts above, and the close-ups); a clip with hard cuts is drawn from what it always was.
        // The other moves at a cut (a dissolve, a slide, a dip) are the video's.
        if let Some(cuts) = cuts.filter(|cuts| cuts.with_captions()) {
            whole["recipe"]["cuts"] = json!(cuts);
            whole["zooms"] = json!(clip.zooms);
        }
    }
    if let Some(matte) = matte {
        whole["matte"] = matte;
    }
    // A clip that opens with its best moment has the moment's words and its title drawn first, and everything else that much later; a clip that plays from its
    // beginning is drawn from what it always was.
    if let Some(lead) = clip.lead() {
        whole["lead"] = json!(lead);
    }
    // Pictures drawn at another size are not the usual ones, so each has its own print.
    if look.scale != USUAL.scale {
        whole["scale"] = json!(look.scale);
    }
    format!("{:016x}", fnv1a(whole.to_string().as_bytes()))
}

/// Whether the clip's caption pictures are there and were drawn from the clip as it is now (in `style`, at `fps`). Every drawing
/// leaves its fingerprint, so a clip that changed since, in any way and by whatever made the change, is found out here.
pub fn current(folder: &Path, clip: &ClipFile, style: Option<&str>, fps: Option<u32>) -> bool {
    is_current(folder, &USUAL, clip, style, fps)
}

/// The same for the draft's pictures (see [`run_draft`]).
pub fn draft_current(folder: &Path, clip: &ClipFile, fps: Option<u32>) -> bool {
    is_current(folder, &DRAFT, clip, None, fps)
}

fn is_current(
    folder: &Path,
    look: &Look,
    clip: &ClipFile,
    style: Option<&str>,
    fps: Option<u32>,
) -> bool {
    let at = folder.join(&*look.folder).join(&clip.id);
    at.join("list.json").is_file()
        && std::fs::read_to_string(at.join(DRAWN_FROM_FILE)).is_ok_and(|saved| {
            // A clip whose look is drawn with a matte it does not have is not as it should be: it is drawn again, which tries to make the matte again.
            let matte = crate::matte::of(folder, clip);
            matte != crate::matte::State::Missing
                && saved.trim() == drawn_with(clip, style, fps, look, stamp_of(&matte, clip))
        })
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

/// The clip files of `folder` drawn into its captions folder. `on_done` hears of each clip as it is finished.
pub fn run(
    home: &Path,
    folder: &Path,
    files: &[PathBuf],
    options: &Options,
    on_done: &mut dyn FnMut(&Done),
) -> Result<Vec<Done>> {
    draw(
        home,
        folder,
        files,
        options,
        Look::for_size(Size::P1080),
        on_done,
    )
}

/// The same, drawn small (540 x 960) into the draft folder for the quick look while editing: several times faster, since the
/// pictures are not drawn big and shrunk after. The usual pictures are left as they are.
pub fn run_draft(
    home: &Path,
    folder: &Path,
    files: &[PathBuf],
    options: &Options,
) -> Result<Vec<Done>> {
    draw(
        home,
        folder,
        files,
        options,
        Look::for_size(Size::P540),
        &mut |_| {},
    )
}

/// The same, drawn as wide as the frame of an export at `size` (2160 x 3840 for 4K) into its big folder: the text is drawn at that size, so it is as sharp as
/// the frame allows. The folder of a clip is [`BigPictures::of`]; make a [`BigPictures`] first, which takes them away.
pub fn run_big(
    home: &Path,
    folder: &Path,
    files: &[PathBuf],
    options: &Options,
    size: Size,
) -> Result<Vec<Done>> {
    draw(
        home,
        folder,
        files,
        options,
        Look::for_size(size),
        &mut |_| {},
    )
}

fn draw(
    home: &Path,
    folder: &Path,
    files: &[PathBuf],
    options: &Options,
    look: Look,
    on_done: &mut dyn FnMut(&Done),
) -> Result<Vec<Done>> {
    let kind = &*look.folder;
    let mut inputs = Vec::new();
    let mut prints = Vec::new();
    // The logos the clips have as watermarks: the program that draws reads those pictures, and nothing else of the person's.
    let mut logos: Vec<PathBuf> = Vec::new();
    for file in files {
        let mut clip = clips::load(file)?;
        logos.extend(
            clip.recipe
                .iter()
                .flat_map(|recipe| recipe.ending.logo.iter())
                .filter_map(|logo| logo.image.as_ref())
                .map(PathBuf::from),
        );
        if let Some(layout) = unplanned(&clip) {
            return Err(Problem::new(Code::NoLayouts, format!("The clip {} has no room planned for its captions: its layout \"{layout}\" has no safe zones.", clip.id)).fix("Plan the layouts first.").about(clip.id).into());
        }
        replace_placeholder(file, &mut clip, options.content_type)?;
        // A clip whose look is drawn with its matte has it made first (once: it is kept), since where the words go depends on it. Whoever called has
        // usually made it already, with a way to stop it and to say how far it is ([`crate::matte::ensure`]): this is for the callers that have neither.
        let matte = match crate::intake::open(folder) {
            Ok(manifest) => crate::matte::ensure(
                folder,
                &manifest,
                &clip,
                &mut crate::matte::Watch {
                    cancel: options.cancel,
                    progress: None,
                },
            )?,
            Err(_) => crate::matte::of(folder, &clip),
        };
        inputs.push(write_view(
            home,
            folder,
            kind,
            file,
            &clip,
            matte.poor(&clip),
        )?);
        prints.push((
            clip.id.clone(),
            drawn_with(
                &clip,
                options.style,
                options.fps,
                &look,
                stamp_of(&matte, &clip),
            ),
        ));
    }
    let missing = || {
        Problem::new(
            Code::NotInstalled,
            "The program that draws captions is not set up yet.",
        )
        .fix("Reinstall Clipkit. (In development: run `npm install` in packages/captions.)")
        .about("captions")
    };
    let dir = tools::captions_dir()
        .filter(|dir| dir.join("node_modules").is_dir())
        .ok_or_else(missing)?;
    let script = tools::captions_script(&dir).ok_or_else(missing)?;
    let node = tools::find("node").ok_or_else(|| Problem::not_installed("Node.js", "node"))?;
    let own_styles = home.join(STYLES_FOLDER);
    let out = folder.join(kind);
    std::fs::create_dir_all(&out)?;
    let mut command = Command::new(&node);
    // Encoding the pictures is most of the time, and runs on node's pool of threads, which is four unless it is told more.
    command.env("UV_THREADPOOL_SIZE", "8");
    // The program that draws text someone else wrote (a hook title, a transcript's words) may read its own files, the clip files
    // it is given and the person's own styles, and write only the pictures: it cannot start a program or touch anything else.
    if tools::bundled("node").as_deref() == Some(node.as_path()) {
        let readable: Vec<&Path> = [dir.as_path(), out.as_path(), own_styles.as_path()]
            .into_iter()
            .chain(logos.iter().map(PathBuf::as_path))
            .collect();
        command.args(sandbox(&readable, &out));
    }
    command.arg(script).arg("--out").arg(&out);
    if let Some(style) = options.style {
        command.args(["--style", style]);
    }
    if let Some(fps) = options.fps {
        command.args(["--fps", &fps.to_string()]);
    }
    if look.scale != USUAL.scale {
        command.args(["--scale", &look.scale.to_string()]);
    }
    if own_styles.is_dir() {
        command.arg("--styles").arg(own_styles);
    }
    command.args(&inputs);

    let mut done = Vec::new();
    let began = std::time::Instant::now();
    let output = process::run_streaming(&mut command, LIMIT, |line| {
        if let Ok(finished) = serde_json::from_str::<Done>(line) {
            tracing::debug!(
                clip = finished.id,
                style = finished.style,
                images = finished.images,
                ms = finished.ms,
                "captions drawn for a clip"
            );
            on_done(&finished);
            done.push(finished);
        }
    })?;
    if !output.success {
        // The program's own lines about where it failed are in the log already, under "program failed".
        return Err(failure(&output).into());
    }
    for (id, print) in prints {
        paths::write_atomic(&out.join(id).join(DRAWN_FROM_FILE), &print)?;
    }
    tracing::info!(
        clips = done.len(),
        secs = crate::logging::secs(began.elapsed()),
        "captions drawn"
    );
    Ok(done)
}

/// Draws the Instagram cover `out` (a JPEG) from `picture`, the lower part of it, and the clip's hook: the fade and the hook's big capitals are
/// drawn by the same program and fonts as the captions (see `cover.ts` there). `accent` is the hook word to colour; one is chosen when `None`.
pub fn draw_cover(
    picture: &Path,
    hook: &str,
    accent: Option<&str>,
    shape: crate::clips::Shape,
    out: &Path,
) -> Result<()> {
    let missing = || {
        Problem::new(
            Code::NotInstalled,
            "The program that draws captions is not set up yet.",
        )
        .fix("Reinstall Clipkit. (In development: run `npm install` in packages/captions.)")
        .about("captions")
    };
    let dir = tools::captions_dir()
        .filter(|dir| dir.join("node_modules").is_dir())
        .ok_or_else(missing)?;
    let script = tools::captions_script(&dir).ok_or_else(missing)?;
    let node = tools::find("node").ok_or_else(|| Problem::not_installed("Node.js", "node"))?;
    let (pictures, covers) = (
        picture.parent().unwrap_or(Path::new(".")),
        out.parent().unwrap_or(Path::new(".")),
    );
    let mut command = Command::new(&node);
    if tools::bundled("node").as_deref() == Some(node.as_path()) {
        command.args(sandbox(&[&dir, pictures], covers));
    }
    command.arg(script).arg("cover");
    // `--name=value`: a hook that starts with a dash is still a value.
    command.arg(format!("--picture={}", picture.display()));
    command.arg(format!(
        "--hook={}",
        crate::speech::roman::transliterate_text(hook)
    ));
    if let Some(accent) = accent {
        command.arg(format!(
            "--accent={}",
            crate::speech::roman::transliterate_text(accent)
        ));
    }
    command.arg(format!("--size={}", shape.label()));
    command.arg(format!("--out={}", out.display()));
    let output = process::run(&mut command, None, LIMIT)?;
    if output.success {
        Ok(())
    } else {
        Err(failure(&output).into())
    }
}

/// Node's own permission switches: the program may read `readable` and write `writable`, and (with no other permission given)
/// cannot start a program, make a worker or open any other file. The drawing library is a native add-on, which is allowed.
fn sandbox(readable: &[&Path], writable: &Path) -> Vec<String> {
    // Node compares the path a file is opened by, not where a link leads (`/var` is `/private/var` on a Mac), so a place is allowed
    // under both of its names.
    let names = |path: &Path| -> Vec<String> {
        let mut names = vec![path.display().to_string()];
        if let Ok(real) = path.canonicalize() {
            names.push(real.display().to_string());
        }
        names.dedup();
        names
    };
    let mut args = vec!["--permission".to_string(), "--allow-addons".to_string()];
    args.extend(
        readable
            .iter()
            .flat_map(|path| names(path))
            .map(|name| format!("--allow-fs-read={name}")),
    );
    args.extend(
        names(writable)
            .into_iter()
            .map(|name| format!("--allow-fs-write={name}")),
    );
    args
}

/// The first layout of the clip that has no safe zones for the title and captions, if there is one.
fn unplanned(clip: &ClipFile) -> Option<&str> {
    clip.parts
        .iter()
        .map(|part| part.layout.as_str())
        .find(|layout| {
            clip.layout_settings
                .get(*layout)
                .is_none_or(|settings| !settings.contains_key("safe_zones"))
        })
}

/// The clip file as its captions are drawn from it: swear words starred or not as the clip says. The clip file itself is not changed.
fn write_view(
    home: &Path,
    folder: &Path,
    kind: &str,
    file: &Path,
    clip: &ClipFile,
    poor: Option<Vec<(f64, f64)>>,
) -> Result<PathBuf> {
    let mut view = serde_json::to_value(in_roman_letters(
        Censor::for_clip(home, clip)?.caption_view(clip),
    ))?;
    // What the drawing is told of the clip's matte: where it is too poor to put words behind the speaker.
    if let Some(poor) = poor {
        view["matte"] = json!({"poor": poor});
    }
    let path = folder
        .join(kind)
        .join(DRAWN_FROM_FOLDER)
        .join(file.file_name().unwrap_or_default());
    paths::write_atomic(&path, &serde_json::to_string(&view)?)?;
    Ok(path)
}

/// The clip with any Devanagari in what its captions draw (the words as said or as a person changed them, the key words and the
/// title) written in Roman letters. The caption fonts have no Devanagari, so it would be drawn as boxes; speech is written in Roman
/// letters as it is heard (see `speech::roman`), so this is only for what slipped in after: a word typed by hand, an old clip file.
fn in_roman_letters(mut view: ClipFile) -> ClipFile {
    use crate::speech::roman::transliterate_text as roman;
    for word in &mut view.words {
        word.text = roman(&word.text);
        if let Some(Fix::Text { text }) = &mut word.fix {
            *text = roman(text);
        }
    }
    for text in view
        .captions
        .keywords
        .iter_mut()
        .chain(view.hook.texts_mut())
    {
        *text = roman(text);
    }
    view
}

/// A clip file made before there were styles says "house". It gets the style of its kind of video.
fn replace_placeholder(file: &Path, clip: &mut ClipFile, content_type: &str) -> Result<()> {
    if clip.captions.style == PLACEHOLDER_STYLE {
        clip.captions.style = clips::default_style(content_type).to_string();
        clips::save(file, clip)?;
    }
    Ok(())
}

/// What the program said was wrong: the problem it printed, or what it printed.
fn failure(output: &process::Output) -> Problem {
    let line = output.last_error_line();
    serde_json::from_str(line).unwrap_or_else(|_| {
        Problem::new(Code::Unexpected, "The program that draws captions stopped.").detail(
            if line.is_empty() {
                output.stdout.trim()
            } else {
                line
            },
        )
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::clips::SwearMode;
    use crate::process::scratch;

    pub(crate) fn planned() -> ClipFile {
        let mut clip = made();
        clip.parts[0].layout = "speaker_focus".into();
        let zone = json!({"x": 60, "y": 1400, "width": 960, "height": 300});
        clip.layout_settings
            .entry("speaker_focus".into())
            .or_default()
            .insert(
                "safe_zones".into(),
                json!({"title": zone, "captions": zone}),
            );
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
    fn the_caption_program_runs_in_its_sandbox_and_cannot_read_or_write_elsewhere_or_start_a_program(
    ) {
        let (Some(node), Some(dir)) = (
            tools::bundled("node"),
            tools::captions_dir().filter(|dir| dir.join("node_modules").is_dir()),
        ) else {
            return;
        };
        let (home, folder) = (
            scratch("captions-sandbox-home"),
            scratch("captions-sandbox"),
        );
        let (out, elsewhere) = (folder.join("out"), folder.join("elsewhere"));
        std::fs::create_dir_all(&out).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("secret.txt"), "secret").unwrap();
        let attempt = |code: &str| {
            let mut command = Command::new(&node);
            command.args(sandbox(&[&dir], &out)).args(["-e", code]);
            process::run(&mut command, None, Duration::from_secs(30)).unwrap()
        };
        let (read_elsewhere, write_elsewhere, start_program) = (
            attempt(&format!(
                "require('node:fs').readFileSync('{}')",
                elsewhere.join("secret.txt").display()
            )),
            attempt(&format!(
                "require('node:fs').writeFileSync('{}', 'x')",
                elsewhere.join("planted.txt").display()
            )),
            attempt("require('node:child_process').execFileSync('/usr/bin/touch', ['/dev/null'])"),
        );
        assert!(
            !read_elsewhere.success && read_elsewhere.stderr.contains("ERR_ACCESS_DENIED"),
            "{}",
            read_elsewhere.stderr
        );
        assert!(!write_elsewhere.success && !elsewhere.join("planted.txt").exists());
        assert!(
            !start_program.success && start_program.stderr.contains("ERR_ACCESS_DENIED"),
            "{}",
            start_program.stderr
        );
        assert!(
            attempt(&format!(
                "require('node:fs').writeFileSync('{}', 'x')",
                out.join("ok.txt").display()
            ))
            .success,
            "what it is allowed to write works"
        );
        assert!(out.join("ok.txt").exists());

        // And the real thing draws captions in it.
        let file = folder.join("clip.json");
        clips::save(&file, &planned()).unwrap();
        let done = run(
            &home,
            &folder,
            &[file],
            &Options {
                content_type: "podcast",
                style: None,
                fps: None,
                cancel: None,
            },
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(done.len(), 1);
        assert!(folder
            .join(CAPTIONS_FOLDER)
            .join(&done[0].id)
            .join("list.json")
            .is_file());
    }

    #[test]
    fn captions_are_refused_for_clips_with_no_layouts_before_anything_runs() {
        let folder = scratch("captions-unplanned");
        let file = folder.join("clip.json");
        clips::save(&file, &made()).unwrap();
        let problem = Problem::of(
            &run(
                &scratch("captions-home"),
                &folder,
                &[file],
                &Options {
                    content_type: "podcast",
                    style: None,
                    fps: None,
                    cancel: None,
                },
                &mut |_| {},
            )
            .unwrap_err(),
        );
        assert_eq!(problem.code, Code::NoLayouts);
        assert!(problem.fix.unwrap().contains("layouts"));
    }

    /// What the swear in the test clip (its fifth word) says in the captions drawn from `file`.
    fn drawn_as(home: &Path, folder: &Path, file: &Path) -> String {
        let view = write_view(
            home,
            folder,
            CAPTIONS_FOLDER,
            file,
            &clips::load(file).unwrap(),
            None,
        )
        .unwrap();
        clips::caption(&clips::load(&view).unwrap().words[4])
            .unwrap()
            .to_string()
    }

    #[test]
    fn the_captions_are_drawn_from_the_clip_with_swears_as_the_person_chose_and_the_clip_file_is_left_alone(
    ) {
        let (home, folder) = (scratch("captions-view-home"), scratch("captions-view"));
        let file = folder.join("clip.json");
        let mut clip = planned();
        assert_eq!(
            clip.captions.swears,
            SwearMode::Show,
            "nothing is censored unless the person chooses it"
        );
        for (mode, shown) in [
            (SwearMode::Show, "fucking"),
            (SwearMode::Star, "f***ing"),
            (SwearMode::StarMute, "f***ing"),
            (SwearMode::StarBleep, "f***ing"),
            (SwearMode::Show, "fucking"),
        ] {
            clip.captions.swears = mode;
            clips::save(&file, &clip).unwrap();
            assert_eq!(drawn_as(&home, &folder, &file), shown, "{mode:?}");
            assert_eq!(
                clips::load(&file).unwrap().words[4].fix,
                None,
                "the clip file keeps the word as it was said"
            );
        }
    }

    #[test]
    fn devanagari_that_reaches_the_captions_or_the_title_is_drawn_in_roman_letters_and_the_clip_file_keeps_it(
    ) {
        let (home, folder) = (scratch("captions-roman-home"), scratch("captions-roman"));
        let file = folder.join("clip.json");
        let mut clip = planned();
        clip.words[0].text = "नहीं,".into();
        clip.words[1].fix = Some(Fix::Text {
            text: "बहुत".into()
        });
        clip.captions.keywords = vec!["पैसा".into(), "money".into()];
        clip.hook.lines = vec!["पैसा कमाना easy है".into()];
        clip.hook.short = Some("पैसा easy है".into());
        clips::save(&file, &clip).unwrap();
        let view = clips::load(
            &write_view(
                &home,
                &folder,
                CAPTIONS_FOLDER,
                &file,
                &clips::load(&file).unwrap(),
                None,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(view.words[0].text, "nahi,");
        assert_eq!(clips::caption(&view.words[1]), Some("bahut"));
        assert_eq!(view.captions.keywords, ["paisa", "money"]);
        assert_eq!(view.hook.lines, ["paisa kamaana easy hai"]);
        assert_eq!(
            view.hook.short.as_deref(),
            Some("paisa easy hai"),
            "the short title is drawn too"
        );
        assert_eq!(
            view.words[2].text, clip.words[2].text,
            "words with no Devanagari are as they were"
        );
        assert_eq!(
            clips::load(&file).unwrap().words[0].text,
            "नहीं,",
            "the clip file is left alone"
        );
    }

    #[test]
    fn an_old_clip_file_with_stars_from_automatic_starring_is_drawn_as_said() {
        let (home, folder) = (scratch("captions-old-home"), scratch("captions-old"));
        let file = folder.join("clip.json");
        let mut old = serde_json::to_value(planned()).unwrap();
        old["version"] = json!(1);
        old["captions"].as_object_mut().unwrap().remove("swears");
        old["words"][4]["fix"] = json!({"change": "text", "text": "f***ing", "starred": true});
        std::fs::write(&file, old.to_string()).unwrap();
        assert_eq!(drawn_as(&home, &folder, &file), "fucking");
    }

    #[test]
    fn the_placeholder_style_becomes_the_style_of_the_kind_of_video() {
        let folder = scratch("captions-placeholder");
        let file = folder.join("clip.json");
        let mut clip = planned();
        clip.captions.style = PLACEHOLDER_STYLE.into();
        replace_placeholder(&file, &mut clip.clone(), "gaming").unwrap();
        assert_eq!(clips::load(&file).unwrap().captions.style, "bold");
        clip.captions.style = "minimal".into();
        std::fs::remove_file(&file).unwrap();
        replace_placeholder(&file, &mut clip, "gaming").unwrap();
        assert!(!file.exists(), "a style a person chose is left as it is");
    }

    #[test]
    fn a_problem_the_program_printed_is_passed_on_whole() {
        let output = process::Output { success: false, stdout: String::new(), stderr: "{\"code\":\"bad_input\",\"message\":\"\\\"x\\\" is not a caption style.\",\"fix\":\"Use one of: bold.\",\"subject\":null,\"detail\":null}\n".into() };
        let problem = failure(&output);
        assert_eq!(
            (problem.code, problem.fix.as_deref()),
            (Code::BadInput, Some("Use one of: bold."))
        );
        let odd = process::Output {
            success: false,
            stdout: String::new(),
            stderr: "boom\n".into(),
        };
        assert_eq!(failure(&odd).code, Code::Unexpected);
    }

    /// The folder and the scale of the pictures follow from the size's width; the usual and the draft are what they always were (their fingerprints are above).
    #[test]
    fn the_look_of_a_size_is_derived_from_its_width() {
        let (usual, draft, big) = (
            Look::for_size(Size::P1080),
            Look::for_size(Size::P540),
            Look::for_size(Size::P2160),
        );
        assert_eq!((&*usual.folder, usual.scale), (CAPTIONS_FOLDER, 1.0));
        assert_eq!((&*draft.folder, draft.scale), (DRAFT_FOLDER, DRAFT_SCALE));
        assert_eq!((&*big.folder, big.scale), ("captions-2160", 2.0));
        for size in [Size::P540, Size::P720, Size::P1080, Size::P2160] {
            assert_eq!(Look::for_size(size).scale, size.scale(), "{size:?}");
        }
        assert_eq!(&*Look::for_size(Size::P720).folder, "captions-720");
    }

    /// The fingerprints of clips that use none of the options added since are what they were before them, so that updating the app does not draw the
    /// captions of every clip again. (Numbers made with the code before the light leak.)
    /// A built-in style whose file was changed (the title of `bold` is smaller) draws its clips again, by any name a clip file says it, and no other clip.
    #[test]
    fn a_clip_in_a_style_whose_look_was_changed_is_drawn_again_and_the_others_are_not() {
        let with_style = |name: &str| {
            let mut clip = made();
            clip.captions.style = name.into();
            clip
        };
        let print = |clip: &ClipFile, style: Option<&str>| {
            let mut whole = json!({"kept": clip.kept, "words": clip.words, "hook": clip.hook, "parts": clip.parts, "layout_settings": clip.layout_settings, "captions": [&clip.captions.style, &clip.captions.keywords], "stars": clip.captions.swears.stars(), "style": style, "fps": Some(25), "v": 2});
            if let Some(effects) = Some(clip.caption_effects()).filter(|drawn| !drawn.is_empty()) {
                whole["effects"] = json!(effects);
            }
            format!("{:016x}", fnv1a(whole.to_string().as_bytes()))
        };
        // What the fingerprint was before styles had revisions: still that of every style that has none.
        for name in ["speaker_colour", "plain", "glow_slant"] {
            assert_eq!(
                drawn_from(&with_style(name), None, Some(25), &USUAL),
                print(&with_style(name), None),
                "{name}"
            );
        }
        for name in ["bold", "bold_keyword", "gaming_bold"] {
            assert_ne!(
                drawn_from(&with_style(name), None, Some(25), &USUAL),
                print(&with_style(name), None),
                "{name}"
            );
        }
        // A style the export is told to draw every clip in counts the same way.
        assert_ne!(
            drawn_from(&with_style("plain"), Some("bold"), Some(25), &USUAL),
            print(&with_style("plain"), Some("bold"))
        );
        assert_eq!(
            drawn_from(&with_style("bold"), Some("plain"), Some(25), &USUAL),
            print(&with_style("bold"), Some("plain"))
        );
        assert_eq!(
            (style_revision("bold"), style_revision("serif")),
            (Some(1), None)
        );
    }

    #[test]
    fn a_clip_that_uses_no_new_option_has_the_fingerprint_it_always_had() {
        let plain = made();
        assert_eq!(
            drawn_from(&plain, None, Some(25), &USUAL),
            "004fe772828b1c8d"
        );
        let mut styled = made();
        styled.recipe = Some(
            serde_json::from_value(json!({
                "name": "studio", "captions": {"anim": "popline", "place": "middle"}, "title": {"mode": "bar"},
                "opening": {"kind": "vertical_open", "seconds": 1.7}, "frame": "solo", "size": "1:1", "pad": "rounded", "emph": "zoom",
                "ending": {"fade_out": 0.5, "card": {"seconds": 1.85, "text": "@sam"}, "follow": {}}
            }))
            .unwrap(),
        );
        assert_eq!(
            drawn_from(&styled, None, Some(25), &USUAL),
            "e320ca91b943bb7c"
        );
        assert_eq!(
            drawn_from(&styled, Some("glow"), Some(30), &DRAFT),
            "ddbacf79a986da09"
        );
        // A place of its own for the title, and a handle or a place for the watermark, are drawn with the captions: each draws them again, and taking it
        // off is back to what it was.
        let with = |change: &dyn Fn(&mut Recipe)| {
            let mut clip = styled.clone();
            change(clip.recipe.as_mut().unwrap());
            drawn_from(&clip, None, Some(25), &USUAL)
        };
        let placed = with(&|recipe| {
            recipe.title = Some(clips::Title::Bar {
                text: None,
                emoji: None,
                highlight: None,
                look: None,
                place: Some(clips::TitlePlace::Middle),
            })
        });
        assert_ne!(placed, "e320ca91b943bb7c");
        assert_eq!(
            with(&|recipe| recipe.title = Some(clips::Title::Bar {
                text: None,
                emoji: None,
                highlight: None,
                look: None,
                place: None
            })),
            "e320ca91b943bb7c"
        );
        let handle = with(&|recipe| {
            recipe.ending.logo = Some(clips::Watermark {
                image: None,
                text: Some("@sam".into()),
                place: None,
            })
        });
        let low = with(&|recipe| {
            recipe.ending.logo = Some(clips::Watermark {
                image: None,
                text: Some("@sam".into()),
                place: Some(clips::MarkPlace::BottomLeft),
            })
        });
        assert!(handle != "e320ca91b943bb7c" && low != handle);
        // Pictures for a 4K export are drawn from the same clip but at twice the size: they are never taken for the usual ones.
        assert_ne!(
            drawn_from(&styled, None, Some(25), &Look::for_size(Size::P2160)),
            drawn_from(&styled, None, Some(25), &USUAL)
        );
        assert_ne!(
            drawn_from(&styled, None, Some(25), &Look::for_size(Size::P2160)),
            drawn_from(&styled, None, Some(25), &DRAFT)
        );
    }

    #[test]
    fn a_clip_that_opens_with_its_best_moment_has_other_pictures_and_one_that_does_not_has_the_ones_it_always_had(
    ) {
        // A clip long enough, with a moment well past its first seconds.
        let mut clip = made();
        clip.kept = vec![clips::Span {
            start: 9.0,
            end: 40.0,
        }];
        clip.cuts.clear();
        clip.parts[0].start = 9.0;
        clip.best_moment = Some(clips::BestMoment {
            start: 20.0,
            end: 26.0,
            by: clips::MomentBy::Manual,
        });
        let styled = |best_first: bool| {
            Some(
                serde_json::from_value::<clips::Recipe>(
                    serde_json::json!({"name": "studio", "best_first": best_first}),
                )
                .unwrap(),
            )
        };
        // The same clip with no moment: the pictures a clip had before there was one.
        let mut none = clip.clone();
        none.best_moment = None;
        let always = drawn_from(&none, None, Some(25), &USUAL);
        // A moment that is named but not shown first (the style does not say so, or it has no style) changes nothing.
        clip.recipe = styled(false);
        assert_eq!(
            drawn_from(&clip, None, Some(25), &USUAL),
            drawn_from(
                &{
                    let mut off = none.clone();
                    off.recipe = styled(false);
                    off
                },
                None,
                Some(25),
                &USUAL
            )
        );
        clip.recipe = None;
        assert_eq!(drawn_from(&clip, None, Some(25), &USUAL), always);
        // Shown first, the words and the title are drawn first and the rest later: other pictures, and each moment has its own.
        clip.recipe = styled(true);
        assert!(clip.lead().is_some());
        let opened = drawn_from(&clip, None, Some(25), &USUAL);
        assert_ne!(
            opened,
            drawn_from(
                &{
                    let mut off = clip.clone();
                    off.recipe = styled(false);
                    off
                },
                None,
                Some(25),
                &USUAL
            )
        );
        clip.best_moment = Some(clips::BestMoment {
            start: 21.0,
            end: 27.0,
            by: clips::MomentBy::Manual,
        });
        assert_ne!(drawn_from(&clip, None, Some(25), &USUAL), opened);
        // A switch that cannot show (a moment in the clip's first seconds) is drawn as a clip with no moment is.
        clip.best_moment = Some(clips::BestMoment {
            start: 10.0,
            end: 16.0,
            by: clips::MomentBy::Manual,
        });
        assert_eq!(clip.lead(), None);
        let mut plain = none.clone();
        plain.recipe = styled(true);
        assert_eq!(
            drawn_from(&clip, None, Some(25), &USUAL),
            drawn_from(&plain, None, Some(25), &USUAL)
        );
    }

    #[test]
    fn captions_are_drawn_again_only_when_what_they_are_drawn_from_changes() {
        let mut clip = made();
        let before = drawn_from(&clip, None, Some(25), &USUAL);
        // Sounds are planned after the captions and rewrite the clip file; the captions do not care.
        clip.sounds.on = true;
        clip.scorecard = None;
        assert_eq!(drawn_from(&clip, None, Some(25), &USUAL), before);
        assert_ne!(drawn_from(&clip, Some("glow"), Some(25), &USUAL), before);
        assert_ne!(drawn_from(&clip, None, Some(30), &USUAL), before);
        clip.hook.lines = vec!["Another title".into()];
        assert_ne!(drawn_from(&clip, None, Some(25), &USUAL), before);
        // A card or sticker the title goes on is drawn with the captions: choosing another, or other words on it, draws them again.
        let mut carded = made();
        let post = |dark: bool| clips::Template::Post {
            dark,
            name: "Sam".into(),
            handle: "@sam".into(),
        };
        carded.recipe = Some(clips::Recipe {
            name: "x".into(),
            captions: Default::default(),
            title: None,
            opening: None,
            ending: Default::default(),
            frame: None,
            several: Default::default(),
            size: None,
            bg: None,
            pad: None,
            music: None,
            emph: None,
            cuts: None,
            template: Some(post(false)),
            cutout: None,
            best_first: false,
        });
        let light = drawn_from(&carded, None, Some(25), &USUAL);
        assert_ne!(light, before);
        carded.recipe.as_mut().unwrap().template = Some(post(true));
        assert_ne!(drawn_from(&carded, None, Some(25), &USUAL), light);
        // A light leak is drawn with the captions: asking for one draws them again, and taking it off is back to what it was.
        let mut leaky = carded.clone();
        let hard = drawn_from(&leaky, None, Some(25), &USUAL);
        leaky.recipe.as_mut().unwrap().cuts = Some(clips::Cuts::Leak);
        assert_ne!(drawn_from(&leaky, None, Some(25), &USUAL), hard);
        // The flares go where the picture jumps, close-ups included: moving one moves them, and only for a clip that has them.
        let flared = drawn_from(&leaky, None, Some(25), &USUAL);
        leaky.zooms.push(clips::Zoom {
            at: 12.0,
            zoom: 1.12,
        });
        assert_ne!(drawn_from(&leaky, None, Some(25), &USUAL), flared);
        leaky.zooms.clear();
        assert_eq!(drawn_from(&leaky, None, Some(25), &USUAL), flared);
        leaky.recipe.as_mut().unwrap().cuts = None;
        leaky.zooms.push(clips::Zoom {
            at: 12.0,
            zoom: 1.12,
        });
        assert_eq!(
            drawn_from(&leaky, None, Some(25), &USUAL),
            hard,
            "a close-up is the video's, not the captions', when there is no flare"
        );
        leaky.zooms.clear();
        assert_eq!(drawn_from(&leaky, None, Some(25), &USUAL), hard);
        // A dissolve, a slide and a dip at the cuts are the video's own: the pictures are the ones a clip with hard cuts has.
        for cuts in [clips::Cuts::Dissolve, clips::Cuts::Slide, clips::Cuts::Dip] {
            leaky.recipe.as_mut().unwrap().cuts = Some(cuts);
            assert_eq!(drawn_from(&leaky, None, Some(25), &USUAL), hard, "{cuts:?}");
        }
        leaky.recipe.as_mut().unwrap().cuts = None;
        // How an end card fades is the video's too; the look of its text is drawn here.
        let mut breathing = carded.clone();
        breathing
            .recipe
            .as_mut()
            .unwrap()
            .ending
            .card
            .get_or_insert(clips::EndCard {
                seconds: 2.55,
                text: Some("@me".into()),
                image: None,
                colour: None,
                fade_in: 0.47,
                fade_out: 0.0,
                look: None,
            });
        let still = drawn_from(&breathing, None, Some(25), &USUAL);
        breathing
            .recipe
            .as_mut()
            .unwrap()
            .ending
            .card
            .as_mut()
            .unwrap()
            .fade_out = 0.5;
        breathing.recipe.as_mut().unwrap().ending.fade_out = Some(0.166);
        assert_eq!(drawn_from(&breathing, None, Some(25), &USUAL), still);
        breathing
            .recipe
            .as_mut()
            .unwrap()
            .ending
            .card
            .as_mut()
            .unwrap()
            .look = Some(clips::CardLook::Mark);
        assert_ne!(drawn_from(&breathing, None, Some(25), &USUAL), still);
        // Emphasis and stickers are drawn with the captions, and only those: taking them off is a change too, back to what it was.
        let mut effects = made();
        effects
            .add_effect(
                clips::Effect::new(clips::EffectKind::Sticker, 11.0, 12.0)
                    .with("emoji", json!("fire")),
            )
            .unwrap();
        let stickered = drawn_from(&effects, None, Some(25), &USUAL);
        assert_ne!(stickered, before);
        effects
            .add_effect(clips::Effect::new(clips::EffectKind::Zoom, 11.0, 12.0))
            .unwrap();
        assert_eq!(drawn_from(&effects, None, Some(25), &USUAL), stickered);
        effects.replace_effects(Vec::new()).unwrap();
        assert_eq!(drawn_from(&effects, None, Some(25), &USUAL), before);
        // Starring the swears changes the pictures; the sound choices among the star modes do not.
        let mut starred = made();
        starred.captions.swears = SwearMode::Star;
        assert_ne!(drawn_from(&starred, None, Some(25), &USUAL), before);
        starred.captions.swears = SwearMode::StarBleep;
        assert_eq!(
            drawn_from(&starred, None, Some(25), &USUAL),
            drawn_from(
                &{
                    let mut mute = made();
                    mute.captions.swears = SwearMode::StarMute;
                    mute
                },
                None,
                Some(25),
                &USUAL
            )
        );
    }

    #[test]
    fn the_big_pictures_of_a_clip_are_taken_away_with_their_file_when_the_guard_is_dropped() {
        let folder = scratch("big-guard");
        let big = folder.join(big_folder(Size::P2160));
        assert_eq!(big_folder(Size::P2160), "captions-2160");
        {
            let pictures = BigPictures::new(&folder, Size::P2160);
            let clip = pictures.of("c1");
            assert_eq!(clip, big.join("c1"));
            std::fs::create_dir_all(&clip).unwrap();
            std::fs::write(clip.join("0000.png"), "x").unwrap();
            // The file the pictures are drawn from is kept in the same folder, and goes with them.
            std::fs::create_dir_all(big.join(DRAWN_FROM_FOLDER)).unwrap();
            std::fs::write(big.join(DRAWN_FROM_FOLDER).join("c1.json"), "{}").unwrap();
        }
        assert!(!big.exists());
        // Nothing drawn is not a problem, and a guard does not touch the usual pictures.
        std::fs::create_dir_all(folder.join(CAPTIONS_FOLDER).join("c1")).unwrap();
        drop(BigPictures::new(&folder, Size::P2160));
        assert!(folder.join(CAPTIONS_FOLDER).join("c1").is_dir());
        std::fs::create_dir_all(big.join("old")).unwrap();
        sweep_big(&folder);
        assert!(!big.exists() && folder.join(CAPTIONS_FOLDER).is_dir());
    }

    #[test]
    fn a_clip_whose_look_needs_a_matte_it_does_not_have_is_drawn_again_until_it_has_one() {
        let folder = crate::process::scratch("captions-matte-missing");
        let mut clip = made();
        clip.recipe = Some(
            serde_json::from_value(json!({"name": "x", "captions": {"place": "behind"}})).unwrap(),
        );
        let drawn = folder.join(CAPTIONS_FOLDER).join(&clip.id);
        std::fs::create_dir_all(&drawn).unwrap();
        std::fs::write(drawn.join("list.json"), "{}").unwrap();
        // Drawn while the matte could not be made (every stretch poor): the pictures match the clip, and still they are not kept as current.
        let missing = crate::matte::of(&folder, &clip);
        assert_eq!(missing, crate::matte::State::Missing);
        std::fs::write(
            drawn.join(DRAWN_FROM_FILE),
            drawn_with(&clip, None, Some(25), &USUAL, stamp_of(&missing, &clip)),
        )
        .unwrap();
        assert!(!current(&folder, &clip, None, Some(25)));
        // The same pictures of the same clip in a look that needs no matte are current.
        clip.recipe = Some(
            serde_json::from_value(json!({"name": "x", "captions": {"place": "banner"}})).unwrap(),
        );
        std::fs::write(
            drawn.join(DRAWN_FROM_FILE),
            drawn_with(&clip, None, Some(25), &USUAL, None),
        )
        .unwrap();
        assert!(current(&folder, &clip, None, Some(25)));
        // And the matte is in the fingerprint: another matte, other pictures.
        clip.recipe = Some(
            serde_json::from_value(json!({"name": "x", "captions": {"place": "behind"}})).unwrap(),
        );
        let facts = |poor: Vec<(f64, f64)>| {
            crate::matte::State::Held(crate::matte::Held {
                file: folder.join("a.mp4"),
                facts: crate::matte::Facts {
                    made_from: "a".into(),
                    frames: 88,
                    fps: 25.0,
                    width: 960,
                    height: 540,
                    poor,
                    covered: 0.2,
                    took: 1.0,
                },
            })
        };
        let print = |state: &crate::matte::State| {
            drawn_with(&clip, None, Some(25), &USUAL, stamp_of(state, &clip))
        };
        assert_ne!(print(&facts(vec![])), print(&facts(vec![(1.0, 2.0)])));
        assert_ne!(print(&facts(vec![])), print(&missing));
    }
}
