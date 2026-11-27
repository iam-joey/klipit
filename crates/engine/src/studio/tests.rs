use std::collections::BTreeSet;
use std::path::Path;

use super::*;
use crate::clips::tests::made;
use crate::clips::{Background as Behind, CaptionAnim, CaptionPlace, EffectKind, EffectSource, Framing, Music, Pad, Shape, Template, Title};
use crate::problem::{Code, Problem};
use crate::process::scratch;
use crate::recipes::{self, Customise, OpeningChoice};

/// The audit: what the engine really has today, option by option (the mock-up's guesses, corrected from the code). Moving an option from one
/// list to the other is how a later job says it built it.
#[rustfmt::skip]
const READY: [&str; 56] = [
    "frame:solo", "frame:split", "frame:pip", "frame:trio", "frame:centered", "frame:wide", "size:9:16", "size:1:1", "size:4:5",
    "capLook:bold", "capLook:clean", "capLook:box", "capLook:serif", "capLook:none", "capAnim:onebyone", "capAnim:twoatatime", "capAnim:popin", "capAnim:popline", "capAnim:buildup", "capAnim:highlight", "capAnim:fullline",
    "capPos:below", "capPos:over", "capPos:middle", "headline:on", "headline:sub", "headline:off",
    "template:none", "template:xlight", "template:xdark", "template:tiktok", "template:news", "template:poll", "template:comment",
    "bg:black", "bg:blur", "bg:color", "bg:gradient", "bg:image", "pad:0", "pad:p", "pad:r", "look:natural", "look:dark", "look:bw", "look:warm", "look:teal",
    "music:none", "music:steady",
    "opening:hard", "opening:vopen", "opening:fade", "opening:flash", "emph:none", "ending:stop", "ending:handle",
];
#[rustfmt::skip]
const TO_BUILD: [&str; 5] = [
    "music:rise",
    "emph:zoom", "emph:shake", "ending:follow", "ending:logo",
];

fn options_with(status: Status) -> BTreeSet<String> {
    catalog()
        .groups()
        .flat_map(|group| {
            group
                .options
                .iter()
                .filter(move |option| option.status == status)
                .map(move |option| format!("{}:{}", group.id, option.id))
        })
        .collect()
}

fn set_of(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| name.to_string()).collect()
}

fn choice_with(group: &str, value: &str) -> StyleChoice {
    let mut choice = StyleChoice::default();
    assert!(choice.set(group, value), "{group} is a group");
    if group == "ending" {
        choice.handle = Some("@me".into());
    }
    if group == "headline" {
        choice.sub_line = Some("From the full episode".into());
    }
    if group == "bg" {
        let picture = scratch("studio-own-picture").join("own.png");
        std::fs::write(&picture, b"not really a picture").unwrap();
        choice.bg_colour = Some("#1f3a5f".into());
        choice.bg_from = Some("#2b1055".into());
        choice.bg_to = Some("#7597de".into());
        choice.bg_image = Some(picture.display().to_string());
    }
    if group == "template" {
        choice.name = Some("Sam Rivera".into());
        choice.handle = Some("@samrivera".into());
        choice.comment_text = Some("Is this actually true?".into());
    }
    choice
}

fn refused(choice: &StyleChoice, kind: &str) -> Problem {
    Problem::of(&choice.check(kind).unwrap_err())
}

fn openings() -> std::collections::BTreeMap<String, crate::clips::Opening> {
    recipes::built_in_openings()
}

#[test]
fn the_list_reads_and_is_in_the_mock_ups_six_sections() {
    let catalog = catalog();
    let sections: Vec<&str> = catalog
        .sections
        .iter()
        .map(|section| section.title.as_str())
        .collect();
    assert_eq!(
        sections,
        [
            "Frame",
            "Captions",
            "Templates",
            "Background and colour",
            "Music",
            "Moves"
        ]
    );
    let groups: Vec<&str> = catalog.groups().map(|group| group.id.as_str()).collect();
    assert_eq!(
        groups,
        [
            "frame", "size", "capLook", "capAnim", "capPos", "headline", "template", "bg", "pad",
            "look", "music", "opening", "emph", "ending"
        ]
    );
    assert_eq!(
        catalog
            .groups()
            .map(|group| group.options.len())
            .sum::<usize>(),
        READY.len() + TO_BUILD.len()
    );
    // Every group is a field of the style choice, and the other way round.
    let choice = StyleChoice::default();
    assert!(groups.iter().all(|group| choice.get(group).is_some()));
    assert_eq!(
        serde_json::to_value(&choice)
            .unwrap()
            .as_object()
            .unwrap()
            .len(),
        groups.len() + 5 + 5 + 4
    );
    // Gaming is in the data and off.
    assert_eq!(
        (
            catalog.kind("podcast").unwrap().enabled,
            catalog.kind("gaming").unwrap().enabled
        ),
        (true, false)
    );
    // The music numbers are the mock-up's.
    let numbers: Vec<(&str, f64)> = catalog
        .numbers()
        .map(|number| (number.id.as_str(), number.default))
        .collect();
    assert_eq!(numbers, [("volume", 15.0), ("peak", 85.0), ("rise", 5.0)]);
}

#[test]
fn the_audit_says_what_is_ready() {
    assert_eq!(options_with(Status::Ready), set_of(&READY));
    assert_eq!(options_with(Status::ToBuild), set_of(&TO_BUILD));
    for option in catalog().groups().flat_map(|group| group.options.iter()) {
        assert_eq!(
            option.maps_to.is_some(),
            option.is_ready(),
            "{} has a mapping exactly when it is ready",
            option.id
        );
        assert!(!option.label.is_empty() && !option.applies.is_empty());
    }
}

#[test]
fn the_reference_reels_and_the_gaming_names_come_with_the_options() {
    let catalog = catalog();
    let solo = catalog.option("frame", "solo").unwrap();
    assert_eq!(solo.gaming_label.as_deref(), Some("Game only"));
    let refs = solo.refs.as_ref().unwrap();
    assert_eq!(
        (refs.source.as_str(), refs.count, refs.reels.len()),
        ("reels", Some(77), 2)
    );
    assert!(
        refs.reels[0]
            .url
            .starts_with("https://www.instagram.com/reel/")
            && refs.reels[0].views > 0
    );
    // Only on the YIZERGE page: no reels.
    let trio = catalog
        .option("frame", "trio")
        .unwrap()
        .refs
        .as_ref()
        .unwrap();
    assert_eq!((trio.source.as_str(), trio.reels.len()), ("yizerge", 0));
    // Gaming reels are kept apart when they differ.
    assert!(
        catalog
            .option("capLook", "none")
            .unwrap()
            .gaming_refs
            .as_ref()
            .unwrap()
            .count
            > Some(200)
    );
    // The mock-up's rules for gaming: split and picture-in-picture are only for it, and its hidden options are not offered to it.
    let applies = |group: &str, value: &str| catalog.option(group, value).unwrap().applies.clone();
    assert_eq!(applies("frame", "split"), ["podcast", "gaming"]);
    assert_eq!(applies("frame", "pip"), ["podcast"]);
    assert_eq!(applies("frame", "centered"), ["podcast", "gaming"]);
    assert_eq!(applies("capPos", "below"), ["podcast"]);
    assert_eq!(applies("music", "rise"), ["podcast"]);
}

#[test]
fn the_ready_made_styles_are_ready_when_every_option_in_them_is() {
    let catalog = catalog();
    let ids: Vec<&str> = catalog
        .styles
        .iter()
        .map(|style| style.id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "punch", "dark", "over", "blur", "x", "news", "hook", "raw", "game", "gcap", "gpip",
            "gx", "graw"
        ]
    );
    let ready: Vec<&str> = catalog
        .styles
        .iter()
        .filter(|style| style.status == Status::Ready)
        .map(|style| style.id.as_str())
        .collect();
    // The others use a card or a frame not built yet (a gaming style is ready, and refused until the studio is open for gaming).
    assert_eq!(
        ready,
        ["punch", "dark", "over", "blur", "x", "news", "hook", "raw", "game", "gcap", "gpip", "gx", "graw"]
    );
    // The default style is what a new video gets, so it is ready and is the podcast default.
    assert_eq!(
        StyleChoice::of_style("punch").unwrap(),
        StyleChoice::default()
    );
    assert!(
        StyleChoice::of_style("dark").unwrap().look == "dark"
            && StyleChoice::of_style("nope").is_err()
    );
}

#[test]
fn the_defaults_are_the_podcast_ones_and_can_be_made() {
    let choice = StyleChoice::default();
    let values: Vec<(&str, &str)> = [
        "frame", "size", "capLook", "capAnim", "capPos", "headline", "template", "bg", "pad",
        "look", "music", "opening", "emph", "ending",
    ]
    .into_iter()
    .map(|group| (group, choice.get(group).unwrap()))
    .collect();
    assert_eq!(
        values,
        [
            ("frame", "centered"),
            ("size", "9:16"),
            ("capLook", "bold"),
            ("capAnim", "twoatatime"),
            ("capPos", "below"),
            ("headline", "on"),
            ("template", "none"),
            ("bg", "black"),
            ("pad", "0"),
            ("look", "natural"),
            ("music", "steady"),
            ("opening", "vopen"),
            ("emph", "none"),
            ("ending", "stop"),
        ]
    );
    assert_eq!(
        (
            choice.music_volume,
            choice.music_peak,
            choice.music_rise,
            choice.handle.clone()
        ),
        (15.0, 85.0, 5.0, None)
    );
    choice.check("podcast").unwrap();
}

#[test]
fn a_choice_is_read_from_and_written_as_the_windows_own_names_and_what_is_left_out_is_the_default()
{
    let read: StyleChoice =
        serde_json::from_str(r#"{"capLook": "clean", "look": "bw", "musicVolume": 30}"#).unwrap();
    assert_eq!(
        (
            read.cap_look.as_str(),
            read.look.as_str(),
            read.music_volume,
            read.frame.as_str()
        ),
        ("clean", "bw", 30.0, "centered")
    );
    let written = serde_json::to_value(&read).unwrap();
    assert_eq!(written["capLook"], "clean");
    assert_eq!(written["musicVolume"], 30.0);
    assert_eq!(
        serde_json::from_value::<StyleChoice>(written).unwrap(),
        read
    );
    assert!(
        serde_json::from_str::<StyleChoice>(r#"{"colour": "red"}"#).is_err(),
        "a field that is not there is not ignored"
    );
}

#[test]
fn every_option_that_is_not_built_is_refused_in_plain_words_naming_it() {
    for name in TO_BUILD {
        let (group, value) = name.split_once(':').unwrap();
        let option = catalog().option(group, value).unwrap();
        let mut choice = StyleChoice::default();
        choice.set(group, value);
        let kind = if option.applies.iter().any(|kind| kind == "podcast") {
            "podcast"
        } else {
            continue;
        };
        let problem = refused(&choice, kind);
        assert_eq!(problem.code, Code::BadInput, "{name}");
        assert!(
            problem.message.starts_with("Not ready yet: "),
            "{name}: {}",
            problem.message
        );
        assert!(
            problem.message.contains(&option.label),
            "{name}: {}",
            problem.message
        );
        assert!(problem.fix.is_some());
        assert!(choice.build(kind).is_err(), "{name} is not built either");
    }
    // Everything not ready is told at once.
    let mut choice = StyleChoice::default();
    let mut labels = Vec::new();
    for name in TO_BUILD {
        let (group, value) = name.split_once(':').unwrap();
        let option = catalog().option(group, value).unwrap();
        if option.applies.iter().any(|kind| kind == "podcast") && !labels.iter().any(|(first, _): &(String, String)| first == group) {
            choice.set(group, value);
            labels.push((group.to_string(), option.label.clone()));
        }
    }
    assert!(labels.len() >= 2, "the list has more than one group with something to build");
    let message = refused(&choice, "podcast").message;
    assert!(labels.iter().all(|(_, label)| message.contains(label.as_str())), "{message}");
}

#[test]
fn a_choice_that_is_not_there_or_not_for_the_kind_of_video_is_refused() {
    let mut choice = StyleChoice::default();
    choice.cap_look = "comic".into();
    assert!(refused(&choice, "podcast")
        .message
        .contains("\"comic\" is not one of the choices for look"));
    // A background of the person's own needs its colour, its two colours or its picture.
    for (value, wanted) in [("color", "its colour"), ("gradient", "the first colour"), ("image", "background picture")] {
        let mut waiting = StyleChoice::default();
        waiting.set("bg", value);
        assert!(refused(&waiting, "podcast").message.contains(wanted), "{value}");
    }
    let mut colour = choice_with("bg", "color");
    colour.bg_colour = Some("navy".into());
    assert!(refused(&colour, "podcast").message.contains("such as #1f3a5f"));
    let mut picture = choice_with("bg", "image");
    picture.bg_image = Some("/no/such/picture.png".into());
    assert!(refused(&picture, "podcast").message.contains("picture file"));
    // And the studio is not open for gaming: nothing in the app offers it.
    let problem = refused(&StyleChoice::defaults("gaming"), "gaming");
    assert!(
        problem.message.contains("not open for gaming videos yet"),
        "{}",
        problem.message
    );
    assert!(refused(&StyleChoice::default(), "cartoons")
        .message
        .contains("does not know"));
}

#[test]
fn the_numbers_must_be_in_range_and_a_handle_ending_needs_a_handle() {
    let mut choice = StyleChoice::default();
    choice.music_volume = 150.0;
    assert!(refused(&choice, "podcast")
        .message
        .contains("Volume must be from 0 to 100"));
    choice.music_volume = f64::NAN;
    assert!(choice.check("podcast").is_err());
    choice.music_volume = 15.0;
    choice.music_rise = 0.0;
    assert!(refused(&choice, "podcast").message.contains("Rise lasts"));
    choice.music_rise = 5.0;

    choice.ending = "handle".into();
    assert!(refused(&choice, "podcast")
        .message
        .contains("needs your handle"));
    for handle in [
        Some("   ".to_string()),
        Some("x".repeat(31)),
        Some("@me\nnow".to_string()),
    ] {
        choice.handle = handle;
        assert_eq!(refused(&choice, "podcast").code, Code::BadInput);
    }
    choice.handle = Some("  @me ".into());
    choice.check("podcast").unwrap();
    assert_eq!(
        choice.build("podcast").unwrap().handle.as_deref(),
        Some("@me")
    );
    // A handle with no card to put it on is just not used.
    choice.ending = "stop".into();
    assert_eq!(choice.build("podcast").unwrap().handle, None);
}

#[test]
fn every_ready_option_makes_a_preset_the_engine_accepts() {
    let known = openings();
    let styles = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/captions/styles");
    for name in READY {
        let (group, value) = name.split_once(':').unwrap();
        if !catalog()
            .option(group, value)
            .unwrap()
            .applies
            .iter()
            .any(|kind| kind == "podcast")
        {
            continue;
        }
        let choice = choice_with(group, value);
        let built = choice
            .build("podcast")
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        built
            .preset
            .check(&known)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let custom = Customise {
            handle: built.handle.clone(),
            ..Customise::default()
        };
        recipes::recipe_of(&built.preset, &known, &custom)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        if let Some(style) = &built.preset.captions.style {
            assert!(
                styles.join(format!("{style}.json")).is_file(),
                "{name}: {style} is a caption style"
            );
        }
        assert!(
            built
                .layout
                .as_deref()
                .is_some_and(|layout| crate::layouts::slot::find(layout).is_some()),
            "{name}: a layout is chosen"
        );
    }
}

/// What each ready option is in the engine's own words: the existing setting it stands for.
#[test]
fn a_ready_option_is_what_its_existing_setting_makes() {
    let built = |group: &str, value: &str| choice_with(group, value).build("podcast").unwrap();
    // Frame and background: the layouts the engine has.
    assert_eq!(
        built("frame", "solo").layout.as_deref(),
        Some("speaker_focus")
    );
    assert_eq!(
        built("frame", "centered").layout.as_deref(),
        Some("band_on_black")
    );
    assert_eq!(
        built("frame", "wide").layout.as_deref(),
        Some("full_frame_on_dark")
    );
    let mut blurred = choice_with("frame", "wide");
    blurred.set("bg", "blur");
    assert_eq!(
        blurred.build("podcast").unwrap().layout.as_deref(),
        Some("full_frame_on_blur")
    );
    blurred.set("frame", "centered");
    assert_eq!(
        blurred.build("podcast").unwrap().layout.as_deref(),
        Some("full_frame_on_blur")
    );
    // Blur does nothing to a layout that fills the frame.
    blurred.set("frame", "solo");
    assert_eq!(
        blurred.build("podcast").unwrap().layout.as_deref(),
        Some("speaker_focus")
    );
    // Captions.
    let captions = |group: &str, value: &str| built(group, value).preset.captions;
    assert_eq!(captions("capLook", "clean").style.as_deref(), Some("plain"));
    for (name, anim) in [
        ("onebyone", CaptionAnim::Onebyone),
        ("twoatatime", CaptionAnim::Twoatatime),
        ("popin", CaptionAnim::Popin),
        ("popline", CaptionAnim::Popline),
        ("buildup", CaptionAnim::Buildup),
        ("highlight", CaptionAnim::Highlight),
        ("fullline", CaptionAnim::Fullline),
    ] {
        assert_eq!(captions("capAnim", name).anim, Some(anim));
    }
    assert_eq!(captions("capLook", "box").style.as_deref(), Some("box"));
    assert_eq!(captions("capLook", "serif").style.as_deref(), Some("serif"));
    assert_eq!(captions("capPos", "below").place, Some(CaptionPlace::Below));
    assert_eq!(captions("capPos", "over").place, Some(CaptionPlace::Over));
    assert_eq!(
        captions("capPos", "middle").place,
        Some(CaptionPlace::Middle)
    );
    assert_eq!(
        built("headline", "sub").preset.title,
        Some(Title::Sub {
            text: "From the full episode".into()
        })
    );
    assert_eq!(built("headline", "off").preset.title, Some(Title::Off));
    assert!(matches!(
        built("headline", "on").preset.title,
        Some(Title::Bar {
            text: None,
            emoji: None,
            highlight: None
        })
    ));
    // Colour and moves.
    assert_eq!(built("look", "natural").preset.look, None);
    for look in ["dark", "bw", "warm"] {
        assert_eq!(built("look", look).preset.look.as_deref(), Some(look));
    }
    assert_eq!(built("opening", "hard").preset.opening, None);
    assert_eq!(
        built("opening", "vopen").preset.opening,
        Some(OpeningChoice::Named("novxy".into()))
    );
    assert_eq!(
        built("opening", "fade").preset.opening,
        Some(OpeningChoice::Named("fade_up".into()))
    );
    let flash = &built("opening", "flash").preset.effects;
    assert_eq!(
        (flash.len(), flash[0].kind.as_str(), flash[0].from),
        (1, "flash", Some(0.0))
    );
    assert!(built("ending", "stop").preset.ending.card.is_none());
    let card = built("ending", "handle").preset.ending.card.unwrap();
    assert_eq!((card.seconds, card.fade_in), (1.85, 0.333));
    // Music.
    let steady = built("music", "steady");
    assert_eq!(
        (
            steady.preset.music.as_ref().unwrap().family.as_deref(),
            steady.preset.music.as_ref().unwrap().level
        ),
        (Some("slowed-phonk"), -6.0)
    );
    assert!(
        !steady.clear_music
            && built("music", "none").clear_music
            && built("music", "none").preset.music.is_none()
    );

    // Frames with several people, shapes, backgrounds, padding and the teal look are recipe fields; the layout is the usual one where
    // there are not enough people on screen.
    for (value, frame) in [("split", Framing::Split), ("pip", Framing::Pip), ("trio", Framing::Trio)] {
        let made = built("frame", value);
        assert_eq!(made.layout.as_deref(), Some("band_on_black"), "{value}");
        assert_eq!(made.preset.frame, Some(frame), "{value}");
    }
    assert_eq!(built("frame", "centered").preset.frame, None);
    assert_eq!(built("size", "1:1").preset.size, Some(Shape::Square));
    assert_eq!(built("size", "4:5").preset.size, Some(Shape::Portrait));
    assert_eq!(built("size", "9:16").preset.size, None);
    assert_eq!(built("pad", "p").preset.pad, Some(Pad::Padded));
    assert_eq!(built("pad", "r").preset.pad, Some(Pad::Rounded));
    assert_eq!(built("pad", "0").preset.pad, None);
    assert_eq!(built("look", "teal").preset.look.as_deref(), Some("teal"));
    let mut own = choice_with("bg", "color");
    own.bg_colour = Some("#1f3a5f".into());
    assert_eq!(own.build("podcast").unwrap().preset.bg, Some(Behind::Colour { colour: "#1f3a5f".into() }));
    let mut gradient = choice_with("bg", "gradient");
    gradient.bg_from = Some("#2b1055".into());
    gradient.bg_to = Some("#7597de".into());
    assert_eq!(gradient.build("podcast").unwrap().preset.bg, Some(Behind::Gradient { from: "#2b1055".into(), to: "#7597de".into() }));
    assert_eq!(built("bg", "black").preset.bg, None);
    // And the recipe the clip gets has them.
    let preset = built("pad", "r").preset;
    let recipe = recipes::recipe_of(&preset, &openings(), &Customise::default()).unwrap();
    assert_eq!((recipe.pad, recipe.size, recipe.frame), (Some(Pad::Rounded), None, None));
}

#[test]
fn the_podcast_default_with_the_dark_look_is_podcast_punch() {
    let home = Path::new("/no/such/home");
    let mut choice = StyleChoice::default();
    choice.set("look", "dark");
    let built = choice.build("podcast").unwrap();
    let punch = recipes::preset(home, "podcast_punch").unwrap();
    assert_eq!(built.layout, punch.layout);
    assert_eq!(
        (
            built.preset.look.clone(),
            built.preset.effects.clone(),
            built.preset.music.clone()
        ),
        (
            punch.look.clone(),
            punch.effects.clone(),
            punch.music.clone()
        )
    );
    // What the clip file keeps is the same, apart from the name of the preset it came from: the studio's default is Podcast Punch, word for word.
    let known = openings();
    let mut ours = recipes::recipe_of(&built.preset, &known, &Customise::default()).unwrap();
    let theirs = recipes::recipe_of(&punch, &known, &Customise::default()).unwrap();
    assert_eq!(ours.name, "studio");
    ours.name = theirs.name.clone();
    assert_eq!(ours, theirs);
    // With a handle the card is Podcast Punch's too.
    choice.set("ending", "handle");
    choice.handle = Some("@me".into());
    let with = choice.build("podcast").unwrap();
    let custom = Customise {
        handle: with.handle.clone(),
        ..Customise::default()
    };
    let mut ours = recipes::recipe_of(&with.preset, &known, &custom).unwrap();
    ours.name = theirs.name.clone();
    assert_eq!(ours, recipes::recipe_of(&punch, &known, &custom).unwrap());
    // Without the dark look the clip is the same but for the look.
    let natural = StyleChoice::default().build("podcast").unwrap();
    assert_eq!(natural.preset.look, None);
}

#[test]
fn putting_a_style_on_a_clip_is_what_applying_the_same_preset_does_and_one_edit_that_undoes() {
    let mut choice = StyleChoice::default();
    // No music, so that nothing here depends on the songs of the machine the test runs on.
    choice.set("music", "none");
    choice.set("look", "dark");
    let mut styler =
        Styler::new(Path::new("/no/such/home"), choice.build("podcast").unwrap()).unwrap();
    let mut clip = made();
    let before = clip.clone();
    assert!(styler.put_on(&mut clip).unwrap());
    assert_eq!(clip.steps.len(), 1, "one edit, so one undo");

    let mut punch = recipes::preset(Path::new("/no/such/home"), "podcast_punch").unwrap();
    punch.music = None;
    let mut same = before.clone();
    let recipe = recipes::recipe_of(&punch, &openings(), &Customise::default()).unwrap();
    recipes::apply(&mut same, &punch, recipe, None, &[]).unwrap();
    assert_eq!(clip.captions.style, same.captions.style);
    assert_eq!(clip.effects, same.effects);
    assert_eq!(
        clip.parts, same.parts,
        "the layout is planned by the pipeline, not here"
    );
    assert_eq!(
        clip.recipe.as_ref().unwrap().captions,
        same.recipe.as_ref().unwrap().captions
    );
    assert_eq!(
        clip.recipe.as_ref().unwrap().opening,
        same.recipe.as_ref().unwrap().opening
    );
    let look = clip
        .effects
        .iter()
        .find(|effect| effect.kind == EffectKind::Look)
        .unwrap();
    assert_eq!(
        (look.source, look.text("name")),
        (EffectSource::Auto, Some("dark"))
    );

    // The same again changes nothing.
    let styled = clip.clone();
    assert!(!styler.put_on(&mut clip).unwrap());
    assert_eq!(clip, styled);
    clip.undo().unwrap();
    assert_eq!(clip, before);
}

#[test]
fn no_music_takes_the_clips_music_away() {
    let mut choice = StyleChoice::default();
    choice.set("music", "none");
    let mut styler =
        Styler::new(Path::new("/no/such/home"), choice.build("podcast").unwrap()).unwrap();
    let mut clip = made();
    clip.set_music(Music::new("a-song")).unwrap();
    assert!(styler.put_on(&mut clip).unwrap());
    assert!(clip.music.is_none());
}

#[test]
fn my_style_is_saved_read_and_forgotten_and_a_style_that_cannot_be_made_is_refused() {
    let home = scratch("studio-my-style");
    assert_eq!(my_style(&home), None);
    let mut mine = StyleChoice::default();
    mine.set("look", "warm");
    assert_eq!(save_my_style(&home, &mine).unwrap(), mine);
    assert_eq!(my_style(&home), Some(mine.clone()));
    // A choice that is not built yet is refused, and what was saved stays.
    let mut waiting = mine.clone();
    waiting.set("bg", "color");
    assert_eq!(
        Problem::of(&save_my_style(&home, &waiting).unwrap_err()).code,
        Code::BadInput
    );
    assert_eq!(my_style(&home), Some(mine));
    // A file that has gone wrong is the usual style, not an error.
    std::fs::write(home.join(MY_STYLE_FILE), "{").unwrap();
    assert_eq!(my_style(&home), None);
    std::fs::write(home.join(MY_STYLE_FILE), r#"{"bg": "color"}"#).unwrap();
    assert_eq!(my_style(&home), None);
    save_my_style(&home, &StyleChoice::default()).unwrap();
    clear_my_style(&home).unwrap();
    assert_eq!(my_style(&home), None);
    clear_my_style(&home).unwrap();
}

#[test]
fn no_captions_is_a_setting_of_the_recipe_and_the_headline_stays() {
    let mut choice = StyleChoice::default();
    choice.set("capLook", "none");
    let built = choice.build("podcast").unwrap();
    assert!(built.preset.captions.off);
    assert!(matches!(built.preset.title, Some(Title::Bar { .. })));
    let recipe = recipes::recipe_of(&built.preset, &openings(), &Customise::default()).unwrap();
    assert!(recipe.captions.off);
    assert_eq!(serde_json::to_value(&recipe).unwrap()["captions"]["off"], true);
    // A clip that has captions says nothing of it.
    let normal = StyleChoice::default().build("podcast").unwrap();
    assert!(!normal.preset.captions.off);
}

#[test]
fn a_template_decides_its_frame_and_carries_the_persons_own_words() {
    let built = |template: &str, edit: &dyn Fn(&mut StyleChoice)| {
        let mut choice = choice_with("template", template);
        edit(&mut choice);
        choice.build("podcast")
    };
    let nothing = |_: &mut StyleChoice| {};
    // A card shows the whole picture in its window, whatever frame was chosen (and blur does not matter to it).
    let post = built("xlight", &|choice| {
        choice.set("frame", "solo");
        choice.set("bg", "blur");
    })
    .unwrap();
    assert_eq!(post.layout.as_deref(), Some("post_card"));
    assert_eq!(
        post.preset.template,
        Some(Template::Post {
            dark: false,
            name: "Sam Rivera".into(),
            handle: "@samrivera".into()
        })
    );
    assert!(matches!(
        built("xdark", &nothing).unwrap().preset.template,
        Some(Template::Post { dark: true, .. })
    ));
    assert_eq!(
        built("news", &nothing).unwrap().layout.as_deref(),
        Some("news_card")
    );
    // A sticker goes over the full-frame picture.
    for sticker in ["tiktok", "poll", "comment"] {
        let made = built(sticker, &|choice| {
            choice.set("frame", "wide");
        })
        .unwrap();
        assert_eq!(made.layout.as_deref(), Some("speaker_focus"), "{sticker}");
    }
    assert_eq!(
        built("tiktok", &nothing).unwrap().preset.template,
        Some(Template::Hook)
    );
    // The poll has usual words, and the person's own replace them. There are no numbers on it.
    assert_eq!(
        built("poll", &nothing).unwrap().preset.template,
        Some(Template::Poll {
            question: "Do you agree with this?".into(),
            a: "Yes".into(),
            b: "No way".into()
        })
    );
    let own = built("poll", &|choice| {
        choice.poll_question = Some("  Cats or dogs?  ".into());
        choice.poll_a = Some("Cats".into());
        choice.poll_b = Some(" ".into());
    })
    .unwrap();
    assert_eq!(
        own.preset.template,
        Some(Template::Poll {
            question: "Cats or dogs?".into(),
            a: "Cats".into(),
            b: "No way".into()
        })
    );
    assert_eq!(
        built("comment", &nothing).unwrap().preset.template,
        Some(Template::Comment {
            text: "Is this actually true?".into()
        })
    );
    // No card: nothing of it, and the frame is the frame's.
    let plain = StyleChoice::default().build("podcast").unwrap();
    assert!(plain.preset.template.is_none() && plain.layout.as_deref() == Some("band_on_black"));
    // What the clip file keeps reads back, and the recipe it makes is accepted.
    let recipe = recipes::recipe_of(&post.preset, &openings(), &Customise::default()).unwrap();
    let written = serde_json::to_value(&recipe).unwrap();
    assert_eq!(
        written["template"],
        serde_json::json!({"kind": "post", "dark": false, "name": "Sam Rivera", "handle": "@samrivera"})
    );
}

#[test]
fn a_template_that_needs_the_persons_words_says_so_in_plain_words() {
    let said = |template: &str, edit: &dyn Fn(&mut StyleChoice)| {
        let mut choice = choice_with("template", template);
        edit(&mut choice);
        Problem::of(&choice.check("podcast").unwrap_err())
    };
    let no_name = said("xlight", &|choice| choice.name = None);
    assert!(no_name.message.contains("name and your handle"), "{}", no_name.message);
    assert!(said("xdark", &|choice| choice.handle = Some("  ".into())).message.contains("handle"));
    assert!(said("xlight", &|choice| choice.name = Some("x".repeat(31))).message.contains("too long"));
    assert!(said("comment", &|choice| choice.comment_text = None).message.contains("needs the comment"));
    assert!(said("comment", &|choice| choice.comment_text = Some("x".repeat(121))).message.contains("too long"));
    assert!(said("poll", &|choice| choice.poll_a = Some("x".repeat(25))).message.contains("first answer"));
    // The cards that have no words of the person's own need none.
    for template in ["news", "tiktok", "poll"] {
        let mut choice = StyleChoice::default();
        choice.set("template", template);
        choice.check("podcast").unwrap();
    }
}

#[test]
fn a_card_is_for_the_tall_frame_only_and_says_so() {
    // The sizes are not built yet, so the choice is refused for that anyway; what matters is that a card never gets another size's frame.
    let mut choice = choice_with("template", "news");
    choice.size = "1:1".into();
    assert!(choice.check_template_words("podcast").is_err());
    choice.size = "9:16".into();
    assert!(choice.check_template_words("podcast").is_ok());
    // A sticker has no such limit: it is drawn over whatever picture there is.
    let mut sticker = choice_with("template", "hook");
    sticker.size = "4:5".into();
    assert!(sticker.check_template_words("podcast").is_ok());
}
