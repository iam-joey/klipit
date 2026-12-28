//! `clipkit-server`: Clipkit as a web app. Run it and open the address it prints.

use std::net::ToSocketAddrs;
use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;
use clipkit_app::{Config, Core, Host};
use clipkit_instagram::service::WebLogin;
use clipkit_server::dispatch::CoreBackend;
use clipkit_server::events::{Broadcast, WebBrowser};
use clipkit_server::{default_roots, is_loopback, router, AppState};

#[derive(Parser)]
#[command(version, about = "Clipkit as a web app: the engine behind an HTTP API, serving the web UI.")]
struct Args {
    /// The address to listen on. Anything but this machine needs a token.
    #[arg(long, default_value = "127.0.0.1", env = "CLIPKIT_HOST")]
    host: String,
    #[arg(long, default_value_t = 47820, env = "CLIPKIT_PORT")]
    port: u16,
    /// The folder of the built web UI (`npm run build:web` in apps/desktop makes `dist-web`).
    #[arg(long, env = "CLIPKIT_UI")]
    ui: Option<PathBuf>,
    /// The token every request needs (`Authorization: Bearer`, or the cookie that opening `/?token=...` sets). Made up and printed
    /// when the server listens beyond this machine and none is given.
    #[arg(long, env = "CLIPKIT_TOKEN", hide_env_values = true)]
    token: Option<String>,
    /// The address this server is reached at from outside (`https://clipkit.example.com`): the Facebook login comes back to
    /// `<public-url>/instagram/callback`, which has to be in the Meta app, and which the server answers itself.
    #[arg(long, env = "CLIPKIT_PUBLIC_URL")]
    public_url: Option<String>,
    /// Without --public-url: take the address from the request (`Host`, `X-Forwarded-Proto`, `X-Forwarded-Host`). Only behind a reverse
    /// proxy you control that sets them; otherwise anyone can make the login come back to an address of their choosing.
    #[arg(long, env = "CLIPKIT_TRUST_PROXY")]
    trust_proxy: bool,
    /// A web page's address that may call the API from the browser (CORS). None by default: no page of another site may.
    #[arg(long = "cors-origin")]
    cors_origins: Vec<String>,
}

fn default_ui() -> PathBuf {
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join("ui")));
    match beside {
        Some(dir) if dir.join("index.html").is_file() => dir,
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/dist-web"),
    }
}

fn random_token() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 24];
    let filled = std::fs::File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut bytes)).is_ok();
    if !filled {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
        bytes[..16].copy_from_slice(&now.to_le_bytes());
        bytes[16..].copy_from_slice(&u64::from(std::process::id()).to_le_bytes());
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[tokio::main]
async fn main() -> anyhow_free::Result {
    let mut args = Args::parse();
    // An empty CLIPKIT_TOKEN (compose passes one when none is set) is no token.
    args.token = args.token.take().filter(|token| !token.trim().is_empty());
    clipkit_engine::logging::init("clipkit-server");
    let version = env!("CARGO_PKG_VERSION").to_string();
    clipkit_engine::logging::log_start(clipkit_engine::brand::name(), &version);

    let addresses: Vec<_> = (args.host.as_str(), args.port).to_socket_addrs()?.collect();
    let local_only = addresses.iter().all(|address| address.ip().is_loopback()) && is_loopback(&args.host);
    let generated = args.token.is_none() && !local_only;
    let token = args.token.clone().or_else(|| generated.then(random_token));

    // Object storage (CLIPKIT_STORAGE=s3): a wrong setting stops the server here, rather than keeping videos on its disk without a word.
    if let Err(problem) = clipkit_engine::objects::check_config() {
        eprintln!("{} {}", problem.message, problem.fix.as_deref().unwrap_or_default());
        std::process::exit(2);
    }

    let ui_dir = args.ui.clone().unwrap_or_else(default_ui);
    if !ui_dir.join("index.html").is_file() {
        eprintln!("Note: {} has no index.html. Build the web UI (npm run build:web in apps/desktop) or pass --ui <folder>.", ui_dir.display());
    }

    let events = Arc::new(Broadcast::default());
    let host = Host::new(events.clone(), Arc::new(WebBrowser(events.clone())));
    let core = Arc::new(Core::start(Config { version: version.clone(), web: Some(WebLogin { public_url: args.public_url.clone(), trust_proxy: args.trust_proxy, port: args.port }) }, host)?);

    // With object storage: delete sources kept long enough and trim the disk cache, now and then every day.
    clipkit_engine::objects::start_maintenance();

    // Without a token, only a page that reached this machine by its own name may ask: not one that points its name at it.
    let allowed_hosts = (token.is_none()).then(|| {
        let mut names = vec!["localhost".to_string(), "127.0.0.1".to_string(), "::1".to_string(), args.host.to_ascii_lowercase()];
        if let Some(url) = &args.public_url {
            let rest = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
            names.push(rest.split('/').next().unwrap_or_default().rsplit_once(':').map_or(rest.split('/').next().unwrap_or_default(), |(host, _)| host).to_ascii_lowercase());
        }
        names
    });
    let state = AppState {
        backend: Arc::new(CoreBackend(core.clone())),
        events,
        token: token.clone(),
        ui_dir,
        roots: default_roots(),
        uploads: clipkit_app::uploads_dir(),
        version,
        allowed_hosts,
        trust_proxy: args.trust_proxy,
        cors_origins: args.cors_origins.clone(),
    };

    let listener = tokio::net::TcpListener::bind((args.host.as_str(), args.port)).await?;
    let address = listener.local_addr()?;
    let shown = if address.ip().is_unspecified() { "localhost".to_string() } else { args.host.clone() };
    match (&token, generated) {
        (Some(token), true) => println!("Clipkit is at http://{shown}:{}/?token={token}\nThe token is made up for this run; set CLIPKIT_TOKEN to keep one.", address.port()),
        (Some(_), false) => println!("Clipkit is at http://{shown}:{}/ (open it once as /?token=<your token>)", address.port()),
        _ => println!("Clipkit is at http://{shown}:{}/", address.port()),
    }
    tracing::info!(%address, token = token.is_some(), "the web server is listening");
    axum::serve(listener, router(state)).with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; }).await?;
    core.shut_down();
    Ok(())
}

/// `main` that can end with any error and print it.
mod anyhow_free {
    pub type Result = std::result::Result<(), Box<dyn std::error::Error>>;
}
