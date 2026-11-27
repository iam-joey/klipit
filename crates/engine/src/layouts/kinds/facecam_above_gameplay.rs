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
use super::super::slot::{Area, Camera, Fit, Layout, Reason, View, Zones, CANVAS_WIDTH};

pub struct FacecamAboveGameplay;

/// The game is given at least this much of the frame's height.
const LEAST_GAME_HEIGHT: f64 = 400.0;

impl Layout for FacecamAboveGameplay {
    fn name(&self) -> &'static str {
        "facecam_above_gameplay"
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        let rules = &view.settings.facecam_above_gameplay;
        let camera = view.camera.ok_or(Reason::NoCamera)?;
        let border = camera.border;
        if border.width < 2.0 || border.height < 2.0 {
            return Err(Reason::TooSmall);
        }
        let panel_height = (CANVAS_WIDTH * border.height / border.width)
            .min(f64::from(rules.face_tallest))
            .round();
        let face_crop = trimmed(&camera, panel_height * border.width / CANVAS_WIDTH);
        let face_panel = Area::new(0.0, f64::from(rules.face_top), CANVAS_WIDTH, panel_height);
        let game_panel = Area::new(
            0.0,
            face_panel.bottom(),
            CANVAS_WIDTH,
            f64::from(rules.game_bottom) - face_panel.bottom(),
        );
        if game_panel.height < LEAST_GAME_HEIGHT {
            return Err(Reason::NoRoom);
        }
        let game_crop = game_outside(
            &border,
            view.width,
            view.height,
            game_panel.width / game_panel.height,
        );
        let enlargement = (CANVAS_WIDTH / face_crop.width).max(CANVAS_WIDTH / game_crop.width);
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
            title: seam_title(&fit.placement["face"], zones),
            // On the empty canvas under the game, so the game's own subtitles are never covered.
            captions: Area::new(side, game.bottom() + gap, wide, f64::from(rules.captions_height)),
        })
    }
}

/// Where the title sits: centred on the seam between the camera above it and the picture below, as wide as the frame allows.
pub fn seam_title(above: &Area, zones: &super::super::settings::Zones) -> Area {
    let height = f64::from(zones.title_height) + 40.0;
    Area::new(
        f64::from(zones.side),
        (above.bottom() - height / 2.0).max(0.0),
        CANVAS_WIDTH - 2.0 * f64::from(zones.side),
        height,
    )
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
        }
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
        // 200 pixels wide would be shown 5.4 times over, past the limit of 3.
        let tiny = FacecamAboveGameplay
            .fit(&view(
                &settings,
                Some(camera(Area::new(0.0, 500.0, 200.0, 112.0))),
            ))
            .unwrap_err();
        assert!(matches!(tiny, Reason::TooBig { .. }));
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
        assert!((middle - seam).abs() < 1.0, "the title zone is centred on the seam at {seam}: {:?}", zones.title);
        assert_eq!(fit.placement["game"].y, seam);
        assert!(zones.captions.y >= fit.placement["game"].bottom());
        assert!(zones.captions.bottom() <= 1920.0);
    }

    #[test]
    fn the_camera_panel_is_37_percent_of_the_frame_at_most_and_the_game_ends_where_the_app_buttons_begin() {
        let settings = settings();
        // A 4 : 3 camera would be 810 tall at the frame's width: it is trimmed to 710 (37%).
        let fit = FacecamAboveGameplay.fit(&view(&settings, Some(camera(Area::new(1440.0, 0.0, 480.0, 360.0))))).unwrap();
        assert_eq!(fit.placement["face"].height, 710.0);
        assert_eq!(fit.placement["game"].bottom(), 1710.0);
        assert!((fit.placement["face"].height / 1920.0 - 0.37).abs() < 0.005);
    }
}
