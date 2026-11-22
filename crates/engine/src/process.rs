//! Finding command-line programs and running them with a time limit.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};

use crate::paths;

/// What a finished program printed and how it exited.
#[derive(Debug)]
pub struct Output {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    /// The last thing the program said on stderr, which is usually why it failed.
    pub fn last_error_line(&self) -> &str {
        self.stderr.trim().lines().last().unwrap_or_default()
    }
}

/// Folders to look in for the user's programs.
///
/// A desktop app is not started from a terminal, so it does not get the PATH
/// the user's shell has. The usual install locations are added to whatever
/// PATH the app did inherit.
pub fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    let home = paths::user_home();
    for sub in [".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin", ".cargo/bin"] {
        dirs.push(home.join(sub));
    }
    for dir in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
        dirs.push(PathBuf::from(dir));
    }
    dirs
}

/// The first executable file called `name` in `dirs`.
pub fn find_binary_in(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter().map(|dir| dir.join(name)).find(|path| is_executable(path))
}

pub fn find_binary(name: &str) -> Option<PathBuf> {
    find_binary_in(name, &search_dirs())
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Run a program to completion, feeding it `stdin` and stopping it after `timeout`.
pub fn run(command: &mut Command, stdin: Option<&str>, timeout: Duration) -> Result<Output> {
    let (success, stdout, stderr) = run_bytes(command, stdin, timeout)?;
    Ok(Output { success, stdout: String::from_utf8_lossy(&stdout).into_owned(), stderr })
}

/// Like [`run`], for programs whose output is data rather than text.
/// Returns whether it succeeded, its stdout and its stderr.
pub fn run_bytes(command: &mut Command, stdin: Option<&str>, timeout: Duration) -> Result<(bool, Vec<u8>, String)> {
    let mut child = spawn(command, if stdin.is_some() { Stdio::piped() } else { Stdio::null() })?;
    // Writing and reading happen on their own threads so a program that prints
    // a lot before it has read all of its input cannot stall both sides.
    let writer = child.stdin.take().zip(stdin.map(str::to_owned)).map(|(mut pipe, text)| {
        thread::spawn(move || {
            let _ = pipe.write_all(text.as_bytes());
        })
    });
    let stdout = read_all(child.stdout.take().expect("stdout is piped"));
    let stderr = read_all(child.stderr.take().expect("stderr is piped"));

    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            return Err(stop(&mut child, timeout));
        }
        thread::sleep(Duration::from_millis(40));
    };
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    Ok((status.success(), stdout.join().unwrap_or_default(), text(stderr)))
}

/// Like [`run`], but also hands each line the program prints to `on_line` as
/// it arrives, for programs that report progress while they work.
pub fn run_streaming(command: &mut Command, timeout: Duration, mut on_line: impl FnMut(&str)) -> Result<Output> {
    let mut child = spawn(command, Stdio::null())?;
    let out_pipe = child.stdout.take().expect("stdout is piped");
    let stderr = read_all(child.stderr.take().expect("stderr is piped"));
    let (sender, receiver) = mpsc::channel::<String>();
    let out_reader = thread::spawn(move || {
        for line in BufReader::new(out_pipe).lines().map_while(std::result::Result::ok) {
            if sender.send(line).is_err() {
                break;
            }
        }
    });

    let deadline = Instant::now() + timeout;
    let mut stdout = String::new();
    loop {
        match receiver.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                on_line(&line);
                stdout.push_str(&line);
                stdout.push('\n');
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if Instant::now() >= deadline {
            return Err(stop(&mut child, timeout));
        }
    }
    let status: ExitStatus = child.wait()?;
    let _ = out_reader.join();
    Ok(Output { success: status.success(), stdout, stderr: text(stderr) })
}

fn spawn(command: &mut Command, stdin: Stdio) -> Result<Child> {
    command.stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped());
    command.spawn().with_context(|| format!("could not start {:?}", command.get_program()))
}

fn read_all(mut pipe: impl Read + Send + 'static) -> JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        bytes
    })
}

fn text(reader: JoinHandle<Vec<u8>>) -> String {
    String::from_utf8_lossy(&reader.join().unwrap_or_default()).into_owned()
}

/// Ends a program that ran past its time limit and says so.
fn stop(child: &mut Child, timeout: Duration) -> anyhow::Error {
    let _ = child.kill();
    let _ = child.wait();
    anyhow!("timed out after {} seconds", timeout.as_secs())
}

/// An empty folder for one test.
#[cfg(test)]
pub(crate) fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("clipkit-test-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn finds_only_executable_files_in_order() {
        let first = scratch("bin-a");
        let second = scratch("bin-b");
        fs::write(first.join("tool"), "not executable").unwrap();
        fs::write(second.join("tool"), "#!/bin/sh\n").unwrap();
        fs::set_permissions(second.join("tool"), fs::Permissions::from_mode(0o755)).unwrap();

        let found = find_binary_in("tool", &[first.clone(), second.clone()]);
        assert_eq!(found, Some(second.join("tool")));
        assert_eq!(find_binary_in("missing", &[first, second]), None);
    }

    #[test]
    fn passes_stdin_and_collects_output() {
        let out = run(&mut Command::new("/bin/cat"), Some("hello"), Duration::from_secs(5)).unwrap();
        assert!(out.success);
        assert_eq!(out.stdout, "hello");
    }

    #[test]
    fn hands_over_lines_as_they_arrive_and_keeps_the_last_error() {
        let mut seen = Vec::new();
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "echo one; echo two; echo first >&2; echo oops >&2; exit 3"]);
        let out = run_streaming(&mut command, Duration::from_secs(5), |line| seen.push(line.to_string())).unwrap();
        assert_eq!(seen, ["one", "two"]);
        assert_eq!(out.stdout, "one\ntwo\n");
        assert!(!out.success);
        assert_eq!(out.last_error_line(), "oops");
    }

    #[test]
    fn stops_a_program_that_runs_too_long() {
        let err = run(Command::new("/bin/sleep").arg("5"), None, Duration::from_millis(200)).unwrap_err();
        assert!(err.to_string().contains("timed out"));
    }
}
