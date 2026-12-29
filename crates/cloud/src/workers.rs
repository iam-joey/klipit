//! The workers: one `clipkit-server` per signed-in user, each with its own `CLIPKIT_HOME`, a port on this machine only and a token of
//! its own. Started on the first request, stopped when idle, started again if it died, all stopped when the gateway ends.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::process::{Child, Command};

use crate::auth::{random_hex, same};
use crate::proxy::{self, Client};
use crate::slots::Slots;

/// What to run and how.
#[derive(Clone)]
pub struct WorkerConfig {
    pub server_bin: PathBuf,
    /// `<data>`: the homes are `<data>/users/<id>`, the logs `<data>/logs`.
    pub data: PathBuf,
    pub ui: Option<PathBuf>,
    pub idle: Duration,
    /// The operator's variables the workers get (see [`passthrough_env`]).
    pub env: Vec<(String, String)>,
    pub public_url: Option<String>,
    /// How long a worker may take to answer `/api/health` after it started.
    pub start_timeout: Duration,
}

/// Other variables the workers get besides `CLIPKIT_*` ones.
const PASS: &[&str] = &["PATH", "HOME", "LANG", "LC_ALL", "TMPDIR", "SSL_CERT_FILE", "SSL_CERT_DIR", "RUST_LOG", "ANTHROPIC_API_KEY", "GEMINI_API_KEY", "OPENROUTER_API_KEY", "DEEPGRAM_API_KEY", "OPENAI_API_KEY"];
/// The gateway's own settings and the ones the gateway sets per worker: never handed on.
const HOLD_BACK: &[&str] = &[
    "CLIPKIT_DATA_DIR", "CLIPKIT_HOME", "CLIPKIT_TOKEN", "CLIPKIT_HOST", "CLIPKIT_PORT", "CLIPKIT_UI", "CLIPKIT_MODE", "CLIPKIT_GATEWAY_URL", "CLIPKIT_SIGNUPS", "CLIPKIT_INVITE_CODES",
    "CLIPKIT_SERVER_BIN", "CLIPKIT_WORKER_IDLE", "CLIPKIT_MAX_HEAVY_JOBS", "CLIPKIT_TRUST_PROXY", "CLIPKIT_PUBLIC_URL", "CLIPKIT_SLOT_POLL", "CLIPKIT_STORAGE_PREFIX", "CLIPKIT_SIGNUP_CREDITS", "CLIPKIT_DAILY_CREDIT_CAP",
];

/// The operator's environment a worker may see: the API keys and the passphrase, the tools' places, the `CLIPKIT_*` settings that are
/// not the gateway's. Everything else (the gateway's invite codes, for one) stays out.
pub fn passthrough_env(vars: impl Iterator<Item = (String, String)>) -> Vec<(String, String)> {
    vars.filter(|(name, _)| PASS.contains(&name.as_str()) || (name.starts_with("CLIPKIT_") && !HOLD_BACK.contains(&name.as_str()))).collect()
}

pub struct Worker {
    pub user_id: i64,
    pub port: u16,
    token: String,
    pub home: PathBuf,
    child: Mutex<Child>,
    pid: Option<u32>,
    last_used: Mutex<Instant>,
    inflight: AtomicUsize,
}

impl Worker {
    pub fn token(&self) -> &str {
        &self.token
    }

    fn touch(&self) {
        *self.last_used.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Instant::now();
    }

    fn idle_for(&self) -> Duration {
        self.last_used.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).elapsed()
    }

    fn exited(&self) -> bool {
        !matches!(self.child.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).try_wait(), Ok(None))
    }

    /// Asks the server to end (like Ctrl-C, which it saves its work on), and kills it when it does not.
    async fn stop(&self) {
        #[cfg(unix)]
        if let Some(pid) = self.pid {
            // SAFETY: plain signal to our own child's process id.
            unsafe { libc::kill(pid as libc::pid_t, libc::SIGINT) };
        }
        let deadline = Instant::now() + Duration::from_secs(8);
        while !self.exited() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if !self.exited() {
            let _ = self.child.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).start_kill();
        }
    }
}

/// A request in flight on a worker: while one is held the worker is not idle. Dropping it counts as use.
pub struct Lease {
    worker: Arc<Worker>,
}

impl Lease {
    fn new(worker: Arc<Worker>) -> Lease {
        worker.inflight.fetch_add(1, Ordering::SeqCst);
        worker.touch();
        Lease { worker }
    }

    pub fn worker(&self) -> &Worker {
        &self.worker
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.worker.inflight.fetch_sub(1, Ordering::SeqCst);
        self.worker.touch();
    }
}

pub struct Manager {
    config: WorkerConfig,
    gateway_port: u16,
    client: Client,
    slots: Arc<Slots>,
    workers: Mutex<HashMap<i64, Arc<Worker>>>,
    /// One lock per user, so that two first requests start one worker, and other users are not held up.
    starting: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>,
}

impl Manager {
    pub fn new(config: WorkerConfig, gateway_port: u16, client: Client, slots: Arc<Slots>) -> Arc<Manager> {
        Arc::new(Manager { config, gateway_port, client, slots, workers: Mutex::new(HashMap::new()), starting: Mutex::new(HashMap::new()) })
    }

    fn workers(&self) -> std::sync::MutexGuard<'_, HashMap<i64, Arc<Worker>>> {
        self.workers.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The user's worker, started now if it is not running. Held until the request is done.
    pub async fn ensure(&self, user_id: i64) -> Result<Lease, String> {
        if let Some(lease) = self.lease_running(user_id) {
            return Ok(lease);
        }
        let lock = self.starting.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).entry(user_id).or_default().clone();
        let _starting = lock.lock().await;
        if let Some(lease) = self.lease_running(user_id) {
            return Ok(lease);
        }
        let mut last_error = String::new();
        for _ in 0..2 {
            match self.start(user_id).await {
                Ok(worker) => {
                    // The lease is made under the same lock that lets the idle check remove the worker: it cannot go in between.
                    let mut workers = self.workers();
                    workers.insert(user_id, worker.clone());
                    return Ok(Lease::new(worker));
                }
                Err(error) => last_error = error,
            }
        }
        Err(last_error)
    }

    fn lease_running(&self, user_id: i64) -> Option<Lease> {
        let mut workers = self.workers();
        let worker = workers.get(&user_id)?.clone();
        if worker.exited() {
            workers.remove(&user_id);
            self.slots.free_user(user_id);
            return None;
        }
        Some(Lease::new(worker))
    }

    async fn start(&self, user_id: i64) -> Result<Arc<Worker>, String> {
        let home = self.config.data.join("users").join(user_id.to_string());
        std::fs::create_dir_all(&home).map_err(|error| format!("cannot make {}: {error}", home.display()))?;
        // The operator's model list (written by the Docker entrypoint) is every new person's too.
        let (shared, own) = (self.config.data.join("providers.json"), home.join("providers.json"));
        if shared.is_file() && !own.exists() {
            let _ = std::fs::copy(&shared, &own);
        }
        let logs = self.config.data.join("logs");
        std::fs::create_dir_all(&logs).map_err(|error| error.to_string())?;
        let log = std::fs::OpenOptions::new().create(true).append(true).open(logs.join(format!("worker-{user_id}.log"))).map_err(|error| error.to_string())?;
        let port = free_port()?;
        let token = random_hex::<24>();

        let mut command = Command::new(&self.config.server_bin);
        command.arg("--host").arg("127.0.0.1").arg("--port").arg(port.to_string());
        if let Some(ui) = &self.config.ui {
            command.arg("--ui").arg(ui);
        }
        command
            .env_clear()
            .envs(self.config.env.iter().map(|(name, value)| (name, value)))
            .env("CLIPKIT_HOME", &home)
            .env("CLIPKIT_TOKEN", &token)
            .env("CLIPKIT_MODE", "cloud")
            // Object storage (when the operator set CLIPKIT_STORAGE=s3): this user's keys in the bucket all start with `users/<id>`.
            .env("CLIPKIT_STORAGE_PREFIX", format!("users/{user_id}"))
            .env("CLIPKIT_GATEWAY_URL", format!("http://127.0.0.1:{}", self.gateway_port))
            // The gateway is the proxy in front of the worker and always sets the forwarding headers itself.
            .env("CLIPKIT_TRUST_PROXY", "true")
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(|error| error.to_string())?)
            .stderr(log)
            .kill_on_drop(true);
        if let Some(url) = &self.config.public_url {
            command.env("CLIPKIT_PUBLIC_URL", url);
        }
        #[cfg(target_os = "linux")]
        // SAFETY: only async-signal-safe prctl between fork and exec. The worker dies with the gateway even if that was killed.
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
        let child = command.spawn().map_err(|error| format!("cannot start {}: {error}", self.config.server_bin.display()))?;
        let worker = Arc::new(Worker { user_id, port, token, home, pid: child.id(), child: Mutex::new(child), last_used: Mutex::new(Instant::now()), inflight: AtomicUsize::new(0) });

        let deadline = Instant::now() + self.config.start_timeout;
        loop {
            if proxy::status_of(&self.client, port, "/api/health", Some(worker.token())).await == Some(200) {
                tracing::info!(user_id, port, "a worker is up");
                return Ok(worker);
            }
            if worker.exited() || Instant::now() > deadline {
                worker.stop().await;
                return Err(format!("the worker of user {user_id} did not start (see logs/worker-{user_id}.log)"));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// The user whose worker has this token (the worker is calling the gateway).
    pub fn user_of_token(&self, token: &str) -> Option<i64> {
        self.workers().values().find(|worker| same(worker.token(), token)).map(|worker| worker.user_id)
    }

    pub fn running(&self) -> Vec<(i64, u16)> {
        let mut list: Vec<_> = self.workers().values().map(|worker| (worker.user_id, worker.port)).collect();
        list.sort();
        list
    }

    /// One round of the keeper: forgets workers that died (freeing their slots), stops the ones idle for too long. A worker that says it is
    /// busy (a fetch or a pick runs on it, which hold no slot) is not stopped: it counts as used.
    pub async fn tend(&self) {
        let mut to_stop = Vec::new();
        let mut candidates = Vec::new();
        {
            let mut workers = self.workers();
            let ids: Vec<i64> = workers.keys().copied().collect();
            for id in ids {
                let worker = workers[&id].clone();
                if worker.exited() {
                    workers.remove(&id);
                    self.slots.free_user(id);
                    tracing::warn!(user_id = id, "a worker died");
                } else if self.is_idle(&worker) {
                    candidates.push(worker);
                }
            }
        }
        // Asked outside the lock: the worker answers over the network.
        let mut quiet = Vec::new();
        for worker in candidates {
            if proxy::is_busy(&self.client, worker.port, worker.token()).await {
                worker.touch();
            } else {
                quiet.push(worker);
            }
        }
        if !quiet.is_empty() {
            let mut workers = self.workers();
            for worker in quiet {
                // Looked at again under the lock that `ensure` takes: a request that came meanwhile keeps the worker.
                let same = workers.get(&worker.user_id).is_some_and(|now| Arc::ptr_eq(now, &worker));
                if same && self.is_idle(&worker) {
                    workers.remove(&worker.user_id);
                    self.slots.free_user(worker.user_id);
                    tracing::info!(user_id = worker.user_id, "a worker is idle: stopping it");
                    to_stop.push(worker);
                }
            }
        }
        let stops: Vec<_> = to_stop.into_iter().map(|worker| tokio::spawn(async move { worker.stop().await })).collect();
        for stop in stops {
            let _ = stop.await;
        }
    }

    fn is_idle(&self, worker: &Worker) -> bool {
        worker.inflight.load(Ordering::SeqCst) == 0 && worker.idle_for() >= self.config.idle && self.slots.held_by(worker.user_id) == 0
    }

    /// The gateway is ending: stop every worker.
    pub async fn stop_all(&self) {
        let all: Vec<Arc<Worker>> = self.workers().drain().map(|(_, worker)| worker).collect();
        for worker in &all {
            self.slots.free_user(worker.user_id);
        }
        let stops: Vec<_> = all.into_iter().map(|worker| tokio::spawn(async move { worker.stop().await })).collect();
        for stop in stops {
            let _ = stop.await;
        }
    }
}

/// A port nobody listens on now (asked from the system, and given back to the worker straight away).
fn free_port() -> Result<u16, String> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|error| error.to_string())?;
    listener.local_addr().map(|address| address.port()).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workers_get_the_keys_and_settings_but_not_the_gateways_secrets() {
        let vars = [
            ("PATH", "/bin"),
            ("DEEPGRAM_API_KEY", "dg"),
            ("ANTHROPIC_API_KEY", "an"),
            ("CLIPKIT_SECRETS_PASSPHRASE", "p"),
            ("CLIPKIT_RESOURCES", "/opt/clipkit"),
            ("CLIPKIT_FFMPEG", "/opt/bin/ffmpeg"),
            ("CLIPKIT_YTDLP", "/opt/bin/yt-dlp"),
            ("CLIPKIT_MODELS_DIR", "/srv/clipkit-models"),
            ("CLIPKIT_INVITE_CODES", "alpha"),
            ("CLIPKIT_TOKEN", "t"),
            ("CLIPKIT_DATA_DIR", "/data"),
            ("SOMETHING_ELSE", "x"),
        ];
        let passed = passthrough_env(vars.iter().map(|(a, b)| (a.to_string(), b.to_string())));
        let names: Vec<&str> = passed.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["PATH", "DEEPGRAM_API_KEY", "ANTHROPIC_API_KEY", "CLIPKIT_SECRETS_PASSPHRASE", "CLIPKIT_RESOURCES", "CLIPKIT_FFMPEG", "CLIPKIT_YTDLP", "CLIPKIT_MODELS_DIR"]);
    }
}
