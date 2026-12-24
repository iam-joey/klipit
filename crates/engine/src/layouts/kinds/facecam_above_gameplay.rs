//! Facecam above gameplay: the streamer on top, the game below.
//!
//! The camera is shown at the frame's width, as tall as it naturally is up to a
//! limit (37% of the frame's height, which is what the winning reels have), and trimmed to that
//! height when taller, keeping the face in. The game gets the rest down to where the app's own
//! buttons begin, taken from a part of the picture that leaves the camera out, so that the
//! streamer is never shown twice. The title is a white box on the seam between the two, for the
//! whole clip; the captions (off for gaming unless asked for) go on the empty canvas below the game.

use std::collections::BTreeMap;

use super::super::settings::Layouts;
use super::super::slot::{
    made_for, picture_width, Area, Camera, Fit, Layout, Reason, View, Zones, CANVAS_WIDTH,
};
use crate::clips::Shape;

pub struct FacecamAboveGameplay;

/// The game is given at least this much of the frame's height.
const LEAST_GAME_HEIGHT: f64 = 400.0;

impl Layout for FacecamAboveGameplay {
    fn name(&self) -> &'static str {
        "facecam_above_gameplay"
    }

    /// Its places are numbers on the 1080 x 1920 frame.
    fn shapes(&self) -> &'static [Shape] {
        &[Shape::Tall]
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        let rules = &view.settings.facecam_above_gameplay;
        made_for(self, &view.settings.zones)?;
        let camera = view.camera.ok_or(Reason::NoCamera)?;
        let border = camera.border;
        if border.width < 2.0 || border.height < 2.0 {
            return Err(Reason::TooSmall);
        }
        // With the padding of a card the pictures are as much narrower, and start that far down.
        let (left, wide) = (
            f64::from(view.settings.zones.inset),
            picture_width(&view.settings.zones),
        );
        let panel_height = (wide * border.height / border.width)
            .min(f64::from(rules.face_tallest))
            .round();
        let face_crop = trimmed(&camera, panel_height * border.width / wide);
        let face_panel = Area::new(
            left,
            f64::from(rules.face_top).max(left),
            wide,
            panel_height,
        );
        let game_panel = Area::new(
            left,
            face_panel.bottom(),
            wide,
            f64::from(rules.game_bottom) - face_panel.bottom(),
        );
        if game_panel.height < LEAST_GAME_HEIGHT {
            return Err(Reason::NoRoom);
        }
        // A streamer who is cut out over the game has no camera box to keep out of the game's crop: the game is shown from where its action is
        // (the middle of the picture), with a little of the cut-out in it when that must be, not from beside the cut-out, which cuts the game's
        // character out of the panel.
        let (game_crop, game_panel) = game_crop_and_panel(&camera, view, game_panel);
        let enlargement = (wide / face_crop.width).max(wide / game_crop.width);
        if enlargement > rules.max_enlargement {
            return Err(Reason::TooBig {
                needed: enlargement,
                most: rules.max_enlargement,
            });
        }
        let clear = camera
            .face
            .map(|face| face.mapped(&face_crop, &face_panel))
            .into_iter()
            .collect();
        Ok(Fit {
            crops: BTreeMap::from([("face", face_crop), ("game", game_crop)]),
            placement: BTreeMap::from([("face", face_panel), ("game", game_panel)]),
            enlargement,
            clear,
            zoom: 1.0,
        })
    }

    fn zones(&self, fits: &[&Fit], settings: &Layouts) -> Option<Zones> {
        let (rules, zones) = (&settings.facecam_above_gameplay, &settings.zones);
        let fit = fits.first()?;
        let game = fit.placement["game"];
        let (side, wide, gap) = (
            f64::from(zones.side),
            CANVAS_WIDTH - 2.0 * f64::from(zones.side),
            f64::from(zones.gap),
        );
        Some(Zones {
            title: seam_title(&fit.placement["face"], zones, &fit.clear),
            // On the empty canvas under the game, so the game's own subtitles are never covered.
            captions: Area::new(
                side,
                game.bottom() + gap,
                wide,
                f64::from(rules.captions_height),
            ),
        })
    }
}

/// Where the title sits: centred on the seam between the camera above it and the picture below, as wide as the frame allows. A face that comes down into
/// the box (`faces`, as they land on the frame) is cleared: the box goes down over the picture below, no further than its top edge reaches the seam.
pub fn seam_title(above: &Area, zones: &super::super::settings::Zones, faces: &[Area]) -> Area {
    let height = f64::from(zones.title_height) + 40.0;
    let centred = (above.bottom() - height / 2.0).max(0.0);
    let clear_of_faces = faces
        .iter()
        .map(|face| face.bottom() + FACE_GAP)
        .fold(centred, f64::max);
    Area::new(
        f64::from(zones.side),
        clear_of_faces.min(above.bottom()),
        CANVAS_WIDTH - 2.0 * f64::from(zones.side),
        height,
    )
}

/// The title keeps this far under a face.
const FACE_GAP: f64 = 8.0;

/// The game's crop for a panel of `shape` (width over height): from where the game's action is for a streamer who is cut out over it, else the
/// largest piece of the picture that leaves the camera out.
pub(super) fn game_crop_for(camera: &Camera, view: &View, shape: f64) -> Area {
    if camera.cutout {
        game_centred(&camera.border, view.width, view.height, shape)
    } else {
        game_outside(&camera.border, view.width, view.height, shape)
    }
}

/// The game's crop for `panel`, and the panel itself: the game's own subtitles stay whole, so the crop is moved to hold the line, or widened (and the panel
/// made shorter, from its bottom edge up) when the line is wider than the crop is. With a cut-out the crop may take in the cut-out, so it has no side to keep to.
pub(super) fn game_crop_and_panel(camera: &Camera, view: &View, panel: Area) -> (Area, Area) {
    let crop = game_crop_for(camera, view, panel.width / panel.height);
    let limit = if camera.cutout {
        Area::new(0.0, 0.0, 0.0, 0.0)
    } else {
        camera.border
    };
    match camera.subtitles {
        Some(span) => with_subtitles(crop, panel, &limit, span, view.width),
        None => (crop, panel),
    }
}

/// The camera cut to `height` pixels tall, in the source: the whole border when it is not taller than that,
/// otherwise a band across it, as near the middle as it can be with the face still in.
pub(super) fn trimmed(camera: &Camera, height: f64) -> Area {
    let border = camera.border;
    if height >= border.height - 0.5 {
        return border;
    }
    let middle = border.y + (border.height - height) / 2.0;
    let (mut low, mut high) = (border.y, border.bottom() - height);
    if let Some(face) = camera.face {
        let (needs_low, needs_high) = (
            (face.bottom() - height).max(border.y),
            face.y.min(border.bottom() - height),
        );
        if needs_low <= needs_high {
            (low, high) = (needs_low, needs_high);
        }
    }
    Area::new(
        border.x,
        middle.clamp(low, high).round(),
        border.width,
        height.round(),
    )
}

/// The largest piece of the picture, with the game panel's shape, that has none of the camera in it:
/// beside the camera or above or below it. It sits as near the middle of the picture as it can.
pub(super) fn game_outside(camera: &Area, width: f64, height: f64, shape: f64) -> Area {
    let regions = [
        Area::new(camera.right(), 0.0, width - camera.right(), height),
        Area::new(0.0, 0.0, camera.x, height),
        Area::new(0.0, 0.0, width, camera.y),
        Area::new(0.0, camera.bottom(), width, height - camera.bottom()),
    ];
    let mut best: Option<(Area, Area)> = None;
    for region in regions
        .into_iter()
        .filter(|region| region.width > 1.0 && region.height > 1.0)
    {
        let (w, h) = if region.width / region.height > shape {
            (region.height * shape, region.height)
        } else {
            (region.width, region.width / shape)
        };
        let (w, h) = ((w / 2.0).floor() * 2.0, (h / 2.0).floor() * 2.0);
        if best.map_or(true, |(_, found)| w * h > found.width * found.height) {
            best = Some((region, Area::new(0.0, 0.0, w, h)));
        }
    }
    // With no room beside the camera at all, the whole picture is the best there is.
    let Some((region, size)) = best else {
        return Area::new(0.0, 0.0, width, height);
    };
    Area::new(
        (width / 2.0 - size.width / 2.0)
            .clamp(region.x, region.right() - size.width)
            .round(),
        (height / 2.0 - size.height / 2.0)
            .clamp(region.y, region.bottom() - size.height)
            .round(),
        size.width,
        size.height,
    )
}

/// How much of the cut-out's width the game's crop may take in, and how far in from the crop's edge the middle of the picture stays.
const CUTOUT_IN_CROP: f64 = 0.25;
const MIDDLE_IN: f64 = 0.22;

/// The game's crop for a stream whose streamer is cut out over it: as tall as the picture, as wide as the panel's shape makes it, centred on
/// the middle of the picture (where a third-person game keeps its character) and moved away from the cut-out as far as that allows, so that
/// at most a quarter of the cut-out's width is in it and the middle of the picture is still [`MIDDLE_IN`] of the crop's width from the edge.
pub(super) fn game_centred(cutout: &Area, width: f64, height: f64, shape: f64) -> Area {
    let crop_width = ((height * shape).min(width) / 2.0).floor() * 2.0;
    let (crop_height, middle) = (
        if crop_width >= width {
            (width / shape / 2.0).floor() * 2.0
        } else {
            height
        },
        width / 2.0,
    );
    let centred = middle - crop_width / 2.0;
    let left = if cutout.x + cutout.width / 2.0 <= middle {
        // The cut-out is at the left: the crop starts to its right, but never so far that the middle is nearer than MIDDLE_IN to the edge.
        let wanted = cutout.right() - CUTOUT_IN_CROP * cutout.width;
        centred.max(wanted.min(middle - MIDDLE_IN * crop_width))
    } else {
        let wanted = cutout.x + CUTOUT_IN_CROP * cutout.width - crop_width;
        centred.min(wanted.max(middle - (1.0 - MIDDLE_IN) * crop_width))
    };
    Area::new(
        left.clamp(0.0, width - crop_width).round(),
        ((height - crop_height) / 2.0).round(),
        crop_width,
        crop_height,
    )
}

/// The margin kept either side of a subtitle line, as a share of the picture's width.
const SUBTITLE_MARGIN: f64 = 0.02;

/// The game's crop and panel changed so that the subtitle line `span` (left, right, in pixels of the picture) is whole in the panel.
///
/// The crop may not take in the camera (the streamer is never shown twice), so the line is held between the camera's edge and the
/// picture's: a crop that is beside the camera has the camera's side as its limit. Within the limits the crop is moved to hold the line
/// when it is narrow enough for it; a line that is wider than the crop widens it, so that the crop is wider than the panel is, and the
/// panel is made as much shorter (it stays under the seam, and its sides do not move). Nothing is drawn over the line and nothing is blurred.
/// A line that runs behind the camera (a cut-out streamer stands in front of it) is held as far as the limits allow.
pub(super) fn with_subtitles(
    crop: Area,
    panel: Area,
    camera: &Area,
    span: (f64, f64),
    width: f64,
) -> (Area, Area) {
    let margin = SUBTITLE_MARGIN * width;
    // How far left and right the crop may go: not into the camera where the crop and the camera share rows.
    let shares_rows = crop.y < camera.bottom() && crop.bottom() > camera.y;
    let (lowest, highest) = if !shares_rows {
        (0.0, width)
    } else if crop.x >= camera.right() - 1.0 {
        (camera.right(), width)
    } else if crop.right() <= camera.x + 1.0 {
        (0.0, camera.x)
    } else {
        (0.0, width)
    };
    let (want_left, want_right) = (
        (span.0 - margin).max(lowest),
        (span.1 + margin).min(highest),
    );
    if want_right - want_left <= 1.0 {
        return (crop, panel);
    }
    // Already whole: nothing to do.
    if crop.x <= want_left + 0.5 && crop.right() >= want_right - 0.5 {
        return (crop, panel);
    }
    let needed = want_right - want_left;
    let (x, crop_width) = if needed <= crop.width {
        // Moved: as little as holds the line.
        (
            (crop.x)
                .clamp(want_right - crop.width, want_left)
                .clamp(lowest, highest - crop.width),
            crop.width,
        )
    } else {
        (want_left, needed.min(highest - lowest))
    };
    let widened = Area::new(
        x.round(),
        crop.y,
        (crop_width / 2.0).floor() * 2.0,
        crop.height,
    );
    // The panel has the crop's shape: as wide as it was, as tall as the crop's shape makes it, under the seam.
    let height = (panel.width * widened.height / widened.width)
        .min(panel.height)
        .round();
    (widened, Area::new(panel.x, panel.y, panel.width, height))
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

    fn view(settings: &Layouts, camera: Option<Camera>) -> View<'_> {
        View {
            width: 1920.0,
            height: 1080.0,
            focus: None,
            partner: None,
            third: None,
            fourth: None,
            camera,
            allow_zoom: false,
            settings,
        }
    }

    fn camera(border: Area) -> Camera {
        Camera {
            border,
            face: Some(Area::new(
                border.x + border.width * 0.35,
                border.y + border.height * 0.15,
                border.width * 0.3,
                border.height * 0.45,
            )),
            subtitles: None,
            cutout: false,
        }
    }

    #[test]
    fn a_cutout_streamer_leaves_the_games_middle_in_the_panel_with_a_quarter_of_the_cutout_at_most()
    {
        let settings = settings();
        // Carry: the cut-out is at the lower left, 17% to 44% across; the game's character stands in the middle of the picture.
        let mut cam = camera(Area::new(318.0, 740.0, 516.0, 340.0));
        cam.cutout = true;
        let fit = FacecamAboveGameplay
            .fit(&view(&settings, Some(cam)))
            .unwrap();
        let game = fit.crops["game"];
        let cutout_right = 834.0;
        // The middle of the picture, and a character's width either side of it, are in the crop: not cut off at its edge.
        assert!(
            game.x < 960.0 - 200.0 && game.right() > 960.0 + 200.0,
            "{game:?}"
        );
        // No more than a quarter of the cut-out's width (129 px) is in the crop.
        assert!(cutout_right - game.x <= 0.25 * 516.0 + 2.0, "{game:?}");
        assert_eq!((game.y, game.height), (0.0, 1080.0));
        // The same camera not cut out: the game is taken from beside it, as before, and starts at its edge.
        let mut beside = camera(Area::new(318.0, 740.0, 516.0, 340.0));
        beside.cutout = false;
        let old = FacecamAboveGameplay
            .fit(&view(&settings, Some(beside)))
            .unwrap()
            .crops["game"];
        assert!(old.x >= 834.0 - 1.0, "{old:?}");
        // A cut-out at the right goes the other way.
        let mut right = camera(Area::new(1086.0, 740.0, 516.0, 340.0));
        right.cutout = true;
        let mirrored = FacecamAboveGameplay
            .fit(&view(&settings, Some(right)))
            .unwrap()
            .crops["game"];
        assert!(
            mirrored.x < 960.0 - 200.0
                && mirrored.right() > 960.0 + 200.0
                && mirrored.right() - 1086.0 <= 129.0 + 2.0,
            "{mirrored:?}"
        );
    }

    #[test]
    fn its_places_are_for_the_9_16_frame_only_so_a_square_or_4_5_frame_refuses_it() {
        let settings = settings();
        let camera = Some(camera(Area::new(0.0, 472.0, 388.0, 218.0)));
        for shape in [crate::clips::Shape::Square, crate::clips::Shape::Portrait] {
            let tuned = settings.for_look(crate::layouts::settings::Tuning::of(shape));
            assert_eq!(
                FacecamAboveGameplay.fit(&view(&tuned, camera)).unwrap_err(),
                Reason::OtherShape
            );
        }
        assert!(FacecamAboveGameplay.fit(&view(&settings, camera)).is_ok());
    }

    #[test]
    fn a_camera_at_the_left_goes_on_top_and_the_game_comes_from_right_of_it() {
        let settings = settings();
        let fit = FacecamAboveGameplay
            .fit(&view(
                &settings,
                Some(camera(Area::new(0.0, 472.0, 388.0, 218.0))),
            ))
            .unwrap();
        assert_eq!(fit.crops["face"], Area::new(0.0, 472.0, 388.0, 218.0));
        assert_eq!(fit.placement["face"], Area::new(0.0, 0.0, 1080.0, 607.0));
        // The game panel is the rest of the frame down to 1710 (89% of the height with the camera), and its crop starts where the camera ends.
        assert_eq!(fit.placement["game"].height, 1710.0 - 607.0);
        let game = fit.crops["game"];
        assert_eq!((game.y, game.height), (0.0, 1080.0));
        assert!(game.x >= 388.0 && game.width > 1000.0, "{game:?}");
        assert!((fit.enlargement - 1080.0 / 388.0).abs() < 1e-9);
    }

    #[test]
    fn a_subtitle_wider_than_the_crop_widens_it_and_shortens_the_panel_and_a_narrow_one_only_moves_it(
    ) {
        let settings = settings();
        let border = Area::new(0.0, 472.0, 388.0, 218.0);
        let with = |span: Option<(f64, f64)>| {
            let mut cam = camera(border);
            cam.subtitles = span;
            FacecamAboveGameplay
                .fit(&view(&settings, Some(cam)))
                .unwrap()
        };
        let plain = with(None);
        // The crop of the plain fit is 1166 pixels of the 1920 wide picture (as much as the panel's shape takes), from x 388.
        let base = plain.crops["game"];
        // A line of 1250 pixels, centred: the crop is widened to hold it, with a margin, and the panel is shorter by as much.
        let wide = with(Some((335.0, 1585.0)));
        let crop = wide.crops["game"];
        assert!(crop.x <= 335.0 + 1e-9 || crop.x == 388.0, "{crop:?}");
        assert!(
            crop.x >= 388.0 - 1e-9,
            "the crop never takes in the camera: {crop:?}"
        );
        assert!(crop.right() >= 1585.0 + 0.01 * 1920.0 - 1.0, "{crop:?}");
        assert!(
            crop.width > base.width
                && wide.placement["game"].height < plain.placement["game"].height
        );
        assert_eq!((crop.y, crop.height), (base.y, base.height));
        assert_eq!(wide.placement["game"].y, plain.placement["game"].y);
        // A narrow line that is already inside the crop changes nothing; one inside the picture but outside the crop moves it.
        assert_eq!(with(Some((700.0, 1200.0))).crops["game"], base);
        let moved = with(Some((1100.0, 1500.0)));
        assert_eq!(moved.crops["game"].width, base.width);
        assert!(
            moved.crops["game"].right() >= 1500.0 + 0.01 * 1920.0 - 1.0
                || moved.crops["game"].right() == 1920.0,
            "{:?}",
            moved.crops["game"]
        );
        // A line that begins behind the camera: held from the camera's edge on, not shown twice.
        let behind = with(Some((100.0, 1500.0)));
        assert!(behind.crops["game"].x >= 388.0 - 1e-9);
    }

    #[test]
    fn a_camera_taller_than_the_panel_is_trimmed_keeping_the_face() {
        let settings = settings();
        let border = Area::new(1500.0, 100.0, 400.0, 300.0); // 4 : 3, taller than the panel's 710 pixels
        let mut tall = camera(border);
        tall.face = Some(Area::new(1600.0, 110.0, 120.0, 150.0)); // up in the frame
        let fit = FacecamAboveGameplay
            .fit(&view(&settings, Some(tall)))
            .unwrap();
        let crop = fit.crops["face"];
        assert_eq!((crop.width, crop.height.round()), (400.0, 263.0));
        assert!(crop.y >= border.y && crop.bottom() <= border.bottom());
        assert!(
            crop.holds(&tall.face.unwrap()) == 1.0,
            "the face stays in: {crop:?}"
        );
        // The camera is on the right, so the game is taken from its left.
        assert!(fit.crops["game"].right() <= 1500.0);
    }

    #[test]
    fn no_camera_and_a_camera_too_small_to_show_are_refused() {
        let settings = settings();
        assert_eq!(
            FacecamAboveGameplay
                .fit(&view(&settings, None))
                .unwrap_err(),
            Reason::NoCamera
        );
        // 200 pixels wide would be shown 5.4 times over, past the limit of 4.
        let tiny = FacecamAboveGameplay
            .fit(&view(
                &settings,
                Some(camera(Area::new(0.0, 500.0, 200.0, 112.0))),
            ))
            .unwrap_err();
        assert!(matches!(tiny, Reason::TooBig { .. }));
    }

    #[test]
    fn a_small_box_of_a_camera_345_pixels_wide_is_shown_enlarged_3_1_times_and_one_under_270_is_refused(
    ) {
        let settings = settings();
        // The Kai Cenat stream: a camera 0.18 of a 1920 picture wide, at the left edge. Its pixels are the video's own, so the enlargement is real: 1080 / 345.
        let small = FacecamAboveGameplay
            .fit(&view(
                &settings,
                Some(camera(Area::new(0.0, 428.0, 345.0, 191.0))),
            ))
            .unwrap();
        assert!(
            (small.enlargement - 1080.0 / 345.0).abs() < 1e-9,
            "{}",
            small.enlargement
        );
        let smaller = FacecamAboveGameplay
            .fit(&view(
                &settings,
                Some(camera(Area::new(0.0, 428.0, 269.0, 150.0))),
            ))
            .unwrap_err();
        assert!(
            matches!(smaller, Reason::TooBig { most, .. } if most == 4.0),
            "{smaller:?}"
        );
    }

    #[test]
    fn the_title_is_centred_on_the_seam_and_the_captions_are_on_the_canvas_under_the_game() {
        let settings = settings();
        let fit = FacecamAboveGameplay
            .fit(&view(
                &settings,
                Some(camera(Area::new(0.0, 472.0, 388.0, 218.0))),
            ))
            .unwrap();
        let zones = FacecamAboveGameplay.zones(&[&fit], &settings).unwrap();
        let seam = fit.placement["face"].bottom();
        let middle = zones.title.y + zones.title.height / 2.0;
        assert!(
            (middle - seam).abs() < 1.0,
            "the title zone is centred on the seam at {seam}: {:?}",
            zones.title
        );
        assert_eq!(fit.placement["game"].y, seam);
        assert!(zones.captions.y >= fit.placement["game"].bottom());
        assert!(zones.captions.bottom() <= 1920.0);
    }

    #[test]
    fn the_camera_panel_is_37_percent_of_the_frame_at_most_and_the_game_ends_where_the_app_buttons_begin(
    ) {
        let settings = settings();
        // A 4 : 3 camera would be 810 tall at the frame's width: it is trimmed to 710 (37%).
        let fit = FacecamAboveGameplay
            .fit(&view(
                &settings,
                Some(camera(Area::new(1440.0, 0.0, 480.0, 360.0))),
            ))
            .unwrap();
        assert_eq!(fit.placement["face"].height, 710.0);
        assert_eq!(fit.placement["game"].bottom(), 1710.0);
        assert!((fit.placement["face"].height / 1920.0 - 0.37).abs() < 0.005);
    }

    #[test]
    fn the_title_box_keeps_off_a_face_that_comes_down_into_it() {
        let settings = settings();
        let zones = &settings.zones;
        let above = Area::new(0.0, 0.0, 1080.0, 710.0);
        // A face that ends well above the box: the box is centred on the seam.
        let high = seam_title(&above, zones, &[Area::new(400.0, 100.0, 200.0, 300.0)]);
        assert_eq!(high.y + high.height / 2.0, 710.0);
        // A chin at 640: the box goes down to 648, no further than the seam.
        let low = seam_title(&above, zones, &[Area::new(400.0, 400.0, 200.0, 240.0)]);
        assert_eq!(low.y, 648.0);
        let lowest = seam_title(&above, zones, &[Area::new(400.0, 500.0, 200.0, 400.0)]);
        assert_eq!(lowest.y, 710.0);
    }
}
