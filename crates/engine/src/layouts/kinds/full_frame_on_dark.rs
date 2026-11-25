//! Full frame on dark: the whole picture in the middle, and a darkened copy of it filling the frame above and below.
//! Where the blur layout fades the copy into the background, this one keeps it as a dim picture of the same scene, as podcast reels that
//! stack the clip over itself do. The picture is placed the way the blur layout places it; only the render draws the copy differently.

use super::super::settings::Layouts;
use super::super::slot::{
    whole_picture_fit, whole_picture_zones, Fit, Layout, Reason, View, Zones,
};

pub struct FullFrameOnDark;

impl Layout for FullFrameOnDark {
    fn name(&self) -> &'static str {
        "full_frame_on_dark"
    }

    /// Never refuses, like the blur layout it is a variant of.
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
    fn the_picture_is_placed_as_the_blur_layout_places_it_with_the_title_above_and_the_captions_below() {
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
        let fit = FullFrameOnDark.fit(&view).unwrap();
        assert_eq!(
            fit,
            super::super::full_frame_on_blur::FullFrameOnBlur
                .fit(&view)
                .unwrap()
        );
        let zones = FullFrameOnDark.zones(&[&fit], &settings).unwrap();
        assert!(zones.title.bottom() < fit.placement["picture"].y);
        assert!(zones.captions.y > fit.placement["picture"].bottom());
    }
}
