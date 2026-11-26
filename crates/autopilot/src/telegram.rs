//! A small client of Telegram's Bot API, over HTTPS with long polling (no public address, no webhook). The bot's token is part of every
//! address, so nothing here ever puts an address or a raw error into a message or a log: see [`crate::log::clean`].

use std::io::{Cursor, Read};
use std::path::Path;
use std::time::Duration;

use anyhow::{anyhow, Result};
use serde::Deserialize;
use serde_json::{json, Value};

pub const API: &str = "https://api.telegram.org";
/// A bot can upload a file of at most this many bytes.
pub const UPLOAD_LIMIT: u64 = 50 * 1024 * 1024;
/// A message's text is at most this many characters.
pub const TEXT_LIMIT: usize = 4096;
/// A video's own caption is at most this many characters.
pub const CAPTION_LIMIT: usize = 1024;

#[derive(Debug, Clone, Deserialize)]
pub struct User {
    pub id: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Chat {
    pub id: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Message {
    pub message_id: i64,
    pub from: Option<User>,
    pub chat: Chat,
    pub text: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Callback {
    pub id: String,
    pub from: User,
    pub message: Option<Message>,
    pub data: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Update {
    pub update_id: i64,
    pub message: Option<Message>,
    pub callback_query: Option<Callback>,
}

impl Update {
    /// Who sent it.
    pub fn sender(&self) -> Option<i64> {
        self.message.as_ref().and_then(|m| m.from.as_ref()).or(self.callback_query.as_ref().map(|c| &c.from)).map(|user| user.id)
    }
}

/// Telegram said no, or could not be reached.
#[derive(Debug)]
pub struct TgError {
    pub message: String,
    /// The HTTP status (or Telegram's error code), when it answered.
    pub code: Option<u16>,
    /// How many seconds Telegram asks to wait, when it says so (error 429).
    pub retry_after: Option<u64>,
}

impl TgError {
    fn local(message: String) -> Self {
        Self { message, code: None, retry_after: None }
    }

    /// Telegram refuses to "change" a message to what it already says: not a failure.
    pub fn is_not_modified(&self) -> bool {
        self.code == Some(400) && self.message.contains("not modified")
    }
}

impl std::fmt::Display for TgError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for TgError {}

/// One row of buttons is a list of (words, what comes back when it is pressed).
pub type Buttons = Vec<Vec<(String, String)>>;

pub fn keyboard(rows: &Buttons) -> Value {
    json!({ "inline_keyboard": rows.iter().map(|row| row.iter().map(|(text, data)| json!({"text": text, "callback_data": data})).collect::<Vec<_>>()).collect::<Vec<_>>() })
}

pub fn button(text: impl Into<String>, data: impl Into<String>) -> (String, String) {
    (text.into(), data.into())
}

/// Telegram counts characters, and refuses more than it allows: cut a text to fit.
pub fn fit(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(most.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// Telegram says "too many requests, wait a few seconds" when a lot is sent at once: wait as it asks (not longer than half a minute) and try
/// again, a few times. Any other answer is returned as it is.
fn patiently<T>(mut attempt: impl FnMut() -> std::result::Result<T, TgError>) -> std::result::Result<T, TgError> {
    let mut tries = 0;
    loop {
        match attempt() {
            Err(error) if error.code == Some(429) && tries < 3 => {
                tries += 1;
                std::thread::sleep(Duration::from_secs(error.retry_after.unwrap_or(1).min(30)));
            }
            other => return other,
        }
    }
}

#[derive(Clone)]
pub struct Telegram {
    base: String,
    token: String,
    quick: ureq::Agent,
}

impl Telegram {
    pub fn new(base: &str, token: &str) -> Self {
        Self { base: base.trim_end_matches('/').to_string(), token: token.to_string(), quick: ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15)).build() }
    }

    fn url(&self, method: &str) -> String {
        format!("{}/bot{}/{method}", self.base, self.token)
    }

    fn finish(&self, result: std::result::Result<ureq::Response, ureq::Error>) -> std::result::Result<Value, TgError> {
        let response = match result {
            Ok(response) => response,
            Err(ureq::Error::Status(code, response)) => {
                let said: Value = response.into_json().unwrap_or(Value::Null);
                return Err(TgError {
                    message: crate::log::redact(said["description"].as_str().unwrap_or("Telegram refused the request")),
                    code: Some(said["error_code"].as_u64().map_or(code, |c| c as u16)),
                    retry_after: said["parameters"]["retry_after"].as_u64(),
                });
            }
            Err(ureq::Error::Transport(error)) => {
                return Err(TgError::local(format!("could not reach Telegram ({})", crate::log::clean(error.kind()))))
            }
        };
        let said: Value = response.into_json().map_err(|_| TgError::local("Telegram sent something unreadable".into()))?;
        if said["ok"].as_bool() == Some(true) {
            Ok(said["result"].clone())
        } else {
            Err(TgError { message: crate::log::redact(said["description"].as_str().unwrap_or("Telegram refused the request")), code: said["error_code"].as_u64().map(|c| c as u16), retry_after: None })
        }
    }

    fn call(&self, method: &str, body: Value, timeout: Duration) -> std::result::Result<Value, TgError> {
        patiently(|| self.finish(self.quick.post(&self.url(method)).timeout(timeout).send_json(body.clone())))
    }

    /// Who the bot is (also proves that the token works).
    pub fn me(&self) -> std::result::Result<Value, TgError> {
        self.call("getMe", json!({}), Duration::from_secs(20))
    }

    /// New things sent to the bot, waiting up to `wait` seconds for one.
    pub fn updates(&self, after: i64, wait: u64) -> std::result::Result<Vec<Update>, TgError> {
        let result = self.call("getUpdates", json!({"offset": after, "timeout": wait, "allowed_updates": ["message", "callback_query"]}), Duration::from_secs(wait + 20))?;
        Ok(serde_json::from_value(result).unwrap_or_default())
    }

    pub fn send(&self, chat: i64, text: &str, buttons: Option<&Buttons>) -> std::result::Result<i64, TgError> {
        self.send_reply(chat, text, buttons, None)
    }

    pub fn send_reply(&self, chat: i64, text: &str, buttons: Option<&Buttons>, reply_to: Option<i64>) -> std::result::Result<i64, TgError> {
        let mut body = json!({"chat_id": chat, "text": fit(text, TEXT_LIMIT), "disable_web_page_preview": true});
        if let Some(buttons) = buttons {
            body["reply_markup"] = keyboard(buttons);
        }
        if let Some(reply_to) = reply_to {
            body["reply_to_message_id"] = json!(reply_to);
            body["allow_sending_without_reply"] = json!(true);
        }
        let sent = self.call("sendMessage", body, Duration::from_secs(30))?;
        Ok(sent["message_id"].as_i64().unwrap_or_default())
    }

    /// Changes a message's words (and its buttons: none when `buttons` is `None`). Telling it the same words again is not a failure.
    pub fn edit(&self, chat: i64, message: i64, text: &str, buttons: Option<&Buttons>) -> std::result::Result<(), TgError> {
        let mut body = json!({"chat_id": chat, "message_id": message, "text": fit(text, TEXT_LIMIT), "disable_web_page_preview": true});
        body["reply_markup"] = keyboard(&buttons.cloned().unwrap_or_default());
        match self.call("editMessageText", body, Duration::from_secs(30)) {
            Err(error) if error.is_not_modified() => Ok(()),
            other => other.map(|_| ()),
        }
    }

    pub fn answer(&self, callback: &str, text: &str) {
        let _ = self.call("answerCallbackQuery", json!({"callback_query_id": callback, "text": fit(text, 190)}), Duration::from_secs(15));
    }

    /// Sends a video file (at most [`UPLOAD_LIMIT`] bytes), streamed from disk. Returns the message's number.
    pub fn send_video(&self, chat: i64, file: &Path, caption: &str, width_height: Option<(u32, u32)>, seconds: Option<u32>) -> Result<i64> {
        let size = std::fs::metadata(file)?.len();
        if size > UPLOAD_LIMIT {
            return Err(anyhow!("that video is {} MB: more than Telegram takes from a bot", size / 1_000_000));
        }
        let boundary = format!("clipkit-autopilot-{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default());
        let mut head = String::new();
        let mut field = |name: &str, value: &str| {
            head.push_str(&format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"));
        };
        field("chat_id", &chat.to_string());
        field("caption", &fit(caption, CAPTION_LIMIT));
        field("supports_streaming", "true");
        if let Some((width, height)) = width_height {
            field("width", &width.to_string());
            field("height", &height.to_string());
        }
        if let Some(seconds) = seconds {
            field("duration", &seconds.to_string());
        }
        let name = file.file_name().map_or_else(|| "clip.mp4".to_string(), |name| name.to_string_lossy().replace(['"', '\r', '\n'], "_"));
        head.push_str(&format!("--{boundary}\r\nContent-Disposition: form-data; name=\"video\"; filename=\"{name}\"\r\nContent-Type: video/mp4\r\n\r\n"));
        let tail = format!("\r\n--{boundary}--\r\n");
        let length = head.len() as u64 + size + tail.len() as u64;
        let sent = patiently(|| {
            let io = |error: std::io::Error| TgError::local(format!("could not read the video ({error})"));
            let body: Box<dyn Read> = Box::new(Cursor::new(head.clone().into_bytes()).chain(std::fs::File::open(file).map_err(io)?).chain(Cursor::new(tail.clone().into_bytes())));
            let result = self
                .quick
                .post(&self.url("sendVideo"))
                .timeout(Duration::from_secs(600))
                .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
                .set("Content-Length", &length.to_string())
                .send(body);
            self.finish(result)
        })?;
        Ok(sent["message_id"].as_i64().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_is_cut_to_what_telegram_takes() {
        assert_eq!(fit("short", 10), "short");
        assert_eq!(fit("abcdefghij", 5), "abcd…");
        assert_eq!(fit("héllo wörld", 6).chars().count(), 6);
    }

    #[test]
    fn buttons_make_the_markup_telegram_wants() {
        let markup = keyboard(&vec![vec![button("Yes", "y"), button("No", "n")]]);
        assert_eq!(markup["inline_keyboard"][0][1]["callback_data"], "n");
    }
}
