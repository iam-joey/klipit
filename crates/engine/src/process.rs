//! Finding command-line programs and running them with a time limit.

use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::OnceLock;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::logging;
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
    for dir in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"] {
        dirs.push(PathBuf::from(dir));
    }
    dirs
}

/// The first executable file called `name` in `dirs` (on Windows, `name.exe` as well).
pub fn find_binary_in(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) && !name.to_ascii_lowercase().ends_with(".exe") { vec![format!("{name}.exe"), name.to_string()] } else { vec![name.to_string()] };
    dirs.iter()
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|path| is_executable(path))
}

pub fn find_binary(name: &str) -> Option<PathBuf> {
    find_binary_in(name, &search_dirs())
}

#[cfg(unix)]
pub(crate) fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Windows has no executable bit: a file is a program by its name.
#[cfg(not(unix))]
pub(crate) fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// All that a program may inherit, once [`pass_only`] has been told.
static PASSED: OnceLock<&[&str]> = OnceLock::new();

/// From now on a program started here inherits only these variables, and what is set on its command: for a server, whose
/// own environment holds keys and which runs programs over strangers' files. Call before anything is started.
pub fn pass_only(names: &'static [&'static str]) {
    let _ = PASSED.set(names);
}

fn inherit_only(command: &mut Command, names: &[&str]) {
    // Set or taken away on the command itself: kept as it is (`env_clear` forgets these too).
    let own: Vec<(OsString, Option<OsString>)> = command.get_envs().map(|(name, value)| (name.to_owned(), value.map(OsStr::to_owned))).collect();
    command.env_clear();
    command.envs(names.iter().filter_map(|name| std::env::var_os(name).map(|value| (name, value))));
    for (name, value) in own {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
}

/// Run a program to completion, feeding it `stdin` and stopping it after `timeout`.
pub fn run(command: &mut Command, stdin: Option<&str>, timeout: Duration) -> Result<Output> {
    run_stoppable(command, stdin, timeout, None)
}

/// Like [`run`], and the program is stopped as soon as `cancel` is set, which comes back as [`Code::Cancelled`].
pub fn run_stoppable(command: &mut Command, stdin: Option<&str>, timeout: Duration, cancel: Option<&AtomicBool>) -> Result<Output> {
    let (success, stdout, stderr) = run_bytes_until(command, stdin, timeout, cancel)?;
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
    run_bytes_until(command, stdin, timeout, None)
}

fn run_bytes_until(
    command: &mut Command,
    stdin: Option<&str>,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
) -> Result<(bool, Vec<u8>, String)> {
    let ran = Ran::begin(command);
    let mut child = ran.started(spawn(
        command,
        if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        },
    ))?;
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
        if cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
            kill(&mut child, command, false);
            return Err(ran.ended_by(Problem::cancelled().into()));
        }
        if Instant::now() >= deadline {
            return Err(ran.ended_by(stop(&mut child, command, timeout, false)));
        }
        thread::sleep(Duration::from_millis(40));
    };
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    let stderr = text(stderr);
    ran.exited(status, &stderr);
    Ok((status.success(), stdout.join().unwrap_or_default(), stderr))
}

/// Like [`run`], but also hands each line the program prints, on stdout or
/// stderr, to `on_line` as it arrives, for programs that report progress
/// while they work.
pub fn run_streaming(
    command: &mut Command,
    timeout: Duration,
    on_line: impl FnMut(&str),
) -> Result<Output> {
    stream(command, Stdio::piped(), timeout, None, None, false, on_line)
}

/// Like [`run_streaming`], and a program that prints nothing at all for `stall` is stopped too: a download that has stopped
/// getting data prints no more progress, and would otherwise be waited for until `timeout`. That comes back as
/// [`Code::Interrupted`] marked [`Stalled`], which [`is_stall`] knows. The program is stopped as soon as `cancel` is set, which
/// comes back as [`Code::Cancelled`].
pub fn run_watched(
    command: &mut Command,
    timeout: Duration,
    stall: Duration,
    cancel: &AtomicBool,
    on_line: impl FnMut(&str),
) -> Result<Output> {
    stream(
        command,
        Stdio::piped(),
        timeout,
        Some(cancel),
        Some(stall),
        true,
        on_line,
    )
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
        false,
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
    stream(command, Stdio::null(), timeout, None, None, false, on_line)
}

fn stream(
    command: &mut Command,
    stdout: Stdio,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
    stall: Option<Duration>,
    group: bool,
    mut on_line: impl FnMut(&str),
) -> Result<Output> {
    if group {
        // Its own process group, so that stopping it can stop what it started too (yt-dlp starts ffmpeg to download).
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(Stdio::piped());
    let ran = Ran::begin(command);
    let mut child = ran.started(start(command))?;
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
            kill(&mut child, command, group);
            return Err(ran.ended_by(Problem::cancelled().into()));
        }
        if Instant::now() >= deadline {
            return Err(ran.ended_by(stop(&mut child, command, timeout, group)));
        }
        if let Some(stall) = stall.filter(|stall| last_heard.elapsed() >= *stall) {
            return Err(ran.ended_by(stalled(&mut child, command, stall, group)));
        }
    }
    let status: ExitStatus = child.wait()?;
    for reader in readers {
        let _ = reader.join();
    }
    ran.exited(status, &stderr);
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
    let ran = Ran::begin(command);
    let mut child = ran.started(spawn(command, Stdio::null()))?;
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
                    return Err(ran.ended_by(error));
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if Instant::now() >= deadline {
            return Err(ran.ended_by(stop(&mut child, command, timeout, false)));
        }
    }
    let status = child.wait()?;
    let _ = reader.join();
    let stderr = text(stderr);
    ran.exited(status, &stderr);
    Ok(Output {
        success: status.success(),
        stdout: String::new(),
        stderr,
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

/// One run of a program, for the log: what was started, and how it ended. The program's output is never logged, only what
/// it said on stderr when it failed (stdout can be data, or a key from the Keychain).
struct Ran {
    program: String,
    args: String,
    began: Instant,
}

/// Programs whose arguments are not logged: the thinking models are given a system prompt and a schema there, and the
/// Keychain tool is where keys are handled.
const ARGS_NOT_LOGGED: [&str; 3] = ["claude", "codex", "security"];

impl Ran {
    fn begin(command: &Command) -> Self {
        let program = Path::new(command.get_program())
            .file_name()
            .unwrap_or(command.get_program())
            .to_string_lossy()
            .into_owned();
        let args = if ARGS_NOT_LOGGED.contains(&program.as_str()) {
            "(not logged)".to_string()
        } else {
            let all: Vec<String> = command
                .get_args()
                .map(|arg| logging::arg_for_log(&arg.to_string_lossy()))
                .collect();
            logging::shorten(&all.join(" "), 600)
        };
        tracing::debug!(program, args, "starting a program");
        Self {
            program,
            args,
            began: Instant::now(),
        }
    }

    /// Passes the result of starting the program through, noting when it could not be started.
    fn started<T>(&self, started: Result<T>) -> Result<T> {
        if let Err(error) = &started {
            tracing::warn!(
                program = self.program,
                args = self.args,
                "could not start: {error:#}"
            );
        }
        started
    }

    /// The program finished by itself. Its last lines on stderr are kept in the log when it failed.
    fn exited(&self, status: ExitStatus, stderr: &str) {
        let secs = logging::secs(self.began.elapsed());
        let (program, args) = (&self.program, &self.args);
        // Which signal ended it says what happened: 9 is the system taking it away (out of memory), 11 or 6 a crash of its own.
        #[cfg(unix)]
        let signal = std::os::unix::process::ExitStatusExt::signal(&status).map_or_else(String::new, |signal| format!(" {signal}"));
        #[cfg(not(unix))]
        let signal = String::new();
        let code = status.code().map_or_else(
            || format!("none (ended by a signal{signal})"),
            |code| code.to_string(),
        );
        if status.success() {
            // The Keychain is asked often and its answers are all alike, and the load sampler looks with `ps` every second and a half
            // while a job runs (a line each filled the log of a long job with thousands of lines); the rest is worth a line each.
            if program == "security" || program == "ps" {
                tracing::debug!(program, code, secs, "program finished");
            } else {
                tracing::info!(program, args, code, secs, "program finished");
            }
        } else {
            // A download program's complaint can name the proxy it went through, password and all.
            let stderr_tail = logging::tail(&crate::intake::route::hide_secrets(stderr), STDERR_LINES);
            tracing::warn!(program, args, code, secs, stderr_tail, "program failed");
        }
    }

    /// The program was stopped (too slow, quiet too long, or asked to stop) or the caller gave up on it.
    fn ended_by(&self, error: anyhow::Error) -> anyhow::Error {
        let secs = logging::secs(self.began.elapsed());
        let (program, args) = (&self.program, &self.args);
        if Problem::is_cancelled(&error) {
            tracing::info!(
                program,
                args,
                secs,
                "program stopped because the job was stopped"
            );
        } else {
            tracing::warn!(program, args, secs, "program stopped: {error:#}");
        }
        error
    }
}

/// How many of a failed program's last stderr lines the log keeps.
const STDERR_LINES: usize = 20;

fn spawn(command: &mut Command, stdin: Stdio) -> Result<Child> {
    command
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    start(command)
}

/// Starts a program without the keys it has no need of. For one that is fed or read as it runs; [`run`] does this itself.
pub(crate) fn start(command: &mut Command) -> Result<Child> {
    crate::secrets::scrub(command);
    if let Some(names) = PASSED.get() {
        inherit_only(command, names);
    }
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

/// Kills `child` (and, when it leads a process group of its own, everything in the group) and returns the name of its program.
fn kill(child: &mut Child, command: &Command, group: bool) -> String {
    if group {
        let _ = Command::new("/bin/kill")
            .args(["-KILL", "--", &format!("-{}", child.id())])
            .output();
    }
    let _ = child.kill();
    let _ = child.wait();
    Path::new(command.get_program())
        .file_name()
        .unwrap_or(command.get_program())
        .to_string_lossy()
        .into_owned()
}

/// Ends a program that ran past its time limit and says so.
fn stop(child: &mut Child, command: &Command, timeout: Duration, group: bool) -> anyhow::Error {
    let program = kill(child, command, group);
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
fn stalled(child: &mut Child, command: &Command, quiet: Duration, group: bool) -> anyhow::Error {
    let program = kill(child, command, group);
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

/// The longest filter graph given to ffmpeg on its command line: Linux takes 128 KiB for one argument.
const GRAPH_MOST: usize = 64 * 1024;

/// ffmpeg's arguments as they are to be given to it, and the graph file they name when the graph is in one. The file goes when this does, so keep it
/// until ffmpeg has finished.
pub(crate) struct Fitted {
    pub(crate) args: Vec<String>,
    folders: Vec<PathBuf>,
}

impl Drop for Fitted {
    fn drop(&mut self) {
        for folder in &self.folders {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

/// A folder in the temporary folder that is this user's alone and has a name nobody can guess. ffmpeg does what a graph file says (it can read files), so
/// no other user of the machine may put one in its way or change it.
fn private_folder() -> Result<PathBuf> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|error| anyhow::anyhow!("no random bytes: {error}"))?;
    let name: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let folder = std::env::temp_dir().join(format!("clipkit-graph-{name}"));
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut make = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(&folder).with_context(|| format!("making {}", folder.display()))?;
    Ok(folder)
}

/// Writes a file that was not there before, for this user alone.
fn write_private(file: &Path, text: &str) -> std::io::Result<()> {
    let mut how = std::fs::OpenOptions::new();
    how.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut how, 0o600);
    how.open(file)?.write_all(text.as_bytes())
}

/// `args` for ffmpeg, with a filter graph too long for a command line (a clip of very many cuts) written to a file and read from it (`-/filter_complex`,
/// ffmpeg 7.0 and later).
pub(crate) fn fit_graph<S: AsRef<str>>(args: &[S]) -> Result<Fitted> {
    let mut fitted = Fitted { args: args.iter().map(|arg| arg.as_ref().to_string()).collect(), folders: Vec::new() };
    for at in 1..fitted.args.len() {
        if fitted.args[at - 1] != "-filter_complex" || fitted.args[at].len() <= GRAPH_MOST {
            continue;
        }
        let folder = private_folder()?;
        fitted.folders.push(folder.clone());
        let file = folder.join("graph");
        write_private(&file, &fitted.args[at]).with_context(|| format!("writing {}", file.display()))?;
        fitted.args[at - 1] = "-/filter_complex".into();
        fitted.args[at] = file.display().to_string();
    }
    Ok(fitted)
}

/// An empty folder for one test.
#[cfg(test)]
pub(crate) fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("clipkit-test-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Held by every test that changes `CLIPKIT_HOME`.
#[cfg(test)]
pub(crate) static HOME_TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Runs `body` with `CLIPKIT_HOME` pointing at an empty folder, for a test of what is kept in Clipkit's home. The
/// variable is shared by the whole test run, so tests that use it take turns.
#[cfg(test)]
pub(crate) fn with_home<T>(name: &str, body: impl FnOnce() -> T) -> T {
    let _turn = HOME_TURN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let before = std::env::var_os("CLIPKIT_HOME");
    std::env::set_var("CLIPKIT_HOME", scratch(name));
    // Keys saved by a test go under a Keychain service of their own, never the person's.
    std::env::set_var("CLIPKIT_KEYCHAIN_SERVICE", "clipkit-test");
    // A test starts in the local mode (one that wants the cloud sets `CLIPKIT_MODE` itself) and leaves it so.
    std::env::remove_var("CLIPKIT_MODE");
    std::env::remove_var("CLIPKIT_GATEWAY_URL");
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body));
    match before {
        Some(value) => std::env::set_var("CLIPKIT_HOME", value),
        None => std::env::remove_var("CLIPKIT_HOME"),
    }
    std::env::remove_var("CLIPKIT_KEYCHAIN_SERVICE");
    std::env::remove_var("CLIPKIT_MODE");
    std::env::remove_var("CLIPKIT_GATEWAY_URL");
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
            &AtomicBool::new(false),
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
            &AtomicBool::new(false),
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

    #[test]
    fn a_watched_program_is_stopped_at_once_when_cancel_is_set_and_it_says_so() {
        let cancel = AtomicBool::new(false);
        let began = Instant::now();
        let error = thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(300));
                cancel.store(true, Ordering::Relaxed);
            });
            let mut talking = Command::new("sh");
            talking.args(["-c", "while true; do echo tick; sleep 0.1; done"]);
            run_watched(
                &mut talking,
                Duration::from_secs(60),
                Duration::from_secs(30),
                &cancel,
                |_| {},
            )
        })
        .unwrap_err();
        assert!(Problem::is_cancelled(&error), "{error:#}");
        assert!(!is_stall(&error));
        assert!(began.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_program_run_with_a_switch_is_stopped_when_the_switch_is_set_and_says_that_it_was_stopped() {
        let cancel = AtomicBool::new(false);
        let began = Instant::now();
        let error = thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(150));
                cancel.store(true, Ordering::Relaxed);
            });
            run_stoppable(Command::new("/bin/sleep").arg("20"), None, Duration::from_secs(20), Some(&cancel)).unwrap_err()
        });
        assert!(Problem::is_cancelled(&error), "{error:#}");
        assert!(began.elapsed() < Duration::from_secs(5));
        // With no switch, or one that is never set, it runs to its end.
        assert!(run_stoppable(&mut Command::new("/usr/bin/true"), None, Duration::from_secs(5), Some(&AtomicBool::new(false))).unwrap().success);
    }

    #[test]
    fn cancelling_a_watched_program_stops_the_programs_it_started_too() {
        let cancel = AtomicBool::new(false);
        let mut grandchild = None;
        let mut parent = Command::new("sh");
        parent.args(["-c", "sleep 30 & echo $!; wait"]);
        let error = run_watched(
            &mut parent,
            Duration::from_secs(60),
            Duration::from_secs(30),
            &cancel,
            |line| {
                grandchild = line.trim().parse::<u32>().ok();
                cancel.store(true, Ordering::Relaxed);
            },
        )
        .unwrap_err();
        assert!(Problem::is_cancelled(&error), "{error:#}");
        let pid = grandchild.expect("the shell said which program it started");
        let alive = |pid: u32| {
            Command::new("/bin/kill")
                .args(["-0", &pid.to_string()])
                .output()
                .is_ok_and(|out| out.status.success())
        };
        let began = Instant::now();
        while alive(pid) && began.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(50));
        }
        assert!(!alive(pid), "the program it started is still running");
    }

    #[test]
    fn a_failing_program_is_logged_with_its_exit_code_and_the_end_of_what_it_said_on_stderr() {
        let log = crate::logging::capture(|| {
            let mut command = Command::new("/bin/sh");
            command.args([
                "-c",
                "for i in $(seq 1 30); do echo \"complaint $i\" >&2; done; echo \"token=hunter2 and sk-abcdefghijklmnop\" >&2; exit 7",
            ]);
            let out = run(&mut command, None, Duration::from_secs(5)).unwrap();
            assert!(!out.success);
        });
        assert!(
            log.contains("WARN") && log.contains("program failed"),
            "{log}"
        );
        assert!(
            log.contains("program=\"sh\"") && log.contains("code=\"7\""),
            "{log}"
        );
        // The last lines, not the first, and no more than twenty of them.
        assert!(
            log.contains("complaint 30") && log.contains("complaint 12 |"),
            "{log}"
        );
        assert!(
            !log.contains("complaint 11") && !log.contains("complaint 5 "),
            "{log}"
        );
        // Secrets in what it said never reach the log.
        assert!(
            !log.contains("hunter2") && !log.contains("sk-abcdefgh"),
            "{log}"
        );
    }

    #[test]
    fn every_way_of_running_a_program_logs_it_and_a_stopped_one_says_why() {
        let log = crate::logging::capture(|| {
            run(
                Command::new("/bin/echo").arg("one"),
                None,
                Duration::from_secs(5),
            )
            .unwrap();
            run_streaming(
                Command::new("/bin/echo").arg("two"),
                Duration::from_secs(5),
                |_| {},
            )
            .unwrap();
            let mut chunks = Command::new("/bin/sh");
            chunks.args(["-c", "printf aabb"]);
            stream_chunks(&mut chunks, 2, Duration::from_secs(5), |_| Ok(())).unwrap();
            run(
                Command::new("/bin/sleep").arg("5"),
                None,
                Duration::from_millis(100),
            )
            .unwrap_err();
            let cancel = AtomicBool::new(true);
            run_cancellable(
                Command::new("/bin/sleep").arg("5"),
                Duration::from_secs(5),
                &cancel,
                |_| {},
            )
            .unwrap_err();
            run(
                &mut Command::new("/no/such/program"),
                None,
                Duration::from_secs(5),
            )
            .unwrap_err();
        });
        assert_eq!(log.matches("program finished").count(), 3, "{log}");
        assert!(
            log.contains("args=\"one\"") && log.contains("secs="),
            "{log}"
        );
        assert!(
            log.contains("program stopped: sleep timed out after 0 seconds"),
            "{log}"
        );
        assert!(
            log.contains("program stopped because the job was stopped"),
            "{log}"
        );
        assert!(log.contains("could not start"), "{log}");
    }

    #[test]
    fn what_is_passed_to_a_program_is_redacted_and_a_models_or_the_keychains_arguments_are_not_logged_at_all(
    ) {
        let log = crate::logging::capture(|| {
            let mut fetch = Command::new("/bin/echo");
            fetch.args([
                "https://example.com/video?token=abc123&x=1",
                "--api-key=zzzzzzzz",
                "-H",
                "Authorization: Bearer abcdefghijkl",
            ]);
            run(&mut fetch, None, Duration::from_secs(5)).unwrap();
            // A model program gets the system prompt and schema as arguments, and the transcript on stdin.
            let dir = scratch("process-not-logged");
            for name in ["claude", "security"] {
                let program = dir.join(name);
                fs::write(&program, "#!/bin/sh\ncat >/dev/null\n").unwrap();
                fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
                let mut command = Command::new(&program);
                command.args([
                    "--system-prompt",
                    "You are secret instructions",
                    "-w",
                    "keychain-secret-value",
                ]);
                run(
                    &mut command,
                    Some("a transcript line"),
                    Duration::from_secs(5),
                )
                .unwrap();
            }
        });
        assert!(
            log.contains("https://example.com/video?[query removed]"),
            "{log}"
        );
        assert!(
            !log.contains("abc123") && !log.contains("zzzzzzzz") && !log.contains("abcdefghijkl"),
            "{log}"
        );
        assert!(
            log.contains("program=\"claude\"") && log.contains("args=\"(not logged)\""),
            "{log}"
        );
        assert!(
            !log.contains("secret instructions")
                && !log.contains("keychain-secret-value")
                && !log.contains("a transcript line"),
            "{log}"
        );
    }

    #[test]
    fn a_filter_graph_too_long_for_a_command_line_is_read_from_a_file_that_goes_afterwards() {
        let short = fit_graph(&["-i", "a.mp4", "-filter_complex", "null[out]"]).unwrap();
        assert_eq!(short.args, ["-i", "a.mp4", "-filter_complex", "null[out]"]);
        // Longer than Linux takes for one argument (131,072 bytes). The spaces make it long without making it slow to run.
        let graph = format!("color=c=black:s=16x16:d=0.1,{}null[out]", " ".repeat(200_000));
        let fitted = fit_graph(&["-filter_complex", &graph, "-map", "[out]", "-f", "null", "-"]).unwrap();
        assert_eq!(fitted.args[0], "-/filter_complex");
        assert!(fitted.args.iter().all(|arg| arg.len() < 4096), "{:?}", fitted.args[1].len());
        let file = PathBuf::from(&fitted.args[1]);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), graph);
        // ffmpeg takes it from there.
        if let Ok(ffmpeg) = crate::intake::media::tool("ffmpeg") {
            let mut command = Command::new(ffmpeg);
            command.args(["-v", "error", "-nostdin"]).args(&fitted.args);
            let done = run(&mut command, None, Duration::from_secs(60)).unwrap();
            assert!(done.success, "{}", done.stderr);
        }
        drop(fitted);
        assert!(!file.exists() && !file.parent().unwrap().exists());
    }

    /// SECURITY-REVIEW-editor.md L3: ffmpeg obeys what is in this file, so it is ours alone.
    #[cfg(unix)]
    #[test]
    fn a_filter_graph_file_is_readable_and_writable_by_its_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let graph = format!("color=c=black:s=16x16:d=0.1,{}null[out]", " ".repeat(200_000));
        let fitted = fit_graph(&["-filter_complex", &graph]).unwrap();
        let mode = std::fs::metadata(&fitted.args[1]).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{mode:o}");
        // Its folder too, and another graph has another name.
        let folder = Path::new(&fitted.args[1]).parent().unwrap();
        assert_eq!(std::fs::metadata(folder).unwrap().permissions().mode() & 0o077, 0);
        assert_ne!(fit_graph(&["-filter_complex", &graph]).unwrap().args[1], fitted.args[1]);
    }
}
