//! Answers the model has already given, kept by what was asked: the same question (the same video picked again, or the same
//! YouTube video brought in by another person) costs nothing.
//!
//! An answer is kept under the SHA-256 of everything that shapes it: the provider, the model, how hard it was to think, the
//! instructions, the question, the reply's shape and any pictures. Only answers that have the shape asked for are kept.
//! Nothing but the answer is stored, and the question cannot be read back from the name of its file.

use std::path::PathBuf;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::{schema, AskOptions};
use crate::paths;

/// Another folder for the saved answers, or `off`.
pub const VARIABLE: &str = "CLIPKIT_ANSWER_CACHE";
/// Who the saved answers are shared among, on a server: the person's id for an upload or a request with their own wishes,
/// `shared` for a public video picked with the usual options. In Clipkit Cloud nothing is kept without one.
pub const SCOPE_VARIABLE: &str = "CLIPKIT_ANSWER_SCOPE";

fn scope() -> String {
    std::env::var(SCOPE_VARIABLE).map(|scope| scope.trim().to_string()).unwrap_or_default()
}

#[derive(Debug, Clone)]
pub struct Answers {
    folder: PathBuf,
}

impl Answers {
    pub fn at(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// The saved answers of this Clipkit, unless they are switched off.
    pub fn standard() -> Option<Self> {
        if crate::mode::on_a_server() && scope().is_empty() {
            return None;
        }
        match std::env::var(VARIABLE) {
            Ok(value) if value.trim() == "off" => None,
            Ok(value) if !value.trim().is_empty() => Some(Self::at(PathBuf::from(value.trim()))),
            _ => Some(Self::at(paths::home().join("cache").join("answers"))),
        }
    }

    /// The name of a question's answer; `None` when a picture it shows cannot be read.
    pub fn key(provider: &str, model: Option<&str>, prompt: &str, shape: &Value, options: &AskOptions) -> Option<String> {
        let mut pictures = Vec::new();
        for file in &options.images {
            pictures.push(format!("{:x}", Sha256::digest(std::fs::read(file).ok()?)));
        }
        let asked = json!({"scope": scope(), "provider": provider, "model": model, "effort": options.effort, "system": options.system, "prompt": prompt, "schema": shape, "pictures": pictures});
        Some(format!("{:x}", Sha256::digest(asked.to_string().as_bytes())))
    }

    fn file(&self, key: &str) -> PathBuf {
        self.folder.join(&key[..2]).join(format!("{key}.json"))
    }

    pub fn get(&self, key: &str, shape: &Value) -> Option<Value> {
        paths::read_json::<Value>(&self.file(key)).filter(|answer| schema::check(shape, answer).is_ok())
    }

    pub fn put(&self, key: &str, shape: &Value, answer: &Value) {
        if schema::check(shape, answer).is_err() {
            return;
        }
        let file = self.file(key);
        let saved = file.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(anyhow::Error::from).and_then(|()| paths::write_atomic(&file, &answer.to_string()));
        if let Err(error) = saved {
            tracing::warn!("an answer of the model could not be kept: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_found_again_by_the_same_question_and_no_other() {
        let answers = Answers::at(crate::process::scratch("answer-cache"));
        let shape = json!({"type": "object", "required": ["line"], "properties": {"line": {"type": "integer"}}});
        let options = AskOptions { system: Some("S".into()), ..AskOptions::default() };
        let key = Answers::key("openrouter", Some("a"), "Which?", &shape, &options).unwrap();
        assert_eq!(answers.get(&key, &shape), None);
        answers.put(&key, &shape, &json!({"line": "two"}));
        assert_eq!(answers.get(&key, &shape), None, "an answer of the wrong shape is not kept");
        answers.put(&key, &shape, &json!({"line": 2}));
        assert_eq!(answers.get(&key, &shape), Some(json!({"line": 2})));
        let others = [
            Answers::key("openrouter", Some("b"), "Which?", &shape, &options),
            Answers::key("openrouter", Some("a"), "Which one?", &shape, &options),
            Answers::key("openrouter", Some("a"), "Which?", &shape, &AskOptions::default()),
            Answers::key("openrouter", Some("a"), "Which?", &shape, &AskOptions { effort: Some("high".into()), ..options.clone() }),
        ];
        assert!(others.iter().all(|other| other.as_ref() != Some(&key)));
        assert_eq!(Answers::key("openrouter", None, "x", &shape, &AskOptions { images: vec!["/no/such.png".into()], ..AskOptions::default() }), None);
    }
}
