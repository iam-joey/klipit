//! Clipkit Cloud's gateway: accounts and sign-in, one `clipkit-server` worker per user, the proxy to them, and the heavy-job slots.
//! The design is in `docs/cloud-foundation.md`.

pub mod auth;
pub mod credits;
pub mod db;
pub mod proxy;
pub mod routes;
pub mod slots;
pub mod workers;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use auth::{RateLimit, Signups};
use db::Db;
use slots::Slots;
use workers::{Manager, WorkerConfig};

/// Everything the gateway is told (flags and environment, read in `main.rs`; tests make it by hand).
#[derive(Clone)]
pub struct Config {
    /// `<data>`: `cloud.db`, `users/<id>` (the workers' homes) and `logs`.
    pub data: PathBuf,
    /// The built web UI, served at `/`.
    pub ui: PathBuf,
    /// `https://clipkit.example.com`: decides the cookie's `Secure` and the address the workers tell Facebook.
    pub public_url: Option<String>,
    /// A proxy in front sets `X-Forwarded-For`, `-Host` and `-Proto`, and they may be believed.
    pub trust_proxy: bool,
    pub server_bin: PathBuf,
    pub signups: Signups,
    pub invite_codes: Vec<String>,
    pub worker_idle: Duration,
    pub max_heavy_jobs: usize,
    /// How long `POST /internal/slot` is held before it answers "not yet".
    pub slot_poll: Duration,
    /// The environment the workers get.
    pub worker_env: Vec<(String, String)>,
    pub worker_start_timeout: Duration,
    /// Credits: the sign-up gift, the margin and the daily cap.
    pub credits: credits::CreditsConfig,
}

pub struct Gateway {
    pub config: Config,
    pub db: Db,
    pub workers: Arc<Manager>,
    pub slots: Arc<Slots>,
    pub client: proxy::Client,
    pub login_by_email: RateLimit,
    pub login_by_ip: RateLimit,
    pub signup_by_ip: RateLimit,
    /// A hash to check a password against when the email is unknown, so that both cases take the same time.
    pub dummy_hash: String,
}

impl Gateway {
    /// `gateway_port` is where this gateway listens: the workers are told it (`CLIPKIT_GATEWAY_URL`).
    pub fn new(config: Config, gateway_port: u16) -> Result<Arc<Gateway>, String> {
        std::fs::create_dir_all(&config.data).map_err(|error| format!("cannot use the data folder {}: {error}", config.data.display()))?;
        let db = Db::open(&config.data.join("cloud.db")).map_err(|error| format!("cannot open cloud.db: {error}"))?;
        Gateway::with_db(config, db, gateway_port)
    }

    pub fn with_db(config: Config, db: Db, gateway_port: u16) -> Result<Arc<Gateway>, String> {
        let client = proxy::new_client();
        let slots = Arc::new(Slots::new(config.max_heavy_jobs));
        let worker_config = WorkerConfig {
            server_bin: config.server_bin.clone(),
            data: config.data.clone(),
            ui: Some(config.ui.clone()),
            idle: config.worker_idle,
            env: config.worker_env.clone(),
            public_url: config.public_url.clone(),
            start_timeout: config.worker_start_timeout,
        };
        let workers = Manager::new(worker_config, gateway_port, client.clone(), slots.clone());
        Ok(Arc::new(Gateway {
            db,
            workers,
            slots,
            client,
            login_by_email: RateLimit::new(5, 15 * 60),
            login_by_ip: RateLimit::new(30, 15 * 60),
            signup_by_ip: RateLimit::new(20, 60 * 60),
            dummy_hash: auth::hash_password("not a real password").map_err(|error| format!("argon2: {error}"))?,
            config,
        }))
    }

    /// The background keeper: ends idle workers, forgets dead ones and stale slots, deletes old sessions. Runs until the program ends.
    pub fn spawn_keeper(self: &Arc<Self>) {
        let gateway = self.clone();
        let tick = (gateway.config.worker_idle / 4).clamp(Duration::from_millis(100), Duration::from_secs(1));
        tokio::spawn(async move {
            let mut purged = std::time::Instant::now();
            loop {
                tokio::time::sleep(tick).await;
                gateway.workers.tend().await;
                gateway.slots.sweep();
                if purged.elapsed() > Duration::from_secs(3600) {
                    purged = std::time::Instant::now();
                    let _ = gateway.db.delete_expired_sessions(routes::now());
                    let _ = gateway.db.credit_prune(routes::now() - 7 * 24 * 3600);
                }
            }
        });
    }
}
