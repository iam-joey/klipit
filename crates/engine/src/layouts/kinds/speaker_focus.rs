//! Speaker focus: a close crop on whoever is talking, filling the frame's width and as much of its height as leaves a bottom strip of
//! empty canvas for the captions (captions are never over the picture). With captions over the picture (or none) it fills the whole frame. For the window
//! frames (`zones.window_height`) the same crop is shown in a window as wide as the frame in the middle of it, the headline above the window.

use std::collections::BTreeMap;

use super::super::settings::{self, Layouts};
use super::super::slot::{canvas_height, face_fits, not_too_big, not_too_small, Area, Fit, Layout, Reason, View, Zones, CANVAS_WIDTH};

pub struct SpeakerFocus;

/// How tall the face is in a window at least, as a share of the window's height (the reels' windows are close-ups).
const WINDOW_FACE_SHARE: f64 = 0.34;
/// The same in a wide window, where head and shoulders fill most of the height.
const WIDE_WINDOW_FACE_SHARE: f64 = 0.52;

/// Where the face sits in the crop, from the top: the eyes a little above the middle looks natural.
const FACE_HEIGHT_IN_CROP: f64 = 0.4;

impl Layout for SpeakerFocus {
    fn name(&self) -> &'static str {
        "speaker_focus"
    }

    fn follows_person(&self) -> bool {
        true
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        let rules = &view.settings.speaker_focus;
        let zones = &view.settings.zones;
        let most = rules.most_enlarged(zones);
        // The crop is as tall as the picture shown above the captions, and as wide as the frame: the tallest crop of that shape the
        // picture has, with an even width.
        let frame = picture_area(zones);
        let (frame_width, shown_height) = (frame.width, frame.height);
        let height = view
            .height
            .min(view.width * shown_height / frame_width)
            .floor();
        let mut width = ((height * frame_width / shown_height) / 2.0).floor() * 2.0;
        let mut height = height;
        if width < 2.0 {
            return Err(Reason::TooSmall);
        }
        // A video that has the frame's shape (a phone's) is shown whole when it fills the frame: nothing of it is cut away, whoever is in it.
        let uncut = |width: f64, height: f64| zones.whole_frame && width + 2.0 > view.width && height + 2.0 > view.height;
        // A window shows the middle of a picture with nobody in it (a slide, a cutaway), so that the window stays where it is through the clip.
        if view.focus.is_none() && !zones.windowed() && !uncut(width, height) {
            return Err(Reason::NoFace);
        }
        let Some(focus) = view.focus else {
            let enlargement = frame_width / width;
            not_too_big(most, enlargement)?;
            let crop = Area::new(((view.width - width) / 2.0).floor(), ((view.height - height) / 2.0).floor(), width, height);
            return Ok(Fit { crops: BTreeMap::from([("picture", crop)]), placement: BTreeMap::from([("picture", frame)]), enlargement, clear: Vec::new(), zoom: 1.0 });
        };
        // A small face (a wide shot of a group) is shown closer, or not close at all when even that leaves it tiny. A window is a close-up: its face is at least a
        // share of the window's height, as far as the picture can be enlarged for it.
        let share = if zones.wide_window() { WIDE_WINDOW_FACE_SHARE } else { WINDOW_FACE_SHARE };
        let min_face = if zones.windowed() { rules.min_face.max(share * shown_height) } else { rules.min_face };
        let landing = focus.height * frame_width / width;
        if landing < min_face {
            let closer = (frame_width / (min_face / focus.height).min(rules.max_close) / 2.0)
                .floor()
                * 2.0;
            if closer < width {
                width = closer;
                height = (width * shown_height / frame_width).floor();
            }
            not_too_small(rules, focus.height * frame_width / width)?;
        }
        let enlargement = frame_width / width;
        not_too_big(most, enlargement)?;
        let (cx, cy) = focus.centre();
        let crop = Area::new(
            (cx - width / 2.0).clamp(0.0, view.width - width).floor(),
            (cy - FACE_HEIGHT_IN_CROP * height)
                .clamp(0.0, view.height - height)
                .floor(),
            width,
            height,
        );
        // (A face found partly outside the picture is no more cut there than in the video itself.)
        if !uncut(crop.width, crop.height) {
            face_fits(rules, &crop, &focus)?;
        }
        let mut clear = vec![focus.mapped(&crop, &frame)];
        // With room to zoom, the face is also shown larger, still where it was in the crop.
        let mut zoom = 1.0;
        if view.allow_zoom {
            zoom = largest_zoom(
                &crop,
                &focus,
                rules.jump_zoom.min(most / enlargement),
                // A picture that fills the frame, or a window, shows the whole face when it is closer too.
                if zones.holds_whole_face() { 1.0 } else { rules.face_fit },
                (view.width, view.height),
            );
            if zoom > 1.0 {
                let closer = zoomed(&crop, &focus, zoom, (view.width, view.height));
                clear.push(focus.mapped(&closer, &frame));
            }
        }
        Ok(Fit {
            crops: BTreeMap::from([("picture", crop), ("focus", focus)]),
            placement: BTreeMap::from([("picture", frame)]),
            enlargement,
            clear,
            zoom,
        })
    }

    /// The captions go on the empty canvas under the picture. The title sits just above the picture's bottom edge, and below the lowest
    /// face when there is room; when there is none, over the lower face, which only a face reaching the bottom edge itself makes touch.
    fn zones(&self, fits: &[&Fit], settings: &Layouts) -> Option<Zones> {
        let zones = &settings.zones;
        let (side, wide, gap) = (
            f64::from(zones.side),
            CANVAS_WIDTH - 2.0 * f64::from(zones.side),
            f64::from(zones.gap),
        );
        if zones.windowed() {
            return Some(window_zones(zones, side, wide, gap));
        }
        let (title_height, shown_height) = (f64::from(zones.title_height), picture_height(zones));
        // The captions' strip is under the picture; over a picture that fills the frame there is none, and it is the lowest part of the picture.
        let captions_y = if zones.whole_frame { shown_height - f64::from(zones.bottom) - f64::from(zones.captions_height) } else { shown_height + gap };
        // Under the face, and on a picture that fills the frame never down in the captions' room.
        let lowest_title = if zones.whole_frame { captions_y - gap - title_height } else { shown_height - title_height };
        let below = (lowest_face(fits) + gap).min(lowest_title);
        let title_y = title_above(fits, zones).unwrap_or(below);
        Some(Zones {
            title: Area::new(side, title_y, wide, title_height),
            captions: Area::new(side, captions_y, wide, f64::from(zones.captions_height)),
        })
    }

    fn title_clear(&self, fit: &Fit, settings: &Layouts) -> bool {
        // The headline of a window is above the window, on the frame's own background.
        if settings.zones.windowed() {
            return true;
        }
        let gap = f64::from(settings.zones.gap);
        self.zones(&[fit], settings).is_some_and(|zones| {
            zones.title.y >= lowest_face(&[fit]) + gap - 1e-9 || highest_face(&[fit]).is_some_and(|highest| zones.title.bottom() + gap <= highest + 1e-9)
        })
    }
}

/// How tall the picture is on the frame: all of it above the strip kept for the captions and the bottom margin (all of the frame when there is no such strip).
fn picture_height(zones: &settings::Zones) -> f64 {
    canvas_height(zones) - if zones.whole_frame { 0.0 } else { f64::from(zones.bottom) + f64::from(zones.captions_height) + f64::from(zones.gap) }
}

/// Where the headline goes on a picture that fills the frame: above the head when there is room (it is then not over the chest, where the captions' light and the
/// picture's bright shirt make it hard to read). `None` for the usual picture, or when there is no room above the head or no face: the headline goes below it then.
fn title_above(fits: &[&Fit], zones: &settings::Zones) -> Option<f64> {
    // The hair is above the face's box: the headline stays off it too.
    let highest = fits.iter().flat_map(|fit| fit.clear.iter()).map(|face| face.y - HAIR * face.height).min_by(f64::total_cmp).filter(|_| zones.whole_frame)?;
    let (title_height, gap) = (f64::from(zones.title_height), f64::from(zones.gap));
    let y = (highest - gap - title_height).max(f64::from(zones.top));
    (y + title_height + gap <= highest).then_some(y)
}

/// How far hair reaches over a face's box, as a share of its height.
const HAIR: f64 = 0.2;

/// How far the captions of a window stay from its bottom edge when they are over it, and the least room worth having for a headline above a window or captions under it.
const WINDOW_EDGE: f64 = 24.0;
const WINDOW_LEAST_ROOM: f64 = 80.0;

/// The room for the headline and the captions of a window: the headline above it and the captions under it, on the frame's own background; with the captions over
/// the picture (`whole_frame`), their room is the low part of the window. A window that leaves no room above or under it (it is the whole frame) has them over itself.
fn window_zones(zones: &settings::Zones, side: f64, wide: f64, gap: f64) -> Zones {
    let area = picture_area(zones);
    let (title_height, captions_height) = (f64::from(zones.title_height), f64::from(zones.captions_height));
    let title_y = (area.y - gap - title_height).max(f64::from(zones.top));
    let title = if area.y - gap - title_y >= WINDOW_LEAST_ROOM {
        Area::new(side, title_y, wide, area.y - gap - title_y)
    } else {
        Area::new(side, area.y + f64::from(zones.top), wide, title_height)
    };
    let under = canvas_height(zones) - WINDOW_EDGE - (area.bottom() + gap);
    let captions = if zones.whole_frame || under < WINDOW_LEAST_ROOM {
        let height = captions_height.min(area.height / 2.0);
        Area::new(side, area.bottom() - WINDOW_EDGE - height, wide, height)
    } else {
        Area::new(side, area.bottom() + gap, wide, under.min(captions_height))
    };
    Zones { title, captions }
}

/// Where the picture is on the frame: the whole width and the height above the captions, or, with a card's padding, that much less on the
/// sides and at the top. A window is as wide as the frame (less a card's padding) and in the middle of its height.
pub fn picture_area(zones: &settings::Zones) -> Area {
    let inset = f64::from(zones.inset);
    if zones.windowed() {
        let width = CANVAS_WIDTH - 2.0 * inset;
        let height = (f64::from(zones.window_height) * width / CANVAS_WIDTH).round();
        return Area::new(inset, ((canvas_height(zones) - height) / 2.0).round(), width, height);
    }
    Area::new(inset, inset, CANVAS_WIDTH - 2.0 * inset, picture_height(zones) - inset)
}

/// The highest edge of any face the fits show, on the frame; `None` when they show none.
fn highest_face(fits: &[&Fit]) -> Option<f64> {
    fits.iter().flat_map(|fit| fit.clear.iter()).map(|area| area.y).min_by(f64::total_cmp)
}

/// The lowest edge of any face the fits show, on the frame.
fn lowest_face(fits: &[&Fit]) -> f64 {
    fits.iter()
        .flat_map(|fit| fit.clear.iter())
        .map(Area::bottom)
        .fold(0.0, f64::max)
}

/// `crop` zoomed in by `zoom`: smaller by that much, with `focus` (a face) keeping its place inside it. The top of the head is not pushed out of
/// the picture where the crop showed it (or as much of it as the crop showed), as long as the chin stays in.
pub fn zoomed(crop: &Area, focus: &Area, zoom: f64, (width, height): (f64, f64)) -> Area {
    let (cx, cy) = focus.centre();
    let (inside_x, inside_y) = ((cx - crop.x) / crop.width, (cy - crop.y) / crop.height);
    let (w, h) = (crop.width / zoom, crop.height / zoom);
    let hair = (focus.y - HAIR * focus.height).max(crop.y);
    let y = (cy - inside_y * h).min(hair.max(focus.bottom() - h));
    Area::new(
        (cx - inside_x * w).clamp(0.0, width - w),
        y.clamp(0.0, height - h),
        w,
        h,
    )
}

/// The most the crop may be zoomed, up to `want`, with at least `fit` of the face still inside it.
fn largest_zoom(crop: &Area, focus: &Area, want: f64, fit: f64, size: (f64, f64)) -> f64 {
    let mut zoom = want;
    while zoom > 1.0 {
        if zoomed(crop, focus, zoom, size).holds(focus) >= fit {
            return zoom;
        }
        zoom -= 0.01;
    }
    1.0
}

#[cfg(test)]
mod tests {
    use super::super::super::settings::Settings;
    use super::*;

    fn settings() -> Layouts {
        Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here"))
            .unwrap()
            .layouts
    }

    fn view<'a>(settings: &'a Layouts, width: f64, height: f64, focus: Option<Area>) -> View<'a> {
        View {
            width,
            height,
            focus,
            partner: None,
            third: None,
            fourth: None,
            camera: None,
            allow_zoom: true,
            settings,
        }
    }

    #[test]
    fn a_zoom_does_not_cut_off_the_top_of_a_head_that_is_near_the_top_of_the_picture() {
        let (size, crop) = ((1280.0, 720.0), Area::new(438.0, 0.0, 404.0, 720.0));
        // A close-up: the hair is at the very top. The closer picture starts where the wider one did.
        let close = Area::new(500.0, 65.0, 282.0, 368.0);
        let zoom = zoomed(&crop, &close, 1.15, size);
        assert_eq!(zoom.y, 0.0);
        assert!((zoom.height - 720.0 / 1.15).abs() < 1e-9 && zoom.bottom() >= close.bottom());
        // With room over the head the face keeps its place, as before.
        let lower = Area::new(560.0, 260.0, 130.0, 170.0);
        let zoom = zoomed(&crop, &lower, 1.15, size);
        let place = |crop: &Area| (lower.centre().1 - crop.y) / crop.height;
        assert!((place(&zoom) - place(&crop)).abs() < 1e-9 && zoom.y > 0.0);
        // A face so big that keeping the hair would cut the chin keeps its place too.
        let huge = Area::new(440.0, 100.0, 400.0, 610.0);
        assert!(zoomed(&crop, &huge, 1.15, size).y > 0.0);
    }

    #[test]
    fn a_full_height_crop_is_centred_on_the_face_and_zooms_a_little_for_jump_cuts() {
        let settings = settings();
        let face = Area::new(1200.0, 200.0, 250.0, 330.0);
        let fit = SpeakerFocus
            .fit(&view(&settings, 1920.0, 1080.0, Some(face)))
            .unwrap();
        let crop = fit.crops["picture"];
        assert_eq!((crop.width, crop.height, crop.y), (800.0, 1080.0, 0.0));
        assert!((crop.centre().0 - face.centre().0).abs() <= 1.0);
        assert!((fit.enlargement - 1080.0 / 800.0).abs() < 1e-9);
        // The picture stops above the strip kept for the captions.
        assert_eq!(fit.placement["picture"], Area::new(0.0, 0.0, 1080.0, 1456.0));
        assert!((fit.zoom - 1.12).abs() < 1e-9);
        assert_eq!(
            fit.clear.len(),
            2,
            "the face as it is and as it is when zoomed"
        );
        let none = SpeakerFocus
            .fit(&View {
                allow_zoom: false,
                ..view(&settings, 1920.0, 1080.0, Some(face))
            })
            .unwrap();
        assert_eq!((none.zoom, none.clear.len()), (1.0, 1));
    }

    #[test]
    fn a_crop_stays_inside_the_picture_and_a_face_it_cuts_is_refused() {
        let settings = settings();
        let near_edge = SpeakerFocus
            .fit(&view(
                &settings,
                1920.0,
                1080.0,
                Some(Area::new(1750.0, 200.0, 150.0, 200.0)),
            ))
            .unwrap();
        assert_eq!(near_edge.crops["picture"].right(), 1920.0);
        // A face as wide as the whole crop cannot fit in it.
        let huge = view(
            &settings,
            1920.0,
            1080.0,
            Some(Area::new(700.0, 100.0, 900.0, 700.0)),
        );
        assert_eq!(SpeakerFocus.fit(&huge).unwrap_err(), Reason::FaceCut);
        assert_eq!(
            SpeakerFocus
                .fit(&view(&settings, 1920.0, 1080.0, None))
                .unwrap_err(),
            Reason::NoFace
        );
    }

    #[test]
    fn a_phone_video_that_fills_the_frame_is_shown_whole_wherever_the_face_is() {
        let mut settings = settings();
        settings.zones.whole_frame = true;
        // A face found partly off the picture, and no face at all.
        for face in [Some(Area::new(-64.0, 200.0, 470.0, 620.0)), None] {
            let fit = SpeakerFocus.fit(&view(&settings, 720.0, 1280.0, face)).unwrap();
            assert_eq!(fit.crops["picture"], Area::new(0.0, 0.0, 720.0, 1280.0), "{face:?}");
            assert_eq!(fit.placement["picture"], Area::new(0.0, 0.0, 1080.0, 1920.0));
            SpeakerFocus.zones(&[&fit], &settings).unwrap();
        }
        // With captions under the picture it is cut, and the face has to be in what is left.
        settings.zones.whole_frame = false;
        let off = Some(Area::new(-64.0, 200.0, 470.0, 620.0));
        assert_eq!(SpeakerFocus.fit(&view(&settings, 720.0, 1280.0, off)).unwrap_err(), Reason::FaceCut);
    }

    #[test]
    fn with_no_captions_under_it_the_picture_fills_the_whole_frame_and_the_title_goes_above_the_head() {
        let mut settings = settings();
        settings.zones.whole_frame = true;
        let face = Area::new(1200.0, 300.0, 250.0, 330.0);
        let fit = SpeakerFocus.fit(&view(&settings, 1920.0, 1080.0, Some(face))).unwrap();
        // The tallest crop of the picture in the shape of the frame, shown over all of it; the face is whole inside it.
        assert_eq!(fit.placement["picture"], Area::new(0.0, 0.0, 1080.0, 1920.0));
        let crop = fit.crops["picture"];
        assert_eq!((crop.height, crop.width), (1080.0, 606.0));
        assert!(crop.x <= face.x && face.right() <= crop.right() && crop.y <= face.y && face.bottom() <= crop.bottom());
        let zones = SpeakerFocus.zones(&[&fit], &settings).unwrap();
        let highest = fit.clear.iter().map(|area| area.y).fold(f64::MAX, f64::min);
        assert!(zones.title.bottom() + 24.0 <= highest + 1e-9 && zones.title.y >= 60.0, "{:?} over a head at {highest}", zones.title);
        assert!(SpeakerFocus.title_clear(&fit, &settings));
        // The captions' room is the bottom of the picture, inside the frame.
        assert!(zones.captions.bottom() <= 1920.0 - 140.0);
        // With no room above the head, the title is under the face as it always was.
        let high = SpeakerFocus.fit(&view(&settings, 1920.0, 1080.0, Some(Area::new(1200.0, 20.0, 250.0, 330.0)))).unwrap();
        let low_zones = SpeakerFocus.zones(&[&high], &settings).unwrap();
        assert!(low_zones.title.y >= high.clear.iter().map(Area::bottom).fold(0.0, f64::max));
    }

    #[test]
    fn a_crop_is_never_blown_up_past_the_limit() {
        let settings = settings();
        // 540 p: the crop is 400 wide and would be shown at 2.7 times, over the 2.5 allowed.
        let small = view(
            &settings,
            960.0,
            540.0,
            Some(Area::new(600.0, 50.0, 110.0, 150.0)),
        );
        match SpeakerFocus.fit(&small).unwrap_err() {
            Reason::TooBig { needed, most } => assert!(needed > most && most == 2.5),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_zoom_never_goes_past_the_limit_and_leaves_the_face_in_the_crop() {
        let settings = settings();
        // 1.35 times, zoomed 1.12 times, is 1.51. With only 1.45 allowed there is room for 1.074.
        let mut tight = settings.clone();
        tight.speaker_focus.max_enlargement = 1.45;
        let fit = SpeakerFocus
            .fit(&view(
                &tight,
                1920.0,
                1080.0,
                Some(Area::new(1200.0, 200.0, 250.0, 330.0)),
            ))
            .unwrap();
        assert!(
            fit.enlargement * fit.zoom <= 1.45 + 1e-9 && fit.zoom > 1.0 && fit.zoom < 1.12,
            "{}",
            fit.zoom
        );
    }

    #[test]
    fn the_title_sits_below_the_lowest_face_and_the_captions_on_the_empty_canvas_under_the_picture() {
        let settings = settings();
        let fit = SpeakerFocus
            .fit(&view(
                &settings,
                1920.0,
                1080.0,
                Some(Area::new(1200.0, 200.0, 250.0, 330.0)),
            ))
            .unwrap();
        let zones = SpeakerFocus.zones(&[&fit], &settings).unwrap();
        let lowest = fit.clear.iter().map(Area::bottom).fold(0.0, f64::max);
        let picture = fit.placement["picture"];
        assert!(zones.title.y > lowest && zones.title.bottom() <= picture.bottom());
        assert!(zones.captions.y > picture.bottom() && zones.captions.bottom() <= 1920.0 - 140.0);
        assert!(SpeakerFocus.title_clear(&fit, &settings));
    }

    #[test]
    fn a_close_up_with_a_low_face_keeps_the_captions_off_the_picture_and_lets_the_title_sit_over_the_chin()
    {
        let settings = settings();
        // A face low in the picture: the title does not fit under it, but the captions are under the picture all the same.
        let low = SpeakerFocus
            .fit(&view(
                &settings,
                1920.0,
                1080.0,
                Some(Area::new(1200.0, 650.0, 250.0, 330.0)),
            ))
            .unwrap();
        assert!(!SpeakerFocus.title_clear(&low, &settings));
        let zones = SpeakerFocus.zones(&[&low], &settings).unwrap();
        let lowest = low.clear.iter().map(Area::bottom).fold(0.0, f64::max);
        assert!(zones.title.y < lowest, "the title is over the face");
        assert!(
            zones.captions.y > low.placement["picture"].bottom() && zones.captions.bottom() <= 1920.0 - 140.0,
            "the captions are not"
        );
        assert_eq!(zones.title.bottom() + 24.0, zones.captions.y);
    }

    #[test]
    fn a_face_that_reaches_the_bottom_margin_still_gets_zones_with_the_captions_as_low_as_they_go()
    {
        let settings = settings();
        let fit = Fit {
            crops: BTreeMap::new(),
            placement: BTreeMap::new(),
            enlargement: 1.0,
            clear: vec![Area::new(100.0, 1000.0, 400.0, 600.0)],
            zoom: 1.0,
        };
        let zones = SpeakerFocus.zones(&[&fit], &settings).unwrap();
        assert_eq!(zones.captions.bottom(), 1920.0 - 140.0);
        assert!(!SpeakerFocus.title_clear(&fit, &settings));
    }
}
