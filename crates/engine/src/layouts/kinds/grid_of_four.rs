//! Grid of four: four people two by two, each in a cell of their own, left to right in the shot as top left, top right, bottom left, bottom right. With the
//! captions over the picture the four cells fill the frame; otherwise the title is above the grid and the captions under it.

use super::super::settings::{self, Layouts};
use super::super::slot::{picture_width, Area, Fit, Layout, Reason, View, Zones};
use super::two_up::{cells_fit, cells_zones, room, BAND_GAP};

pub struct GridOfFour;

const PIECES: [&str; 4] = ["one", "two", "three", "four"];

impl Layout for GridOfFour {
    fn name(&self) -> &'static str {
        "grid_of_four"
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        let faces = [view.focus, view.partner, view.third, view.fourth]
            .map(|face| face.ok_or(Reason::NoFace));
        let [a, b, c, d] = faces;
        cells_fit(
            view,
            &[a?, b?, c?, d?],
            &PIECES,
            &cells(&view.settings.zones),
        )
    }

    fn zones(&self, fits: &[&Fit], settings: &Layouts) -> Option<Zones> {
        let placed = &fits.first()?.placement;
        let (first, last) = (placed.get("one")?, placed.get("four")?);
        Some(cells_zones(
            &first.union(*last),
            &[last.y - BAND_GAP / 2.0],
            settings,
        ))
    }
}

/// The four cells, row by row.
fn cells(zones: &settings::Zones) -> Vec<Area> {
    let (inset, wide) = (f64::from(zones.inset), picture_width(zones));
    let (top, room) = room(zones);
    let height = ((room - BAND_GAP) / 2.0).floor();
    let width = ((wide - BAND_GAP) / 2.0).floor();
    let first = top + (room - (2.0 * height + BAND_GAP)) / 2.0;
    (0..4)
        .map(|at| {
            Area::new(
                if at % 2 == 0 {
                    inset
                } else {
                    inset + wide - width
                },
                first + (at / 2) as f64 * (height + BAND_GAP),
                width,
                height,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::super::settings::{Settings, Tuning};
    use super::*;
    use crate::clips::Shape;

    fn faces() -> [Area; 4] {
        [200.0, 650.0, 1100.0, 1550.0].map(|x| Area::new(x, 380.0, 110.0, 140.0))
    }

    fn view<'a>(settings: &'a Layouts, faces: [Area; 4]) -> View<'a> {
        View {
            width: 1920.0,
            height: 1080.0,
            focus: Some(faces[0]),
            partner: Some(faces[1]),
            third: Some(faces[2]),
            fourth: Some(faces[3]),
            camera: None,
            allow_zoom: false,
            settings,
        }
    }

    #[test]
    fn four_faces_are_two_by_two_each_whole_in_its_cell_with_the_title_above_and_the_captions_below(
    ) {
        let settings = Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here"))
            .unwrap()
            .layouts;
        let cut = settings.for_look(Tuning {
            cutout: true,
            ..Tuning::of(Shape::Tall)
        });
        let fit = GridOfFour.fit(&view(&cut, faces())).unwrap();
        let cells: Vec<Area> = PIECES.iter().map(|piece| fit.placement[piece]).collect();
        // Two rows of two, none over another, all on the frame.
        assert!(
            cells[0].y == cells[1].y
                && cells[2].y == cells[3].y
                && cells[0].bottom() < cells[2].y
                && cells[0].right() < cells[1].x
        );
        assert!(cells
            .iter()
            .all(|cell| cell.x >= 0.0 && cell.right() <= 1080.0 && cell.bottom() <= 1920.0));
        for (piece, face) in PIECES.iter().zip(faces()) {
            assert_eq!(fit.crops[piece].holds(&face), 1.0, "{piece}");
            // Each cell shows its own person: the face is in the middle of the crop across.
            assert!(
                (fit.crops[piece].centre().0 - face.centre().0).abs() <= 2.0,
                "{piece}"
            );
        }
        assert!(fit.enlargement <= 4.04);
        let zones = GridOfFour.zones(&[&fit], &cut).unwrap();
        assert!(zones.title.bottom() <= cells[0].y && zones.captions.y >= cells[3].bottom());
        // With the captions over the picture the grid fills the frame and the captions sit over the seam between the rows.
        let whole = settings.for_look(Tuning {
            cutout: true,
            whole: true,
            ..Tuning::of(Shape::Tall)
        });
        let fit = GridOfFour.fit(&view(&whole, faces())).unwrap();
        let (first, last) = (fit.placement["one"], fit.placement["four"]);
        assert!(
            first.y == 0.0 && last.bottom() >= 1918.0 && last.right() == 1080.0,
            "{first:?} {last:?}"
        );
        let zones = GridOfFour.zones(&[&fit], &whole).unwrap();
        assert!(
            zones.title.y < last.y
                && zones.title.bottom() > last.y
                && zones.captions.y > last.y
                && zones.captions.bottom() <= last.bottom()
        );
        assert!(
            fit.clear.iter().all(|face| !face.overlaps(&zones.title)),
            "the title is on nobody's face"
        );
        // Without a fourth face it is refused.
        assert_eq!(
            GridOfFour
                .fit(&View {
                    fourth: None,
                    ..view(&cut, faces())
                })
                .unwrap_err(),
            Reason::NoFace
        );
    }
}
