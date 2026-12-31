//! OpenRouter, built in: one key for many makers' models. Key: `CLIPKIT_OPENROUTER_API_KEY` (Clipkit Cloud also takes
//! `OPENROUTER_API_KEY`), or one typed into Settings. The reply of each request says what it cost (OpenRouter's usage accounting),
//! and that is the cost reported.
//!
//! A person who already set OpenRouter up in `providers.json` keeps that entry: it replaces this one (see `providers`).

use super::compat::{Compat, Spec};
use super::{prices, privacy};
use super::{ModelChoice, CHAT, PICK, VISION};

pub const ID: &str = "openrouter";

/// The models, with OpenRouter's own ids (from its model list, 2026-12-29); the first is the default. The last is only served by
/// endpoints that may keep prompts, so it is [`offered`] only when the operator allows that.
pub const MODELS: [ModelChoice; 4] = [
    ModelChoice {
        id: "anthropic/claude-sonnet-5.5",
        label: prices::SONNET_5_5.label,
        note: "Claude Sonnet 5.5 through OpenRouter: good at picking clips and editing.",
        price: Some(&prices::SONNET_5_5),
        older: false,
        cost: "$$",
        jobs: &[PICK, CHAT, VISION],
    },
    ModelChoice {
        id: "anthropic/claude-haiku-5.5",
        label: prices::HAIKU_5_5.label,
        note: "Claude Haiku 5.5 through OpenRouter: fast and cheap, for quick checks.",
        price: Some(&prices::HAIKU_5_5),
        older: false,
        cost: "$",
        jobs: &[PICK, CHAT, VISION],
    },
    ModelChoice {
        id: "deepseek/deepseek-v4.1-flash",
        label: "DeepSeek V4.1 Flash",
        note: "Very cheap. Picks and edits are rougher than the others.",
        price: None,
        older: false,
        cost: "$",
        jobs: &[PICK, CHAT],
    },
    ModelChoice {
        id: "google/gemini-3.8-flash",
        label: prices::GEMINI_3_8_FLASH.label,
        note: "Gemini Flash through OpenRouter: quick, inexpensive, sees pictures.",
        price: Some(&prices::GEMINI_3_8_FLASH),
        older: false,
        cost: "$",
        jobs: &[PICK, CHAT, VISION],
    },
];

/// The models a person can pick from now.
pub fn offered() -> &'static [ModelChoice] {
    if privacy::strict() {
        &MODELS[..MODELS.len() - 1]
    } else {
        &MODELS
    }
}

pub static SPEC: Spec = Spec {
    id: ID,
    label: "OpenRouter",
    base_env: "CLIPKIT_OPENROUTER_BASE_URL",
    default_base: "https://openrouter.ai/api/v1",
    key_env: "OPENROUTER_API_KEY",
    models: &MODELS,
    check_model: "anthropic/claude-haiku-5.5",
    reports_cost: true,
};

pub const fn provider() -> Compat {
    Compat(&SPEC)
}
