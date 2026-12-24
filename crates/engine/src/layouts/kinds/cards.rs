//! The two card layouts of the Style Studio's templates: the whole picture in a window of a card, on a page of the card's own colour.
//!
//! * `post_card`: a social post. The window is under the avatar row and the post's text, with a quiet row of icons below it.
//! * `news_card`: breaking news. A banner and a headline block above the window, and a ticker along the bottom of the frame.
//!
//! The captions program draws the card itself (`packages/captions/src/template.ts`): the page, the card, its texts and a hole where the
//! window is, so that the picture shows through. It finds everything it needs in the clip file: the window is the placement of the
//! picture, the headline and avatar row are the title zone, the captions go in the captions zone. Where the card, the banner and the ticker
//! sit is worked out from those, with the measures below, which each layout writes into the clip file (`measures`) for the program to read. The window is as large as fits, in the
//! picture's own proportions, so that nothing is stretched, and the card is as high as its window makes it.

use std::collections::BTreeMap;

use super::super::settings::Layouts;
use super::super::slot::{
    made_for, Area, Fit, Layout, Reason, View, Zones, CANVAS_HEIGHT, CANVAS_WIDTH,
};
use crate::clips::Shape;

/// Instagram covers the top and the bottom of the frame with its own marks: nothing of a card goes there.
const SAFE_TOP: f64 = 120.0;
const SAFE_BOTTOM: f64 = 330.0;
/// The room the captions have, below the card.
const CAPTIONS: f64 = 300.0;
/// The side margins of a card (the card's width is the rest), and the room round what is inside it.
const SIDE: f64 = 54.0;
const WIDE: f64 = CANVAS_WIDTH - 2.0 * SIDE;
const PAD: f64 = 44.0;
const GAP: f64 = 28.0;
/// A post: the avatar row, the room for the text (two lines; a longer text is set smaller), the row of icons under the window.
const AVATAR: f64 = 104.0;
const TEXT: f64 = 130.0;
const ICONS: f64 = 40.0;
/// A news card: the banner, the room for the headline (two lines), the gap between them and the window.
const BANNER: f64 = 84.0;
const NEWS_GAP: f64 = 22.0;
const HEADLINE: f64 = 170.0;
const TICKER: f64 = 66.0;
/// How round the window of a post card is (`news_card`'s is square). The captions program draws the page with this hole, from the clip file.
const POST_WINDOW_RADIUS: u32 = 30;
/// The tallest a window is: a picture taller than wide gets a narrower window, not a taller one.
const WINDOW_TALLEST: f64 = 600.0;

/// The window for the picture in a space `wide` across: as wide as it can be and as high as the picture's proportions say, whole pixels
/// (even, so that the video is scaled to it with no half pixel).
fn window(view: &View, wide: f64) -> (Area, f64, f64) {
    let picture = view
        .focus
        .unwrap_or_else(|| Area::new(0.0, 0.0, view.width, view.height));
    let height = (wide * picture.height / picture.width).min(WINDOW_TALLEST);
    let (w, h) = (
        (height * picture.width / picture.height / 2.0).round() * 2.0,
        (height / 2.0).round() * 2.0,
    );
    (picture, w, h)
}

fn fit(picture: Area, shown: Area) -> Fit {
    Fit {
        crops: BTreeMap::from([("picture", picture)]),
        placement: BTreeMap::from([("picture", shown)]),
        enlargement: shown.width / picture.width,
        clear: Vec::new(),
        zoom: 1.0,
    }
}

/// The captions' room: `CAPTIONS` high, in the middle of what is left between `above` and `below`.
fn captions_between(above: f64, below: f64) -> Area {
    let room = (below - above).max(CAPTIONS);
    Area::new(
        60.0,
        above + (room - CAPTIONS) / 2.0,
        CANVAS_WIDTH - 120.0,
        CAPTIONS,
    )
}

/// A social post card.
pub struct PostCard;

impl Layout for PostCard {
    fn name(&self) -> &'static str {
        "post_card"
    }

    /// A card is not one a person picks as a layout: it comes with a template.
    fn listed(&self) -> bool {
        false
    }

    /// The card's places are numbers on the 1080 x 1920 frame.
    fn shapes(&self) -> &'static [Shape] {
        &[Shape::Tall]
    }

    fn window_radius(&self) -> Option<u32> {
        Some(POST_WINDOW_RADIUS)
    }

    fn measures(&self) -> Option<BTreeMap<&'static str, f64>> {
        Some(BTreeMap::from([
            ("pad", PAD),
            ("gap", GAP),
            ("avatar", AVATAR),
            ("icons", ICONS),
        ]))
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        made_for(self, &view.settings.zones)?;
        let (picture, w, h) = window(view, WIDE - 2.0 * PAD);
        let height = PAD + AVATAR + GAP + TEXT + GAP + h + GAP + ICONS + PAD;
        // In the middle of what is between the top safe line and the captions.
        let (top, bottom) = (SAFE_TOP + 30.0, CANVAS_HEIGHT - SAFE_BOTTOM - CAPTIONS);
        let card = (top + (bottom - top - height) / 2.0).max(top).floor();
        let y = card + PAD + AVATAR + GAP + TEXT + GAP;
        Ok(fit(
            picture,
            Area::new(SIDE + PAD + (WIDE - 2.0 * PAD - w) / 2.0, y, w, h),
        ))
    }

    /// The title zone is the avatar row and the post's text; the captions are below the card.
    fn zones(&self, fits: &[&Fit], _: &Layouts) -> Option<Zones> {
        let window = fits.first()?.placement["picture"];
        let top = window.y - GAP - TEXT - GAP - AVATAR;
        Some(Zones {
            title: Area::new(SIDE + PAD, top, WIDE - 2.0 * PAD, AVATAR + GAP + TEXT),
            captions: captions_between(
                window.bottom() + GAP + ICONS + PAD,
                CANVAS_HEIGHT - SAFE_BOTTOM,
            ),
        })
    }
}

/// A breaking-news card.
pub struct NewsCard;

impl Layout for NewsCard {
    fn name(&self) -> &'static str {
        "news_card"
    }

    fn listed(&self) -> bool {
        false
    }

    fn shapes(&self) -> &'static [Shape] {
        &[Shape::Tall]
    }

    fn window_radius(&self) -> Option<u32> {
        Some(0)
    }

    fn measures(&self) -> Option<BTreeMap<&'static str, f64>> {
        Some(BTreeMap::from([
            ("banner", BANNER),
            ("news_gap", NEWS_GAP),
            ("ticker", TICKER),
            ("safe_bottom", SAFE_BOTTOM),
        ]))
    }

    fn fit(&self, view: &View) -> Result<Fit, Reason> {
        made_for(self, &view.settings.zones)?;
        let (picture, w, h) = window(view, WIDE);
        let y = SAFE_TOP + 10.0 + BANNER + NEWS_GAP + HEADLINE + NEWS_GAP;
        Ok(fit(picture, Area::new(SIDE + (WIDE - w) / 2.0, y, w, h)))
    }

    /// The title zone is the headline block; the captions are between the window and the ticker.
    fn zones(&self, fits: &[&Fit], _: &Layouts) -> Option<Zones> {
        let window = fits.first()?.placement["picture"];
        Some(Zones {
            title: Area::new(SIDE, window.y - NEWS_GAP - HEADLINE, WIDE, HEADLINE),
            captions: captions_between(window.bottom(), CANVAS_HEIGHT - SAFE_BOTTOM - TICKER),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::settings::Settings;
    use super::*;

    fn view(settings: &Layouts, width: f64, height: f64) -> View<'_> {
        View {
            width,
            height,
            focus: None,
            partner: None,
            third: None,
            fourth: None,
            camera: None,
            allow_zoom: false,
            settings,
        }
    }

    fn settings() -> Layouts {
        Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here"))
            .unwrap()
            .layouts
    }

    #[test]
    fn a_card_is_for_the_9_16_frame_only_and_says_so_on_the_others() {
        let settings = settings();
        for card in [&PostCard as &dyn Layout, &NewsCard] {
            assert_eq!(card.shapes(), [Shape::Tall]);
            let tuned = settings.for_look(crate::layouts::settings::Tuning::of(Shape::Square));
            assert_eq!(
                card.fit(&view(&tuned, 1920.0, 1080.0)).unwrap_err(),
                Reason::OtherShape
            );
            assert!(card.fit(&view(&settings, 1920.0, 1080.0)).is_ok());
        }
    }

    #[test]
    fn a_post_window_keeps_the_pictures_proportions_and_the_card_stays_inside_the_safe_lines() {
        let settings = settings();
        for (width, height) in [(1920.0, 1080.0), (1280.0, 960.0), (1080.0, 1920.0)] {
            let fit = PostCard.fit(&view(&settings, width, height)).unwrap();
            let shown = fit.placement["picture"];
            // Whole even pixels, in the picture's proportions (to the pixel), no wider than the card has room for and no taller than allowed.
            assert_eq!(shown.width % 2.0, 0.0);
            assert!(
                (shown.width / shown.height - width / height).abs() < 0.01,
                "{shown:?}"
            );
            assert!(
                shown.width <= WIDE - 2.0 * PAD && shown.height <= WINDOW_TALLEST,
                "{shown:?}"
            );
            if width == 1920.0 {
                assert_eq!((shown.width, shown.height), (884.0, 498.0));
            }
            let zones = PostCard.zones(&[&fit], &settings).unwrap();
            // The card (its padding above the avatar to the padding under the icons) is between the safe lines, and the captions are under it.
            assert!(zones.title.y - PAD >= SAFE_TOP, "{zones:?}");
            let card_bottom = shown.bottom() + GAP + ICONS + PAD;
            assert!(
                card_bottom <= zones.captions.y
                    && zones.captions.bottom() <= CANVAS_HEIGHT - SAFE_BOTTOM + 1.0,
                "{zones:?}"
            );
            assert!(zones.title.bottom() + GAP == shown.y);
        }
    }

    #[test]
    fn a_news_card_has_the_headline_above_the_window_and_the_captions_between_it_and_the_ticker() {
        let settings = settings();
        let fit = NewsCard.fit(&view(&settings, 1920.0, 1080.0)).unwrap();
        let shown = fit.placement["picture"];
        assert_eq!((shown.width, shown.height), (972.0, 546.0));
        let zones = NewsCard.zones(&[&fit], &settings).unwrap();
        assert!(zones.title.y - NEWS_GAP - BANNER >= SAFE_TOP);
        assert!(
            zones.captions.y >= shown.bottom()
                && zones.captions.bottom() <= CANVAS_HEIGHT - SAFE_BOTTOM - TICKER
        );
    }

    #[test]
    fn the_cards_are_layouts_the_engine_knows_that_a_person_does_not_pick() {
        for name in ["post_card", "news_card"] {
            let layout = crate::layouts::slot::find(name).unwrap();
            assert!(!layout.listed() && !layout.frames_groups() && !layout.follows_person());
        }
    }
}
