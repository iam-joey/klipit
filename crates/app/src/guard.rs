//! What the screen may ask a shell to open.

use clipkit_engine::problem::{Code, Problem};
use url::Url;

/// A web address that may be opened in the browser: `https`, no spaces or control characters, no name and password in front of
/// the host. (Not `file:`, `ssh:`, `smb:` or an app's own scheme, which `open` would hand to the app that owns it.)
pub fn check_web_address(url: &str) -> Result<(), Problem> {
    let plain = url.len() <= 2048 && !url.chars().any(|c| c.is_control() || c.is_whitespace());
    let parsed = Url::parse(url).ok().filter(|parsed| {
        parsed.scheme() == "https" && parsed.host_str().is_some_and(|host| !host.is_empty()) && parsed.username().is_empty() && parsed.password().is_none()
    });
    match (plain, parsed) {
        (true, Some(_)) => Ok(()),
        _ => Err(Problem::new(Code::BadInput, "Only secure web addresses (https) can be opened.").detail(url.chars().take(200).collect::<String>())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_https_address_is_opened() {
        for good in ["https://console.deepgram.com/signup", "https://platform.openai.com/api-keys", "https://openrouter.ai/keys"] {
            assert!(check_web_address(good).is_ok(), "{good}");
        }
        for bad in [
            "http://example.com",
            "file:///Applications/Calculator.app",
            "ssh://evil.example",
            "smb://evil.example/share",
            "x-apple.systempreferences:com.apple.preference.security",
            "javascript:alert(1)",
            "https://user:pass@example.com/",
            "https://example.com/a b",
            "https://example.com/\n--help",
            "-a Calculator",
            "--args",
            "https://",
            "",
        ] {
            assert!(check_web_address(bad).is_err(), "{bad:?}");
        }
    }
}
