//! What must hold before provider retention can be called done. Each test fails until its finding in
//! `SECURITY-REVIEW-retention.md` is fixed. Nothing here talks to a service.

use clipkit_engine::model;

/// The steps a person follows by hand before the cloud takes anyone's video.
const GO_LIVE: &str = include_str!("../../../docs/integrations/cloudflare-deploy.md");

/// M1. A request's `zdr: true` still reaches "Safety Retention" endpoints, which may keep prompts, unless the OpenRouter
/// account says "ZDR only". Every endpoint of this model is one of those (public ZDR list, 2027-01-01). Either fix passes.
#[test]
fn a_model_that_is_only_served_with_retention_is_not_offered_unless_go_live_says_zdr_only() {
    std::env::set_var("CLIPKIT_HOME", clipkit_engine::testdir::removed(std::env::temp_dir().join("clipkit-retention-review")));
    let offered = model::model_choices(model::openrouter::ID).iter().any(|choice| choice.id == "google/gemini-3.8-flash");
    assert!(!offered || GO_LIVE.contains("ZDR only"), "google/gemini-3.8-flash is offered, and no go-live step tells the operator to choose \"ZDR only\"");
}

/// L1. No request can ask Groq to keep nothing: only the console setting does, so going live has to say to turn it on.
#[test]
fn go_live_says_to_turn_on_zero_data_retention_at_groq() {
    assert!(GO_LIVE.contains("Zero Data Retention") && GO_LIVE.contains("Data Controls"), "no go-live step turns on Groq's Zero Data Retention");
}

/// R1. The OpenRouter preset of Setup takes no model name from the screen. Every endpoint of an OpenAI or Google model is
/// one the engine now leaves out (or Azure's, left out with them), so such a preset could never be answered.
#[test]
fn the_openrouter_preset_names_a_model_that_can_answer_with_the_default_switches() {
    let preset = clipkit_engine::setup::API_PRESETS.iter().find(|preset| preset.id == model::openrouter::ID).unwrap();
    assert!(!["openai/", "google/"].iter().any(|maker| preset.model.starts_with(maker)), "the OpenRouter preset is {}, which no endpoint may serve", preset.model);
}
