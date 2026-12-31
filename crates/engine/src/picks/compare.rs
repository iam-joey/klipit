//! The old way of picking (one model reads everything) against the new one (a cheap model reads, a strong one decides), on the
//! same transcript: the clips of each, what each cost and how long it took, as one HTML page. Run by the `pick-compare`
//! program.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context, Result};
use serde_json::Value;

use super::{pick_by, Cancel, Finished, Options, Pick, Recipe};
use crate::costs::{self, Summary};
use crate::intake::{self, Kind, VideoInfo};
use crate::model::fake::FakePicker;
use crate::model::prices::{self, Usage};
use crate::model::tiers::Tiers;
use crate::model::{self, AskOptions, ModelProvider, ProviderStatus};
use crate::moments;
use crate::paths;
use crate::speech::{self, Transcript};

/// What to compare on, and how.
pub struct Setup {
    /// A video's work folder, or a `transcript.json` on its own.
    pub input: PathBuf,
    /// The provider's id ("openrouter"); the one Clipkit would use when not given.
    pub provider: Option<String>,
    pub count: Option<usize>,
    /// Stand-in answers and estimated costs: nothing is sent anywhere.
    pub fake: bool,
    /// An empty folder to work in. Nothing of the input's folder is changed.
    pub work: PathBuf,
}

pub struct Run {
    pub name: &'static str,
    pub models: String,
    pub clips: Vec<Pick>,
    pub cost: Summary,
    pub seconds: f64,
}

pub struct Comparison {
    pub title: String,
    pub video_seconds: f64,
    pub fake: bool,
    pub transcript: Transcript,
    pub old: Run,
    pub new: Run,
}

/// What stands for the model in a fake run: the fake's answers, with what they would have cost worked out from the size of
/// what is sent (four letters to a token).
#[derive(Default)]
struct Estimating {
    asked: AtomicUsize,
}

impl ModelProvider for Estimating {
    fn id(&self) -> &str {
        "fake"
    }
    fn label(&self) -> &str {
        "The stand-in model"
    }
    fn status(&self) -> ProviderStatus {
        ProviderStatus { installed: true, signed_in: true, ..ProviderStatus::missing(self) }
    }
    fn model_for(&self, options: &AskOptions) -> Option<String> {
        Some(options.model.clone().unwrap_or_else(|| crate::model::openrouter::MODELS[0].id.to_string()))
    }
    fn ask_json(&self, prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let reply = FakePicker.ask_json(prompt, schema, options);
        let sent = prompt.len() + options.system.as_deref().map_or(0, str::len) + schema.to_string().len();
        let used = Usage { input_tokens: sent as u64 / 4, output_tokens: reply.as_ref().map_or(0, |reply| reply.to_string().len() as u64 / 4), ..Usage::default() };
        prices::report_usage(used.priced(&self.model_for(options).unwrap_or_default()));
        reply
    }
}

/// The video's facts and words, from a work folder or from a transcript file alone.
fn read_input(input: &Path) -> Result<(VideoInfo, Transcript)> {
    if input.is_dir() {
        return Ok((intake::open(input)?.info, speech::saved(input)?));
    }
    let transcript: Transcript = serde_json::from_str(&std::fs::read_to_string(input).with_context(|| format!("could not read {}", input.display()))?)
        .with_context(|| format!("{} is not a transcript", input.display()))?;
    let duration = transcript.sentences.last().map_or(0.0, |sentence| sentence.end);
    let title = input.file_stem().map_or_else(|| "Video".to_string(), |name| name.to_string_lossy().into_owned());
    let info = VideoInfo {
        key: "compare".into(),
        kind: Kind::File,
        origin: input.display().to_string(),
        title,
        channel: None,
        duration,
        width: 1920,
        height: 1080,
        fps: 30.0,
        chapters: Vec::new(),
        has_captions: false,
        description: None,
        language: Some(transcript.language.clone()),
    };
    Ok((info, transcript))
}

/// A work folder of its own for one way of picking: it starts from nothing, so that both ways pay in full.
fn work_folder(setup: &Setup, name: &str, transcript: &Transcript) -> Result<PathBuf> {
    let folder = setup.work.join(name);
    std::fs::create_dir_all(&folder)?;
    let has_sound = setup.input.is_dir() && setup.input.join(intake::SPEECH_FILE).is_file();
    if setup.input.is_dir() {
        // What the loud moments are found from. The sound is linked, not copied: it is large and only read.
        for file in ["video.json", moments::MOMENTS_FILE] {
            if setup.input.join(file).is_file() {
                std::fs::copy(setup.input.join(file), folder.join(file))?;
            }
        }
        if has_sound {
            let (from, to) = (setup.input.join(intake::SPEECH_FILE), folder.join(intake::SPEECH_FILE));
            if std::fs::hard_link(&from, &to).is_err() {
                std::fs::copy(&from, &to)?;
            }
        }
    }
    if !has_sound {
        moments::save_without_sound(&folder, transcript, "podcast")?;
    }
    Ok(folder)
}

fn run(setup: &Setup, name: &'static str, info: &VideoInfo, transcript: &Transcript, provider: &dyn ModelProvider, tiers: Option<Tiers>) -> Result<Run> {
    let folder = work_folder(setup, if tiers.is_some() { "new" } else { "old" }, transcript)?;
    let models = match &tiers {
        Some(tiers) => format!("{} reads, {} decides", tiers.cheap.model, tiers.strong.model),
        None => provider.model_for(&AskOptions::default()).unwrap_or_else(|| provider.label().to_string()),
    };
    let options = Options { count: setup.count, content_type: Some("podcast".into()), ..Options::default() };
    let recipe = Recipe { tiers, answers: None, early: false };
    let finished: Finished = pick_by(&folder, info, transcript, provider, &options, recipe, &Cancel::default(), &mut |_| {}).with_context(|| format!("the {name} could not be run"))?;
    Ok(Run { name, models, clips: finished.picks.best().to_vec(), cost: costs::summary(&folder), seconds: finished.seconds })
}

/// Picks both ways.
pub fn compare(setup: &Setup) -> Result<Comparison> {
    let (info, transcript) = read_input(&setup.input)?;
    let provider: Box<dyn ModelProvider> = if setup.fake {
        Box::new(Estimating::default())
    } else {
        match &setup.provider {
            Some(id) => model::providers().into_iter().find(|provider| provider.id() == id.as_str()).with_context(|| format!("there is no provider called {id}"))?,
            None => model::default_provider()?,
        }
    };
    let old = run(setup, "old way", &info, &transcript, provider.as_ref(), None)?;
    let new = run(setup, "new way", &info, &transcript, provider.as_ref(), Some(Tiers::chosen(provider.as_ref())))?;
    Ok(Comparison { title: info.title, video_seconds: info.duration, fake: setup.fake, transcript, old, new })
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Whether two clips are mostly the same stretch: more than half of the shorter one is shared.
fn same(a: &Pick, b: &Pick) -> bool {
    let shared = a.end.min(b.end) - a.start.max(b.start);
    shared > 0.5 * (a.end - a.start).min(b.end - b.start)
}

fn clips_html(comparison: &Comparison, run: &Run, other: &Run) -> String {
    let sentences = &comparison.transcript.sentences;
    let line = |number: usize| sentences.get(number.wrapping_sub(1)).map_or(String::new(), |sentence| escape(&sentence.text));
    let mut html = format!("<section><h2>{}</h2><p class=\"models\">{}</p><ol>", escape(run.name), escape(&run.models));
    for clip in &run.clips {
        let both = if other.clips.iter().any(|one| same(one, clip)) { "<span class=\"both\">in both</span>" } else { "" };
        html.push_str(&format!(
            "<li><h3>{title} {both}</h3><p class=\"facts\">{from} to {until} &middot; {length:.0} s &middot; {category} &middot; {total:.1} / 10</p>\
             <p><b>Starts:</b> {first}</p><p><b>Ends:</b> {last}</p><p class=\"why\">{reason}</p></li>",
            title = escape(&clip.title),
            from = moments::clock(clip.start),
            until = moments::clock(clip.end),
            length = clip.end - clip.start,
            category = clip.category.label(),
            total = clip.total,
            first = line(clip.first),
            last = line(clip.last),
            reason = escape(&clip.reason),
        ));
    }
    html.push_str("</ol></section>");
    html
}

impl Comparison {
    /// How many of the old way's clips the new way also has.
    pub fn found_again(&self) -> usize {
        self.old.clips.iter().filter(|clip| self.new.clips.iter().any(|other| same(other, clip))).count()
    }

    pub fn html(&self) -> String {
        type Cell = fn(&Run) -> String;
        let rows: [(&str, Cell); 7] = [
            ("AI cost", |run| format!("${:.3}", run.cost.ai_usd)),
            ("AI cost per hour of video", |run| format!("${:.3}", run.cost.ai_usd * 3600.0 / run.cost.video_seconds.max(1.0))),
            ("Requests", |run| run.cost.calls.to_string()),
            ("Tokens sent", |run| run.cost.input_tokens.to_string()),
            ("Tokens answered", |run| run.cost.output_tokens.to_string()),
            ("Time taken", |run| format!("{:.0} s", run.seconds)),
            ("Clips picked", |run| run.clips.len().to_string()),
        ];
        let mut table = String::from("<table><tr><th></th><th>Old way</th><th>New way</th></tr>");
        for (name, cell) in rows {
            // A summary of a folder with no `video.json` does not know the video's length.
            let with_length = |run: &Run| {
                let mut run = Run { name: run.name, models: String::new(), clips: run.clips.clone(), cost: run.cost.clone(), seconds: run.seconds };
                run.cost.video_seconds = self.video_seconds;
                cell(&run)
            };
            table.push_str(&format!("<tr><th>{name}</th><td>{}</td><td>{}</td></tr>", with_length(&self.old), with_length(&self.new)));
        }
        table.push_str("</table>");
        let warning = if self.fake {
            "<p class=\"warn\">A trial run with a stand-in model: the clips are made up and the costs are estimates. Only the number of requests and the tokens sent mean anything.</p>"
        } else {
            ""
        };
        format!(
            "<!doctype html><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>Picking compared: {title}</title><style>\
             body{{font:15px/1.5 system-ui,sans-serif;margin:24px auto;max-width:1100px;padding:0 16px}}table{{border-collapse:collapse}}th,td{{border:1px solid #ccc;padding:4px 12px;text-align:left}}\
             .columns{{display:flex;gap:24px;flex-wrap:wrap}}section{{flex:1;min-width:320px}}li{{margin-bottom:16px}}h3{{margin:0;font-size:16px}}p{{margin:4px 0}}\
             .facts,.models,.why{{color:#666}}.both{{font-size:12px;border:1px solid #2a7;color:#2a7;border-radius:8px;padding:0 6px}}.warn{{background:#fde8b0;color:#000;padding:8px 12px}}</style>\
             <h1>{title}</h1>{warning}<p>{length} of video. The new way found {again} of the old way's {of} clips.</p>{table}<div class=\"columns\">{old}{new}</div>",
            title = escape(&self.title),
            length = moments::clock(self.video_seconds),
            again = self.found_again(),
            of = self.old.clips.len(),
            old = clips_html(self, &self.old, &self.new),
            new = clips_html(self, &self.new, &self.old),
        )
    }
}

/// Where the program keeps its work while comparing: removed afterwards by the program.
pub fn work_dir() -> PathBuf {
    paths::home().join("compare").join(std::process::id().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::{scratch, with_home};
    use crate::speech::Sentence;

    #[test]
    fn both_ways_are_run_on_the_same_words_and_shown_side_by_side() {
        with_home("compare", || {
            let sentences = (0..720)
                .map(|at| Sentence { text: format!("Kai <said> thing {}.", at + 1), start: at as f64 * 5.0, end: at as f64 * 5.0 + 5.0, first_word: 0, word_count: 1 })
                .collect();
            let transcript = Transcript { language: "en".into(), model: "test".into(), words: Vec::new(), sentences };
            let folder = scratch("compare-input");
            let input = folder.join("talk.json");
            std::fs::write(&input, serde_json::to_string(&transcript).unwrap()).unwrap();
            let comparison = compare(&Setup { input, provider: None, count: Some(8), fake: true, work: folder.join("work") }).unwrap();
            assert!(!comparison.old.clips.is_empty() && !comparison.new.clips.is_empty());
            assert!(comparison.old.cost.ai_usd > comparison.new.cost.ai_usd, "{} against {}", comparison.old.cost.ai_usd, comparison.new.cost.ai_usd);
            let page = comparison.html();
            assert!(page.contains("Old way") && page.contains("stand-in model") && page.contains("Kai &lt;said&gt; thing"), "{page}");
        });
    }
}
