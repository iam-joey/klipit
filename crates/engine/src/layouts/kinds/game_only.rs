//! Game only: the game's own picture fills the frame, with no camera panel (the study's "full-frame stream, no split": 6 reels of 304, none in
//! the top tenth).
//!
//! The game is cut from the part of the picture that leaves the streamer's camera out when there is one (and from the middle of it when there is none),
//! as tall as the frame is: the whole frame when the captions are off or over the picture, else down to where the strip kept for them begins. The
//! title is a white box over the top of the picture (the layout reports no face for it to keep clear of); nothing here shows the streamer, so a clip
//! with no camera is shown just the same.

use std::collections::BTreeMap;

use super::super::settings::Layouts;
use super::super::slot::{
    canvas_height, made_for, picture_width, Area, Fit, Layout, Reason, View, Zones, CANVAS_WIDTH,
};
use super::facecam_above_gameplay::{game_centred, game_crop_and_panel};
use crate::clips::Shape;

pub struct GameOnly;

/// The game ends where the app's own buttons begin, unless the picture fills the frame.
const GAME_BOTTOM: f64 = 1710.0;

impl Layout for GameOnly {
    fn name(&self) -> &'static str {
        "game_only"
    }

    /// It comes with the studio's "Game only" frame, not as a layout of the plain menu.
    fn listed(&self) -> bool {
        false
    }

    /// Its places are numbers on the 1080 x 1920 frame.
    fn shapes(&self) -> &'static [Shape] {
        &[Shape::Tall]
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        made_for(self, &view.settings.zones)?;
        let zones = &view.settings.zones;
        let (left, wide) = (f64::from(zones.inset), picture_width(zones));
        let bottom = if zones.whole_frame {
            canvas_height(zones)
        } else {
            GAME_BOTTOM
        };
        let panel = Area::new(left, left, wide, bottom - left);
        let (crop, panel) = match view.camera {
            Some(camera) => game_crop_and_panel(&camera, view, panel),
            // No camera: the middle of the picture, where the action is.
            None => (
                game_centred(
                    &Area::new(0.0, 0.0, 0.0, 0.0),
                    view.width,
                    view.height,
                    panel.width / panel.height,
                ),
                panel,
            ),
        };
        let enlargement = wide / crop.width;
        let most = view.settings.facecam_above_gameplay.max_enlargement;
        if enlargement > most {
            return Err(Reason::TooBig {
                needed: enlargement,
                most,
            });
        }
        Ok(Fit {
            crops: BTreeMap::from([("picture", crop)]),
            placement: BTreeMap::from([("picture", panel)]),
            enlargement,
            clear: Vec::new(),
            zoom: 1.0,
        })
    }

    /// The title over the top of the picture, and the captions under it (where the picture ends) or over its lower part.
    fn zones(&self, fits: &[&Fit], settings: &Layouts) -> Option<Zones> {
        let fit = fits.first()?;
        let zones = &settings.zones;
        let (side, gap) = (f64::from(zones.side), f64::from(zones.gap));
        let wide = CANVAS_WIDTH - 2.0 * side;
        let picture = fit.placement["picture"];
        let captions_height = f64::from(settings.facecam_above_gameplay.captions_height);
        let captions_y = if zones.whole_frame {
            picture.bottom() - f64::from(zones.bottom) - captions_height
        } else {
            picture.bottom() + gap
        };
        Some(Zones {
            title: Area::new(
                side,
                picture.y.max(f64::from(zones.top)),
                wide,
                f64::from(zones.title_height),
            ),
            captions: Area::new(side, captions_y, wide, captions_height),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::settings::Settings;
    use super::*;
    use crate::layouts::slot::Camera;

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

    #[test]
    fn the_game_fills_the_frame_from_the_middle_of_the_picture_with_or_without_a_camera() {
        let mut settings = settings();
        settings.zones.whole_frame = true;
        let fit = GameOnly.fit(&view(&settings, None)).unwrap();
        assert_eq!(
            fit.placement["picture"],
            Area::new(0.0, 0.0, 1080.0, 1920.0)
        );
        let crop = fit.crops["picture"];
        assert_eq!((crop.y, crop.height), (0.0, 1080.0));
        assert!(
            (crop.width / crop.height - 1080.0 / 1920.0).abs() < 0.01,
            "{crop:?}"
        );
        assert!((crop.x + crop.width / 2.0 - 960.0).abs() <= 1.0, "{crop:?}");
        // With a camera at the left, the crop leaves it out (as far as the picture allows) and keeps to the middle.
        let camera = Camera {
            border: Area::new(0.0, 700.0, 480.0, 270.0),
            face: None,
            subtitles: None,
            cutout: false,
        };
        let with = GameOnly.fit(&view(&settings, Some(camera))).unwrap();
        assert!(with.crops["picture"].x >= 480.0 || with.crops["picture"].bottom() <= 700.0);
    }

    #[test]
    fn with_the_captions_under_it_the_picture_stops_above_the_buttons_and_is_made_for_the_tall_frame_only(
    ) {
        let settings = settings();
        let fit = GameOnly.fit(&view(&settings, None)).unwrap();
        assert_eq!(fit.placement["picture"].bottom(), 1710.0);
        let zones = GameOnly.zones(&[&fit], &settings).unwrap();
        assert!(zones.captions.y >= 1710.0);
        let square = settings.for_look(crate::layouts::settings::Tuning::of(Shape::Square));
        assert_eq!(
            GameOnly.fit(&view(&square, None)).unwrap_err(),
            Reason::OtherShape
        );
    }
}
