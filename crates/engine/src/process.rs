//! Finding command-line programs and running them with a time limit.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::paths;
use crate::problem::{Code, Problem};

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
    for sub in [
        ".local/bin",
        ".claude/local",
        ".npm-global/bin",
        ".bun/bin",
        ".cargo/bin",
    ] {
        dirs.push(home.join(sub));
    }
    for dir in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
        dirs.push(PathBuf::from(dir));
    }
    dirs
}

/// The first executable file called `name` in `dirs`.
pub fn find_binary_in(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter()
        .map(|dir| dir.join(name))
        .find(|path| is_executable(path))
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
    Ok(Output {
        success,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr,
    })
}

/// Like [`run`], for programs whose output is data rather than text.
/// Returns whether it succeeded, its stdout and its stderr.
pub fn run_bytes(
    command: &mut Command,
    stdin: Option<&str>,
    timeout: Duration,
) -> Result<(bool, Vec<u8>, String)> {
    let mut child = spawn(
        command,
        if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        },
    )?;
    // Writing and reading happen on their own threads so a program that prints
    // a lot before it has read all of its input cannot stall both sides.
    let writer = child
        .stdin
        .take()
        .zip(stdin.map(str::to_owned))
        .map(|(mut pipe, text)| {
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
            return Err(stop(&mut child, command, timeout));
        }
        thread::sleep(Duration::from_millis(40));
    };
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    Ok((
        status.success(),
        stdout.join().unwrap_or_default(),
        text(stderr),
    ))
}

/// Like [`run`], but also hands each line the program prints, on stdout or
/// stderr, to `on_line` as it arrives, for programs that report progress
/// while they work.
pub fn run_streaming(
    command: &mut Command,
    timeout: Duration,
    on_line: impl FnMut(&str),
) -> Result<Output> {
    stream(command, Stdio::piped(), timeout, None, None, on_line)
}

/// Like [`run_streaming`], and a program that prints nothing at all for `stall` is stopped too: a download that has stopped
/// getting data prints no more progress, and would otherwise be waited for until `timeout`. That comes back as
/// [`Code::Interrupted`] marked [`Stalled`], which [`is_stall`] knows.
pub fn run_watched(
    command: &mut Command,
    timeout: Duration,
    stall: Duration,
    on_line: impl FnMut(&str),
) -> Result<Output> {
    stream(command, Stdio::piped(), timeout, None, Some(stall), on_line)
}

/// Marks an error as a stall: something that stopped getting data and is worth starting again.
#[derive(Debug)]
pub struct Stalled;

impl std::fmt::Display for Stalled {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("stalled")
    }
}

impl std::error::Error for Stalled {}

/// `problem` as the error of a stall.
pub fn stall(problem: Problem) -> anyhow::Error {
    anyhow::Error::from(problem).context(Stalled)
}

/// Whether `error` is a stall: [`run_watched`]'s program that went quiet, or a download that came out cut off.
pub fn is_stall(error: &anyhow::Error) -> bool {
    error.downcast_ref::<Stalled>().is_some()
}

/// Like [`run_streaming`], but the program is stopped as soon as `cancel` is set, which comes back as
/// [`Code::Cancelled`].
pub fn run_cancellable(
    command: &mut Command,
    timeout: Duration,
    cancel: &AtomicBool,
    on_line: impl FnMut(&str),
) -> Result<Output> {
    stream(
        command,
        Stdio::piped(),
        timeout,
        Some(cancel),
        None,
        on_line,
    )
}

/// Like [`run_streaming`], for a program whose stdout nobody reads: it is
/// thrown away as it is printed, and only stderr is handed over and kept.
pub fn run_streaming_stderr(
    command: &mut Command,
    timeout: Duration,
    on_line: impl FnMut(&str),
) -> Result<Output> {
    stream(command, Stdio::null(), timeout, None, None, on_line)
}

fn stream(
    command: &mut Command,
    stdout: Stdio,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
    stall: Option<Duration>,
    mut on_line: impl FnMut(&str),
) -> Result<Output> {
    command
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(Stdio::piped());
    let mut child = start(command)?;
    let (sender, receiver) = mpsc::channel::<(Stream, String)>();
    let mut readers = vec![send_lines(
        child.stderr.take().expect("stderr is piped"),
        Stream::Err,
        sender.clone(),
    )];
    if let Some(pipe) = child.stdout.take() {
        readers.push(send_lines(pipe, Stream::Out, sender.clone()));
    }
    // The loop below ends when every reader has finished and dropped its sender.
    drop(sender);

    let deadline = Instant::now() + timeout;
    let mut last_heard = Instant::now();
    let (mut stdout, mut stderr) = (String::new(), String::new());
    loop {
        match receiver.recv_timeout(Duration::from_millis(100)) {
            Ok((stream, line)) => {
                last_heard = Instant::now();
                on_line(&line);
                let kept = if stream == Stream::Out {
                    &mut stdout
                } else {
                    &mut stderr
                };
                kept.push_str(&line);
                kept.push('\n');
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Problem::cancelled().into());
        }
        if Instant::now() >= deadline {
            return Err(stop(&mut child, command, timeout));
        }
        if let Some(stall) = stall.filter(|stall| last_heard.elapsed() >= *stall) {
            return Err(stalled(&mut child, command, stall));
        }
    }
    let status: ExitStatus = child.wait()?;
    for reader in readers {
        let _ = reader.join();
    }
    Ok(Output {
        success: status.success(),
        stdout,
        stderr,
    })
}

/// Runs a program that prints a stream of equal-sized chunks (the frames of a
/// video, as raw pixels) and hands each to `on_chunk` as it arrives, so a
/// whole video never has to sit in memory. `on_chunk` may stop the program by
/// returning an error. The program's stderr is returned when it has finished.
pub fn stream_chunks(
    command: &mut Command,
    chunk_len: usize,
    timeout: Duration,
    mut on_chunk: impl FnMut(&[u8]) -> Result<()>,
) -> Result<Output> {
    let mut child = spawn(command, Stdio::null())?;
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let stderr = read_all(child.stderr.take().expect("stderr is piped"));
    // A short queue keeps the program from running far ahead of the work done on each chunk.
    let (sender, receiver) = mpsc::sync_channel::<Vec<u8>>(4);
    let reader = thread::spawn(move || loop {
        let mut chunk = vec![0; chunk_len];
        if stdout.read_exact(&mut chunk).is_err() || sender.send(chunk).is_err() {
            break;
        }
    });
    let deadline = Instant::now() + timeout;
    loop {
        match receiver.recv_timeout(Duration::from_millis(200)) {
            Ok(chunk) => {
                if let Err(error) = on_chunk(&chunk) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(error);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if Instant::now() >= deadline {
            return Err(stop(&mut child, command, timeout));
        }
    }
    let status = child.wait()?;
    let _ = reader.join();
    Ok(Output {
        success: status.success(),
        stdout: String::new(),
        stderr: text(stderr),
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Stream {
    Out,
    Err,
}

/// Sends each line a program prints on one of its streams, as it is printed.
fn send_lines(
    pipe: impl Read + Send + 'static,
    stream: Stream,
    sender: mpsc::Sender<(Stream, String)>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut reader = BufReader::new(pipe);
        let mut line = Vec::new();
        // Read as bytes, so a line that is not valid text cannot end the reading.
        while reader
            .read_until(b'\n', &mut line)
            .is_ok_and(|count| count > 0)
        {
            let text = String::from_utf8_lossy(&line)
                .trim_end_matches(['\n', '\r'])
                .to_string();
            if sender.send((stream, text)).is_err() {
                break;
            }
            line.clear();
        }
    })
}

fn spawn(command: &mut Command, stdin: Stdio) -> Result<Child> {
    command
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    start(command)
}

fn start(command: &mut Command) -> Result<Child> {
    crate::secrets::scrub(command);
    command
        .spawn()
        .with_context(|| format!("could not start {:?}", command.get_program()))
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

/// Kills `child` and returns the name of its program.
fn kill(child: &mut Child, command: &Command) -> String {
    let _ = child.kill();
    let _ = child.wait();
    Path::new(command.get_program())
        .file_name()
        .unwrap_or(command.get_program())
        .to_string_lossy()
        .into_owned()
}

/// Ends a program that ran past its time limit and says so.
fn stop(child: &mut Child, command: &Command, timeout: Duration) -> anyhow::Error {
    let program = kill(child, command);
    Problem::new(
        Code::TookTooLong,
        format!(
            "{program} timed out after {} seconds and was stopped.",
            timeout.as_secs()
        ),
    )
    .fix("Try again.")
    .about(program)
    .into()
}

/// Ends a program that has said nothing for too long.
fn stalled(child: &mut Child, command: &Command, quiet: Duration) -> anyhow::Error {
    let program = kill(child, command);
    stall(
        Problem::new(
            Code::Interrupted,
            format!(
                "{program} stopped getting anything for {} seconds and was stopped.",
                quiet.as_secs()
            ),
        )
        .fix("Check the internet connection and try again.")
        .about(program),
    )
}

/// An empty folder for one test.
#[cfg(test)]
pub(crate) fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("clipkit-test-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `body` with `CLIPKIT_HOME` pointing at an empty folder, for a test of what is kept in Clipkit's home. The
/// variable is shared by the whole test run, so tests that use it take turns.
#[cfg(test)]
pub(crate) fn with_home<T>(name: &str, body: impl FnOnce() -> T) -> T {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let before = std::env::var_os("CLIPKIT_HOME");
    std::env::set_var("CLIPKIT_HOME", scratch(name));
    // Keys saved by a test go under a Keychain service of their own, never the person's.
    std::env::set_var("CLIPKIT_KEYCHAIN_SERVICE", "clipkit-test");
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body));
    match before {
        Some(value) => std::env::set_var("CLIPKIT_HOME", value),
        None => std::env::remove_var("CLIPKIT_HOME"),
    }
    std::env::remove_var("CLIPKIT_KEYCHAIN_SERVICE");
    result.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// A web server for one test that answers one request. `reply` turns the
/// request (its headers and body) into the whole response. Returns the
/// server's address, and a handle that gives back the request it was sent.
#[cfg(test)]
pub(crate) fn serve_once(
    reply: impl FnOnce(&str) -> Vec<u8> + Send + 'static,
) -> (String, JoinHandle<String>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let handle = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream);
        let mut request = String::new();
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
            request.push_str(&line);
            if line == "\r\n" {
                break;
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        request.push_str(&String::from_utf8_lossy(&body));
        reader.get_mut().write_all(&reply(&request)).unwrap();
        request
    });
    (address, handle)
}

/// A whole JSON reply for [`serve_once`] to give.
#[cfg(test)]
pub(crate) fn json_reply(status: &str, body: &str) -> Vec<u8> {
    format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).into_bytes()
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
        let out = run(
            &mut Command::new("/bin/cat"),
            Some("hello"),
            Duration::from_secs(5),
        )
        .unwrap();
        assert!(out.success);
        assert_eq!(out.stdout, "hello");
    }

    #[test]
    fn hands_over_lines_as_they_arrive_and_keeps_the_last_error() {
        let mut seen = Vec::new();
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            "echo one; echo two; echo first >&2; echo oops >&2; exit 3",
        ]);
        let out = run_streaming(&mut command, Duration::from_secs(5), |line| {
            seen.push(line.to_string())
        })
        .unwrap();
        seen.sort();
        assert_eq!(seen, ["first", "one", "oops", "two"]);
        assert_eq!(out.stdout, "one\ntwo\n");
        assert!(!out.success);
        assert_eq!(out.last_error_line(), "oops");
    }

    #[test]
    fn can_throw_stdout_away_and_keep_only_stderr() {
        let mut seen = Vec::new();
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "echo loud; echo progress >&2"]);
        let out = run_streaming_stderr(&mut command, Duration::from_secs(5), |line| {
            seen.push(line.to_string())
        })
        .unwrap();
        assert_eq!(seen, ["progress"]);
        assert_eq!(
            (out.stdout.as_str(), out.stderr.as_str()),
            ("", "progress\n")
        );
    }

    #[test]
    fn hands_over_a_stream_in_equal_chunks() {
        let mut chunks = Vec::new();
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "printf 'aabbcc'; echo note >&2"]);
        let out = stream_chunks(&mut command, 2, Duration::from_secs(5), |chunk| {
            chunks.push(String::from_utf8_lossy(chunk).into_owned());
            Ok(())
        })
        .unwrap();
        assert_eq!(chunks, ["aa", "bb", "cc"]);
        assert!(out.success && out.stderr == "note\n");
        // The handler can stop the program.
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "yes | head -c 100000"]);
        assert!(
            stream_chunks(&mut command, 10, Duration::from_secs(5), |_| Err(
                anyhow::anyhow!("enough")
            ))
            .is_err()
        );
    }

    #[test]
    fn stops_a_program_that_runs_too_long() {
        let err = run(
            Command::new("/bin/sleep").arg("5"),
            None,
            Duration::from_millis(200),
        )
        .unwrap_err();
        assert!(err.to_string().contains("timed out"));
    }

    #[test]
    fn a_program_that_goes_quiet_is_stopped_long_before_its_time_limit_and_one_that_keeps_talking_is_not(
    ) {
        let mut quiet = Command::new("sh");
        quiet.args(["-c", "echo started; exec sleep 30"]);
        let began = Instant::now();
        let mut seen = Vec::new();
        let error = run_watched(
            &mut quiet,
            Duration::from_secs(60),
            Duration::from_millis(700),
            |line| seen.push(line.to_string()),
        )
        .unwrap_err();
        assert!(
            began.elapsed() < Duration::from_secs(10),
            "{:?}",
            began.elapsed()
        );
        assert_eq!(seen, ["started"]);
        assert!(is_stall(&error), "{error:#}");
        assert_eq!(Problem::of(&error).code, Code::Interrupted);

        // Printing every so often keeps it going, even for longer than the quiet time in all.
        let mut talking = Command::new("sh");
        talking.args([
            "-c",
            "for i in 1 2 3 4 5 6; do echo tick $i; sleep 0.25; done",
        ]);
        let out = run_watched(
            &mut talking,
            Duration::from_secs(60),
            Duration::from_millis(900),
            |_| {},
        )
        .unwrap();
        assert!(out.success);
        assert_eq!(out.stdout.lines().count(), 6);

        // A program that is slow for another reason is still only a timeout, not a stall.
        let mut slow = Command::new("sh");
        slow.args(["-c", "exec sleep 30"]);
        let error = run_streaming(&mut slow, Duration::from_millis(500), |_| {}).unwrap_err();
        assert!(!is_stall(&error));
    }
}
