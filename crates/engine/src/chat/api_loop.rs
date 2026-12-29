//! The chat editor over an API key (Anthropic, Gemini, OpenRouter) instead of the person's Claude Code: a loop that sends the
//! conversation and the tool list to the model, runs the tools it asks for on the clip ([`tools::call`]), sends the answers back, and
//! goes on until the model has said what it did. Text is shown as it streams, exactly as with Claude Code; the turn ends with the
//! same [`TurnRecord`], so the screen and the history cannot tell the two apart.
//!
//! Every request reports what it used (`prices::report_usage`, done by the provider); this loop adds the requests of a turn up for
//! the record, and stops a chat that has spent its budget.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;

use super::driver::{cap_reply, cut, Event, ToolRecord, TurnRecord, Usage, MOST_REPLY_CHARS, SYSTEM_PROMPT, TURN_LIMIT};
use super::session::ClipChat;
use super::tools;
use crate::model::turn::{Ask, Chatter, Message, Stop, ToolResult, ToolSpec};
use crate::problem::{Code, Problem};

/// The most requests one message of the person's may take (each tool round is one).
const MOST_ROUNDS: usize = 12;
/// What one request may write, in tokens. A reply is two sentences and some tool calls, but a model that thinks first spends its
/// thinking from the same allowance.
const MOST_OUTPUT_TOKENS: u32 = 4000;

/// One conversation with a model over an API.
pub struct ApiChat {
    provider: String,
    model: String,
    chatter: Box<dyn Chatter>,
    history: Vec<Message>,
    /// What it has cost so far, in dollars at API prices.
    spent: f64,
}

/// The tools the model is given: the same list the Claude Code chat gets.
pub fn tool_specs() -> Vec<ToolSpec> {
    tools::all().into_iter().map(|tool| ToolSpec { name: tool.name.to_string(), description: tool.description.to_string(), schema: tool.schema }).collect()
}

/// Whether the chat can run over `provider`: it has a key.
pub fn check(provider: &str) -> super::claude::Availability {
    let ready = crate::model::providers().iter().any(|candidate| candidate.id() == provider && candidate.status().ready());
    super::claude::Availability {
        state: if ready { "ready" } else { "not_signed_in" },
        version: None,
        problem: (!ready).then(|| Problem::no_key(provider, provider)),
    }
}

impl ApiChat {
    pub fn new(provider: &str, model: &str) -> Result<Self> {
        let chatter = crate::model::chatter(provider).ok_or_else(|| Problem::new(Code::BadInput, format!("\"{provider}\" cannot run the chat editor.")).fix("Pick another model in Settings."))?;
        Ok(Self { provider: provider.to_string(), model: model.to_string(), chatter, history: Vec::new(), spent: 0.0 })
    }

    /// A conversation that stopped after the model asked for tools (the person pressed stop, or a request failed) has calls with no
    /// answers, which no provider accepts: they are answered "not run".
    fn repair(&mut self) {
        if let Some(Message::Assistant { calls, .. }) = self.history.last() {
            if !calls.is_empty() {
                let results = calls.iter().map(|call| ToolResult { id: call.id.clone(), text: "Not run: the turn was stopped.".into(), is_error: true }).collect();
                self.history.push(Message::Results(results));
            }
        }
    }

    /// One message of the person's, through to the end of the model's answer. What was done goes into `record`. A turn that was
    /// stopped sets `record.stopped` and is not an error.
    pub fn turn(&mut self, chat: &Arc<Mutex<ClipChat>>, message: &str, record: &mut TurnRecord, show: &mut dyn FnMut(Event), cancel: &AtomicBool, budget: f64) -> Result<()> {
        self.repair();
        self.history.push(Message::User(message.to_string()));
        let began = Instant::now();
        let specs = tool_specs();
        let mut said = String::new();
        let mut shown = 0usize;
        let mut usage = Usage::default();
        let mut cost = 0.0;
        // In Cloud a message is paid for in credits: an empty account cannot send one, and one that runs out mid-answer stops.
        let credits = crate::credits::begin_turn()?;
        let outcome = (|| -> Result<()> {
            for round_number in 0..MOST_ROUNDS {
                if let Some(problem) = credits.as_ref().and_then(crate::credits::Turn::stopped) {
                    return Err(problem.into());
                }
                if cancel.load(Ordering::Relaxed) {
                    record.stopped = true;
                    return Ok(());
                }
                if began.elapsed() > Duration::from_secs(TURN_LIMIT) {
                    return Err(Problem::new(Code::TookTooLong, "The model took too long for this message.").into());
                }
                if self.spent >= budget {
                    return Err(Problem::new(Code::Busy, "This chat has used up what it is allowed to spend.").fix("Open the chat again to carry on.").into());
                }
                let mut starts_new_line = shown > 0 && shown < MOST_REPLY_CHARS;
                let ask = Ask { system: SYSTEM_PROMPT, history: &self.history, tools: &specs, model: &self.model, max_tokens: MOST_OUTPUT_TOKENS, stop: Some(cancel) };
                let round = self.chatter.round(&ask, &mut |text| {
                    if record.first_token_ms.is_none() {
                        record.first_token_ms = Some(began.elapsed().as_millis() as u64);
                    }
                    // A new piece of text after tool calls starts on a line of its own.
                    if starts_new_line {
                        starts_new_line = false;
                        shown += 1;
                        show(Event::Text { delta: "\n".into() });
                    }
                    // What is shown is held to the cap as it streams, so a model that runs on does not fill the screen.
                    let room = MOST_REPLY_CHARS.saturating_sub(shown);
                    if room > 0 {
                        let delta: String = text.chars().take(room).collect();
                        shown += delta.chars().count();
                        show(Event::Text { delta });
                    }
                });
                let round = match round {
                    Ok(round) => round,
                    Err(error) if Problem::is_cancelled(&error) => {
                        record.stopped = true;
                        return Ok(());
                    }
                    Err(error) => return Err(error),
                };
                let used = &round.usage;
                usage.input += used.input_tokens;
                usage.output += used.output_tokens;
                usage.cache_read += used.cache_read_tokens;
                usage.cache_written += used.cache_write_tokens;
                let price = used.cost_usd.unwrap_or(0.0);
                cost += price;
                self.spent += price;
                record.calls += 1;
                record.context_tokens = used.input_tokens + used.cache_read_tokens + used.cache_write_tokens;
                if !round.text.trim().is_empty() {
                    if !said.is_empty() {
                        said.push('\n');
                    }
                    said.push_str(round.text.trim());
                }
                if round.stop == Stop::Length && !round.calls.is_empty() {
                    // Its tool call was cut off in the middle: it cannot be run, and cannot stay in the conversation.
                    return Err(Problem::bad_reply(&self.provider, &self.provider).detail("a tool call was cut off for length").into());
                }
                self.history.push(round.message());
                if round.calls.is_empty() {
                    return Ok(());
                }
                let mut results = Vec::new();
                for call in &round.calls {
                    if cancel.load(Ordering::Relaxed) {
                        record.stopped = true;
                        results.push(ToolResult { id: call.id.clone(), text: "Not run: the turn was stopped.".into(), is_error: true });
                        continue;
                    }
                    show(Event::Activity { text: tools::activity(&call.name).to_string() });
                    let answer = tools::call(&mut chat.lock().unwrap_or_else(|poisoned| poisoned.into_inner()), &call.name, &call.input);
                    record.tools.push(ToolRecord { name: call.name.clone(), input: call.input.clone(), is_error: answer.is_error, answer: cut(&answer.text, 240), answer_chars: answer.text.chars().count() });
                    if let Some(chip) = tools::chip(&call.name, &call.input, &answer.text, answer.is_error) {
                        record.chips.push(chip.clone());
                        show(Event::Chip { chip });
                    }
                    results.push(ToolResult { id: call.id.clone(), text: answer.text, is_error: answer.is_error });
                }
                self.history.push(Message::Results(results));
                if record.stopped {
                    return Ok(());
                }
                if round_number + 1 == MOST_ROUNDS {
                    return Err(Problem::new(Code::TookTooLong, "The model kept asking for more tools.").fix("Try a simpler message.").into());
                }
            }
            Ok(())
        })();
        record.latency_ms = began.elapsed().as_millis() as u64;
        record.usage = usage;
        record.cost_usd = cost;
        record.assistant = cap_reply(&said);
        self.repair();
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::http::fake::{serve, Reply};
    use serde_json::{json, Value};

    fn sse(events: Vec<Value>) -> Reply {
        let pairs: Vec<(&str, Value)> = events.into_iter().map(|event| ("", event)).collect();
        Reply::sse(&pairs)
    }

    fn text_reply(text: &str) -> Reply {
        let events: Vec<(String, Value)> = vec![
            ("message_start".into(), json!({"type": "message_start", "message": {"usage": {"input_tokens": 1000, "output_tokens": 1, "cache_read_input_tokens": 500}}})),
            ("content_block_start".into(), json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})),
            ("content_block_delta".into(), json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}})),
            ("content_block_stop".into(), json!({"type": "content_block_stop", "index": 0})),
            ("message_delta".into(), json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 20}})),
            ("message_stop".into(), json!({"type": "message_stop"})),
        ];
        let pairs: Vec<(&str, Value)> = events.iter().map(|(name, data)| (name.as_str(), data.clone())).collect();
        Reply::sse(&pairs)
    }

    fn tool_reply(id: &str, name: &str, input: &str) -> Reply {
        let events = vec![
            json!({"type": "message_start", "message": {"usage": {"input_tokens": 2000, "output_tokens": 1}}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": "", "signature": ""}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "sig123"}}),
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "content_block_start", "index": 1, "content_block": {"type": "tool_use", "id": id, "name": name, "input": {}}}),
            json!({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": &input[..input.len() / 2]}}),
            json!({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": &input[input.len() / 2..]}}),
            json!({"type": "content_block_stop", "index": 1}),
            json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 30}}),
        ];
        sse(events)
    }

    #[test]
    fn a_turn_runs_the_tools_the_model_asks_for_streams_its_text_and_adds_up_what_every_request_used() {
        crate::process::with_home("api-loop", || {
            let server = serve(vec![tool_reply("toolu_1", "get_clip_state", "{}"), text_reply("Done, nothing to change.")]);
            std::env::set_var("CLIPKIT_ANTHROPIC_BASE_URL", &server.url);
            std::env::set_var("CLIPKIT_ANTHROPIC_API_KEY", "sk-test-fake");
            let chat = Arc::new(Mutex::new(super::super::session::tests::chat("api-loop-chat")));
            let mut api = ApiChat::new("anthropic", "claude-sonnet-5-5").unwrap();
            let mut record = TurnRecord::new(1, "hello", 0);
            let mut shown = Vec::new();
            let cancel = AtomicBool::new(false);
            api.turn(&chat, "what is in the clip", &mut record, &mut |event| shown.push(event), &cancel, 2.0).unwrap();
            std::env::remove_var("CLIPKIT_ANTHROPIC_BASE_URL");
            std::env::remove_var("CLIPKIT_ANTHROPIC_API_KEY");

            assert_eq!(record.assistant, "Done, nothing to change.");
            assert_eq!(record.calls, 2);
            assert_eq!(record.tools.len(), 1);
            assert_eq!(record.tools[0].name, "get_clip_state");
            assert!(!record.tools[0].is_error, "{:?}", record.tools[0]);
            assert!(shown.iter().any(|event| matches!(event, Event::Text { delta } if delta.contains("Done"))));
            assert!(shown.iter().any(|event| matches!(event, Event::Activity { .. })));
            // 3000 in, 500 read from the cache, 50 out: all of both requests, priced at Sonnet 5.5's rates.
            assert_eq!((record.usage.input, record.usage.cache_read, record.usage.output), (3000, 500, 50));
            let expected = 3000.0 * 2.0 / 1e6 + 500.0 * 0.1 / 1e6 + 50.0 * 10.0 / 1e6;
            assert!((record.cost_usd - expected).abs() < 1e-9, "{}", record.cost_usd);

            // The first request had the tools, the key and caching; the second carried the answer of the tool, and the thinking block
            // that came with the call went back as it came.
            let first = server.request(0);
            assert!(first.contains("x-api-key: sk-test-fake") && first.contains("get_clip_state") && first.contains("\"stream\":true") && first.contains("cache_control"), "{first}");
            let second = server.request(1);
            assert!(second.contains("tool_result") && second.contains("toolu_1") && second.contains("sig123"), "{second}");
        });
    }

    #[test]
    fn a_stop_ends_the_turn_without_an_error_and_leaves_a_conversation_the_next_turn_can_carry_on() {
        crate::process::with_home("api-loop-stop", || {
            let server = serve(vec![tool_reply("toolu_9", "get_clip_state", "{}"), text_reply("ok")]);
            std::env::set_var("CLIPKIT_ANTHROPIC_BASE_URL", &server.url);
            std::env::set_var("CLIPKIT_ANTHROPIC_API_KEY", "sk-test-fake");
            let chat = Arc::new(Mutex::new(super::super::session::tests::chat("api-loop-stop-chat")));
            let mut api = ApiChat::new("anthropic", "claude-sonnet-5-5").unwrap();
            let cancel = AtomicBool::new(true);
            let mut record = TurnRecord::new(1, "x", 0);
            api.turn(&chat, "go", &mut record, &mut |_| {}, &cancel, 2.0).unwrap();
            assert!(record.stopped);
            assert_eq!(server.count(), 0, "nothing was sent after the stop");
            cancel.store(false, Ordering::Relaxed);
            let mut next = TurnRecord::new(2, "y", 0);
            api.turn(&chat, "again", &mut next, &mut |_| {}, &cancel, 2.0).unwrap();
            std::env::remove_var("CLIPKIT_ANTHROPIC_BASE_URL");
            std::env::remove_var("CLIPKIT_ANTHROPIC_API_KEY");
            assert!(!next.stopped);
        });
    }

    #[test]
    fn a_chat_that_has_spent_its_budget_is_stopped_with_a_problem() {
        crate::process::with_home("api-loop-budget", || {
            let server = serve(vec![text_reply("hi")]);
            std::env::set_var("CLIPKIT_ANTHROPIC_BASE_URL", &server.url);
            std::env::set_var("CLIPKIT_ANTHROPIC_API_KEY", "sk-test-fake");
            let chat = Arc::new(Mutex::new(super::super::session::tests::chat("api-loop-budget-chat")));
            let mut api = ApiChat::new("anthropic", "claude-sonnet-5-5").unwrap();
            api.spent = 5.0;
            let mut record = TurnRecord::new(1, "x", 0);
            let error = api.turn(&chat, "go", &mut record, &mut |_| {}, &AtomicBool::new(false), 2.0).unwrap_err();
            std::env::remove_var("CLIPKIT_ANTHROPIC_BASE_URL");
            std::env::remove_var("CLIPKIT_ANTHROPIC_API_KEY");
            assert_eq!(Problem::of(&error).code, Code::Busy);
            assert_eq!(server.count(), 0);
        });
    }
}
