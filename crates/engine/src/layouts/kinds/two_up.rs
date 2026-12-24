//! Two up: two people one above the other, each in a band of their own between the title and the captions. For two people who go back
//! and forth quickly, so that the picture does not have to jump between them: the one talking is on top.

use std::collections::BTreeMap;

use super::super::settings::{self, Layouts};
use super::super::slot::{
    above_and_below, canvas_height, face_crop_is_fine, face_fits, not_too_big, picture_width,
    stack_extras, Area, Fit, Layout, Reason, View, Zones, CANVAS_WIDTH,
};

pub struct TwoUp;

/// The black between the bands.
pub(super) const BAND_GAP: f64 = 12.0;
/// A face is at most this share of its cell's width (a tall narrow cell shows the shoulders too).
const FACE_WIDE: f64 = 0.5;
/// How much of a band's height a face is, and where its middle sits in the band.
const FACE_SHARE: f64 = 0.5;
const FACE_MIDDLE: f64 = 0.48;
/// The same when the pieces fill the frame, where the title and the captions are over them: the face a little smaller and higher, which leaves the low part
/// of each piece for words.
const FILL_FACE_SHARE: f64 = 0.4;
const FILL_FACE_MIDDLE: f64 = 0.42;

impl Layout for TwoUp {
    fn name(&self) -> &'static str {
        "two_up"
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        stacked_fit(
            view,
            &[
                view.focus.ok_or(Reason::NoFace)?,
                view.partner.ok_or(Reason::NoFace)?,
            ],
            &["top", "bottom"],
        )
    }

    fn zones(&self, fits: &[&Fit], settings: &Layouts) -> Option<Zones> {
        stack_zones(fits.first()?, &["top", "bottom"], settings)
    }
}

/// People one above the other, each in a band of their own: `faces` are shown top to bottom as `names`.
pub(super) fn stacked_fit(
    view: &View,
    faces: &[Area],
    names: &[&'static str],
) -> Result<Fit, Reason> {
    cells_fit(
        view,
        faces,
        names,
        &bands(&view.settings.zones, faces.len()),
    )
}

/// Each of `faces` cut out of the picture and shown in its cell of the frame (`names` are the pieces). A plan for people cut out of a wide shot
/// (`Layouts::cutout`) holds to the limits of `Layouts::several`: a face too small for its cell at the most a cut-out is enlarged is shown smaller in it, and
/// only one that would still land tiny is refused.
pub(super) fn cells_fit(
    view: &View,
    faces: &[Area],
    names: &[&'static str],
    cells: &[Area],
) -> Result<Fit, Reason> {
    let rules = &view.settings.speaker_focus;
    let several = view.settings.cutout.then_some(&view.settings.several);
    let mut crops = BTreeMap::new();
    let mut placement = BTreeMap::new();
    let mut clear = Vec::new();
    let mut enlargement: f64 = 0.0;
    for ((piece, face), cell) in names.iter().zip(faces).zip(cells) {
        let aim = if fills(&view.settings.zones) {
            (FILL_FACE_SHARE, FILL_FACE_MIDDLE)
        } else {
            (FACE_SHARE, FACE_MIDDLE)
        };
        let crop = crop_for(
            face,
            cell,
            (view.width, view.height),
            several.map(|limits| limits.max_enlargement),
            aim,
        );
        let scale = cell.width / crop.width;
        match several {
            Some(limits) => {
                face_fits(rules, &crop, face)?;
                // The crop is whole pixels, so it can be a hair past the most.
                not_too_big(limits.max_enlargement * 1.01, scale)?;
                if face.height * scale < limits.smallest_face {
                    return Err(Reason::FaceSmall {
                        landing: face.height * scale,
                    });
                }
            }
            None => face_crop_is_fine(rules, &crop, face, scale)?,
        }
        enlargement = enlargement.max(scale);
        clear.push(face.mapped(&crop, cell));
        crops.insert(*piece, crop);
        placement.insert(*piece, *cell);
    }
    Ok(Fit {
        crops,
        placement,
        enlargement,
        clear,
        zoom: 1.0,
    })
}

/// Whether the pieces fill the whole frame: the captions are over the picture (or off) and the one-person picture fills the frame too.
pub(super) fn fills(zones: &settings::Zones) -> bool {
    zones.whole_frame && !zones.windowed()
}

/// The title and the captions of pieces `shown` from the first to the last: above and below them. When they fill the frame both are over the pieces, where
/// no face is: the title over the first of `seams` (the lines between one row of people and the next, top to bottom), the captions over the last seam when
/// there are two, else in the low part of the last row, under the face there.
pub(super) fn cells_zones(shown: &Area, seams: &[f64], settings: &Layouts) -> Zones {
    let zones = &settings.zones;
    let (Some(first), Some(last), true) = (seams.first(), seams.last(), fills(zones)) else {
        return above_and_below(shown, zones);
    };
    let (side, wide) = (
        f64::from(zones.side),
        CANVAS_WIDTH - 2.0 * f64::from(zones.side),
    );
    let (title_height, captions_height) = (
        f64::from(zones.title_height),
        f64::from(zones.captions_height),
    );
    let captions_y = if seams.len() > 1 {
        last - captions_height / 2.0
    } else {
        shown.bottom() - f64::from(zones.bottom) - captions_height
    };
    Zones {
        title: Area::new(side, first - title_height / 2.0, wide, title_height),
        captions: Area::new(side, captions_y, wide, captions_height),
    }
}

/// The title above a stack of bands and the captions below it (over the seams of a stack that fills the frame).
pub(super) fn stack_zones(fit: &Fit, names: &[&str], settings: &Layouts) -> Option<Zones> {
    let placed: Vec<&Area> = names
        .iter()
        .map(|name| fit.placement.get(name))
        .collect::<Option<_>>()?;
    let (top, bottom) = (placed.first()?, placed.last()?);
    let both = Area::new(top.x, top.y, top.width, bottom.bottom() - top.y);
    let seams: Vec<f64> = placed
        .iter()
        .skip(1)
        .map(|band| band.y - BAND_GAP / 2.0)
        .collect();
    Some(cells_zones(&both, &seams, settings))
}

/// The room between the top and bottom margins that pieces may fill, as its top and its height: all of the frame (less a card's padding) when they fill it,
/// else what the title above and two lines of captions below leave.
pub(super) fn room(zones: &settings::Zones) -> (f64, f64) {
    if fills(zones) {
        let inset = f64::from(zones.inset);
        return (inset, canvas_height(zones) - 2.0 * inset);
    }
    let room = canvas_height(zones) - f64::from(zones.top) - f64::from(zones.bottom);
    (
        f64::from(zones.top) + f64::from(zones.title_height) + f64::from(zones.gap),
        room - stack_extras(zones),
    )
}

/// Where the `count` bands are on the frame: one above the other, as tall as the title above and two lines of captions below leave room for (the whole
/// frame when the pieces fill it).
fn bands(zones: &settings::Zones, count: usize) -> Vec<Area> {
    let (inset, wide) = (f64::from(zones.inset), picture_width(zones));
    let (top, room) = room(zones);
    let gaps = BAND_GAP * (count as f64 - 1.0);
    let height = ((room - gaps) / count as f64).floor();
    let first = top + (room - (count as f64 * height + gaps)) / 2.0;
    (0..count)
        .map(|at| Area::new(inset, first + at as f64 * (height + BAND_GAP), wide, height))
        .collect()
}

/// The part of the picture shown in a cell: the cell's shape, as tall as makes the face `share` of its height (its middle at `middle`) and no more than `FACE_WIDE` of its width,
/// no closer than `most` enlarges it (when given; otherwise the caller checks), centred on the face, and inside the picture.
fn crop_for(
    face: &Area,
    cell: &Area,
    (width, height): (f64, f64),
    most: Option<f64>,
    (share, middle): (f64, f64),
) -> Area {
    let shape = cell.width / cell.height;
    let mut tall = (face.height / share).max(face.width / FACE_WIDE / shape);
    if let Some(most) = most {
        tall = tall.max(cell.height / most);
    }
    if tall * shape > width {
        tall = width / shape;
    }
    tall = tall.min(height);
    // Whole even pixels: rounded up where the crop is at its closest, so that it is never a hair past the most it may be enlarged.
    let wide = if most.is_some() {
        ((tall * shape / 2.0).ceil() * 2.0).min((width / 2.0).floor() * 2.0)
    } else {
        (tall * shape / 2.0).floor() * 2.0
    };
    let tall = (wide / shape).floor().min(height);
    let (cx, cy) = face.centre();
    Area::new(
        (cx - wide / 2.0).clamp(0.0, width - wide).floor(),
        (cy - middle * tall).clamp(0.0, height - tall).floor(),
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
            third: None,
            fourth: None,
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
