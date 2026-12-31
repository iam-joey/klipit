//! What the language models and the cloud speech service cost, in one place that is easy to update.
//!
//! Prices are US dollars per million tokens: the Anthropic API rates as of 2026-11-03, the Gemini API rates as of 2026-12-29
//! (from Google's own pricing page; OpenRouter reports its own cost in each reply, so it has no entries here). Change a number here and the Settings
//! menus, the cost shown for each video and the log all follow. Nothing here is a bill: a person on a Claude plan is not charged
//! these amounts, and a service's own price list is the last word.

use std::cell::RefCell;

use serde::{Deserialize, Serialize};

/// The rates of one model.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Price {
    /// What the API (and `claude --model`) calls it: `claude-sonnet-5-5`.
    pub id: &'static str,
    /// What people call it: `Sonnet 5.5`.
    pub label: &'static str,
    /// Dollars per million tokens sent.
    pub input: f64,
    /// Dollars per million tokens written.
    pub output: f64,
    /// Dollars per million tokens read back from the cache, when the price list gives one (otherwise they cost as input).
    pub cache_read: Option<f64>,
}

const fn price(
    id: &'static str,
    label: &'static str,
    input: f64,
    output: f64,
    cache_read: Option<f64>,
) -> Price {
    Price {
        id,
        label,
        input,
        output,
        cache_read,
    }
}

pub const SONNET_5_5: Price = price("claude-sonnet-5-5", "Sonnet 5.5", 2.00, 10.00, Some(0.10));
pub const HAIKU_5_5: Price = price("claude-haiku-5-5", "Haiku 5.5", 0.10, 0.50, None);
pub const OPUS_5_5: Price = price("claude-opus-5-5", "Opus 5.5", 4.00, 20.00, Some(0.20));
pub const FABLE_5_2: Price = price("claude-fable-5-2", "Fable 5.2", 8.00, 40.00, Some(0.20));
pub const FABLE_5_1: Price = price("claude-fable-5-1", "Fable 5.1", 10.00, 50.00, None);
pub const FABLE_5: Price = price("claude-fable-5", "Fable 5", 10.00, 50.00, None);
pub const OPUS_5: Price = price("claude-opus-5", "Opus 5", 5.00, 25.00, None);
pub const OPUS_4_8: Price = price("claude-opus-4-8", "Opus 4.8", 5.00, 25.00, None);
pub const OPUS_4_7: Price = price("claude-opus-4-7", "Opus 4.7", 5.00, 25.00, None);
pub const OPUS_4_6: Price = price("claude-opus-4-6", "Opus 4.6", 5.00, 25.00, None);
pub const SONNET_5: Price = price("claude-sonnet-5", "Sonnet 5", 2.00, 10.00, None);
pub const SONNET_4_6: Price = price("claude-sonnet-4-6", "Sonnet 4.6", 3.00, 15.00, None);
pub const HAIKU_4_5: Price = price("claude-haiku-4-5", "Haiku 4.5", 1.00, 5.00, None);

// Gemini, from https://aistudio.google.com/docs/pricing on 2026-12-29. The Flash models are half price until 2026-12-31 and
// the rate from 2027-01-01 is used here, so a bill is never under-counted. The Pro rate is for prompts up to 200k tokens
// (a clip's prompt is far below that).
pub const GEMINI_3_8_FLASH: Price = price("gemini-3.8-flash", "Gemini 3.8 Flash", 1.50, 7.50, Some(0.15));
pub const GEMINI_3_5_FLASH_LITE: Price = price("gemini-3.5-flash-lite", "Gemini 3.5 Flash-Lite", 0.30, 2.50, Some(0.03));
pub const GEMINI_3_1_PRO: Price = price("gemini-3.1-pro-preview", "Gemini 3.1 Pro", 2.00, 12.00, Some(0.20));

/// Every model with a price.
pub const PRICES: [&Price; 16] = [
    &SONNET_5_5,
    &HAIKU_5_5,
    &OPUS_5_5,
    &FABLE_5_2,
    &FABLE_5_1,
    &FABLE_5,
    &OPUS_5,
    &OPUS_4_8,
    &OPUS_4_7,
    &OPUS_4_6,
    &SONNET_5,
    &SONNET_4_6,
    &HAIKU_4_5,
    &GEMINI_3_8_FLASH,
    &GEMINI_3_5_FLASH_LITE,
    &GEMINI_3_1_PRO,
];

/// What the short names the app used to save (and `claude --model` still takes) mean now: the current model of each family.
const SHORT_NAMES: [(&str, &Price); 4] = [
    ("sonnet", &SONNET_5_5),
    ("haiku", &HAIKU_5_5),
    ("opus", &OPUS_5_5),
    ("fable", &FABLE_5_2),
];

/// A short model name (`sonnet`) as the full id of the current model of its family; any other name as it is.
pub fn full_id(name: &str) -> &str {
    SHORT_NAMES
        .iter()
        .find(|(short, _)| name.trim().eq_ignore_ascii_case(short))
        .map_or(name, |(_, price)| price.id)
}

/// The price of the model called `name`: its full id (with a date after it, or a service's prefix before it:
/// `claude-sonnet-5-5-20261103`, `anthropic/claude-sonnet-5-5`), or one of the short names. Where one id is the start of another
/// (`claude-opus-5`, `claude-opus-5-5`) the longer one wins.
pub fn price_of(name: &str) -> Option<&'static Price> {
    // OpenRouter writes the versions with a dot (`anthropic/claude-sonnet-5.5`), Anthropic with a dash.
    let name = full_id(name).trim().to_lowercase().replace('.', "-");
    PRICES
        .into_iter()
        .filter(|price| name.contains(&price.id.replace('.', "-")))
        .max_by_key(|price| price.id.len())
}

/// What Deepgram's pre-recorded speech-to-text (Nova-3) costs a minute of audio. An estimate: the service's own bill is the
/// last word.
pub const DEEPGRAM_PER_MINUTE: f64 = 0.0043;
/// The same for code-switching speech (`language=multi`, used for Hindi and Hinglish). The higher of the figures found, until
/// an invoice says (see `docs/integrations/deepgram.md`).
pub const DEEPGRAM_MULTI_PER_MINUTE: f64 = 0.0058;

/// What Groq charges for an hour of sound, and the least it bills for one request (see `docs/integrations/groq.md`).
pub const GROQ_TURBO_PER_HOUR: f64 = 0.04;
pub const GROQ_LARGE_PER_HOUR: f64 = 0.111;
pub const GROQ_LEAST_SECONDS: f64 = 10.0;

/// One request to a speech service: how much sound it was billed for, and what that costs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeechUsage {
    /// The service's id: "groq", "deepgram".
    pub provider: String,
    pub model: String,
    pub seconds: f64,
    pub cost_usd: f64,
}

/// What a request to Groq with `seconds` of sound costs.
pub fn groq_usage(model: &str, seconds: f64) -> SpeechUsage {
    let seconds = seconds.max(GROQ_LEAST_SECONDS);
    let per_hour = if model.contains("turbo") { GROQ_TURBO_PER_HOUR } else { GROQ_LARGE_PER_HOUR };
    SpeechUsage { provider: "groq".into(), model: model.into(), seconds, cost_usd: seconds / 3600.0 * per_hour }
}

/// What a request to Deepgram with `seconds` of sound costs; `multi` when it was asked for code-switching speech.
pub fn deepgram_usage(model: &str, multi: bool, seconds: f64) -> SpeechUsage {
    let per_minute = if multi { DEEPGRAM_MULTI_PER_MINUTE } else { DEEPGRAM_PER_MINUTE };
    SpeechUsage { provider: "deepgram".into(), model: model.into(), seconds, cost_usd: seconds / 60.0 * per_minute }
}

/// What one request to a model used.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Tokens read back from the cache.
    #[serde(default)]
    pub cache_read_tokens: u64,
    /// Tokens written to the cache.
    #[serde(default)]
    pub cache_write_tokens: u64,
    /// What it cost in US dollars at API prices: what the program reported, or else worked out from the price table. `None`
    /// when neither is possible (the price of the model is not known).
    #[serde(default)]
    pub cost_usd: Option<f64>,
    /// The model it was made on, by name (`Sonnet 5.5`), when known.
    #[serde(default)]
    pub model: Option<String>,
    /// The person's plan covers it, so the money is not charged: Claude Code signed in with a subscription.
    #[serde(default)]
    pub included_in_plan: bool,
}

impl Usage {
    /// Fills in `cost_usd` from the price table when it is empty and the model is one with a price.
    pub fn priced(mut self, model_name: &str) -> Self {
        let price = price_of(model_name);
        if self.cost_usd.is_none() {
            self.cost_usd = price.map(|price| cost(price, &self));
        }
        self.model =
            Some(price.map_or_else(|| model_name.to_string(), |price| price.label.to_string()));
        self
    }
}

/// What Anthropic charges for a token written to the 5-minute cache, as a multiple of the input price. The other services
/// cache without charging for the write.
const ANTHROPIC_CACHE_WRITE: f64 = 1.25;

/// What `usage` costs at `price`, in US dollars. Tokens written to the cache cost 1.25 times input on Anthropic and as
/// ordinary input elsewhere.
pub fn cost(price: &Price, usage: &Usage) -> f64 {
    let per_million = |tokens: u64, rate: f64| tokens as f64 * rate / 1_000_000.0;
    let write = if price.id.starts_with("claude-") { price.input * ANTHROPIC_CACHE_WRITE } else { price.input };
    per_million(usage.input_tokens, price.input)
        + per_million(usage.cache_write_tokens, write)
        + per_million(usage.output_tokens, price.output)
        + per_million(
            usage.cache_read_tokens,
            price.cache_read.unwrap_or(price.input),
        )
}

/// What transcribing `minutes` of audio with the cloud service costs, as an estimate.
pub fn speech_cost(minutes: f64) -> f64 {
    minutes * DEEPGRAM_PER_MINUTE
}

thread_local! {
    static LAST: RefCell<Option<Usage>> = const { RefCell::new(None) };
}

/// A provider says what its request just used. It is read by whoever called the provider, on the same thread (see
/// [`last_usage`]): the providers' common signature returns only the reply.
pub fn report_usage(usage: Usage) {
    // Clipkit Cloud: what a request used is charged to the user's credits as it is reported (nothing happens anywhere else).
    crate::credits::on_usage(&usage);
    LAST.with(|last| *last.borrow_mut() = Some(usage));
}

/// Forgets what the last request used. Called before a request, so that a provider that reports nothing is not credited with
/// the one before.
pub fn reset_usage() {
    LAST.with(|last| *last.borrow_mut() = None);
}

/// What the last request on this thread used, if its provider said.
pub fn last_usage() -> Option<Usage> {
    LAST.with(|last| last.borrow().clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_models_price_is_found_by_its_alias_or_its_api_name() {
        for (name, label) in [
            ("sonnet", "Sonnet 5.5"),
            ("Haiku", "Haiku 5.5"),
            ("claude-opus-5-5", "Opus 5.5"),
            ("claude-opus-5", "Opus 5"),
            ("claude-fable-5-2-20261103", "Fable 5.2"),
            ("claude-fable-5", "Fable 5"),
            ("claude-haiku-4-5", "Haiku 4.5"),
            ("anthropic/claude-sonnet-5-5", "Sonnet 5.5"),
            ("anthropic/claude-sonnet-5.5", "Sonnet 5.5"),
            ("gemini-3.8-flash", "Gemini 3.8 Flash"),
            ("google/gemini-3.8-flash", "Gemini 3.8 Flash"),
        ] {
            assert_eq!(
                price_of(name).map(|price| price.label),
                Some(label),
                "{name}"
            );
        }
        assert_eq!(price_of("gpt-4o"), None);
        assert_eq!(price_of(""), None);
    }

    #[test]
    fn the_table_is_the_published_one() {
        let rates = PRICES.map(|price| (price.id, price.input, price.output, price.cache_read));
        assert_eq!(
            rates,
            [
                ("claude-sonnet-5-5", 2.0, 10.0, Some(0.10)),
                ("claude-haiku-5-5", 0.10, 0.50, None),
                ("claude-opus-5-5", 4.0, 20.0, Some(0.20)),
                ("claude-fable-5-2", 8.0, 40.0, Some(0.20)),
                ("claude-fable-5-1", 10.0, 50.0, None),
                ("claude-fable-5", 10.0, 50.0, None),
                ("claude-opus-5", 5.0, 25.0, None),
                ("claude-opus-4-8", 5.0, 25.0, None),
                ("claude-opus-4-7", 5.0, 25.0, None),
                ("claude-opus-4-6", 5.0, 25.0, None),
                ("claude-sonnet-5", 2.0, 10.0, None),
                ("claude-sonnet-4-6", 3.0, 15.0, None),
                ("claude-haiku-4-5", 1.0, 5.0, None),
                ("gemini-3.8-flash", 1.5, 7.5, Some(0.15)),
                ("gemini-3.5-flash-lite", 0.30, 2.5, Some(0.03)),
                ("gemini-3.1-pro-preview", 2.0, 12.0, Some(0.20)),
            ]
        );
    }

    #[test]
    fn the_short_names_an_older_version_saved_mean_the_current_models() {
        assert_eq!(full_id("sonnet"), "claude-sonnet-5-5");
        assert_eq!(full_id("Haiku"), "claude-haiku-5-5");
        assert_eq!(full_id("opus"), "claude-opus-5-5");
        assert_eq!(full_id("fable"), "claude-fable-5-2");
        assert_eq!(full_id("claude-opus-4-6"), "claude-opus-4-6");
        assert_eq!(full_id("gpt-4o"), "gpt-4o");
    }

    #[test]
    fn a_cost_is_tokens_times_the_rates() {
        let usage = Usage {
            input_tokens: 38_000,
            output_tokens: 6_000,
            cache_read_tokens: 100_000,
            ..Usage::default()
        };
        // 38k in at $2, 6k out at $10, 100k cached at $0.10 per million.
        assert!((cost(&SONNET_5_5, &usage) - (0.076 + 0.06 + 0.01)).abs() < 1e-9);
        // No cache price (Haiku): cached tokens cost as input.
        assert!((cost(&HAIKU_5_5, &usage) - (0.0038 + 0.003 + 0.01)).abs() < 1e-9);
        assert_eq!(cost(&OPUS_5_5, &Usage::default()), 0.0);
    }

    #[test]
    fn a_cache_write_costs_a_quarter_more_on_anthropic_and_the_same_as_input_elsewhere() {
        let written = Usage { cache_write_tokens: 1_000_000, ..Usage::default() };
        assert!((cost(&SONNET_5_5, &written) - 2.5).abs() < 1e-9);
        assert!((cost(&GEMINI_3_8_FLASH, &written) - 1.5).abs() < 1e-9);
    }

    #[test]
    fn an_unknown_model_has_no_cost_and_a_reported_one_is_kept() {
        let used = Usage {
            input_tokens: 1000,
            output_tokens: 100,
            ..Usage::default()
        };
        let unknown = used.clone().priced("some-local-model");
        assert_eq!(unknown.cost_usd, None);
        assert_eq!(unknown.model.as_deref(), Some("some-local-model"));

        let worked_out = used.clone().priced("sonnet");
        assert!((worked_out.cost_usd.unwrap() - 0.003).abs() < 1e-9);
        assert_eq!(worked_out.model.as_deref(), Some("Sonnet 5.5"));

        let reported = Usage {
            cost_usd: Some(0.5),
            ..used
        }
        .priced("sonnet");
        assert_eq!(reported.cost_usd, Some(0.5));
    }

    #[test]
    fn speech_is_priced_by_the_minute() {
        assert!((speech_cost(60.0) - 0.258).abs() < 1e-9);
    }

    #[test]
    fn what_a_request_used_is_read_back_on_the_same_thread_and_only_until_reset() {
        reset_usage();
        assert_eq!(last_usage(), None);
        report_usage(Usage {
            input_tokens: 5,
            ..Usage::default()
        });
        assert_eq!(last_usage().map(|usage| usage.input_tokens), Some(5));
        std::thread::spawn(|| assert_eq!(last_usage(), None))
            .join()
            .unwrap();
        reset_usage();
        assert_eq!(last_usage(), None);
    }
}
