//! Facecam above gameplay: the streamer on top, the game below.
//!
//! The camera is shown at the frame's width, as tall as it naturally is up to a
//! limit, and trimmed to that height when taller, keeping the face in. The game
//! gets the rest, taken from a part of the picture that leaves the camera out,
//! so that the streamer is never shown twice.

use std::collections::BTreeMap;

use super::super::settings::Layouts;
use super::super::slot::{made_for, Area, Camera, Fit, Layout, Reason, View, Zones, CANVAS_WIDTH};
use crate::clips::Shape;

pub struct FacecamAboveGameplay;

/// The game is given at least this much of the frame's height.
const LEAST_GAME_HEIGHT: f64 = 400.0;
/// The title zone is at least this tall.
const LEAST_TITLE_HEIGHT: f64 = 100.0;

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
        let (face, game) = (fit.placement["face"], fit.placement["game"]);
        let (side, wide, gap) = (
            f64::from(zones.side),
            CANVAS_WIDTH - 2.0 * f64::from(zones.side),
            f64::from(zones.gap),
        );
        let title_height = face.y - gap - f64::from(zones.top);
        if title_height < LEAST_TITLE_HEIGHT {
            return None;
        }
        let title = Area::new(
            side,
            f64::from(zones.top),
            wide,
            title_height.min(f64::from(zones.title_height)),
        );
        // The captions sit on the streamer's chest, at the bottom of the camera, unless a face is there.
        let height = f64::from(rules.captions_height);
        let chest = Area::new(side, game.y - height, wide, height);
        let on_face = fits
            .iter()
            .flat_map(|fit| fit.clear.iter())
            .any(|clear| clear.bottom() + gap > chest.y && clear.y < chest.bottom());
        let captions = if on_face {
            Area::new(side, game.y + gap, wide, height)
        } else {
            chest
        };
        Some(Zones { title, captions })
    }
}

/// The camera cut to `height` pixels tall, in the source: the whole border when it is not taller than that,
/// otherwise a band across it, as near the middle as it can be with the face still in.
fn trimmed(camera: &Camera, height: f64) -> Area {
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
fn game_outside(camera: &Area, width: f64, height: f64, shape: f64) -> Area {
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
        }
    }

    #[test]
    fn its_places_are_for_the_9_16_frame_only_so_a_square_or_4_5_frame_refuses_it() {
        let settings = settings();
        let camera = Some(camera(Area::new(0.0, 472.0, 388.0, 218.0)));
        for shape in [crate::clips::Shape::Square, crate::clips::Shape::Portrait] {
            let tuned = settings.for_look(crate::layouts::settings::Tuning::of(shape));
            assert_eq!(FacecamAboveGameplay.fit(&view(&tuned, camera)).unwrap_err(), Reason::OtherShape);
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
        assert_eq!(fit.placement["face"], Area::new(0.0, 290.0, 1080.0, 607.0));
        // The game panel is the rest of the frame, and its crop starts where the camera ends, the way the prototype's did.
        assert_eq!(fit.placement["game"].height, 960.0);
        let game = fit.crops["game"];
        assert_eq!((game.x, game.y, game.height), (388.0, 0.0, 1080.0));
        assert!(game.x >= 388.0 && game.width > 1200.0);
        assert!((fit.enlargement - 1080.0 / 388.0).abs() < 1e-9);
    }

    #[test]
    fn a_camera_taller_than_the_panel_is_trimmed_keeping_the_face() {
        let settings = settings();
        let border = Area::new(1500.0, 100.0, 400.0, 300.0); // 4 : 3, taller than the panel's 16 : 9
        let mut tall = camera(border);
        tall.face = Some(Area::new(1600.0, 110.0, 120.0, 150.0)); // up in the frame
        let fit = FacecamAboveGameplay
            .fit(&view(&settings, Some(tall)))
            .unwrap();
        let crop = fit.crops["face"];
        assert_eq!((crop.width, crop.height.round()), (400.0, 225.0));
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
    fn the_captions_sit_on_the_chest_unless_a_face_is_there() {
        let settings = settings();
        let fit = FacecamAboveGameplay
            .fit(&view(
                &settings,
                Some(camera(Area::new(0.0, 472.0, 388.0, 218.0))),
            ))
            .unwrap();
        let zones = FacecamAboveGameplay.zones(&[&fit], &settings).unwrap();
        assert_eq!(zones.captions.bottom(), fit.placement["game"].y);
        assert!(zones.title.bottom() < 290.0);
        // A face that reaches the bottom of the camera pushes the captions down onto the game.
        let mut low = fit.clone();
        low.clear = vec![Area::new(300.0, 500.0, 400.0, 390.0)];
        let moved = FacecamAboveGameplay.zones(&[&low], &settings).unwrap();
        assert!(moved.captions.y > fit.placement["game"].y);
    }
}
