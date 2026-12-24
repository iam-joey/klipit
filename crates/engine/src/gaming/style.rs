//! How a gaming clip is styled: the preset that fits it, and its title.

use super::title;
use crate::clips::ClipFile;
use crate::recipes::Customise;

/// The preset to give `clip` when `name` was asked for, and what is the clip's own in it (its title and the emoji after it). A stream
/// with no camera has no camera layout to put on, so a clip planned without one gets the preset that keeps the layout it has.
pub fn for_clip(name: &'static str, clip: &ClipFile) -> (&'static str, Customise) {
    // (The whole picture on dark is how a stream with no camera is planned; on blur is how it was planned before gaming had frames of its own.)
    let without_camera = !clip.parts.is_empty()
        && clip.parts.iter().all(|part| {
            matches!(
                part.layout.as_str(),
                "full_frame_on_dark" | "full_frame_on_blur"
            )
        });
    let name = if without_camera { "gaming_nocam" } else { name };
    let hook = clip.hook.lines.join(" ");
    let custom = match title::parse(&hook) {
        Some(found) => Customise {
            title: Some(found.text),
            emoji: found.sticker.map(str::to_string),
            ..Customise::default()
        },
        // A title in another script than Latin is not drawn (the title box has no font for it, and the model is asked for Roman letters), and
        // nothing is made up in its place: the clip has no title.
        None => Customise {
            untitled: true,
            ..Customise::default()
        },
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
    fn a_devanagari_hook_is_never_drawn_and_nothing_is_made_up_in_its_place() {
        let mut clip = made();
        clip.hook.lines = vec!["कैरी भागा 😭".into()];
        let (_, custom) = for_clip("gaming_seam", &clip);
        assert_eq!(
            custom,
            Customise {
                untitled: true,
                ..Customise::default()
            }
        );
        // The style's title bar is then left off for the clip, and the recipe is one a clip file accepts.
        let preset = crate::recipes::presets(std::path::Path::new("/no/such/home"))
            .unwrap()
            .into_iter()
            .find(|preset| preset.name == "gaming_seam")
            .unwrap();
        let openings = crate::recipes::openings(std::path::Path::new("/no/such/home")).unwrap();
        let recipe = crate::recipes::recipe_of(&preset, &openings, &custom).unwrap();
        assert_eq!(recipe.title, Some(crate::clips::Title::Off));
        clip.recipe = Some(recipe);
        assert!(crate::clips::check(&clip).is_ok());
        // A title in Roman letters is the bar's text, as it was.
        clip.hook.lines = vec!["Carry bhaaga 😭".into()];
        let recipe =
            crate::recipes::recipe_of(&preset, &openings, &for_clip("gaming_seam", &clip).1)
                .unwrap();
        assert!(
            matches!(recipe.title, Some(crate::clips::Title::Bar { text: Some(text), .. }) if text == "Carry bhaaga")
        );
    }

    #[test]
    fn a_clip_planned_with_no_camera_gets_the_preset_that_keeps_its_layout() {
        let mut clip = made();
        for part in &mut clip.parts {
            part.layout = "full_frame_on_dark".into();
        }
        assert_eq!(for_clip("gaming_seam", &clip).0, "gaming_nocam");
        assert_eq!(for_clip("gaming_inset", &clip).0, "gaming_nocam");
        // A clip planned before gaming had frames of its own has the whole picture on blur: no camera either.
        for part in &mut clip.parts {
            part.layout = "full_frame_on_blur".into();
        }
        assert_eq!(for_clip("gaming_seam", &clip).0, "gaming_nocam");
        // One part with the camera in it, and the clip has a camera.
        clip.parts[0].layout = "facecam_above_gameplay".into();
        assert_eq!(for_clip("gaming_seam", &clip).0, "gaming_seam");
    }
}
