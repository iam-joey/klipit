//! Google's Gemini API, through its OpenAI-compatible endpoint (pictures, tools, streaming). Key: `CLIPKIT_GEMINI_API_KEY`
//! (Clipkit Cloud also takes `GEMINI_API_KEY`), or one typed into Settings. Prices are in `prices.rs`.

use super::compat::{Compat, Spec};
use super::prices;
use super::{ModelChoice, CHAT, PICK, VISION};

pub const ID: &str = "gemini";

/// The models offered, in the order they are shown; the first is the default. Ids are Google's own, from its model list.
pub const MODELS: [ModelChoice; 3] = [
    ModelChoice {
        id: prices::GEMINI_3_8_FLASH.id,
        label: prices::GEMINI_3_8_FLASH.label,
        note: "Quick and inexpensive, and it sees pictures. A good everyday choice.",
        price: Some(&prices::GEMINI_3_8_FLASH),
        older: false,
        cost: "$",
        jobs: &[PICK, CHAT, VISION],
    },
    ModelChoice {
        id: prices::GEMINI_3_5_FLASH_LITE.id,
        label: prices::GEMINI_3_5_FLASH_LITE.label,
        note: "The cheapest: for quick checks, not for the hardest picks.",
        price: Some(&prices::GEMINI_3_5_FLASH_LITE),
        older: false,
        cost: "$",
        jobs: &[CHAT, VISION],
    },
    ModelChoice {
        id: prices::GEMINI_3_1_PRO.id,
        label: prices::GEMINI_3_1_PRO.label,
        note: "Google's strongest of these; slower and dearer.",
        price: Some(&prices::GEMINI_3_1_PRO),
        older: false,
        cost: "$$",
        jobs: &[PICK, CHAT, VISION],
    },
];

pub static SPEC: Spec = Spec {
    id: ID,
    label: "Google Gemini",
    base_env: "CLIPKIT_GEMINI_BASE_URL",
    default_base: "https://generativelanguage.googleapis.com/v1beta/openai",
    key_env: "GEMINI_API_KEY",
    models: &MODELS,
    check_model: prices::GEMINI_3_5_FLASH_LITE.id,
    reports_cost: false,
};

pub const fn provider() -> Compat {
    Compat(&SPEC)
}
