//! The `clipkit gaming ...` commands: the steps that find a stream's moments, one at a time, so that each can be looked at.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use anyhow::{anyhow, Result};

use super::{analyse, look, regions, regions_for, SIGNALS_FILE};
use crate::intake;
use crate::layouts::settings::Settings;
use crate::paths;
use crate::speech::{self, sources};

/// Where a clip starts and ends in the stream; `None` for a clip file with no kept part.
fn span_of(clip: &crate::clips::ClipFile) -> Option<(f64, f64)> {
    Some((clip.kept.first()?.start, clip.kept.last()?.end))
}

/// Measures the sound and reads the chat replay, and says which windows they find.
pub fn signals(input: &str, chat: Option<PathBuf>, count: usize) -> Result<()> {
    let (folder, manifest) = intake::fetch(input, &mut |_| {})?;
    let chat = match chat {
        Some(file) => Some(file),
        None if manifest.info.kind == intake::Kind::Link => {
            super::chat_for(&manifest.info.origin, &folder, &AtomicBool::new(false))?
        }
        None => None,
    };
    let started = std::time::Instant::now();
    let signals = analyse(
        &folder,
        manifest.info.duration,
        &manifest.info.chapters,
        chat.as_deref(),
        &AtomicBool::new(false),
    )?;
    eprintln!(
        "{} s of stream measured in {:.0} s; chat: {}",
        signals.seconds,
        started.elapsed().as_secs_f64(),
        signals
            .chat
            .as_ref()
            .map_or("none".to_string(), |chat| format!(
                "{} messages",
                chat.total
            ))
    );
    show(&signals, count);
    println!("{}", folder.join(SIGNALS_FILE).display());
    Ok(())
}

fn show(signals: &super::Signals, count: usize) {
    if let Some(lag) = &signals.lag {
        eprintln!(
            "chat answers the sound {:.0} s late ({}: r {:.3}, {:.1} deviations above chance); the sound is trusted {:.0}% (loud {:.0}%, shout {:.0}%, burst {:.0}%, laugh {:.0}%)",
            lag.seconds,
            if lag.clear { "measured" } else { "not clear, the default is used" },
            lag.r,
            lag.z,
            100.0 * lag.trust,
            100.0 * lag.signs[0],
            100.0 * lag.signs[1],
            100.0 * lag.signs[2],
            100.0 * lag.signs[3]
        );
    }
    for window in signals.balanced(count, 0.0, signals.seconds as f64) {
        println!("{}", super::describe(&window));
    }
}

/// Lists the best windows by every signal measured so far.
pub fn windows_of(input: &str, count: usize) -> Result<()> {
    let (folder, _) = intake::fetch(input, &mut |_| {})?;
    let signals =
        super::saved(&folder).ok_or_else(|| anyhow!("run `clipkit gaming signals` first"))?;
    show(&signals, count);
    Ok(())
}

/// Writes down only the parts of the stream around the best windows.
pub fn transcribe(
    input: &str,
    model: Option<String>,
    language: Option<&str>,
    count: usize,
    hours: f64,
) -> Result<()> {
    let id = match model.as_deref() {
        Some(id) => id.to_string(),
        None => sources::default_source()?.to_string(),
    };
    let model = speech::open(&id)?;
    let (folder, _) = intake::fetch(input, &mut |_| {})?;
    let signals =
        super::saved(&folder).ok_or_else(|| anyhow!("run `clipkit gaming signals` first"))?;
    let (kept, regions_found) = regions_for(&signals, count, hours * 3600.0);
    let seconds = regions::total_seconds(&regions_found);
    eprintln!(
        "{} windows, {} regions, {:.0} minutes of {:.0} to be written down ({:.0}% of the stream)",
        kept.len(),
        regions_found.len(),
        seconds / 60.0,
        signals.seconds as f64 / 60.0,
        100.0 * seconds / (signals.seconds as f64).max(1.0)
    );
    let mut shown = None;
    let transcript = regions::transcribe(
        &folder,
        model.as_ref(),
        language,
        &regions_found,
        &AtomicBool::new(false),
        &mut |done| {
            let percent = (done * 100.0) as u32 / 10 * 10;
            if shown != Some(percent) {
                eprintln!("Transcribing {percent}%");
                shown = Some(percent);
            }
        },
    )?;
    eprintln!(
        "{} words in {} sentences, language {}",
        transcript.words.len(),
        transcript.sentences.len(),
        transcript.language
    );
    println!("{}", folder.join(speech::TRANSCRIPT_FILE).display());
    Ok(())
}

/// Downloads the picture of the best windows and reads it: the camera, its movement and the game's cuts.
pub fn look_at(input: &str, count: usize) -> Result<()> {
    let (folder, _) = intake::fetch(input, &mut |_| {})?;
    let mut signals =
        super::saved(&folder).ok_or_else(|| anyhow!("run `clipkit gaming signals` first"))?;
    let windows = signals.balanced(count, 0.0, signals.seconds as f64);
    let settings = Settings::load(&paths::home())?;
    let cancel = AtomicBool::new(false);
    look(
        &folder,
        &mut signals,
        &windows,
        &settings,
        &cancel,
        &mut |_| {},
    )?;
    if let Some(found) = super::camera::saved(&folder) {
        if found.none {
            eprintln!(
                "no camera found in this stream ({} of {} parts found one)",
                found.votes, found.probes
            );
        } else {
            let c = found.camera;
            eprintln!(
                "camera at x {:.0}%, y {:.0}%, {:.0}% wide, {:.0}% tall ({} of {} parts agree)",
                100.0 * c.x,
                100.0 * c.y,
                100.0 * c.width,
                100.0 * c.height,
                found.votes,
                found.probes
            );
        }
    }
    let after = signals.balanced(count.min(40), 0.0, signals.seconds as f64);
    for window in &after {
        println!("{}", super::describe(window));
    }
    Ok(())
}

/// For each clip made from the stream: where it is in the stream, how it was picked, and which signals fire in it (the sound, the chat,
/// the picture, and the words' pace), as JSON on standard output, for a person to check the clips against.
pub fn explain(input: &str) -> Result<()> {
    use crate::clips;
    use crate::layouts::run::clip_files;
    let (folder, _) = intake::fetch(input, &mut |_| {})?;
    let signals =
        super::saved(&folder).ok_or_else(|| anyhow!("run `clipkit gaming signals` first"))?;
    let transcript = speech::saved(&folder)?;
    let strengths = signals.strengths();
    let live = signals.live();
    let rates = super::shape::speech_rates(&transcript.words, signals.seconds);
    let usual = super::shape::usual_rate(&rates);
    let mut out = Vec::new();
    for file in clip_files(&folder)? {
        let clip = clips::load(&file)?;
        let Some((start, end)) = span_of(&clip) else {
            eprintln!("{} has no kept part and is left out", clip.id);
            continue;
        };
        let (kinds, mut reasons) = signals.reasons(start as usize, end as usize + 1);
        let first = super::shape::payoff(&strengths, start, end).map(|(at, _)| at);
        // The reaction's peak is the payoff the clip is shaped round; the first of the strongest seconds is where the signals begin.
        let card = clip.scorecard.as_ref();
        let payoff = card
            .and_then(|c| c.peak_at)
            .map(|share| start + f64::from(share) * (end - start))
            .or_else(|| first.map(|at| super::shape::peak(&live, at) as f64));
        let gate = signals.gate(start as usize, end as usize + 1);
        let expr = signals.visual.as_ref().map_or(0.0, |v| {
            (start as usize..(end as usize + 1).min(v.expr.len()))
                .map(|s| v.expr[s])
                .fold(0.0f32, f32::max)
        });
        let from = (start as usize).min(rates.len());
        let burst = rates[from..(end as usize).clamp(from, rates.len())]
            .iter()
            .copied()
            .fold(0.0f32, f32::max);
        if usual > 0.0 && burst >= 2.0 * usual && burst >= 3.5 {
            reasons.push(format!("speech-rate burst: {burst:.1} words a second ({:.1}x the stream's usual {usual:.1})", burst / usual));
        }
        out.push(serde_json::json!({
            "id": clip.id,
            "start": start,
            "end": end,
            "seconds": clip.seconds(),
            "payoff": payoff,
            "payoff_first": first,
            "payoff_in": payoff.map(|at| at - start),
            "tail_after_peak": payoff.map(|at| end - at),
            "tail_after_first": first.map(|at| end - at),
            "gate": gate.as_ref().map(|g| serde_json::json!({"verdict": format!("{:?}", g.verdict), "dead": g.dead, "blurred": g.blurred, "menu": g.menu, "streamer": g.streamer, "notes": g.notes})),
            "face_expr_max": expr,
            "title": clip.hook.lines.join(" "),
            "category": card.and_then(|c| c.category).map(|c| c.name()),
            "why": card.map(|c| c.reason.clone()),
            "score": card.map(|c| c.total),
            "layout": clip.parts.first().map(|p| p.layout.clone()),
            "kinds": kinds,
            "signals": reasons,
        }));
    }
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}

/// The blind viewer test on the clips made from a video: each clip's words and pictures only (see [`super::blind`]). Prints how many
/// fail each test and writes every clip's answers as JSON (`out`, or `gaming-blind-eval.json` in the video's folder).
pub fn blind(input: &str, top: Option<usize>, fresh: bool, out: Option<PathBuf>) -> Result<()> {
    use super::blind::{self, Test};
    use crate::clips;
    use crate::layouts::run::clip_files;
    let (folder, manifest) = intake::fetch(input, &mut |_| {})?;
    let transcript = speech::saved(&folder)?;
    let mut files = clip_files(&folder)?;
    files.truncate(top.unwrap_or(usize::MAX));
    let mut loaded = Vec::new();
    for file in &files {
        let clip = clips::load(file)?;
        let Some((start, end)) = span_of(&clip) else {
            eprintln!("{} has no kept part and is left out", clip.id);
            continue;
        };
        loaded.push((
            clip.id.clone(),
            Test {
                start,
                end,
                title: clip.hook.lines.join(" "),
            },
        ));
    }
    let spans: Vec<(f64, f64)> = loaded
        .iter()
        .map(|(_, test)| (test.start, test.end))
        .collect();
    let fetched = blind::fetch(
        &folder,
        &spans,
        1.0,
        manifest.info.duration,
        &AtomicBool::new(false),
    )?;
    let provider = crate::model::default_provider()?;
    let ask =
        |_: &str, prompt: &str, schema: &serde_json::Value, options: &crate::model::AskOptions| {
            crate::model::ask_json(provider.as_ref(), prompt, schema, options)
        };
    let cut = |at: &[f64], out: &std::path::Path, tag: &str| {
        blind::frames_at(&folder, &fetched, at, out, tag)
    };
    const CACHE: &str = "gaming-blind-eval.json";
    if fresh {
        let _ = std::fs::remove_file(folder.join(CACHE));
    }
    let hinglish = transcript.language == crate::speech::hindi::HINDI;
    let eval = blind::Eval {
        folder: &folder,
        frames: &cut,
        words: &transcript.words,
        hinglish,
        hint: format!(
            " \"{}\" on channel \"{}\"",
            manifest.info.title,
            manifest.info.channel.clone().unwrap_or_default()
        ),
        cache: CACHE,
        step: "blind",
        ask: &ask,
    };
    let tests: Vec<Test> = loaded.iter().map(|(_, test)| test.clone()).collect();
    let outcomes = blind::run(&eval, &tests, true);
    let counts = blind::count(&outcomes);
    let rows: Vec<serde_json::Value> = loaded
        .iter()
        .zip(&outcomes)
        .map(|((id, test), outcome)| {
            serde_json::json!({"id": id, "start": test.start, "end": test.end, "seconds": test.end - test.start, "title": test.title, "blind": outcome})
        })
        .collect();
    let file = out.unwrap_or_else(|| folder.join("gaming-blind-eval-result.json"));
    paths::write_atomic(
        &file,
        &serde_json::to_string_pretty(&serde_json::json!({"counts": counts, "clips": rows}))?,
    )?;
    let long = tests
        .iter()
        .filter(|test| test.end - test.start > super::limits::normal_longest() + 0.05)
        .count();
    eprintln!(
        "{} clips, {} judged: unclear start {}, unfinished end {}, no clear moment {}, title not delivered {}; {} longer than {:.0} s",
        tests.len(),
        counts.judged,
        counts.unclear_start,
        counts.unfinished_end,
        counts.no_clear_moment,
        counts.title_not_delivered,
        long,
        super::limits::normal_longest()
    );
    println!("{}", file.display());
    Ok(())
}
