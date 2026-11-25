//! Two up: two people one above the other, each in a band of their own between the title and the captions. For two people who go back
//! and forth quickly, so that the picture does not have to jump between them: the one talking is on top.

use std::collections::BTreeMap;

use super::super::settings::{self, Layouts};
use super::super::slot::{
    above_and_below, stack_extras, Area, Fit, Layout, Reason, View, Zones, CANVAS_HEIGHT,
    CANVAS_WIDTH,
};

pub struct TwoUp;

/// The black between the two bands.
const BAND_GAP: f64 = 12.0;
/// How much of a band's height a face is, and where its middle sits in the band.
const FACE_SHARE: f64 = 0.5;
const FACE_MIDDLE: f64 = 0.48;

impl Layout for TwoUp {
    fn name(&self) -> &'static str {
        "two_up"
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        let (top, bottom) = (
            view.focus.ok_or(Reason::NoFace)?,
            view.partner.ok_or(Reason::NoFace)?,
        );
        let rules = &view.settings.speaker_focus;
        let bands = bands(&view.settings.zones);
        let mut crops = BTreeMap::new();
        let mut placement = BTreeMap::new();
        let mut clear = Vec::new();
        let mut enlargement: f64 = 0.0;
        for ((piece, face), band) in [("top", top), ("bottom", bottom)].into_iter().zip(bands) {
            let crop = crop_for(&face, &band, (view.width, view.height));
            if crop.holds(&face) < rules.face_fit {
                return Err(Reason::FaceCut);
            }
            let scale = band.width / crop.width;
            if scale > rules.max_enlargement {
                return Err(Reason::TooBig {
                    needed: scale,
                    most: rules.max_enlargement,
                });
            }
            let landing = face.height * scale;
            if landing < rules.smallest_face {
                return Err(Reason::FaceSmall { landing });
            }
            enlargement = enlargement.max(scale);
            clear.push(face.mapped(&crop, &band));
            crops.insert(piece, crop);
            placement.insert(piece, band);
        }
        Ok(Fit {
            crops,
            placement,
            enlargement,
            clear,
            zoom: 1.0,
        })
    }

    fn zones(&self, fits: &[&Fit], settings: &Layouts) -> Option<Zones> {
        let (top, bottom) = (
            fits.first()?.placement.get("top")?,
            fits.first()?.placement.get("bottom")?,
        );
        let both = Area::new(top.x, top.y, top.width, bottom.bottom() - top.y);
        Some(above_and_below(&both, &settings.zones))
    }
}

/// Where the two bands are on the frame: one above the other, as tall as the title above and two lines of captions below leave room for.
fn bands(zones: &settings::Zones) -> [Area; 2] {
    let room = CANVAS_HEIGHT - f64::from(zones.top) - f64::from(zones.bottom);
    let height = ((room - stack_extras(zones) - BAND_GAP) / 2.0).floor();
    let first = f64::from(zones.top)
        + (room - (2.0 * height + BAND_GAP + stack_extras(zones))) / 2.0
        + f64::from(zones.title_height)
        + f64::from(zones.gap);
    [
        Area::new(0.0, first, CANVAS_WIDTH, height),
        Area::new(0.0, first + height + BAND_GAP, CANVAS_WIDTH, height),
    ]
}

/// The part of the picture shown in a band: the band's shape, as tall as makes the face `FACE_SHARE` of it (no smaller than the most
/// the picture may be enlarged allows is checked by the caller), centred on the face, and inside the picture.
fn crop_for(face: &Area, band: &Area, (width, height): (f64, f64)) -> Area {
    let shape = band.width / band.height;
    let mut tall = face.height / FACE_SHARE;
    if tall * shape > width {
        tall = width / shape;
    }
    tall = tall.min(height);
    let wide = (tall * shape / 2.0).floor() * 2.0;
    let tall = (wide / shape).floor();
    let (cx, cy) = face.centre();
    Area::new(
        (cx - wide / 2.0).clamp(0.0, width - wide).floor(),
        (cy - FACE_MIDDLE * tall).clamp(0.0, height - tall).floor(),
        wide,
        tall,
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

    fn view<'a>(settings: &'a Layouts, top: Option<Area>, bottom: Option<Area>) -> View<'a> {
        View {
            width: 1920.0,
            height: 1080.0,
            focus: top,
            partner: bottom,
            camera: None,
            allow_zoom: false,
            settings,
        }
    }

    #[test]
    fn two_faces_are_stacked_with_the_title_above_and_the_captions_below() {
        let settings = settings();
        let (left, right) = (
            Area::new(500.0, 300.0, 250.0, 330.0),
            Area::new(1100.0, 280.0, 260.0, 340.0),
        );
        let fit = TwoUp
            .fit(&view(&settings, Some(right), Some(left)))
            .unwrap();
        let (top, bottom) = (fit.placement["top"], fit.placement["bottom"]);
        assert!(top.bottom() < bottom.y && (top.width, bottom.width) == (1080.0, 1080.0));
        // The one given first is on top, and each face is inside its crop, centred across.
        assert!((fit.crops["top"].centre().0 - right.centre().0).abs() <= 2.0);
        assert!((fit.crops["bottom"].centre().0 - left.centre().0).abs() <= 2.0);
        assert!(fit.crops["top"].holds(&right) == 1.0 && fit.crops["bottom"].holds(&left) == 1.0);
        let zones = TwoUp.zones(&[&fit], &settings).unwrap();
        assert!(zones.title.bottom() <= top.y && zones.captions.y >= bottom.bottom());
        assert!(zones.captions.bottom() <= 1920.0 - 140.0 && zones.title.y >= 60.0);
        assert!(TwoUp.title_clear(&fit, &settings));
        assert!(fit
            .clear
            .iter()
            .all(|face| face.y >= top.y && face.bottom() <= bottom.bottom()));
    }

    #[test]
    fn without_two_faces_or_with_one_too_small_it_is_refused() {
        let settings = settings();
        let face = Area::new(500.0, 300.0, 250.0, 330.0);
        assert_eq!(
            TwoUp.fit(&view(&settings, Some(face), None)).unwrap_err(),
            Reason::NoFace
        );
        let tiny = Area::new(1000.0, 300.0, 30.0, 40.0);
        assert!(matches!(
            TwoUp
                .fit(&view(&settings, Some(face), Some(tiny)))
                .unwrap_err(),
            Reason::FaceSmall { .. } | Reason::TooBig { .. }
        ));
    }
}
