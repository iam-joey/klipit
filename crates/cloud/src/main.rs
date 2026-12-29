//! `clipkit-cloud`: the gateway of Clipkit Cloud. Run it with the data folder, the web UI and `clipkit-server` at hand.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use clap::{Parser, Subcommand};
use clipkit_cloud::auth::Signups;
use clipkit_cloud::{routes, workers, Config, Gateway};

#[derive(Parser)]
#[command(version, about = "Clipkit Cloud: accounts, one worker per user, and the proxy between them.")]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,
    #[arg(long, default_value = "127.0.0.1", env = "CLIPKIT_HOST")]
    host: String,
    #[arg(long, default_value_t = 47900, env = "CLIPKIT_PORT")]
    port: u16,
    /// Where `cloud.db`, the users' folders and the logs are kept.
    #[arg(long, env = "CLIPKIT_DATA_DIR")]
    data: PathBuf,
    /// The built web UI (`dist-web`).
    #[arg(long, env = "CLIPKIT_UI")]
    ui: Option<PathBuf>,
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
    /// Credits a new account starts with.
    #[arg(long, env = "CLIPKIT_SIGNUP_CREDITS", default_value_t = 100)]
    signup_credits: i64,
    /// What a user is charged per unit of what the AI and the machine cost us.
    #[arg(long, env = "CLIPKIT_CREDIT_MARGIN", default_value_t = 3.0)]
    credit_margin: f64,
    /// The most credits one user may spend in 24 hours (default: no cap).
    #[arg(long, env = "CLIPKIT_DAILY_CREDIT_CAP")]
    daily_credit_cap: Option<i64>,
}

#[derive(Subcommand)]
enum Command {
    /// Look at or change a user's credits (the gateway need not be running).
    Credits {
        #[command(subcommand)]
        action: CreditsAction,
    },
}

#[derive(Subcommand)]
enum CreditsAction {
    /// Give a user credits (a negative number takes them away).
    Grant {
        email: String,
        /// How many; `-20` takes 20 away (no `--` needed).
        #[arg(allow_negative_numbers = true)]
        credits: i64,
        #[arg(long)]
        note: Option<String>,
    },
    /// The balance and the last lines of a user's history.
    Show { email: String },
}

fn credits_command(data: &std::path::Path, action: CreditsAction) -> Result<(), Box<dyn std::error::Error>> {
    let db = clipkit_cloud::db::Db::open(&data.join("cloud.db"))?;
    let (email, user) = {
        let email = match &action {
            CreditsAction::Grant { email, .. } | CreditsAction::Show { email } => clipkit_cloud::auth::clean_email(email).ok_or("that is not an email address")?,
        };
        let user = db.user_id_of_email(&email)?.ok_or_else(|| format!("there is no account for {email}"))?;
        (email, user)
    };
    if let CreditsAction::Grant { credits, note, .. } = &action {
        let balance = db.credit_grant(user, *credits, "grant", note.as_deref(), routes::now())?;
        println!("{email} now has {balance} credits.");
        return Ok(());
    }
    println!("{email}: {} credits ({} held for running jobs)", db.credit_balance(user)?, db.credit_held(user)?);
    for entry in db.credit_history(user, 10)? {
        println!("  {:>6}  {:<7} {}  {}", entry.delta, entry.kind, entry.job_id.as_deref().map(|job| format!("job {job}")).unwrap_or_default(), entry.detail["note"].as_str().unwrap_or_default());
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into())).init();
    let args = Args::parse();
    if let Some(Command::Credits { action }) = args.command {
        return credits_command(&args.data, action);
    }
    let Some(ui) = args.ui else { return Err("--ui <folder> (or CLIPKIT_UI) is needed to run the gateway".into()) };
    let listener = tokio::net::TcpListener::bind((args.host.as_str(), args.port)).await?;
    let address = listener.local_addr()?;
    let config = Config {
        data: args.data,
        ui,
        public_url: args.public_url.filter(|url| !url.trim().is_empty()).map(|url| url.trim_end_matches('/').to_string()),
        trust_proxy: args.trust_proxy,
        server_bin: args.server_bin,
        signups: args.signups,
        invite_codes: args.invite_codes.split(',').map(str::trim).filter(|code| !code.is_empty()).map(str::to_string).collect(),
        worker_idle: Duration::from_secs(args.worker_idle),
        max_heavy_jobs: args.max_heavy_jobs,
        slot_poll: Duration::from_secs(args.slot_poll),
        // The workers estimate in credits, so they need the margin the gateway charges with, however it was set.
        worker_env: workers::passthrough_env(std::env::vars()).into_iter().filter(|(name, _)| name != "CLIPKIT_CREDIT_MARGIN").chain([("CLIPKIT_CREDIT_MARGIN".to_string(), args.credit_margin.to_string())]).collect(),
        worker_start_timeout: Duration::from_secs(90),
        credits: clipkit_cloud::credits::CreditsConfig { signup: args.signup_credits, margin: args.credit_margin, daily_cap: args.daily_credit_cap.filter(|cap| *cap > 0) },
    };
    if !config.ui.join("index.html").is_file() {
        eprintln!("Note: {} has no index.html. Build the web UI (npm run build:web in apps/web) or pass --ui <folder>.", config.ui.display());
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
