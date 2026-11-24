//! The user's own `claude` program, run once for a whole chat and kept running: messages go in on its standard input as
//! stream-json lines and its events come out the same way, so that a follow-up costs no start-up.
//!
//! Nothing here touches a login: the program is started as the person's own, which finds its own sign-in. The command
//! line makes it a chat editor and nothing else: no built-in tools at all (`--tools ""`), the person's settings, hooks,
//! skills, plugins and other servers left out, and only the one tool server it is told about, whose tools are the only
//! ones it may call.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use anyhow::Result;
use serde_json::{json, Value};

use super::mcp::SERVER_NAME;
use crate::problem::{Code, Problem};
use crate::process::find_binary;

/// How the program is to start.
pub struct Launch<'a> {
    pub model: &'a str,
    /// What `--mcp-config` is given: the tool server, with its secret.
    pub config: &'a Value,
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
        .args(["--mcp-config", &launch.config.to_string()])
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
        // The plan that is signed in is used, never a key that happens to be set in the environment.
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("ANTHROPIC_AUTH_TOKEN")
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

    pub fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Claude {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_gives_the_program_no_tools_but_ours_and_none_of_the_persons_settings() {
        let config =
            json!({"mcpServers": {"clipkit": {"type": "http", "url": "http://127.0.0.1:1/mcp"}}});
        let launch = Launch {
            model: "claude-haiku-5-5",
            config: &config,
            workdir: Path::new("/tmp/x"),
            system: "You edit a clip.",
            session: Session::New("00000000-0000-4000-8000-000000000000".into()),
            budget: 1.0,
        };
        let command = command(Path::new("claude"), &launch);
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
    }
}
