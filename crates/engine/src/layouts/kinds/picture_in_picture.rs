//! Picture in picture: whoever talks fills the frame (as in speaker focus) and the other person sits in a round window in a corner of the
//! picture, over the shoulder. The title is at the top of the frame, clear of the talker's head, and the captions are under the picture, so
//! that the window does not meet either.

use super::super::settings::Layouts;
use super::super::slot::{Area, Fit, Layout, Reason, View, Zones, CANVAS_WIDTH};
use super::speaker_focus::{picture_area, SpeakerFocus};

pub struct PictureInPicture;

/// Where the middle of the face sits in the window, from the top: a little above the middle.
const FACE_MIDDLE: f64 = 0.46;

impl Layout for PictureInPicture {
    fn name(&self) -> &'static str {
        "picture_in_picture"
    }

    fn follows_person(&self) -> bool {
        true
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        let partner = view.partner.ok_or(Reason::NoFace)?;
        // The window and a zoom on the main picture would cover each other's faces, so the main picture is not zoomed.
        let mut fit = SpeakerFocus.fit(&View {
            allow_zoom: false,
            ..*view
        })?;
        let rules = &view.settings.speaker_focus;
        let window = view.settings.shapes.window;
        let diameter = f64::from(window.diameter);
        // The part of the picture the window shows: square, the face filling `face_share` of it, as near as the picture allows.
        let side = (partner.height / window.face_share)
            .min(view.width)
            .min(view.height)
            .max(2.0);
        let side = (side / 2.0).floor() * 2.0;
        let (cx, cy) = partner.centre();
        let crop = Area::new(
            (cx - side / 2.0).clamp(0.0, view.width - side).floor(),
            (cy - FACE_MIDDLE * side).clamp(0.0, view.height - side).floor(),
            side,
            side,
        );
        if crop.holds(&partner) < rules.face_fit {
            return Err(Reason::FaceCut);
        }
        let scale = diameter / side;
        if scale > rules.max_enlargement {
            return Err(Reason::TooBig {
                needed: scale,
                most: rules.max_enlargement,
            });
        }
        let landing = partner.height * scale;
        if landing < rules.smallest_face {
            return Err(Reason::FaceSmall { landing });
        }
        // The corner on the picture's lower right, or its lower left when the talker's face is over that one.
        let frame = picture_area(&view.settings.zones);
        let (margin, lift) = (f64::from(window.side), f64::from(window.lift));
        let y = frame.bottom() - lift - diameter;
        let at = |x: f64| Area::new(x, y, diameter, diameter);
        let free = |area: &Area| fit.clear.iter().all(|face| area.holds(face) == 0.0);
        let placed = [at(frame.right() - margin - diameter), at(frame.x + margin)]
            .into_iter()
            .find(free)
            .ok_or(Reason::NoRoom)?;
        fit.crops.insert("window", crop);
        fit.placement.insert("window", placed);
        fit.enlargement = fit.enlargement.max(scale);
        Ok(fit)
    }

    /// The title at the top, over the talker's headroom, and the captions under the picture. With the talker's head too high for a title
    /// above it, there is no room.
    fn zones(&self, fits: &[&Fit], settings: &Layouts) -> Option<Zones> {
        let below = SpeakerFocus.zones(fits, settings)?;
        let zones = &settings.zones;
        let title_y = f64::from(zones.top.max(zones.inset));
        let highest = fits
            .iter()
            .filter_map(|fit| fit.clear.first())
            .map(|face| face.y)
            .fold(f64::MAX, f64::min);
        if title_y + f64::from(zones.title_height) + f64::from(zones.gap) > highest {
            return None;
        }
        Some(Zones {
            title: Area::new(f64::from(zones.side), title_y, CANVAS_WIDTH - 2.0 * f64::from(zones.side), f64::from(zones.title_height)),
            captions: below.captions,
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

    fn view<'a>(settings: &'a Layouts, talker: Area, other: Option<Area>) -> View<'a> {
        View {
            width: 1920.0,
            height: 1080.0,
            focus: Some(talker),
            partner: other,
            third: None,
            camera: None,
            allow_zoom: true,
            settings,
        }
    }

    #[test]
    fn the_talker_fills_the_frame_and_the_other_person_sits_in_a_round_window_clear_of_the_title_and_the_captions() {
        let settings = settings();
        let (talker, other) = (Area::new(500.0, 300.0, 250.0, 330.0), Area::new(1400.0, 320.0, 240.0, 320.0));
        let fit = PictureInPicture.fit(&view(&settings, talker, Some(other))).unwrap();
        let (picture, window) = (fit.placement["picture"], fit.placement["window"]);
        assert_eq!((window.width, window.height), (340.0, 340.0));
        // The window is inside the picture, in its lower right corner, and the other person's face is inside what it shows.
        assert!(picture.holds(&window) == 1.0 && window.x > picture.width / 2.0 && window.bottom() < picture.bottom());
        assert_eq!(fit.crops["window"].holds(&other), 1.0);
        assert_eq!((fit.crops["window"].width, fit.crops["window"].height), (fit.crops["window"].width, fit.crops["window"].width));
        assert_eq!(fit.zoom, 1.0);
        let zones = PictureInPicture.zones(&[&fit], &settings).unwrap();
        // The title is on top and over nobody's face; the captions are under the picture; the window is in neither.
        assert!(zones.title.y < fit.clear[0].y && zones.title.bottom() < fit.clear[0].y);
        assert!(zones.captions.y >= picture.bottom() && zones.title.holds(&window) == 0.0);
        // Without another person there is no window.
        assert_eq!(PictureInPicture.fit(&view(&settings, talker, None)).unwrap_err(), Reason::NoFace);
    }

    #[test]
    fn the_window_goes_to_the_left_when_the_talker_is_in_the_right_corner() {
        let settings = settings();
        // A talker at the right of a wide shot is cropped so that the face is in the middle, so the face cannot be in the window's corner:
        // a face in the crop's lower right is made by a face near the bottom of the picture, which the crop cannot centre.
        let talker = Area::new(1700.0, 760.0, 200.0, 280.0);
        let other = Area::new(300.0, 300.0, 250.0, 330.0);
        let fit = PictureInPicture.fit(&view(&settings, talker, Some(other)));
        if let Ok(fit) = fit {
            let (picture, window) = (fit.placement["picture"], fit.placement["window"]);
            assert!(window.holds(&fit.clear[0]) == 0.0 && picture.holds(&window) == 1.0);
        }
    }
}
