//! Game with an inset: the game fills the frame and the streamer's camera is a small window in a corner of it (3% of the gaming reels in
//! the study, but the ones that did best of all the layouts: lift 3.5 on 9 reels, a small sample). [`GameWithWindow`] is the same with the
//! streamer in a round window.
//!
//! The title sits above the game, on the black at the top. The game is cut from the part of the picture that leaves the camera out, as tall
//! as the frame allows below the title; the camera is placed over its bottom corner on the side the camera is on in the source, about
//! 40% of the frame's width (the round window is the width in `shapes.window`). The inset covers a corner of the game picture by its
//! nature: it is the one layout here that does.

use std::collections::BTreeMap;

use super::super::settings::Layouts;
use super::super::slot::{
    made_for, picture_width, Area, Camera, Fit, Layout, Reason, View, Zones, CANVAS_WIDTH,
};
use super::facecam_above_gameplay::{game_crop_and_panel, trimmed};
use crate::clips::Shape;

pub struct GameWithInset;

/// The same with the streamer in a round window with a ring, as the picture in picture of a podcast has its second person.
pub struct GameWithWindow;

/// The game starts under the title, and ends where the app's own buttons begin.
const GAME_TOP: f64 = 330.0;
const GAME_BOTTOM: f64 = 1710.0;
/// The inset is this wide, and as tall as the camera's own shape makes it, up to this: a taller camera is cut to a band across it.
const INSET_WIDTH: f64 = 440.0;
const INSET_TALLEST: f64 = 330.0;
/// The inset's edge is this far in from the game's.
const INSET_MARGIN: f64 = 24.0;
/// Where the middle of the face sits in the round window, from the top: a little above the middle.
const FACE_MIDDLE: f64 = 0.46;

/// How an inset sits over the game: the camera as it is (a box), or a square piece of it round the face (a window).
enum Inset {
    Box,
    Window,
}

/// The game panel, and the camera's place over its corner: the layout's fit.
fn fit_inset(view: &View, layout: &dyn Layout, inset: Inset) -> Result<Fit, Reason> {
    made_for(layout, &view.settings.zones)?;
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
    let (game_crop, game_panel) = game_crop_and_panel(
        &camera,
        view,
        Area::new(left, GAME_TOP, wide, GAME_BOTTOM - GAME_TOP),
    );
    // What of the camera is shown, and how big it is on the frame.
    let (crop, size) = match inset {
        Inset::Box => {
            let height = (INSET_WIDTH * border.height / border.width)
                .min(INSET_TALLEST)
                .round();
            (
                trimmed(&camera, height * border.width / INSET_WIDTH),
                (INSET_WIDTH, height),
            )
        }
        Inset::Window => {
            let diameter = f64::from(view.settings.shapes.window.diameter);
            (
                window_crop(&camera, view.settings.shapes.window.face_share),
                (diameter, diameter),
            )
        }
    };
    // On the side of the frame the camera is on in the source, in the bottom corner of the game; the game's own subtitles are at the bottom, so the
    // inset goes to the top corner instead when the clip has some.
    let at_left = border.centre().0 < view.width / 2.0;
    let place = Area::new(
        if at_left {
            game_panel.x + INSET_MARGIN
        } else {
            game_panel.right() - size.0 - INSET_MARGIN
        },
        if camera.subtitles.is_some() {
            game_panel.y + INSET_MARGIN
        } else {
            game_panel.bottom() - size.1 - INSET_MARGIN
        },
        size.0,
        size.1,
    );
    let enlargement = (place.width / crop.width).max(wide / game_crop.width);
    let most = view.settings.facecam_above_gameplay.max_enlargement;
    if enlargement > most {
        return Err(Reason::TooBig {
            needed: enlargement,
            most,
        });
    }
    // The face as it lands on the frame (the title and the captions stay off it).
    let clear = camera
        .face
        .map(|face| face.mapped(&crop, &place))
        .into_iter()
        .collect();
    let piece = match inset {
        Inset::Box => "face",
        Inset::Window => "window",
    };
    Ok(Fit {
        crops: BTreeMap::from([(piece, crop), ("game", game_crop)]),
        placement: BTreeMap::from([(piece, place), ("game", game_panel)]),
        enlargement,
        clear,
        zoom: 1.0,
    })
}

/// The square piece of the camera the round window shows: the face filling `face_share` of it, top to chin, as near as the camera allows; the
/// middle of the camera's own shorter side when no face was seen in it (nothing is made up: it is always inside the camera).
fn window_crop(camera: &Camera, face_share: f64) -> Area {
    let border = camera.border;
    let most = border.width.min(border.height);
    let (side, (cx, cy)) = match camera.face {
        Some(face) => ((face.height / face_share).min(most).max(2.0), face.centre()),
        None => (most, border.centre()),
    };
    let side = (side / 2.0).floor() * 2.0;
    Area::new(
        (cx - side / 2.0)
            .clamp(border.x, border.right() - side)
            .floor(),
        (cy - FACE_MIDDLE * side)
            .clamp(border.y, border.bottom() - side)
            .floor(),
        side,
        side,
    )
}

/// The title above the game, on the black at the top; the captions under it.
fn zones_of(fits: &[&Fit], settings: &Layouts) -> Option<Zones> {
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

impl Layout for GameWithInset {
    fn name(&self) -> &'static str {
        "game_with_inset"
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
        fit_inset(view, self, Inset::Box)
    }

    fn zones(&self, fits: &[&Fit], settings: &Layouts) -> Option<Zones> {
        zones_of(fits, settings)
    }
}

impl Layout for GameWithWindow {
    fn name(&self) -> &'static str {
        "game_with_window"
    }

    /// It comes with the studio's "Game full, face in corner" frame, not as a layout of the plain menu.
    fn listed(&self) -> bool {
        false
    }

    fn shapes(&self) -> &'static [Shape] {
        &[Shape::Tall]
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        fit_inset(view, self, Inset::Window)
    }

    fn zones(&self, fits: &[&Fit], settings: &Layouts) -> Option<Zones> {
        zones_of(fits, settings)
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

    #[test]
    fn a_camera_taller_than_it_is_wide_is_cut_to_a_band_so_that_the_inset_stays_inside_the_frame() {
        let settings = settings();
        let tall = Camera {
            border: Area::new(0.0, 0.0, 200.0, 1000.0),
            face: Some(Area::new(40.0, 500.0, 100.0, 120.0)),
            subtitles: None,
            cutout: false,
        };
        let fit = GameWithInset.fit(&view(&settings, Some(tall))).unwrap();
        let (inset, crop) = (fit.placement["face"], fit.crops["face"]);
        assert_eq!((inset.width, inset.height), (440.0, 330.0));
        assert!(inset.y >= fit.placement["game"].y, "{inset:?}");
        assert!(
            crop.height < tall.border.height && crop.y <= 500.0 && crop.bottom() >= 620.0,
            "the band holds the face: {crop:?}"
        );
        assert!(
            (crop.width / crop.height - 440.0 / 330.0).abs() < 0.01,
            "{crop:?}"
        );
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

    #[test]
    fn the_round_window_shows_a_square_of_the_camera_round_the_face_and_sits_in_the_corner_on_the_camera_side(
    ) {
        let settings = settings();
        let camera = Camera {
            border: Area::new(0.0, 700.0, 480.0, 270.0),
            face: Some(Area::new(300.0, 760.0, 90.0, 110.0)),
            subtitles: None,
            cutout: false,
        };
        let fit = GameWithWindow.fit(&view(&settings, Some(camera))).unwrap();
        let (crop, window) = (fit.crops["window"], fit.placement["window"]);
        // Square, inside the camera, with the whole face in it: nothing is made up.
        assert_eq!(crop.width, crop.height);
        assert!(
            crop.x >= 0.0 && crop.right() <= 480.0 && crop.y >= 700.0 && crop.bottom() <= 970.0,
            "{crop:?}"
        );
        assert_eq!(crop.holds(&camera.face.unwrap()), 1.0);
        assert_eq!((window.width, window.height), (340.0, 340.0));
        assert_eq!(window.x, 24.0);
        assert_eq!(window.bottom(), 1710.0 - 24.0);
        assert!(!fit.crops.contains_key("face"));
        assert!(fit.crops["game"].x >= 480.0 || fit.crops["game"].bottom() <= 700.0);
        // The face lands inside the window, which the title and captions stay off.
        assert!(window.holds(&fit.clear[0]) > 0.99);
        // The camera on the right puts the window on the right; one with no face seen is cropped round its middle.
        let right = Camera {
            border: Area::new(1440.0, 0.0, 480.0, 270.0),
            face: None,
            subtitles: None,
            cutout: false,
        };
        let fit = GameWithWindow.fit(&view(&settings, Some(right))).unwrap();
        assert_eq!(fit.placement["window"].right(), 1080.0 - 24.0);
        assert_eq!(fit.crops["window"], Area::new(1545.0, 0.0, 270.0, 270.0));
        assert_eq!(
            GameWithWindow.fit(&view(&settings, None)).unwrap_err(),
            Reason::NoCamera
        );
    }

    #[test]
    fn with_padding_the_game_and_the_window_are_inside_the_card_and_a_square_frame_is_refused() {
        let settings = settings().for_look(crate::layouts::settings::Tuning {
            room: true,
            ..crate::layouts::settings::Tuning::of(Shape::Tall)
        });
        let camera = Camera {
            border: Area::new(0.0, 700.0, 480.0, 270.0),
            face: None,
            subtitles: None,
            cutout: false,
        };
        let fit = GameWithWindow.fit(&view(&settings, Some(camera))).unwrap();
        let game = fit.placement["game"];
        assert_eq!((game.x, game.width), (54.0, 1080.0 - 108.0));
        assert!(fit.placement["window"].x >= game.x);
        let square = settings.for_look(crate::layouts::settings::Tuning::of(Shape::Square));
        assert_eq!(
            GameWithWindow
                .fit(&view(&square, Some(camera)))
                .unwrap_err(),
            Reason::OtherShape
        );
        assert_eq!(
            GameWithInset.fit(&view(&square, Some(camera))).unwrap_err(),
            Reason::OtherShape
        );
    }

    #[test]
    fn with_the_games_own_subtitles_at_the_bottom_the_window_goes_to_the_top_corner_and_the_line_stays_whole(
    ) {
        let settings = settings();
        let camera = Camera {
            border: Area::new(0.0, 700.0, 480.0, 270.0),
            face: None,
            subtitles: Some((500.0, 1300.0)),
            cutout: false,
        };
        let fit = GameWithWindow.fit(&view(&settings, Some(camera))).unwrap();
        let (game, window) = (fit.placement["game"], fit.placement["window"]);
        assert_eq!(window.y, game.y + 24.0);
        // The line is in the crop, which is wider than the panel is tall for, so the panel is shorter.
        assert!(
            fit.crops["game"].x <= 500.0 && fit.crops["game"].right() >= 1300.0,
            "{:?}",
            fit.crops["game"]
        );
        assert!(game.height < 1380.0);
    }
}
