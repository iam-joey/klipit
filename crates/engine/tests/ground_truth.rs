//! The layouts against the test videos, whose facecam boxes and speakers were set by hand when the prototype
//! made its clips (the files in `examples/`, kept in each video's `clips/prototype` folder).
//!
//! These need the four test videos in `CLIPKIT_HOME` and a connection to download their clip parts, so they are
//! ignored by default: `CLIPKIT_HOME=work/home cargo test --release --test ground_truth -- --ignored --nocapture`.
//! Each prints its numbers; the test fails when a number is under what the phase asked for.

use std::path::{Path, PathBuf};

use clipkit_engine::clips::{self, ClipFile, Part, Rect};
use clipkit_engine::intake;
use clipkit_engine::layouts::run::{self, Options};
use clipkit_engine::layouts::scan::Scan;
use clipkit_engine::layouts::settings::Settings;
use clipkit_engine::paths;

fn video(key: &str, link: &str) -> PathBuf {
    let folder = paths::videos_dir().join(key);
    if !folder.join("video.json").is_file() {
        intake::fetch(link, &mut |_| {}).expect("the video can be brought in");
    }
    folder
}

/// The prototype's hand-made clip files of one set, copied so that the originals are never written to.
fn hand_made(folder: &Path, set: &str) -> (Vec<ClipFile>, Vec<PathBuf>) {
    let from = folder.join("clips/prototype").join(set);
    let to = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-truth-{set}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&to);
    std::fs::create_dir_all(&to).unwrap();
    let mut names: Vec<PathBuf> = std::fs::read_dir(&from)
        .expect("the prototype's clips are there")
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect();
    names.sort_by_key(|path| {
        path.file_name()
            .unwrap()
            .to_string_lossy()
            .split('-')
            .next()
            .unwrap()
            .parse::<u32>()
            .unwrap()
    });
    let copies: Vec<PathBuf> = names
        .iter()
        .map(|name| to.join(name.file_name().unwrap()))
        .collect();
    for (name, copy) in names.iter().zip(&copies) {
        std::fs::copy(name, copy).unwrap();
    }
    (
        names
            .iter()
            .map(|name| clips::load(name).unwrap())
            .collect(),
        copies,
    )
}

fn plan(folder: &Path, files: &[PathBuf], content_type: &str) -> Vec<run::Done> {
    let options = Options {
        content_type,
        layout: None,
        quality: 1080,
    };
    run::run_files(
        &paths::home(),
        folder,
        files.to_vec(),
        &options,
        &std::sync::atomic::AtomicBool::new(false),
        &mut |event| {
            if let run::Event::Planned(done) = event {
                eprintln!("  planned {}", done.id)
            }
        },
    )
    .expect("the layouts are planned")
}

fn part_at(parts: &[Part], time: f64) -> &Part {
    parts
        .iter()
        .rfind(|part| part.start <= time + 1e-6)
        .unwrap_or(&parts[0])
}

fn scan_of(folder: &Path, id: &str) -> Scan {
    paths::read_json(&folder.join("layout-scans").join(format!("{id}.json")))
        .expect("the scan was saved")
}

fn inside(crop: &Rect, x: f64, y: f64) -> bool {
    x >= f64::from(crop.x)
        && x <= f64::from(crop.x + crop.width)
        && y >= f64::from(crop.y)
        && y <= f64::from(crop.y + crop.height)
}

#[test]
#[ignore = "needs the test videos"]
fn podcast_every_crop_holds_the_person_speaking() {
    let folder = video(
        "youtube-gbeXe_o-Xf4",
        "https://www.youtube.com/watch?v=gbeXe_o-Xf4",
    );
    let (hand, files) = hand_made(&folder, "podcast");
    let done = plan(&folder, &files, "podcast");
    let (
        mut two_right,
        mut two_wrong,
        mut two_blur,
        mut one_held,
        mut one_blur,
        mut one_missed,
        mut label_right,
        mut label_total,
    ) = (0, 0, 0, 0, 0, 0, 0, 0);
    let mut parts_total = 0;
    let (mut title_over, mut most_title, mut most_captions) = (0, 0.0_f64, 0.0_f64);
    for (truth, made) in hand.iter().zip(&done) {
        let result = clips::load(&made.file).unwrap();
        let scan = scan_of(&folder, &result.id);
        parts_total += result.parts.len();
        let (over, title, captions) = title_and_captions_over_the_face(&result);
        title_over += over;
        most_title = most_title.max(title);
        most_captions = most_captions.max(captions);
        let cap = Settings::load(&paths::home())
            .unwrap()
            .layouts
            .speaker_focus
            .max_enlargement;
        let most = most_enlarged(&result);
        eprintln!("   most enlarged {most:.2} times (limit {cap})");
        assert!(
            most <= cap + 0.01,
            "{} blows a crop up {most:.2} times",
            result.id
        );
        let sides = truth
            .layout_settings
            .values()
            .find_map(|settings| settings.get("speakers"))
            .expect("the prototype's speakers");
        let (host, guest) = (
            sides["host"].as_str().unwrap(),
            sides["guest"].as_str().unwrap(),
        );
        for sample in &scan.samples {
            if !result
                .kept
                .iter()
                .any(|span| sample.t >= span.start && sample.t < span.end)
            {
                continue;
            }
            // A look within a quarter of a second of a camera cut may show either side of it, and the hand-set
            // speaker times are not exact to the frame either.
            if scan.cuts.iter().any(|cut| (cut - sample.t).abs() < 0.25) {
                continue;
            }
            let mut faces: Vec<_> = sample
                .faces
                .iter()
                .filter(|face| {
                    f64::from(face.height) >= 0.08 * f64::from(scan.height) && face.score >= 0.8
                })
                .collect();
            faces.sort_by(|a, b| a.centre().0.total_cmp(&b.centre().0));
            let part = part_at(&result.parts, sample.t);
            let said = part_at(&truth.parts, sample.t).speaker.as_deref();
            let wanted = match said {
                Some("host") => host,
                _ => guest,
            };
            let blur = part.layout == "full_frame_on_blur";
            match faces.len() {
                0 => {}
                1 => {
                    let (x, y) = faces[0].centre();
                    if blur {
                        one_blur += 1
                    } else if inside(&part.crop["picture"], x, y) {
                        one_held += 1
                    } else {
                        one_missed += 1;
                        eprintln!(
                            "  MISS one face at {:.2} in {}: face ({x:.0}, {y:.0}), crop {:?}",
                            sample.t, result.id, part.crop["picture"]
                        )
                    }
                }
                _ => {
                    let face = if wanted == "left" {
                        faces[0]
                    } else {
                        faces[faces.len() - 1]
                    };
                    let (x, y) = face.centre();
                    if blur {
                        two_blur += 1
                    } else if inside(&part.crop["picture"], x, y) {
                        two_right += 1
                    } else {
                        two_wrong += 1;
                        eprintln!("  MISS two faces at {:.2} in {}: wanted {wanted} at ({x:.0}, {y:.0}), part from {:.2} {:?}, crop {:?}", sample.t, result.id, part.start, part.speaker, part.crop["picture"])
                    }
                    if let Some(label) = part.speaker.as_deref() {
                        label_total += 1;
                        label_right += usize::from(label == wanted);
                    }
                }
            }
        }
        eprintln!(
            "{}: {} parts: {:?}",
            result.id,
            result.parts.len(),
            result
                .parts
                .iter()
                .map(|part| (part.start, part.layout.as_str(), part.speaker.as_deref()))
                .collect::<Vec<_>>()
        );
        eprintln!("   fallbacks: {:?}", made.report.fallbacks);
    }
    eprintln!("PODCAST: {parts_total} parts in 5 clips");
    eprintln!("  parts where the title sits over the chin: {title_over}; most of a face the title covers {:.0}%, most of a face the captions cover {:.0}%", most_title * 100.0, most_captions * 100.0);
    eprintln!("  one face in the shot: crop holds it {one_held} looks, whole picture on blur {one_blur}, missed {one_missed}");
    eprintln!("  two faces: crop holds the speaker {two_right} looks, on blur {two_blur}, wrong person {two_wrong}; speaker label right {label_right} of {label_total}");
    assert_eq!(
        (one_missed, two_wrong, one_blur),
        (0, 0, 0),
        "a crop that is not on the person speaking, or a close-up that fell back to blur"
    );
}

/// For each speaker-focus part of the clip: how many have the title over the face, and the most of the face
/// (as a share of its height) the title and the captions cover. The face is taken as it lands on the frame
/// without the jump-cut zoom, which is let go when the title has no room.
fn title_and_captions_over_the_face(clip: &ClipFile) -> (usize, f64, f64) {
    let Some(zones) = clip
        .layout_settings
        .get("speaker_focus")
        .and_then(|settings| settings.get("safe_zones"))
    else {
        return (0, 0.0, 0.0);
    };
    let band = |name: &str| {
        (
            zones[name]["y"].as_f64().unwrap(),
            zones[name]["y"].as_f64().unwrap() + zones[name]["height"].as_f64().unwrap(),
        )
    };
    let covered = |(top, bottom): (f64, f64), face: (f64, f64)| {
        ((bottom.min(face.1) - top.max(face.0)).max(0.0)) / (face.1 - face.0)
    };
    let (mut over, mut most_title, mut most_captions) = (0, 0.0_f64, 0.0_f64);
    for part in clip
        .parts
        .iter()
        .filter(|part| part.layout == "speaker_focus")
    {
        let (crop, focus) = (part.crop["picture"], part.crop["focus"]);
        let scale = 1080.0 / f64::from(crop.width);
        let face = (
            (f64::from(focus.y) - f64::from(crop.y)) * scale,
            (f64::from(focus.y + focus.height) - f64::from(crop.y)) * scale,
        );
        let (title, captions) = (
            covered(band("title"), face),
            covered(band("captions"), face),
        );
        over += usize::from(title > 0.0);
        most_title = most_title.max(title);
        most_captions = most_captions.max(captions);
    }
    (over, most_title, most_captions)
}

/// The most any crop of the clip is blown up, worked out again from what was written in the file: each piece's
/// size on the frame over its size in the source, times the zoom. Whole-picture layouts are not counted: they
/// never blow a crop up past the limit, they are what a crop that would is replaced with.
fn most_enlarged(clip: &ClipFile) -> f64 {
    let mut most: f64 = 0.0;
    for (index, part) in clip.parts.iter().enumerate() {
        let Some(placement) = clip
            .layout_settings
            .get(&part.layout)
            .and_then(|settings| settings.get("placement"))
        else {
            continue;
        };
        if part.layout == "full_frame_on_blur" || part.layout == "band_on_black" {
            continue;
        }
        let until = clip
            .parts
            .get(index + 1)
            .map_or(f64::MAX, |next| next.start);
        let zoom = clip
            .zooms
            .iter()
            .filter(|zoom| zoom.at < until)
            .map(|zoom| zoom.zoom)
            .fold(1.0, f64::max);
        for (piece, crop) in &part.crop {
            if let Some(on_frame) = placement.get(piece) {
                let zoom = if piece == "picture" { zoom } else { 1.0 };
                most = most.max(on_frame["width"].as_f64().unwrap() / f64::from(crop.width) * zoom);
            }
        }
    }
    most
}

/// Each edge of `found` as a share of the hand-measured box's own width or height.
fn edge_error(found: &Rect, hand: &Rect) -> f64 {
    let (hw, hh) = (f64::from(hand.width), f64::from(hand.height));
    let (x0, y0) = (
        (f64::from(found.x) - f64::from(hand.x)).abs() / hw,
        (f64::from(found.y) - f64::from(hand.y)).abs() / hh,
    );
    let (x1, y1) = (
        ((found.x + found.width) as f64 - (hand.x + hand.width) as f64).abs() / hw,
        ((found.y + found.height) as f64 - (hand.y + hand.height) as f64).abs() / hh,
    );
    x0.max(y0).max(x1).max(y1)
}

fn overlap(found: &Rect, hand: &Rect) -> f64 {
    let wide = ((found.x + found.width).min(hand.x + hand.width) as f64
        - found.x.max(hand.x) as f64)
        .max(0.0);
    let high = ((found.y + found.height).min(hand.y + hand.height) as f64
        - found.y.max(hand.y) as f64)
        .max(0.0);
    let both = wide * high;
    both / (f64::from(found.width * found.height) + f64::from(hand.width * hand.height) - both)
}

/// Compares the camera of each clip to the hand-measured one that is shown for most of the clip.
fn cameras(set: &str, folder: &Path, content_type: &str) -> Vec<(String, Option<f64>)> {
    let (hand, files) = hand_made(folder, set);
    let done = plan(folder, &files, content_type);
    let mut errors = Vec::new();
    for (truth, made) in hand.iter().zip(&done) {
        let result = clips::load(&made.file).unwrap();
        // The camera the hand-made clip shows for longest.
        let end = truth.kept.last().unwrap().end;
        let mut shown: Vec<(f64, &Rect)> = Vec::new();
        for (index, part) in truth.parts.iter().enumerate() {
            let until = truth.parts.get(index + 1).map_or(end, |next| next.start);
            if let Some(face) = part.crop.get("face") {
                shown.push((until - part.start, face));
            }
        }
        let hand_box = shown
            .iter()
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, rect)| **rect);
        let found = result
            .parts
            .iter()
            .find_map(|part| (part.layout == "facecam_above_gameplay").then(|| part.crop["face"]));
        match (found, hand_box) {
            (Some(found), Some(hand_box)) => {
                let (error, iou) = (edge_error(&found, &hand_box), overlap(&found, &hand_box));
                let raw = result.layout_settings["facecam_above_gameplay"]["facecam"].clone();
                eprintln!("  {:40} hand {:?}  found {:?}  worst edge {:.1}% of the box, overlap {:.3}   (border {})", result.id, hand_box, found, error * 100.0, iou, raw);
                errors.push((result.id.clone(), Some(error)));
            }
            (None, hand_box) => {
                eprintln!(
                    "  {:40} hand {:?}  NO CAMERA: {}",
                    result.id,
                    hand_box,
                    made.report
                        .asks
                        .first()
                        .map_or("(not asked)".to_string(), |ask| ask.to_string())
                );
                errors.push((result.id.clone(), None));
            }
            (Some(found), None) => eprintln!(
                "  {:40} found {:?}, the hand-made clip has none",
                result.id, found
            ),
        }
        let cap = Settings::load(&paths::home())
            .unwrap()
            .layouts
            .facecam_above_gameplay
            .max_enlargement;
        let most = most_enlarged(&result);
        assert!(
            most <= cap + 0.01,
            "{} blows a crop up {most:.2} times, past the limit of {cap}",
            result.id
        );
    }
    errors
}

fn gaming_boxes(key: &str, link: &str, set: &str) {
    let folder = video(key, link);
    let errors = cameras(set, &folder, "gaming");
    let found = errors.iter().filter(|(_, error)| error.is_some()).count();
    let within = errors
        .iter()
        .filter(|(_, error)| error.is_some_and(|error| error <= 0.05))
        .count();
    eprintln!("{set}: camera found in {found} of {} clips, within 5% of the hand-measured box in {within}", errors.len());
    assert_eq!(found, errors.len(), "a clip with no camera found");
    assert_eq!(
        within,
        errors.len(),
        "a camera more than 5% from the hand-measured one"
    );
}

#[test]
#[ignore = "needs the test videos"]
fn stream_with_a_boxed_camera_that_moved() {
    gaming_boxes(
        "youtube-7mjhCbFi9Wk",
        "https://www.youtube.com/watch?v=7mjhCbFi9Wk",
        "gaming-scored",
    );
}

#[test]
#[ignore = "needs the test videos"]
fn stream_with_a_boxed_camera() {
    gaming_boxes(
        "youtube-kR8bhkVAgBY",
        "https://www.youtube.com/watch?v=kR8bhkVAgBY",
        "gaming-facecam-box",
    );
}

#[test]
#[ignore = "needs the test videos"]
fn stream_where_the_players_are_overlaid_with_no_box_asks_the_user() {
    // The hand-made clips of this stream were kept with the other stream's, but are of its own video.
    let folder = video(
        "youtube-Ra6sNe8s2Hc",
        "https://www.youtube.com/watch?v=Ra6sNe8s2Hc",
    );
    let (_, files) = hand_made(
        &paths::videos_dir().join("youtube-kR8bhkVAgBY"),
        "gaming-facecam-overlay",
    );
    let done = plan(&folder, &files, "gaming");
    for made in &done {
        let result = clips::load(&made.file).unwrap();
        eprintln!(
            "  {:40} layouts {:?}  asks: {}",
            result.id,
            made.report.seconds,
            made.report
                .asks
                .first()
                .map_or("none".to_string(), |ask| ask.to_string())
        );
    }
    let asked = done
        .iter()
        .filter(|made| {
            made.report
                .asks
                .iter()
                .any(|ask| ask.code == clipkit_engine::problem::Code::NoFacecam)
        })
        .count();
    eprintln!(
        "no clean facecam reported for {asked} of {} clips",
        done.len()
    );
    assert_eq!(asked, done.len());
}
