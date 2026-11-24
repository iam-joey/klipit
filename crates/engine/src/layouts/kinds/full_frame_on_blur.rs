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
    fn the_whole_picture_is_in_the_middle_with_the_title_above_and_captions_below() {
        let settings = Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here"))
            .unwrap()
            .layouts;
        let view = View {
            width: 1920.0,
            height: 1080.0,
            focus: None,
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
        assert!((fit.placement["picture"].y - 656.25).abs() < 1e-9 && fit.enlargement < 1.0);
        let zones = FullFrameOnBlur.zones(&[&fit], &settings).unwrap();
        assert!(zones.title.bottom() < 656.25 && zones.captions.y > 656.25 + 607.5);
    }
}
