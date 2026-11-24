//! Planning the layouts of every clip of a video, from the clip files to the
//! clip files: the parts of the video the clips use are downloaded if they are
//! not yet, each clip is scanned once (and the scan saved), and the plan that
//! comes of it is written into the clip file.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use anyhow::Result;

use super::facecam;
use super::faces::Detector;
use super::plan::{self, CameraBox, Inputs, Report, FACECAM_LAYOUT};
use super::scan;
use super::settings::Settings;
use super::slot::{self, Area};
use crate::clips::{self, ClipFile, Rect};
use crate::intake::{self, Progress};
use crate::problem::{Code, Problem};

pub struct Options<'a> {
    /// The kind of video: "podcast" or "gaming".
    pub content_type: &'a str,
    /// A layout to use for every clip, instead of choosing one.
    pub layout: Option<&'a str>,
    /// The tallest picture to download for the parts the clips use.
    pub quality: u32,
}

/// What was done for one clip.
pub struct Done {
    pub id: String,
    pub file: PathBuf,
    pub report: Report,
    /// The camera that was used, found or confirmed, in pixels of the video.
    pub camera: Option<CameraBox>,
}

/// The clip files of a video, in the order of their names.
pub fn clip_files(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> = match std::fs::read_dir(folder.join(clips::CLIPS_FOLDER)) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| {
                path.is_file()
                    && path
                        .extension()
                        .is_some_and(|extension| extension == "json")
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    files.sort_by_key(|path| {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let number: u32 = name
            .split('-')
            .next()
            .and_then(|number| number.parse().ok())
            .unwrap_or(u32::MAX);
        (number, name)
    });
    if files.is_empty() {
        return Err(
            Problem::new(Code::NoPicks, "This video has no clip files yet.")
                .fix("Make the clips first.")
                .into(),
        );
    }
    Ok(files)
}

/// The clip files whose names start with `prefix`; all of them when there is none.
pub fn select_clips(files: Vec<PathBuf>, prefix: Option<&str>) -> Result<Vec<PathBuf>> {
    let Some(wanted) = prefix else {
        return Ok(files);
    };
    let chosen: Vec<PathBuf> = files
        .into_iter()
        .filter(|file| {
            file.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(wanted))
        })
        .collect();
    if chosen.is_empty() {
        return Err(Problem::new(
            Code::BadInput,
            format!("No clip of this video has a name that starts with \"{wanted}\"."),
        )
        .fix("Use the start of a clip's name as `clipkit clips` lists it.")
        .into());
    }
    Ok(chosen)
}

/// Plans the layout of every clip of the video in `folder` and writes it into the clip files.
/// `on_done` hears of each clip as it is finished, since a scan takes a while.
pub fn run(
    home: &Path,
    folder: &Path,
    options: &Options,
    cancel: &AtomicBool,
    on_download: &mut dyn FnMut(Progress),
    on_done: &mut dyn FnMut(&Done),
) -> Result<Vec<Done>> {
    check_layout(options)?;
    run_files(
        home,
        folder,
        clip_files(folder)?,
        options,
        cancel,
        on_download,
        on_done,
    )
}

/// Refuses a layout that does not exist, before anything is downloaded.
fn check_layout(options: &Options) -> Result<()> {
    if let Some(name) = options.layout.filter(|name| slot::find(name).is_none()) {
        let names: Vec<&str> = slot::all().iter().map(|layout| layout.name()).collect();
        return Err(
            Problem::new(Code::BadInput, format!("\"{name}\" is not a layout."))
                .fix(format!("Use one of: {}.", names.join(", ")))
                .into(),
        );
    }
    Ok(())
}

/// Like [`run`], for the clip files given.
pub fn run_files(
    home: &Path,
    folder: &Path,
    files: Vec<PathBuf>,
    options: &Options,
    cancel: &AtomicBool,
    on_download: &mut dyn FnMut(Progress),
    on_done: &mut dyn FnMut(&Done),
) -> Result<Vec<Done>> {
    check_layout(options)?;
    let settings = Settings::load(home)?;
    let clips: Vec<ClipFile> = files
        .iter()
        .map(|file| clips::load(file))
        .collect::<Result<_>>()?;
    let windows: Vec<(f64, f64)> = clips
        .iter()
        .map(window)
        .map(|(from, to)| (from - settings.scan.margin, to + settings.scan.margin))
        .collect();
    let manifest = intake::fetch_sections(folder, &windows, options.quality, cancel, on_download)?;
    let detector = Detector::new()?;
    let mut done = Vec::new();
    for (file, mut clip) in files.into_iter().zip(clips) {
        let (from, to) = window(&clip);
        let scan = scan::scan(
            folder,
            &manifest,
            &clip.id,
            (from, to),
            options.quality,
            &settings,
            &detector,
        )?;
        let camera = if wants_camera(options) {
            camera_for(
                folder,
                &manifest,
                &clip,
                &scan,
                (from, to),
                options.quality,
                &settings,
            )?
        } else {
            None
        };
        let made = plan::plan(
            &clip,
            &Inputs {
                scan: &scan,
                settings: &settings,
                content_type: options.content_type,
                camera,
                layout: options.layout,
                wants_camera: wants_camera(options),
            },
        );
        clip.parts = made.parts;
        clip.zooms = made.zooms;
        clip.layout_settings = made.layout_settings;
        clips::save(&file, &clip)?;
        let finished = Done {
            id: clip.id,
            file,
            report: made.report,
            camera,
        };
        on_done(&finished);
        done.push(finished);
    }
    Ok(done)
}

/// The first and the last second of the video the clip uses.
fn window(clip: &ClipFile) -> (f64, f64) {
    (clip.kept[0].start, clip.kept[clip.kept.len() - 1].end)
}

fn wants_camera(options: &Options) -> bool {
    options
        .layout
        .map_or(options.content_type == "gaming", |name| {
            name == FACECAM_LAYOUT
        })
}

/// The camera of a clip: the one a person confirmed, else the one that is found.
fn camera_for(
    folder: &Path,
    manifest: &intake::Manifest,
    clip: &ClipFile,
    scan: &scan::Scan,
    (from, to): (f64, f64),
    height: u32,
    settings: &Settings,
) -> Result<Option<CameraBox>> {
    if let Some(confirmed) = confirmed_camera(clip) {
        return Ok(Some(CameraBox {
            rect: confirmed,
            confirmed: true,
        }));
    }
    let found = facecam::find_in_clip(
        folder,
        manifest,
        &clip.id,
        (from, to),
        height,
        scan,
        settings,
    )?;
    let to_video = f64::from(clip.video.width) / f64::from(scan.width);
    Ok(found.map(|found| CameraBox {
        rect: Area::from(found.rect)
            .scaled(to_video)
            .to_rect(f64::from(clip.video.width), f64::from(clip.video.height)),
        confirmed: false,
    }))
}

/// The camera a person has said is right, in the clip file.
pub fn confirmed_camera(clip: &ClipFile) -> Option<Rect> {
    let settings = clip.layout_settings.get(FACECAM_LAYOUT)?;
    if settings.get("confirmed")?.as_bool() != Some(true) {
        return None;
    }
    serde_json::from_value(settings.get("facecam")?.clone()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::process::scratch;
    use serde_json::json;

    #[test]
    fn clip_files_come_in_the_order_of_their_numbers_and_a_folder_with_none_is_a_plain_problem() {
        let folder = scratch("layouts-run-files");
        assert_eq!(
            Problem::of(&clip_files(&folder).unwrap_err()).code,
            Code::NoPicks
        );
        let clips = folder.join(clips::CLIPS_FOLDER);
        std::fs::create_dir_all(clips.join("prototype")).unwrap();
        for name in ["10-b.json", "2-a.json", "1-c.json", "notes.txt"] {
            std::fs::write(clips.join(name), "{}").unwrap();
        }
        let names: Vec<String> = clip_files(&folder)
            .unwrap()
            .iter()
            .map(|file| file.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["1-c.json", "2-a.json", "10-b.json"]);
    }

    #[test]
    fn a_camera_is_confirmed_only_when_a_person_said_so() {
        let mut clip = made();
        assert_eq!(confirmed_camera(&clip), None);
        let facecam = json!({"x": 0, "y": 472, "width": 388, "height": 218});
        clip.layout_settings
            .entry(FACECAM_LAYOUT.into())
            .or_default()
            .extend([
                ("facecam".to_string(), facecam.clone()),
                ("confirmed".to_string(), json!(false)),
            ]);
        assert_eq!(confirmed_camera(&clip), None);
        clip.layout_settings
            .get_mut(FACECAM_LAYOUT)
            .unwrap()
            .insert("confirmed".into(), json!(true));
        assert_eq!(
            confirmed_camera(&clip),
            Some(Rect {
                x: 0,
                y: 472,
                width: 388,
                height: 218
            })
        );
    }

    #[test]
    fn a_layout_that_does_not_exist_is_refused_before_anything_is_downloaded() {
        let (home, folder) = (scratch("layouts-run-home"), scratch("layouts-run-folder"));
        let options = Options {
            content_type: "podcast",
            layout: Some("nope"),
            quality: 1080,
        };
        let error = run(
            &home,
            &folder,
            &options,
            &AtomicBool::new(false),
            &mut |_| {},
            &mut |_| {},
        )
        .err()
        .unwrap();
        let problem = Problem::of(&error);
        assert_eq!(problem.code, Code::BadInput);
        assert!(problem.fix.unwrap().contains("speaker_focus"));
    }
}
