//! What providers are asked to do with what they are sent: not keep it, and not train on it. Each switch is on unless its
//! variable says `off` (or `0`, `false`, `no`). See `docs/integrations/retention.md`.

use serde_json::{json, Map, Value};

use crate::logging::host_of;

/// OpenRouter: only endpoints with zero data retention.
pub const OPENROUTER_ZDR: &str = "CLIPKIT_OPENROUTER_ZDR";
/// OpenRouter: only providers that do not collect what they are sent.
pub const OPENROUTER_DENY: &str = "CLIPKIT_OPENROUTER_DENY_DATA_COLLECTION";
/// OpenRouter: an operator's word that providers which keep prompts for abuse checks will do. Off unless it says `on`.
pub const OPENROUTER_ALLOW_RETAINING: &str = "CLIPKIT_OPENROUTER_ALLOW_RETAINING";
/// Deepgram: out of its Model Improvement Program.
pub const DEEPGRAM_OPT_OUT: &str = "CLIPKIT_DEEPGRAM_MIP_OPT_OUT";

/// Whether a switch is on, given what its variable holds: only a clear "no" turns it off.
fn unless_said_no(value: Option<&str>) -> bool {
    !value.is_some_and(|value| ["0", "off", "false", "no"].iter().any(|no| value.trim().eq_ignore_ascii_case(no)))
}

pub fn on(variable: &str) -> bool {
    unless_said_no(std::env::var(variable).ok().as_deref())
}

/// Whether an opt-in was given: only a clear "yes" is one.
fn said_yes(value: Option<&str>) -> bool {
    value.is_some_and(|value| ["1", "on", "true", "yes"].iter().any(|yes| value.trim().eq_ignore_ascii_case(yes)))
}

/// Whether OpenRouter is held to zero retention with nothing kept for abuse checks either.
pub fn strict() -> bool {
    on(OPENROUTER_ZDR) && !said_yes(std::env::var(OPENROUTER_ALLOW_RETAINING).ok().as_deref())
}

/// The providers that count some endpoints as zero retention although prompts may be kept there for abuse checks (OpenRouter's
/// public list, 2027-01-01). `zdr` alone still allows those, unless the account says "ZDR only".
const MAY_KEEP: [&str; 4] = ["google-vertex", "google-ai-studio", "openai", "azure"];

/// Whether `model` has to be kept away from [`MAY_KEEP`]. Claude has no such endpoint, at Google or anywhere.
fn leaves_some_out(model: &str) -> bool {
    !model.trim_start_matches('~').starts_with("anthropic/")
}

/// Whether a service set up with this id and address is OpenRouter.
pub fn is_openrouter(id: &str, base_url: &str) -> bool {
    let host = host_of(base_url).to_ascii_lowercase();
    let host = host.split(':').next().unwrap_or_default().trim_end_matches('.');
    id == super::openrouter::ID || host == "openrouter.ai" || host.ends_with(".openrouter.ai")
}

/// What Setup's OpenRouter preset and Docker named before: every endpoint of it is one that is left out.
const EARLIER_DEFAULT: &str = "openai/gpt-4o";

fn up_to_date(model: &mut String, strict: bool) {
    if strict && model == EARLIER_DEFAULT {
        *model = super::openrouter::MODELS[0].id.to_string();
    }
}

/// Reads a saved OpenRouter model that cannot be answered as the default of now.
pub fn replace_earlier_default(model: &mut String) {
    up_to_date(model, strict());
}

/// OpenRouter's `provider` rules: the two switches, and whether the providers in [`MAY_KEEP`] are left out.
fn rules(zdr: bool, deny: bool, leave_out: bool) -> Option<Value> {
    let mut rules = Map::new();
    if zdr {
        rules.insert("zdr".into(), json!(true));
    }
    if deny {
        rules.insert("data_collection".into(), json!("deny"));
    }
    if leave_out {
        rules.insert("ignore".into(), json!(MAY_KEEP));
    }
    (!rules.is_empty()).then_some(Value::Object(rules))
}

/// Puts the routing rules in the body of a request to OpenRouter.
pub fn openrouter(body: &mut Value) {
    let leave_out = strict() && leaves_some_out(body["model"].as_str().unwrap_or_default());
    if let Some(rules) = rules(on(OPENROUTER_ZDR), on(OPENROUTER_DENY), leave_out) {
        body["provider"] = rules;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_is_on_unless_it_is_clearly_turned_off() {
        for value in [None, Some(""), Some("1"), Some("on"), Some("yes"), Some("of")] {
            assert!(unless_said_no(value), "{value:?}");
        }
        for value in ["0", "off", " OFF ", "false", "No"] {
            assert!(!unless_said_no(Some(value)), "{value}");
        }
    }

    #[test]
    fn each_openrouter_rule_can_be_left_out_on_its_own() {
        assert_eq!(rules(true, true, false), Some(json!({"zdr": true, "data_collection": "deny"})));
        assert_eq!(rules(true, false, false), Some(json!({"zdr": true})));
        assert_eq!(rules(false, true, false), Some(json!({"data_collection": "deny"})));
        assert_eq!(rules(false, false, false), None);
    }

    #[test]
    fn providers_that_may_keep_prompts_are_left_out_except_for_claude() {
        assert_eq!(rules(true, false, true), Some(json!({"zdr": true, "ignore": ["google-vertex", "google-ai-studio", "openai", "azure"]})));
        assert!(leaves_some_out("deepseek/deepseek-v4.1-flash") && leaves_some_out("google/gemini-3.8-flash") && leaves_some_out(""));
        assert!(!leaves_some_out("anthropic/claude-sonnet-5.5") && !leaves_some_out("~anthropic/claude-sonnet-latest"));
        assert!(said_yes(Some(" On ")) && said_yes(Some("1")) && !said_yes(Some("")) && !said_yes(Some("off")) && !said_yes(None));
    }

    #[test]
    fn openrouter_is_known_by_its_id_or_its_address() {
        assert!(is_openrouter("openrouter", "http://127.0.0.1:9/v1"));
        assert!(is_openrouter("mine", "https://OpenRouter.ai:443/api/v1"));
        assert!(!is_openrouter("mine", "https://openrouter.ai.example.com/v1"));
        assert!(!is_openrouter("deepseek", "https://api.deepseek.com/v1"));
    }

    #[test]
    fn the_earlier_default_is_replaced_only_while_it_cannot_be_answered() {
        for (saved, strict, read_as) in [
            ("openai/gpt-4o", true, "anthropic/claude-sonnet-5.5"),
            ("openai/gpt-4o", false, "openai/gpt-4o"),
            ("openai/gpt-4o-mini", true, "openai/gpt-4o-mini"),
        ] {
            let mut model = saved.to_string();
            up_to_date(&mut model, strict);
            assert_eq!(model, read_as, "{saved} {strict}");
        }
    }
}
