//! Boxes on black, as two kinds of gaming reel have them, each with its title on the black above the picture.
//!
//! * [`GameBoxWithCamera`]: the game as a box across the frame and the streamer's camera as a box of its own over the game's bottom corner, reaching
//!   down past it (the reels with a yellow title box: the game about 47% of the frame's height, the camera about 65% of its width). The camera is shown
//!   as it is in the video: a camera that is a round cut-out over the game is shown as the box round the cut-out, with the game that is behind it.
//! * [`CameraBand`]: the streamer's camera alone as a band across the frame (about three wide to two tall), with nothing else but the title above it.
//!
//! The numbers are places on the 1080 x 1920 frame, measured on the reels.

use std::collections::BTreeMap;

use super::super::settings::Layouts;
use super::super::slot::{
    made_for, picture_width, Area, Camera, Fit, Layout, Reason, View, Zones, CANVAS_WIDTH,
};
use super::facecam_above_gameplay::{game_crop_and_panel, trimmed};
use crate::clips::Shape;

pub struct GameBoxWithCamera;
pub struct CameraBand;

/// The game's box: from under the title down to a little under the middle of the frame.
const GAME_TOP: f64 = 510.0;
const GAME_BOTTOM: f64 = 1410.0;
/// The camera's box: this wide, at most this tall, and starting this far above the game's bottom edge.
const CAMERA_WIDTH: f64 = 700.0;
const CAMERA_TALLEST: f64 = 520.0;
const CAMERA_OVER_GAME: f64 = 130.0;
/// The band of the camera alone, and how tall it is at most.
const BAND_TOP: f64 = 600.0;
const BAND_TALLEST: f64 = 760.0;
/// The room for the title above the picture: it ends this far above the picture, and is this tall at most.
const TITLE_GAP: f64 = 20.0;
const TITLE_TALLEST: f64 = 340.0;

/// The camera of the view, when it is big enough to show.
fn camera_of(view: &View) -> Result<Camera, Reason> {
    let camera = view.camera.ok_or(Reason::NoCamera)?;
    if camera.border.width < 2.0 || camera.border.height < 2.0 {
        return Err(Reason::TooSmall);
    }
    Ok(camera)
}

/// The title on the black above a picture that starts at `top`, and the captions on the black under what ends at `bottom`.
fn zones_round(top: f64, bottom: f64, settings: &Layouts) -> Zones {
    let zones = &settings.zones;
    let side = f64::from(zones.side);
    let wide = CANVAS_WIDTH - 2.0 * side;
    let title_bottom = top - TITLE_GAP;
    let title_top = (title_bottom - TITLE_TALLEST).max(f64::from(zones.top));
    Zones {
        title: Area::new(side, title_top, wide, title_bottom - title_top),
        captions: Area::new(
            side,
            bottom + f64::from(zones.gap),
            wide,
            f64::from(settings.facecam_above_gameplay.captions_height),
        ),
    }
}

impl Layout for GameBoxWithCamera {
    fn name(&self) -> &'static str {
        "game_box_with_camera"
    }

    /// It comes with the studio's frame of that name, not as a layout of the plain menu.
    fn listed(&self) -> bool {
        false
    }

    /// Its places are numbers on the 1080 x 1920 frame.
    fn shapes(&self) -> &'static [Shape] {
        &[Shape::Tall]
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        made_for(self, &view.settings.zones)?;
        let camera = camera_of(view)?;
        let border = camera.border;
        // With the padding of a card the pictures are as much narrower.
        let (left, wide) = (
            f64::from(view.settings.zones.inset),
            picture_width(&view.settings.zones),
        );
        let (game_crop, game) = game_crop_and_panel(
            &camera,
            view,
            Area::new(left, GAME_TOP, wide, GAME_BOTTOM - GAME_TOP),
        );
        // The camera at its own shape, cut to a band across it when it is taller than its box may be.
        let height = (CAMERA_WIDTH * border.height / border.width)
            .min(CAMERA_TALLEST)
            .round();
        let crop = trimmed(&camera, height * border.width / CAMERA_WIDTH);
        // On the side of the frame the camera is on in the video.
        let at_left = border.centre().0 < view.width / 2.0;
        // The game's own subtitles are at the bottom of its picture: a camera over that corner would cover them, so with a line to keep it starts under the game.
        let over = if camera.subtitles.is_some() {
            0.0
        } else {
            CAMERA_OVER_GAME
        };
        let place = Area::new(
            if at_left {
                game.x
            } else {
                game.right() - CAMERA_WIDTH
            },
            game.bottom() - over,
            CAMERA_WIDTH,
            height,
        );
        let enlargement = (CAMERA_WIDTH / crop.width).max(wide / game_crop.width);
        let most = view.settings.facecam_above_gameplay.max_enlargement;
        if enlargement > most {
            return Err(Reason::TooBig {
                needed: enlargement,
                most,
            });
        }
        let clear = camera
            .face
            .map(|face| face.mapped(&crop, &place))
            .into_iter()
            .collect();
        // (The camera is the second piece by its name too, so that whatever draws the pieces in the order they are written draws it over the game.)
        Ok(Fit {
            crops: BTreeMap::from([("game", game_crop), ("inset", crop)]),
            placement: BTreeMap::from([("game", game), ("inset", place)]),
            enlargement,
            clear,
            zoom: 1.0,
        })
    }

    fn zones(&self, fits: &[&Fit], settings: &Layouts) -> Option<Zones> {
        let fit = fits.first()?;
        Some(zones_round(
            fit.placement["game"].y,
            fit.placement["inset"].bottom(),
            settings,
        ))
    }
}

impl Layout for CameraBand {
    fn name(&self) -> &'static str {
        "camera_band"
    }

    fn listed(&self) -> bool {
        false
    }

    fn shapes(&self) -> &'static [Shape] {
        &[Shape::Tall]
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        made_for(self, &view.settings.zones)?;
        let camera = camera_of(view)?;
        let border = camera.border;
        let (left, wide) = (
            f64::from(view.settings.zones.inset),
            picture_width(&view.settings.zones),
        );
        let height = (wide * border.height / border.width)
            .min(BAND_TALLEST)
            .round();
        let crop = trimmed(&camera, height * border.width / wide);
        let place = Area::new(left, BAND_TOP, wide, height);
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
            placement: BTreeMap::from([("picture", place)]),
            enlargement,
            clear: camera
                .face
                .map(|face| face.mapped(&crop, &place))
                .into_iter()
                .collect(),
            zoom: 1.0,
        })
    }

    fn zones(&self, fits: &[&Fit], settings: &Layouts) -> Option<Zones> {
        let picture = fits.first()?.placement["picture"];
        Some(zones_round(picture.y, picture.bottom(), settings))
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::settings::{Settings, Tuning};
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

    /// A camera box at the left of a 1920 x 1080 stream, with a face in it.
    fn boxed() -> Camera {
        Camera {
            border: Area::new(0.0, 460.0, 480.0, 270.0),
            face: Some(Area::new(180.0, 520.0, 100.0, 120.0)),
            subtitles: None,
            cutout: false,
        }
    }

    #[test]
    fn the_game_is_a_box_across_the_frame_and_the_camera_a_box_over_its_bottom_corner_on_the_cameras_side(
    ) {
        let settings = settings();
        let fit = GameBoxWithCamera
            .fit(&view(&settings, Some(boxed())))
            .unwrap();
        let (game, inset) = (fit.placement["game"], fit.placement["inset"]);
        assert_eq!(game, Area::new(0.0, 510.0, 1080.0, 900.0));
        // The camera keeps its own shape (16:9 here), starts over the game and reaches past its bottom edge.
        assert_eq!((inset.x, inset.width, inset.height), (0.0, 700.0, 394.0));
        assert!(inset.y < game.bottom() && inset.bottom() > game.bottom());
        assert_eq!(fit.crops["inset"], Area::new(0.0, 460.0, 480.0, 270.0));
        // The game is cut from the picture beside the camera, at the box's shape.
        let crop = fit.crops["game"];
        assert!(
            crop.x >= 480.0 && (crop.width / crop.height - 1.2).abs() < 0.01,
            "{crop:?}"
        );
        // The pieces are named so that the camera is the later one.
        assert_eq!(
            fit.placement.keys().copied().collect::<Vec<_>>(),
            ["game", "inset"]
        );
        // A camera on the right goes to the right corner.
        let right = Camera {
            border: Area::new(1440.0, 460.0, 480.0, 270.0),
            ..boxed()
        };
        assert_eq!(
            GameBoxWithCamera
                .fit(&view(&settings, Some(right)))
                .unwrap()
                .placement["inset"]
                .right(),
            1080.0
        );
        // The title is on the black above the game, and the captions under the camera.
        let zones = GameBoxWithCamera.zones(&[&fit], &settings).unwrap();
        assert_eq!(zones.title.bottom(), 490.0);
        assert!(zones.captions.y >= inset.bottom());
    }

    #[test]
    fn the_camera_box_starts_under_the_game_when_the_game_has_a_subtitle_line_to_keep() {
        let settings = settings();
        let with_line = Camera {
            subtitles: Some((384.0, 1536.0)),
            ..boxed()
        };
        let fit = GameBoxWithCamera
            .fit(&view(&settings, Some(with_line)))
            .unwrap();
        let (game, inset) = (fit.placement["game"], fit.placement["inset"]);
        assert!(
            inset.y >= game.bottom(),
            "the camera covers the game's bottom, where the subtitles are: {game:?} {inset:?}"
        );
        let without = GameBoxWithCamera
            .fit(&view(&settings, Some(boxed())))
            .unwrap();
        assert!(
            without.placement["inset"].y < without.placement["game"].bottom(),
            "no line to keep: the camera still reaches over the game"
        );
    }

    #[test]
    fn the_camera_alone_is_a_band_across_the_frame_at_its_own_shape_with_the_title_right_above_it()
    {
        let settings = settings();
        let fit = CameraBand.fit(&view(&settings, Some(boxed()))).unwrap();
        let band = fit.placement["picture"];
        assert_eq!(band, Area::new(0.0, 600.0, 1080.0, 608.0));
        assert_eq!(fit.crops["picture"], Area::new(0.0, 460.0, 480.0, 270.0));
        assert!(band.holds(&fit.clear[0]) > 0.99);
        // A tall camera is cut to a band with the face in it.
        let tall = Camera {
            border: Area::new(0.0, 100.0, 480.0, 800.0),
            ..boxed()
        };
        let cut = CameraBand.fit(&view(&settings, Some(tall))).unwrap();
        assert_eq!(cut.placement["picture"].height, 760.0);
        assert!(cut.crops["picture"].holds(&tall.face.unwrap()) > 0.99);
        let zones = CameraBand.zones(&[&fit], &settings).unwrap();
        assert_eq!(zones.title.bottom(), 580.0);
    }

    #[test]
    fn both_need_a_camera_that_is_not_blown_up_too_far_and_the_tall_frame() {
        let settings = settings();
        for layout in [&GameBoxWithCamera as &dyn Layout, &CameraBand] {
            assert_eq!(
                layout.fit(&view(&settings, None)).unwrap_err(),
                Reason::NoCamera,
                "{}",
                layout.name()
            );
            let tiny = Camera {
                border: Area::new(0.0, 0.0, 120.0, 68.0),
                face: None,
                subtitles: None,
                cutout: false,
            };
            assert!(
                matches!(
                    layout.fit(&view(&settings, Some(tiny))).unwrap_err(),
                    Reason::TooBig { .. }
                ),
                "{}",
                layout.name()
            );
            let square = settings.for_look(Tuning::of(Shape::Square));
            assert_eq!(
                layout.fit(&view(&square, Some(boxed()))).unwrap_err(),
                Reason::OtherShape,
                "{}",
                layout.name()
            );
            assert!(!layout.listed());
        }
    }
}
