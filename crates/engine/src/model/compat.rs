//! The services that speak OpenAI's chat API and are built in: Gemini (Google's OpenAI-compatible endpoint) and OpenRouter.
//!
//! One [`Spec`] is one service; [`Compat`] makes it a [`ModelProvider`] (JSON replies, with pictures) and a [`Chatter`] (a conversation
//! with tools that streams). The services set up by hand in `providers.json` are `api.rs`.

use std::time::Duration;

use anyhow::Result;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::http::{self, Request, Service};
use super::prices::{self, Usage};
use super::turn::{estimate, Ask, Call, Chatter, Message, Round, Stop, ToolSpec};
use super::{api, openrouter, privacy, AskOptions, ModelChoice, ModelProvider, ProviderStatus};
use crate::problem::Problem;
use crate::secrets;

/// The longest answer asked of a service that charges by the token.
pub(crate) const MOST_TOKENS: u32 = 32_000;
/// From this many letters a system prompt is worth caching at the service: the picking instructions, which several requests
/// of a video send. Writing one costs a quarter more and reading it back a twentieth, so a shorter one, sent once, is left.
const CACHE_FROM: usize = 8000;

pub struct Spec {
    pub id: &'static str,
    pub label: &'static str,
    /// The environment variable that overrides the base URL (tests point it at a fake server).
    pub base_env: &'static str,
    pub default_base: &'static str,
    /// The variable the service's own tools read its key from; used only in the cloud (see `key`).
    pub key_env: &'static str,
    pub models: &'static [ModelChoice],
    /// The cheapest model, for the connection test.
    pub check_model: &'static str,
    /// The reply says what the request cost (OpenRouter's usage accounting); otherwise it is worked out from the price table.
    pub reports_cost: bool,
}

#[derive(Clone, Copy)]
pub struct Compat(pub &'static Spec);

impl Compat {
    fn base(&self) -> String {
        http::base_url(self.0.base_env, self.0.default_base)
    }

    fn key(&self) -> Option<String> {
        secrets::find(self.0.id, crate::mode::is_cloud().then_some(self.0.key_env))
    }

    fn service(&self) -> Service {
        Service::new(self.0.label, self.0.id)
    }

    fn headers(&self, key: &str) -> Vec<(&'static str, String)> {
        let mut headers = vec![("authorization", format!("Bearer {key}"))];
        if self.0.reports_cost {
            headers.push(("x-title", "Clipkit".to_string()));
        }
        headers
    }

    /// What goes in every body besides the messages.
    fn extras(&self, body: &mut Value) {
        if self.0.reports_cost {
            body["usage"] = json!({"include": true});
        }
        if self.0.id == openrouter::ID {
            privacy::openrouter(body);
        }
    }

    /// What a reply's `usage` says, priced.
    fn usage_of(&self, used: &Value, model: &str, prompt_chars: usize, reply_chars: usize) -> Usage {
        if !used.is_object() {
            tracing::warn!(provider = self.0.id, "the reply did not say what it used: counted by its size");
            return estimate(prompt_chars, reply_chars).priced(model);
        }
        let count = |pointer: &str| used.pointer(pointer).and_then(Value::as_u64).unwrap_or(0);
        let cached = count("/prompt_tokens_details/cached_tokens");
        let written = count("/prompt_tokens_details/cache_write_tokens");
        let prompt = count("/prompt_tokens");
        // Thinking tokens are paid for as output; some services leave them out of `completion_tokens`, so the total says.
        let output = count("/completion_tokens").max(count("/total_tokens").saturating_sub(prompt));
        let usage = Usage { input_tokens: prompt.saturating_sub(cached + written), output_tokens: output, cache_read_tokens: cached, cache_write_tokens: written, ..Usage::default() };
        // A cost that is not an amount of money is not believed: the model's price is used.
        let reported = self.0.reports_cost.then(|| used.get("cost").and_then(Value::as_f64)).flatten().filter(|cost| cost.is_finite() && *cost >= 0.0);
        let priced = Usage { cost_usd: reported, ..usage }.priced(model);
        if priced.cost_usd.is_none() {
            tracing::warn!(provider = self.0.id, model, "no price for this model: the request is counted as free");
        }
        priced
    }
}

fn content_of(prompt: &str, images: &[std::path::PathBuf]) -> Result<Value> {
    if images.is_empty() {
        return Ok(json!(prompt));
    }
    let mut parts = Vec::new();
    for file in images {
        let (media, data) = api::read_picture(file)?;
        parts.push(json!({"type": "image_url", "image_url": {"url": format!("data:{media};base64,{data}")}}));
    }
    parts.push(json!({"type": "text", "text": prompt}));
    Ok(Value::Array(parts))
}

impl ModelProvider for Compat {
    fn id(&self) -> &str {
        self.0.id
    }

    fn label(&self) -> &str {
        self.0.label
    }

    fn status(&self) -> ProviderStatus {
        let mut status = ProviderStatus::missing(self);
        status.installed = true;
        status.signed_in = self.key().is_some();
        status.version = self.chosen_model();
        if !status.signed_in {
            status.problem = Some(Problem::no_key(self.0.label, self.0.id));
        }
        status
    }

    fn sees_pictures(&self) -> bool {
        true
    }

    fn check_model(&self) -> Option<String> {
        Some(self.0.check_model.to_string())
    }

    fn ask_json(&self, prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value> {
        let key = self.key().ok_or_else(|| Problem::no_key(self.0.label, self.0.id))?;
        let model = self.model_for(options).unwrap_or_else(|| self.0.models[0].id.to_string());
        let text = format!("{prompt}\n\nReply with one JSON object and nothing else. It must match this JSON schema:\n{schema}");
        let mut messages = Vec::new();
        let kept = options.system.as_deref().filter(|system| self.0.id == openrouter::ID && model.starts_with("anthropic/") && system.len() >= CACHE_FROM);
        match (kept, &options.system) {
            // Only the instructions are marked: nothing said in anyone's video is kept.
            (Some(system), _) => messages.push(json!({"role": "system", "content": [{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}]})),
            (None, Some(system)) => messages.push(json!({"role": "system", "content": system})),
            (None, None) => {}
        }
        messages.push(json!({"role": "user", "content": content_of(&text, &options.images)?}));
        let mut body = json!({"model": &model, "messages": messages, "response_format": {"type": "json_object"}});
        if let Some(system) = kept {
            // Requests with the same instructions go to the same provider, which is the one that has them.
            body["session_id"] = json!(format!("instructions-{:x}", Sha256::digest(system.as_bytes())));
        }
        self.extras(&mut body);
        if self.0.reports_cost {
            // The most one request can cost, thinking included; far more than an answer of the engine's needs.
            body["max_tokens"] = json!(options.most_tokens.unwrap_or(MOST_TOKENS));
        }
        if let Some(effort) = options.effort.as_ref().filter(|_| self.0.reports_cost) {
            body["reasoning"] = json!({"effort": effort});
        }
        let request = Request {
            url: format!("{}/chat/completions", self.base()),
            headers: self.headers(&key),
            body: &body,
            timeout: options.timeout,
            stream: false,
            stop: options.stop.as_ref().map(crate::export::Cancel::flag),
        };
        let bad = || Problem::bad_reply(self.0.label, self.0.id);
        let response: Value = http::post(&self.service(), &request)?.into_json().map_err(|_| bad())?;
        let reply = response.pointer("/choices/0/message/content").and_then(Value::as_str).unwrap_or_default();
        prices::report_usage(self.usage_of(&response["usage"], &model, text.len() + options.system.as_deref().map_or(0, str::len), reply.len()));
        if let Some(error) = response.get("error") {
            return Err(http::problem_for(&self.service(), 500, &json!({"error": error})).into());
        }
        api::extract_json(reply).ok_or_else(|| bad().into())
    }
}

// ---------------------------------------------------------------------------------------------------------------------------
// A conversation with tools

fn tool_json(tool: &ToolSpec) -> Value {
    json!({"type": "function", "function": {"name": tool.name, "description": tool.description, "parameters": tool.schema}})
}

fn messages_json(system: &str, history: &[Message]) -> Vec<Value> {
    let mut out = vec![json!({"role": "system", "content": system})];
    for message in history {
        match message {
            Message::User(text) => out.push(json!({"role": "user", "content": text})),
            Message::Assistant { raw: Some(message), .. } => out.push(message.clone()),
            Message::Assistant { text, calls, raw: None } => {
                let mut message = json!({"role": "assistant", "content": if text.is_empty() { Value::Null } else { json!(text) }});
                if !calls.is_empty() {
                    message["tool_calls"] = json!(calls.iter().map(|call| json!({"id": call.id, "type": "function", "function": {"name": call.name, "arguments": call.input.to_string()}})).collect::<Vec<_>>());
                }
                out.push(message);
            }
            Message::Results(results) => {
                for result in results {
                    let content = if result.is_error { format!("Error: {}", result.text) } else { result.text.clone() };
                    out.push(json!({"role": "tool", "tool_call_id": result.id, "content": content}));
                }
            }
        }
    }
    out
}

#[derive(Default)]
struct PendingCall {
    id: String,
    name: String,
    arguments: String,
    /// What Gemini 3 hands out with a call (its thought signature) and wants back with the next request.
    extra: Option<Value>,
}

#[derive(Default)]
struct Stream {
    text: String,
    calls: Vec<PendingCall>,
    usage: Option<Value>,
    finish: Option<String>,
}

impl Stream {
    fn chunk(&mut self, chunk: &Value, service: &Service, on_text: &mut dyn FnMut(&str)) -> Result<()> {
        if let Some(error) = chunk.get("error").filter(|error| !error.is_null()) {
            let status = error["code"].as_u64().filter(|code| *code >= 400).unwrap_or(500) as u16;
            return Err(http::problem_for(service, status, &json!({"error": error})).into());
        }
        if chunk["usage"].is_object() {
            self.usage = Some(chunk["usage"].clone());
        }
        let Some(choice) = chunk["choices"].get(0) else { return Ok(()) };
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.finish = Some(reason.to_string());
        }
        let delta = &choice["delta"];
        if let Some(text) = delta["content"].as_str().filter(|text| !text.is_empty()) {
            self.text.push_str(text);
            on_text(text);
        }
        for call in delta["tool_calls"].as_array().into_iter().flatten() {
            let index = call["index"].as_u64().unwrap_or(0) as usize;
            while self.calls.len() <= index {
                self.calls.push(PendingCall::default());
            }
            let pending = &mut self.calls[index];
            if let Some(id) = call["id"].as_str().filter(|id| !id.is_empty()) {
                pending.id = id.to_string();
            }
            if let Some(name) = call["function"]["name"].as_str() {
                pending.name.push_str(name);
            }
            if let Some(arguments) = call["function"]["arguments"].as_str() {
                pending.arguments.push_str(arguments);
            }
            if !call["extra_content"].is_null() {
                pending.extra = Some(call["extra_content"].clone());
            }
        }
        Ok(())
    }
}

impl Chatter for Compat {
    fn round(&self, ask: &Ask, on_text: &mut dyn FnMut(&str)) -> Result<Round> {
        let key = self.key().ok_or_else(|| Problem::no_key(self.0.label, self.0.id))?;
        let mut body = json!({
            "model": ask.model,
            "max_tokens": ask.max_tokens,
            "messages": messages_json(ask.system, ask.history),
            "stream": true,
            "stream_options": {"include_usage": true},
        });
        if !ask.tools.is_empty() {
            body["tools"] = json!(ask.tools.iter().map(tool_json).collect::<Vec<_>>());
        }
        self.extras(&mut body);
        let request = Request { url: format!("{}/chat/completions", self.base()), headers: self.headers(&key), body: &body, timeout: Duration::from_secs(60), stream: true, stop: ask.stop };
        let response = http::post(&self.service(), &request)?;
        let service = self.service();
        let mut stream = Stream::default();
        let read = http::read_events(response, ask.stop, |_, data| {
            if data == "[DONE]" {
                return Ok(false);
            }
            let Ok(chunk) = serde_json::from_str::<Value>(data) else { return Ok(true) };
            stream.chunk(&chunk, &service, on_text)?;
            Ok(true)
        });
        let prompt_chars = ask.system.len() + ask.history.len() * 400;
        let usage = self.usage_of(stream.usage.as_ref().unwrap_or(&Value::Null), ask.model, prompt_chars, stream.text.len());
        prices::report_usage(usage.clone());
        read?;
        let calls: Vec<Call> = stream
            .calls
            .iter()
            .enumerate()
            .filter(|(_, call)| !call.name.is_empty())
            .map(|(index, call)| Call {
                id: if call.id.is_empty() { format!("call_{index}") } else { call.id.clone() },
                name: call.name.clone(),
                input: if call.arguments.trim().is_empty() { json!({}) } else { serde_json::from_str(&call.arguments).unwrap_or_else(|_| json!({})) },
            })
            .collect();
        let raw_calls: Vec<Value> = calls
            .iter()
            .zip(stream.calls.iter().filter(|call| !call.name.is_empty()))
            .map(|(call, pending)| {
                let mut value = json!({"id": call.id, "type": "function", "function": {"name": call.name, "arguments": call.input.to_string()}});
                if let Some(extra) = &pending.extra {
                    value["extra_content"] = extra.clone();
                }
                value
            })
            .collect();
        let mut message = json!({"role": "assistant", "content": if stream.text.is_empty() { Value::Null } else { json!(stream.text) }});
        if !raw_calls.is_empty() {
            message["tool_calls"] = Value::Array(raw_calls);
        }
        let stop = match stream.finish.as_deref() {
            _ if !calls.is_empty() => Stop::Tools,
            Some("length") => Stop::Length,
            _ => Stop::Done,
        };
        Ok(Round { text: stream.text, calls, raw: Some(message), usage, stop })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::http::fake::{serve, Reply};
    use crate::model::gemini;
    use crate::problem::Code;

    fn with_fake<T>(name: &str, spec: &Spec, key: &str, replies: Vec<Reply>, body: impl FnOnce(&crate::model::http::fake::Server) -> T) -> T {
        crate::process::with_home(name, || {
            let server = serve(replies);
            std::env::set_var(spec.base_env, &server.url);
            let key_variable = format!("CLIPKIT_{}_API_KEY", spec.id.to_uppercase());
            std::env::set_var(&key_variable, key);
            let result = body(&server);
            std::env::remove_var(spec.base_env);
            std::env::remove_var(key_variable);
            result
        })
    }

    #[test]
    fn gemini_is_priced_from_the_table_counting_thinking_and_cached_tokens() {
        let reply = json!({"model": "gemini-3.8-flash", "choices": [{"message": {"content": "{\"line\": 3}"}}],
            "usage": {"prompt_tokens": 10000, "completion_tokens": 200, "total_tokens": 10700, "prompt_tokens_details": {"cached_tokens": 4000}}});
        with_fake("gemini-json", &gemini::SPEC, "AIza-fake", vec![Reply::json("200 OK", reply)], |server| {
            let provider = gemini::provider();
            assert!(provider.status().ready() && provider.sees_pictures());
            let folder = crate::process::scratch("gemini-picture");
            let picture = folder.join("a.png");
            std::fs::write(&picture, [0x89, b'P', b'N', b'G', 0]).unwrap();
            prices::reset_usage();
            let answer = provider.ask_json("Which?", &json!({}), &AskOptions { images: vec![picture], system: Some("S".into()), ..AskOptions::default() }).unwrap();
            assert_eq!(answer, json!({"line": 3}));
            let request = server.request(0);
            assert!(request.starts_with("POST /chat/completions") && request.contains("authorization: Bearer AIza-fake") && request.contains("data:image/png;base64,"), "{request}");
            assert!(request.contains("\"model\":\"gemini-3.8-flash\""), "{request}");
            let usage = prices::last_usage().unwrap();
            // 6000 new in, 4000 cached, 700 out (the 500 thinking tokens the reply leaves out of completion_tokens included).
            assert_eq!((usage.input_tokens, usage.cache_read_tokens, usage.output_tokens), (6000, 4000, 700));
            let expected = 6000.0 * 1.5 / 1e6 + 4000.0 * 0.15 / 1e6 + 700.0 * 7.5 / 1e6;
            assert!((usage.cost_usd.unwrap() - expected).abs() < 1e-9, "{usage:?}");
        });
    }

    #[test]
    fn openrouter_reports_what_the_reply_says_it_cost_and_asks_for_it() {
        let reply = json!({"choices": [{"message": {"content": "{}"}}], "usage": {"prompt_tokens": 100, "completion_tokens": 10, "cost": 0.000123}});
        with_fake("openrouter-json", &openrouter::SPEC, "sk-or-fake", vec![Reply::json("200 OK", reply)], |server| {
            prices::reset_usage();
            let provider = openrouter::provider();
            assert_eq!(provider.chosen_model().as_deref(), Some("anthropic/claude-sonnet-5.5"));
            provider.ask_json("x", &json!({}), &AskOptions { effort: Some("low".into()), ..AskOptions::default() }).unwrap();
            assert!(server.request(0).contains("\"usage\":{\"include\":true}") && server.request(0).contains("\"reasoning\":{\"effort\":\"low\"}"));
            let usage = prices::last_usage().unwrap();
            assert_eq!(usage.cost_usd, Some(0.000123));
            assert_eq!(usage.model.as_deref(), Some("Sonnet 5.5"));
        });
    }

    #[test]
    fn only_long_instructions_to_claude_are_marked_for_caching_and_kept_with_one_provider() {
        let reply = || Reply::json("200 OK", json!({"choices": [{"message": {"content": "{}"}}]}));
        with_fake("openrouter-cache", &openrouter::SPEC, "sk-or-fake", vec![reply(), reply(), reply()], |server| {
            let long = "Pick well. ".repeat(800);
            let ask = |system: &str, model: Option<&str>| {
                let options = AskOptions { system: Some(system.to_string()), model: model.map(str::to_string), ..AskOptions::default() };
                openrouter::provider().ask_json("the words of the video", &json!({}), &options).unwrap();
                let request = server.request(server.count() - 1);
                serde_json::from_str::<Value>(&request[request.find('{').unwrap()..]).unwrap()
            };
            let body = ask(&long, None);
            assert_eq!(body["messages"][0]["content"], json!([{"type": "text", "text": long, "cache_control": {"type": "ephemeral"}}]));
            assert!(body["messages"][1]["content"].is_string(), "the video's words are not marked: {body}");
            assert!(body["session_id"].as_str().is_some_and(|id| id.starts_with("instructions-") && id.len() <= 256), "{body}");
            for body in [ask("Pick lines.", None), ask(&long, Some("deepseek/deepseek-v3.2"))] {
                assert!(body["messages"][0]["content"].is_string() && body["session_id"].is_null(), "{body}");
            }
        });
    }

    #[test]
    fn a_refused_key_and_an_empty_account_are_clear_problems_and_a_busy_service_is_tried_again() {
        with_fake("openrouter-errors", &openrouter::SPEC, "sk-or-fake", vec![Reply::json("429 Too Many Requests", json!({"error": {"message": "rate"}})), Reply::json("402 Payment Required", json!({"error": {"message": "Insufficient credits"}}))], |server| {
            let problem = Problem::of(&openrouter::provider().ask_json("x", &json!({}), &AskOptions::default()).unwrap_err());
            assert_eq!(problem.code, Code::NoCredit);
            assert_eq!(server.count(), 2);
        });
        with_fake("gemini-badkey", &gemini::SPEC, "bad", vec![Reply::json("400 Bad Request", json!([{"error": {"code": 400, "message": "API key not valid. Please pass a valid API key."}}]))], |_| {
            let problem = Problem::of(&gemini::provider().ask_json("x", &json!({}), &AskOptions::default()).unwrap_err());
            assert_eq!(problem.code, Code::KeyRefused);
        });
    }

    #[test]
    fn a_streamed_round_gives_its_text_and_tool_calls_the_signature_gemini_wants_back_and_the_usage() {
        let chunks = [
            ("", json!({"choices": [{"delta": {"content": "Trimming "}}]})),
            ("", json!({"choices": [{"delta": {"content": "now."}}]})),
            ("", json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "", "function": {"name": "trim", "arguments": "{\"end\": 4}"}, "extra_content": {"google": {"thought_signature": "SIG"}}}]}}]})),
            ("", json!({"choices": [{"delta": {}, "finish_reason": "tool_calls"}]})),
            ("", json!({"choices": [], "usage": {"prompt_tokens": 500, "completion_tokens": 20, "total_tokens": 520}})),
        ];
        with_fake("gemini-stream", &gemini::SPEC, "k", vec![Reply::sse(&chunks)], |server| {
            let tools = [ToolSpec { name: "trim".into(), description: "Trim.".into(), schema: json!({"type": "object"}) }];
            let history = [Message::User("shorter".into())];
            prices::reset_usage();
            let mut shown = String::new();
            let round = gemini::provider().round(&Ask { system: "S", history: &history, tools: &tools, model: "gemini-3.8-flash", max_tokens: 100, stop: None }, &mut |text| shown.push_str(text)).unwrap();
            assert_eq!((shown.as_str(), round.stop), ("Trimming now.", Stop::Tools));
            assert_eq!(round.calls, vec![Call { id: "call_0".into(), name: "trim".into(), input: json!({"end": 4}) }]);
            assert!(round.raw.as_ref().unwrap().to_string().contains("SIG"));
            assert_eq!((prices::last_usage().unwrap().input_tokens, round.usage.output_tokens), (500, 20));
            let request = server.request(0);
            assert!(request.contains("\"stream\":true") && request.contains("include_usage") && request.contains("\"function\""), "{request}");
        });
    }

    #[test]
    fn every_openrouter_request_asks_that_nothing_is_kept_and_gemini_is_asked_nothing_of_the_kind() {
        let reply = json!({"choices": [{"message": {"content": "{}"}}], "usage": {"cost": 0.0}});
        let chunks = [("", json!({"choices": [{"delta": {"content": "ok"}, "finish_reason": "stop"}]}))];
        let rules = "\"provider\":{\"data_collection\":\"deny\",\"zdr\":true}";
        with_fake("openrouter-privacy", &openrouter::SPEC, "sk-or-fake", vec![Reply::json("200 OK", reply.clone()), Reply::sse(&chunks)], |server| {
            let provider = openrouter::provider();
            provider.ask_json("x", &json!({}), &AskOptions::default()).unwrap();
            let history = [Message::User("hi".into())];
            provider.round(&Ask { model: "anthropic/claude-haiku-5.5", system: "S", history: &history, tools: &[], max_tokens: 100, stop: None }, &mut |_| {}).unwrap();
            for at in [0, 1] {
                assert!(server.request(at).contains(rules), "{}", server.request(at));
            }
        });
        with_fake("openrouter-other-maker", &openrouter::SPEC, "sk-or-fake", vec![Reply::json("200 OK", reply.clone())], |server| {
            let options = AskOptions { model: Some("deepseek/deepseek-v4.1-flash".into()), ..AskOptions::default() };
            openrouter::provider().ask_json("x", &json!({}), &options).unwrap();
            assert!(server.request(0).contains("\"ignore\":[\"google-vertex\",\"google-ai-studio\",\"openai\",\"azure\"]"), "{}", server.request(0));
            let offered: Vec<&str> = crate::model::model_choices(openrouter::ID).iter().map(|choice| choice.id).collect();
            assert_eq!(offered, ["anthropic/claude-sonnet-5.5", "anthropic/claude-haiku-5.5", "deepseek/deepseek-v4.1-flash"]);
        });
        with_fake("gemini-privacy", &gemini::SPEC, "k", vec![Reply::json("200 OK", reply)], |server| {
            gemini::provider().ask_json("x", &json!({}), &AskOptions::default()).unwrap();
            assert!(!server.request(0).contains("\"provider\""), "{}", server.request(0));
        });
    }
}
