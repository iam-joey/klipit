//! What a step takes out of its own environment before it starts anything, so that no program it runs (ffmpeg, ffprobe,
//! yt-dlp, Node) can see a key it has no use for. The glue in `deploy/modal/runner.py` already hands a step only what it
//! needs; this holds for a step started any other way.

use clipkit_engine::broll;

use crate::Step;

/// The bucket's, the API's and the cloud account's: no step keeps them. The grant is made before this is asked.
const NEVER: [&str; 6] = ["CLIPKIT_S3_", "CLIPKIT_STORAGE", "CLIPKIT_STEP_STORE", "CLIPKIT_CALLBACK", "MODAL_", "AWS_"];
const SECRET_WORDS: [&str; 6] = ["KEY", "SECRET", "TOKEN", "PASSWORD", "PASSPHRASE", "CREDENTIAL"];
/// Named like secrets, and only say where the engine would look.
const NOT_SECRET: [&str; 2] = ["CLIPKIT_SECRET_STORE", "CLIPKIT_KEYCHAIN_SERVICE"];

/// Whether `step` has no business holding the variable `name`. Only `transcript`, `pick`, `clean`, `aiedit`, `broll`, `hooks`,
/// `script`, `say`, `voice` and `pictures` keep the speech and AI keys, only `broll` those of the stock video services, and only
/// `pictures` that of the picture service.
pub fn unwanted(step: Step, name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    if NEVER.iter().any(|start| name.starts_with(start)) || name.starts_with("R2_") {
        return true;
    }
    // A proxy's address holds its password: only the steps that ask a video site keep it.
    if name.contains("PROXY") {
        return !matches!(step, Step::Fetch | Step::Probe | Step::Render);
    }
    if name == broll::PEXELS_KEY || name == broll::PIXABAY_KEY {
        return !matches!(step, Step::Broll);
    }
    // The key of the picture service is for the step that draws alone.
    if name == "CLIPKIT_FAL_KEY" || name == "FAL_KEY" {
        return !matches!(step, Step::Pictures);
    }
    if matches!(step, Step::Transcript | Step::Pick | Step::Clean | Step::AiEdit | Step::Broll | Step::Hooks | Step::Script | Step::Say | Step::Voice | Step::Pictures) {
        return false;
    }
    !NOT_SECRET.contains(&name.as_str()) && SECRET_WORDS.iter().any(|word| name.contains(word))
}

/// All that a program a step starts (ffmpeg, ffprobe, yt-dlp, Node) inherits, in every step: where things are and nothing
/// else. So an ffmpeg that reads the job's sound in `transcript` or `pick` has none of the keys those steps hold. What one
/// program needs besides (yt-dlp's proxy) is set on its own command.
pub const PASSED_ON: &[&str] = &["PATH", "HOME", "TMPDIR", "LANG", "LC_ALL", "LC_CTYPE", "SSL_CERT_FILE", "SSL_CERT_DIR"];

/// Takes them out. Call before any thread is started.
pub fn scrub(step: Step) {
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(|name| unwanted(step, name)) {
            std::env::remove_var(name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_steps_that_call_a_model_keep_its_keys() {
        for step in [Step::Fetch, Step::Render, Step::Finish, Step::Probe, Step::Cache, Step::Spent, Step::Sweep] {
            for name in ["CLIPKIT_DEEPGRAM_API_KEY", "OPENROUTER_API_KEY", "CLIPKIT_SECRET_X", "GITHUB_TOKEN"] {
                assert!(unwanted(step, name), "{step:?} {name}");
            }
            assert!(!unwanted(step, "CLIPKIT_SECRET_STORE") && !unwanted(step, "PATH") && !unwanted(step, "CLIPKIT_FFMPEG"));
        }
        for step in [Step::Pick, Step::Clean, Step::AiEdit, Step::Broll, Step::Hooks] {
            assert!(!unwanted(step, "CLIPKIT_OPENROUTER_API_KEY"));
        }
        for name in ["CLIPKIT_FAL_KEY", "FAL_KEY"] {
            assert!(!unwanted(Step::Pictures, name));
            for step in [Step::Script, Step::Say, Step::Speak, Step::Voice, Step::Render, Step::Pick, Step::Broll] {
                assert!(unwanted(step, name), "{step:?} {name}");
            }
        }
        for step in [Step::Script, Step::Say, Step::Voice, Step::Pictures] {
            assert!(!unwanted(step, "CLIPKIT_OPENROUTER_API_KEY"), "{step:?}");
        }
        assert!(unwanted(Step::Speak, "CLIPKIT_OPENROUTER_API_KEY"));
        for name in [broll::PEXELS_KEY, broll::PIXABAY_KEY] {
            assert!(!unwanted(Step::Broll, name));
            for step in [Step::Transcript, Step::Pick, Step::Clean, Step::AiEdit, Step::Render] {
                assert!(unwanted(step, name), "{step:?} {name}");
            }
        }
        for step in [Step::Fetch, Step::Probe, Step::Render] {
            assert!(!unwanted(step, "CLIPKIT_YTDLP_PROXY"), "{step:?}");
        }
        for step in [Step::Transcript, Step::Pick, Step::Finish] {
            assert!(unwanted(step, "CLIPKIT_YTDLP_PROXY"), "{step:?}");
        }
        for step in [Step::Fetch, Step::Transcript, Step::Pick, Step::Render, Step::Finish] {
            for name in ["CLIPKIT_S3_SECRET_ACCESS_KEY", "CLIPKIT_S3_ENDPOINT", "CLIPKIT_STORAGE", "CLIPKIT_CALLBACK_SECRET", "MODAL_START_TOKEN", "AWS_ACCESS_KEY_ID"] {
                assert!(unwanted(step, name), "{step:?} {name}");
            }
        }
    }
}
