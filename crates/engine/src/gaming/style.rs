//! How a gaming clip is styled: the preset that fits it, and its title.

use super::title;
use crate::clips::ClipFile;
use crate::recipes::Customise;

/// The preset to give `clip` when `name` was asked for, and what is the clip's own in it (its title and the emoji after it). A stream
/// with no camera has no camera layout to put on, so a clip planned without one gets the preset that keeps the layout it has.
pub fn for_clip(name: &'static str, clip: &ClipFile) -> (&'static str, Customise) {
    let without_camera = !clip.parts.is_empty()
        && clip
            .parts
            .iter()
            .all(|part| part.layout == "full_frame_on_dark");
    let name = if without_camera && name != "gaming_nocam" {
        "gaming_nocam"
    } else {
        name
    };
    let hook = clip.hook.lines.join(" ");
    let custom = match title::parse(&hook) {
        Some(found) => Customise {
            title: Some(found.text),
            emoji: found.sticker.map(str::to_string),
            ..Customise::default()
        },
        // A title in another script than Latin is not drawn: the model is asked for Roman letters, and when it did not write them the
        // reason it gave for the pick says the same thing in English.
        None => {
            let reason = clip
                .scorecard
                .as_ref()
                .map(|card| card.reason.clone())
                .unwrap_or_default();
            match title::parse(&reason) {
                Some(found) => Customise {
                    title: Some(found.text),
                    ..Customise::default()
                },
                None => Customise {
                    title: Some("Wait for the reaction".to_string()),
                    ..Customise::default()
                },
            }
        }
    };
    (name, custom)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;

    #[test]
    fn the_title_comes_from_the_hook_with_its_emoji_as_a_sticker() {
        let mut clip = made();
        clip.hook.lines = vec!["Speed screams at the ending 😭".into()];
        let (name, custom) = for_clip("gaming_seam", &clip);
        assert_eq!(name, "gaming_seam");
        assert_eq!(custom.title.as_deref(), Some("Speed screams at the ending"));
        assert_eq!(custom.emoji.as_deref(), Some("crying"));
    }

    #[test]
    fn a_devanagari_hook_is_never_drawn() {
        let mut clip = made();
        clip.hook.lines = vec!["कैरी भागा 😭".into()];
        let (_, custom) = for_clip("gaming_seam", &clip);
        assert!(!title::has_other_script(custom.title.as_deref().unwrap()));
    }

    #[test]
    fn a_clip_planned_with_no_camera_gets_the_preset_that_keeps_its_layout() {
        let mut clip = made();
        for part in &mut clip.parts {
            part.layout = "full_frame_on_dark".into();
        }
        assert_eq!(for_clip("gaming_seam", &clip).0, "gaming_nocam");
        assert_eq!(for_clip("gaming_inset", &clip).0, "gaming_nocam");
    }
}
