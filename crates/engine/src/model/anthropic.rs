//! Anthropic's own API (the Messages API), with a key: Clipkit Cloud's main model service, and an option for anyone who would
//! rather use a key than Claude Code.
//!
//! It sees pictures, holds a conversation with tools ([`Chatter`]) and reports what every request used, priced from the table.
//! The key is `CLIPKIT_ANTHROPIC_API_KEY` (Clipkit Cloud also takes `ANTHROPIC_API_KEY`: there the machine is the operator's),
//! or one typed into Settings.

use std::time::Duration;

use anyhow::Result;
use serde_json::{json, Value};

use super::http::{self, Request, Service};
use super::prices::{self, Usage};
use super::turn::{estimate, Ask, Call, Chatter, Message, Round, Stop};
use super::{api, AskOptions, ModelChoice, ModelProvider, ProviderStatus, CHAT, PICK, VISION};
use crate::problem::Problem;
use crate::secrets;

pub const ID: &str = "anthropic";
const LABEL: &str = "Anthropic API";
const DEFAULT_URL: &str = "https://api.anthropic.com";
const VERSION: &str = "2023-06-01";
/// A reply that is only JSON is short, but a model that thinks first spends its thinking from the same allowance.
const JSON_TOKENS: u32 = 16_000;

/// The models offered, in the order they are shown; the first is the default.
pub const MODELS: [ModelChoice; 3] = [
    ModelChoice {
        id: prices::SONNET_5_5.id,
        label: prices::SONNET_5_5.label,
        note: "Good at picking clips and editing. Recommended.",
        price: Some(&prices::SONNET_5_5),
        older: false,
        cost: "$$",
        jobs: &[PICK, CHAT, VISION],
    },
    ModelChoice {
        id: prices::HAIKU_5_5.id,
        label: prices::HAIKU_5_5.label,
        note: "Fastest and cheapest; picks can be a little rougher. Good for quick checks.",
        price: Some(&prices::HAIKU_5_5),
        older: false,
        cost: "$",
        jobs: &[PICK, CHAT, VISION],
    },
    ModelChoice {
        id: prices::OPUS_5_5.id,
        label: prices::OPUS_5_5.label,
        note: "The strongest of the three, for the hardest videos.",
        price: Some(&prices::OPUS_5_5),
        older: false,
        cost: "$$$",
        jobs: &[PICK, CHAT],
    },
];

pub struct Anthropic;

fn base() -> String {
    http::base_url("CLIPKIT_ANTHROPIC_BASE_URL", DEFAULT_URL)
}

/// The key: the one made for Clipkit, a typed one, and in the cloud the machine's `ANTHROPIC_API_KEY` too. On a person's own computer
/// `ANTHROPIC_API_KEY` is left alone: it is for their other programs, and using it here would spend their money unasked.
fn key() -> Option<String> {
    secrets::find(ID, crate::mode::is_cloud().then_some("ANTHROPIC_API_KEY"))
}

fn service() -> Service {
    Service::new(LABEL, ID)
}

fn headers(key: &str) -> Vec<(&'static str, String)> {
    vec![("x-api-key", key.to_string()), ("anthropic-version", VERSION.to_string())]
}

/// Models that take the `effort` setting: a chat turn is a quick edit, so it is asked to think little.
fn takes_effort(model: &str) -> bool {
    [prices::SONNET_5_5.id, prices::HAIKU_5_5.id, prices::OPUS_5_5.id].contains(&model)
}

impl ModelProvider for Anthropic {
    fn id(&self) -> &str {
        ID
    }

    fn label(&self) -> &str {
        LABEL
    }

    fn status(&self) -> ProviderStatus {
        let mut status = ProviderStatus::missing(self);
        status.installed = true;
        status.signed_in = key().is_some();
        status.version = self.chosen_model();
        if !status.signed_in {
            status.problem = Some(Problem::no_key(LABEL, ID));
        }
        status
    }

    fn sees_pictures(&self) -> bool {
        true
    }

    fn check_model(&self) -> Option<String> {
        Some(prices::HAIKU_5_5.id.to_string())
    }

    fn ask_json(&self, prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value> {
        let key = key().ok_or_else(|| Problem::no_key(LABEL, ID))?;
        let model = self.model_for(options).unwrap_or_else(|| MODELS[0].id.to_string());
        let mut content = Vec::new();
        for file in &options.images {
            let (media, data) = api::read_picture(file)?;
            content.push(json!({"type": "image", "source": {"type": "base64", "media_type": media, "data": data}}));
        }
        let text = format!("{prompt}\n\nReply with one JSON object and nothing else. It must match this JSON schema:\n{schema}");
        content.push(json!({"type": "text", "text": text}));
        let mut body = json!({"model": &model, "max_tokens": JSON_TOKENS, "messages": [{"role": "user", "content": content}]});
        if let Some(system) = &options.system {
            body["system"] = json!(system);
        }
        let request = Request {
            url: format!("{}/v1/messages", base()),
            headers: headers(&key),
            body: &body,
            timeout: options.timeout,
            stream: false,
            stop: options.stop.as_ref().map(crate::export::Cancel::flag),
        };
        let response: Value = http::post(&service(), &request)?.into_json().map_err(|_| Problem::bad_reply(LABEL, ID))?;
        let reply: String = response["content"].as_array().into_iter().flatten().filter(|block| block["type"] == "text").filter_map(|block| block["text"].as_str()).collect();
        prices::report_usage(usage_of(&response["usage"], &model, text.len() + options.system.as_deref().map_or(0, str::len), reply.len()));
        api::extract_json(&reply).ok_or_else(|| Problem::bad_reply(LABEL, ID).into())
    }
}

/// What a reply says it used, priced; a reply with no `usage` is counted by its size so that the request is never free.
fn usage_of(used: &Value, model: &str, prompt_chars: usize, reply_chars: usize) -> Usage {
    let count = |name: &str| used.get(name).and_then(Value::as_u64);
    let usage = if used.is_object() {
        Usage {
            input_tokens: count("input_tokens").unwrap_or(0),
            output_tokens: count("output_tokens").unwrap_or(0),
            cache_read_tokens: count("cache_read_input_tokens").unwrap_or(0),
            cache_write_tokens: count("cache_creation_input_tokens").unwrap_or(0),
            ..Usage::default()
        }
    } else {
        tracing::warn!(provider = ID, "the reply did not say what it used: counted by its size");
        estimate(prompt_chars, reply_chars)
    };
    usage.priced(model)
}

// ---------------------------------------------------------------------------------------------------------------------------
// A conversation with tools

fn tool_json(tool: &super::turn::ToolSpec) -> Value {
    json!({"name": tool.name, "description": tool.description, "input_schema": tool.schema})
}

fn message_json(message: &Message) -> Option<Value> {
    Some(match message {
        Message::User(text) => json!({"role": "user", "content": text}),
        Message::Assistant { raw: Some(blocks), .. } => json!({"role": "assistant", "content": blocks}),
        Message::Assistant { text, calls, raw: None } => {
            let mut blocks = Vec::new();
            if !text.is_empty() {
                blocks.push(json!({"type": "text", "text": text}));
            }
            blocks.extend(calls.iter().map(|call| json!({"type": "tool_use", "id": call.id, "name": call.name, "input": call.input})));
            if blocks.is_empty() {
                return None;
            }
            json!({"role": "assistant", "content": blocks})
        }
        Message::Results(results) => {
            let blocks: Vec<Value> = results.iter().map(|result| json!({"type": "tool_result", "tool_use_id": result.id, "content": result.text, "is_error": result.is_error})).collect();
            json!({"role": "user", "content": blocks})
        }
    })
}

/// The request of one round of a conversation.
fn round_body(ask: &Ask) -> Value {
    let mut body = json!({
        "model": ask.model,
        "max_tokens": ask.max_tokens,
        "system": ask.system,
        "messages": ask.history.iter().filter_map(message_json).collect::<Vec<_>>(),
        "stream": true,
        // The conversation so far is read again at a tenth of the price on the next round.
        "cache_control": {"type": "ephemeral"},
    });
    if !ask.tools.is_empty() {
        body["tools"] = json!(ask.tools.iter().map(tool_json).collect::<Vec<_>>());
    }
    if takes_effort(ask.model) {
        body["output_config"] = json!({"effort": "low"});
    }
    body
}

/// What has come in of one streamed answer.
#[derive(Default)]
struct Stream {
    blocks: Vec<Value>,
    partial: Vec<String>,
    usage: Option<Usage>,
    stop_reason: Option<String>,
}

impl Stream {
    fn at(&mut self, index: usize) -> &mut Value {
        while self.blocks.len() <= index {
            self.blocks.push(Value::Null);
            self.partial.push(String::new());
        }
        &mut self.blocks[index]
    }

    fn tokens(&mut self, used: &Value) {
        let usage = self.usage.get_or_insert_with(Usage::default);
        let count = |name: &str| used.get(name).and_then(Value::as_u64);
        // The counts are totals so far: a later one replaces an earlier one, and one that is missing leaves it be.
        if let Some(count) = count("input_tokens") {
            usage.input_tokens = count;
        }
        if let Some(count) = count("output_tokens") {
            usage.output_tokens = count;
        }
        if let Some(count) = count("cache_read_input_tokens") {
            usage.cache_read_tokens = count;
        }
        if let Some(count) = count("cache_creation_input_tokens") {
            usage.cache_write_tokens = count;
        }
    }

    fn event(&mut self, data: &Value, on_text: &mut dyn FnMut(&str)) -> Result<()> {
        match data["type"].as_str() {
            Some("message_start") => self.tokens(&data["message"]["usage"]),
            Some("content_block_start") => {
                let index = data["index"].as_u64().unwrap_or(0) as usize;
                *self.at(index) = data["content_block"].clone();
            }
            Some("content_block_delta") => {
                let index = data["index"].as_u64().unwrap_or(0) as usize;
                let delta = &data["delta"];
                self.at(index);
                match delta["type"].as_str() {
                    Some("text_delta") => {
                        let text = delta["text"].as_str().unwrap_or_default();
                        let old = self.blocks[index]["text"].as_str().unwrap_or_default().to_string();
                        self.blocks[index]["text"] = json!(old + text);
                        on_text(text);
                    }
                    Some("input_json_delta") => self.partial[index].push_str(delta["partial_json"].as_str().unwrap_or_default()),
                    Some("thinking_delta") => {
                        let old = self.blocks[index]["thinking"].as_str().unwrap_or_default().to_string();
                        self.blocks[index]["thinking"] = json!(old + delta["thinking"].as_str().unwrap_or_default());
                    }
                    Some("signature_delta") => {
                        let old = self.blocks[index]["signature"].as_str().unwrap_or_default().to_string();
                        self.blocks[index]["signature"] = json!(old + delta["signature"].as_str().unwrap_or_default());
                    }
                    _ => {}
                }
            }
            Some("content_block_stop") => {
                let index = data["index"].as_u64().unwrap_or(0) as usize;
                self.at(index);
                if self.blocks[index]["type"] == "tool_use" {
                    let text = std::mem::take(&mut self.partial[index]);
                    self.blocks[index]["input"] = if text.trim().is_empty() { json!({}) } else { serde_json::from_str(&text).unwrap_or_else(|_| json!({})) };
                }
            }
            Some("message_delta") => {
                self.tokens(&data["usage"]);
                if let Some(reason) = data["delta"]["stop_reason"].as_str() {
                    self.stop_reason = Some(reason.to_string());
                }
            }
            Some("error") => {
                let kind = data["error"]["type"].as_str().unwrap_or_default();
                let status = match kind {
                    "overloaded_error" => 529,
                    "rate_limit_error" => 429,
                    "authentication_error" => 401,
                    "invalid_request_error" => 400,
                    _ => 500,
                };
                return Err(http::problem_for(&service(), status, &json!({"error": data["error"]})).into());
            }
            _ => {}
        }
        Ok(())
    }

    fn into_round(self, model: &str) -> Round {
        let blocks: Vec<Value> = self.blocks.into_iter().filter(|block| !block.is_null()).collect();
        let text: String = blocks.iter().filter(|block| block["type"] == "text").filter_map(|block| block["text"].as_str()).collect::<Vec<_>>().join("");
        let calls: Vec<Call> = blocks
            .iter()
            .filter(|block| block["type"] == "tool_use")
            .map(|block| Call { id: block["id"].as_str().unwrap_or_default().into(), name: block["name"].as_str().unwrap_or_default().into(), input: block["input"].clone() })
            .collect();
        let stop = match self.stop_reason.as_deref() {
            Some("tool_use") if !calls.is_empty() => Stop::Tools,
            Some("max_tokens") => Stop::Length,
            _ if !calls.is_empty() => Stop::Tools,
            _ => Stop::Done,
        };
        let usage = self.usage.unwrap_or_default().priced(model);
        Round { text, calls, raw: Some(Value::Array(blocks)), usage, stop }
    }
}

impl Chatter for Anthropic {
    fn round(&self, ask: &Ask, on_text: &mut dyn FnMut(&str)) -> Result<Round> {
        let key = key().ok_or_else(|| Problem::no_key(LABEL, ID))?;
        let body = round_body(ask);
        let request = Request { url: format!("{}/v1/messages", base()), headers: headers(&key), body: &body, timeout: Duration::from_secs(60), stream: true, stop: ask.stop };
        let response = http::post(&service(), &request)?;
        let mut stream = Stream::default();
        let read = http::read_events(response, ask.stop, |_, data| {
            if data == "[DONE]" {
                return Ok(false);
            }
            let Ok(event) = serde_json::from_str::<Value>(data) else { return Ok(true) };
            stream.event(&event, on_text)?;
            Ok(true)
        });
        // What the request used is reported even when the answer did not come to its end: the tokens were spent.
        let seen = stream.usage.is_some();
        let mut round = stream.into_round(ask.model);
        if !seen {
            let prompt_chars = ask.system.len() + ask.history.len() * 400;
            round.usage = estimate(prompt_chars, round.text.len()).priced(ask.model);
        }
        prices::report_usage(round.usage.clone());
        read?;
        Ok(round)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::http::fake::{serve, Reply};
    use crate::problem::Code;

    /// Runs `body` with a fake Anthropic on this computer and a made-up key; the variables are given back after.
    fn with_fake<T>(name: &str, replies: Vec<Reply>, body: impl FnOnce(&crate::model::http::fake::Server) -> T) -> T {
        crate::process::with_home(name, || {
            let server = serve(replies);
            std::env::set_var("CLIPKIT_ANTHROPIC_BASE_URL", &server.url);
            std::env::set_var("CLIPKIT_ANTHROPIC_API_KEY", "sk-ant-fake-key");
            let result = body(&server);
            std::env::remove_var("CLIPKIT_ANTHROPIC_BASE_URL");
            std::env::remove_var("CLIPKIT_ANTHROPIC_API_KEY");
            result
        })
    }

    fn message(text: &str) -> Value {
        json!({"id": "msg_1", "type": "message", "role": "assistant", "model": "claude-sonnet-5-5", "stop_reason": "end_turn",
               "content": [{"type": "thinking", "thinking": "", "signature": "s"}, {"type": "text", "text": text}],
               "usage": {"input_tokens": 1200, "output_tokens": 300, "cache_read_input_tokens": 4000, "cache_creation_input_tokens": 800}})
    }

    #[test]
    fn json_comes_back_priced_with_every_kind_of_token_and_the_request_has_the_key_version_and_schema() {
        with_fake("anthropic-json", vec![Reply::json("200 OK", message("```json\n{\"line\": 2}\n```"))], |server| {
            let options = AskOptions { system: Some("Pick lines.".into()), ..AskOptions::default() };
            crate::model::prices::reset_usage();
            let reply = Anthropic.ask_json("Which line?", &json!({"type": "object", "properties": {"line": {"type": "integer"}}}), &options).unwrap();
            assert_eq!(reply, json!({"line": 2}));
            let request = server.request(0);
            assert!(request.starts_with("POST /v1/messages"), "{request}");
            assert!(request.contains("x-api-key: sk-ant-fake-key") && request.contains("anthropic-version: 2023-06-01"), "{request}");
            assert!(request.contains("\"model\":\"claude-sonnet-5-5\"") && request.contains("Pick lines.") && request.contains("integer"), "{request}");
            let usage = prices::last_usage().expect("a request reports what it used");
            assert_eq!((usage.input_tokens, usage.output_tokens, usage.cache_read_tokens, usage.cache_write_tokens), (1200, 300, 4000, 800));
            // Sonnet 5.5: $2 in, $10 out, $0.10 cached reads, cache writes at 1.25x input.
            let expected = 1200.0 * 2.0 / 1e6 + 300.0 * 10.0 / 1e6 + 4000.0 * 0.1 / 1e6 + 800.0 * 2.5 / 1e6;
            assert!((usage.cost_usd.unwrap() - expected).abs() < 1e-9, "{usage:?}");
            assert_eq!(usage.model.as_deref(), Some("Sonnet 5.5"));
        });
    }

    #[test]
    fn a_picture_goes_with_the_request_and_a_reply_with_no_usage_is_still_counted() {
        let folder = crate::process::scratch("anthropic-picture-file");
        let picture = folder.join("frame.jpg");
        std::fs::write(&picture, [0xff, 0xd8, 1, 2, 3]).unwrap();
        let mut reply = message("{}");
        reply.as_object_mut().unwrap().remove("usage");
        with_fake("anthropic-picture", vec![Reply::json("200 OK", reply)], |server| {
            assert!(Anthropic.sees_pictures());
            crate::model::prices::reset_usage();
            Anthropic.ask_json("Look.", &json!({}), &AskOptions { images: vec![picture.clone()], ..AskOptions::default() }).unwrap();
            let request = server.request(0);
            assert!(request.contains("\"type\":\"image\"") && request.contains("image/jpeg") && request.contains("/9gBAgM="), "{request}");
            let usage = prices::last_usage().expect("counted by size when the reply says nothing");
            assert!(usage.cost_usd.is_some() && usage.input_tokens > 0, "{usage:?}");
        });
    }

    #[test]
    fn an_overloaded_service_is_tried_again_and_an_empty_account_is_a_clear_problem() {
        with_fake("anthropic-errors", vec![Reply::json("529 Overloaded", json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}})), Reply::json("200 OK", message("{}"))], |server| {
            Anthropic.ask_json("x", &json!({}), &AskOptions::default()).unwrap();
            assert_eq!(server.count(), 2);
        });
        with_fake("anthropic-nocredit", vec![Reply::json("400 Bad Request", json!({"type": "error", "error": {"type": "invalid_request_error", "message": "Your credit balance is too low to access the Anthropic API."}}))], |_| {
            let problem = Problem::of(&Anthropic.ask_json("x", &json!({}), &AskOptions::default()).unwrap_err());
            assert_eq!(problem.code, Code::NoCredit);
            assert!(!format!("{problem:?}").contains("sk-ant-fake-key"));
        });
    }

    #[test]
    fn it_is_ready_only_with_a_key_and_a_typed_key_is_found() {
        crate::process::with_home("anthropic-status", || {
            std::env::remove_var("CLIPKIT_ANTHROPIC_API_KEY");
            std::env::set_var("CLIPKIT_SECRET_STORE", "file");
            assert!(!Anthropic.status().ready());
            assert_eq!(Anthropic.status().problem.unwrap().code, Code::NoKey);
            crate::secrets::save(ID, "sk-ant-typed").unwrap();
            assert!(Anthropic.status().ready());
            std::env::remove_var("CLIPKIT_SECRET_STORE");
        });
    }

    #[test]
    fn a_streamed_answer_is_put_together_with_its_text_tool_calls_thinking_and_what_it_used() {
        let mut stream = Stream::default();
        let mut said = String::new();
        let events = [
            json!({"type": "message_start", "message": {"usage": {"input_tokens": 10, "cache_read_input_tokens": 5, "output_tokens": 1}}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Cut "}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "it."}}),
            json!({"type": "content_block_start", "index": 1, "content_block": {"type": "tool_use", "id": "t1", "name": "trim", "input": {}}}),
            json!({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": "{\"end\":"}}),
            json!({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": " 4.5}"}}),
            json!({"type": "content_block_stop", "index": 1}),
            json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 40}}),
        ];
        for event in &events {
            stream.event(event, &mut |text| said.push_str(text)).unwrap();
        }
        let round = stream.into_round("claude-haiku-5-5");
        assert_eq!((said.as_str(), round.text.as_str(), round.stop), ("Cut it.", "Cut it.", Stop::Tools));
        assert_eq!(round.calls, vec![Call { id: "t1".into(), name: "trim".into(), input: json!({"end": 4.5}) }]);
        assert_eq!((round.usage.input_tokens, round.usage.output_tokens, round.usage.cache_read_tokens), (10, 40, 5));
        assert!(round.usage.cost_usd.is_some());
        // The blocks go back as they came.
        assert_eq!(round.raw.unwrap().as_array().unwrap().len(), 2);
    }

    #[test]
    fn an_error_in_the_middle_of_a_stream_is_a_problem() {
        let mut stream = Stream::default();
        let error = stream.event(&json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}}), &mut |_| {}).unwrap_err();
        assert_eq!(Problem::of(&error).code, Code::ServiceDown);
    }
}
