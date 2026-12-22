//! The person's Meta app, the Facebook login and the connected Instagram accounts.
//!
//! The App ID and App Secret and each account's Page token live in the Keychain (see [`crate::secrets`]); what is not secret (the account's
//! user name, picture, the Page it is linked to) is kept in `instagram.json` in Clipkit's home folder.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use clipkit_engine::export::Cancel;
use clipkit_engine::paths;
use clipkit_engine::problem::{Code, Problem};
use serde::{Deserialize, Serialize};

use crate::graph::{pairs, Client, Failure, GraphSettings, PageInfo, GRAPH_VERSION};
use crate::secrets::{page_token_account, SecretStore, ADS_TOKEN, APP_ID, APP_SECRET};

/// How long the app waits for the person to finish logging in in the browser.
const LOGIN_WAIT: Duration = Duration::from_secs(5 * 60);

/// One connected Instagram account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub ig_user_id: String,
    pub username: String,
    pub picture: Option<String>,
    pub page_id: String,
    pub page_name: String,
    /// The account's login stopped working: it has to be connected again.
    #[serde(default)]
    pub needs_reconnect: bool,
    /// The login works for posting but was made before Clipkit asked to read the numbers of a Reel (`instagram_manage_insights`): connecting
    /// again gives that permission. Posting is not affected.
    #[serde(default)]
    pub needs_stats_reconnect: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    accounts: Vec<Account>,
}

/// What the Settings screen shows.
#[derive(Debug, Clone, Serialize)]
pub struct Status {
    /// What the person pastes into their Meta app.
    pub redirect_url: String,
    pub app_id: Option<String>,
    /// Whether an App Secret is saved (it is never sent to the window).
    pub has_secret: bool,
    pub accounts: Vec<Account>,
    /// The practice mode: a stand-in for Meta, nothing really posted.
    pub practice: bool,
    pub scopes: Vec<&'static str>,
    /// Whether Facebook can send the browser back to `redirect_url` (https, or this machine). When not, `redirect_problem` says why and how to fix it.
    pub redirect_ok: bool,
    pub redirect_problem: Option<String>,
    /// The server answers the login itself (the web app), instead of the desktop app's own listener.
    pub web: bool,
}

/// How the web app is reached, for the Facebook login's way back.
#[derive(Debug, Clone, Default)]
pub struct WebLogin {
    /// `--public-url`: where the server is reached from outside (`https://clipkit.example.com`).
    pub public_url: Option<String>,
    /// `--trust-proxy`: a reverse proxy sets `X-Forwarded-Proto`/`Host`, so the address of the request may stand in for `public_url`.
    pub trust_proxy: bool,
    /// The port the server itself listens on (the address used when it is only reached on this machine).
    pub port: u16,
}

/// How a request reached the server: its address as the browser typed it, and whether a trusted proxy vouched for it.
#[derive(Debug, Clone)]
struct Origin {
    url: String,
    trusted: bool,
}

/// What Facebook's way back shows the person.
#[derive(Debug, Clone, PartialEq)]
pub struct LoginPage {
    pub status: u16,
    pub connected: bool,
    pub title: String,
    pub text: String,
}

/// A login waiting for Facebook's answer in the web app.
struct Pending {
    state: String,
    code_tx: Option<std::sync::mpsc::Sender<Result<String, Problem>>>,
    done_rx: Option<std::sync::mpsc::Receiver<Result<usize, String>>>,
}

pub struct Instagram {
    pub client: Client,
    pub secrets: Arc<dyn SecretStore>,
    file: PathBuf,
    accounts: Mutex<()>,
    practice: bool,
    /// The port the login listens on (tests use others, so that they can run side by side).
    port: u16,
    /// The address Facebook sends the browser back to, when it is not `localhost:<port>` (the web app behind a public address).
    redirect: Option<String>,
    /// The web app: the login's way back is a route of the server, answered in this process (see [`Instagram::complete_login`]).
    web: Option<WebLogin>,
    origin: Mutex<Option<Origin>>,
    pending: Mutex<Option<Pending>>,
}

fn refused(message: impl Into<String>) -> Problem {
    Problem::new(Code::BadInput, message)
}

/// What a failed call means to the person.
pub fn problem_of(failure: &Failure) -> Problem {
    let message = failure.message().to_string();
    match failure {
        Failure::Login(_) => Problem::new(Code::KeyRefused, message).fix("Connect the account again in Settings."),
        Failure::Temporary { .. } => Problem::new(Code::ServiceDown, message).fix("Try again in a little while."),
        Failure::Permanent(_) | Failure::ContainerGone(_) => Problem::new(Code::Refused, message),
        Failure::Unsure(_) => Problem::new(Code::Unexpected, message),
    }
}

impl Instagram {
    /// The real thing: Meta's servers, the Mac's Keychain.
    pub fn new(secrets: Arc<dyn SecretStore>) -> Self {
        Self::with(Client::new(GraphSettings::new(GRAPH_VERSION)), secrets, paths::home().join("instagram.json"), false)
    }

    /// The practice mode: a stand-in for Meta, kept in memory, its own accounts file. Nothing is posted and nothing reaches the Keychain.
    pub fn practice(base: &str, secrets: Arc<dyn SecretStore>) -> Self {
        let mut settings = GraphSettings::at(GRAPH_VERSION, base);
        // Slow enough that the progress bar can be watched: the upload takes a few seconds and Instagram "processes" for a few more.
        settings.poll_every = Duration::from_secs(1);
        settings.upload_takes = Some(Duration::from_secs(4));
        let instagram = Self::with(Client::new(settings), secrets, paths::home().join("instagram-practice.json"), true);
        // Accounts connected in an earlier practice run are kept in the file, but the tokens were only in memory: the stand-in takes any token.
        for account in instagram.accounts() {
            let _ = instagram.secrets.set(&page_token_account(&account.ig_user_id), &crate::fake::page_token(1));
        }
        instagram
    }

    /// With the accounts kept in `file`.
    pub fn with(client: Client, secrets: Arc<dyn SecretStore>, file: PathBuf, practice: bool) -> Self {
        Self { client, secrets, file, accounts: Mutex::new(()), practice, port: crate::REDIRECT_PORT, redirect: None, web: None, origin: Mutex::new(None), pending: Mutex::new(None) }
    }

    pub fn on_port(mut self, port: u16) -> Self {
        self.port = port;
        self
    }

    /// Makes the login come back to `url` (see [`crate::redirect_url_at`]) instead of the localhost address. The app still listens on its own
    /// port: whatever serves `url` has to hand the request on to `http://127.0.0.1:<port>/instagram/callback`.
    pub fn with_redirect_url(mut self, url: String) -> Self {
        self.redirect = Some(url);
        self
    }

    /// The web app: the login comes back to the server's own `/instagram/callback`, answered by [`Self::complete_login`].
    pub fn with_web(mut self, web: WebLogin) -> Self {
        self.web = Some(web);
        self
    }

    /// Says how the request that is being answered reached the server (`https://host`), for the redirect address when there is no
    /// `--public-url`. `trusted`: it comes from a proxy the person said to trust, so its scheme can be believed.
    pub fn note_origin(&self, url: &str, trusted: bool) {
        *self.origin.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Origin { url: url.trim_end_matches('/').to_string(), trusted });
    }

    fn origin(&self) -> Option<Origin> {
        self.origin.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    /// The address the Facebook login sends the browser back to.
    pub fn redirect_url(&self) -> String {
        if let Some(web) = &self.web {
            if let Some(public) = &web.public_url {
                return crate::redirect_url_at(public);
            }
            if web.trust_proxy {
                if let Some(origin) = self.origin().filter(|origin| origin.trusted) {
                    return crate::redirect_url_at(&origin.url);
                }
            }
            return format!("http://localhost:{}{}", web.port, crate::REDIRECT_PATH);
        }
        self.redirect.clone().unwrap_or_else(|| format!("http://localhost:{}{}", self.port, crate::REDIRECT_PATH))
    }

    /// Whether Facebook can use [`Self::redirect_url`]: it accepts https, and plain http only for this machine. Says how to fix it when not.
    pub fn redirect_check(&self) -> Result<(), Problem> {
        let url = self.redirect_url();
        let (scheme, rest) = url.split_once("://").unwrap_or(("http", &url));
        let host = rest.split('/').next().unwrap_or_default();
        let host = host.strip_prefix('[').map_or_else(|| host.rsplit_once(':').map_or(host, |(name, _)| name), |inner| inner.split(']').next().unwrap_or_default());
        let loopback = host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|address| address.is_loopback());
        if scheme.eq_ignore_ascii_case("http") && !loopback {
            return Err(refused(format!("Facebook only accepts https addresses to come back to, and this one is {url}."))
                .fix("Reach Clipkit over https (docs/self-host-https.md: Tailscale HTTPS, or Caddy with your own domain) and start the server with --public-url https://your-address."));
        }
        // On this machine's own address while the browser is somewhere else: Facebook would send it back to the browser's own localhost.
        if let (Some(web), Some(origin)) = (&self.web, self.origin()) {
            let seen = origin.url.split_once("://").map_or(origin.url.as_str(), |(_, rest)| rest);
            let seen = seen.strip_prefix('[').map_or_else(|| seen.rsplit_once(':').map_or(seen, |(name, _)| name), |inner| inner.split(']').next().unwrap_or_default());
            let seen_local = seen.eq_ignore_ascii_case("localhost") || seen.parse::<std::net::IpAddr>().is_ok_and(|address| address.is_loopback());
            if loopback && !seen_local && web.public_url.is_none() {
                return Err(refused("This page was opened from another machine, but Facebook would send the login back to localhost, which is that machine, not this server.")
                    .fix("Start the server with --public-url https://your-address (docs/self-host-https.md), or open Clipkit on this machine at http://localhost."));
            }
        }
        Ok(())
    }

    /// Facebook's way back, in the web app: the page the browser lands on. Checks `state` against the login that waits, hands the code to it,
    /// and waits for the login to end, so that the page can tell the truth.
    pub fn complete_login(&self, query: &std::collections::HashMap<String, String>) -> LoginPage {
        let page = |status: u16, connected: bool, title: &str, text: &str| LoginPage { status, connected, title: title.into(), text: text.into() };
        let done_rx = {
            let mut pending = self.pending.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let Some(waiting) = pending.as_mut() else {
                return page(404, false, "No login is waiting", "Press Connect Instagram in Clipkit, then log in.");
            };
            if query.get("state").map(String::as_str) != Some(waiting.state.as_str()) {
                return page(400, false, "That did not belong to Clipkit", "Close this tab and press Connect Instagram in Clipkit.");
            }
            let Some(code_tx) = waiting.code_tx.take() else {
                return page(409, false, "This login was already used", "Close this tab and go back to Clipkit.");
            };
            let answer = if let Some(error) = query.get("error") {
                let said = query.get("error_description").map_or(error.as_str(), String::as_str);
                Err(Problem::new(Code::Refused, "Facebook did not let Clipkit in.")
                    .fix("Press Connect Instagram again, and tick every Page and permission it asks about.")
                    .detail(crate::redact::clean(said)))
            } else if let Some(code) = query.get("code").filter(|code| !code.is_empty()) {
                crate::redact::know_secret(code);
                Ok(code.clone())
            } else {
                waiting.code_tx = Some(code_tx);
                return page(400, false, "Nothing came back", "Close this tab and try again.");
            };
            let failed = answer.is_err();
            let _ = code_tx.send(answer);
            if failed {
                return page(200, false, "Instagram was not connected", "Go back to Clipkit and try again.");
            }
            waiting.done_rx.take()
        };
        match done_rx.and_then(|rx| rx.recv_timeout(Duration::from_secs(90)).ok()) {
            Some(Ok(_)) => page(200, true, "Instagram is connected", "You can close this tab and go back to Clipkit."),
            Some(Err(why)) => page(200, false, "Instagram was not connected", &why),
            None => page(200, false, "Instagram was not connected", "Clipkit did not finish the login. Go back to Clipkit and try again."),
        }
    }

    pub fn is_practice(&self) -> bool {
        self.practice
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.accounts.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn saved(&self) -> Saved {
        paths::read_json(&self.file).unwrap_or_default()
    }

    fn write(&self, saved: &Saved) -> Result<()> {
        paths::write_atomic(&self.file, &serde_json::to_string_pretty(saved)?)
    }

    pub fn accounts(&self) -> Vec<Account> {
        let _turn = self.lock();
        self.saved().accounts
    }

    pub fn status(&self) -> Status {
        let check = self.redirect_check();
        Status {
            redirect_url: self.redirect_url(),
            app_id: self.secrets.get(APP_ID),
            has_secret: self.secrets.get(APP_SECRET).is_some(),
            accounts: self.accounts(),
            practice: self.practice,
            scopes: crate::SCOPES.to_vec(),
            redirect_ok: check.is_ok(),
            redirect_problem: check.err().map(|problem| match &problem.fix {
                Some(fix) => format!("{} {fix}", problem.message),
                None => problem.message,
            }),
            web: self.web.is_some(),
        }
    }

    /// Keeps the Meta app's keys in the Keychain. An empty secret keeps the one saved.
    pub fn save_app(&self, app_id: &str, app_secret: &str) -> Result<()> {
        let (app_id, app_secret) = (app_id.trim(), app_secret.trim());
        if app_id.is_empty() || !app_id.chars().all(|c| c.is_ascii_digit()) {
            return Err(refused("That does not look like an App ID.").fix("It is a number of about 15 digits, at the top of your app's Settings → Basic page on Meta's website.").into());
        }
        if app_secret.is_empty() && self.secrets.get(APP_SECRET).is_none() {
            return Err(refused("The App Secret is empty.").fix("Press Show next to App Secret on your app's Settings → Basic page, and copy it here.").into());
        }
        if !app_secret.is_empty() && (app_secret.len() < 16 || app_secret.chars().any(|c| !c.is_ascii_alphanumeric())) {
            return Err(refused("That does not look like an App Secret.").fix("It is about 32 letters and digits, with no spaces. Copy it again from Settings → Basic.").into());
        }
        self.secrets.set(APP_ID, app_id)?;
        if !app_secret.is_empty() {
            self.secrets.set(APP_SECRET, app_secret)?;
        }
        tracing::info!("instagram: the Meta app's keys were saved");
        Ok(())
    }

    fn app(&self) -> Result<(String, String)> {
        match (self.secrets.get(APP_ID), self.secrets.get(APP_SECRET)) {
            (Some(id), Some(secret)) => Ok((id, secret)),
            _ => Err(refused("The App ID and App Secret are not saved yet.").fix("Paste both from your Meta app into the boxes above, then press Connect Instagram.").into()),
        }
    }

    /// The Page token of an account.
    pub fn token(&self, ig_user_id: &str) -> Option<String> {
        self.secrets.get(&page_token_account(ig_user_id))
    }

    /// Logs in with Facebook: `open` sends the person's browser to the login dialog (the practice mode sends its own), the localhost address catches
    /// the code, which is swapped for a long-lived login, with which every Facebook Page and the Instagram account linked to it are found and kept.
    /// Returns the accounts, new and refreshed.
    pub fn connect(&self, cancel: &Cancel, open: &dyn Fn(&str) -> Result<()>) -> Result<Vec<Account>> {
        self.connect_with(cancel, open, &crate::SCOPES, false, false)
    }

    /// The same login with `ads_management` and `ads_read` added (asked again even if they were refused before), and the person's long-lived
    /// login kept in the Keychain for the ads calls. This is what "Set up Boost" does; posting and stats keep using the Page tokens.
    pub fn connect_for_ads(&self, cancel: &Cancel, open: &dyn Fn(&str) -> Result<()>) -> Result<Vec<Account>> {
        let scopes: Vec<&str> = crate::SCOPES.iter().chain(crate::ads::ADS_SCOPES.iter()).copied().collect();
        self.connect_with(cancel, open, &scopes, true, true)
    }

    /// The person's login for the ads calls (see [`Self::connect_for_ads`]).
    pub fn ads_token(&self) -> Option<String> {
        self.secrets.get(ADS_TOKEN)
    }

    /// Forgets the ads login (Boost has to be set up again).
    pub fn forget_ads_token(&self) {
        let _ = self.secrets.remove(ADS_TOKEN);
    }

    fn connect_with(&self, cancel: &Cancel, open: &dyn Fn(&str) -> Result<()>, scopes: &[&str], rerequest: bool, keep_user_login: bool) -> Result<Vec<Account>> {
        let (app_id, app_secret) = self.app()?;
        self.redirect_check()?;
        let redirect = self.redirect_url();
        let state = random_hex();
        let (code, done) = if self.web.is_some() {
            let (code_rx, done_tx) = self.register(&state)?;
            let done = Done { instagram: self, tx: Some(done_tx) };
            let url = self.client.login_url_with(&app_id, &redirect, &state, scopes, rerequest);
            if self.practice {
                practice_browser(&url);
            } else {
                open(&url)?;
            }
            (wait_for_answer(&code_rx, cancel)?, Some(done))
        } else {
            let server = tiny_http::Server::http(("127.0.0.1", self.port)).map_err(|error| {
                Problem::new(Code::BadInput, "Clipkit could not listen for Facebook's answer.")
                    .fix("Another program is using it, or a login is already waiting. Close that, then try again.")
                    .detail(error.to_string())
            })?;
            let url = self.client.login_url_with(&app_id, &redirect, &state, scopes, rerequest);
            if self.practice {
                practice_browser(&url);
            } else {
                open(&url)?;
            }
            let code = wait_for_code(&server, &state, cancel)?;
            drop(server);
            (code, None)
        };
        let result = self.finish_login(&app_id, &app_secret, &redirect, &code, keep_user_login);
        if let Some(done) = done {
            done.say(match &result {
                Ok(accounts) => Ok(accounts.len()),
                Err(error) => {
                    let problem = Problem::of(error);
                    Err(match &problem.fix {
                        Some(fix) => format!("{} {fix}", problem.message),
                        None => problem.message,
                    })
                }
            });
        }
        result
    }

    /// Swaps the code for a long-lived login and keeps every Page's account.
    fn finish_login(&self, app_id: &str, app_secret: &str, redirect: &str, code: &str, keep_user_login: bool) -> Result<Vec<Account>> {
        let short = self.client.user_token_for_code(app_id, app_secret, redirect, code).map_err(|failure| problem_of(&failure).fix("Check the App ID and App Secret, and that the redirect address above is in your Meta app."))?;
        crate::redact::know_secret(&short);
        let long = self.client.long_lived_user_token(app_id, app_secret, &short).map_err(|failure| problem_of(&failure))?;
        crate::redact::know_secret(&long);
        let pages = self.client.pages(&long).map_err(|failure| problem_of(&failure))?;
        if pages.is_empty() {
            let sees = self.client.what_login_sees(&long);
            return Err(Problem::new(Code::NotFound, "Clipkit could not find an Instagram account here.")
                .fix("Is your Instagram a professional account (Creator or Business) linked to a Facebook Page? Press Connect again, and when Facebook asks which Pages and businesses to allow, tick every one.")
                .detail(sees)
                .into());
        }
        let mut kept = Vec::new();
        for page in pages {
            self.secrets.set(&page_token_account(&page.ig_user_id), &page.page_token)?;
            kept.push(self.keep(&page)?);
        }
        if keep_user_login {
            self.secrets.set(ADS_TOKEN, &long)?;
        }
        tracing::info!(accounts = kept.len(), ads = keep_user_login, "instagram: connected");
        Ok(kept)
    }

    /// Starts waiting for Facebook's answer in the web app. One login at a time.
    fn register(&self, state: &str) -> Result<(std::sync::mpsc::Receiver<Result<String, Problem>>, std::sync::mpsc::Sender<Result<usize, String>>)> {
        let mut pending = self.pending.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if pending.is_some() {
            return Err(refused("A login is already waiting for Facebook.").fix("Finish it in the browser, or press Stop.").into());
        }
        let (code_tx, code_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        *pending = Some(Pending { state: state.to_string(), code_tx: Some(code_tx), done_rx: Some(done_rx) });
        Ok((code_rx, done_tx))
    }

    fn keep(&self, page: &PageInfo) -> Result<Account> {
        let _turn = self.lock();
        let mut saved = self.saved();
        let account = Account {
            ig_user_id: page.ig_user_id.clone(),
            username: page.ig_username.clone(),
            picture: page.ig_picture.clone(),
            page_id: page.page_id.clone(),
            page_name: page.page_name.clone(),
            needs_reconnect: false,
            needs_stats_reconnect: false,
        };
        match saved.accounts.iter_mut().find(|have| have.ig_user_id == account.ig_user_id) {
            Some(have) => *have = account.clone(),
            None => saved.accounts.push(account.clone()),
        }
        self.write(&saved)?;
        Ok(account)
    }

    /// Forgets an account and its token.
    pub fn remove_account(&self, ig_user_id: &str) -> Result<bool> {
        let _turn = self.lock();
        let mut saved = self.saved();
        let before = saved.accounts.len();
        saved.accounts.retain(|account| account.ig_user_id != ig_user_id);
        self.write(&saved)?;
        let _ = self.secrets.remove(&page_token_account(ig_user_id));
        // The ads login belongs to the person's Facebook login, not to one account: with no account left, nothing keeps it.
        if saved.accounts.is_empty() {
            self.forget_ads_token();
        }
        Ok(saved.accounts.len() != before)
    }

    /// Says an account's login stopped working (or works again).
    pub fn set_needs_reconnect(&self, ig_user_id: &str, needs: bool) {
        let _turn = self.lock();
        let mut saved = self.saved();
        if let Some(account) = saved.accounts.iter_mut().find(|account| account.ig_user_id == ig_user_id) {
            if account.needs_reconnect != needs {
                account.needs_reconnect = needs;
                let _ = self.write(&saved);
            }
        }
    }

    /// Says an account's login cannot read the stats of a Reel (or can, now).
    pub fn set_needs_stats_reconnect(&self, ig_user_id: &str, needs: bool) {
        let _turn = self.lock();
        let mut saved = self.saved();
        if let Some(account) = saved.accounts.iter_mut().find(|account| account.ig_user_id == ig_user_id) {
            if account.needs_stats_reconnect != needs {
                account.needs_stats_reconnect = needs;
                let _ = self.write(&saved);
            }
        }
    }

    /// Asks Instagram about every connected account: a login that no longer works is marked, and the name and picture are refreshed. Being
    /// offline changes nothing.
    pub fn check_accounts(&self) -> Vec<Account> {
        for account in self.accounts() {
            let Some(token) = self.token(&account.ig_user_id) else {
                self.set_needs_reconnect(&account.ig_user_id, true);
                continue;
            };
            match self.client.account(&account.ig_user_id, &token) {
                Ok((username, picture)) => {
                    let _turn = self.lock();
                    let mut saved = self.saved();
                    if let Some(have) = saved.accounts.iter_mut().find(|have| have.ig_user_id == account.ig_user_id) {
                        have.needs_reconnect = false;
                        have.username = username;
                        if picture.is_some() {
                            have.picture = picture;
                        }
                        let _ = self.write(&saved);
                    }
                }
                Err(Failure::Login(_)) => self.set_needs_reconnect(&account.ig_user_id, true),
                Err(_) => {}
            }
        }
        self.accounts()
    }
}

/// Ends a web login: whatever happens, the waiting is over, and the page Facebook's answer is showing hears how it went.
struct Done<'a> {
    instagram: &'a Instagram,
    tx: Option<std::sync::mpsc::Sender<Result<usize, String>>>,
}

impl Done<'_> {
    fn say(mut self, outcome: Result<usize, String>) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(outcome);
        }
    }
}

impl Drop for Done<'_> {
    fn drop(&mut self) {
        // The send (if any) happened before this: the page's wait ends with the channel.
        *self.instagram.pending.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }
}

/// Waits until the server hands over Facebook's answer, the person stops it, or the time is up.
fn wait_for_answer(rx: &std::sync::mpsc::Receiver<Result<String, Problem>>, cancel: &Cancel) -> Result<String> {
    let began = Instant::now();
    loop {
        cancel.check()?;
        if began.elapsed() >= LOGIN_WAIT {
            return Err(took_too_long().into());
        }
        match rx.recv_timeout(Duration::from_millis(300)) {
            Ok(answer) => return answer.map_err(Into::into),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err(took_too_long().into()),
        }
    }
}

fn took_too_long() -> Problem {
    Problem::new(Code::TookTooLong, "Facebook did not answer in five minutes.")
        .fix("Press Connect Instagram and finish the login in the browser. If Facebook said \"Invalid Scopes\", add every permission listed in the steps to your Meta app first.")
}

/// Waits until the browser comes back to the localhost address with a code, the person stops it, or the time is up.
fn wait_for_code(server: &tiny_http::Server, state: &str, cancel: &Cancel) -> Result<String> {
    let began = Instant::now();
    loop {
        cancel.check()?;
        if began.elapsed() >= LOGIN_WAIT {
            return Err(took_too_long().into());
        }
        let Some(request) = server.recv_timeout(Duration::from_millis(300))? else { continue };
        let url = request.url().to_string();
        let (path, query) = url.split_once('?').unwrap_or((&url, ""));
        if path != "/instagram/callback" {
            let _ = request.respond(tiny_http::Response::from_string("Not here.").with_status_code(404));
            continue;
        }
        let query: std::collections::HashMap<String, String> = pairs(query).into_iter().collect();
        let page = |title: &str, text: &str| {
            tiny_http::Response::from_string(format!("<!doctype html><meta charset=utf-8><title>Clipkit</title><body style=\"font:16px -apple-system,sans-serif;max-width:32em;margin:15vh auto;padding:0 1em\"><h2>{title}</h2><p>{text}</p>"))
                .with_header(tiny_http::Header::from_bytes("Content-Type", "text/html; charset=utf-8").expect("a header"))
        };
        if let Some(error) = query.get("error") {
            let said = query.get("error_description").map_or(error.as_str(), String::as_str);
            let _ = request.respond(page("Instagram was not connected", "Go back to Clipkit and try again."));
            return Err(Problem::new(Code::Refused, "Facebook did not let Clipkit in.")
                .fix("Press Connect Instagram again, and tick every Page and permission it asks about.")
                .detail(crate::redact::clean(said))
                .into());
        }
        if query.get("state").map(String::as_str) != Some(state) {
            let _ = request.respond(page("That did not belong to Clipkit", "Close this tab and press Connect Instagram in Clipkit."));
            continue;
        }
        let Some(code) = query.get("code").filter(|code| !code.is_empty()) else {
            let _ = request.respond(page("Nothing came back", "Close this tab and try again."));
            continue;
        };
        let _ = request.respond(page("Instagram is connected", "You can close this tab and go back to Clipkit."));
        crate::redact::know_secret(code);
        return Ok(code.clone());
    }
}

/// What the browser would do in the practice mode: open the dialog and follow Facebook's redirect to the localhost address.
fn practice_browser(url: &str) {
    let url = url.to_string();
    std::thread::spawn(move || {
        // The listener is up before this runs; a moment's wait is for the thread that called to reach its loop.
        std::thread::sleep(Duration::from_millis(200));
        let _ = ureq::get(&url).call();
    });
}

fn random_hex() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    let filled = std::fs::File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut bytes)).is_ok();
    if !filled {
        let now = crate::now_nanos();
        bytes[..8].copy_from_slice(&now.to_le_bytes());
        bytes[8..].copy_from_slice(&(now.rotate_left(17) ^ 0x9E37_79B9_7F4A_7C15).to_le_bytes());
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
