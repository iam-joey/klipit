//! What providers are asked to do with what they are sent: not keep it, and not train on it. Each switch is on unless its
//! variable says `off` (or `0`, `false`, `no`). See `docs/integrations/retention.md`.

use serde_json::{json, Map, Value};

use crate::logging::host_of;

/// OpenRouter: only endpoints with zero data retention.
pub const OPENROUTER_ZDR: &str = "CLIPKIT_OPENROUTER_ZDR";
/// OpenRouter: only providers that do not collect what they are sent.
pub const OPENROUTER_DENY: &str = "CLIPKIT_OPENROUTER_DENY_DATA_COLLECTION";
/// Deepgram: out of its Model Improvement Program.
pub const DEEPGRAM_OPT_OUT: &str = "CLIPKIT_DEEPGRAM_MIP_OPT_OUT";

/// Whether a switch is on, given what its variable holds: only a clear "no" turns it off.
fn unless_said_no(value: Option<&str>) -> bool {
    !value.is_some_and(|value| ["0", "off", "false", "no"].iter().any(|no| value.trim().eq_ignore_ascii_case(no)))
}

pub fn on(variable: &str) -> bool {
    unless_said_no(std::env::var(variable).ok().as_deref())
}

/// Whether a service set up with this id and address is OpenRouter.
pub fn is_openrouter(id: &str, base_url: &str) -> bool {
    let host = host_of(base_url).to_ascii_lowercase();
    let host = host.split(':').next().unwrap_or_default().trim_end_matches('.');
    id == super::openrouter::ID || host == "openrouter.ai" || host.ends_with(".openrouter.ai")
}

/// OpenRouter's `provider` rules for the switches given.
fn rules(zdr: bool, deny: bool) -> Option<Value> {
    let mut rules = Map::new();
    if zdr {
        rules.insert("zdr".into(), json!(true));
    }
    if deny {
        rules.insert("data_collection".into(), json!("deny"));
    }
    (!rules.is_empty()).then_some(Value::Object(rules))
}

/// Puts the routing rules in the body of a request to OpenRouter.
pub fn openrouter(body: &mut Value) {
    if let Some(rules) = rules(on(OPENROUTER_ZDR), on(OPENROUTER_DENY)) {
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
        assert_eq!(rules(true, true), Some(json!({"zdr": true, "data_collection": "deny"})));
        assert_eq!(rules(true, false), Some(json!({"zdr": true})));
        assert_eq!(rules(false, true), Some(json!({"data_collection": "deny"})));
        assert_eq!(rules(false, false), None);
    }

    #[test]
    fn openrouter_is_known_by_its_id_or_its_address() {
        assert!(is_openrouter("openrouter", "http://127.0.0.1:9/v1"));
        assert!(is_openrouter("mine", "https://OpenRouter.ai:443/api/v1"));
        assert!(!is_openrouter("mine", "https://openrouter.ai.example.com/v1"));
        assert!(!is_openrouter("deepseek", "https://api.deepseek.com/v1"));
    }
}
