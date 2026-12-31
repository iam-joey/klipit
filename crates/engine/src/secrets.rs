//! The user's API keys.
//!
//! Clipkit never writes a key to its own plain files. A key lives in the Mac's Keychain (service `clipkit`, account = the service's id) on a Mac, in one
//! encrypted file in the data folder everywhere else ([`crate::vault`]), or in an environment variable the user has set, which is read first and is the way
//! a Docker container is given its keys:
//! - the one the service names (`DEEPGRAM_API_KEY`, ...);
//! - `CLIPKIT_<ACCOUNT>_API_KEY` (`CLIPKIT_ANTHROPIC_API_KEY`, `CLIPKIT_DEEPGRAM_API_KEY`);
//! - `CLIPKIT_SECRET_<ACCOUNT>` for any account, such as `CLIPKIT_SECRET_INSTAGRAM_APP_SECRET`
//!   (the account in capitals, every other character an underscore).
//!
//! `CLIPKIT_SECRET_STORE` says where saved keys go: `keychain` (a Mac's default), `file` (everywhere else's default; on a Mac too, to try it) or `env`
//! (nowhere: keys are only ever read from the environment, and saving one says so).

use std::process::Command;
use std::time::Duration;

use anyhow::Result;

use crate::paths;
use crate::problem::{Code, Problem};
use crate::process::run;

const KEYCHAIN_SERVICE: &str = "clipkit";
const KEYCHAIN_TOOL: &str = "/usr/bin/security";
const TIMEOUT: Duration = Duration::from_secs(10);

/// Where saved keys are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Store {
    Keychain,
    File,
    EnvOnly,
}

/// The store for a request (`CLIPKIT_SECRET_STORE`) on a Mac or not. The Keychain is only there on a Mac.
pub fn choose(requested: Option<&str>, is_mac: bool) -> Store {
    match requested.map(|name| name.trim().to_ascii_lowercase()).as_deref() {
        Some("env") => Store::EnvOnly,
        Some("file") => Store::File,
        _ if is_mac => Store::Keychain,
        _ => Store::File,
    }
}

/// The accounts a person's own login keeps (Instagram's tokens and Meta app). In the cloud these are the only keys that are saved; every other key (AI,
/// speech) is the operator's and comes from the environment.
fn is_per_user(account: &str) -> bool {
    account.starts_with("instagram-")
}

/// In the cloud: no Keychain (the machine's is the operator's, not a person's), saved keys go to the encrypted file of the person's home.
pub fn store() -> Store {
    if crate::mode::is_cloud() {
        return match std::env::var("CLIPKIT_SECRET_STORE").ok().as_deref().map(|name| name.trim().to_ascii_lowercase()).as_deref() {
            Some("env") => Store::EnvOnly,
            _ => Store::File,
        };
    }
    choose(std::env::var("CLIPKIT_SECRET_STORE").ok().as_deref(), cfg!(target_os = "macos"))
}

/// The Keychain service every key is kept under: `clipkit`, or what `CLIPKIT_KEYCHAIN_SERVICE` says, so that tests never
/// touch the keys a person has really saved.
pub fn service() -> String {
    std::env::var("CLIPKIT_KEYCHAIN_SERVICE")
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| KEYCHAIN_SERVICE.to_string())
}

/// `account` as it is written in an environment variable's name: in capitals, every other character an underscore.
fn variable_part(account: &str) -> String {
    account.chars().map(|letter| if letter.is_ascii_alphanumeric() { letter.to_ascii_uppercase() } else { '_' }).collect()
}

/// The environment variables a key for `account` may be given in, besides the one the service itself names.
pub fn variables_for(account: &str) -> [String; 2] {
    let part = variable_part(account);
    [format!("CLIPKIT_{part}_API_KEY"), format!("CLIPKIT_SECRET_{part}")]
}

fn from_environment(account: &str, env: Option<&str>) -> Option<String> {
    let [api_key, secret] = variables_for(account);
    env.map(str::to_string)
        .into_iter()
        .chain([api_key, secret])
        .find_map(|name| std::env::var(name).ok().map(|key| key.trim().to_string()).filter(|key| !key.is_empty()))
}

fn vault_passphrase() -> Option<String> {
    std::env::var("CLIPKIT_SECRETS_PASSPHRASE").ok().filter(|text| !text.is_empty())
}

fn with_vault<T>(work: impl FnOnce(&crate::vault::Vault) -> T) -> T {
    let passphrase = vault_passphrase();
    work(&crate::vault::Vault { dir: &paths::home(), passphrase: passphrase.as_deref() })
}

/// The key for `account`: from the environment (see above; `env` is the variable the service names) when one is set there, otherwise from where
/// keys are saved.
pub fn find(account: &str, env: Option<&str>) -> Option<String> {
    find_in(&service(), account, env)
}

/// Like [`find`], for the keys of a program that keeps its own (the autopilot's service is not the engine's).
pub fn find_in(service: &str, account: &str, env: Option<&str>) -> Option<String> {
    from_environment(account, env).or_else(|| find_saved(service, account))
}

fn find_saved(service: &str, account: &str) -> Option<String> {
    // Cloud: only the environment gives the AI and speech keys, whatever might be in a file.
    if crate::mode::is_cloud() && !is_per_user(account) {
        return None;
    }
    match store() {
        Store::EnvOnly => None,
        Store::File => with_vault(|vault| vault.get(service, account)),
        Store::Keychain => {
            let mut lookup = Command::new(KEYCHAIN_TOOL);
            lookup.args(["find-generic-password", "-s", service, "-a", account, "-w"]);
            run(&mut lookup, None, TIMEOUT)
                .ok()
                .filter(|out| out.success)
                .map(|out| out.stdout.trim().to_string())
                .filter(|key| !key.is_empty())
        }
    }
}

/// The names a person's keys are commonly kept under in the environment, besides the ones Clipkit's own services name.
const COMMON_KEY_VARIABLES: [&str; 6] = [
    "OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "DEEPSEEK_API_KEY",
    "OPENROUTER_API_KEY",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
];

/// Takes every environment variable that can hold one of the person's keys out of what a program Clipkit starts inherits.
/// yt-dlp, ffmpeg, Node and the thinking models' own programs never need a key from Clipkit's side, and a transcript or a
/// page that talks one of them into printing its environment must find nothing. The download proxy's setting goes too: it
/// holds a password, and yt-dlp is handed the one address it needs by [`crate::intake::route`].
pub fn scrub(command: &mut Command) {
    let names = COMMON_KEY_VARIABLES
        .iter()
        .map(|name| name.to_string())
        .chain(crate::model::KEYED.iter().flat_map(|account| variables_for(account)))
        .chain(
            crate::speech::services::CATALOGUE
                .iter()
                .flat_map(|spec| [spec.key_env.to_string()].into_iter().chain(variables_for(spec.id))),
        )
        .chain(
            crate::model::api::configured()
                .into_iter()
                .filter_map(|provider| provider.key_env),
        );
    for name in names {
        command.env_remove(name);
    }
    command.env_remove(crate::intake::route::PROXY);
}

/// `text` (a program's complaint) with `key` taken out of it, so that a key never gets into a message shown or logged.
pub fn redact(text: &str, key: &str) -> String {
    if key.is_empty() {
        text.to_string()
    } else {
        text.replace(key, "***")
    }
}

/// Saves `key` for `account`, in place of any earlier one.
pub fn save(account: &str, key: &str) -> Result<()> {
    save_in(&service(), account, key)
}

/// Like [`save`], under `service`.
pub fn save_in(service: &str, account: &str, key: &str) -> Result<()> {
    if crate::mode::is_cloud() && !is_per_user(account) {
        return Err(Problem::new(Code::BadInput, "Keys are set up by the operator of Clipkit Cloud, not saved here.").into());
    }
    let key = key.trim();
    if key.is_empty()
        || key.chars().any(|letter| {
            letter.is_whitespace() || letter == '"' || letter == '\'' || letter == '\\'
        })
    {
        return Err(
            Problem::new(Code::BadInput, "That does not look like an API key.")
                .fix("Copy the key again, with no spaces or quotes around it.")
                .into(),
        );
    }
    match store() {
        Store::EnvOnly => Err(Problem::new(Code::Unexpected, "Keys are given to this program through its environment, not saved by it.")
            .fix(format!("Set {} (or {}) and start it again.", variables_for(account)[0], variables_for(account)[1]))
            .into()),
        Store::File => with_vault(|vault| vault.set(service, account, key)).map_err(|error| {
            Problem::new(Code::Unexpected, "The key could not be saved.").detail(redact(&format!("{error:#}"), key)).into()
        }),
        Store::Keychain => {
            // The key is typed into the Keychain tool, not passed on its command
            // line, where other programs on the Mac could see it.
            let mut command = Command::new(KEYCHAIN_TOOL);
            command.arg("-i");
            let typed = format!("add-generic-password -U -s {service} -a {account} -w {key}\n");
            let out = run(&mut command, Some(&typed), TIMEOUT)?;
            if !out.success || find_saved(service, account).as_deref() != Some(key) {
                return Err(
                    Problem::new(Code::Unexpected, "The Mac's Keychain did not save the key.")
                        .detail(redact(out.last_error_line(), key))
                        .into(),
                );
            }
            Ok(())
        }
    }
}

/// Removes the key for `account` from where keys are saved. Says whether there was one.
pub fn remove(account: &str) -> Result<bool> {
    remove_in(&service(), account)
}

/// Like [`remove`], under `service`.
pub fn remove_in(service: &str, account: &str) -> Result<bool> {
    if crate::mode::is_cloud() && !is_per_user(account) {
        return Ok(false);
    }
    match store() {
        Store::EnvOnly => Ok(false),
        Store::File => with_vault(|vault| vault.remove(service, account)),
        Store::Keychain => {
            let mut command = Command::new(KEYCHAIN_TOOL);
            command.args(["delete-generic-password", "-s", service, "-a", account]);
            Ok(run(&mut command, None, TIMEOUT)?.success)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_taken_out_of_a_message() {
        assert_eq!(
            redact(
                "security: bad option -w sk-secret-123 here",
                "sk-secret-123"
            ),
            "security: bad option -w *** here"
        );
        assert_eq!(redact("nothing here", "sk-secret-123"), "nothing here");
        assert_eq!(redact("keep", ""), "keep");
    }

    #[test]
    fn keys_are_saved_in_the_keychain_on_a_mac_and_in_a_file_elsewhere_unless_told() {
        assert_eq!(choose(None, true), Store::Keychain);
        assert_eq!(choose(Some("keychain"), true), Store::Keychain);
        assert_eq!(choose(Some("file"), true), Store::File);
        assert_eq!(choose(Some("env"), true), Store::EnvOnly);
        assert_eq!(choose(None, false), Store::File);
        assert_eq!(choose(Some("keychain"), false), Store::File, "there is no Keychain to ask");
        assert_eq!(choose(Some("env"), false), Store::EnvOnly);
        assert_eq!(choose(Some("nonsense"), false), Store::File);
    }

    #[test]
    fn a_key_can_be_given_in_the_environment_under_three_names() {
        assert_eq!(variables_for("anthropic"), ["CLIPKIT_ANTHROPIC_API_KEY", "CLIPKIT_SECRET_ANTHROPIC"]);
        assert_eq!(variables_for("instagram-page-178"), ["CLIPKIT_INSTAGRAM_PAGE_178_API_KEY", "CLIPKIT_SECRET_INSTAGRAM_PAGE_178"]);
        crate::process::with_home("secrets-env", || {
            std::env::set_var("CLIPKIT_SECRET_STORE", "env");
            std::env::set_var("CLIPKIT_ANTHROPIC_API_KEY", " sk-env-1 ");
            std::env::set_var("CLIPKIT_SECRET_INSTAGRAM_APP_SECRET", "meta-2");
            std::env::set_var("CLIPKIT_TEST_OWN_NAME", "own-3");
            assert_eq!(find("anthropic", None).as_deref(), Some("sk-env-1"));
            assert_eq!(find("instagram-app-secret", None).as_deref(), Some("meta-2"));
            assert_eq!(find("nobody", Some("CLIPKIT_TEST_OWN_NAME")).as_deref(), Some("own-3"));
            assert_eq!(find("nobody", None), None);
            assert!(save("nobody", "sk-new").is_err(), "an environment-only store saves nothing");
            assert!(!remove("nobody").unwrap());
            for name in ["CLIPKIT_SECRET_STORE", "CLIPKIT_ANTHROPIC_API_KEY", "CLIPKIT_SECRET_INSTAGRAM_APP_SECRET", "CLIPKIT_TEST_OWN_NAME"] {
                std::env::remove_var(name);
            }
        });
    }

    #[test]
    fn with_the_file_store_a_saved_key_is_found_again_and_the_environment_wins() {
        crate::process::with_home("secrets-file", || {
            std::env::set_var("CLIPKIT_SECRET_STORE", "file");
            assert_eq!(find("deepgram", None), None);
            save("deepgram", "dg-saved").unwrap();
            assert_eq!(find("deepgram", None).as_deref(), Some("dg-saved"));
            assert!(save("deepgram", "has a space").is_err());
            std::env::set_var("CLIPKIT_DEEPGRAM_API_KEY", "dg-from-env");
            assert_eq!(find("deepgram", None).as_deref(), Some("dg-from-env"));
            std::env::remove_var("CLIPKIT_DEEPGRAM_API_KEY");
            assert_eq!(find("deepgram", None).as_deref(), Some("dg-saved"));
            // Another service's keys are apart (the autopilot keeps its own).
            save_in("clipkit-autopilot", "deepgram", "dg-other").unwrap();
            assert_eq!(find("deepgram", None).as_deref(), Some("dg-saved"));
            assert_eq!(find_in("clipkit-autopilot", "deepgram", None).as_deref(), Some("dg-other"));
            assert!(remove("deepgram").unwrap());
            assert_eq!(find("deepgram", None), None);
            std::env::remove_var("CLIPKIT_SECRET_STORE");
        });
    }

    #[test]
    fn in_the_cloud_ai_and_speech_keys_come_only_from_the_environment_and_instagram_tokens_stay_per_person() {
        crate::process::with_home("secrets-cloud", || {
            // Saved the local way first, as an earlier self-hosted run might have left it.
            std::env::set_var("CLIPKIT_SECRET_STORE", "file");
            save("deepgram", "dg-saved").unwrap();
            std::env::set_var("CLIPKIT_MODE", "cloud");
            std::env::set_var("CLIPKIT_SECRETS_PASSPHRASE", "a passphrase for the test");
            // On a Mac the Keychain is never the store in the cloud, whatever is asked.
            std::env::remove_var("CLIPKIT_SECRET_STORE");
            assert_eq!(store(), Store::File);
            std::env::set_var("CLIPKIT_SECRET_STORE", "keychain");
            assert_eq!(store(), Store::File);
            std::env::set_var("CLIPKIT_SECRET_STORE", "env");
            assert_eq!(store(), Store::EnvOnly);
            std::env::remove_var("CLIPKIT_SECRET_STORE");

            assert_eq!(find("deepgram", None), None, "a saved file is not read");
            std::env::set_var("CLIPKIT_DEEPGRAM_API_KEY", "dg-operator");
            assert_eq!(find("deepgram", None).as_deref(), Some("dg-operator"));
            std::env::remove_var("CLIPKIT_DEEPGRAM_API_KEY");
            assert!(save("deepgram", "dg-user").is_err());
            assert!(!remove("deepgram").unwrap());

            save("instagram-page-178", "page-token").unwrap();
            assert_eq!(find("instagram-page-178", None).as_deref(), Some("page-token"));
            assert!(remove("instagram-page-178").unwrap());
            std::env::remove_var("CLIPKIT_SECRETS_PASSPHRASE");
        });
    }

    #[test]
    fn programs_that_are_started_do_not_inherit_the_keys_in_the_environment() {
        crate::process::with_home("secrets-scrub", || {
            std::fs::write(crate::paths::home().join("providers.json"), r#"[{"id":"mine","label":"Mine","base_url":"https://x.example/v1","model":"m","key_env":"MY_OWN_SERVICE_KEY"}]"#).unwrap();
            for name in ["DEEPGRAM_API_KEY", "OPENAI_API_KEY", "MY_OWN_SERVICE_KEY"] {
                std::env::set_var(name, "super-secret-value");
            }
            std::env::set_var("NOT_A_KEY_AT_ALL", "plain-value");
            let mut command = Command::new("/usr/bin/env");
            scrub(&mut command);
            let seen = crate::process::run(&mut command, None, Duration::from_secs(10))
                .unwrap()
                .stdout;
            for name in ["DEEPGRAM_API_KEY", "OPENAI_API_KEY", "MY_OWN_SERVICE_KEY"] {
                assert!(
                    !seen.contains(name) && !seen.contains("super-secret-value"),
                    "{name} reached the program: {seen}"
                );
                std::env::remove_var(name);
            }
            assert!(
                seen.contains("NOT_A_KEY_AT_ALL"),
                "other variables are left alone"
            );
            std::env::remove_var("NOT_A_KEY_AT_ALL");
        });
    }
}
