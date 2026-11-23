//! Speaker focus: a full-screen crop on whoever is talking.

use std::collections::BTreeMap;

use super::super::settings::Layouts;
use super::super::slot::{Area, Fit, Layout, Reason, View, Zones, CANVAS_HEIGHT, CANVAS_WIDTH};

pub struct SpeakerFocus;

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
        let focus = view.focus.ok_or(Reason::NoFace)?;
        // The tallest 9 : 16 crop the picture has, with an even width.
        let height = view.height.min(view.width * CANVAS_HEIGHT / CANVAS_WIDTH).floor();
        let width = ((height * CANVAS_WIDTH / CANVAS_HEIGHT) / 2.0).floor() * 2.0;
        if width < 2.0 {
            return Err(Reason::TooSmall);
        }
        let enlargement = CANVAS_WIDTH / width;
        if enlargement > rules.max_enlargement {
            return Err(Reason::TooBig { needed: enlargement, most: rules.max_enlargement });
        }
        let (cx, cy) = focus.centre();
        let crop = Area::new((cx - width / 2.0).clamp(0.0, view.width - width).floor(), (cy - FACE_HEIGHT_IN_CROP * height).clamp(0.0, view.height - height).floor(), width, height);
        if crop.holds(&focus) < rules.face_fit {
            return Err(Reason::FaceCut);
        }
        let frame = Area::new(0.0, 0.0, CANVAS_WIDTH, CANVAS_HEIGHT);
        let mut clear = vec![focus.mapped(&crop, &frame)];
        // With room to zoom, the face is also shown larger, still where it was in the crop.
        let mut zoom = 1.0;
        if view.allow_zoom {
            zoom = largest_zoom(&crop, &focus, rules.jump_zoom.min(rules.max_enlargement / enlargement), rules.face_fit, (view.width, view.height));
            if zoom > 1.0 {
                let closer = zoomed(&crop, &focus, zoom, (view.width, view.height));
                clear.push(focus.mapped(&closer, &frame));
            }
        }
        Ok(Fit { crops: BTreeMap::from([("picture", crop), ("focus", focus)]), placement: BTreeMap::from([("picture", frame)]), enlargement, clear, zoom })
    }

    fn zones(&self, fits: &[&Fit], settings: &Layouts) -> Option<Zones> {
        let zones = &settings.zones;
        let (side, wide) = (f64::from(zones.side), CANVAS_WIDTH - 2.0 * f64::from(zones.side));
        let lowest = fits.iter().flat_map(|fit| fit.clear.iter()).map(Area::bottom).fold(0.0, f64::max);
        let title = Area::new(side, lowest + f64::from(zones.gap), wide, f64::from(zones.title_height));
        let captions = Area::new(side, title.bottom() + f64::from(zones.gap), wide, f64::from(zones.captions_height));
        (captions.bottom() <= CANVAS_HEIGHT - f64::from(zones.bottom)).then_some(Zones { title, captions })
    }
}

/// `crop` zoomed in by `zoom`: smaller by that much, with `focus` keeping its place inside it.
pub fn zoomed(crop: &Area, focus: &Area, zoom: f64, (width, height): (f64, f64)) -> Area {
    let (cx, cy) = focus.centre();
    let (inside_x, inside_y) = ((cx - crop.x) / crop.width, (cy - crop.y) / crop.height);
    let (w, h) = (crop.width / zoom, crop.height / zoom);
    Area::new((cx - inside_x * w).clamp(0.0, width - w), (cy - inside_y * h).clamp(0.0, height - h), w, h)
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
        Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here")).unwrap().layouts
    }

    fn view<'a>(settings: &'a Layouts, width: f64, height: f64, focus: Option<Area>) -> View<'a> {
        View { width, height, focus, camera: None, allow_zoom: true, settings }
    }

    #[test]
    fn a_full_height_crop_is_centred_on_the_face_and_zooms_a_little_for_jump_cuts() {
        let settings = settings();
        let face = Area::new(1200.0, 200.0, 250.0, 330.0);
        let fit = SpeakerFocus.fit(&view(&settings, 1920.0, 1080.0, Some(face))).unwrap();
        let crop = fit.crops["picture"];
        assert_eq!((crop.width, crop.height, crop.y), (606.0, 1080.0, 0.0));
        assert!((crop.centre().0 - face.centre().0).abs() <= 1.0);
        assert!((fit.enlargement - 1080.0 / 606.0).abs() < 1e-9);
        assert!((fit.zoom - 1.12).abs() < 1e-9);
        assert_eq!(fit.clear.len(), 2, "the face as it is and as it is when zoomed");
        let none = SpeakerFocus.fit(&View { allow_zoom: false, ..view(&settings, 1920.0, 1080.0, Some(face)) }).unwrap();
        assert_eq!((none.zoom, none.clear.len()), (1.0, 1));
    }

    #[test]
    fn a_crop_stays_inside_the_picture_and_a_face_it_cuts_is_refused() {
        let settings = settings();
        let near_edge = SpeakerFocus.fit(&view(&settings, 1920.0, 1080.0, Some(Area::new(1750.0, 200.0, 150.0, 200.0)))).unwrap();
        assert_eq!(near_edge.crops["picture"].right(), 1920.0);
        // A face as wide as the whole crop cannot fit in it.
        let huge = view(&settings, 1920.0, 1080.0, Some(Area::new(700.0, 100.0, 900.0, 700.0)));
        assert_eq!(SpeakerFocus.fit(&huge).unwrap_err(), Reason::FaceCut);
        assert_eq!(SpeakerFocus.fit(&view(&settings, 1920.0, 1080.0, None)).unwrap_err(), Reason::NoFace);
    }

    #[test]
    fn a_crop_is_never_blown_up_past_the_limit() {
        let settings = settings();
        // 720 p: the crop is 404 wide and would be shown at 2.67 times, over the 2.5 allowed.
        let small = view(&settings, 1280.0, 720.0, Some(Area::new(800.0, 100.0, 150.0, 200.0)));
        match SpeakerFocus.fit(&small).unwrap_err() {
            Reason::TooBig { needed, most } => assert!(needed > most && most == 2.5),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_zoom_never_goes_past_the_limit_and_leaves_the_face_in_the_crop() {
        let settings = settings();
        // 1.78 times, zoomed 1.12 times, is 2.0. With only 1.9 allowed there is room for 1.067.
        let mut tight = settings.clone();
        tight.speaker_focus.max_enlargement = 1.9;
        let fit = SpeakerFocus.fit(&view(&tight, 1920.0, 1080.0, Some(Area::new(1200.0, 200.0, 250.0, 330.0)))).unwrap();
        assert!(fit.enlargement * fit.zoom <= 1.9 + 1e-9 && fit.zoom > 1.0 && fit.zoom < 1.12, "{}", fit.zoom);
    }

    #[test]
    fn the_title_and_captions_sit_below_the_lowest_face_or_there_is_no_room() {
        let settings = settings();
        let fit = SpeakerFocus.fit(&view(&settings, 1920.0, 1080.0, Some(Area::new(1200.0, 200.0, 250.0, 330.0)))).unwrap();
        let zones = SpeakerFocus.zones(&[&fit], &settings).unwrap();
        let lowest = fit.clear.iter().map(Area::bottom).fold(0.0, f64::max);
        assert!(zones.title.y > lowest && zones.captions.y >= zones.title.bottom() && zones.captions.bottom() <= 1920.0 - 140.0);
        // A face so low on the picture that nothing fits under it.
        let low = SpeakerFocus.fit(&view(&settings, 1920.0, 1080.0, Some(Area::new(1200.0, 560.0, 250.0, 330.0)))).unwrap();
        assert_eq!(SpeakerFocus.zones(&[&low], &settings), None);
    }
}
