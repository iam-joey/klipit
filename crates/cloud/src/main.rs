//! `clipkit-cloud`: the gateway of Clipkit Cloud. Run it with the data folder, the web UI and `clipkit-server` at hand.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use clap::Parser;
use clipkit_cloud::auth::Signups;
use clipkit_cloud::{routes, workers, Config, Gateway};

#[derive(Parser)]
#[command(version, about = "Clipkit Cloud: accounts, one worker per user, and the proxy between them.")]
struct Args {
    #[arg(long, default_value = "127.0.0.1", env = "CLIPKIT_HOST")]
    host: String,
    #[arg(long, default_value_t = 47900, env = "CLIPKIT_PORT")]
    port: u16,
    /// Where `cloud.db`, the users' folders and the logs are kept.
    #[arg(long, env = "CLIPKIT_DATA_DIR")]
    data: PathBuf,
    /// The built web UI (`dist-web`).
    #[arg(long, env = "CLIPKIT_UI")]
    ui: PathBuf,
    /// `https://clipkit.example.com`, the address people use.
    #[arg(long, env = "CLIPKIT_PUBLIC_URL")]
    public_url: Option<String>,
    /// Believe `X-Forwarded-For/-Host/-Proto` (only behind a proxy you run that sets them).
    #[arg(long, env = "CLIPKIT_TRUST_PROXY")]
    trust_proxy: bool,
    /// The `clipkit-server` program the workers run.
    #[arg(long, env = "CLIPKIT_SERVER_BIN", default_value = "clipkit-server")]
    server_bin: PathBuf,
    /// open, invite or closed.
    #[arg(long, env = "CLIPKIT_SIGNUPS", default_value = "invite")]
    signups: Signups,
    /// Comma-separated invite codes.
    #[arg(long, env = "CLIPKIT_INVITE_CODES", hide_env_values = true, default_value = "")]
    invite_codes: String,
    /// Seconds without a request or a running job before a worker is stopped.
    #[arg(long, env = "CLIPKIT_WORKER_IDLE", default_value_t = 900)]
    worker_idle: u64,
    /// Videos being processed at once, all users together.
    #[arg(long, env = "CLIPKIT_MAX_HEAVY_JOBS", default_value_t = 2)]
    max_heavy_jobs: usize,
    /// Seconds a slot request is held before it answers "not yet".
    #[arg(long, env = "CLIPKIT_SLOT_POLL", default_value_t = 20)]
    slot_poll: u64,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into())).init();
    let args = Args::parse();
    let listener = tokio::net::TcpListener::bind((args.host.as_str(), args.port)).await?;
    let address = listener.local_addr()?;
    let config = Config {
        data: args.data,
        ui: args.ui,
        public_url: args.public_url.filter(|url| !url.trim().is_empty()).map(|url| url.trim_end_matches('/').to_string()),
        trust_proxy: args.trust_proxy,
        server_bin: args.server_bin,
        signups: args.signups,
        invite_codes: args.invite_codes.split(',').map(str::trim).filter(|code| !code.is_empty()).map(str::to_string).collect(),
        worker_idle: Duration::from_secs(args.worker_idle),
        max_heavy_jobs: args.max_heavy_jobs,
        slot_poll: Duration::from_secs(args.slot_poll),
        worker_env: workers::passthrough_env(std::env::vars()),
        worker_start_timeout: Duration::from_secs(90),
    };
    if !config.ui.join("index.html").is_file() {
        eprintln!("Note: {} has no index.html. Build the web UI (npm run build:web in apps/desktop) or pass --ui <folder>.", config.ui.display());
    }
    if config.signups == Signups::Invite && config.invite_codes.is_empty() {
        eprintln!("Note: sign-ups need an invite code and CLIPKIT_INVITE_CODES is empty, so nobody can sign up.");
    }
    let gateway = Gateway::new(config, address.port())?;
    gateway.spawn_keeper();
    println!("Clipkit Cloud is at http://{address}/");
    tracing::info!(%address, "the gateway is listening");
    let serve = axum::serve(listener, routes::router(gateway.clone()).into_make_service_with_connect_info::<SocketAddr>());
    tokio::select! {
        result = serve => result?,
        _ = shutdown_signal() => tracing::info!("shutting down"),
    }
    gateway.workers.stop_all().await;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("a SIGTERM handler");
        tokio::select! { _ = ctrl_c => {}, _ = term.recv() => {} }
    }
    #[cfg(not(unix))]
    ctrl_c.await;
}
