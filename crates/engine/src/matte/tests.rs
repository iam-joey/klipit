use super::*;

#[test]
fn short_poor_stretches_are_let_be_and_short_good_ones_between_poor_ones_are_poor_too() {
    let fps = 25.0;
    let mut poor = vec![false; 250];
    // Three poor frames (a blink): not a stretch.
    poor[10..13].fill(true);
    // A second of poor frames, five good ones, and another second: one stretch.
    poor[100..125].fill(true);
    poor[130..155].fill(true);
    assert_eq!(poor_stretches(&poor, fps), [(4.0, 6.2)]);
    assert!(poor_stretches(&[false; 100], fps).is_empty());
    assert_eq!(poor_stretches(&[true; 50], fps), [(0.0, 2.0)]);
}

#[test]
fn a_frame_is_judged_by_how_much_of_it_is_a_person_and_how_sure_that_is() {
    let mut matte = vec![0u8; 1000];
    assert_eq!(judge(&matte), (0.0, 0.0));
    matte[..300].fill(255);
    let (share, unsure) = judge(&matte);
    assert!((share - 0.3).abs() < 1e-9 && unsure == 0.0);
    matte[300..600].fill(120);
    assert!(judge(&matte).1 > UNSURE);
}

#[test]
fn a_matte_is_no_wider_than_it_needs_to_be_and_keeps_the_shape_of_the_picture() {
    assert_eq!(size_for(1920, 1080), (960, 540));
    assert_eq!(size_for(1280, 720), (960, 540));
    assert_eq!(size_for(640, 360), (640, 360));
}

#[test]
fn the_frames_of_the_kept_parts_are_read_one_after_the_other_as_the_export_cuts_them() {
    let picture = Picture { file: "x.mp4".into(), source_start: 0.0, width: 1920, height: 1080, fps: (25, 1), first_frame_at: 0.0, colour: crate::export::source::Colour::standard() };
    let spans = [FrameSpan { first: 50, count: 25, from: 2.0 }, FrameSpan { first: 100, count: 10, from: 4.0 }];
    let filter = frames_filter(&spans, 50, true, &picture, (960, 540), "bgra");
    assert!(filter.contains("[v0]trim=start=0.000000:end=1.000000") && filter.contains("[v1]trim=start=2.000000:end=2.400000"), "{filter}");
    assert!(filter.ends_with("[t0][t1]concat=n=2:v=1:a=0,fps=25/1,scale=960:540:flags=bicubic,format=bgra[out]"), "{filter}");
}

#[test]
fn a_clip_draws_with_a_matte_only_when_its_style_says_so_and_one_that_has_none_is_poor_all_through() {
    let mut clip = crate::clips::tests::made();
    assert!(!needed(&clip));
    let folder = crate::process::scratch("matte-told");
    assert_eq!(told(&folder, &clip), None);
    assert_eq!(stamp(&folder, &clip), None);
    clip.recipe = Some(serde_json::from_value(json!({"name": "x", "captions": {"place": "behind"}})).unwrap());
    assert!(needed(&clip));
    let facts = told(&folder, &clip).unwrap();
    assert!(facts.poor_share() >= 1.0 && facts.poor[0].1 > clip.seconds());
    assert!(held(&folder, &clip).is_none());
    clip.recipe = Some(serde_json::from_value(json!({"name": "x", "cutout": {"outline": "#ffffff"}})).unwrap());
    assert!(needed(&clip));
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
fn vision_cuts_nobody_out_of_an_empty_picture() {
    let segmenter = vision::Segmenter::new(320, 180).unwrap();
    let mut out = vec![9u8; 320 * 180];
    segmenter.matte(&vec![90u8; 320 * 180 * 4], &mut out).unwrap();
    assert!(judge(&out).0 < NOBODY);
}

#[test]
fn the_matte_of_a_still_is_kept_beside_it_under_the_same_name() {
    assert_eq!(still_file(Path::new("/v/studio-preview/one/frame-12500.jpg")), Path::new("/v/studio-preview/one/frame-12500.matte.png"));
}

#[test]
fn a_matte_is_the_same_for_every_look_of_a_clip_and_another_when_what_is_kept_changes() {
    let mut clip = crate::clips::tests::made();
    let before = made_from(&clip);
    clip.recipe = Some(serde_json::from_value(json!({"name": "x", "captions": {"place": "behind"}, "frame": "close"})).unwrap());
    assert_eq!(made_from(&clip), before, "a new look reuses the matte");
    clip.kept[0].end += 0.2;
    assert_ne!(made_from(&clip), before);
}
