//! Planning the layouts of every clip of a video, from the clip files to the
//! clip files: the parts of the video the clips use are downloaded if they are
//! not yet, each clip is scanned once (and the scan saved), and the plan that
//! comes of it is written into the clip file.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use anyhow::Result;

use super::facecam;
use super::faces::Faces;
use super::plan::{self, CameraBox, Inputs, Report, FACECAM_LAYOUT};
use super::scan;
use super::settings::Settings;
use super::slot::{self, Area};
use crate::clips::{self, ClipFile, Rect};
use crate::intake::{self, Progress};
use crate::parallel;
use crate::problem::{Code, Problem};
use crate::speech::speakers;

/// How often the caller is told it is still planning.
const WAITING_EVERY: std::time::Duration = std::time::Duration::from_millis(500);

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

/// The one clip file of a video's work folder whose name starts with `prefix`; more than one is said in words for the person.
pub fn one_clip(folder: &Path, prefix: &str) -> Result<PathBuf> {
    let mut files = select_clips(clip_files(folder)?, Some(prefix))?;
    match (files.pop(), files.is_empty()) {
        (Some(file), true) => Ok(file),
        _ => Err(Problem::new(
            Code::BadInput,
            "That is more than one clip: say which with more of its name.",
        )
        .into()),
    }
}

/// What `run` tells while it works.
pub enum Event<'a> {
    /// The parts of the video the clips use are coming down.
    Download(Progress),
    /// A clip is planned and its file written. Clips are planned as soon as their part of the video has arrived, so these come
    /// while the download goes on.
    Planned(&'a Done),
    /// Still planning, a clip at a time, with nothing new to tell: about twice a second, for a screen that judges how far the
    /// planning has got by the clock.
    Waiting,
}

/// Plans the layout of every clip of the video in `folder` and writes it into the clip files.
pub fn run(
    home: &Path,
    folder: &Path,
    options: &Options,
    cancel: &AtomicBool,
    on_event: &mut dyn FnMut(Event),
) -> Result<Vec<Done>> {
    check_layout(options)?;
    run_files(home, folder, clip_files(folder)?, options, cancel, on_event)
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
///
/// The parts of the video the clips use come down a few at a time, and one worker plans the clips as the parts arrive: a clip
/// is scanned while the parts after its own are still coming, so that the planning is (nearly) done when the last part is.
/// The clips come back in the order of `files`.
pub fn run_files(
    home: &Path,
    folder: &Path,
    files: Vec<PathBuf>,
    options: &Options,
    cancel: &AtomicBool,
    on_event: &mut dyn FnMut(Event),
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
    let began = Instant::now();
    let (jobs, queue) = mpsc::channel::<(usize, intake::Manifest)>();
    let (results, finished) = mpsc::channel::<(usize, Result<Done>)>();
    let span = tracing::Span::current();
    let offline = crate::model::Offline::current();
    let mut done: Vec<Option<Done>> = (0..files.len()).map(|_| None).collect();
    thread::scope(|scope| -> Result<()> {
        // The worker owns the sender, so that the results end when it does.
        let (files, clips, settings, span) = (&files, &clips, &settings, &span);
        let worker = scope.spawn(move || {
            let _in_job = span.enter();
            let _offline = offline.enter();
            let mut faces = Faces::new(settings.scan.face_finder);
            for (index, manifest) in queue {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let made = plan_clip(
                    folder,
                    &manifest,
                    &files[index],
                    &clips[index],
                    options,
                    settings,
                    &mut faces,
                );
                let failed = made.is_err();
                let _ = results.send((index, made));
                if failed {
                    break;
                }
            }
        });
        let heard = RefCell::new(Heard {
            on_event,
            cancel,
            done: &mut done,
            failure: None,
        });
        let mut queued = vec![false; files.len()];
        let fetched = {
            let ready_to_plan = RefCell::new(&mut queued);
            intake::fetch_sections_as_they_come(
                folder,
                &windows,
                options.quality,
                cancel,
                &mut |progress| {
                    let mut heard = heard.borrow_mut();
                    heard.take_in(finished.try_iter());
                    (heard.on_event)(Event::Download(progress));
                },
                &mut |manifest| {
                    let mut queued = ready_to_plan.borrow_mut();
                    for (index, clip) in clips.iter().enumerate() {
                        let window = scan_window(clip, manifest, settings);
                        if !queued[index] && manifest.covers(folder, window, options.quality) {
                            queued[index] = true;
                            let _ = jobs.send((index, manifest.clone()));
                        }
                    }
                    heard.borrow_mut().take_in(finished.try_iter());
                },
            )
        };
        let manifest = fetched.as_ref().ok().cloned();
        // Whatever the downloads did not make ready is planned too, which says plainly what is missing.
        if let Some(manifest) = manifest {
            for index in (0..files.len()).filter(|index| !queued[*index]) {
                let _ = jobs.send((index, manifest.clone()));
            }
        }
        drop(jobs);
        let mut heard = heard.into_inner();
        // Ends when the worker has, having handed over its last result.
        loop {
            match finished.recv_timeout(WAITING_EVERY) {
                Ok(result) => heard.take_in(std::iter::once(result)),
                Err(mpsc::RecvTimeoutError::Timeout) => (heard.on_event)(Event::Waiting),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        let _ = worker.join();
        match (heard.failure.take(), fetched) {
            (Some(error), _) => Err(error),
            (None, Err(error)) => Err(error),
            (None, Ok(_)) => Ok(()),
        }
    })?;
    tracing::info!(
        clips = files.len(),
        secs = crate::logging::secs(began.elapsed()),
        "layouts planned"
    );
    // The parts fetched at 720p to look at the clips' stretches are not needed once the clips have their own 1080p parts.
    match crate::intake::drop_superseded(folder) {
        Ok(freed) if freed > 0 => tracing::info!(
            megabytes = freed / 1_000_000,
            "the smaller parts that a taller one holds were given back"
        ),
        Ok(_) => {}
        Err(error) => {
            tracing::warn!("the smaller parts of the picture were not given back: {error:#}")
        }
    }
    Ok(done.into_iter().flatten().collect())
}

/// What has come back from the worker, and what is done about it on the calling thread.
struct Heard<'a, 'b> {
    on_event: &'a mut dyn FnMut(Event),
    cancel: &'a AtomicBool,
    done: &'b mut Vec<Option<Done>>,
    /// The first clip that could not be planned.
    failure: Option<anyhow::Error>,
}

impl Heard<'_, '_> {
    fn take_in(&mut self, results: impl Iterator<Item = (usize, Result<Done>)>) {
        for (index, made) in results {
            match made {
                Ok(finished) => {
                    (self.on_event)(Event::Planned(&finished));
                    self.done[index] = Some(finished);
                }
                Err(error) => {
                    self.failure.get_or_insert(error);
                    // The downloads stop the way a cancel stops them.
                    self.cancel.store(true, Ordering::Relaxed);
                }
            }
        }
    }
}

/// Scans and plans one clip, and writes the plan into its clip file.
fn plan_clip(
    folder: &Path,
    manifest: &intake::Manifest,
    file: &Path,
    clip: &ClipFile,
    options: &Options,
    settings: &Settings,
    faces: &mut Faces,
) -> Result<Done> {
    let began = Instant::now();
    let mut clip = clip.clone();
    let (from, to) = window(&clip);
    let scan = scan::scan(
        folder,
        manifest,
        &clip.id,
        (from, to),
        options.quality,
        settings,
        faces,
    )?;
    let camera = if looks_for_camera(options) {
        camera_for(
            folder,
            manifest,
            &clip,
            &scan,
            (from, to),
            options.quality,
            settings,
        )?
    } else {
        None
    };
    let made = plan::plan(
        &clip,
        &Inputs {
            scan: &scan,
            settings,
            content_type: options.content_type,
            camera,
            layout: options.layout,
            wants_camera: wants_camera(options),
            voices: &speakers::read(folder),
        },
    );
    clip.parts = made.parts;
    clip.zooms = made.zooms;
    clip.layout_settings = made.layout_settings;
    clip.planned_for = Some(made.planned_for);
    // The show's own logos and pop-ups are left as they are: covering them left a visible smudge, and the founder prefers the source
    // picture untouched. The overlay scan still runs (scan.overlays) so a later choice can use it.
    clip.patches = Vec::new();
    clips::save(file, &clip)?;
    tracing::info!(
        clip = clip.id,
        parts = made.report.parts,
        secs = crate::logging::secs(began.elapsed()),
        "clip laid out"
    );
    Ok(Done {
        id: clip.id,
        file: file.to_path_buf(),
        report: made.report,
        camera,
    })
}

/// The plan of the clip with `layout` for all of it, as a person's pick: made from the clip's saved scan (and scanned now when it has none),
/// and not written anywhere, so that the caller can record it as one edit that can be undone.
pub fn replan(
    home: &Path,
    folder: &Path,
    manifest: &intake::Manifest,
    clip: &ClipFile,
    recipe: &clips::Recipe,
    layout: &str,
) -> Result<plan::Plan> {
    Replanner::new(home, folder, manifest, clip)?.plan(recipe, layout)
}

/// Plans a clip many ways from one reading of its scan: for the live preview of the studio, which asks for every layout at every shape and padding.
/// What does not depend on the style asked for (who said each word, the people of each shot, the colour grids) is worked out once here.
pub struct Replanner<'a> {
    clip: &'a ClipFile,
    settings: Settings,
    scan: scan::Scan,
    voices: Vec<speakers::Voice>,
    shared: plan::Shared,
    /// The streamer's camera the clip was planned with, for the layouts that show it (see [`CAMERA_LAYOUTS`]).
    camera: Option<CameraBox>,
}

/// One plan the studio asks of a [`Replanner`]: `recipe` gives the shape, padding and frame, `layout` the frame the clip is otherwise shown in.
/// `lean`: the parts hold no backdrop and no burned-in text (see [`plan::plan_with`]).
pub struct Job {
    pub recipe: clips::Recipe,
    pub layout: String,
    pub lean: bool,
}

impl<'a> Replanner<'a> {
    pub fn new(
        home: &Path,
        folder: &Path,
        manifest: &intake::Manifest,
        clip: &'a ClipFile,
    ) -> Result<Self> {
        let settings = Settings::load(home)?;
        let mut faces = Faces::new(settings.scan.face_finder);
        let scan = scan::scan(
            folder,
            manifest,
            &clip.id,
            window(clip),
            1080,
            &settings,
            &mut faces,
        )?;
        let voices = speakers::read(folder);
        let shared = plan::Shared::of(clip, &scan, &settings, &voices);
        // A layout that shows the camera is given the one the clip would be planned with, as far as that is known without looking at the picture again.
        let camera = known_camera(folder, clip, &scan).unwrap_or_else(|| camera_of(clip));
        Ok(Self {
            clip,
            settings,
            scan,
            voices,
            shared,
            camera,
        })
    }

    /// Whether the clip has a streamer's camera to show: what the layouts that show it are given.
    pub fn has_camera(&self) -> bool {
        self.camera.is_some()
    }

    /// How round the corners of a picture with rounded corners are, in the settings the plans are made with.
    pub fn corner_radius(&self) -> u32 {
        self.settings.layouts.shapes.card.radius
    }

    /// The shots of the clip with two, three and four people in them (`plan::people_in_shots`).
    pub fn people(&self) -> plan::Report {
        plan::people_in_shots(self.clip, &self.scan, &self.settings, &self.shared)
    }

    /// The plan of the clip as `recipe` says (its shape, padding and frame) with `layout` as the frame it is otherwise shown in.
    pub fn plan(&self, recipe: &clips::Recipe, layout: &str) -> Result<plan::Plan> {
        self.plan_on(&mut self.blank(), recipe, layout, false)
    }

    /// Every job's plan, in the order of the jobs, made on all of the Mac's cores.
    pub fn plan_all(&self, jobs: &[Job]) -> Vec<Result<plan::Plan>> {
        // Not every core: the window and the preview copy's encoder are working at the same time.
        let workers = thread::available_parallelism()
            .map_or(1, |cores| usize::from(cores).saturating_sub(1).clamp(1, 4));
        parallel::map_parallel_with(
            jobs,
            workers,
            || self.blank(),
            |picked, job| self.plan_on(picked, &job.recipe, &job.layout, job.lean),
        )
    }

    /// The clip with one part that is a person's pick, for [`Self::plan_on`] to put a style on.
    fn blank(&self) -> ClipFile {
        let mut picked = self.clip.clone();
        picked.parts = vec![clips::Part {
            start: self.clip.kept[0].start,
            layout: String::new(),
            crop: std::collections::BTreeMap::new(),
            speaker: None,
            picked: true,
            faces: Vec::new(),
            backdrop: None,
            burned: Vec::new(),
        }];
        picked
    }

    /// The plan of a job (the style `recipe`, the frame `layout`, `lean`) asked of `picked` (a clip from [`Self::blank`], which is changed to the job's style and layout and
    /// can be used again).
    fn plan_on(
        &self,
        picked: &mut ClipFile,
        recipe: &clips::Recipe,
        layout: &str,
        lean: bool,
    ) -> Result<plan::Plan> {
        check_layout(&Options {
            content_type: "podcast",
            layout: Some(layout),
            quality: 1080,
        })?;
        // The plan is made for the style that is about to be put on the clip: its shape, padding and frame.
        picked.recipe = Some(recipe.clone());
        picked.parts[0].layout.clear();
        picked.parts[0].layout.push_str(layout);
        Ok(plan::plan_with(
            picked,
            &Inputs {
                scan: &self.scan,
                settings: &self.settings,
                content_type: "podcast",
                camera: uses_camera(layout).then_some(self.camera).flatten(),
                layout: Some(layout),
                wants_camera: false,
                voices: &self.voices,
            },
            &self.shared,
            lean,
        ))
    }
}

/// The stretch of the video a clip's scan reads: the clip and a margin, kept inside the video.
fn scan_window(clip: &ClipFile, manifest: &intake::Manifest, settings: &Settings) -> (f64, f64) {
    scan::window(window(clip), manifest.info.duration, settings)
}

/// The first and the last second of the video the clip uses.
pub fn window(clip: &ClipFile) -> (f64, f64) {
    (clip.kept[0].start, clip.kept[clip.kept.len() - 1].end)
}

/// The layouts that show the streamer's camera and the game together.
pub const CAMERA_LAYOUTS: [&str; 6] = [
    FACECAM_LAYOUT,
    "gameplay_above_facecam",
    "game_with_inset",
    "game_with_window",
    "game_box_with_camera",
    "camera_band",
];

/// The layouts that are shown the camera when there is one and do as well without it: the game's own picture, which keeps the camera out of its crop.
const CAMERA_KEPT_OUT: [&str; 1] = ["game_only"];

/// Whether a layout is given the camera of the clip (see [`CAMERA_LAYOUTS`] and [`CAMERA_KEPT_OUT`]).
pub fn uses_camera(layout: &str) -> bool {
    CAMERA_LAYOUTS.contains(&layout) || CAMERA_KEPT_OUT.contains(&layout)
}

/// Whether the clips are planned with the streamer's camera, and one is asked for when none is found.
fn wants_camera(options: &Options) -> bool {
    options
        .layout
        .map_or(options.content_type == "gaming", |name| {
            CAMERA_LAYOUTS.contains(&name)
        })
}

/// Whether a camera is looked for at all: the layouts that need one, and those that keep it out of the game's picture.
fn looks_for_camera(options: &Options) -> bool {
    options
        .layout
        .map_or(options.content_type == "gaming", uses_camera)
}

/// The camera of a clip that is known without looking at its picture again: the one a person confirmed, else the one found for the whole stream (a
/// stream with no camera has none). `None` when neither is there.
fn known_camera(folder: &Path, clip: &ClipFile, scan: &scan::Scan) -> Option<Option<CameraBox>> {
    // The camera found for the stretch of the stream the clip is from (a stream whose camera moves between chapters has one for each).
    let at = clip
        .kept
        .first()
        .map_or(0.0, |span| (span.start + span.end) / 2.0);
    if let Some(confirmed) = confirmed_camera(clip) {
        return Some(Some(CameraBox {
            rect: confirmed,
            confirmed: true,
            cutout: crate::gaming::camera::saved_at(folder, at).is_some_and(|stream| stream.cutout),
        }));
    }
    // A stream's camera stays where it is: when the whole stream was looked at, its answer is the clip's (a stream with no camera
    // has none), and the clip's own look is not asked.
    let stream = crate::gaming::camera::saved_at(folder, at)?;
    let (width, height) = (f64::from(clip.video.width), f64::from(clip.video.height));
    // A streamer who is cut out and laid over the game has the game's own lines of text (subtitles) behind them: the crop is moved and
    // made tighter, for this clip, so that they are out of it where that can be helped.
    let mut shares = stream.camera;
    // (A round bubble is cropped to the bubble itself: there is no room round it to move to.)
    if stream.cutout && !stream.round {
        let words = text_in(scan);
        if let Some(clear) = crate::gaming::camera::avoid_text(&shares, stream.face, &words) {
            shares = clear;
        }
    }
    Some((!stream.none).then(|| {
        CameraBox {
            rect: Area::new(
                shares.x * width,
                shares.y * height,
                shares.width * width,
                shares.height * height,
            )
            .to_rect(width, height),
            confirmed: false,
            cutout: stream.cutout,
        }
    }))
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
    if let Some(known) = known_camera(folder, clip, scan) {
        return Ok(known);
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
        cutout: false,
    }))
}

/// The lines of text the scan read in the clip's picture, as shares of it (see [`crate::gaming::camera::Words`]).
fn text_in(scan: &scan::Scan) -> Vec<crate::gaming::camera::Words> {
    let (width, height) = (f64::from(scan.width), f64::from(scan.height));
    scan.samples
        .iter()
        .filter_map(|sample| sample.texts.as_ref())
        .flatten()
        .filter(|line| line.words >= 2)
        .map(|line| {
            (
                f64::from(line.x) / width,
                f64::from(line.y) / height,
                f64::from(line.x + line.width) / width,
                f64::from(line.y + line.height) / height,
            )
        })
        .collect()
}

/// The camera the clip was planned with, confirmed or found, as it is in the clip file.
fn camera_of(clip: &ClipFile) -> Option<CameraBox> {
    let settings = clip.layout_settings.get(FACECAM_LAYOUT)?;
    let rect: Rect = serde_json::from_value(settings.get("facecam")?.clone()).ok()?;
    Some(CameraBox {
        rect,
        confirmed: settings
            .get("confirmed")
            .and_then(|c| c.as_bool())
            .unwrap_or(false),
        cutout: false,
    })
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

    fn an_empty_scan() -> scan::Scan {
        scan::Scan {
            key: scan::Key {
                version: 1,
                file: "video.mp4".into(),
                from: 0.0,
                to: 1.0,
                settings: 0,
            },
            from: 0.0,
            to: 1.0,
            width: 1920,
            height: 1080,
            cuts: Vec::new(),
            samples: Vec::new(),
            overlays: Vec::new(),
        }
    }

    fn a_stream_camera(none: bool, cutout: bool) -> crate::gaming::camera::StreamCamera {
        crate::gaming::camera::StreamCamera {
            camera: crate::gaming::visual::Camera {
                x: 0.0,
                y: 0.5,
                width: 0.25,
                height: 0.25,
            },
            votes: 4,
            probes: 5,
            none,
            cutout,
            face: None,
            round: false,
        }
    }

    #[test]
    fn a_known_camera_is_the_confirmed_one_else_the_streams_and_a_stream_with_no_camera_has_none() {
        let folder = scratch("layouts-run-known-camera");
        let mut clip = made();
        clip.video.width = 1920;
        clip.video.height = 1080;
        let scan = an_empty_scan();
        // Nothing saved for the stream and nothing confirmed: not known, so the clip's own picture is looked at.
        assert!(known_camera(&folder, &clip, &scan).is_none());
        // The stream's camera, in pixels of the video; the flag for a cut-out comes from the stream.
        crate::gaming::camera::save(&folder, &a_stream_camera(false, true)).unwrap();
        let known = known_camera(&folder, &clip, &scan).unwrap().unwrap();
        assert_eq!(
            (known.rect, known.confirmed, known.cutout),
            (
                Rect {
                    x: 0,
                    y: 540,
                    width: 480,
                    height: 270
                },
                false,
                true
            )
        );
        // A stream with no camera: known to have none, with no search of the clip.
        crate::gaming::camera::save(&folder, &a_stream_camera(true, false)).unwrap();
        assert_eq!(known_camera(&folder, &clip, &scan), Some(None));
        // A camera a person confirmed wins over the stream's answer, even over "none".
        let facecam = json!({"x": 10, "y": 20, "width": 300, "height": 200});
        clip.layout_settings
            .entry(FACECAM_LAYOUT.into())
            .or_default()
            .extend([
                ("facecam".to_string(), facecam),
                ("confirmed".to_string(), json!(true)),
            ]);
        let known = known_camera(&folder, &clip, &scan).unwrap().unwrap();
        assert_eq!(
            (known.rect, known.confirmed),
            (
                Rect {
                    x: 10,
                    y: 20,
                    width: 300,
                    height: 200
                },
                true
            )
        );
    }

    #[test]
    fn a_camera_is_looked_for_by_the_layouts_that_use_one_and_asked_for_only_by_those_that_need_it()
    {
        let options = |content_type, layout| Options {
            content_type,
            layout,
            quality: 1080,
        };
        // A gaming video with no layout chosen looks for a camera and asks for one; a podcast does neither.
        assert!(
            looks_for_camera(&options("gaming", None)) && wants_camera(&options("gaming", None))
        );
        assert!(
            !looks_for_camera(&options("podcast", None))
                && !wants_camera(&options("podcast", None))
        );
        // The game alone looks for the camera, to keep it out of the game's picture, and does as well without one.
        assert!(
            looks_for_camera(&options("podcast", Some("game_only")))
                && !wants_camera(&options("podcast", Some("game_only")))
        );
        assert!(
            looks_for_camera(&options("gaming", Some("camera_band")))
                && wants_camera(&options("gaming", Some("camera_band")))
        );
        assert!(
            !looks_for_camera(&options("gaming", Some("speaker_focus")))
                && !wants_camera(&options("gaming", Some("speaker_focus")))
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
        )
        .err()
        .unwrap();
        let problem = Problem::of(&error);
        assert_eq!(problem.code, Code::BadInput);
        assert!(problem.fix.unwrap().contains("speaker_focus"));
    }

    /// A 24 second picture with sound, in a file of its own, if ffmpeg can make one.
    fn a_video_file(name: &str) -> Option<PathBuf> {
        let file = scratch(name).join("video.mp4");
        let made = std::process::Command::new(crate::intake::media::tool("ffmpeg").ok()?)
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=640x360:rate=25:duration=24",
            ])
            .args(["-f", "lavfi", "-i", "sine=frequency=300:duration=24"])
            .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-shortest"])
            .arg(&file)
            .status()
            .ok()?;
        made.success().then_some(file)
    }

    #[test]
    fn every_clip_is_planned_and_heard_of_and_the_results_come_back_in_the_order_of_the_files() {
        let Some(video) = a_video_file("layouts-run-all") else {
            return;
        };
        crate::process::with_home("layouts-run-all-home", || {
            let (folder, manifest) = intake::fetch(video.to_str().unwrap(), &mut |_| {}).unwrap();
            let files: Vec<PathBuf> = ["1-first", "2-second", "3-third"]
                .iter()
                .map(|id| {
                    let mut clip = made();
                    clip.id = (*id).into();
                    clip.video.key = manifest.info.key.clone();
                    clip.video.width = 640;
                    clip.video.height = 360;
                    clip.video.duration = 24.0;
                    let file = folder.join(clips::CLIPS_FOLDER).join(format!("{id}.json"));
                    clips::save(&file, &clip).unwrap();
                    file
                })
                .collect();
            let options = Options {
                content_type: "podcast",
                layout: None,
                quality: 1080,
            };
            let mut heard = Vec::new();
            let done = run_files(
                &crate::paths::home(),
                &folder,
                files.clone(),
                &options,
                &AtomicBool::new(false),
                &mut |event| {
                    if let Event::Planned(done) = event {
                        heard.push(done.id.clone());
                    }
                },
            )
            .unwrap();
            let ids = |clips: &[String]| clips.to_vec();
            assert_eq!(
                done.iter().map(|d| d.id.clone()).collect::<Vec<_>>(),
                ids(&["1-first".into(), "2-second".into(), "3-third".into()])
            );
            heard.sort();
            assert_eq!(heard, ["1-first", "2-second", "3-third"]);
            // The plan is in the clip files: nothing is left to choose.
            for file in &files {
                let clip = clips::load(file).unwrap();
                assert!(clip.parts.iter().all(|part| part.layout != "auto"));
            }
        });
    }

    #[test]
    fn a_clip_that_cannot_be_planned_stops_the_run_with_its_problem() {
        let Some(video) = a_video_file("layouts-run-fail") else {
            return;
        };
        crate::process::with_home("layouts-run-fail-home", || {
            let (folder, manifest) = intake::fetch(video.to_str().unwrap(), &mut |_| {}).unwrap();
            let mut clip = made();
            clip.video.key = manifest.info.key.clone();
            // A clip that lies beyond the end of the picture.
            clip.kept = vec![clips::Span {
                start: 100.0,
                end: 105.0,
            }];
            let file = folder.join(clips::CLIPS_FOLDER).join("1-late.json");
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, serde_json::to_string(&clip).unwrap()).unwrap();
            let options = Options {
                content_type: "podcast",
                layout: None,
                quality: 1080,
            };
            let outcome = run_files(
                &crate::paths::home(),
                &folder,
                vec![file],
                &options,
                &AtomicBool::new(false),
                &mut |_| {},
            );
            assert!(outcome.is_err());
        });
    }
}
