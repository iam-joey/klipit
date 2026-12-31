//! Takes secrets out of a line of text before it is written to the log or shown in "Copy recent logs".
//!
//! The rule is: anything that could let someone else use the person's accounts must not survive. That is API keys, tokens,
//! Keychain values, `Authorization` headers, cookies, passwords, and the query part of a web address (where services put
//! keys and signatures). Callers also never pass in transcripts or prompts; this is the safety net, not the plan.

use std::borrow::Cow;
use std::sync::OnceLock;

use regex::{Captures, Regex};

const GONE: &str = "[redacted]";

fn rules() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    RULES.get_or_init(Rules::new)
}

struct Rules {
    url: Regex,
    cookie: Regex,
    authorization: Regex,
    bearer: Regex,
    json_secret: Regex,
    named_secret: Regex,
    shaped_key: Regex,
}

impl Rules {
    fn new() -> Self {
        let words = "api[_-]?key|apikey|access[_-]?token|refresh[_-]?token|auth[_-]?token|id[_-]?token|token|secret|client[_-]?secret|password|passwd|key|signature|sig|credential|session";
        Self {
            // scheme://[user:pass@]host[:port]/path[?query][#fragment]
            url: Regex::new(r#"(?i)\b([a-z][a-z0-9+.-]*://)([^\s/?#"'<>\\]*)([^\s?#"'<>\\]*)(\?[^\s"'<>\\]*)?(#[^\s"'<>\\]*)?"#)
                .expect("url rule"),
            cookie: Regex::new(r"(?i)\b(set-cookie|cookie)\s*[:=]\s*[^\r\n]*").expect("cookie rule"),
            authorization: Regex::new(
                r#"(?i)\b(proxy-)?authorization["']?\s*[:=]\s*["']?(?:(?:bearer|token|basic|digest)\s+)?[^\s"',;]+"#,
            )
            .expect("authorization rule"),
            bearer: Regex::new(r"(?i)\bbearer\s+[A-Za-z0-9._~+/=-]{6,}").expect("bearer rule"),
            json_secret: Regex::new(&format!(r#"(?i)("(?:{words})"\s*:\s*)"[^"]*""#)).expect("json rule"),
            // key=value, token: value, --api-key value is covered by the first two forms below.
            named_secret: Regex::new(&format!(r#"(?i)\b((?:{words})["']?\s*[=:]\s*["']?)[^\s&"',;]+"#))
                .expect("named secret rule"),
            // Things that look like a key wherever they appear: sk-..., Groq, GitHub, Google, Slack, JWT, a Deepgram token (40 hex).
            shaped_key: Regex::new(
                r"\b(?:sk-[A-Za-z0-9_-]{8,}|gsk_[A-Za-z0-9]{8,}|(?:ghp|gho|ghs|ghu|github_pat)_[A-Za-z0-9_]{16,}|AIza[0-9A-Za-z_-]{30,}|xox[abprs]-[A-Za-z0-9-]{10,}|eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]*|[0-9a-fA-F]{40,})\b",
            )
            .expect("shaped key rule"),
        }
    }
}

/// `text` with every secret in it replaced by `[redacted]`, and every web address cut down to its scheme, host and path.
pub fn redact(text: &str) -> String {
    let rules = rules();
    // The addresses go first: that takes the query (and any user:password@) out before the other rules look for words.
    let text = rules.url.replace_all(text, |found: &Captures| {
        let authority = &found[2];
        let host = authority.rsplit('@').next().unwrap_or(authority);
        let cut = found.get(4).is_some() || found.get(5).is_some() || host.len() != authority.len();
        format!(
            "{}{host}{}{}",
            &found[1],
            &found[3],
            if cut { "?[query removed]" } else { "" }
        )
    });
    let text = rules
        .cookie
        .replace_all(&text, |found: &Captures| format!("{}: {GONE}", &found[1]));
    let text = rules.authorization.replace_all(&text, |found: &Captures| {
        format!(
            "{}Authorization: {GONE}",
            found.get(1).map_or("", |m| m.as_str())
        )
    });
    let text = rules.bearer.replace_all(&text, format!("Bearer {GONE}"));
    let text = rules
        .json_secret
        .replace_all(&text, format!("${{1}}\"{GONE}\""));
    let text = rules
        .named_secret
        .replace_all(&text, format!("${{1}}{GONE}"));
    let text = rules.shaped_key.replace_all(&text, GONE);
    match text {
        Cow::Borrowed(same) => same.to_string(),
        Cow::Owned(changed) => changed,
    }
}

/// `text` cut to at most `most` characters, with `…` where it was cut.
pub fn shorten(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// A command line argument for the log: redacted and cut short.
pub fn arg_for_log(arg: &str) -> String {
    shorten(&redact(arg), 160)
}

/// The host of a web address, and nothing else of it. For "downloading from <host>".
pub fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    authority.rsplit('@').next().unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_that_look_like_keys_are_taken_out_wherever_they_are() {
        for secret in [
            "sk-proj-abcdefghijklmnop1234",
            "sk-ant-api03-AbCdEfGhIjKlMnOp",
            "ghp_abcdefghijklmnopqrstuvwxyz0123456789",
            "AIzaSyA-abcdefghijklmnopqrstuvwxyz01234",
            "d3adbeef00112233445566778899aabbccddeeff", // a Deepgram key is 40 hex
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abcDEF123",
        ] {
            let line = redact(&format!("the key {secret} was refused"));
            assert!(!line.contains(secret), "{line}");
            assert!(
                line.contains(GONE) && line.starts_with("the key "),
                "{line}"
            );
        }
    }

    #[test]
    fn authorization_headers_tokens_and_cookies_are_taken_out() {
        for (text, secret) in [
            ("Authorization: Bearer abc123def456ghi", "abc123def456ghi"),
            (
                "authorization: Token abcdefghijklmnopqrstuvwxyz",
                "abcdefghijklmnopqrstuvwxyz",
            ),
            (
                "request failed (Authorization=Basic dXNlcjpwYXNz)",
                "dXNlcjpwYXNz",
            ),
            ("sent Bearer eyJabc.def-ghi_jkl then", "eyJabc.def-ghi_jkl"),
            ("Cookie: session=abc; theme=dark", "session=abc"),
            ("Set-Cookie: id=998877; HttpOnly", "998877"),
            (
                r#"{"api_key":"hunter2hunter2","model":"m"}"#,
                "hunter2hunter2",
            ),
            (
                r#"{"Authorization": "Token zzzzzzzzzzzzzz"}"#,
                "zzzzzzzzzzzzzz",
            ),
            ("--api-key=supersecretvalue next", "supersecretvalue"),
            ("password: correct-horse", "correct-horse"),
            ("DEEPGRAM token=abc.def.ghi&x=1", "abc.def.ghi"),
        ] {
            let line = redact(text);
            assert!(!line.contains(secret), "{text} -> {line}");
            assert!(line.contains(GONE), "{text} -> {line}");
        }
    }

    #[test]
    fn a_web_address_keeps_its_scheme_host_and_path_and_loses_the_rest() {
        assert_eq!(
            redact("fetching https://api.deepgram.com/v1/listen?model=nova-2&key=abc123#frag now"),
            "fetching https://api.deepgram.com/v1/listen?[query removed] now"
        );
        assert_eq!(
            redact("from https://user:pw@example.com:8443/a/b.mp4 ok"),
            "from https://example.com:8443/a/b.mp4?[query removed] ok"
        );
        assert_eq!(redact("https://youtu.be/xyz"), "https://youtu.be/xyz");
        assert_eq!(
            redact(r#"GET "http://localhost:1234/v1/chat?token=abc" failed"#),
            r#"GET "http://localhost:1234/v1/chat?[query removed]" failed"#
        );
    }

    #[test]
    fn ordinary_log_text_is_left_alone() {
        for text in [
            "phase 4 finished in 12.3 s: 5 clips picked, podcast video, 3 model calls",
            "model call provider=claude model=sonnet tokens=1200 input_tokens=900 secs=4.1",
            "ffmpeg exited with code 0 after 1.2 s",
            "job{id=3 kind=\"find\" video=\"youtube-abc123\"}: started",
            "stalled for 30 seconds; retry 2 of 3",
        ] {
            assert_eq!(redact(text), text);
        }
    }

    #[test]
    fn arguments_are_cut_short_and_redacted_and_a_host_is_just_a_host() {
        assert_eq!(
            arg_for_log("https://x.example/a?token=1"),
            "https://x.example/a?[query removed]"
        );
        assert!(arg_for_log(&"a ".repeat(500)).chars().count() <= 161);
        assert_eq!(
            host_of("https://user:pw@cdn.example.com:81/a/b?c=d"),
            "cdn.example.com:81"
        );
        assert_eq!(host_of("not a url"), "not a url");
    }
}
