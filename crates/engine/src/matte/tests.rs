use super::*;

fn styled(recipe: serde_json::Value) -> ClipFile {
    let mut clip = crate::clips::tests::made();
    clip.recipe = Some(serde_json::from_value(recipe).unwrap());
    clip
}

#[test]
fn a_camera_shot_is_poor_as_a_whole_when_most_of_its_frames_are_and_never_in_part() {
    let fps = 25.0;
    // Three shots: frames 0 to 99, 100 to 174 and 175 to 249.
    let starts = [0, 100, 175];
    let mut poor = vec![false; 250];
    // A few poor frames in the first shot (a hand over the lens): the shot is good, all of it.
    poor[10..30].fill(true);
    // Most of the second shot is poor: all of it is, to its first and last frame.
    poor[110..170].fill(true);
    assert_eq!(poor_stretches(&poor, &starts, fps), [(4.0, 7.0)]);
    // Two poor shots that follow each other are one stretch, and a clip with no cut is one shot.
    poor[175..250].fill(true);
    assert_eq!(poor_stretches(&poor, &starts, fps), [(4.0, 10.0)]);
    assert!(poor_stretches(&[false; 100], &[0], fps).is_empty());
    assert_eq!(poor_stretches(&[true; 50], &[0], fps), [(0.0, 2.0)]);
    // Exactly half is not most.
    let mut half = vec![false; 100];
    half[..50].fill(true);
    assert!(poor_stretches(&half, &[0], fps).is_empty());
}

#[test]
fn a_frame_is_poor_with_nobody_in_it_or_when_much_of_it_is_neither_a_person_nor_not() {
    let mut matte = vec![0u8; 1000];
    assert_eq!(judge(&matte), (0.0, 0.0, 0.0));
    assert!(poor_frame(&matte), "nobody");
    matte[..300].fill(255);
    let (share, unsure, grey) = judge(&matte);
    assert!((share - 0.3).abs() < 1e-9 && unsure == 0.0 && grey == 0.0);
    assert!(!poor_frame(&matte));
    // A person far from the camera that Vision half sees, beside one it is sure of: a small share of what was found, but enough of the picture.
    matte[300..400].fill(120);
    assert!(judge(&matte).1 < UNSURE && judge(&matte).2 > UNSURE_AREA);
    assert!(poor_frame(&matte));
}

#[test]
fn a_solid_matte_is_poor_as_it_would_cover_the_words_like_a_plain_rectangle() {
    // Everything a person: nothing to cut out, and a rectangle over the words.
    assert!(poor_frame(&vec![255u8; 1000]));
    // A person that fills most of the picture is still good.
    let mut close = vec![255u8; 1000];
    close[..100].fill(0);
    assert!(!poor_frame(&close));
}

#[test]
fn the_small_grey_picture_of_a_frame_is_the_size_the_cut_finder_reads() {
    let mut thumbs = Vec::new();
    glance(&vec![40u8; 640 * 360 * 4], 640, 360, &mut thumbs);
    glance(&vec![200u8; 640 * 360 * 4], 640, 360, &mut thumbs);
    assert_eq!(thumbs.len(), 2 * cuts::THUMB_LEN);
    assert!(
        thumbs[..cuts::THUMB_LEN].iter().all(|grey| *grey == 40)
            && thumbs[cuts::THUMB_LEN..].iter().all(|grey| *grey == 200)
    );
}

#[test]
fn a_matte_is_no_wider_than_it_needs_to_be_and_keeps_the_shape_of_the_picture() {
    assert_eq!(size_for(1920, 1080), (960, 540));
    assert_eq!(size_for(1280, 720), (960, 540));
    assert_eq!(size_for(640, 360), (640, 360));
}

fn picture(fps: (u32, u32)) -> Picture {
    Picture {
        file: "x.mp4".into(),
        source_start: 0.0,
        width: 1920,
        height: 1080,
        fps,
        first_frame_at: 0.0,
        colour: crate::export::source::Colour::standard(),
    }
}

#[test]
fn the_frames_of_the_kept_parts_are_read_one_after_the_other_as_the_export_cuts_them() {
    let spans = [
        FrameSpan {
            first: 50,
            count: 25,
            from: 2.0,
        },
        FrameSpan {
            first: 100,
            count: 10,
            from: 4.0,
        },
    ];
    let filter = frames_filter(
        &spans,
        &Reading::new(50, 25.0),
        &picture((25, 1)),
        (960, 540),
        "bgra",
    );
    assert!(
        filter.contains("[v0]trim=start=0.000000:end=1.000000")
            && filter.contains("[v1]trim=start=2.000000:end=2.400000"),
        "{filter}"
    );
    assert!(
        filter.ends_with(
            "[t0][t1]concat=n=2:v=1:a=0,fps=25/1,scale=960:540:flags=bicubic,format=bgra[out]"
        ),
        "{filter}"
    );
}

#[test]
fn a_clip_stands_with_its_matte_in_one_of_three_ways_and_a_missing_one_is_poor_all_through() {
    let folder = crate::process::scratch("matte-of");
    let plain = crate::clips::tests::made();
    assert_eq!(of(&folder, &plain), State::NotNeeded);
    assert_eq!(
        (State::NotNeeded.poor(&plain), State::NotNeeded.poor_share()),
        (None, None)
    );
    // Words behind the speaker, a line round the speaker: the look is drawn with a matte, and there is none yet.
    for recipe in [
        json!({"name": "x", "captions": {"place": "behind"}}),
        json!({"name": "x", "cutout": {"outline": "#ffffff"}}),
    ] {
        let clip = styled(recipe);
        let state = of(&folder, &clip);
        assert_eq!(state, State::Missing);
        assert!(state.poor(&clip).unwrap()[0].1 > clip.seconds());
        assert_eq!(state.poor_share(), Some(1.0));
        assert_eq!(state.held(), None);
    }
    // Words behind the speaker with the captions off are no words at all: no matte is made for them.
    assert_eq!(
        of(
            &folder,
            &styled(json!({"name": "x", "captions": {"place": "behind", "off": true}}))
        ),
        State::NotNeeded
    );

    // A matte that is there: held, with its poor stretches, until what the clip keeps changes; and it goes with the clip.
    let mut clip = styled(json!({"name": "x", "captions": {"place": "behind"}}));
    let facts = Facts {
        made_from: made_from(&clip),
        frames: 88,
        fps: 25.0,
        width: 960,
        height: 540,
        poor: vec![(1.0, 2.0)],
        covered: 0.2,
        took: 1.0,
    };
    std::fs::create_dir_all(folder.join(FOLDER)).unwrap();
    std::fs::write(file(&folder, &clip.id), b"video").unwrap();
    std::fs::write(
        facts_file(&folder, &clip.id),
        serde_json::to_string(&facts).unwrap(),
    )
    .unwrap();
    let state = of(&folder, &clip);
    assert_eq!(state.held().map(|held| &held.facts), Some(&facts));
    assert_eq!(state.poor(&clip), Some(vec![(1.0, 2.0)]));
    // Another look of the same clip reuses it.
    let mut restyled = clip.clone();
    restyled.recipe = Some(
        serde_json::from_value(
            json!({"name": "y", "cutout": {"outline": "#ff0000"}, "frame": "close"}),
        )
        .unwrap(),
    );
    assert!(of(&folder, &restyled).held().is_some());
    clip.kept[0].end += 0.2;
    assert_eq!(of(&folder, &clip), State::Missing);
    remove(&folder, &clip.id);
    assert_eq!(of(&folder, &restyled), State::Missing);
    assert!(!file(&folder, &clip.id).exists() && !facts_file(&folder, &clip.id).exists());
}

#[test]
fn a_matte_made_from_other_frames_than_the_picture_has_is_not_drawn_with() {
    let clip = styled(json!({"name": "x", "captions": {"place": "behind"}}));
    let frames = total_frames(&frame_spans(&clip, &picture((25, 1))));
    let held = |frames: i64, fps: f64| Held {
        file: "/v/mattes/a.mp4".into(),
        facts: Facts {
            made_from: made_from(&clip),
            frames,
            fps,
            width: 960,
            height: 540,
            poor: Vec::new(),
            covered: 0.2,
            took: 1.0,
        },
    };
    assert!(held(frames, 25.0).fits(&clip, &picture((25, 1))));
    // One frame off, or a picture at another frame rate (a download at 50 frames a second): the words would land on the face.
    assert!(!held(frames + 1, 25.0).fits(&clip, &picture((25, 1))));
    assert!(!held(frames, 25.0).fits(&clip, &picture((50, 1))));
    let state = State::Held(held(frames, 25.0));
    assert!(state.for_picture(&clip, &picture((25, 1))).is_some());
    assert!(state.for_picture(&clip, &picture((30000, 1001))).is_none());
}

#[test]
fn a_file_being_written_has_a_name_of_its_own_each_time() {
    let out = Path::new("/v/mattes/a.mp4");
    let (one, two) = (part_name(out, "mp4"), part_name(out, "mp4"));
    assert_ne!(one, two);
    assert!(one.to_string_lossy().ends_with(".part.mp4") && one.parent() == out.parent());
}

#[test]
fn the_matte_of_a_still_is_kept_beside_it_under_the_same_name() {
    assert_eq!(
        still_file(Path::new("/v/studio-preview/one/frame-12500.jpg")),
        Path::new("/v/studio-preview/one/frame-12500.matte.png")
    );
}

#[cfg(target_os = "macos")]
#[test]
fn the_box_mean_makes_a_big_grey_picture_small() {
    let from = [0u8, 100, 200, 100, 0, 100, 200, 100];
    let mut out = [0u8; 2];
    vision::shrink(&from, (4, 2, 4), &mut out, (2, 1));
    assert_eq!(out, [50, 150]);
}

#[cfg(target_os = "macos")]
#[test]
fn vision_cuts_nobody_out_of_an_empty_picture_and_a_still_with_nobody_in_it_has_no_matte() {
    let segmenter = vision::Segmenter::new(320, 180).unwrap();
    let mut out = vec![9u8; 320 * 180];
    segmenter
        .matte(&vec![90u8; 320 * 180 * 4], &mut out)
        .unwrap();
    assert!(poor_frame(&out));
    // A grey picture file: no matte is written for it, a small file says so, and it is not asked again.
    let Ok(ffmpeg) = tool("ffmpeg") else { return };
    let folder = crate::process::scratch("matte-still");
    let frame = folder.join("frame-1000.jpg");
    let made = Command::new(ffmpeg)
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=gray:s=640x360",
            "-frames:v",
            "1",
        ])
        .arg(&frame)
        .status();
    if !made.is_ok_and(|status| status.success()) {
        return;
    }
    assert_eq!(still(&frame, (640, 360)).unwrap(), None);
    assert!(!still_file(&frame).exists() && still_file(&frame).with_extension("none").is_file());
    assert_eq!(still(&frame, (640, 360)).unwrap(), None);
}
