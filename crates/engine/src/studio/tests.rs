use std::collections::BTreeSet;
use std::path::Path;

use super::*;
use crate::clips::tests::made;
use crate::clips::{
    Background as Behind, CaptionAnim, CaptionPlace, ClipFile, Cuts, EffectKind, EffectSource,
    Emph, FollowBadge, Framing, Music, Pad, Rise, Shape, Template, Title, TitleLook,
};
use crate::problem::{Code, Problem};
use crate::process::scratch;
use crate::recipes::{self, Customise, OpeningChoice};
use serde_json::json;

/// The audit: what the engine really has today, option by option (the mock-up's guesses, corrected from the code). Moving an option from one
/// list to the other is how a later job says it built it.
#[rustfmt::skip]
const READY: [&str; 147] = [
    "frame:solo", "frame:split", "frame:flip", "frame:pip", "frame:boxcam", "frame:faceband", "frame:centered", "frame:wide", "frame:tall", "frame:square", "frame:close", "frame:head",
    "frame2:speaker", "frame2:stacked", "frame2:side", "frame2:pip", "frame2:whole", "frame3:speaker", "frame3:stacked", "frame3:whole", "frame4:speaker", "frame4:grid", "frame4:whole", "size:9:16", "size:1:1", "size:4:5",
    "capLook:bold", "capLook:clean", "capLook:box", "capLook:serif", "capLook:story", "capLook:neon", "capLook:glowphrase", "capLook:glowslant", "capLook:glowone", "capLook:glowcaps", "capLook:smallcaps", "capLook:soft", "capLook:softyellow", "capLook:serifglow", "capLook:scriptaccent", "capLook:redwall", "capLook:bigword", "capLook:giantcaps", "capLook:thinside", "capLook:scatter", "capLook:floating", "capLook:stackglow", "capLook:creamside", "capLook:tinyword", "capLook:none", "capAnim:onebyone", "capAnim:twoatatime", "capAnim:popin", "capAnim:popline", "capAnim:buildup", "capAnim:highlight", "capAnim:fullline", "capAnim:softin", "capAnim:lightup",
    "capPos:below", "capPos:over", "capPos:middle", "capPos:top", "capPos:low", "capPos:chest", "capPos:beside", "capPos:banner", "capPos:behind", "headline:on", "headline:yellow", "headline:white", "headline:outline", "headline:capsbox", "headline:sub", "headline:plain", "headline:plainemoji", "headline:plaincaps", "headline:seriftwo", "headline:off", "titlePos:auto", "titlePos:top", "titlePos:middle", "titlePos:bottom",
    "template:none", "template:xlight", "template:xdark", "template:tiktok", "template:news", "template:poll", "template:comment",
    "bg:black", "bg:blur", "bg:color", "bg:gradient", "bg:image", "bg:head", "cutout:none", "cutout:outline", "cutout:outlinedim", "pad:0", "pad:p", "pad:r", "pad:c", "look:natural", "look:dark", "look:bw", "look:warm", "look:film", "look:teal",
    "music:none", "music:steady", "music:rise",
    "opening:hard", "opening:vopen", "opening:fade", "opening:flash", "emph:none", "emph:zoom", "emph:shake", "emph:pushin", "emph:laugh", "emph:skull", "emph:line", "emph:lineskull", "cuts:hard", "cuts:leak", "cuts:dissolve", "cuts:slide", "cuts:dip", "bestFirst:on", "bestFirst:off", "ending:stop", "ending:handle", "ending:logocard", "ending:follow", "cardIn:cut", "cardIn:fade", "cardIn:glow", "watermark:none", "watermark:logo", "watermark:handle", "markPos:tl", "markPos:tr", "markPos:bl", "markPos:br", "markPos:bc",
];
/// Nothing is left to build: every option of the list is ready. An option added later goes here until it is built.
#[rustfmt::skip]
const TO_BUILD: [&str; 0] = [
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
    assert!(
        StyleChoice::default().get(group).is_some(),
        "{group} is a group"
    );
    // What an option needs of the rest of the choice comes with it, as in the window.
    let mut choice = StyleChoice::default().with_pick("podcast", group, value);
    if ["ending", "cardIn", "watermark", "markPos"].contains(&group) {
        choice.handle = Some("@me".into());
        choice.logo = Some(logo_file().display().to_string());
    }
    if group == "headline" {
        choice.sub_line = Some("From the full episode".into());
    }
    if group == "bg" {
        // A picture of its own each time: the tests run side by side, and a scratch folder is made again when it is asked for.
        let picture = logo_file();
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

/// A picture file standing in for the person's logo (the studio only checks that it is there).
fn logo_file() -> std::path::PathBuf {
    static NUMBER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let file = scratch(&format!(
        "studio-logo-{}",
        NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ))
    .join("logo.png");
    std::fs::write(&file, b"not really a picture").unwrap();
    file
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
            "Title",
            "Background and colour",
            "Music",
            "Start, ending and logo",
            "Templates",
            "Moves"
        ]
    );
    // The first six are the steps of the screen; the cards are picked as templates and the moves are kept as a clip has them.
    let offered: Vec<bool> = catalog
        .sections
        .iter()
        .map(|section| section.offered)
        .collect();
    assert_eq!(offered, [true, true, true, true, true, true, false, false]);
    let groups: Vec<&str> = catalog.groups().map(|group| group.id.as_str()).collect();
    assert_eq!(
        groups,
        [
            "frame",
            "frame2",
            "frame3",
            "frame4",
            "size",
            "capLook",
            "capPos",
            "capAnim",
            "headline",
            "titlePos",
            "bg",
            "cutout",
            "pad",
            "look",
            "music",
            "bestFirst",
            "ending",
            "cardIn",
            "watermark",
            "markPos",
            "template",
            "opening",
            "emph",
            "cuts"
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
        groups.len() + 5 + 5 + 1 + 4
    );
    // Gaming is in the data and on.
    assert_eq!(
        (
            catalog.kind("podcast").unwrap().enabled,
            catalog.kind("gaming").unwrap().enabled
        ),
        (true, true)
    );
    // The music numbers are in the units the engine mixes in: dB under the voice, dB against the voice where a rise ends, seconds.
    let numbers: Vec<(&str, f64)> = catalog
        .numbers()
        .map(|number| (number.id.as_str(), number.default))
        .collect();
    assert_eq!(numbers, [("volume", -6.0), ("peak", -1.5), ("rise", 5.0)]);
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
fn the_gaming_names_and_the_kinds_an_option_is_for_come_with_the_options() {
    let catalog = catalog();
    assert_eq!(
        catalog
            .option("frame", "solo")
            .unwrap()
            .gaming_label
            .as_deref(),
        Some("Game only")
    );
    // The mock-up's rules for gaming: its own frames stay one list for it (a podcast chooses by how many people are in the shot instead), and its hidden
    // options are not offered to it.
    let applies = |group: &str, value: &str| catalog.option(group, value).unwrap().applies.clone();
    assert_eq!(applies("frame", "split"), ["gaming"]);
    assert_eq!(applies("frame", "flip"), ["gaming"]);
    assert_eq!(applies("frame", "pip"), ["gaming"]);
    assert_eq!(applies("frame2", "stacked"), ["podcast"]);
    assert_eq!(applies("frame2", "whole"), ["podcast", "gaming"]);
    assert_eq!(applies("frame", "centered"), ["podcast", "gaming"]);
    assert_eq!(applies("capPos", "below"), ["podcast", "gaming"]);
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
            "raw",
            "punch",
            "dark",
            "over",
            "blur",
            "x",
            "xdark",
            "news",
            "hook",
            "poll",
            "comment",
            "graw",
            "game",
            "gcap",
            "gyellow",
            "gplain",
            "goutline",
            "gboxes",
            "hi_glow_window",
            "hi_glow_full",
            "hi_caps_full",
            "hi_title_band",
            "hi_soft_window",
            "hi_title_only",
            "story_top",
            "glow_film",
            "slow_leak",
            "red_word_title",
            "serif_glow_line",
            "big_light_word",
            "giant_wall",
            "red_wall_caps",
            "thin_side",
            "serif_title",
            "stack_glow",
            "outline_caps",
            "head_window"
        ]
    );
    let ready: Vec<&str> = catalog
        .styles
        .iter()
        .filter(|style| style.status == Status::Ready)
        .map(|style| style.id.as_str())
        .collect();
    // The others use a card or a frame not built yet (the gaming styles are ready).
    assert_eq!(
        ready,
        [
            "raw",
            "punch",
            "dark",
            "over",
            "blur",
            "x",
            "xdark",
            "news",
            "hook",
            "poll",
            "comment",
            "graw",
            "game",
            "gcap",
            "gyellow",
            "gplain",
            "goutline",
            "gboxes",
            "hi_glow_window",
            "hi_glow_full",
            "hi_caps_full",
            "hi_title_band",
            "hi_soft_window",
            "hi_title_only",
            "story_top",
            "glow_film",
            "slow_leak",
            "red_word_title",
            "serif_glow_line",
            "big_light_word",
            "giant_wall",
            "red_wall_caps",
            "thin_side",
            "serif_title",
            "stack_glow",
            "outline_caps",
            "head_window"
        ]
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

/// The ready-made styles taken from the study of Hindi reels: each is tagged by how its picture sits, can be made, and keeps the podcast defaults for
/// whatever it does not say. Every caption look the list names is a style file of the captions package, so a misspelt name fails here and not on a clip.
#[test]
fn the_hindi_styles_can_be_made_and_every_caption_look_is_a_style_file() {
    let catalog = catalog();
    let hindi: Vec<&Style> = catalog
        .styles
        .iter()
        .filter(|style| style.id.starts_with("hi_"))
        .collect();
    assert_eq!(hindi.len(), 6);
    for style in hindi {
        assert!(
            style
                .tags
                .iter()
                .any(|tag| tag == "full" || tag == "window"),
            "{} is filtered by how its picture sits",
            style.id
        );
        let choice = StyleChoice::of_style(&style.id).unwrap();
        choice
            .check("podcast")
            .unwrap_or_else(|error| panic!("{}: {error:#}", style.id));
        choice.build("podcast").unwrap();
        assert_eq!(choice.music, "steady", "{} keeps the quiet song", style.id);
        assert_ne!(
            choice,
            StyleChoice::default(),
            "{} is not the default look",
            style.id
        );
    }
    let styles = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/captions/styles");
    for option in catalog
        .groups()
        .filter(|group| group.id == "capLook")
        .flat_map(|group| group.options.iter())
    {
        // The look is a style of the captions package on a gaming video as well as on a podcast one.
        let mapping = option.maps_to.as_ref();
        for name in [
            mapping.and_then(|mapping| mapping.caption_style.as_deref()),
            mapping
                .and_then(|mapping| mapping.podcast.as_ref())
                .and_then(|own| own.caption_style.as_deref()),
        ]
        .into_iter()
        .flatten()
        {
            let file = std::fs::read_to_string(styles.join(format!("{name}.json")));
            let found = file
                .ok()
                .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                .is_some_and(|style| {
                    style["name"] == name
                        || style["aliases"]
                            .as_array()
                            .is_some_and(|aliases| aliases.iter().any(|alias| alias == name))
                });
            assert!(
                found,
                "{} names the caption style {name}, which is not in the captions package",
                option.id
            );
        }
    }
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
        (-6.0, -1.5, 5.0, None)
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
    let mut labels: Vec<(String, String)> = Vec::new();
    for name in TO_BUILD {
        let (group, value) = name.split_once(':').unwrap();
        let option = catalog().option(group, value).unwrap();
        if option.applies.iter().any(|kind| kind == "podcast")
            && !labels.iter().any(|(first, _)| first == group)
        {
            choice.set(group, value);
            labels.push((group.to_string(), option.label.clone()));
        }
    }
    // With two or more groups that still have something to build, each is named in the one message.
    if labels.len() >= 2 {
        let message = refused(&choice, "podcast").message;
        assert!(
            labels
                .iter()
                .all(|(_, label)| message.contains(label.as_str())),
            "{message}"
        );
    }
}

#[test]
fn a_choice_that_is_not_there_or_not_for_the_kind_of_video_is_refused() {
    let mut choice = StyleChoice::default();
    choice.cap_look = "comic".into();
    assert!(refused(&choice, "podcast")
        .message
        .contains("\"comic\" is not one of the choices for captions"));
    // A background of the person's own needs its colour, its two colours or its picture.
    for (value, wanted) in [
        ("color", "its colour"),
        ("gradient", "the first colour"),
        ("image", "background picture"),
    ] {
        let mut waiting = StyleChoice::default();
        waiting.set("bg", value);
        assert!(
            refused(&waiting, "podcast").message.contains(wanted),
            "{value}"
        );
    }
    let mut colour = choice_with("bg", "color");
    colour.bg_colour = Some("navy".into());
    assert!(refused(&colour, "podcast")
        .message
        .contains("such as #1f3a5f"));
    let mut picture = choice_with("bg", "image");
    picture.bg_image = Some("/no/such/picture.png".into());
    assert!(refused(&picture, "podcast")
        .message
        .contains("picture file"));
    // The studio is open for gaming: its own defaults can be made, and a podcast-only option is refused for it.
    StyleChoice::defaults("gaming").check("gaming").unwrap();
    let mut tall = StyleChoice::defaults("gaming");
    tall.frame = "tall".into();
    assert!(refused(&tall, "gaming")
        .message
        .contains("is not for gaming videos"));
    assert!(refused(&StyleChoice::default(), "cartoons")
        .message
        .contains("does not know"));
}

#[test]
fn the_numbers_must_be_in_range_and_a_handle_ending_needs_a_handle() {
    let mut choice = StyleChoice::default();
    choice.music_volume = 15.0;
    assert!(refused(&choice, "podcast")
        .message
        .contains("Song volume must be from -30 to -6"));
    choice.music_volume = f64::NAN;
    assert!(choice.check("podcast").is_err());
    choice.music_volume = -6.0;
    choice.music_peak = 3.0;
    assert!(refused(&choice, "podcast").message.contains("Rises to"));
    choice.music_peak = -1.5;
    choice.music_rise = 11.0;
    assert!(refused(&choice, "podcast").message.contains("Rise lasts"));
    choice.music_rise = 1.0;
    assert!(refused(&choice, "podcast").message.contains("from 2 to 10"));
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
            logo: built.card_logo.clone(),
            watermark: built.watermark.clone(),
            mark_text: built.mark_text.clone(),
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
    let mut blurred = choice_with("frame", "centered");
    blurred.set("bg", "blur");
    let blurry = blurred.build("podcast").unwrap();
    assert_eq!(blurry.layout.as_deref(), Some("full_frame_on_blur"));
    // A blurred background is said in the recipe, so that it is behind the picture whatever the frame: a window, people side by side, a shot shown whole.
    assert_eq!(blurry.preset.bg, Some(crate::clips::Background::Blur));
    blurred.set("frame", "square");
    let blurry = blurred.build("podcast").unwrap();
    assert_eq!(
        (blurry.layout.as_deref(), blurry.preset.bg.clone()),
        (Some("speaker_focus"), Some(crate::clips::Background::Blur))
    );
    assert_eq!(built("bg", "black").preset.bg, None);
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
    assert_eq!(
        captions("capLook", "neon").style.as_deref(),
        Some("neon_word")
    );
    assert_eq!(captions("capPos", "below").place, Some(CaptionPlace::Below));
    assert_eq!(captions("capPos", "over").place, Some(CaptionPlace::Over));
    assert_eq!(
        captions("capPos", "middle").place,
        Some(CaptionPlace::Middle)
    );
    assert_eq!(
        built("headline", "sub").preset.title,
        Some(Title::Sub {
            text: "From the full episode".into(),
            place: None
        })
    );
    assert_eq!(built("headline", "off").preset.title, Some(Title::Off));
    assert!(matches!(
        built("headline", "on").preset.title,
        Some(Title::Bar {
            text: None,
            emoji: None,
            highlight: None,
            look: None,
            place: None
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
        (
            flash.len(),
            flash[0].kind.as_str(),
            flash[0].from,
            flash[0].to
        ),
        (1, "flash", Some(0.0), Some(0.4))
    );
    assert!(built("ending", "stop").preset.ending.card.is_none());
    let card = built("ending", "handle").preset.ending.card.unwrap();
    assert_eq!(
        (card.seconds, card.fade_in, card.fade_out),
        (1.85, 0.333, 0.0)
    );
    assert_eq!(built("ending", "handle").preset.ending.fade_out, None);
    // The glow card: the picture fades to black, the handle breathes in, stays and breathes out again (viapreneurs, DSkmPnOk6mG). Fade to card: the same with
    // the picture a little slower and the handle quicker (viapreneurs, DUJEhKvkyl3).
    let comes = |how: &str| choice_with("ending", "handle").with_pick("podcast", "cardIn", how);
    let glow = comes("glow").build("podcast").unwrap().preset.ending;
    let card = glow.card.unwrap();
    assert_eq!(
        (
            glow.fade_out,
            card.seconds,
            card.fade_in,
            card.fade_out,
            card.look
        ),
        (
            Some(0.166),
            2.55,
            0.47,
            0.5,
            Some(crate::clips::CardLook::Mark)
        )
    );
    assert_eq!(
        built("ending", "handle").preset.ending.card.unwrap().look,
        None
    );
    let fade = comes("fade").build("podcast").unwrap().preset.ending;
    let card = fade.card.unwrap();
    assert_eq!(
        (fade.fade_out, card.seconds, card.fade_in, card.fade_out),
        (Some(0.2), 2.5, 0.27, 0.2)
    );
    // Both are the person's own handle on black, and are refused without one.
    for ending in ["glow", "fade"] {
        let mut choice = comes(ending);
        choice.handle = None;
        assert_eq!(
            Problem::of(&choice.check("podcast").unwrap_err()).message,
            "The handle card needs your handle.",
            "{ending}"
        );
        choice.handle = Some("@samrivera".into());
        choice.set("music", "none");
        let mut clip = made();
        Styler::new(
            Path::new("/no/such/home"),
            choice.build("podcast").unwrap(),
            &choice,
        )
        .unwrap()
        .put_on(&mut clip)
        .unwrap();
        let ending = &clip.recipe.as_ref().unwrap().ending;
        assert_eq!(
            ending.card.as_ref().unwrap().text.as_deref(),
            Some("@samrivera")
        );
        assert!(ending.fade_out.is_some() && ending.card.as_ref().unwrap().fade_out > 0.0);
    }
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
    assert!(steady.preset.steady_music && steady.preset.music.as_ref().unwrap().rise.is_none());
    // A rise ends where the choice's numbers say (dB against the voice, seconds), and the volume is the most the bed sits under the voice.
    let mut rising = choice_with("music", "rise");
    rising.music_volume = -14.0;
    rising.music_peak = -3.0;
    rising.music_rise = 7.0;
    let music = rising.build("podcast").unwrap().preset.music.unwrap();
    assert_eq!(
        (music.level, music.rise),
        (
            -14.0,
            Some(Rise {
                peak: -3.0,
                seconds: 7.0
            })
        )
    );
    assert!(!rising.build("podcast").unwrap().preset.steady_music);
    // The default volume leaves the clip's own mood and language level alone: it is -6, which no mood sits above.
    assert_eq!(built("music", "rise").preset.music.unwrap().level, -6.0);
    // Emphasis, and the follow badge and the logo.
    assert_eq!(built("emph", "none").preset.emph, None);
    assert_eq!(built("emph", "zoom").preset.emph, Some(Emph::Zoom));
    assert_eq!(built("emph", "shake").preset.emph, Some(Emph::Shake));
    assert_eq!(
        built("ending", "follow").preset.ending.follow,
        Some(FollowBadge::default())
    );
    let logo = built("watermark", "logo");
    assert!(
        logo.preset.ending.watermark
            && logo
                .watermark
                .as_deref()
                .is_some_and(|path| path.ends_with("logo.png"))
    );
    assert!(
        built("watermark", "none").watermark.is_none()
            && !built("watermark", "none").preset.ending.watermark
    );

    // How the shots with two, three and four people are shown, shapes, backgrounds, padding and the teal look are recipe fields; the layout is the one-person
    // frame's, which every shot with one person keeps.
    use crate::clips::{Group, Several};
    for (group, value, several) in [
        (
            "frame2",
            "stacked",
            Several {
                two: Some(Group::Stacked),
                three: Some(Group::Speaker),
                four: Some(Group::Speaker),
            },
        ),
        (
            "frame2",
            "side",
            Several {
                two: Some(Group::Side),
                three: Some(Group::Speaker),
                four: Some(Group::Speaker),
            },
        ),
        (
            "frame2",
            "pip",
            Several {
                two: Some(Group::Pip),
                three: Some(Group::Speaker),
                four: Some(Group::Speaker),
            },
        ),
        (
            "frame2",
            "speaker",
            Several {
                two: Some(Group::Speaker),
                three: Some(Group::Speaker),
                four: Some(Group::Speaker),
            },
        ),
        (
            "frame3",
            "stacked",
            Several {
                two: Some(Group::Whole),
                three: Some(Group::Stacked),
                four: Some(Group::Speaker),
            },
        ),
        (
            "frame4",
            "grid",
            Several {
                two: Some(Group::Whole),
                three: Some(Group::Speaker),
                four: Some(Group::Grid),
            },
        ),
    ] {
        let made = built(group, value);
        assert_eq!(
            made.layout.as_deref(),
            Some("band_on_black"),
            "{group} {value}"
        );
        assert_eq!(
            (made.preset.frame, made.preset.several),
            (Some(Framing::Centered), several),
            "{group} {value}"
        );
    }
    assert_eq!(built("frame", "solo").preset.frame, Some(Framing::Solo));
    assert_eq!(built("size", "1:1").preset.size, Some(Shape::Square));
    assert_eq!(built("size", "4:5").preset.size, Some(Shape::Portrait));
    assert_eq!(built("size", "9:16").preset.size, None);
    assert_eq!(built("pad", "p").preset.pad, Some(Pad::Padded));
    assert_eq!(built("pad", "r").preset.pad, Some(Pad::Rounded));
    assert_eq!(built("pad", "c").preset.pad, Some(Pad::Corners));
    assert_eq!(built("pad", "0").preset.pad, None);
    // The window frames are the solo crop with the frame said in the recipe, which is what puts it in a window.
    for (value, frame) in [("tall", Framing::Tall), ("square", Framing::Square)] {
        let made = built("frame", value);
        assert_eq!(
            (made.layout.as_deref(), made.preset.frame),
            (Some("speaker_focus"), Some(frame)),
            "{value}"
        );
    }
    // The caption looks, places and plain headlines made for them.
    for (value, style) in [
        ("glowslant", "glow_slant"),
        ("glowone", "glow_word"),
        ("glowcaps", "glow_caps"),
        ("smallcaps", "small_caps"),
        ("soft", "soft"),
        ("softyellow", "soft_yellow"),
        ("serifglow", "serif_glow"),
    ] {
        assert_eq!(
            built("capLook", value).preset.captions.style.as_deref(),
            Some(style)
        );
    }
    assert_eq!(
        built("capPos", "low").preset.captions.place,
        Some(CaptionPlace::Low)
    );
    assert_eq!(
        built("capPos", "chest").preset.captions.place,
        Some(CaptionPlace::Chest)
    );
    let bar = |look, emoji: Option<&str>| {
        Some(Title::Bar {
            text: None,
            emoji: emoji.map(String::from),
            highlight: None,
            look: Some(look),
            place: None,
        })
    };
    assert_eq!(
        built("headline", "plain").preset.title,
        bar(TitleLook::Plain, None)
    );
    assert_eq!(
        built("headline", "plainemoji").preset.title,
        bar(TitleLook::Plain, Some("skull"))
    );
    assert_eq!(
        built("headline", "plaincaps").preset.title,
        bar(TitleLook::PlainCaps, Some("skull"))
    );
    // The looks of the second reel study: eight caption looks, the soft fade-in, two places, the two-line serif title and the emoji that pops up.
    for (value, style) in [
        ("scriptaccent", "script_accent"),
        ("redwall", "red_wall"),
        ("bigword", "big_word"),
        ("giantcaps", "giant_caps"),
        ("thinside", "thin_beside"),
        ("scatter", "scatter"),
        ("floating", "floating"),
        ("stackglow", "stack_glow"),
        ("creamside", "cream_side"),
        ("tinyword", "tiny_word"),
    ] {
        assert_eq!(
            built("capLook", value).preset.captions.style.as_deref(),
            Some(style)
        );
    }
    assert_eq!(
        built("capAnim", "softin").preset.captions.anim,
        Some(CaptionAnim::Softin)
    );
    // The looks that need the speaker cut out: words behind the speaker, a line round them (as filmed when not chosen), and the head window with its drawn background.
    assert_eq!(
        built("capPos", "behind").preset.captions.place,
        Some(CaptionPlace::Behind)
    );
    assert_eq!(built("cutout", "none").preset.cutout, None);
    assert_eq!(
        built("cutout", "outline").preset.cutout,
        Some(crate::clips::Cutout {
            outline: "#ffffff".into(),
            dim: 0.0
        })
    );
    assert_eq!(
        built("cutout", "outlinedim").preset.cutout,
        Some(crate::clips::Cutout {
            outline: "#ffffff".into(),
            dim: 0.45
        })
    );
    let head = crate::process::with_home("studio-head", || {
        StyleChoice::default()
            .with_pick("podcast", "frame", "head")
            .build("podcast")
            .unwrap()
    });
    assert_eq!(
        (head.preset.frame, head.layout.as_deref()),
        (Some(Framing::Head), Some("speaker_focus"))
    );
    assert!(
        matches!(&head.preset.bg, Some(crate::clips::Background::Image { file }) if file.ends_with("art/head-1.png") && std::path::Path::new(file).is_file()),
        "{:?}",
        head.preset.bg
    );
    // The drawn head is for its own frame, and a card shows the picture as filmed.
    let mut alone = StyleChoice::default();
    alone.set("bg", "head");
    assert!(alone
        .check("podcast")
        .unwrap_err()
        .to_string()
        .contains("Head window frame"));
    assert!(StyleChoice::default()
        .with_pick("podcast", "bg", "head")
        .check("podcast")
        .is_ok());
    let mut carded = StyleChoice::default().with_pick("podcast", "template", "xlight");
    carded.set("cutout", "outline");
    assert!(carded
        .check("podcast")
        .unwrap_err()
        .to_string()
        .contains("as filmed"));
    // The speaker is put back as a square piece of one picture: no line with a round window or rounded corners, no words behind with several pictures.
    let refused = |sets: &[(&str, &str)]| {
        let mut choice = StyleChoice::default();
        for (group, value) in sets {
            assert!(choice.set(group, value));
        }
        choice.check("podcast").err().map(|error| error.to_string())
    };
    assert!(refused(&[("cutout", "outline"), ("frame2", "pip")])
        .unwrap()
        .contains("round window"));
    assert!(refused(&[("cutout", "outline"), ("pad", "r")])
        .unwrap()
        .contains("square corners"));
    assert!(refused(&[("cutout", "outline"), ("pad", "c")])
        .unwrap()
        .contains("square corners"));
    assert_eq!(
        refused(&[("cutout", "outline"), ("pad", "p"), ("frame2", "stacked")]),
        None
    );
    for (group, value) in [
        ("frame2", "stacked"),
        ("frame2", "pip"),
        ("frame3", "stacked"),
        ("frame4", "grid"),
    ] {
        assert!(
            refused(&[
                ("capLook", "giantcaps"),
                ("capPos", "behind"),
                (group, value)
            ])
            .unwrap()
            .contains("Words behind the speaker need one picture."),
            "{group} {value}"
        );
    }
    assert_eq!(
        refused(&[
            ("capLook", "giantcaps"),
            ("capPos", "behind"),
            ("frame2", "whole"),
            ("frame3", "speaker")
        ]),
        None
    );
    // With the captions off there are no words to cut into pieces.
    assert_eq!(
        refused(&[
            ("capLook", "none"),
            ("capPos", "behind"),
            ("frame2", "stacked")
        ]),
        None
    );
    assert_eq!(
        built("capPos", "beside").preset.captions.place,
        Some(CaptionPlace::Beside)
    );
    assert_eq!(
        built("capPos", "banner").preset.captions.place,
        Some(CaptionPlace::Banner)
    );
    assert_eq!(
        built("headline", "seriftwo").preset.title,
        bar(TitleLook::SerifTwo, None)
    );
    assert_eq!(built("emph", "laugh").preset.emph, Some(Emph::Laugh));
    assert_eq!(built("emph", "skull").preset.emph, Some(Emph::Skull));
    assert_eq!(
        built("capAnim", "lightup").preset.captions.anim,
        Some(CaptionAnim::Lightup)
    );
    assert_eq!(built("emph", "line").preset.emph, Some(Emph::Line));
    assert_eq!(
        built("emph", "lineskull").preset.emph,
        Some(Emph::LineSkull)
    );
    assert_eq!(built("look", "teal").preset.look.as_deref(), Some("teal"));
    let mut own = choice_with("bg", "color");
    own.bg_colour = Some("#1f3a5f".into());
    assert_eq!(
        own.build("podcast").unwrap().preset.bg,
        Some(Behind::Colour {
            colour: "#1f3a5f".into()
        })
    );
    let mut gradient = choice_with("bg", "gradient");
    gradient.bg_from = Some("#2b1055".into());
    gradient.bg_to = Some("#7597de".into());
    assert_eq!(
        gradient.build("podcast").unwrap().preset.bg,
        Some(Behind::Gradient {
            from: "#2b1055".into(),
            to: "#7597de".into()
        })
    );
    assert_eq!(built("bg", "black").preset.bg, None);
    // And the recipe the clip gets has them.
    let preset = built("pad", "r").preset;
    let recipe = recipes::recipe_of(&preset, &openings(), &Customise::default()).unwrap();
    assert_eq!(
        (recipe.pad, recipe.size, recipe.frame),
        (Some(Pad::Rounded), None, Some(Framing::Centered))
    );
}

#[test]
fn a_rise_that_does_not_end_louder_than_the_bed_sits_and_a_logo_that_is_missing_are_refused_in_plain_words(
) {
    let mut choice = choice_with("music", "rise");
    choice.music_volume = -6.0;
    choice.music_peak = -6.0;
    assert!(refused(&choice, "podcast")
        .message
        .contains("rise to louder"));
    // The same numbers are fine for a steady bed, which has no peak.
    choice.set("music", "steady");
    choice.check("podcast").unwrap();

    let mut choice = choice_with("watermark", "logo");
    choice.logo = None;
    assert!(refused(&choice, "podcast")
        .message
        .contains("needs your logo"));
    choice.logo = Some("relative/logo.png".into());
    assert!(refused(&choice, "podcast")
        .message
        .contains("not a picture"));
    choice.logo = Some("/Users/me/logo.gif".into());
    assert!(refused(&choice, "podcast")
        .message
        .contains("not a picture"));
    // Checked, but the file is not there: it is said when the style is made, not when it is saved.
    choice.logo = Some("/no/such/logo.png".into());
    choice.check("podcast").unwrap();
    assert!(choice
        .build("podcast")
        .unwrap_err()
        .to_string()
        .contains("not where it was"));
    // The same for a card with the logo on it, which is the card of the handle with the picture in its place.
    let mut card = choice_with("ending", "logocard");
    let built = card.build("podcast").unwrap();
    assert!(
        built
            .card_logo
            .as_deref()
            .is_some_and(|path| path.ends_with("logo.png"))
            && built.handle.is_none()
            && built.watermark.is_none()
    );
    assert_eq!(
        built
            .preset
            .ending
            .card
            .as_ref()
            .map(|card| (card.seconds, card.fade_in)),
        Some((1.85, 0.333))
    );
    card.logo = None;
    assert_eq!(
        refused(&card, "podcast").message,
        "The logo card needs your logo."
    );
    // Another ending needs no logo.
    let mut choice = choice_with("ending", "follow");
    choice.logo = None;
    choice.check("podcast").unwrap();
}

#[test]
fn the_moves_end_up_on_the_clip_and_a_clip_whose_style_has_none_of_them_is_as_it_always_was() {
    let home = Path::new("/no/such/home");
    let put = |choice: &StyleChoice, clip: &mut ClipFile| {
        Styler::new(home, choice.build("podcast").unwrap(), &choice)
            .unwrap()
            .put_on(clip)
            .unwrap();
    };
    // The default style: nothing about the new options is written on the clip, so that its clip file and its render are what they were.
    let mut plain = made();
    let mut choice = StyleChoice::default();
    choice.set("music", "none");
    put(&choice, &mut plain);
    let written = serde_json::to_value(plain.recipe.as_ref().unwrap()).unwrap();
    assert!(
        written.get("emph").is_none()
            && written.get("cuts").is_none()
            && written["ending"].get("follow").is_none()
            && written["ending"].get("logo").is_none(),
        "{written}"
    );
    assert!(
        plain
            .effects
            .iter()
            .all(|effect| effect.kind == EffectKind::Look)
            && plain.music.is_none()
    );

    // Zoom punch and shake: effects the rules made, at the clip's big moments, written with the choice on the recipe.
    for (name, kind, emph) in [
        ("zoom", EffectKind::Zoom, Emph::Zoom),
        ("shake", EffectKind::Shake, Emph::Shake),
    ] {
        let mut clip = made();
        let mut choice = StyleChoice::default();
        choice.set("music", "none");
        choice.set("emph", name);
        put(&choice, &mut clip);
        assert_eq!(clip.recipe.as_ref().unwrap().emph, Some(emph));
        let made_by_rules: Vec<_> = clip
            .effects
            .iter()
            .filter(|effect| effect.kind == kind)
            .collect();
        assert_eq!(
            made_by_rules.len(),
            1,
            "the clip has one big moment: its strongest line"
        );
        assert_eq!(made_by_rules[0].source, EffectSource::Auto);
        // Back to none: the effects go and the choice with them.
        choice.set("emph", "none");
        put(&choice, &mut clip);
        assert!(
            clip.effects.iter().all(|effect| effect.kind != kind)
                && clip.recipe.as_ref().unwrap().emph.is_none()
        );
    }

    // Follow badge and logo: on the recipe's ending, where the captions draw them.
    let mut clip = made();
    let mut choice = choice_with("ending", "follow");
    choice.set("music", "none");
    put(&choice, &mut clip);
    assert_eq!(
        clip.recipe.as_ref().unwrap().ending.follow,
        Some(FollowBadge::default())
    );
    let mut choice = choice_with("watermark", "logo");
    choice.set("music", "none");
    let path = choice.logo.clone().unwrap();
    put(&choice, &mut clip);
    let ending = &clip.recipe.as_ref().unwrap().ending;
    assert_eq!(
        (
            ending.follow.is_none(),
            ending.logo.as_ref().and_then(|logo| logo.image.clone())
        ),
        (true, Some(path))
    );
}

/// The options taken from the first reel study: what each is in the engine, that a clip without them is as it always was, that each comes off again, and
/// the words a person is given where one cannot work.
#[test]
fn the_options_from_the_reel_study_are_recipe_fields_and_an_effect_and_leave_every_other_clip_as_it_was(
) {
    let home = Path::new("/no/such/home");
    let put = |choice: &StyleChoice, clip: &mut ClipFile| {
        Styler::new(home, choice.build("podcast").unwrap(), choice)
            .unwrap()
            .put_on(clip)
            .unwrap();
    };
    let built = |group: &str, value: &str| choice_with(group, value).build("podcast").unwrap();
    // What each is in the engine's words.
    assert_eq!(
        built("capPos", "top").preset.captions.place,
        Some(CaptionPlace::Top)
    );
    assert_eq!(
        built("capLook", "story").preset.captions.style.as_deref(),
        Some("story")
    );
    assert_eq!(
        built("capLook", "glowphrase")
            .preset
            .captions
            .style
            .as_deref(),
        Some("glow_phrase")
    );
    assert_eq!(built("look", "film").preset.look.as_deref(), Some("film"));
    assert_eq!(built("cuts", "leak").preset.cuts, Some(Cuts::Leak));
    assert_eq!(built("cuts", "hard").preset.cuts, None);
    // The dissolve, the slide and the dip are recipe fields too, drawn by the export on the picture: one of them at a time, since they are one choice.
    for (option, cuts) in [
        ("dissolve", Cuts::Dissolve),
        ("slide", Cuts::Slide),
        ("dip", Cuts::Dip),
    ] {
        assert_eq!(built("cuts", option).preset.cuts, Some(cuts), "{option}");
        let mut choice = choice_with("cuts", option);
        choice.set("music", "none");
        let mut clip = made();
        put(&choice, &mut clip);
        assert_eq!(clip.recipe.as_ref().unwrap().cuts, Some(cuts));
        assert!(
            clip.effects.iter().all(
                |effect| effect.source != EffectSource::Auto || effect.kind == EffectKind::Look
            ),
            "{option} adds no effect"
        );
    }
    let push = built("emph", "pushin").preset;
    assert_eq!(
        (
            push.emph,
            push.effects.len(),
            push.effects[0].kind.as_str(),
            push.effects[0].from
        ),
        (None, 1, "push_in", Some(0.0))
    );
    // Captions near the top draw the solo picture over the whole frame, as the other places over the picture do.
    let mut top = choice_with("capPos", "top");
    top.set("music", "none");
    let mut clip = made();
    put(&top, &mut clip);
    assert!(clip.recipe.as_ref().unwrap().captions_on_picture());
    // The slow push-in is one effect over the whole clip, made by the rules, and it comes off with the choice; the light leak is a recipe field only.
    let mut choice = choice_with("emph", "pushin");
    choice.set("cuts", "leak");
    choice.set("music", "none");
    let mut clip = made();
    put(&choice, &mut clip);
    let pushes: Vec<_> = clip
        .effects
        .iter()
        .filter(|effect| effect.kind == EffectKind::PushIn)
        .collect();
    assert_eq!(pushes.len(), 1);
    assert_eq!(
        (pushes[0].start, pushes[0].end, pushes[0].source),
        (
            clip.kept[0].start,
            clip.kept[clip.kept.len() - 1].end,
            EffectSource::Auto
        )
    );
    assert_eq!(clip.recipe.as_ref().unwrap().cuts, Some(Cuts::Leak));
    assert!(clip
        .effects
        .iter()
        .all(|effect| effect.kind != EffectKind::Flash && effect.kind != EffectKind::Zoom));
    choice.set("emph", "none");
    choice.set("cuts", "hard");
    put(&choice, &mut clip);
    assert!(
        clip.effects
            .iter()
            .all(|effect| effect.kind != EffectKind::PushIn)
            && clip.recipe.as_ref().unwrap().cuts.is_none()
    );
    // Not chosen: the clip is what the same choice made before the options were in the list.
    let mut plain = made();
    let mut usual = StyleChoice::default();
    usual.set("music", "none");
    put(&usual, &mut plain);
    let written = serde_json::to_value(plain.recipe.as_ref().unwrap()).unwrap();
    assert!(
        written.get("cuts").is_none()
            && written["captions"]
                .get("place")
                .is_none_or(|place| place == "below"),
        "{written}"
    );
    assert!(plain
        .effects
        .iter()
        .all(|effect| effect.kind == EffectKind::Look));
    // Podcast Punch is what it was.
    assert_eq!(
        StyleChoice::of_style("punch").unwrap(),
        StyleChoice::default()
    );
    assert_eq!(
        (
            StyleChoice::default().cuts.as_str(),
            StyleChoice::default().cap_pos.as_str(),
            StyleChoice::default().emph.as_str()
        ),
        ("hard", "below", "none")
    );
    // The three ready-made styles use the new options and are told by their tags.
    for (id, wanted) in [
        ("story_top", "top"),
        ("glow_film", "film"),
        ("slow_leak", "leak"),
    ] {
        let choice = StyleChoice::of_style(id).unwrap();
        choice
            .check("podcast")
            .unwrap_or_else(|error| panic!("{id}: {error:#}"));
        assert!(
            [
                choice.cap_pos.as_str(),
                choice.look.as_str(),
                choice.cuts.as_str()
            ]
            .contains(&wanted),
            "{id} uses {wanted}"
        );
        assert!(!catalog().style(id).unwrap().tags.is_empty());
    }
    // Where it cannot work, it is refused in words a person can follow, and the window switches it off.
    for (group, value) in [("template", "xlight"), ("template", "news")] {
        let mut choice = choice_with(group, value);
        choice.set("capPos", "top");
        let problem = refused(&choice, "podcast");
        assert!(
            problem.message.contains("captions under the picture")
                && problem
                    .fix
                    .as_deref()
                    .is_some_and(|fix| fix.contains("Pick Below")),
            "{value}: {}",
            problem.message
        );
    }
    // People cut out of a shot go with any place for the captions: full screen with captions under the face and two people stacked is one choice.
    for (group, value) in [
        ("frame2", "stacked"),
        ("frame2", "pip"),
        ("frame3", "stacked"),
        ("frame4", "grid"),
    ] {
        let mut choice = choice_with(group, value);
        choice.set("frame", "solo");
        choice.set("capPos", "chest");
        choice
            .check("podcast")
            .unwrap_or_else(|error| panic!("{group} {value}: {error:#}"));
    }
}

#[test]
fn a_clip_with_a_bed_gets_a_rise_from_the_rise_style_and_loses_it_again_from_the_steady_one() {
    let home = Path::new("/no/such/home");
    let mut clip = made();
    let mut own = Music::new("a-song");
    own.level = -13.0;
    own.offset = 12.5;
    clip.set_music(own.clone()).unwrap();
    let mut rise = StyleChoice::default();
    rise.set("music", "rise");
    rise.music_volume = -14.0;
    rise.music_peak = -2.0;
    rise.music_rise = 6.0;
    Styler::new(home, rise.build("podcast").unwrap(), &rise)
        .unwrap()
        .put_on(&mut clip)
        .unwrap();
    // The song, where it starts (its drop on the clip's peak) and its level are the clip's own; only the rise is added.
    let music = clip.music.clone().unwrap();
    assert_eq!(
        (music.track.as_str(), music.offset, music.level),
        ("a-song", 12.5, -13.0)
    );
    assert_eq!(
        music.rise,
        Some(Rise {
            peak: -2.0,
            seconds: 6.0
        })
    );
    assert_eq!(music.fault(), None);
    Styler::new(
        home,
        StyleChoice::default().build("podcast").unwrap(),
        &StyleChoice::default(),
    )
    .unwrap()
    .put_on(&mut clip)
    .unwrap();
    assert_eq!(
        clip.music,
        Some(own),
        "steady again: the bed as it was before the rise"
    );
    // A style that says nothing of the music leaves a rise alone.
    let mut rising = made();
    let mut bed = Music::new("a-song");
    bed.level = -13.0;
    bed.rise = Some(Rise::default());
    rising.set_music(bed.clone()).unwrap();
    let mut punch = recipes::preset(home, "podcast_punch").unwrap();
    punch.music = None;
    let recipe = recipes::recipe_of(&punch, &openings(), &Customise::default()).unwrap();
    recipes::apply(&mut rising, &punch, recipe, None, &[]).unwrap();
    assert_eq!(rising.music, Some(bed));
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
    // The studio says the frame out loud (the whole shot, in every shot), which Podcast Punch leaves to the layout.
    assert_eq!(
        (ours.frame.take(), std::mem::take(&mut ours.several).two),
        (Some(Framing::Centered), Some(crate::clips::Group::Whole))
    );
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
    (ours.frame, ours.several) = (None, Default::default());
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
    let mut styler = Styler::new(
        Path::new("/no/such/home"),
        choice.build("podcast").unwrap(),
        &choice,
    )
    .unwrap();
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
    let mut styler = Styler::new(
        Path::new("/no/such/home"),
        choice.build("podcast").unwrap(),
        &choice,
    )
    .unwrap();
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
    assert_eq!(
        serde_json::to_value(&recipe).unwrap()["captions"]["off"],
        true
    );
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
    // A card shows the whole picture in its window; another frame is refused, not quietly dropped.
    assert!(built("xlight", &|choice| {
        choice.set("frame", "solo");
    })
    .unwrap_err()
    .to_string()
    .contains("needs the Whole shot frame"));
    // Its page covers all the rest of the frame, so padding round the picture and a background behind it are refused too, not accepted and hidden.
    for card in ["xlight", "xdark", "news"] {
        for pad in ["p", "r"] {
            let said = built(card, &|choice| {
                choice.set("pad", pad);
            })
            .unwrap_err()
            .to_string();
            assert!(
                said.contains("page of its own") && said.contains("padding"),
                "{card} {pad}: {said}"
            );
        }
        for background in ["blur", "color", "gradient", "image"] {
            let said = built(card, &|choice| {
                choice.set("bg", background);
            })
            .unwrap_err()
            .to_string();
            assert!(
                said.contains("page of its own") && said.contains("background"),
                "{card} {background}: {said}"
            );
        }
    }
    // A sticker goes over the picture, which is drawn as usual: padding and a background go with it.
    assert!(built("tiktok", &|choice| {
        choice.set("pad", "r");
        choice.set("bg", "blur");
    })
    .is_ok());
    let post = built("xlight", &nothing).unwrap();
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
    // A sticker goes over the full-frame picture; another frame is refused, not quietly dropped.
    for sticker in ["tiktok", "poll", "comment"] {
        assert_eq!(
            built(sticker, &nothing).unwrap().layout.as_deref(),
            Some("speaker_focus"),
            "{sticker}"
        );
        assert!(
            built(sticker, &|choice| {
                choice.set("frame", "centered");
            })
            .unwrap_err()
            .to_string()
            .contains("needs the Full screen frame"),
            "{sticker}"
        );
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
    assert!(
        no_name.message.contains("name and your handle"),
        "{}",
        no_name.message
    );
    assert!(said("xdark", &|choice| choice.handle = Some("  ".into()))
        .message
        .contains("handle"));
    assert!(said("xlight", &|choice| choice.name = Some("x".repeat(31)))
        .message
        .contains("too long"));
    assert!(said("comment", &|choice| choice.comment_text = None)
        .message
        .contains("needs the comment"));
    assert!(said("comment", &|choice| choice.comment_text =
        Some("x".repeat(121)))
    .message
    .contains("too long"));
    assert!(said("poll", &|choice| choice.poll_a = Some("x".repeat(25)))
        .message
        .contains("first answer"));
    // The cards that have no words of the person's own need none.
    for template in ["news", "tiktok", "poll"] {
        StyleChoice::default()
            .with_pick("podcast", "template", template)
            .check("podcast")
            .unwrap();
    }
}

#[test]
fn a_card_is_for_the_tall_frame_only_and_says_so() {
    let mut choice = choice_with("template", "news");
    choice.check("podcast").unwrap();
    choice.size = "1:1".into();
    let said = refused(&choice, "podcast");
    assert!(
        said.message.contains("made for the tall 9:16 frame"),
        "{}",
        said.message
    );
    // A sticker has no such limit: it is drawn over whatever picture there is.
    let mut sticker = choice_with("template", "tiktok");
    sticker.size = "4:5".into();
    sticker.check("podcast").unwrap();
}

#[test]
fn choices_that_would_quietly_overrule_each_other_are_refused_and_switched_off_in_the_window() {
    let usual = StyleChoice::default();
    assert!(usual.blocked("podcast").is_empty());
    let plain = |choice: &StyleChoice| Problem::of(&choice.check("podcast").unwrap_err()).message;
    // A card has the Whole shot frame in every shot, the tall size and captions below; a sticker the Full screen frame, following the speaker.
    let card = choice_with("template", "xlight");
    assert_eq!(
        (
            card.frame.as_str(),
            card.size.as_str(),
            card.cap_pos.as_str()
        ),
        ("centered", "9:16", "below")
    );
    assert_eq!(
        (
            card.frame2.as_str(),
            card.frame3.as_str(),
            card.frame4.as_str()
        ),
        ("whole", "whole", "whole")
    );
    card.check("podcast").unwrap();
    for (group, value, words) in [
        ("frame2", "pip", "whole shot in its window"),
        ("frame", "solo", "needs the Whole shot frame"),
        ("size", "4:5", "tall 9:16"),
        ("capPos", "over", "under the picture"),
    ] {
        let mut wrong = card.clone();
        wrong.set(group, value);
        assert!(
            plain(&wrong).contains(words),
            "{group} {value}: {}",
            plain(&wrong)
        );
        // The window cannot pick it now, and says why.
        let blocked = card.blocked("podcast");
        let found = blocked
            .iter()
            .find(|entry| entry.group == group && entry.option == value)
            .unwrap_or_else(|| panic!("{group}:{value} is not switched off"));
        assert!(found.reason.contains(words), "{}", found.reason);
    }
    // The same card can be picked from the usual choice, and from one with another frame, size and captions place: it brings what it needs.
    let mut other = usual.clone();
    other.set("frame", "tall");
    other.set("frame2", "stacked");
    other.set("size", "1:1");
    other.set("capPos", "middle");
    assert!(other
        .blocked("podcast")
        .iter()
        .all(|entry| !(entry.group == "template" && entry.option == "xlight")));
    (other.name, other.handle) = (Some("Sam Rivera".into()), Some("@samrivera".into()));
    other
        .with_pick("podcast", "template", "xlight")
        .check("podcast")
        .unwrap();
    // The glowing line is made of the captions over the picture: with the captions off, or on a card's page, it is refused and switched off, with the reason.
    for (group, value, words) in [
        ("capLook", "none", "the captions are off"),
        ("template", "news", "on its page"),
    ] {
        let base = choice_with(group, value);
        for line in ["line", "lineskull"] {
            let mut wrong = base.clone();
            wrong.set("emph", line);
            assert!(
                plain(&wrong).contains(words),
                "{value} {line}: {}",
                plain(&wrong)
            );
            let found = base
                .blocked("podcast")
                .into_iter()
                .find(|entry| entry.group == "emph" && entry.option == line)
                .unwrap_or_else(|| panic!("emph:{line} is not switched off with {value}"));
            assert!(found.reason.contains(words), "{}", found.reason);
        }
    }
    choice_with("emph", "lineskull").check("podcast").unwrap();
    let hook = choice_with("template", "tiktok");
    assert_eq!(
        (
            hook.frame.as_str(),
            hook.frame2.as_str(),
            hook.frame4.as_str()
        ),
        ("solo", "speaker", "speaker")
    );
    assert!(plain(&{
        let mut wrong = hook.clone();
        wrong.set("frame", "centered");
        wrong
    })
    .contains("needs the Full screen frame"));
    assert!(plain(&{
        let mut wrong = hook.clone();
        wrong.set("frame2", "stacked");
        wrong
    })
    .contains("one full-screen picture"));
    assert!(hook
        .blocked("podcast")
        .iter()
        .any(|entry| entry.group == "frame2" && entry.option == "stacked"));
    // Without a card or a sticker every way of showing several people can be picked, wherever the captions are.
    let mut over = usual.clone();
    over.set("capPos", "over");
    assert!(over
        .blocked("podcast")
        .iter()
        .all(|entry| !entry.group.starts_with("frame")));
    // The logo is in the corner the headline takes on the square and portrait frames, and the news card has its banner there.
    let mut logo = choice_with("watermark", "logo");
    logo.check("podcast").unwrap();
    logo.size = "1:1".into();
    assert!(
        plain(&logo).contains("title sits where the watermark would go"),
        "{}",
        plain(&logo)
    );
    // At the bottom it is clear of the title.
    assert!(logo
        .with_pick("podcast", "markPos", "br")
        .check("podcast")
        .is_ok());
    assert!(logo
        .with_pick("podcast", "watermark", "none")
        .check("podcast")
        .is_ok());
    logo.headline = "off".into();
    logo.check("podcast").unwrap();
    let mut news = choice_with("template", "news");
    (news.watermark, news.logo) = ("logo".into(), choice_with("watermark", "logo").logo);
    assert!(plain(&news).contains("banner"), "{}", plain(&news));
    let tall = choice_with("watermark", "logo");
    let mut tall_square = tall.clone();
    tall_square.set("size", "4:5");
    assert!(tall_square.blocked("podcast").is_empty());
    assert!(tall
        .blocked("podcast")
        .iter()
        .any(|entry| entry.group == "template" && entry.option == "news"));
    // A choice that has a conflict already lists nothing (it is told when it is applied), and every ready-made podcast style is free of them.
    let mut wrong = card.clone();
    wrong.set("size", "1:1");
    assert!(wrong.blocked("podcast").is_empty());
    for style in catalog()
        .styles
        .iter()
        .filter(|style| style.kind == "podcast")
    {
        let mut choice = StyleChoice::of_style(&style.id).unwrap();
        // (The words a card needs are the person's own: the post card's name and handle, the comment a comment sticker answers.)
        (choice.name, choice.handle, choice.comment_text) = (
            Some("Sam Rivera".into()),
            Some("@samrivera".into()),
            Some("Is this actually true?".into()),
        );
        choice
            .check("podcast")
            .unwrap_or_else(|error| panic!("{}: {error:#}", style.id));
    }
    // Picking any ready option from the usual choice, with what it brings, never makes a conflict.
    for group in catalog().groups() {
        for option in group.options.iter().filter(|option| option.is_ready()) {
            let picked = choice_with(&group.id, &option.id);
            assert!(
                !picked.check("podcast").err().is_some_and(|error| [
                    "9:16",
                    "Whole shot",
                    "Full screen",
                    "captions",
                    "pictures"
                ]
                .iter()
                .any(|word| Problem::of(&error).message.contains(word))),
                "{}:{}",
                group.id,
                option.id
            );
        }
    }
}

#[test]
fn a_typed_thing_left_empty_is_the_same_as_one_left_out() {
    // The window sends what it has, and an empty box is an empty string: for the engine that is nothing typed.
    let blanked = |choice: &StyleChoice| {
        let mut empty = choice.clone();
        for field in [
            &mut empty.handle,
            &mut empty.logo,
            &mut empty.sub_line,
            &mut empty.bg_colour,
            &mut empty.bg_from,
            &mut empty.bg_to,
            &mut empty.bg_image,
            &mut empty.name,
            &mut empty.poll_question,
            &mut empty.poll_a,
            &mut empty.poll_b,
            &mut empty.comment_text,
        ] {
            field.get_or_insert_with(String::new);
        }
        empty
    };
    let mut tried = 0;
    for group in catalog().groups() {
        for option in group.options.iter().filter(|option| option.is_ready()) {
            for edit in [
                None,
                Some(|choice: &mut StyleChoice| {
                    (choice.handle, choice.name, choice.logo) = (None, None, None)
                }),
            ] {
                let mut choice = choice_with(&group.id, &option.id);
                if let Some(edit) = edit {
                    edit(&mut choice);
                }
                let empty = blanked(&choice);
                let said = |choice: &StyleChoice| {
                    choice
                        .check("podcast")
                        .map_err(|error| Problem::of(&error).message)
                };
                assert_eq!(said(&choice), said(&empty), "{}:{}", group.id, option.id);
                if said(&choice).is_ok() {
                    assert_eq!(
                        choice.build("podcast").unwrap(),
                        empty.build("podcast").unwrap(),
                        "{}:{}",
                        group.id,
                        option.id
                    );
                    tried += 1;
                }
            }
        }
    }
    assert!(tried > 40, "{tried}");
}

#[test]
fn the_research_file_of_reference_reels_names_options_of_the_list() {
    // The reels are research, not product: they are in their own file, keyed by "group:option".
    // The research folder is not part of the public source tree, so with no file there is nothing to check.
    let Ok(text) = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../research/studio/reference-reels.json"
    )) else {
        return;
    };
    let file: serde_json::Value = serde_json::from_str(&text).unwrap();
    let options = file["options"].as_object().unwrap();
    assert!(!options.is_empty());
    for name in options.keys() {
        let (group, option) = name.split_once(':').unwrap();
        assert!(
            catalog().option(group, option).is_some(),
            "{name} is not an option of the list"
        );
    }
}

#[test]
fn the_studios_music_numbers_agree_with_the_rules_a_clip_file_is_held_to() {
    let number = |id: &str| {
        catalog()
            .numbers()
            .find(|number| number.id == id)
            .unwrap_or_else(|| panic!("no number called {id}"))
    };
    let (volume, peak, rise) = (number("volume"), number("peak"), number("rise"));
    // What the studio offers is inside what a clip file accepts, and the usual rise is the clip file's own.
    assert!(
        crate::clips::LEVELS.contains(&volume.min) && crate::clips::LEVELS.contains(&volume.max)
    );
    assert!(
        crate::clips::RISE_PEAKS.contains(&peak.min)
            && crate::clips::RISE_PEAKS.contains(&peak.max)
    );
    assert_eq!(
        (rise.min, rise.max),
        (
            *crate::clips::RISE_LENGTHS.start(),
            *crate::clips::RISE_LENGTHS.end()
        )
    );
    let usual = crate::clips::Rise::default();
    assert_eq!((peak.default, rise.default), (usual.peak, usual.seconds));
}

#[test]
fn the_choice_is_recorded_on_the_clip_in_the_same_edit_and_goes_with_it_and_not_into_the_recipe() {
    let mut choice = StyleChoice::default();
    choice.set("music", "none");
    choice.set("look", "dark");
    choice.set("capAnim", "popin");
    let mut clip = made();
    let home = Path::new("/no/such/home");
    Styler::new(home, choice.build("podcast").unwrap(), &choice)
        .unwrap()
        .put_on(&mut clip)
        .unwrap();
    // As the person chose it, in the same one edit as the style (so undoing the style takes the record with it).
    assert_eq!(clip.steps.len(), 1);
    assert_eq!(
        serde_json::from_value::<StyleChoice>(clip.studio_choice.clone().unwrap()).unwrap(),
        choice
    );
    // Not in the recipe, which a render's fingerprint reads: the same choice recorded or not leaves the recipe the same.
    let recipe = serde_json::to_value(clip.recipe.as_ref().unwrap()).unwrap();
    assert!(
        !recipe.to_string().contains("studio_choice") && !recipe.to_string().contains("capAnim")
    );
    let mut undone = clip.clone();
    assert!(undone.undo().unwrap().is_some());
    assert_eq!(undone.studio_choice, None);
    assert_eq!(undone.recipe, None);
    // The same choice again changes nothing (no new step).
    let mut again = clip.clone();
    assert!(
        !Styler::new(home, choice.build("podcast").unwrap(), &choice)
            .unwrap()
            .put_on(&mut again)
            .unwrap()
    );
    assert_eq!(again.steps.len(), 1);
    // A word fixed does not make it stale; another look put on by an edit of the recipe does, and undoing that brings it back.
    let mut fixed = clip.clone();
    fixed
        .edit(vec![(
            "/words/0/fix".into(),
            Some(json!({"change": "text", "text": "We"})),
        )])
        .unwrap();
    assert!(fixed.studio_choice.is_some());
    let mut restyled = clip.clone();
    restyled
        .edit(vec![("/captions/style".into(), Some(json!("clean")))])
        .unwrap();
    assert_eq!(restyled.studio_choice, None);
    restyled.undo().unwrap();
    assert!(restyled.studio_choice.is_some());
    // A clip file written before there was a record still reads, and is written without one.
    let old = serde_json::to_string(&made()).unwrap();
    assert!(!old.contains("studio_choice"));
    assert_eq!(
        serde_json::from_str::<ClipFile>(&old)
            .unwrap()
            .studio_choice,
        None
    );
}

#[test]
fn best_moment_first_is_put_on_an_old_clip_with_its_moment_in_one_edit_and_undo_takes_both_back() {
    let home = Path::new("/no/such/home");
    let styled = |choice: &StyleChoice, clip: &mut ClipFile| {
        Styler::new(home, choice.build("gaming").unwrap(), choice)
            .unwrap()
            .put_on(clip)
            .unwrap()
    };
    let mut on = StyleChoice::defaults("gaming");
    on.set("music", "none");
    assert_eq!(on.best_first, "on");
    // A clip made before the moment was chosen has none; the style that shows it first chooses it by the rules, in the same edit and with no model request.
    let mut old = made();
    old.best_moment = None;
    assert!(styled(&on, &mut old));
    assert_eq!(old.steps.len(), 1);
    assert!(old.recipe.as_ref().unwrap().best_first);
    assert_eq!(
        old.best_moment.map(|moment| moment.by),
        Some(crate::clips::MomentBy::Rules)
    );
    // Undoing the style takes the switch and the moment back, in one step.
    let mut undone = old.clone();
    assert!(undone.undo().unwrap().is_some());
    assert_eq!((undone.recipe, undone.best_moment), (None, None));
    // The other way round: the moment a clip has is kept whoever chose it, and "from the beginning" leaves it where it is with nothing shown first.
    let mut off = on.clone();
    off.set("bestFirst", "off");
    let mut own = made();
    own.best_moment = Some(crate::clips::BestMoment {
        start: 20.0,
        end: 22.5,
        by: crate::clips::MomentBy::Manual,
    });
    assert!(styled(&on, &mut own));
    assert_eq!(
        own.best_moment.map(|moment| (moment.start, moment.by)),
        Some((20.0, crate::clips::MomentBy::Manual))
    );
    assert!(styled(&off, &mut own));
    assert!(!own.recipe.as_ref().unwrap().best_first);
    assert_eq!(own.best_moment.map(|moment| moment.start), Some(20.0));
    assert_eq!(own.lead(), None);
    assert_eq!(own.steps.len(), 2);
}

#[test]
fn how_a_clip_starts_is_the_default_for_a_style_saved_before_and_what_the_clip_has_for_a_clip() {
    // A choice saved before the group existed has no line for it: it reads as the default of a podcast, from the beginning (the hook is for gaming videos).
    let mut saved = serde_json::to_value(StyleChoice::default()).unwrap();
    saved.as_object_mut().unwrap().remove("bestFirst");
    let read: StyleChoice = serde_json::from_value(saved).unwrap();
    assert_eq!(read.best_first, "off");
    // The choice recorded on a clip that plays from its beginning says what the clip has, not the default.
    let mut clip = made();
    assert_eq!(read.clone().as_on(&clip).best_first, "off");
    clip.recipe =
        Some(serde_json::from_value(json!({"name": "studio", "best_first": true})).unwrap());
    assert_eq!(read.clone().as_on(&clip).best_first, "on");
    // The plain ready-made style has it off, and the others the kind's default.
    assert_eq!(StyleChoice::of_style("raw").unwrap().best_first, "off");
    assert_eq!(StyleChoice::defaults("gaming").best_first, "on");
}

#[test]
fn the_hook_is_on_by_default_for_gaming_only_and_no_other_kind_or_ready_made_style_builds_with_it()
{
    for kind in ["podcast", "gaming"] {
        let expected = if kind == "gaming" { "on" } else { "off" };
        assert_eq!(
            StyleChoice::defaults(kind).best_first,
            expected,
            "{kind} default"
        );
        assert_eq!(catalog().defaults[kind]["bestFirst"], expected);
        assert_eq!(
            StyleChoice::defaults(kind)
                .build(kind)
                .unwrap()
                .preset
                .best_first,
            kind == "gaming",
            "{kind} built"
        );
    }
    // The podcast default made into a clip's recipe opens with nothing, and so does every podcast ready-made style that does not say so.
    assert!(
        !StyleChoice::default()
            .build("podcast")
            .unwrap()
            .preset
            .best_first
    );
    for style in catalog()
        .styles
        .iter()
        .filter(|style| style.kind == "podcast")
    {
        assert_eq!(
            StyleChoice::of_style(&style.id).unwrap().best_first,
            "off",
            "{} opens with the best moment",
            style.id
        );
    }
    // A choice that says "on" for a podcast (saved before the hook was taken off podcasts, or recorded on an old clip) still builds without it.
    let mut stale = StyleChoice::default();
    stale.set("bestFirst", "on");
    assert!(!stale.build("podcast").unwrap().preset.best_first);
    // The ready-made podcast presets of the recipes do not turn it on either.
    for name in ["podcast_punch", "title_bar_podcast", "dark_one_word"] {
        assert!(
            !recipes::preset(Path::new("/no/such/home"), name)
                .unwrap()
                .best_first,
            "{name}"
        );
    }
}

/// The list as the engine serves it to the window (`style_catalog`): the file the mock engine in the window reads, so that the mock has no copy of what the
/// engine works out (a ready-made style's status, the limits of typed words). `UPDATE_FIXTURES=1 cargo test --lib studio::` writes it again.
const SERVED: &str = "../../apps/desktop/src/bridge/servedCatalog.json";

#[test]
fn the_list_the_window_is_served_is_the_file_the_mock_engine_reads() {
    let served = serde_json::to_string_pretty(&served("podcast")).unwrap() + "\n";
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(SERVED);
    if std::env::var_os("UPDATE_FIXTURES").is_some() {
        std::fs::write(&path, &served).unwrap();
    }
    assert!(std::fs::read_to_string(&path).is_ok_and(|have| have == served), "{SERVED} is not what the engine serves: run `UPDATE_FIXTURES=1 cargo test --lib studio::` and commit it");
}

/// What the list is served with for a gaming video besides the list itself (the kind, and what each pick brings along): the mock engine puts it on the list
/// above when the window asks for a gaming video's.
const SERVED_GAMING: &str = "../../apps/desktop/src/bridge/servedGaming.json";

#[test]
fn what_a_gaming_video_is_served_besides_the_list_is_the_file_the_mock_engine_reads() {
    let whole = serde_json::to_value(served("gaming")).unwrap();
    let served =
        serde_json::to_string_pretty(&json!({"kind": whole["kind"], "picks": whole["picks"]}))
            .unwrap()
            + "\n";
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(SERVED_GAMING);
    if std::env::var_os("UPDATE_FIXTURES").is_some() {
        std::fs::write(&path, &served).unwrap();
    }
    assert!(std::fs::read_to_string(&path).is_ok_and(|have| have == served), "{SERVED_GAMING} is not what the engine serves: run `UPDATE_FIXTURES=1 cargo test --lib studio::` and commit it");
}

#[test]
fn the_window_is_told_what_picking_each_option_brings_along_with_the_list() {
    let picks = served("podcast").picks;
    let set = |group: &str, option: &str| {
        picks
            .iter()
            .find(|pick| pick.group == group && pick.option == option)
            .map(|pick| pick.set.clone())
    };
    let all = |pairs: &[(&str, &str)]| {
        pairs
            .iter()
            .map(|(group, option)| (group.to_string(), option.to_string()))
            .collect::<BTreeMap<_, _>>()
    };
    let card = all(&[
        ("frame", "centered"),
        ("frame2", "whole"),
        ("frame3", "whole"),
        ("frame4", "whole"),
        ("size", "9:16"),
        ("capPos", "below"),
    ]);
    assert_eq!(set("template", "xlight"), Some(card.clone()));
    assert_eq!(set("template", "news"), Some(card));
    assert_eq!(
        set("template", "poll"),
        Some(all(&[
            ("frame", "solo"),
            ("frame2", "speaker"),
            ("frame3", "speaker"),
            ("frame4", "speaker")
        ]))
    );
    // How a shot with several people is shown needs nothing else.
    assert_eq!(set("frame2", "stacked"), None);
    // Only the options that need something are listed, and what they set is what `with_pick` does to any choice.
    assert_eq!(set("template", "none"), None);
    assert_eq!(set("frame", "solo"), None);
    for pick in &picks {
        let picked = choice_with(&pick.group, &pick.option);
        for (group, option) in &pick.set {
            assert_eq!(
                picked.get(group),
                Some(option.as_str()),
                "{}:{}",
                pick.group,
                pick.option
            );
        }
    }
}

/// What the engine writes into a clip for a choice (its recipe, caption look and effects), for about a dozen varied choices on one clip: the file the window's own
/// rebuilding of a clip from a choice (`previewClip`, in `apps/desktop/src/lib/studio.ts`) is checked against, so that the preview cannot drift from the export.
/// `UPDATE_FIXTURES=1 cargo test --lib studio::` writes it again.
const GUARD: &str = "../../apps/desktop/src/lib/studioGuard.json";

/// The clip the guard is made on: three kept stretches, and two punchlines apart enough for two emphasis moments.
fn guard_clip() -> ClipFile {
    let mut clip = made();
    clip.scorecard
        .as_mut()
        .unwrap()
        .punchlines
        .push(crate::picks::Punchline {
            kind: crate::picks::TagKind::Punchline,
            words: "honestly".into(),
            start: 15.5,
            end: 15.9,
        });
    clip
}

fn guard_choices() -> Vec<(&'static str, StyleChoice)> {
    let with = |picks: &[(&str, &str)]| {
        let mut choice = StyleChoice::default();
        for (group, option) in picks {
            choice = choice.with_pick("podcast", group, option);
        }
        choice
    };
    let mut handle_end = with(&[("ending", "handle")]);
    handle_end.handle = Some("@samrivera".into());
    let mut sub_line = with(&[("headline", "sub"), ("ending", "follow")]);
    sub_line.sub_line = Some("From the full episode".into());
    let mut logo = with(&[("watermark", "logo")]);
    logo.logo = Some(GUARD_LOGO.into());
    let mut post = with(&[("template", "xdark")]);
    (post.name, post.handle) = (Some("Sam Rivera".into()), Some("@samrivera".into()));
    let mut poll = with(&[("template", "poll")]);
    (poll.poll_question, poll.poll_a, poll.poll_b) =
        (Some("Cats or dogs?".into()), None, Some("Dogs".into()));
    let mut comment = with(&[("template", "comment"), ("capPos", "over")]);
    comment.comment_text = Some("  Is this actually true?  ".into());
    let mut gradient = with(&[
        ("bg", "gradient"),
        ("size", "1:1"),
        ("pad", "p"),
        ("capAnim", "popin"),
        ("opening", "flash"),
    ]);
    (gradient.bg_from, gradient.bg_to) = (Some("#2b1055".into()), Some("#7597de".into()));
    let mut colour = with(&[
        ("bg", "color"),
        ("size", "4:5"),
        ("pad", "r"),
        ("frame", "centered"),
    ]);
    colour.bg_colour = Some("#1f3a5f".into());
    let mut picture = with(&[("bg", "image"), ("frame", "solo")]);
    picture.bg_image = Some(GUARD_LOGO.into());
    let mut rise = with(&[("music", "rise"), ("look", "warm"), ("emph", "shake")]);
    (rise.music_volume, rise.music_peak, rise.music_rise) = (-14.0, -2.0, 6.0);
    let mut leak = with(&[("cuts", "leak"), ("emph", "pushin"), ("look", "film")]);
    leak.music = "none".into();
    let mut glow_end = with(&[
        ("ending", "handle"),
        ("cardIn", "glow"),
        ("cuts", "dissolve"),
    ]);
    glow_end.handle = Some("@samrivera".into());
    let mut fade_end = with(&[("ending", "handle"), ("cardIn", "fade"), ("cuts", "slide")]);
    fade_end.handle = Some("@samrivera".into());
    let mut logo_card = with(&[
        ("ending", "logocard"),
        ("cardIn", "fade"),
        ("headline", "plain"),
        ("titlePos", "middle"),
    ]);
    logo_card.logo = Some(GUARD_LOGO.into());
    let mut handle_mark = with(&[
        ("watermark", "handle"),
        ("markPos", "bl"),
        ("headline", "on"),
        ("titlePos", "bottom"),
    ]);
    handle_mark.handle = Some("@samrivera".into());
    let mut logo_low = with(&[
        ("watermark", "logo"),
        ("markPos", "bc"),
        ("headline", "sub"),
        ("titlePos", "middle"),
    ]);
    (logo_low.logo, logo_low.sub_line) = (
        Some(GUARD_LOGO.into()),
        Some("From the full episode".into()),
    );
    vec![
        ("the usual choice", StyleChoice::default()),
        ("a logo on the card the picture fades to, a plain title over the middle", logo_card),
        ("the handle as a watermark at the bottom left, the title box over the lower part", handle_mark),
        ("the logo at the bottom in the middle, a title with a second line over the middle", logo_low),
        ("two serif lines moved to the top", with(&[("frame", "tall"), ("headline", "seriftwo"), ("titlePos", "top"), ("capLook", "none")])),
        ("the title box at the top of a full-screen picture", with(&[("frame", "solo"), ("titlePos", "top")])),
        ("two people stacked, the captions below", with(&[("frame2", "stacked")])),
        ("full screen with the captions below, two people side by side, three stacked, four in a grid", with(&[("frame", "solo"), ("frame2", "side"), ("frame3", "stacked"), ("frame4", "grid")])),
        ("full screen following the speaker, picture in picture for two, no captions", with(&[("frame", "solo"), ("frame2", "pip"), ("frame3", "speaker"), ("frame4", "speaker"), ("capLook", "none")])),
        ("a square window on a blurred background", with(&[("frame", "square"), ("bg", "blur")])),
        ("a post card", post),
        ("the news card", with(&[("template", "news")])),
        ("a poll with its own words", poll),
        ("a comment, the captions over the picture", comment),
        ("a hook box sticker", with(&[("template", "tiktok")])),
        ("the solo frame with the captions in the middle", with(&[("frame", "solo"), ("capPos", "middle")])),
        ("a handle end card with the zoom punch", { let mut choice = handle_end; choice.set("emph", "zoom"); choice }),
        ("a second line and the follow badge", sub_line),
        ("the logo watermark", logo),
        ("a gradient background, square, padded", gradient),
        ("a colour background, 4:5, rounded", colour),
        ("a picture of their own behind the clip", picture),
        ("a blurred background, a dark look, box captions, no headline", with(&[("bg", "blur"), ("look", "dark"), ("capLook", "box"), ("headline", "off")])),
        ("music that rises, warm look, shake", rise),
        ("a glowing spoken word over the picture", with(&[("frame", "solo"), ("capLook", "neon"), ("capAnim", "highlight"), ("capPos", "over"), ("headline", "off")])),
        ("story lines near the top of the picture", with(&[("frame", "solo"), ("capLook", "story"), ("capAnim", "fullline"), ("capPos", "top"), ("headline", "off")])),
        ("a glowing phrase, film look", with(&[("frame", "solo"), ("capLook", "glowphrase"), ("capAnim", "popline"), ("capPos", "middle"), ("look", "film"), ("headline", "off")])),
        ("a slow push-in, a light leak and the film look", leak),
        ("a quick dissolve at the cuts and the glow card", glow_end),
        ("a quick slide at the cuts and the fade to the card", fade_end),
        ("a dip to black at the cuts", with(&[("cuts", "dip")])),
        ("a tall window with rounded corners, a small yellow word at its bottom, a plain headline with an emoji", with(&[("frame", "tall"), ("pad", "c"), ("capLook", "softyellow"), ("capAnim", "onebyone"), ("capPos", "low"), ("headline", "plainemoji")])),
        ("a square window, slanted glowing captions, small capitals above it", with(&[("frame", "square"), ("capLook", "glowslant"), ("capAnim", "buildup"), ("capPos", "over"), ("headline", "plaincaps")])),
        ("a serif glow line under the face of a full frame", with(&[("frame", "solo"), ("capLook", "serifglow"), ("capAnim", "fullline"), ("capPos", "chest"), ("headline", "off")])),
        ("a glowing stack in the free space by the faces, the big moments as glowing lines and a skull", StyleChoice::of_style("stack_glow").unwrap()),
        ("a big light word that fades in, an emoji at the big moments", with(&[("frame", "solo"), ("capLook", "bigword"), ("capAnim", "softin"), ("capPos", "middle"), ("headline", "off"), ("emph", "laugh")])),
        ("a two-line serif title and no captions", StyleChoice::of_style("serif_title").unwrap()),
        // The looks drawn with the clip's matte, and one that only seems to be: words behind the speaker with the captions off.
        ("giant words behind the speaker", StyleChoice::of_style("giant_wall").unwrap()),
        ("a line round the speaker with a darker room, cream capitals beside them", with(&[("frame", "close"), ("cutout", "outlinedim"), ("capLook", "creamside"), ("capAnim", "fullline"), ("capPos", "beside"), ("headline", "off")])),
        ("behind the speaker with the captions off", with(&[("frame", "close"), ("capLook", "none"), ("capPos", "behind"), ("headline", "off")])),
    ]
}

/// Where the engine says the cuts of a few clips are (`export::cuts::frames_of`, the places a dissolve, a slide or a dip is drawn), for the window's own list
/// (`cutTimes`) to be held to: three kept stretches; one stretch whose crop moves a little, then far, whose layout changes and which is zoomed; cuts too near
/// the ends and each other; and the first again at 29.97 frames a second.
fn guard_cuts() -> Vec<serde_json::Value> {
    use crate::clips::{Rect, Span, Zoom};
    let part = |start: f64, layout: &str, x: u32| {
        let mut part = made().parts[0].clone();
        (part.start, part.layout) = (start, layout.into());
        part.crop.insert(
            "picture".into(),
            Rect {
                x,
                y: 0,
                width: 600,
                height: 1080,
            },
        );
        part
    };
    let spans = |list: &[(f64, f64)]| {
        list.iter()
            .map(|(start, end)| Span {
                start: *start,
                end: *end,
            })
            .collect::<Vec<_>>()
    };
    let one = [part(0.0, "speaker_focus", 100)];
    let moving = [
        part(0.0, "speaker_focus", 100),
        part(8.0, "speaker_focus", 130),
        part(15.0, "speaker_focus", 700),
        part(22.0, "full_frame_on_blur", 700),
    ];
    let clips = [
        (
            "three kept stretches",
            spans(&[(10.0, 20.0), (25.0, 40.0), (50.0, 60.0)]),
            &one[..],
            vec![],
            (25, 1),
        ),
        (
            "a crop that moves, another layout and a zoom punch",
            spans(&[(0.0, 40.0)]),
            &moving[..],
            vec![
                Zoom {
                    at: 30.0,
                    zoom: 1.12,
                },
                Zoom {
                    at: 33.0,
                    zoom: 1.0,
                },
            ],
            (25, 1),
        ),
        (
            "cuts too near the ends and each other",
            spans(&[
                (0.0, 0.2),
                (5.0, 9.0),
                (20.0, 20.2),
                (30.0, 34.0),
                (50.0, 50.1),
            ]),
            &one[..],
            vec![],
            (25, 1),
        ),
        (
            "three kept stretches at 29.97",
            spans(&[(10.0, 20.0), (25.0, 40.0), (50.0, 60.0)]),
            &one[..],
            vec![],
            (30000, 1001),
        ),
    ];
    clips
        .into_iter()
        .map(|(name, kept, parts, zooms, fps)| {
            let mut clip = made();
            (clip.kept, clip.parts, clip.zooms) = (kept, parts.to_vec(), zooms);
            json!({"name": name, "kept": clip.kept, "parts": clip.parts, "zooms": clip.zooms, "seconds": crate::export::cuts::seconds_of(&clip, fps)})
        })
        .collect()
}

/// A stand-in for the person's logo, at the same place on every machine: its name is swapped for this one in what is written.
const GUARD_LOGO: &str = "/logos/logo.png";

#[test]
fn what_the_engine_writes_into_a_clip_for_a_choice_is_the_file_the_previews_own_rebuilding_is_checked_against(
) {
    let home = Path::new("/no/such/home");
    let real_logo = logo_file();
    let base = guard_clip();
    let mut cases = Vec::new();
    for (name, choice) in guard_choices() {
        let mut on_disk = choice.clone();
        on_disk.logo = on_disk.logo.map(|_| real_logo.display().to_string());
        on_disk.bg_image = on_disk.bg_image.map(|_| real_logo.display().to_string());
        let mut clip = base.clone();
        Styler::new(home, on_disk.build("podcast").unwrap(), &on_disk)
            .unwrap()
            .put_on(&mut clip)
            .unwrap();
        cases.push(json!({
            "name": name,
            "choice": choice,
            "recipe": clip.recipe,
            "effects": clip.effects,
            "captions_style": clip.captions.style,
            // The two things the preview and the export must never differ in: whether the one-person picture fills the frame, and whether a blurred copy of the
            // video fills the frame behind everything.
            "fills_frame": clip.recipe.as_ref().is_some_and(|recipe| recipe.fills_frame()),
            "blur_fills": crate::export::blur_fills(&clip),
            // And whether the look is drawn with the clip's matte: the window's notes and stills ask the same question (`drawsWithMatte`).
            "draws_with_matte": clip.recipe.as_ref().is_some_and(|recipe| recipe.draws_with_matte()),
        }));
    }
    let written = serde_json::to_string_pretty(
        &json!({ "clip": base, "cases": cases, "cuts": guard_cuts() }),
    )
    .unwrap()
    .replace(&real_logo.display().to_string(), GUARD_LOGO)
        + "\n";
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(GUARD);
    if std::env::var_os("UPDATE_FIXTURES").is_some() {
        std::fs::write(&path, &written).unwrap();
    }
    assert!(std::fs::read_to_string(&path).is_ok_and(|have| have == written), "{GUARD} is not what the engine writes: run `UPDATE_FIXTURES=1 cargo test --lib studio::` and commit it");
}

#[test]
fn a_window_frame_is_for_the_tall_size_and_brings_it_along() {
    for frame in ["tall", "square"] {
        // Picked from a square video, the window frame sets the tall size with it.
        let mut square = StyleChoice::default();
        square.set("size", "1:1");
        let picked = square.with_pick("podcast", "frame", frame);
        assert_eq!(
            (picked.frame.as_str(), picked.size.as_str()),
            (frame, "9:16")
        );
        picked.check("podcast").unwrap();
        // With the window chosen, the other sizes are refused in plain words and switched off in the window.
        let mut wrong = picked.clone();
        wrong.set("size", "4:5");
        let problem = Problem::of(&wrong.check("podcast").unwrap_err());
        assert!(problem.message.contains("9:16"), "{}", problem.message);
        let blocked = picked.blocked("podcast");
        for size in ["1:1", "4:5"] {
            assert!(
                blocked
                    .iter()
                    .any(|one| (one.group.as_str(), one.option.as_str()) == ("size", size)),
                "{frame}: {size} is switched off"
            );
        }
        // Captions may sit anywhere with it, and a rounded window is just its corners.
        for place in ["below", "over", "middle", "low", "chest"] {
            let mut placed = picked.clone();
            placed.set("capPos", place);
            placed.set("pad", "c");
            placed.check("podcast").unwrap();
        }
    }
}

#[test]
fn a_clip_file_written_before_the_plain_headline_reads_as_the_styles_own_bar() {
    let old: Title =
        serde_json::from_value(serde_json::json!({"mode": "bar", "emoji": "skull"})).unwrap();
    assert_eq!(
        old,
        Title::Bar {
            text: None,
            emoji: Some("skull".into()),
            highlight: None,
            look: None,
            place: None
        }
    );
    // And a bar that is not plain is written as it always was.
    assert_eq!(
        serde_json::to_value(&old).unwrap(),
        serde_json::json!({"mode": "bar", "emoji": "skull"})
    );
    // A look is one name.
    let plain = Title::Bar {
        text: None,
        emoji: None,
        highlight: None,
        look: Some(TitleLook::PlainCaps),
        place: None,
    };
    assert_eq!(
        serde_json::to_value(&plain).unwrap(),
        serde_json::json!({"mode": "bar", "look": "plain_caps"})
    );
}

#[test]
fn a_choice_saved_before_the_frames_by_shot_reads_as_the_choices_that_look_the_same() {
    let read = |frame: &str| {
        serde_json::from_value::<StyleChoice>(json!({"frame": frame, "capLook": "clean"})).unwrap()
    };
    let frames = |choice: &StyleChoice| {
        [
            choice.frame.clone(),
            choice.frame2.clone(),
            choice.frame3.clone(),
            choice.frame4.clone(),
        ]
    };
    for (old, now) in [
        ("solo", ["solo", "speaker", "speaker", "speaker"]),
        ("split", ["centered", "stacked", "speaker", "speaker"]),
        ("pip", ["centered", "pip", "speaker", "speaker"]),
        ("trio", ["centered", "whole", "stacked", "speaker"]),
        ("centered", ["centered", "whole", "speaker", "speaker"]),
        ("wide", ["centered", "whole", "speaker", "speaker"]),
        ("tall", ["tall", "speaker", "speaker", "speaker"]),
        ("square", ["square", "speaker", "speaker", "speaker"]),
        ("close", ["close", "whole", "whole", "whole"]),
    ] {
        let choice = read(old);
        assert_eq!(frames(&choice), now, "{old}");
        assert_eq!(choice.cap_look, "clean");
        choice
            .check("podcast")
            .unwrap_or_else(|error| panic!("{old}: {error:#}"));
        // Written again it is a choice of now, and reads back as itself.
        assert_eq!(
            serde_json::from_value::<StyleChoice>(serde_json::to_value(&choice).unwrap()).unwrap(),
            choice,
            "{old}"
        );
    }
    // A choice of now is read as written, and a field that is not one is still refused.
    let now = json!({"frame": "solo", "frame2": "stacked", "frame3": "whole", "frame4": "grid"});
    assert_eq!(
        frames(&serde_json::from_value::<StyleChoice>(now).unwrap()),
        ["solo", "stacked", "whole", "grid"]
    );
    assert!(serde_json::from_value::<StyleChoice>(json!({"frame": "solo", "wobble": 1})).is_err());
    // Every ready-made style for podcasts names frames of now.
    for style in catalog()
        .styles
        .iter()
        .filter(|style| style.kind == "podcast")
    {
        let choice = StyleChoice::of_style(&style.id).unwrap();
        for group in ["frame", "frame2", "frame3", "frame4"] {
            let option = catalog()
                .option(group, choice.get(group).unwrap())
                .unwrap_or_else(|| panic!("{}: {group}", style.id));
            assert!(
                option.applies.iter().any(|kind| kind == "podcast"),
                "{}: {group}",
                style.id
            );
        }
    }
}

#[test]
fn the_frame_section_is_groups_by_how_many_people_are_in_the_shot_in_plain_words_with_no_paragraph()
{
    let section = &catalog().sections[0];
    let shown = |group: &str| {
        catalog()
            .group(group)
            .unwrap()
            .options
            .iter()
            .filter(|option| option.applies.iter().any(|kind| kind == "podcast"))
            .map(|option| option.label.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        section
            .groups
            .iter()
            .map(|group| group.label.as_str())
            .collect::<Vec<_>>(),
        [
            "One person on screen",
            "Two people on screen",
            "Three people on screen",
            "Four people on screen",
            "Size"
        ]
    );
    assert_eq!(
        shown("frame"),
        [
            "Full screen",
            "Tall window",
            "Square window",
            "Wide close-up",
            "Head window",
            "Whole shot"
        ]
    );
    assert_eq!(
        shown("frame2"),
        [
            "Speaker only",
            "Stacked",
            "Side by side",
            "Picture in picture",
            "Whole shot"
        ]
    );
    assert_eq!(
        shown("frame3"),
        ["Speaker only", "Three stacked", "Whole shot"]
    );
    assert_eq!(
        shown("frame4"),
        ["Speaker only", "Grid of four", "Whole shot"]
    );
    // No explanation under the buttons: a short tip on each option instead.
    for group in &section.groups[..4] {
        assert_eq!(group.hint, None, "{}", group.id);
        for option in group
            .options
            .iter()
            .filter(|option| option.applies.iter().any(|kind| kind == "podcast"))
        {
            assert!(
                option
                    .tip
                    .as_ref()
                    .is_some_and(|tip| !tip.is_empty() && tip.len() <= 100),
                "{}:{}",
                group.id,
                option.id
            );
        }
    }
}

#[test]
fn a_gaming_choice_with_a_blurred_background_is_what_it_was_and_the_guards_for_cut_out_frames_are_back(
) {
    // Gaming: the blur is the layout's own, and nothing is said in the recipe (which would send the clip through another drawing path).
    let mut gaming = StyleChoice::defaults("gaming");
    gaming.set("bg", "blur");
    gaming.set("frame", "centered");
    let catalog = catalog();
    // (Gaming is switched off in the list: the mapping is read as the build would read it.)
    let behind = gaming.behind(&gaming.mappings("gaming"), "gaming").unwrap();
    assert_eq!(behind, None);
    assert_eq!(
        gaming
            .behind(&gaming.mappings("podcast"), "podcast")
            .unwrap(),
        Some(crate::clips::Background::Blur)
    );
    assert!(catalog.kind("gaming").is_some());
    // A logo and a headline above a band of cut-out people land in the same corner: refused, and switched off in the window.
    let mut logo = choice_with("watermark", "logo");
    logo.logo = Some(logo_file().display().to_string());
    logo.check("podcast").unwrap();
    for (group, option) in [
        ("frame2", "stacked"),
        ("frame2", "side"),
        ("frame2", "pip"),
        ("frame3", "stacked"),
        ("frame4", "grid"),
    ] {
        let mut wrong = logo.clone();
        wrong.set(group, option);
        assert!(
            Problem::of(&wrong.check("podcast").unwrap_err())
                .message
                .contains("where the watermark would go"),
            "{group} {option}"
        );
        assert!(
            logo.blocked("podcast")
                .iter()
                .any(|entry| entry.group == group && entry.option == option),
            "{group} {option}"
        );
        wrong.set("headline", "off");
        wrong.check("podcast").unwrap();
    }
    // Side by side has its captions under the two pictures: another place is refused in plain words, and picking side by side brings them below.
    let mut over = StyleChoice::default();
    over.set("capPos", "over");
    let mut wrong = over.clone();
    wrong.set("frame2", "side");
    let problem = Problem::of(&wrong.check("podcast").unwrap_err());
    assert!(
        problem
            .message
            .contains("Side by side keeps the captions under")
            && problem.fix.is_some_and(|fix| fix.contains("Pick Below"))
    );
    assert_eq!(over.with_pick("podcast", "frame2", "side").cap_pos, "below");
    over.with_pick("podcast", "frame2", "side")
        .check("podcast")
        .unwrap();
    let side = choice_with("frame2", "side");
    assert!(side
        .blocked("podcast")
        .iter()
        .any(|entry| entry.group == "capPos" && entry.option == "over"));
    // The other cut-out frames go with any place.
    wrong.set("frame2", "stacked");
    wrong.check("podcast").unwrap();
}

/// Puts a choice on a clip, as the restyle does.
fn put(choice: &StyleChoice, clip: &mut ClipFile) {
    Styler::new(
        Path::new("/no/such/home"),
        choice.build("podcast").unwrap(),
        choice,
    )
    .unwrap()
    .put_on(clip)
    .unwrap();
}

#[test]
fn a_choice_from_before_the_ending_and_the_watermark_were_apart_makes_the_clip_it_always_made() {
    let logo = logo_file().display().to_string();
    let old = |ending: &str, headline: &str| -> StyleChoice {
        // As the window and the saved style wrote it then: no `cardIn`, `watermark`, `markPos` or `titlePos`.
        let mut written = serde_json::to_value(StyleChoice::default()).unwrap();
        for gone in ["cardIn", "watermark", "markPos", "titlePos"] {
            written.as_object_mut().unwrap().remove(gone);
        }
        written["ending"] = json!(ending);
        written["headline"] = json!(headline);
        written["handle"] = json!("@me");
        written["logo"] = json!(logo);
        serde_json::from_value(written).unwrap()
    };
    // The logo watermark was an ending: it is the logo in the top right corner of a clip that just stops, and the recipe is the one it always was.
    let was_logo = old("logo", "on");
    assert_eq!(
        (
            was_logo.ending.as_str(),
            was_logo.watermark.as_str(),
            was_logo.mark_pos.as_str()
        ),
        ("stop", "logo", "tr")
    );
    let ending = was_logo.build("podcast").unwrap().preset.ending;
    assert_eq!(
        (
            ending.watermark,
            ending.watermark_text,
            ending.watermark_place,
            ending.card.is_none()
        ),
        (true, false, Some(crate::clips::MarkPlace::TopRight), true)
    );
    let mut clip = made();
    put(
        &{
            let mut choice = was_logo.clone();
            choice.set("music", "none");
            choice
        },
        &mut clip,
    );
    assert_eq!(
        serde_json::to_value(&clip.recipe.as_ref().unwrap().ending).unwrap(),
        json!({"logo": {"image": logo}}),
        "no place is written for the corner it always had"
    );
    // The glow card and the fade to the card were endings: each is the handle's card, coming in its own way.
    for (was, comes, seconds) in [
        ("handle", "cut", 1.85),
        ("glow", "glow", 2.55),
        ("fadecard", "fade", 2.5),
    ] {
        let choice = old(was, "on");
        assert_eq!(
            (
                choice.ending.as_str(),
                choice.card_in.as_str(),
                choice.watermark.as_str()
            ),
            ("handle", comes, "none"),
            "{was}"
        );
        let built = choice.build("podcast").unwrap();
        assert_eq!(
            (
                built.preset.ending.card.as_ref().unwrap().seconds,
                built.handle.as_deref()
            ),
            (seconds, Some("@me")),
            "{was}"
        );
    }
    // The title is left where it always was: nothing is written for it.
    assert_eq!(old("stop", "seriftwo").title_pos, "auto");
    let serif = {
        let mut choice = old("stop", "seriftwo");
        choice.set("capLook", "none");
        choice
    }
    .build("podcast")
    .unwrap()
    .preset
    .title;
    assert_eq!(
        serif,
        Some(Title::Bar {
            text: None,
            emoji: None,
            highlight: None,
            look: Some(TitleLook::SerifTwo),
            place: None
        })
    );
    // A choice written now is read as it is written.
    let mut now = StyleChoice::default();
    (now.ending, now.watermark) = ("stop".into(), "none".into());
    assert_eq!(
        serde_json::from_value::<StyleChoice>(serde_json::to_value(&now).unwrap()).unwrap(),
        now
    );
}

#[test]
fn the_title_has_a_place_the_watermark_has_a_place_and_each_is_written_only_where_it_is_not_the_usual(
) {
    use crate::clips::{MarkPlace, TitlePlace, Watermark};
    let title = |headline: &str, place: &str| {
        let mut choice = StyleChoice::default()
            .with_pick("podcast", "headline", headline)
            .with_pick("podcast", "titlePos", place);
        choice.sub_line = Some("From the full episode".into());
        choice.build("podcast").unwrap().preset.title.unwrap()
    };
    let place_of = |title: Title| match title {
        Title::Bar { place, .. } | Title::Sub { place, .. } => place,
        Title::Off => None,
    };
    // Left on Automatic, the title has no place of its own and the clip file is the one it always was; a place that is picked is written.
    for headline in ["on", "plain", "plaincaps", "sub", "seriftwo"] {
        assert_eq!(place_of(title(headline, "auto")), None, "{headline}");
        assert_eq!(
            place_of(title(headline, "top")),
            Some(TitlePlace::Top),
            "{headline}"
        );
    }
    assert_eq!(place_of(title("on", "middle")), Some(TitlePlace::Middle));
    assert_eq!(place_of(title("sub", "bottom")), Some(TitlePlace::Bottom));
    assert_eq!(title("off", "bottom"), Title::Off);
    // Every place goes with every frame and every place of the captions: the title moves clear of faces and captions where it is drawn.
    for frame in ["solo", "tall", "centered"] {
        for place in ["top", "middle", "bottom"] {
            StyleChoice::default()
                .with_pick("podcast", "frame", frame)
                .with_pick("podcast", "titlePos", place)
                .check("podcast")
                .unwrap();
        }
    }

    // The watermark: the logo or the handle, in one of five places; the top right corner is where it always was, and is not written.
    let mark = |what: &str, place: &str| {
        let mut choice = choice_with("watermark", what).with_pick("podcast", "markPos", place);
        choice.set("music", "none");
        let mut clip = made();
        put(&choice, &mut clip);
        (choice, clip.recipe.unwrap().ending.logo)
    };
    let (choice, written) = mark("logo", "tr");
    assert_eq!(written, Some(Watermark::logo(choice.logo.clone().unwrap())));
    let (choice, written) = mark("logo", "bl");
    assert_eq!(
        written,
        Some(Watermark {
            image: choice.logo.clone(),
            text: None,
            place: Some(MarkPlace::BottomLeft)
        })
    );
    let (_, written) = mark("handle", "bc");
    assert_eq!(
        written,
        Some(Watermark {
            image: None,
            text: Some("@me".into()),
            place: Some(MarkPlace::BottomCentre)
        })
    );
    assert_eq!(
        mark("none", "bc").1,
        None,
        "a place with no watermark is nothing"
    );
    let mut nameless = choice_with("watermark", "handle");
    nameless.handle = None;
    assert_eq!(
        refused(&nameless, "podcast").message,
        "The handle watermark needs your handle."
    );
    // It is independent of the ending: a card, a badge and a watermark together.
    let mut both = choice_with("watermark", "handle")
        .with_pick("podcast", "ending", "logocard")
        .with_pick("podcast", "cardIn", "glow");
    both.set("music", "none");
    let mut clip = made();
    put(&both, &mut clip);
    let ending = clip.recipe.unwrap().ending;
    let card = ending.card.unwrap();
    assert_eq!(
        (
            card.image,
            card.text,
            card.look,
            card.seconds,
            ending.fade_out
        ),
        (both.logo.clone(), None, None, 2.55, Some(0.166))
    );
    assert_eq!(
        ending.logo.and_then(|mark| mark.text).as_deref(),
        Some("@me")
    );
    // The picked look "None" is a plain clip: nothing on it at all.
    let none = StyleChoice::of_style("raw")
        .unwrap()
        .build("podcast")
        .unwrap();
    assert!(
        none.preset.captions.off
            && none.preset.title == Some(Title::Off)
            && none.preset.template.is_none()
            && none.clear_music
    );
    assert!(
        none.preset.ending.card.is_none()
            && !none.preset.ending.watermark
            && none.preset.look.is_none()
            && none.preset.bg.is_none()
    );
    assert_eq!(
        (
            none.layout.as_deref(),
            none.preset.frame,
            none.preset.several.two
        ),
        (
            Some("speaker_focus"),
            Some(Framing::Solo),
            Some(crate::clips::Group::Speaker)
        )
    );
}

#[test]
fn a_choice_that_keeps_the_moves_leaves_each_clips_own_opening_big_moments_and_cuts_alone() {
    use crate::clips::{Effect, EffectKind, EffectSource};
    let known = openings();
    // A clip that was never styled in the studio, with an opening the list does not offer, zooms the rules put on its big moments with nothing in the recipe
    // to say so, a flash, and a light leak at its cuts.
    let own = || {
        let mut clip = made();
        let mut recipe = recipes::recipe_of(
            &recipes::preset(Path::new("/no/such/home"), "podcast_punch").unwrap(),
            &known,
            &Customise::default(),
        )
        .unwrap();
        recipe.opening = Some(known["glazemind"].clone());
        recipe.cuts = Some(Cuts::Leak);
        clip.recipe = Some(recipe);
        let (start, end) = (clip.kept[0].start, clip.kept[0].start + 1.0);
        for kind in [EffectKind::Zoom, EffectKind::Flash] {
            let mut effect = Effect::new(kind, start, end);
            effect.source = EffectSource::Auto;
            clip.effects.push(effect);
        }
        clip
    };
    let moves = |clip: &ClipFile| {
        let recipe = clip.recipe.as_ref().unwrap();
        let kinds: Vec<EffectKind> = clip
            .effects
            .iter()
            .filter(|effect| effect.source == EffectSource::Auto && effect.kind != EffectKind::Look)
            .map(|effect| effect.kind)
            .collect();
        (recipe.opening.clone(), recipe.cuts, recipe.emph, kinds)
    };
    let mut choice = StyleChoice::default()
        .with_pick("podcast", "capLook", "clean")
        .with_pick("podcast", "headline", "plain");
    choice.set("music", "none");
    // Kept: the caption look and the title change, and the moves are the clip's own, to the last effect.
    let mut keeping = choice.clone();
    for group in ["opening", "emph", "cuts"] {
        keeping.set(group, KEEP);
    }
    keeping.check("podcast").unwrap();
    let mut clip = own();
    let before = moves(&clip);
    put(&keeping, &mut clip);
    assert_eq!(clip.captions.style, "plain");
    assert_eq!(moves(&clip), before);
    assert_eq!(before.0, Some(known["glazemind"].clone()));
    // The same choice on another clip keeps that clip's own, which is nothing at all for a clip that has none.
    let mut bare = made();
    put(&keeping, &mut bare);
    assert_eq!(moves(&bare), (None, None, None, vec![]));
    // Not kept: the moves are the choice's, as they always were (the usual opening, no zooms, hard cuts).
    let mut clip = own();
    put(&choice, &mut clip);
    assert_eq!(
        moves(&clip),
        (Some(known["novxy"].clone()), None, None, vec![])
    );
    // One group can be kept and the others chosen.
    let mut mixed = choice.clone();
    mixed.set("emph", KEEP);
    mixed.set("cuts", "dip");
    let mut clip = own();
    put(&mixed, &mut clip);
    assert_eq!(
        moves(&clip),
        (
            Some(known["novxy"].clone()),
            Some(Cuts::Dip),
            None,
            vec![EffectKind::Zoom]
        )
    );
    // Only the moves can be kept: anywhere else it is not a choice.
    let mut wrong = choice.clone();
    wrong.set("capLook", KEEP);
    assert!(refused(&wrong, "podcast")
        .message
        .contains("is not one of the choices"));
    // The choice is recorded on the clip as it was made, and reads back.
    let recorded: StyleChoice =
        serde_json::from_value(serde_json::to_value(&keeping).unwrap()).unwrap();
    assert_eq!(recorded, keeping);
}

#[test]
fn only_a_choice_with_an_ending_that_is_no_more_is_read_as_an_old_one() {
    // A choice written now may leave any key out: what it does say stays as said.
    let new: StyleChoice = serde_json::from_value(
        json!({"frame2": "whole", "ending": "logocard", "cardIn": "glow", "markPos": "bl"}),
    )
    .unwrap();
    assert_eq!(
        (
            new.ending.as_str(),
            new.card_in.as_str(),
            new.watermark.as_str(),
            new.mark_pos.as_str()
        ),
        ("logocard", "glow", "none", "bl")
    );
    let handle: StyleChoice =
        serde_json::from_value(json!({"frame2": "whole", "ending": "handle", "cardIn": "fade"}))
            .unwrap();
    assert_eq!(
        (handle.ending.as_str(), handle.card_in.as_str()),
        ("handle", "fade")
    );
    // An old ending is read as what it is now, and what else the choice says stays.
    let old: StyleChoice =
        serde_json::from_value(json!({"frame2": "whole", "ending": "logo", "headline": "off"}))
            .unwrap();
    assert_eq!(
        (
            old.ending.as_str(),
            old.watermark.as_str(),
            old.mark_pos.as_str(),
            old.headline.as_str()
        ),
        ("stop", "logo", "tr", "off")
    );
}

#[test]
fn a_watermark_at_the_top_is_refused_where_a_sticker_or_the_title_is_at_the_top() {
    // A sticker takes the title's place: on a square frame it is at the top, where a top watermark would be, wherever the title was put.
    let mut poll = choice_with("watermark", "logo")
        .with_pick("podcast", "template", "poll")
        .with_pick("podcast", "size", "1:1")
        .with_pick("podcast", "titlePos", "bottom");
    assert!(refused(&poll, "podcast")
        .message
        .contains("where the watermark would go"));
    poll.set("markPos", "tl");
    assert!(poll.check("podcast").is_err());
    poll.set("markPos", "bl");
    poll.check("podcast").unwrap();
    // A title that was moved off the top leaves the top free on such a frame; one at the top does not.
    let square = choice_with("watermark", "logo").with_pick("podcast", "size", "1:1");
    assert!(square.check("podcast").is_err());
    square
        .with_pick("podcast", "titlePos", "top")
        .check("podcast")
        .unwrap_err();
    square
        .with_pick("podcast", "titlePos", "bottom")
        .check("podcast")
        .unwrap();
}

// ---- gaming: the studio is open for it ----

/// The words a gaming choice is given where the choice needs some (a post card's name and handle).
fn gaming_choice(style: &str) -> StyleChoice {
    let mut choice = StyleChoice::of_style(style).unwrap();
    choice.name = Some("Speed".into());
    choice.handle = Some("@speed".into());
    choice
}

#[test]
fn every_gaming_style_can_be_made_and_means_the_layout_the_mock_up_says() {
    // Each is one reel's picture: the frame and the title's look.
    let layouts = [
        ("graw", "facecam_above_gameplay"),
        ("game", "facecam_above_gameplay"),
        ("gcap", "facecam_above_gameplay"),
        ("gyellow", "game_box_with_camera"),
        ("gplain", "camera_band"),
        ("goutline", "facecam_above_gameplay"),
        ("gboxes", "band_on_black"),
    ];
    assert_eq!(
        catalog()
            .styles
            .iter()
            .filter(|style| style.kind == "gaming")
            .map(|style| style.id.as_str())
            .collect::<Vec<_>>(),
        layouts.map(|(style, _)| style),
        "the plain one first"
    );
    let look = |style: &str| match gaming_choice(style).build("gaming").unwrap().preset.title {
        Some(Title::Bar { look, .. }) => look,
        _ => None,
    };
    assert_eq!(
        [
            look("game"),
            look("gyellow"),
            look("gplain"),
            look("goutline"),
            look("gboxes")
        ],
        [
            None,
            Some(TitleLook::YellowBox),
            Some(TitleLook::WhitePlain),
            Some(TitleLook::OutlineCaps),
            Some(TitleLook::CapsBox)
        ]
    );
    // There is no post card among them: the reel's is a flat white page with the clip edge to edge, which is not built, and one that does not look
    // like its reel is not offered. None of them has captions but the one that says so.
    assert!(catalog()
        .styles
        .iter()
        .filter(|style| style.kind == "gaming")
        .all(|style| gaming_choice(&style.id)
            .build("gaming")
            .unwrap()
            .preset
            .template
            .is_none()));
    assert!(["gyellow", "gplain", "goutline", "gboxes"]
        .iter()
        .all(|style| gaming_choice(style)
            .build("gaming")
            .unwrap()
            .preset
            .captions
            .off));
    for (style, layout) in layouts {
        let choice = gaming_choice(style);
        let built = choice
            .build("gaming")
            .unwrap_or_else(|error| panic!("{style}: {error:#}"));
        assert_eq!(built.layout.as_deref(), Some(layout), "{style}");
        assert!(built.gaming);
    }
    // Face on top is what a gaming video starts as: a title box, no captions, no music, a hard start.
    let start = StyleChoice::defaults("gaming").build("gaming").unwrap();
    assert_eq!(
        start.preset.title,
        Some(Title::Bar {
            text: None,
            emoji: None,
            highlight: None,
            look: None,
            place: None
        })
    );
    assert!(start.preset.captions.off && start.clear_music && start.preset.opening.is_none());
    // The raw cut has no title, no captions and no music.
    let raw = StyleChoice::of_style("graw")
        .unwrap()
        .build("gaming")
        .unwrap();
    assert_eq!(raw.preset.title, Some(Title::Off));
    assert!(raw.preset.captions.off && raw.clear_music);
}

#[test]
fn each_gaming_frame_is_a_layout_and_the_podcast_frames_are_what_they_were() {
    let layout = |kind: &str, frame: &str| {
        let mut choice = StyleChoice::defaults(kind);
        choice.frame = frame.into();
        choice.layout(kind)
    };
    let gaming: Vec<Option<String>> = [
        "solo", "split", "flip", "pip", "centered", "wide", "boxcam", "faceband",
    ]
    .iter()
    .map(|frame| layout("gaming", frame))
    .collect();
    assert_eq!(
        gaming,
        [
            "game_only",
            "facecam_above_gameplay",
            "gameplay_above_facecam",
            "game_with_window",
            "band_on_black",
            "full_frame_on_dark",
            "game_box_with_camera",
            "camera_band"
        ]
        .map(|name| Some(name.to_string()))
    );
    assert_eq!(layout("podcast", "solo").as_deref(), Some("speaker_focus"));
    assert_eq!(
        layout("podcast", "centered").as_deref(),
        Some("band_on_black")
    );
    // The frame with a face in it is not for a podcast, and the caption looks keep the gaming title box.
    assert!(refused(
        &StyleChoice::defaults("podcast").with_pick("podcast", "frame", "flip"),
        "podcast"
    )
    .message
    .contains("is not for podcast videos"));
    let mut clean = StyleChoice::defaults("gaming");
    clean.cap_look = "clean".into();
    assert_eq!(
        clean
            .build("gaming")
            .unwrap()
            .preset
            .captions
            .style
            .as_deref(),
        Some("gaming_plain")
    );
    assert_eq!(
        StyleChoice::defaults("gaming")
            .build("gaming")
            .unwrap()
            .preset
            .captions
            .style
            .as_deref(),
        Some("gaming")
    );
    let mut podcast = StyleChoice::defaults("podcast");
    podcast.cap_look = "clean".into();
    assert_eq!(
        podcast
            .build("podcast")
            .unwrap()
            .preset
            .captions
            .style
            .as_deref(),
        Some("plain")
    );
}

#[test]
fn what_cannot_go_together_on_a_gaming_video_is_refused_in_plain_words() {
    // The face frames are made for the tall frame only, and picking one brings the tall size with it.
    let mut square = StyleChoice::defaults("gaming");
    square.size = "1:1".into();
    assert!(refused(&square, "gaming")
        .message
        .contains("This frame is made for the tall 9:16 size only"));
    assert_eq!(square.with_pick("gaming", "frame", "flip").size, "9:16");
    assert_eq!(square.with_pick("gaming", "frame", "centered").size, "1:1");
    square.frame = "wide".into();
    square.check("gaming").unwrap();
    // A blurred copy behind belongs to the Centred and Wide frames.
    let mut blurred = StyleChoice::defaults("gaming");
    blurred.bg = "blur".into();
    assert!(refused(&blurred, "gaming")
        .message
        .contains("blurred background goes with the Centred and Wide"));
    blurred.frame = "wide".into();
    blurred.check("gaming").unwrap();
    // The window switches off what does not go with the choice, with the reason, for gaming as it does for a podcast.
    let blocked = StyleChoice::defaults("gaming").blocked("gaming");
    assert!(
        blocked.iter().any(|entry| entry.group == "size"
            && entry.option == "1:1"
            && entry.reason.contains("tall 9:16")),
        "{blocked:?}"
    );
    assert!(
        blocked
            .iter()
            .any(|entry| entry.group == "bg" && entry.option == "blur"),
        "{blocked:?}"
    );
    assert!(StyleChoice::defaults("podcast")
        .blocked("podcast")
        .iter()
        .all(|entry| entry.group != "bg"));
    // Captions over the game are fine with the face frames (they are one layout, not several pictures), and a post card brings the frame it needs.
    let mut over = StyleChoice::defaults("gaming");
    (over.cap_look, over.cap_pos) = ("bold".into(), "over".into());
    over.check("gaming").unwrap();
    let card = StyleChoice::defaults("gaming").with_pick("gaming", "template", "xdark");
    assert_eq!(
        (
            card.frame.as_str(),
            card.cap_pos.as_str(),
            card.size.as_str()
        ),
        ("centered", "below", "9:16")
    );
}

#[test]
fn the_gaming_title_box_is_made_of_the_words_and_the_sticker_of_the_hook() {
    let mut clip = made();
    clip.hook.lines = vec!["Speed screams at the ending 😭".into()];
    let choice = StyleChoice::defaults("gaming");
    let home = scratch("studio-gaming-title");
    let mut styler = Styler::new(&home, choice.build("gaming").unwrap(), &choice).unwrap();
    styler.put_on(&mut clip).unwrap();
    assert_eq!(
        clip.recipe.unwrap().title,
        Some(Title::Bar {
            text: Some("Speed screams at the ending".into()),
            emoji: Some("crying".into()),
            highlight: None,
            look: None,
            place: None
        })
    );
}

#[test]
fn a_gaming_title_the_box_cannot_draw_is_left_off_under_a_studio_choice_and_nothing_is_made_up() {
    let mut clip = made();
    clip.hook.lines = vec!["स्पीड चीखता है".into()];
    let choice = StyleChoice::defaults("gaming");
    let home = scratch("studio-gaming-untitled");
    Styler::new(&home, choice.build("gaming").unwrap(), &choice)
        .unwrap()
        .put_on(&mut clip)
        .unwrap();
    assert_eq!(clip.recipe.unwrap().title, Some(Title::Off));
}

#[test]
fn a_gaming_style_put_on_in_the_studio_keeps_the_clip_raw_takes_off_the_rules_sounds_and_keeps_the_end_fade(
) {
    let mut clip = made();
    clip.sounds.cues = vec![
        clips::SoundCue::new(1.0, "boom", clips::CueSource::Auto),
        clips::SoundCue::new(2.0, "mine", clips::CueSource::Manual),
    ];
    for style in ["graw", "game", "gyellow", "gplain", "goutline", "gboxes"] {
        let choice = StyleChoice::of_style(style).unwrap();
        let built = choice.build("gaming").unwrap();
        assert!(
            built.preset.quiet && built.preset.effects.is_empty() && built.preset.music.is_none(),
            "{style}"
        );
        let home = scratch("studio-gaming-cues");
        Styler::new(&home, built, &choice)
            .unwrap()
            .put_on(&mut clip)
            .unwrap();
        let names: Vec<&str> = clip
            .sounds
            .cues
            .iter()
            .map(|cue| cue.name.as_str())
            .collect();
        assert_eq!(
            names,
            ["mine"],
            "{style}: the rules' sound goes, the person's own stays"
        );
        assert!(
            !clip.sounds.auto && clip.effects.is_empty() && clip.music.is_none(),
            "{style}"
        );
        assert_eq!(
            clip.recipe.as_ref().unwrap().ending.audio_fade,
            Some(0.2),
            "{style}"
        );
        assert!(
            crate::gaming::is_gaming_clip(&clip),
            "{style}: still known as a gaming clip"
        );
    }
    // The fade is the one of the gaming presets: changing it there changes it here.
    let home = scratch("studio-gaming-fade");
    for name in [
        "gaming_seam",
        "gaming_game_top",
        "gaming_inset",
        "gaming_nocam",
    ] {
        assert_eq!(
            recipes::preset(&home, name).unwrap().ending.audio_fade,
            Some(super::choice::GAMING_FADE),
            "{name}"
        );
    }
    // A podcast style has no such fade and leaves the sounds alone.
    let podcast = StyleChoice::default().build("podcast").unwrap();
    assert!(!podcast.preset.quiet && podcast.preset.ending.audio_fade.is_none());
}

#[test]
fn a_clip_styled_with_any_caption_look_a_gaming_video_offers_is_still_a_gaming_clip() {
    let catalog = catalog();
    let looks: Vec<String> = catalog
        .group("capLook")
        .unwrap()
        .options
        .iter()
        .filter(|option| {
            option.is_ready() && option.applies.iter().any(|applies| applies == "gaming")
        })
        .map(|option| option.id.clone())
        .collect();
    assert!(looks.len() >= 3, "{looks:?}");
    for look in looks {
        let mut choice = StyleChoice::defaults("gaming");
        choice.cap_look = look.clone();
        let mut clip = made();
        let home = scratch("studio-gaming-looks");
        Styler::new(&home, choice.build("gaming").unwrap(), &choice)
            .unwrap()
            .put_on(&mut clip)
            .unwrap();
        assert!(crate::gaming::is_gaming_clip(&clip), "{look}: the caption style is {:?}, so the cover and the sounds would be made the podcast way", clip.captions.style);
    }
}
