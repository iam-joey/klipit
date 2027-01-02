//! The user's own `claude` program, run once for a whole chat and kept running: messages go in on its standard input as
//! stream-json lines and its events come out the same way, so that a follow-up costs no start-up.
//!
//! Nothing here touches a login: the program is started as the person's own, which finds its own sign-in. The command
//! line makes it a chat editor and nothing else: no built-in tools at all (`--tools ""`), the person's settings, hooks,
//! skills, plugins and other servers left out, and only the one tool server it is told about, whose tools are the only
//! ones it may call.
//!
//! The tool server's secret never goes on the command line (any program of this user can read that with `ps`): the
//! server's address and secret are written to a file that only this user can read, the file's path is what the program is
//! given, and the file is removed as soon as the program has connected.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use anyhow::Result;
use serde::Serialize;
use serde_json::{json, Value};

use super::mcp::SERVER_NAME;
use crate::model::claude::ClaudeCode;
use crate::model::ModelProvider;
use crate::paths;
use crate::problem::{Code, Problem};
use crate::process::{find_binary, run};

/// The most one reply of the model may be, in tokens: a turn is a few short sentences and tool calls.
pub const MOST_OUTPUT_TOKENS: u32 = 1500;
/// The flags the chat needs. A version of the program that does not list them in `--help` is too old for it.
const NEEDED_FLAGS: [&str; 8] = [
    "--tools",
    "--allowedTools",
    "--permission-mode",
    "--strict-mcp-config",
    "--setting-sources",
    "--include-partial-messages",
    "--system-prompt",
    "--max-budget-usd",
];

/// How the program is to start.
pub struct Launch<'a> {
    pub model: &'a str,
    /// What `--mcp-config` is given: the file that holds the tool server and its secret (see [`write_config`]).
    pub config: &'a Path,
    /// Where it runs: an empty folder of ours, so that it finds no project files of anyone's.
    pub workdir: &'a Path,
    pub system: &'a str,
    pub session: Session,
    /// The most it may spend (an estimate in dollars: a plan's usage is not billed, but this is a runaway stop).
    pub budget: f64,
}

pub enum Session {
    /// A new conversation with this id.
    New(String),
    /// Carry on one the program still has.
    Resume(String),
}

pub struct Claude {
    config: PathBuf,
    child: Child,
    stdin: ChildStdin,
    events: Receiver<Value>,
    errors: Arc<Mutex<String>>,
}

/// The tools of the tool server, as the program names them.
pub fn allowed_tools() -> String {
    format!("mcp__{SERVER_NAME}__*")
}

/// The program, when it is installed.
pub fn find() -> Result<PathBuf> {
    find_binary("claude").ok_or_else(|| {
        Problem::new(
            Code::NotInstalled,
            "Claude Code is not installed on this Mac.",
        )
        .fix("Install it from claude.com/claude-code and sign in once with `claude`.")
        .into()
    })
}

/// The command for a chat. Separate from starting it, so that a test can look at it.
pub fn command(path: &Path, launch: &Launch) -> Command {
    let mut command = Command::new(path);
    command
        .current_dir(launch.workdir)
        .args([
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
        ])
        .arg("--include-partial-messages")
        .args(["--model", launch.model])
        .arg("--mcp-config")
        .arg(launch.config)
        // Only our server. The person's other servers are not ours to use, and what the clip's words say must not reach them.
        .arg("--strict-mcp-config")
        // No built-in tools at all: no shell, no files, no web. Only the tool server's tools are allowed, and anything else
        // is refused without asking.
        .args(["--tools", ""])
        .args(["--allowedTools", &allowed_tools()])
        .args(["--permission-mode", "dontAsk"])
        .args(["--setting-sources", ""])
        .arg("--disable-slash-commands")
        .args(["--system-prompt", launch.system])
        .args(["--max-budget-usd", &launch.budget.to_string()])
        // A reply is short; a model that runs on is stopped by the program at this many tokens.
        .env(
            "CLAUDE_CODE_MAX_OUTPUT_TOKENS",
            MOST_OUTPUT_TOKENS.to_string(),
        )
        // The plan that is signed in is used, never a key that happens to be set in the environment.
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("ANTHROPIC_AUTH_TOKEN")
        // Nor is the download proxy's password anything of its business.
        .env_remove(crate::intake::route::PROXY)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match &launch.session {
        Session::New(id) => command.args(["--session-id", id]),
        Session::Resume(id) => command.args(["--resume", id]),
    };
    command
}

impl Claude {
    pub fn start(path: &Path, launch: &Launch) -> Result<Self> {
        std::fs::create_dir_all(launch.workdir)?;
        let mut child = command(path, launch).spawn().map_err(|error| {
            Problem::new(Code::Unexpected, "Claude Code could not be started.")
                .detail(error.to_string())
        })?;
        let stdin = child.stdin.take().expect("stdin was piped");
        let stdout = child.stdout.take().expect("stdout was piped");
        let stderr = child.stderr.take().expect("stderr was piped");
        let (send, events) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(event) = serde_json::from_str::<Value>(&line) {
                    if send.send(event).is_err() {
                        break;
                    }
                }
            }
        });
        let errors = Arc::new(Mutex::new(String::new()));
        let seen = errors.clone();
        thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let mut seen = seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                if seen.len() < 4000 {
                    seen.push_str(&line);
                    seen.push('\n');
                }
            }
        });
        Ok(Self {
            config: launch.config.to_path_buf(),
            child,
            stdin,
            events,
            errors,
        })
    }

    /// Hands the program one message of the person's.
    pub fn send(&mut self, text: &str) -> Result<()> {
        let message = json!({
            "type": "user",
            "session_id": "",
            "message": {"role": "user", "content": text},
            "parent_tool_use_id": null
        });
        writeln!(self.stdin, "{message}")?;
        self.stdin.flush()?;
        Ok(())
    }

    /// The next event, `None` when none came in time or the program has ended.
    pub fn next(&self, wait: Duration) -> Option<Value> {
        self.events.recv_timeout(wait).ok()
    }

    /// Whether the program has ended (it does when it cannot go on: not signed in, a bad flag).
    pub fn ended(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }

    /// What it wrote on its error output, for a message when it ended early.
    pub fn complaint(&self) -> String {
        self.errors
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .trim()
            .to_string()
    }

    /// Removes the file with the tool server's secret: the program has read it by the time it says it has started.
    pub fn forget_config(&self) {
        let _ = std::fs::remove_file(&self.config);
    }

    pub fn stop(mut self) {
        self.end();
    }

    fn end(&mut self) {
        self.forget_config();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Claude {
    fn drop(&mut self) {
        self.end();
    }
}

/// Writes the tool server's address and secret to a file in `folder` that only this user can read, and says where it is.
pub fn write_config(folder: &Path, config: &Value) -> Result<PathBuf> {
    use std::os::unix::fs::OpenOptionsExt;
    let folder = paths::private_dir(folder)?;
    let file = folder.join(format!("mcp-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)?;
    out.write_all(config.to_string().as_bytes())?;
    Ok(file)
}

/// Whether a chat can be started here, and if not what to tell the person.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Availability {
    /// `ready`, `not_installed`, `not_signed_in` or `too_old`.
    pub state: &'static str,
    pub version: Option<String>,
    pub problem: Option<Problem>,
}

/// Looks at the person's `claude`: installed, new enough (it lists the flags the chat needs), signed in. Takes a second or so.
pub fn check() -> Availability {
    let status = ClaudeCode.status();
    if !status.installed {
        return Availability {
            state: "not_installed",
            version: None,
            problem: Some(
                Problem::new(
                    Code::NotInstalled,
                    "Chat editing needs Claude Code, which is not installed on this Mac.",
                )
                .fix("Install Claude Code from claude.com/claude-code, sign in once with `claude`, then open this chat again."),
            ),
        };
    }
    if let Some(path) = &status.path {
        let help = run(
            Command::new(path).arg("--help"),
            None,
            Duration::from_secs(20),
        )
        .map(|out| out.stdout)
        .unwrap_or_default();
        if !help.is_empty() && NEEDED_FLAGS.iter().any(|flag| !help.contains(flag)) {
            return Availability {
                state: "too_old",
                version: status.version,
                problem: Some(
                    Problem::new(
                        Code::NotInstalled,
                        "Your Claude Code is too old for chat editing.",
                    )
                    .fix("Update it (run `claude update` in Terminal), then open this chat again."),
                ),
            };
        }
    }
    if !status.signed_in {
        return Availability {
            state: "not_signed_in",
            version: status.version,
            problem: Some(
                Problem::new(
                    Code::NotSignedIn,
                    "Claude Code is not signed in on this Mac.",
                )
                .fix("Open Terminal, type `claude` and sign in, then open this chat again."),
            ),
        };
    }
    Availability {
        state: "ready",
        version: status.version,
        problem: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(config: &Path) -> Launch<'_> {
        Launch {
            model: "claude-haiku-5-5",
            config,
            workdir: Path::new("/tmp/x"),
            system: "You edit a clip.",
            session: Session::New("00000000-0000-4000-8000-000000000000".into()),
            budget: 1.0,
        }
    }

    #[test]
    fn the_command_gives_the_program_no_tools_but_ours_and_none_of_the_persons_settings() {
        let config = Path::new("/tmp/mcp.json");
        let command = command(Path::new("claude"), &launch(config));
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let after = |flag: &str| {
            let at = args
                .iter()
                .position(|arg| arg == flag)
                .unwrap_or_else(|| panic!("{flag} is missing"));
            args[at + 1].clone()
        };
        assert_eq!(after("--tools"), "", "no built-in tool");
        assert_eq!(after("--allowedTools"), "mcp__clipkit__*");
        assert_eq!(after("--permission-mode"), "dontAsk");
        assert_eq!(after("--setting-sources"), "");
        assert_eq!(after("--model"), "claude-haiku-5-5");
        assert_eq!(after("--mcp-config"), "/tmp/mcp.json");
        assert!(args.contains(&"--strict-mcp-config".to_string()));
        assert!(args.contains(&"--disable-slash-commands".to_string()));
        assert_eq!(after("--input-format"), "stream-json");
        // Never a way to skip the permission checks, and never the programs that run code.
        assert!(!args
            .iter()
            .any(|arg| arg.contains("dangerously") || arg == "bypassPermissions"));
        let removed: Vec<_> = command
            .get_envs()
            .filter(|(_, value)| value.is_none())
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect();
        assert!(removed.contains(&"ANTHROPIC_API_KEY".to_string()));
        // A reply is capped.
        let capped = command
            .get_envs()
            .any(|(name, value)| name == "CLAUDE_CODE_MAX_OUTPUT_TOKENS" && value.is_some());
        assert!(capped);
    }

    #[test]
    fn the_secret_is_in_a_file_only_this_user_reads_and_not_on_the_command_line() {
        use std::os::unix::fs::PermissionsExt;
        let folder = crate::testdir::removed(std::env::temp_dir().join(format!("clipkit-secret-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&folder);
        let secret = "s3cr3t-value-0123456789abcdef";
        let value = json!({"mcpServers": {"clipkit": {"type": "http", "url": "http://127.0.0.1:1/mcp",
            "headers": {"Authorization": format!("Bearer {secret}")}}}});
        let file = write_config(&folder, &value).unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(&folder), 0o700);
        assert!(std::fs::read_to_string(&file).unwrap().contains(secret));
        // The command carries the file's name, nothing of its content.
        let command = command(Path::new("claude"), &launch(&file));
        let line: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(!line.iter().any(|arg| arg.contains(secret)), "{line:?}");
        assert!(!command
            .get_envs()
            .any(|(_, value)| value.is_some_and(|value| value.to_string_lossy().contains(secret))));
        // It is not made twice over another, and goes when the program is done with it.
        assert!(write_config(&folder, &value).is_ok());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
