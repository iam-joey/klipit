//! A conversation with tools, in one shape that every API provider turns into its own wire format.
//!
//! The chat editor's loop (`chat/api_loop.rs`) keeps a `Vec<Message>`, sends it with the tool list through a [`Chatter`] and gets back
//! one [`Round`]: the text the model said, the tools it asks for, and what the request used.

use std::sync::atomic::AtomicBool;

use anyhow::Result;
use serde_json::Value;

use super::prices::Usage;

/// A tool the model may call: its name, what it does and the schema of its arguments.
#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

/// One call of a tool the model asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub id: String,
    pub name: String,
    pub input: Value,
}

/// What a tool answered, for the model.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    pub id: String,
    pub text: String,
    pub is_error: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    User(String),
    Assistant {
        text: String,
        calls: Vec<Call>,
        /// The provider's own blocks of this answer (Anthropic's thinking blocks must go back as they came); `None` for a provider
        /// that needs only the text and the calls.
        raw: Option<Value>,
    },
    Results(Vec<ToolResult>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// The model has said what it had to say.
    Done,
    /// It asks for tools and waits for their answers.
    Tools,
    /// It was cut off for length.
    Length,
}

/// One answer of the model.
#[derive(Debug, Clone)]
pub struct Round {
    pub text: String,
    pub calls: Vec<Call>,
    pub raw: Option<Value>,
    pub usage: Usage,
    pub stop: Stop,
}

impl Round {
    /// This round as the message to keep in the conversation.
    pub fn message(&self) -> Message {
        Message::Assistant { text: self.text.clone(), calls: self.calls.clone(), raw: self.raw.clone() }
    }
}

pub struct Ask<'a> {
    pub system: &'a str,
    pub history: &'a [Message],
    pub tools: &'a [ToolSpec],
    pub model: &'a str,
    pub max_tokens: u32,
    pub stop: Option<&'a AtomicBool>,
}

/// A provider that can hold a conversation with tools. A round streams its text to `on_text` as it comes, and reports what it used
/// through `prices::report_usage` before it returns, whether it worked or not.
pub trait Chatter: Send + Sync {
    fn round(&self, ask: &Ask, on_text: &mut dyn FnMut(&str)) -> Result<Round>;
}

/// A rough count of what a request used, for a reply that did not say (so that a request is never reported as free): about three
/// characters a token.
pub fn estimate(prompt_chars: usize, reply_chars: usize) -> Usage {
    Usage { input_tokens: (prompt_chars / 3) as u64, output_tokens: (reply_chars / 3) as u64, ..Usage::default() }
}
