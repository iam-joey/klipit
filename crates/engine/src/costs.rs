//! What the AI work cost, for one video and over time.
//!
//! Every request to a thinking model is saved with the video (`pick-usage.json`, see [`crate::picks::usage`]) together with
//! what it used and what that comes to at API prices ([`crate::model::prices`]). This adds those up, so the cost of a video
//! (and of the app over a day, a week, all time) survives restarts and is the same wherever it is shown.
//!
//! The amounts are **API prices**. A person who uses Claude Code on a subscription is not charged them: [`AiCost::included_in_plan`]
//! says so, and the screens say "included in your plan" with the amount as what it would have cost.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::intake;
use crate::model::prices;
use crate::paths;
use crate::picks::usage::{self, Call};
use crate::speech;

/// What the requests to the thinking model for a video came to.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AiCost {
    pub calls: usize,
    /// Requests whose cost is not known: the model has no price, or the program did not say what it used.
    pub unpriced_calls: usize,
    /// US dollars at API prices, added up over the requests whose cost is known. `None` when none is.
    pub usd: Option<f64>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    /// The models that did the work (`Sonnet 5.5`), in the order they were first used.
    pub models: Vec<String>,
    /// Every request was made through Claude Code on a subscription, so the money is not charged.
    pub included_in_plan: bool,
}

/// What the requests in `calls` came to. `None` when there were none.
pub fn ai_cost(calls: &[Call]) -> Option<AiCost> {
    if calls.is_empty() {
        return None;
    }
    let mut total = AiCost {
        calls: calls.len(),
        included_in_plan: true,
        ..AiCost::default()
    };
    for call in calls {
        let Some(used) = &call.usage else {
            total.unpriced_calls += 1;
            total.included_in_plan = false;
            continue;
        };
        total.input_tokens += used.input_tokens;
        total.output_tokens += used.output_tokens;
        total.cache_read_tokens += used.cache_read_tokens;
        total.cache_write_tokens += used.cache_write_tokens;
        total.included_in_plan &= used.included_in_plan;
        match used.cost_usd {
            Some(cost) => *total.usd.get_or_insert(0.0) += cost,
            None => total.unpriced_calls += 1,
        }
        if let Some(name) = used.model.as_ref().or(call.model.as_ref()) {
            if !total.models.contains(name) {
                total.models.push(name.clone());
            }
        }
    }
    Some(total)
}

/// What the cloud speech service is estimated to have charged for the video's sound.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SpeechCost {
    pub service: String,
    pub minutes: f64,
    /// An estimate: the service's price by the minute times the video's length.
    pub usd: f64,
}

/// Everything the AI cost for one video.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct VideoCost {
    pub ai: Option<AiCost>,
    /// Only when the transcript was made by a cloud service; a speech model on this Mac costs nothing.
    pub speech: Option<SpeechCost>,
}

/// What the AI cost for the video in `folder`, from what was saved there.
pub fn of_video(folder: &Path) -> VideoCost {
    VideoCost {
        ai: ai_of(folder),
        speech: speech_of(folder),
    }
}

/// What the thinking model cost for the video in `folder`.
pub fn ai_of(folder: &Path) -> Option<AiCost> {
    ai_cost(&usage::saved(folder).calls)
}

fn speech_of(folder: &Path) -> Option<SpeechCost> {
    let transcript = speech::saved(folder).ok()?;
    let service = speech::services::find(&transcript.model)?;
    let minutes = intake::open(folder).ok()?.info.duration / 60.0;
    Some(SpeechCost {
        service: service.label.to_string(),
        minutes,
        usd: prices::speech_cost(minutes),
    })
}

/// The use of one model over a stretch of time.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ModelUsage {
    pub model: String,
    pub calls: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    /// At API prices; `None` when the model has no price.
    pub usd: Option<f64>,
}

/// All the thinking-model use over a stretch of time, and the same split by model.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct UsagePeriod {
    pub calls: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    /// At API prices, over the requests whose cost is known.
    pub usd: f64,
    pub by_model: Vec<ModelUsage>,
}

/// The app's thinking-model use, added up from what every video saved.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct UsageReport {
    pub last_24_hours: UsagePeriod,
    pub last_7_days: UsagePeriod,
    pub all_time: UsagePeriod,
}

const DAY: u64 = 24 * 3600;

/// The use over the last day, the last week and all time, from every video's saved requests.
pub fn report() -> UsageReport {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    report_in(&paths::videos_dir(), now)
}

fn report_in(videos: &Path, now: u64) -> UsageReport {
    let mut by_model: [BTreeMap<String, ModelUsage>; 3] = Default::default();
    let mut report = UsageReport::default();
    let folders = std::fs::read_dir(videos).into_iter().flatten().flatten();
    for call in folders.flat_map(|folder| usage::saved(&folder.path()).calls) {
        let Some(used) = &call.usage else { continue };
        let age = now.saturating_sub(call.at);
        let periods = [
            (&mut report.last_24_hours, age < DAY),
            (&mut report.last_7_days, age < 7 * DAY),
            (&mut report.all_time, true),
        ];
        for (index, (period, within)) in periods.into_iter().enumerate() {
            if !within {
                continue;
            }
            period.calls += 1;
            period.input_tokens += used.input_tokens;
            period.output_tokens += used.output_tokens;
            period.cache_read_tokens += used.cache_read_tokens;
            period.cache_write_tokens += used.cache_write_tokens;
            period.usd += used.cost_usd.unwrap_or(0.0);
            let name = used
                .model
                .clone()
                .or_else(|| call.model.clone())
                .unwrap_or_else(|| "Unknown model".into());
            let model = by_model[index]
                .entry(name.clone())
                .or_insert_with(|| ModelUsage {
                    model: name,
                    ..ModelUsage::default()
                });
            model.calls += 1;
            model.input_tokens += used.input_tokens;
            model.output_tokens += used.output_tokens;
            model.cache_read_tokens += used.cache_read_tokens;
            model.cache_write_tokens += used.cache_write_tokens;
            if let Some(cost) = used.cost_usd {
                *model.usd.get_or_insert(0.0) += cost;
            }
        }
    }
    for (period, models) in [
        &mut report.last_24_hours,
        &mut report.last_7_days,
        &mut report.all_time,
    ]
    .into_iter()
    .zip(by_model)
    {
        let mut models: Vec<ModelUsage> = models.into_values().collect();
        // The biggest spender first.
        models.sort_by(|a, b| {
            b.usd
                .unwrap_or(0.0)
                .total_cmp(&a.usd.unwrap_or(0.0))
                .then(b.calls.cmp(&a.calls))
        });
        period.by_model = models;
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::prices::Usage;
    use crate::process::{scratch, with_home};

    fn call(at: u64, usage: Option<Usage>) -> Call {
        Call {
            step: "ranking".into(),
            at,
            seconds: 1.0,
            answered: true,
            model: Some("Sonnet".into()),
            usage,
        }
    }

    fn used(input: u64, output: u64, model: &str, in_plan: bool) -> Usage {
        Usage {
            input_tokens: input,
            output_tokens: output,
            included_in_plan: in_plan,
            ..Usage::default()
        }
        .priced(model)
    }

    #[test]
    fn the_cost_of_a_video_is_every_request_added_up() {
        let calls = [
            call(1, Some(used(30_000, 4_000, "sonnet", true))),
            call(2, Some(used(8_000, 2_000, "sonnet", true))),
            call(3, Some(used(1_000_000, 0, "claude-haiku-5-5", true))),
        ];
        let cost = ai_cost(&calls).unwrap();
        assert_eq!((cost.calls, cost.unpriced_calls), (3, 0));
        assert_eq!((cost.input_tokens, cost.output_tokens), (1_038_000, 6_000));
        // Sonnet: 38k in at $2 and 6k out at $10 = $0.136; Haiku: 1M in at $0.10.
        assert!(
            (cost.usd.unwrap() - (0.136 + 0.10)).abs() < 1e-9,
            "{:?}",
            cost.usd
        );
        assert_eq!(cost.models, ["Sonnet 5.5", "Haiku 5.5"]);
        assert!(cost.included_in_plan);
        assert_eq!(ai_cost(&[]), None);
    }

    #[test]
    fn a_request_with_no_known_price_is_counted_but_adds_no_money_and_a_plan_covers_only_if_it_covers_all(
    ) {
        let calls = [
            call(1, Some(used(1000, 100, "sonnet", false))),
            call(2, Some(used(5000, 500, "some-local-model", false))),
            call(3, None),
        ];
        let cost = ai_cost(&calls).unwrap();
        assert_eq!((cost.calls, cost.unpriced_calls), (3, 2));
        assert!((cost.usd.unwrap() - 0.003).abs() < 1e-9);
        assert_eq!(cost.models, ["Sonnet 5.5", "some-local-model"]);
        assert!(!cost.included_in_plan);

        // Nothing priced at all: the cost is unknown, not zero.
        let none = ai_cost(&[call(1, Some(used(10, 1, "gpt-4o", false)))]).unwrap();
        assert_eq!((none.usd, none.unpriced_calls), (None, 1));
        let nothing_said = ai_cost(&[call(1, None)]).unwrap();
        assert_eq!((nothing_said.usd, nothing_said.input_tokens), (None, 0));
    }

    #[test]
    fn the_cost_is_kept_with_the_video_and_read_back() {
        let folder = scratch("costs-saved");
        let meter = usage::Meter::default();
        // A provider that says what it used, asked through the meter as the picking step does.
        struct Says;
        impl crate::model::ModelProvider for Says {
            fn id(&self) -> &str {
                "claude"
            }
            fn label(&self) -> &str {
                "Claude Code"
            }
            fn status(&self) -> crate::model::ProviderStatus {
                crate::model::ProviderStatus::missing(self)
            }
            fn ask_json(
                &self,
                _: &str,
                _: &serde_json::Value,
                _: &crate::model::AskOptions,
            ) -> anyhow::Result<serde_json::Value> {
                prices::report_usage(used(38_000, 6_000, "sonnet", false));
                Ok(serde_json::Value::Null)
            }
        }
        let log = crate::logging::capture(|| {
            let provider = meter.step(&Says, "ranking");
            crate::model::ask_json(
                &provider,
                "PRIVATE PROMPT TEXT",
                &serde_json::json!({}),
                &crate::model::AskOptions::default(),
            )
            .unwrap();
        });
        meter.save(&folder).unwrap();
        let cost = of_video(&folder).ai.unwrap();
        assert_eq!((cost.input_tokens, cost.output_tokens), (38_000, 6_000));
        assert!((cost.usd.unwrap() - 0.136).abs() < 1e-9);
        // The model call's line in the log says what it used and cost, never what was asked.
        assert!(
            log.contains("input_tokens=38000")
                && log.contains("output_tokens=6000")
                && log.contains("cost_usd=0.136"),
            "{log}"
        );
        assert!(!log.contains("PRIVATE PROMPT TEXT"), "{log}");
        // Nothing saved for a video that made no request.
        assert_eq!(of_video(&scratch("costs-none")), VideoCost::default());
    }

    #[test]
    fn a_cloud_transcript_is_estimated_by_the_minute_and_a_local_one_is_free() {
        with_home("costs-speech", || {
            let folder = paths::videos_dir().join("youtube-abc");
            std::fs::create_dir_all(&folder).unwrap();
            let manifest = |duration: f64| {
                serde_json::json!({"info": {"key": "youtube-abc", "kind": "link", "origin": "https://youtu.be/abc", "title": "t",
                    "channel": null, "duration": duration, "width": 1920, "height": 1080, "fps": 30.0, "chapters": [],
                    "has_captions": false, "language": null}, "audio": null, "speech": "speech.m4a", "sections": []})
            };
            std::fs::write(folder.join("video.json"), manifest(3600.0).to_string()).unwrap();
            let transcript = |model: &str| {
                serde_json::json!({"language": "en", "model": model, "sentences": [], "words": []})
                    .to_string()
            };
            std::fs::write(folder.join("transcript.json"), transcript("deepgram")).unwrap();
            let cost = speech_of(&folder).expect("a cloud transcript has an estimate");
            assert_eq!(cost.service, "Deepgram");
            assert!(
                (cost.minutes - 60.0).abs() < 1e-9 && (cost.usd - 0.258).abs() < 1e-9,
                "{cost:?}"
            );
            std::fs::write(
                folder.join("transcript.json"),
                transcript("whisper-turbo-compressed"),
            )
            .unwrap();
            assert_eq!(speech_of(&folder), None);
        });
    }

    #[test]
    fn the_report_adds_up_the_last_day_the_last_week_and_all_time_split_by_model() {
        let videos = scratch("costs-report");
        let now = 100 * DAY;
        let write = |key: &str, calls: Vec<Call>| {
            let folder = videos.join(key);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(
                folder.join("pick-usage.json"),
                serde_json::json!({"calls": calls}).to_string(),
            )
            .unwrap();
        };
        write(
            "a",
            vec![
                call(now - 3600, Some(used(1_000_000, 0, "sonnet", true))),
                call(now - 3 * DAY, Some(used(1_000_000, 0, "haiku", true))),
                call(now - 30 * DAY, Some(used(1_000_000, 100_000, "opus", true))),
            ],
        );
        write(
            "b",
            vec![
                call(now - 100, Some(used(500_000, 0, "sonnet", true))),
                call(now - 100, None),
            ],
        );
        let report = report_in(&videos, now);
        assert_eq!(
            (
                report.last_24_hours.calls,
                report.last_7_days.calls,
                report.all_time.calls
            ),
            (2, 3, 4)
        );
        assert!(
            (report.last_24_hours.usd - 3.0).abs() < 1e-9,
            "{}",
            report.last_24_hours.usd
        );
        assert!((report.last_7_days.usd - 3.1).abs() < 1e-9);
        assert!((report.all_time.usd - (3.1 + 6.0)).abs() < 1e-9);
        let day = &report.last_24_hours.by_model;
        assert_eq!(day.len(), 1);
        assert_eq!(
            (day[0].model.as_str(), day[0].calls, day[0].input_tokens),
            ("Sonnet 5.5", 2, 1_500_000)
        );
        let all: Vec<&str> = report
            .all_time
            .by_model
            .iter()
            .map(|m| m.model.as_str())
            .collect();
        assert_eq!(
            all,
            ["Opus 5.5", "Sonnet 5.5", "Haiku 5.5"],
            "the biggest spender first"
        );
        assert_eq!(
            report_in(&scratch("costs-empty"), now),
            UsageReport::default()
        );
    }
}
