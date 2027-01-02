use serde_json::{json, Value};

use super::*;
use crate::intake::Kind;
use crate::model::{AskOptions, ProviderStatus};
use crate::process::scratch;
use crate::speech::Sentence;

struct Model(Value);

impl ModelProvider for Model {
    fn id(&self) -> &str {
        "openrouter"
    }
    fn label(&self) -> &str {
        "The test model"
    }
    fn status(&self) -> ProviderStatus {
        ProviderStatus { installed: true, signed_in: true, ..ProviderStatus::missing(self) }
    }
    fn ask_json(&self, _prompt: &str, _schema: &Value, _options: &AskOptions) -> anyhow::Result<Value> {
        Ok(self.0.clone())
    }
}

fn info(duration: f64) -> VideoInfo {
    VideoInfo {
        key: "upload-test".into(),
        kind: Kind::File,
        origin: "/tmp/talk.mp4".into(),
        title: "My talk".into(),
        channel: None,
        duration,
        width: 1920,
        height: 1080,
        fps: 30.0,
        chapters: Vec::new(),
        has_captions: false,
        description: None,
        language: Some("en".into()),
    }
}

/// Sentences of words 0.3 s long, 0.1 s apart; `gaps` is the silence before each sentence.
fn talk(sentences: &[(f64, &str)]) -> (Transcript, VideoInfo) {
    let (mut words, mut made) = (Vec::new(), Vec::new());
    let mut clock = 0.0;
    for (gap, text) in sentences {
        clock += gap;
        let first_word = words.len();
        for word in text.split_whitespace() {
            words.push(Word { text: word.into(), start: ms(clock), end: ms(clock + 0.3), confidence: 0.9 });
            clock += 0.4;
        }
        made.push(Sentence { text: (*text).into(), start: words[first_word].start, end: words[words.len() - 1].end, first_word, word_count: words.len() - first_word });
    }
    (Transcript { language: "en".into(), model: "test".into(), words, sentences: made }, info(clock + 0.2))
}

fn made(sentences: &[(f64, &str)], settings: Settings, provider: Option<&dyn ModelProvider>) -> Made {
    let (transcript, info) = talk(sentences);
    // A folder of its own: tests run side by side.
    static TURN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let folder = scratch(&format!("tighten-{}", TURN.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    run(&folder, &folder, &info, &transcript, None, settings, provider).unwrap()
}

/// The words a video of these parts says.
fn said(made: &Made) -> String {
    let words = &made.clip.words;
    made.clip.kept.iter().flat_map(|span| words.iter().filter(|word| (word.start + word.end) / 2.0 >= span.start && (word.start + word.end) / 2.0 < span.end)).map(|word| word.text.as_str()).collect::<Vec<_>>().join(" ")
}

fn at(strength: Strength) -> Settings {
    Settings { strength, ..Settings::default() }
}

/// The same talk, heard as Hindi: what is kept of it.
fn hinglish(sentences: &[(f64, &str)]) -> String {
    let (mut transcript, info) = talk(sentences);
    transcript.language = "hi".into();
    static TURN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let folder = scratch(&format!("tighten-hi-{}", TURN.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    said(&run(&folder, &folder, &info, &transcript, None, at(Strength::Strong), None).unwrap())
}

#[test]
fn hindi_words_that_are_meant_are_all_kept() {
    for meant in [
        "Haan haan, toh matlab kya kya hua.",
        "Haan haan haan haan, na na.",
        "Dheere dheere, baar baar, alag alag.",
        "Jo jo chahiye, ek ek karke lo.",
        "Woh ghar aa gaya, mhm.",
        "Yeh ee commerce hai na.",
        "Kya baat, kya baat!",
        "Jai Shri Ram, jai Shri Ram.",
        "Ek do, ek do.",
        "Jo the the, so so rupaye.",
        "Agar agar daalo, mein mein nahi.",
        "K ke ke Menon aaye.",
    ] {
        assert_eq!(hinglish(&[(0.0, meant)]), meant);
    }
    // A hum that answers a question is the answer.
    assert_eq!(hinglish(&[(0.0, "Aap samjhe?"), (0.2, "Hmm.")]), "Aap samjhe? Hmm.");
}

#[test]
fn hindi_hesitations_and_stumbles_go() {
    assert_eq!(hinglish(&[(0.0, "Umm, toh toh hum hmm shuru karte hain.")]), "toh hum shuru karte hain.");
    assert_eq!(hinglish(&[(0.0, "Matlab matlab lekin lekin aaa yeh ehh sahi hai.")]), "matlab lekin yeh sahi hai.");
    assert_eq!(hinglish(&[(0.0, "I I think ko ko wahan tha.")]), "I think ko wahan tha.");
}

#[test]
fn one_english_word_over_and_over_is_a_stumble_only_when_it_is_one_of_the_stumble_words() {
    let made = made(&[(0.0, "It was very very very very good."), (0.2, "I I I I saw toh toh there.")], at(Strength::Strong), None);
    assert_eq!(said(&made), "It was very very very very good. I saw toh toh there.");
}

/// No record that is in force at the chosen strength shows in any part that is kept.
fn consistent(made: &Made) {
    let strength: Strength = serde_json::from_value(made.doc["cutStrength"].clone()).unwrap();
    for cut in made.doc["cuts"].as_object().unwrap().values() {
        let level: Strength = serde_json::from_value(cut["level"].clone()).unwrap();
        let (from, to) = (cut["in"].as_f64().unwrap(), cut["out"].as_f64().unwrap());
        assert!(to - from >= 0.01);
        if level <= strength {
            assert!(made.clip.kept.iter().all(|span| span.end <= from + 1e-6 || span.start >= to - 1e-6), "{cut} is still in {:?}", made.clip.kept);
        }
    }
}

const SPOKEN: [(f64, &str); 4] = [(0.1, "So um today we test this."), (1.0, "It is, like, very very good."), (2.0, "That was the whole plan."), (0.1, "Thank you all for watching.")];

#[test]
fn the_voice_is_cleaned_lightly_and_evened_in_the_video_and_in_the_document_alike() {
    let made = made(&SPOKEN, at(Strength::Normal), None);
    assert_eq!(made.clip.voice, Some(crate::clips::Voice::AI_EDIT));
    assert_eq!(made.doc["audio"], serde_json::json!({"voice": {"clean": "light", "level": true}}));
}

#[test]
fn each_strength_takes_its_own_and_the_stronger_finds_are_recorded_too() {
    let light = made(&SPOKEN, at(Strength::Light), None);
    let normal = made(&SPOKEN, at(Strength::Normal), None);
    let strong = made(&SPOKEN, at(Strength::Strong), None);
    assert_eq!(said(&light), "So today we test this. It is, like, very very good. That was the whole plan. Thank you all for watching.");
    assert_eq!(said(&strong), "So today we test this. It is, very very good. That was the whole plan. Thank you all for watching.");
    // The pause of 2 s goes at light, the one of 1 s only from normal.
    assert_eq!(light.summary.cuts.get(&Reason::Pause), Some(&1));
    assert_eq!(normal.summary.cuts.get(&Reason::Pause), Some(&2));
    assert!(normal.summary.seconds < light.summary.seconds);
    // Every candidate is recorded at every strength.
    assert_eq!(light.doc["cuts"], strong.doc["cuts"]);
    let records = light.doc["cuts"].as_object().unwrap();
    assert!(records.values().any(|cut| cut["level"] == "strong" && cut["reason"] == "filler"));
    for one in [&light, &normal, &strong] {
        consistent(one);
    }
    // The words of what was cut stay, so that a cut brought back has its captions.
    assert_eq!(strong.doc["captions"]["words"].as_object().unwrap().len(), 22);
    assert_eq!(strong.clip.cuts.len() + 1, strong.clip.kept.len());
}

#[test]
fn stumbles_takes_given_up_and_sentences_said_again_go_and_the_best_take_stays() {
    let spoken = [
        (0.1, "I think I think we should go."),
        (0.2, "What we did was"),
        (0.2, "What we did was build a new thing."),
        (0.2, "The price is nine dollars a month."),
        (0.2, "Sorry, let me start over."),
        (0.2, "The price is nine dollars a month now."),
        (0.2, "No, no, that is very very true."),
    ];
    let made = made(&spoken, at(Strength::Normal), None);
    assert_eq!(said(&made), "I think we should go. What we did was build a new thing. The price is nine dollars a month now. No, no, that is very very true.");
    assert_eq!(made.summary.cuts.get(&Reason::FalseStart), Some(&2));
    assert_eq!(made.summary.cuts.get(&Reason::Retake), Some(&2));
    consistent(&made);
}

#[test]
fn the_models_retakes_and_asides_are_cut_at_their_strengths_and_its_key_lines_are_brought_close() {
    let spoken = [(0.1, "Our app saves you hours."), (0.2, "Hang on the dog is barking."), (0.2, "It books your meetings for you.")];
    let reply = json!({"cuts": [{"why": "aside", "from": 6, "to": 11}], "key_lines": [{"from": 12, "to": 17}]});
    let model = Model(reply);
    let normal = made(&spoken, at(Strength::Normal), Some(&model));
    assert!(normal.summary.model_used);
    assert!(said(&normal).contains("dog"));
    let strong = made(&spoken, at(Strength::Strong), Some(&model));
    assert_eq!(said(&strong), "Our app saves you hours. It books your meetings for you.");
    assert!(strong.clip.zooms.iter().any(|zoom| zoom.zoom == KEY_ZOOM));
    assert!(strong.doc["zooms"].as_object().is_some_and(|zooms| zooms.values().any(|zoom| zoom["keys"][0]["scale"] == KEY_ZOOM)));
    consistent(&strong);
}

#[test]
fn a_reply_that_cannot_be_used_leaves_the_rules_own_cuts() {
    let model = Model(json!({"cuts": [{"why": "retake", "from": 1, "to": 900}], "key_lines": []}));
    let made = made(&SPOKEN, at(Strength::Normal), Some(&model));
    assert!(!made.summary.model_used);
    assert_eq!(made.summary.cuts.get(&Reason::Filler), Some(&1));
}

#[test]
fn a_wide_video_is_framed_whole_and_needs_no_planning() {
    let made = made(&SPOKEN, Settings { strength: Strength::Normal, format: Format::Wide, motion: false, style: None }, None);
    assert_eq!(made.clip.shape(), crate::clips::Shape::Wide);
    assert_eq!(made.clip.parts[0].layout, "speaker_focus");
    assert_eq!(made.clip.parts[0].crop["picture"], Rect { x: 0, y: 0, width: 1920, height: 1080 });
    assert!(crate::layouts::plan::planned_for_style(&made.clip, made.clip.recipe.as_ref()));
    assert_eq!(made.doc["canvas"], json!({"width": 1080, "height": 608, "fps": 30.0}));
    let size = crate::export::size::Size::Wide;
    assert_eq!((size.width(), size.frame_height(made.clip.shape())), (1920, 1080));
    let tall = super::tests::made(&SPOKEN, at(Strength::Normal), None);
    assert_eq!(tall.clip.parts[0].layout, "auto");
    assert_eq!(tall.doc["canvas"]["height"], 1920);
}

/// The talk, filmed with a video of this size.
fn filmed(width: u32, height: u32, format: Format) -> Made {
    let (transcript, facts) = talk(&SPOKEN);
    let folder = scratch(&format!("tighten-{width}x{height}-{}", format == Format::Wide));
    let facts = VideoInfo { width, height, ..facts };
    run(&folder, &folder, &facts, &transcript, None, Settings { format, ..Settings::default() }, None).unwrap()
}

#[test]
fn a_tall_video_made_wide_is_shown_whole_in_the_middle() {
    let made = filmed(1080, 1920, Format::Wide);
    let part = &made.clip.parts[0];
    assert_eq!(part.crop["picture"], Rect { x: 0, y: 0, width: 1080, height: 1920 });
    assert_eq!(made.clip.layout_settings["speaker_focus"]["placement"]["picture"], json!({"x": 369, "y": 0, "width": 342, "height": 608}));
    // The face is taken to be in the picture, high and in the middle.
    let face = part.faces[0];
    assert!(face.x >= 369 && face.x + face.width <= 369 + 342 && face.y < 304 && face.x + face.width / 2 == 539, "{face:?}");
    // The editor is told where it is.
    assert_eq!(made.doc["framing"]["f1"]["faces"], json!([face]));
}

#[test]
fn a_wide_video_made_wide_takes_the_face_to_be_in_the_middle() {
    let made = filmed(1920, 1080, Format::Wide);
    assert_eq!(made.clip.layout_settings["speaker_focus"]["placement"]["picture"], json!({"x": 0, "y": 0, "width": 1080, "height": 608}));
    assert_eq!(made.clip.parts[0].faces, vec![Rect { x: 432, y: 121, width: 216, height: 212 }]);
}

#[test]
fn a_face_over_the_edge_of_the_frame_is_cut_back_to_it_and_one_outside_is_left_out() {
    let mut clip = filmed(1920, 1080, Format::Wide).clip;
    // The frame is 1080 by 608.
    clip.parts[0].faces = vec![
        Rect { x: 1000, y: 500, width: 200, height: 200 },
        Rect { x: 1080, y: 0, width: 50, height: 50 },
        Rect { x: 0, y: 700, width: 50, height: 50 },
    ];
    assert_eq!(framing(&clip).0["f1"]["faces"], json!([Rect { x: 1000, y: 500, width: 80, height: 108 }]));
}

#[test]
fn a_document_never_holds_more_close_ups_than_it_takes() {
    let mut clip = filmed(1920, 1080, Format::Wide).clip;
    // 700 close-ups, one a second, of which every seventh is a short one.
    clip.kept = vec![Span { start: 0.0, end: 700.0 }];
    clip.zooms = (0..700)
        .flat_map(|n| {
            let from = f64::from(n);
            let long = if n % 7 == 0 { 0.1 } else { 0.5 };
            [clips::Zoom { at: from, zoom: 1.2 }, clips::Zoom { at: from + long, zoom: 1.0 }]
        })
        .collect();
    let zooms = punched_zooms(&clip);
    let from: Vec<f64> = (1..=zooms.as_object().unwrap().len()).map(|n| zooms[format!("z{n}")]["from"]["src"].as_f64().unwrap()).collect();
    assert_eq!(from.len(), 500);
    // The short ones go first, and the rest stay in the order they play.
    assert!(from.iter().all(|at| *at as u32 % 7 != 0) && from.windows(2).all(|pair| pair[0] < pair[1]), "{from:?}");
}

#[test]
fn a_tall_video_made_tall_fills_the_frame() {
    for (width, height, fills) in [(1080, 1920, true), (720, 1280, true), (1080, 1440, false), (1920, 1080, false)] {
        let made = filmed(width, height, Format::Tall);
        let frame = made.clip.recipe.as_ref().and_then(|recipe| recipe.frame);
        assert_eq!(frame == Some(crate::clips::Framing::Solo), fills, "{width}x{height}");
    }
}

#[test]
fn a_very_choppy_recording_stays_within_what_a_document_holds() {
    let sentences: Vec<(f64, &str)> = (0..600).map(|_| (0.55, "word")).collect();
    let made = made(&sentences, at(Strength::Strong), None);
    assert!(made.clip.kept.len() <= MOST_KEPT, "{}", made.clip.kept.len());
    consistent(&made);
}

#[test]
fn a_recording_too_long_or_with_nothing_said_is_refused() {
    let folder = scratch("tighten-refused");
    let (transcript, _) = talk(&SPOKEN);
    let too_long = |seconds: f64| {
        let ran = run(&folder, &folder, &info(seconds), &transcript, None, Settings::default(), None);
        ran.err().is_some_and(|error| Problem::of(&error).code == Code::TooLong)
    };
    assert_eq!((most_recording(), longest_recording()), (900.0, 901.0));
    assert!(!too_long(900.0) && !too_long(901.0));
    assert!(too_long(901.5) && too_long(1000.0));
    let silent = Transcript { words: Vec::new(), sentences: Vec::new(), ..transcript };
    let silent = run(&folder, &folder, &info(30.0), &silent, None, Settings::default(), None).unwrap_err();
    assert_eq!(Problem::of(&silent).code, Code::NoSpeech);
}

#[test]
fn word_times_that_cannot_be_used_are_our_fault_and_not_the_recordings() {
    let folder = scratch("tighten-broken-times");
    // A time that is no number, and a word before the one said before it.
    for broken in [f64::NAN, 0.0] {
        let (mut transcript, info) = talk(&SPOKEN);
        transcript.words[3].start = broken;
        let error = run(&folder, &folder, &info, &transcript, None, Settings::default(), None).unwrap_err();
        let problem = Problem::of(&error);
        assert_eq!((problem.code, problem.subject.as_deref()), (Code::BadFile, Some(crate::problem::OWN_FILE)), "{error:#}");
    }
}

/// Security review (passes on Linux ffmpeg 7.1 with 6 filter threads; on a Mac with ffmpeg 9 and 8 cores it FAILS from about 260 parts:
/// one scale filter per part, each with its own threads, passes the 2048 threads a process may have and frames are lost).
/// The most cut recording an `edit_full` job can make (about 450 kept parts over 10 minutes) really renders with the
/// ffmpeg of this machine (sound and picture graphs, the export's own checks). Heavy: run with `-- --ignored`.
#[test]
#[ignore]
fn review_hundreds_of_cuts_render() {
    use std::process::Command;
    let folder = scratch("tighten-stress");
    let ffmpeg = crate::intake::media::tool("ffmpeg").unwrap();
    let (video, audio, voice, out) = (folder.join("v.mp4"), folder.join("a.wav"), folder.join("voice.wav"), folder.join("out.mp4"));
    let said: Vec<String> = (0..std::env::var("REVIEW_PARTS").ok().and_then(|n| n.parse().ok()).unwrap_or(470u16)).map(|n| format!("{}{}point.", (b'a' + (n % 26) as u8) as char, (b'a' + (n / 26) as u8) as char)).collect();
    let sentences: Vec<(f64, &str)> = said.iter().map(|word| (0.98, word.as_str())).collect();
    let (transcript, mut facts) = talk(&sentences);
    facts.duration = facts.duration.ceil();
    let length = facts.duration.to_string();
    let run_ffmpeg = |args: &[&str]| assert!(Command::new(&ffmpeg).args(["-v", "error", "-y"]).args(args).status().unwrap().success());
    run_ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=1920x1080:rate=30", "-t", &length, "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", video.to_str().unwrap()]);
    run_ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=330:sample_rate=48000", "-t", &length, "-af", "volume=0.3", audio.to_str().unwrap()]);
    let made = run(&folder, &folder, &facts, &transcript, None, Settings { strength: Strength::Strong, format: Format::Wide, motion: false, style: None }, None).unwrap();
    eprintln!("kept parts {}, output {:.1} s of {length} s", made.clip.kept.len(), made.summary.seconds);
    let clock = std::time::Instant::now();
    let picture = crate::export::source::probe(&video, 0.0).unwrap();
    crate::sounds::mix_voice(&made.clip, &audio, &voice, &crate::clips::Censor::none(), None).unwrap();
    eprintln!("sound in {:?}", clock.elapsed());
    let rendered = crate::export::render(
        &folder.join("home"),
        &crate::export::Inputs { clip: &made.clip, picture: &picture, captions: None, matte: None, sound: Some(&voice), out: &out, mode: crate::export::Mode::Preview, size: crate::export::size::Size::Wide },
        &crate::export::Cancel::default(),
        &mut |_| {},
    )
    .unwrap();
    eprintln!("picture in {:?}: {} frames, {:.2} s", rendered.took, rendered.report.frames, rendered.report.seconds);
    assert!(rendered.report.passed(), "{:?}", rendered.report.problems);
}

/// Security review M1: speech services can time the last words past the end of the video (Whisper often does). That word is to be
/// dropped, not the whole job refused after the speech was paid for. FAILS at cd3df49.
#[test]
fn review_a_word_timed_past_the_end_of_the_video_does_not_fail_the_edit() {
    let folder = scratch("tighten-past-end");
    let (mut transcript, facts) = talk(&SPOKEN);
    let mut last = transcript.words[transcript.words.len() - 1].clone();
    (last.start, last.end) = (facts.duration + 0.05, facts.duration + 0.3);
    transcript.words.push(last);
    let made = run(&folder, &folder, &facts, &transcript, None, Settings::default(), None);
    assert!(made.is_ok(), "{:#}", made.err().unwrap());
}

/// A sound that is heard in `heard` and silent elsewhere, `seconds` long.
fn sound(seconds: f64, heard: &[(f64, f64)]) -> Sound {
    let samples: Vec<f32> = (0..(seconds * 16_000.0) as usize)
        .map(|index| {
            let at = index as f64 / 16_000.0;
            let loud = heard.iter().any(|&(from, to)| at >= from && at < to);
            if loud && index % 2 == 0 { 0.2 } else if loud { -0.2 } else { 0.0 }
        })
        .collect();
    Sound::of(&samples).unwrap()
}

#[test]
fn talk_the_words_do_not_have_is_not_taken_for_a_pause() {
    let (transcript, info) = talk(&[(0.0, "We start here now."), (4.0, "And this ends it.")]);
    let mut heard: Vec<(f64, f64)> = transcript.words.iter().map(|word| (word.start, word.end)).collect();
    // Two seconds of talk in the gap that no word was made of.
    heard.push((2.5, 4.5));
    let sound = sound(info.duration, &heard);
    let folder = scratch("tighten-sound");
    let made = run(&folder, &folder, &info, &transcript, Some(&sound), Settings::default(), None).unwrap();
    assert!(made.clip.kept.iter().any(|span| span.start <= 2.5 && span.end >= 4.5), "{:?}", made.clip.kept);
    // The silence on both sides of it goes.
    assert_eq!(made.summary.cuts[&Reason::Pause], 2, "{:?}", made.clip.kept);
    // Without the sound the words' times are all there is, and it all goes.
    let blind = run(&folder, &folder, &info, &transcript, None, Settings::default(), None).unwrap();
    assert!(!blind.clip.kept.iter().any(|span| span.start <= 2.5 && span.end >= 4.5));
    consistent(&made);
}

#[test]
fn an_um_that_no_word_was_made_of_is_cut_from_the_normal_strength_on() {
    // A gap too short to be a pause that is cut.
    let (transcript, info) = talk(&[(0.0, "We start here now."), (0.6, "And this ends it.")]);
    // Each word is a sound whose pitch moves; in the gap, one held on one note.
    let mut samples = vec![0.0f32; (info.duration * 16_000.0) as usize];
    let mut voice = |from: f64, to: f64, (low, high): (f64, f64)| {
        let mut phase = 0.0;
        let (first, last) = ((from * 16_000.0) as usize, (to * 16_000.0) as usize);
        for index in first..last.min(samples.len()) {
            phase += std::f64::consts::TAU * (low + (high - low) * (index - first) as f64 / (last - first) as f64) / 16_000.0;
            samples[index] = (0.2 * phase.sin() + 0.1 * (2.0 * phase).sin()) as f32;
        }
    };
    for word in &transcript.words {
        voice(word.start, word.end, (100.0, 220.0));
    }
    let end = transcript.words[3].end;
    voice(end + 0.18, end + 0.52, (120.0, 118.0));
    let sound = Sound::of(&samples).unwrap();
    let folder = scratch("tighten-um");
    let at_strength = |strength| run(&folder, &folder, &info, &transcript, Some(&sound), at(strength), None).unwrap();
    let cut = at_strength(Strength::Normal);
    assert_eq!(cut.summary.cuts.get(&Reason::Filler), Some(&1), "{:?}", cut.clip.kept);
    assert!(!cut.clip.kept.iter().any(|span| span.start < end + 0.35 && span.end > end + 0.35), "{:?}", cut.clip.kept);
    assert_eq!(at_strength(Strength::Light).summary.cuts.get(&Reason::Filler), None);
    consistent(&cut);
}

#[test]
fn things_said_alike_on_purpose_are_all_kept() {
    let made = made(
        &[
            (0.0, "I want you to be happy."),
            (0.2, "I want you to be healthy."),
            (0.2, "These connect to retinas, the retinas, the telescope."),
            (0.2, "Take two eggs."),
            (0.2, "But with it, it took me there."),
        ],
        at(Strength::Normal),
        None,
    );
    assert_eq!(said(&made), "I want you to be happy. I want you to be healthy. These connect to retinas, the retinas, the telescope. Take two eggs. But with it, it took me there.");
}

/// Security review (cutquality) M1: with no quiet between words, the edges of a cut of "um" move into the words that stay.
/// FAILS at 80e0819.
#[test]
fn review_an_edge_of_a_cut_does_not_go_into_a_word_that_stays() {
    // Talk with no quiet between the words: "We saw um ten boats."
    let mut words = Vec::new();
    for (n, text) in ["We", "saw", "um", "ten", "boats."].iter().enumerate() {
        words.push(Word { text: (*text).into(), start: ms(n as f64 * 0.4), end: ms(n as f64 * 0.4 + 0.4), confidence: 0.9 });
    }
    let sentences = vec![Sentence { text: "We saw um ten boats.".into(), start: 0.0, end: 2.0, first_word: 0, word_count: 5 }];
    let transcript = Transcript { language: "en".into(), model: "t".into(), words, sentences };
    // The level is the same all through the talk, but for 2.5 dB less in the middle of "ten".
    let samples: Vec<f32> = (0..16_000 * 4).map(|index| {
        let at = index as f64 / 16_000.0;
        let level = if at >= 2.0 { 0.0 } else if (1.33..1.35).contains(&at) { 0.15 } else { 0.2 };
        if index % 2 == 0 { level } else { -level }
    }).collect();
    let sound = Sound::of(&samples).unwrap();
    let folder = scratch("tighten-review-edge");
    let made = run(&folder, &folder, &info(4.0), &transcript, Some(&sound), at(Strength::Normal), None).unwrap();
    let cut = made.doc["cuts"].as_object().unwrap().values().find(|cut| cut["reason"] == "filler").unwrap();
    let (from, to) = (cut["in"].as_f64().unwrap(), cut["out"].as_f64().unwrap());
    // "saw" ends at 0.8 and "ten" starts at 1.2.
    assert!(from >= 0.8 - 0.05 && to <= 1.2 + 0.05, "the cut of \"um\" (0.8 to 1.2) is {from} to {to}");
}

/// Security review (cutquality) M2: a word whose time was stretched back over an "um" is moved past a word said under it,
/// the words are then out of order, and the whole edit fails. FAILS at 80e0819.
#[test]
fn review_a_word_moved_off_an_um_stays_before_the_next_one() {
    let words = vec![
        Word { text: "right".into(), start: 1.0, end: 3.0, confidence: 0.9 },
        // Another voice, too soft to be heard over the room.
        Word { text: "yes.".into(), start: 1.1, end: 1.5, confidence: 0.9 },
    ];
    let sentences = vec![Sentence { text: "right yes.".into(), start: 1.0, end: 3.0, first_word: 0, word_count: 2 }];
    let transcript = Transcript { language: "en".into(), model: "t".into(), words, sentences };
    let mut samples = vec![0.0f32; 16_000 * 4];
    let mut voice = |from: f64, to: f64, (low, high): (f64, f64)| {
        let mut phase = 0.0;
        let (first, last) = ((from * 16_000.0) as usize, (to * 16_000.0) as usize);
        for index in first..last {
            phase += std::f64::consts::TAU * (low + (high - low) * (index - first) as f64 / (last - first) as f64) / 16_000.0;
            samples[index] = (0.2 * phase.sin() + 0.1 * (2.0 * phase).sin()) as f32;
        }
    };
    voice(1.6, 1.95, (120.0, 119.0));
    voice(2.2, 3.0, (110.0, 210.0));
    let sound = Sound::of(&samples).unwrap();
    let folder = scratch("tighten-review-order");
    let made = run(&folder, &folder, &info(4.0), &transcript, Some(&sound), at(Strength::Normal), None);
    assert!(made.is_ok(), "{:#}", made.err().unwrap());
}

/// A model that cuts nothing, and answers the question about motion graphics with what `picks` makes of the numbered
/// words; `asked` keeps that question.
struct Graphics {
    picks: fn(&dyn Fn(&str) -> usize) -> Value,
    asked: std::sync::Mutex<Option<String>>,
    fails: bool,
}

impl Graphics {
    fn new(picks: fn(&dyn Fn(&str) -> usize) -> Value) -> Self {
        Graphics { picks, asked: Default::default(), fails: false }
    }
}

impl ModelProvider for Graphics {
    fn id(&self) -> &str {
        "openrouter"
    }
    fn label(&self) -> &str {
        "The test model"
    }
    fn status(&self) -> ProviderStatus {
        ProviderStatus { installed: true, signed_in: true, ..ProviderStatus::missing(self) }
    }
    fn ask_json(&self, prompt: &str, _schema: &Value, _options: &AskOptions) -> anyhow::Result<Value> {
        if !prompt.starts_with(motion::ASKS) {
            return Ok(json!({"cuts": [], "key_lines": []}));
        }
        *self.asked.lock().unwrap() = Some(prompt.to_string());
        if self.fails {
            return Err(Problem::busy("The test model", "test").into());
        }
        let number = |word: &str| {
            let tail = format!(":{word}");
            prompt.split_whitespace().find_map(|token| token.strip_suffix(&tail)?.parse().ok()).unwrap_or_else(|| panic!("no {word} in {prompt}"))
        };
        Ok((self.picks)(&number))
    }
}

const ADVICE: [(f64, &str); 7] = [
    (0.1, "Here is one thing about your morning routine."),
    (0.2, "Um, most people reach for a phone before getting up."),
    (1.5, "The answer surprised nearly everyone on our whole team."),
    (0.2, "We asked 40,000 people what they did instead."),
    (0.2, "They sat by a window and drank some water."),
    (2.0, "No screens, no news and nothing to read at all."),
    (0.2, "You win the day by choosing what comes first."),
];

fn picks(number: &dyn Fn(&str) -> usize) -> Value {
    json!({"moments": [
        {"kind": "side_text", "from": number("Here"), "to": number("one"), "mark": 8, "lines": ["One habit"]},
        {"kind": "count", "from": number("40,000"), "to": number("what"), "mark": 10, "number": 40000, "lines": ["survey size"]},
        {"kind": "side_text", "from": number("You"), "to": number("first."), "mark": 9, "lines": ["Morning anchor"]},
    ]})
}

#[test]
fn motion_graphics_are_picked_from_the_words_that_are_left_and_are_the_same_in_the_video_and_the_document() {
    let model = Graphics::new(picks);
    let settings = Settings { motion: true, ..Settings::default() };
    let made = made(&ADVICE, settings, Some(&model));
    let asked = model.asked.lock().unwrap().clone().unwrap();
    assert!(asked.contains(":40,000") && !asked.contains(":Um,"), "{asked}");
    assert_eq!(made.summary.motion, 3, "{:?}", made.clip.motion);
    let moments = made.doc["motion"].as_object().unwrap();
    for (n, one) in made.clip.motion.iter().enumerate() {
        let held = &moments[&format!("m{}", n + 1)];
        assert_eq!((held["from"]["src"].as_f64(), held["to"]["src"].as_f64()), (Some(one.start), Some(one.end)));
        assert!(held.get("start").is_none() && held.get("emoji").is_none());
        // It starts on a word that is left.
        assert!(made.clip.kept.iter().any(|span| one.start >= span.start && one.start < span.end), "{one:?}");
    }
    assert_eq!((moments["m2"]["kind"].as_str(), moments["m2"]["value"].as_f64(), moments["m2"]["text"].as_str()), (Some("count"), Some(40000.0), Some("survey size")));
    assert_eq!(moments["m3"]["text"], "Morning anchor");
    // The clip file takes them.
    crate::clips::save(&scratch("tighten-motion").join("1.json"), &made.clip).unwrap();
}

#[test]
fn motion_graphics_are_only_asked_for_when_wanted_and_the_edit_is_made_without_them_when_that_fails() {
    let model = Graphics::new(picks);
    let plain = made(&ADVICE, Settings::default(), Some(&model));
    assert!(model.asked.lock().unwrap().is_none() && plain.clip.motion.is_empty() && plain.doc.get("motion").is_none());
    let settings = Settings { motion: true, ..Settings::default() };
    assert!(made(&ADVICE, settings, None).clip.motion.is_empty());
    for model in [Graphics { fails: true, ..Graphics::new(picks) }, Graphics::new(|_| json!({"moments": "none"})), Graphics::new(|_| json!({"moments": []}))] {
        let made = made(&ADVICE, settings, Some(&model));
        assert!(model.asked.lock().unwrap().is_some() && made.clip.motion.is_empty() && made.doc.get("motion").is_none());
        assert!(made.summary.model_used);
    }
}

/// The test model of the clean look: nothing to cut, and these opening words.
struct Opens {
    words: &'static str,
    asked: std::sync::Mutex<Vec<String>>,
}

impl ModelProvider for Opens {
    fn id(&self) -> &str {
        "openrouter"
    }
    fn label(&self) -> &str {
        "The test model"
    }
    fn status(&self) -> ProviderStatus {
        ProviderStatus { installed: true, signed_in: true, ..ProviderStatus::missing(self) }
    }
    fn ask_json(&self, prompt: &str, _schema: &Value, _options: &AskOptions) -> anyhow::Result<Value> {
        self.asked.lock().unwrap().push(prompt.to_string());
        Ok(if prompt.starts_with(HOOK_ASKS) { json!({"words": self.words}) } else { json!({"cuts": [], "key_lines": []}) })
    }
}

fn clean() -> Settings {
    Settings { motion: true, style: Some(Style::Clean), ..Settings::default() }
}

#[test]
fn a_clean_video_opens_with_a_few_words_is_punched_in_and_has_no_graphics() {
    let model = Opens { words: "Build your morning first.", asked: Default::default() };
    let made_clean = made(&ADVICE, clean(), Some(&model));
    let clip = &made_clean.clip;
    assert!(clip.clean() && clip.motion.is_empty() && made_clean.doc.get("motion").is_none());
    assert_eq!(made_clean.doc["motionStyle"], json!({"look": "clean", "accent": "#ffe23d", "fonts": "bold"}));
    // Its words have their own font and colour, and sit on a picture that fills the frame.
    let recipe = clip.recipe.as_ref().unwrap();
    assert!(recipe.brand.is_none() && recipe.captions.place == Some(crate::clips::CaptionPlace::Chest) && recipe.fills_frame());
    assert_eq!((clip.captions.style.as_str(), &made_clean.doc["captions"]["place"]), ("clean", &json!("chest")));
    assert_eq!(clip.hook_words.as_ref().map(|hook| (hook.text.as_str(), hook.seconds)), Some(("Build your morning first", 3.0)));
    assert_eq!(made_clean.doc["texts"]["hook"], json!({"kind": "text", "text": "Build your morning first", "from": {"t": 0}, "to": {"t": 3.0}, "x": 0.5, "y": 0.2}));
    // Punches, on words or on the jump cuts they hide, in and out; the document holds the ones that are in.
    assert!(!clip.zooms.is_empty() && clip.zooms.iter().enumerate().all(|(n, step)| step.zoom == if n % 2 == 0 { PUNCH } else { 1.0 }), "{:?}", clip.zooms);
    assert!(clip.zooms.iter().all(|step| clip.words.iter().any(|word| (word.start - step.at).abs() < 1e-9) || clip.kept.iter().any(|span| span.start == step.at)), "{:?} {:?}", clip.zooms, clip.kept);
    assert_eq!(made_clean.doc["zooms"].as_object().unwrap().len(), clip.zooms.len().div_ceil(2));
    // One question for the cuts, one for the opening words: none about graphics.
    assert_eq!(model.asked.lock().unwrap().len(), 2);
    crate::clips::save(&scratch("tighten-clean").join("1.json"), clip).unwrap();

    // Words that may not be shown are left off, and so is the video without a model.
    let model = Opens { words: "see www.example.com now", asked: Default::default() };
    assert!(made(&ADVICE, clean(), Some(&model)).clip.hook_words.is_none());
    let alone = made(&ADVICE, clean(), None);
    assert!(alone.clip.hook_words.is_none() && alone.doc.get("texts").is_none() && alone.clip.clean());
    // Without the setting nothing of it is there.
    let model = Opens { words: "Not asked", asked: Default::default() };
    let plain = made(&ADVICE, Settings::default(), Some(&model));
    assert!(!plain.clip.clean() && plain.clip.hook_words.is_none() && plain.doc.get("motionStyle").is_none() && plain.doc.get("texts").is_none());
    assert_eq!(model.asked.lock().unwrap().len(), 1);
}

#[test]
fn a_design_that_has_labels_only_asks_for_nothing_else() {
    let (transcript, _) = talk(&ADVICE);
    let words = &transcript.words;
    let kept = [crate::clips::Span { start: 0.0, end: words[words.len() - 1].end }];
    let labels = Graphics::new(|number| json!({"moments": [{"kind": "side_text", "from": number("You"), "to": number("first."), "mark": 9, "lines": ["Morning anchor"]}]}));
    let found = motion::pick(&scratch("tighten-chapters"), words, &transcript.sentences, &kept, Some(crate::clips::Look::Chapters), &labels);
    assert!(!found.is_empty() && found.iter().all(|one| one.kind == crate::clips::MotionKind::SideText), "{found:?}");
}

#[test]
fn the_setting_is_asked_for_by_name() {
    let settings: Settings = serde_json::from_value(json!({"strength": "normal", "style": "clean"})).unwrap();
    assert_eq!(settings.style, Some(Style::Clean));
    assert!(serde_json::from_value::<Settings>(json!({"style": "loud"})).is_err());
    assert_eq!(serde_json::to_value(Settings::default()).unwrap().get("style"), None);
}

#[test]
fn both_questions_of_the_longest_recording_fit_within_the_money_for_one_edit() {
    // Words no rule takes for a stumble: ten sentences of 145, about as much as a video of ten minutes says.
    let said: Vec<String> = (0..10).map(|line| (0..145).map(|n| format!("{}{}ing", (b'a' + (n % 26) as u8) as char, (b'a' + ((n / 26 + line) % 26) as u8) as char)).collect::<Vec<_>>().join(" ")).collect();
    let sentences: Vec<(f64, &str)> = said.iter().map(|line| (0.2, line.as_str())).collect();
    let model = Graphics::new(|_| json!({"moments": []}));
    let (transcript, _) = talk(&sentences);
    let folder = scratch("tighten-motion-cost");
    run(&folder, &folder, &info(700.0), &transcript, None, Settings { motion: true, ..Settings::default() }, Some(&model)).unwrap();
    let question = model.asked.lock().unwrap().clone().unwrap();
    // (Three bytes to a token is the budget's own, high, count; 1500 tokens of answer at Sonnet's 10 USD a million.)
    let worst = (question.len() + 2500) as f64 / 3.0 * 2e-6 + 1500.0 * 10e-6;
    // A first question of a long recording has been seen to cost under 0.035 USD.
    assert!(worst + 0.035 <= MOST_USD, "{worst}");
}

// SECURITY-REVIEW-hifiller.md. "की कि" (did, that) and "मैं main" (I, main) are two words each, written alike in Roman letters.
#[test]
fn two_words_written_alike_in_roman_letters_are_both_kept() {
    for meant in ["Maine koshish ki ki woh samjhe.", "Ab main main point pe aata hoon."] {
        assert_eq!(hinglish(&[(0.0, meant)]), meant);
    }
}
