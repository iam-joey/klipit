//! Game with an inset: the game fills the frame and the streamer's camera is a small window in a corner of it (3% of the gaming reels in
//! the study, but the ones that did best of all the layouts: lift 3.5 on 9 reels, a small sample).
//!
//! The title sits above the game, on the black at the top. The game is cut from the part of the picture that leaves the camera out, as tall
//! as the frame allows below the title; the camera is placed over its bottom corner on the side the camera is on in the source, about
//! 40% of the frame's width. The inset covers a corner of the game picture by its nature: it is the one layout here that does.

use std::collections::BTreeMap;

use super::super::settings::Layouts;
use super::super::slot::{Area, Camera, Fit, Layout, Reason, View, Zones, CANVAS_WIDTH};
use super::facecam_above_gameplay::game_outside;

pub struct GameWithInset;

/// The game starts under the title, and ends where the app's own buttons begin.
const GAME_TOP: f64 = 330.0;
const GAME_BOTTOM: f64 = 1710.0;
/// The inset is this wide.
const INSET_WIDTH: f64 = 440.0;
/// The inset's edge is this far in from the game's.
const INSET_MARGIN: f64 = 24.0;

impl Layout for GameWithInset {
    fn name(&self) -> &'static str {
        "game_with_inset"
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        let camera: Camera = view.camera.ok_or(Reason::NoCamera)?;
        let border = camera.border;
        if border.width < 2.0 || border.height < 2.0 {
            return Err(Reason::TooSmall);
        }
        let game_panel = Area::new(0.0, GAME_TOP, CANVAS_WIDTH, GAME_BOTTOM - GAME_TOP);
        let inset_height = (INSET_WIDTH * border.height / border.width).round();
        // On the side of the frame the camera is on in the source.
        let left = camera.border.centre().0 < view.width / 2.0;
        let inset = Area::new(
            if left {
                INSET_MARGIN
            } else {
                CANVAS_WIDTH - INSET_WIDTH - INSET_MARGIN
            },
            GAME_BOTTOM - inset_height - INSET_MARGIN,
            INSET_WIDTH,
            inset_height,
        );
        let game_crop = game_outside(
            &border,
            view.width,
            view.height,
            game_panel.width / game_panel.height,
        );
        let enlargement = (INSET_WIDTH / border.width).max(CANVAS_WIDTH / game_crop.width);
        let most = view.settings.facecam_above_gameplay.max_enlargement;
        if enlargement > most {
            return Err(Reason::TooBig {
                needed: enlargement,
                most,
            });
        }
        Ok(Fit {
            crops: BTreeMap::from([("face", border), ("game", game_crop)]),
            placement: BTreeMap::from([("face", inset), ("game", game_panel)]),
            enlargement,
            clear: Vec::new(),
            zoom: 1.0,
        })
    }

    fn zones(&self, fits: &[&Fit], settings: &Layouts) -> Option<Zones> {
        let fit = fits.first()?;
        let zones = &settings.zones;
        let side = f64::from(zones.side);
        let wide = CANVAS_WIDTH - 2.0 * side;
        let game = fit.placement["game"];
        Some(Zones {
            title: Area::new(
                side,
                f64::from(zones.top),
                wide,
                game.y - f64::from(zones.top) - f64::from(zones.gap),
            ),
            captions: Area::new(
                side,
                game.bottom() + f64::from(zones.gap),
                wide,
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
            camera,
            allow_zoom: false,
            settings,
        }
    }

    #[test]
    fn the_inset_is_in_the_corner_on_the_side_the_camera_is_on_and_over_the_game() {
        let settings = settings();
        let left = Camera {
            border: Area::new(0.0, 700.0, 480.0, 270.0),
            face: None,
            subtitles: None,
            cutout: false,
        };
        let fit = GameWithInset.fit(&view(&settings, Some(left))).unwrap();
        let inset = fit.placement["face"];
        assert_eq!((inset.x, inset.width), (24.0, 440.0));
        assert_eq!(inset.bottom(), 1710.0 - 24.0);
        assert_eq!(fit.placement["game"], Area::new(0.0, 330.0, 1080.0, 1380.0));
        // The whole camera is shown, and the game is from beside it, so the streamer is not shown twice.
        assert_eq!(fit.crops["face"], left.border);
        assert!(fit.crops["game"].x >= 480.0 || fit.crops["game"].bottom() <= 700.0);
        let right = Camera {
            border: Area::new(1440.0, 0.0, 480.0, 270.0),
            face: None,
            subtitles: None,
            cutout: false,
        };
        assert_eq!(
            GameWithInset
                .fit(&view(&settings, Some(right)))
                .unwrap()
                .placement["face"]
                .x,
            1080.0 - 440.0 - 24.0
        );
    }

    #[test]
    fn the_title_is_above_the_game_and_no_camera_is_refused() {
        let settings = settings();
        let cam = Camera {
            border: Area::new(0.0, 700.0, 480.0, 270.0),
            face: None,
            subtitles: None,
            cutout: false,
        };
        let fit = GameWithInset.fit(&view(&settings, Some(cam))).unwrap();
        let zones = GameWithInset.zones(&[&fit], &settings).unwrap();
        assert!(zones.title.bottom() <= fit.placement["game"].y);
        assert_eq!(
            GameWithInset.fit(&view(&settings, None)).unwrap_err(),
            Reason::NoCamera
        );
    }
}
