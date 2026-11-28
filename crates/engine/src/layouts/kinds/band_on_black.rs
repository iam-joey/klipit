//! Band on black: the wide picture in a band in the middle of a black frame, with the title above it.

use super::super::settings::Layouts;
use super::super::slot::{
    whole_picture_fit, whole_picture_zones, Fit, Layout, Reason, View, Zones,
};

pub struct BandOnBlack;

impl Layout for BandOnBlack {
    fn name(&self) -> &'static str {
        "band_on_black"
    }

    fn frames_groups(&self) -> bool {
        true
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        let most = view.settings.band_on_black.max_enlargement;
        let fit = whole_picture_fit(view);
        if fit.enlargement > most {
            return Err(Reason::TooBig {
                needed: fit.enlargement,
                most,
            });
        }
        Ok(fit)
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
    fn the_band_is_the_whole_picture_and_a_picture_too_small_for_it_is_refused() {
        let settings = Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here"))
            .unwrap()
            .layouts;
        let view = |width, height| View {
            width,
            height,
            focus: None,
            partner: None,
            third: None,
            fourth: None,
            camera: None,
            allow_zoom: false,
            settings: &settings,
        };
        let fit = BandOnBlack.fit(&view(1920.0, 1080.0)).unwrap();
        assert_eq!(fit.placement["picture"].height, 607.5);
        assert!(matches!(
            BandOnBlack.fit(&view(320.0, 180.0)).unwrap_err(),
            Reason::TooBig { .. }
        ));
        let zones = BandOnBlack.zones(&[&fit], &settings).unwrap();
        assert!(zones.title.bottom() <= fit.placement["picture"].y);
    }
}
