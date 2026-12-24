//! Full frame on blur: the whole picture, with the same picture blurred behind it.
//! It can show anything, which makes it the safe fallback.

use super::super::settings::Layouts;
use super::super::slot::{
    whole_picture_fit, whole_picture_zones, Fit, Layout, Reason, View, Zones,
};

pub struct FullFrameOnBlur;

impl Layout for FullFrameOnBlur {
    fn name(&self) -> &'static str {
        "full_frame_on_blur"
    }

    /// Never refuses: this is where everything else falls back to. The picture is shown as large as the
    /// frame is wide, which for a picture smaller than the frame is a blow-up, and is reported as one.
    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        Ok(whole_picture_fit(view))
    }

    fn zones(&self, fits: &[&Fit], settings: &Layouts) -> Option<Zones> {
        whole_picture_zones(fits, settings)
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::settings::Settings;
    use super::*;

    #[test]
    fn the_whole_picture_is_in_a_stack_with_the_title_above_and_room_for_the_captions_below() {
        let settings = Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here"))
            .unwrap()
            .layouts;
        let view = View {
            width: 1920.0,
            height: 1080.0,
            focus: None,
            partner: None,
            third: None,
            fourth: None,
            camera: None,
            allow_zoom: false,
            settings: &settings,
        };
        let fit = FullFrameOnBlur.fit(&view).unwrap();
        assert_eq!(
            (
                fit.crops["picture"].width,
                fit.placement["picture"].width,
                fit.placement["picture"].height
            ),
            (1920.0, 1080.0, 607.5)
        );
        // The title (220), the picture and two lines of captions (300) are centred between the margins: the picture is above the middle.
        assert!((fit.placement["picture"].y - 576.25).abs() < 1e-9 && fit.enlargement < 1.0);
        let zones = FullFrameOnBlur.zones(&[&fit], &settings).unwrap();
        assert!(zones.title.bottom() < 576.25 && zones.captions.y > 576.25 + 607.5);
        assert!(zones.captions.bottom() <= 1920.0 - 140.0);
        // A picture as tall as the frame is made smaller so that the captions still have the canvas below it.
        let tall = FullFrameOnBlur
            .fit(&View {
                width: 1080.0,
                height: 1920.0,
                ..view
            })
            .unwrap();
        let shown = tall.placement["picture"];
        let zones = FullFrameOnBlur.zones(&[&tall], &settings).unwrap();
        assert!(shown.height < 1920.0 && zones.captions.y >= shown.bottom());
        assert!(zones.captions.bottom() <= 1920.0 - 140.0 && zones.title.y >= 60.0);
    }
}
