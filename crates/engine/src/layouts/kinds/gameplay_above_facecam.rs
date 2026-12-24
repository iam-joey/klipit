//! Gameplay above facecam: the game on top, the streamer below it (10% of the gaming reels in the study, and they did well).
//!
//! The game takes the top of the frame under the title, the camera sits under it at the frame's width, at most 29% of the frame's height (a band
//! of the camera that keeps the face when it is taller), and ends where the app's own buttons begin. The title is a white box on the black above
//! the game (as the winning reels of this kind have it: a box on the seam would lie over the top of the streamer's head). The game is cut from the
//! part of the picture that leaves the camera out, so that the streamer is never shown twice.

use std::collections::BTreeMap;

use super::super::settings::Layouts;
use super::super::slot::{
    made_for, picture_width, Area, Camera, Fit, Layout, Reason, View, Zones, CANVAS_WIDTH,
};
use super::facecam_above_gameplay::{game_crop_and_panel, trimmed};
use crate::clips::Shape;

pub struct GameplayAboveFacecam;

/// The camera is never shown taller than this (29% of the frame's height).
const FACE_TALLEST: f64 = 560.0;
/// Where the camera ends: 89% of the frame's height, above the app's own buttons.
const BOTTOM: f64 = 1710.0;
/// The game is given at least this much of the frame's height.
const LEAST_GAME_HEIGHT: f64 = 600.0;
/// The game starts under the title.
const GAME_TOP: f64 = 330.0;

impl Layout for GameplayAboveFacecam {
    fn name(&self) -> &'static str {
        "gameplay_above_facecam"
    }

    /// It comes with the studio's gaming frames, not as a layout of the plain menu.
    fn listed(&self) -> bool {
        false
    }

    /// Its places are numbers on the 1080 x 1920 frame.
    fn shapes(&self) -> &'static [Shape] {
        &[Shape::Tall]
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        made_for(self, &view.settings.zones)?;
        let camera: Camera = view.camera.ok_or(Reason::NoCamera)?;
        let border = camera.border;
        if border.width < 2.0 || border.height < 2.0 {
            return Err(Reason::TooSmall);
        }
        // With the padding of a card the pictures are as much narrower, and start that far down.
        let (left, wide) = (
            f64::from(view.settings.zones.inset),
            picture_width(&view.settings.zones),
        );
        let face_height = (wide * border.height / border.width)
            .min(FACE_TALLEST)
            .round();
        let face_crop = trimmed(&camera, face_height * border.width / wide);
        let face_panel = Area::new(left, BOTTOM - face_height, wide, face_height);
        let game_panel = Area::new(left, GAME_TOP, wide, face_panel.y - GAME_TOP);
        if game_panel.height < LEAST_GAME_HEIGHT {
            return Err(Reason::NoRoom);
        }
        // The game's subtitles stay whole; a panel made shorter for them stays against the camera under it.
        let (game_crop, shorter) = game_crop_and_panel(&camera, view, game_panel);
        let game_panel = Area::new(
            shorter.x,
            game_panel.bottom() - shorter.height,
            shorter.width,
            shorter.height,
        );
        let enlargement = (wide / face_crop.width).max(wide / game_crop.width);
        let most = view.settings.facecam_above_gameplay.max_enlargement;
        if enlargement > most {
            return Err(Reason::TooBig {
                needed: enlargement,
                most,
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
        let fit = fits.first()?;
        let (face, game) = (fit.placement["face"], fit.placement["game"]);
        let zones = &settings.zones;
        let side = f64::from(zones.side);
        Some(Zones {
            // On the black above the game.
            title: Area::new(
                side,
                f64::from(zones.top),
                CANVAS_WIDTH - 2.0 * side,
                game.y - f64::from(zones.top) - f64::from(zones.gap),
            ),
            captions: Area::new(
                f64::from(zones.side),
                face.bottom() + f64::from(zones.gap),
                CANVAS_WIDTH - 2.0 * f64::from(zones.side),
                f64::from(settings.facecam_above_gameplay.captions_height),
            ),
        })
    }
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
    fn the_game_is_on_top_and_the_camera_under_it_ending_at_1710_and_the_game_never_has_the_camera_in_it(
    ) {
        let settings = settings();
        let fit = GameplayAboveFacecam
            .fit(&view(
                &settings,
                Some(camera(Area::new(0.0, 700.0, 480.0, 270.0))),
            ))
            .unwrap();
        assert_eq!(
            fit.placement["face"],
            Area::new(0.0, 1710.0 - 560.0, 1080.0, 560.0)
        );
        assert_eq!(fit.placement["game"], Area::new(0.0, 330.0, 1080.0, 820.0));
        // The camera is in the corner: the game is cut from beside it.
        let game = fit.crops["game"];
        assert!(game.x >= 480.0 || game.bottom() <= 700.0, "{game:?}");
        // The camera's own band keeps the face.
        assert_eq!(
            fit.crops["face"].holds(&camera(Area::new(0.0, 700.0, 480.0, 270.0)).face.unwrap()),
            1.0
        );
    }

    #[test]
    fn the_title_is_on_the_black_above_the_game_and_never_over_the_streamer() {
        let settings = settings();
        let fit = GameplayAboveFacecam
            .fit(&view(
                &settings,
                Some(camera(Area::new(0.0, 700.0, 480.0, 270.0))),
            ))
            .unwrap();
        let zones = GameplayAboveFacecam.zones(&[&fit], &settings).unwrap();
        assert!(zones.title.bottom() <= fit.placement["game"].y);
        assert!(!zones.title.overlaps(&fit.placement["face"]));
    }

    #[test]
    fn no_camera_is_refused() {
        let settings = settings();
        assert_eq!(
            GameplayAboveFacecam
                .fit(&view(&settings, None))
                .unwrap_err(),
            Reason::NoCamera
        );
    }
}
