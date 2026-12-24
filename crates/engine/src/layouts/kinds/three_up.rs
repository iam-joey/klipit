//! Three up: three people one above the other, each in a band of their own between the title and the captions, left to right in the
//! shot as top to bottom here. For a shot in which three people are really on screen together.

use super::super::settings::Layouts;
use super::super::slot::{Fit, Layout, Reason, View, Zones};
use super::two_up::{stack_zones, stacked_fit};

pub struct ThreeUp;

const PIECES: [&str; 3] = ["top", "middle", "bottom"];

impl Layout for ThreeUp {
    fn name(&self) -> &'static str {
        "three_up"
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        stacked_fit(
            view,
            &[
                view.focus.ok_or(Reason::NoFace)?,
                view.partner.ok_or(Reason::NoFace)?,
                view.third.ok_or(Reason::NoFace)?,
            ],
            &PIECES,
        )
    }

    fn zones(&self, fits: &[&Fit], settings: &Layouts) -> Option<Zones> {
        stack_zones(fits.first()?, &PIECES, settings)
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::settings::Settings;
    use super::super::super::slot::Area;
    use super::*;

    fn settings() -> Layouts {
        Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here"))
            .unwrap()
            .layouts
    }

    #[test]
    fn three_faces_are_stacked_in_the_order_given_with_the_title_above_and_the_captions_below() {
        let settings = settings();
        let faces = [
            Area::new(200.0, 300.0, 200.0, 260.0),
            Area::new(850.0, 280.0, 220.0, 280.0),
            Area::new(1500.0, 300.0, 200.0, 260.0),
        ];
        let view = View {
            width: 1920.0,
            height: 1080.0,
            focus: Some(faces[0]),
            partner: Some(faces[1]),
            third: Some(faces[2]),
            fourth: None,
            camera: None,
            allow_zoom: false,
            settings: &settings,
        };
        let fit = ThreeUp.fit(&view).unwrap();
        let (top, middle, bottom) = (
            fit.placement["top"],
            fit.placement["middle"],
            fit.placement["bottom"],
        );
        assert!(top.bottom() < middle.y && middle.bottom() < bottom.y);
        for (piece, face) in PIECES.iter().zip(&faces) {
            assert_eq!(fit.crops[piece].holds(face), 1.0, "{piece}");
        }
        let zones = ThreeUp.zones(&[&fit], &settings).unwrap();
        assert!(zones.title.bottom() <= top.y && zones.captions.y >= bottom.bottom());
        assert!(zones.captions.bottom() <= 1920.0 - 140.0 && zones.title.y >= 60.0);
        // Without a third face it is refused.
        assert_eq!(
            ThreeUp
                .fit(&View {
                    third: None,
                    ..view
                })
                .unwrap_err(),
            Reason::NoFace
        );
    }
}
