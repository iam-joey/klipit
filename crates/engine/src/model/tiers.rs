//! Two models for the work of a video: a cheap, fast one that reads everything, and a strong one that makes the final choice.
//!
//! This is how clips are picked through OpenRouter. The other providers (a person's own Claude Code or Codex, a service set up
//! by hand) keep doing everything with the one model chosen.

use super::{api, openrouter, AskOptions, ModelProvider};

/// `tiered` uses two models on any provider; `single` goes back to one model. Not set: two on the built-in OpenRouter.
pub const RECIPE_VARIABLE: &str = "CLIPKIT_PICK_RECIPE";
const CHEAP_MODEL: &str = "anthropic/claude-haiku-5.5";
/// Where a cheap model chosen for OpenRouter is kept in the settings' `thinking_models`.
const CHEAP_SETTING: &str = "openrouter.cheap";
const CHEAP_EFFORT: &str = "low";
/// Claude Sonnet 5.5 thinks at `high` when not told, which is slow and dear.
const STRONG_EFFORT: &str = "medium";

/// One model, and how hard it is to think.
#[derive(Debug, Clone, PartialEq)]
pub struct Tier {
    pub model: String,
    pub effort: Option<String>,
}

impl Tier {
    /// `options`, asked of this model.
    pub fn options(&self, options: AskOptions) -> AskOptions {
        AskOptions { model: Some(self.model.clone()), effort: self.effort.clone(), ..options }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tiers {
    pub cheap: Tier,
    pub strong: Tier,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|value| value.trim().to_string()).filter(|value| !value.is_empty())
}

impl Tiers {
    /// The two models to use on `provider`, or `None` when one model does it all.
    pub fn for_provider(provider: &dyn ModelProvider) -> Option<Self> {
        let recipe = env(RECIPE_VARIABLE);
        let wanted = match recipe.as_deref() {
            Some("single") => false,
            Some("tiered") => !super::heuristic::is_offline(provider),
            // A person who set OpenRouter up by hand typed the model they want used.
            _ => provider.id() == openrouter::ID && !api::configured().iter().any(|by_hand| by_hand.id == openrouter::ID),
        };
        wanted.then(|| Self::chosen(provider))
    }

    /// The models named in the environment, then in the settings, then the defaults.
    pub fn chosen(provider: &dyn ModelProvider) -> Self {
        let saved = crate::settings::load().thinking_models;
        let cheap = env("CLIPKIT_PICK_CHEAP_MODEL")
            .or_else(|| saved.get(CHEAP_SETTING).filter(|model| !model.is_empty()).cloned())
            .unwrap_or_else(|| CHEAP_MODEL.to_string());
        let strong = env("CLIPKIT_PICK_STRONG_MODEL")
            .or_else(|| provider.model_for(&AskOptions::default()).filter(|model| !model.is_empty()))
            .unwrap_or_else(|| openrouter::MODELS[0].id.to_string());
        Self {
            cheap: Tier { model: cheap, effort: Some(env("CLIPKIT_PICK_CHEAP_EFFORT").unwrap_or_else(|| CHEAP_EFFORT.to_string())) },
            strong: Tier { model: strong, effort: Some(env("CLIPKIT_PICK_STRONG_EFFORT").unwrap_or_else(|| STRONG_EFFORT.to_string())) },
        }
    }

    /// The model that picks from the opening of a long video by itself, whose clip is the first a person sees: the strong one,
    /// unless a faster one is named. What it picks passes the same checks, and the final ranking decides its place.
    pub fn opening(&self) -> Tier {
        Tier {
            model: env("CLIPKIT_PICK_OPENING_MODEL").unwrap_or_else(|| self.strong.model.clone()),
            effort: env("CLIPKIT_PICK_OPENING_EFFORT").or_else(|| self.strong.effort.clone()),
        }
    }

    /// What tells saved answers of one choice of models from those of another.
    pub fn id(&self) -> String {
        let one = |tier: &Tier| format!("{}@{}", tier.model, tier.effort.as_deref().unwrap_or("default"));
        format!("tiered {} then {}", one(&self.cheap), one(&self.strong))
    }
}
