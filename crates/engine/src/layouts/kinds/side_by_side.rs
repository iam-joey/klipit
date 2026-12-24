//! Side by side: two people in two tall crops next to each other, in a band across the middle of the frame, left and right as they sit in the shot. The
//! title has the room above the band and the captions the room under it.

use super::super::settings::{self, Layouts};
use super::super::slot::{picture_width, Area, Fit, Layout, Reason, View, Zones};
use super::two_up::{cells_fit, cells_zones, room, BAND_GAP};

pub struct SideBySide;

const PIECES: [&str; 2] = ["left", "right"];
/// How tall the band is at most, as a share of the frame's height: half of it, which makes each crop about 9:16 on the tall frame.
const BAND_SHARE: f64 = 0.5;

impl Layout for SideBySide {
    fn name(&self) -> &'static str {
        "side_by_side"
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        cells_fit(
            view,
            &[
                view.focus.ok_or(Reason::NoFace)?,
                view.partner.ok_or(Reason::NoFace)?,
            ],
            &PIECES,
            &cells(&view.settings.zones),
        )
    }

    fn zones(&self, fits: &[&Fit], settings: &Layouts) -> Option<Zones> {
        let (left, right) = (
            fits.first()?.placement.get("left")?,
            fits.first()?.placement.get("right")?,
        );
        let both = left.union(*right);
        // The band never fills the frame: the title has the room above it and the captions the room under it.
        Some(cells_zones(&both, &[], settings))
    }
}

/// The two cells: side by side in the middle of the room the frame leaves.
fn cells(zones: &settings::Zones) -> Vec<Area> {
    let (inset, wide) = (f64::from(zones.inset), picture_width(zones));
    let (top, room) = room(zones);
    let height = room
        .min(f64::from(zones.canvas_height) * BAND_SHARE)
        .floor();
    let width = ((wide - BAND_GAP) / 2.0).floor();
    let y = (top + (room - height) / 2.0).floor();
    vec![
        Area::new(inset, y, width, height),
        Area::new(inset + wide - width, y, width, height),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::super::settings::{Settings, Tuning};
    use super::*;
    use crate::clips::Shape;

    #[test]
    fn two_people_are_side_by_side_in_a_band_with_room_above_and_below_and_small_faces_are_enlarged_as_far_as_cut_outs_go(
    ) {
        let settings = Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here"))
            .unwrap()
            .layouts;
        let view = |settings, left, right| View {
            width: 1920.0,
            height: 1080.0,
            focus: Some(left),
            partner: Some(right),
            third: None,
            fourth: None,
            camera: None,
            allow_zoom: false,
            settings,
        };
        let (left, right) = (
            Area::new(500.0, 300.0, 250.0, 330.0),
            Area::new(1100.0, 280.0, 260.0, 340.0),
        );
        let fit = SideBySide.fit(&view(&settings, left, right)).unwrap();
        let (a, b) = (fit.placement["left"], fit.placement["right"]);
        assert!(
            a.right() < b.x && a.y == b.y && a.height == 960.0 && b.right() == 1080.0,
            "{a:?} {b:?}"
        );
        assert!(fit.crops["left"].holds(&left) == 1.0 && fit.crops["right"].holds(&right) == 1.0);
        let zones = SideBySide.zones(&[&fit], &settings).unwrap();
        assert!(
            zones.title.bottom() <= a.y
                && zones.captions.y >= a.bottom()
                && zones.captions.bottom() <= 1920.0
        );
        // Faces of a wide shot (60 pixels) are refused at the usual limits, and cut out at the limits of a cut-out: enlarged four times at most, the faces whole.
        let (small_left, small_right) = (
            Area::new(600.0, 400.0, 46.0, 60.0),
            Area::new(1250.0, 410.0, 46.0, 60.0),
        );
        assert!(SideBySide
            .fit(&view(&settings, small_left, small_right))
            .is_err());
        let cut = settings.for_look(Tuning {
            cutout: true,
            ..Tuning::of(Shape::Tall)
        });
        let fit = SideBySide
            .fit(&view(&cut, small_left, small_right))
            .unwrap();
        assert!(
            fit.enlargement <= 4.04 && fit.enlargement > 3.9,
            "{}",
            fit.enlargement
        );
        assert!(fit.crops["left"].holds(&small_left) == 1.0 && fit.clear[0].height >= 230.0);
        // A face that would land tiny even so is refused.
        let tiny = Area::new(600.0, 400.0, 12.0, 16.0);
        assert!(matches!(
            SideBySide.fit(&view(&cut, tiny, small_right)).unwrap_err(),
            Reason::FaceSmall { .. }
        ));
    }
}
