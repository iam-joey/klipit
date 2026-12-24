//! The offline picker: no model at all, for a self-hosted install that has no key.
//!
//! It is switched on by `CLIPKIT_OFFLINE_PICKER=1` and is only used when no real provider is ready (it is listed last), so it never
//! replaces a model that is set up. It answers no question: the picking step sees its id (see [`is_offline`]) and picks clips with
//! [`crate::picks::offline`] from the moment map (loud, lively, quick-fire stretches) and the sentences, with no request made.
//! The clips are rougher than a model's: no hook is judged, no ending is checked for a finished thought, titles are the first words.

use anyhow::Result;
use serde_json::Value;

use super::{AskOptions, ModelProvider, ProviderStatus};
use crate::problem::{Code, Problem};

pub const ID: &str = "offline";

/// Whether the offline picker is switched on (`CLIPKIT_OFFLINE_PICKER` set to anything but empty, `0` or `false`).
pub fn enabled() -> bool {
    std::env::var("CLIPKIT_OFFLINE_PICKER")
        .is_ok_and(|value| !matches!(value.trim(), "" | "0" | "false" | "no"))
}

/// Whether `provider` is the offline picker, which is never asked anything.
pub fn is_offline(provider: &dyn ModelProvider) -> bool {
    provider.id() == ID
}

pub struct Offline;

impl ModelProvider for Offline {
    fn id(&self) -> &str {
        ID
    }

    fn label(&self) -> &str {
        "Offline picker (no AI model)"
    }

    fn status(&self) -> ProviderStatus {
        ProviderStatus {
            installed: true,
            signed_in: true,
            ..ProviderStatus::missing(self)
        }
    }

    fn ask_json(&self, _prompt: &str, _schema: &Value, _options: &AskOptions) -> Result<Value> {
        Err(Problem::new(
            Code::Unexpected,
            "The offline picker cannot answer questions.",
        )
        .detail("a step that needs a language model asked it")
        .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_ready_and_refuses_every_question() {
        assert!(Offline.status().ready());
        assert!(Offline
            .ask_json("x", &Value::Null, &AskOptions::default())
            .is_err());
        assert!(is_offline(&Offline));
    }
}
