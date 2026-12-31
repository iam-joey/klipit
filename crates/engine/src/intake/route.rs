//! How yt-dlp reaches YouTube from a server, which YouTube treats with suspicion: an optional proxy, an optional PO-token
//! provider, and which player clients to try. All of it comes from the environment and is off by default: with nothing set,
//! and for any site but YouTube, yt-dlp runs exactly as it does on a person's own Mac. See docs/integrations/youtube-fetch.md.
//!
//! The proxy's address holds a password. It is handed to yt-dlp (and the ffmpeg yt-dlp starts) in their environment and
//! never on their command line, which is logged, and it is taken out of whatever they print.

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use sha2::{Digest, Sha256};

use super::ytdlp::{classify, site_tag_of};
use super::blocked;
use crate::problem::{Code, Problem};
use crate::process::is_stall;

/// One or more `http://user:password@host:port` addresses, separated by commas, the first tried first (put the cheapest
/// first). `{session}` in an address is replaced by an id that is the same for one video and new for each retry, which is
/// how proxy services keep, or change, the address a download comes from.
pub const PROXY: &str = "CLIPKIT_YTDLP_PROXY";
/// The address of a running bgutil PO-token server, such as `http://127.0.0.1:4416`.
pub const POT_URL: &str = "CLIPKIT_YTDLP_POT_URL";
/// The folder holding the yt-dlp plugin that talks to that server.
pub const PLUGIN_DIR: &str = "CLIPKIT_YTDLP_PLUGIN_DIR";
/// Player clients to try, one set for each try, separated by `;` (`default;mweb`).
pub const CLIENTS: &str = "CLIPKIT_YTDLP_CLIENTS";
/// How many tries a video gets, 1 to 5.
pub const TRIES: &str = "CLIPKIT_YTDLP_TRIES";

const DEFAULT_TRIES: usize = 3;
const MOST_TRIES: usize = 5;
/// The longest one try at reading a video's details, or at a download, is given. A server's job has minutes, not hours.
const DETAILS_LIMIT: Duration = Duration::from_secs(90);
const DOWNLOAD_LIMIT: Duration = Duration::from_secs(900);
const SESSION: &str = "{session}";

/// The settings. Not `Debug`: they hold the proxy's password.
#[derive(Default)]
pub struct Net {
    proxies: Vec<String>,
    /// A proxy was asked for and cannot be used: nothing is fetched, rather than fetched from the server's own address.
    broken: bool,
    pot_url: Option<String>,
    plugin_dir: Option<PathBuf>,
    clients: Vec<String>,
    tries: usize,
    /// The wait before another try.
    pub(crate) pause: Duration,
}

/// What one try uses.
#[derive(Default)]
pub struct Route {
    /// Whether this is a YouTube video fetched with the settings above.
    routed: bool,
    proxy: Option<String>,
    pot_url: Option<String>,
    plugin_dir: Option<PathBuf>,
    client: Option<String>,
}

impl Net {
    pub fn from_env() -> Self {
        Self::from_vars(|name| std::env::var(name).ok())
    }

    pub(crate) fn from_vars(var: impl Fn(&str) -> Option<String>) -> Self {
        let set = |name: &str| var(name).map(|value| value.trim().to_string()).filter(|value| !value.is_empty());
        let list: Vec<String> = set(PROXY).map(|value| addresses(&value)).unwrap_or_default();
        // ffmpeg, which fetches the parts of a video, only goes through an http:// proxy: with any other kind those
        // requests would leave from the server's own address.
        let broken = list.iter().any(|address| !usable(address));
        let pot_url = set(POT_URL);
        let clients: Vec<String> = match set(CLIENTS) {
            Some(value) => value.split(';').map(str::trim).filter(|set| !set.is_empty()).map(String::from).collect(),
            None => Vec::new(),
        };
        let on = !list.is_empty() || pot_url.is_some() || !clients.is_empty();
        let clients = match (clients.is_empty(), &pot_url) {
            (false, _) => clients,
            // With a token server, `mweb` (the client yt-dlp's guide recommends for it); without, clients that need no token.
            (true, Some(_)) => vec!["default".into(), "mweb".into(), "default".into()],
            (true, None) => vec!["default".into(), "android_vr,web_safari".into(), "default".into()],
        };
        let tries = if on {
            set(TRIES).and_then(|text| text.parse().ok()).unwrap_or(DEFAULT_TRIES).clamp(1, MOST_TRIES)
        } else {
            1
        };
        Self {
            proxies: list,
            broken,
            pot_url,
            plugin_dir: set(PLUGIN_DIR).map(PathBuf::from),
            clients: if on { clients } else { Vec::new() },
            tries,
            pause: Duration::from_secs(2),
        }
    }

    /// Whether `url` is fetched with these settings: something is set, and it is a YouTube link. Other sites do not turn
    /// servers away, and a long stream through a paid proxy would cost a lot.
    pub(crate) fn applies(&self, url: &str) -> bool {
        !self.clients.is_empty() && site_tag_of(url) == "youtube"
    }

    pub(crate) fn tries(&self) -> usize {
        self.tries
    }

    /// The route for try number `attempt` (from 0) at `url`.
    pub(crate) fn route(&self, url: &str, attempt: usize) -> Result<Route> {
        if !self.applies(url) {
            return Ok(Route::default());
        }
        if self.broken {
            return Err(Problem::new(Code::ServiceDown, "The video download service is not set up correctly.")
                .fix("Upload the video file instead.")
                .detail(format!(
                    "{PROXY} must be one or more http://user:password@host:port addresses, separated by commas. \
                     In a user name or password, write # / ? \\ , and spaces percent-encoded (# is %23)."
                ))
                .into());
        }
        // The addresses are a fallback order: after the last one, it is used again (with a new session).
        let proxy = self
            .proxies
            .get(attempt.min(self.proxies.len().saturating_sub(1)))
            .map(|address| address.replace(SESSION, &session(url, attempt)));
        let client = self.clients.get(attempt % self.clients.len()).filter(|client| *client != "default").cloned();
        Ok(Route { routed: true, proxy, pot_url: self.pot_url.clone(), plugin_dir: self.plugin_dir.clone(), client })
    }

    pub(crate) fn details_limit(&self, url: &str, usual: Duration) -> Duration {
        if self.applies(url) {
            usual.min(DETAILS_LIMIT)
        } else {
            usual
        }
    }

    pub(crate) fn download_limit(&self, url: &str, usual: Duration) -> Duration {
        if self.applies(url) {
            usual.min(DOWNLOAD_LIMIT)
        } else {
            usual
        }
    }
}

impl Route {
    /// Whether this try goes through a proxy, where every byte is paid for.
    pub(crate) fn proxied(&self) -> bool {
        self.proxy.is_some()
    }

    /// Adds this route to a yt-dlp command.
    pub(crate) fn apply(&self, command: &mut Command) {
        // yt-dlp and what it starts get the address for this try only, not the whole setting.
        command.env_remove(PROXY);
        if let Some(proxy) = &self.proxy {
            for name in ["http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY"] {
                command.env(name, proxy);
            }
            for name in ["no_proxy", "NO_PROXY", "all_proxy", "ALL_PROXY"] {
                command.env_remove(name);
            }
        }
        if let Some(folder) = &self.plugin_dir {
            command.arg("--plugin-dirs").arg(folder);
        }
        if let Some(address) = &self.pot_url {
            command.arg("--extractor-args").arg(format!("youtubepot-bgutilhttp:base_url={address}"));
        }
        if let Some(client) = &self.client {
            command.arg("--extractor-args").arg(format!("youtube:player_client={client}"));
        }
    }

    /// `text`, which yt-dlp or ffmpeg printed, without this try's proxy.
    fn hide(&self, text: &str) -> String {
        match &self.proxy {
            Some(proxy) => without(text, proxy),
            None => text.to_string(),
        }
    }

    /// Why a try failed, from what yt-dlp printed.
    pub(crate) fn explain(&self, stderr: &str) -> Problem {
        let stderr = self.hide(stderr);
        let lower = stderr.to_ascii_lowercase();
        let has = |needle: &str| lower.contains(needle);
        if self.proxied()
            && (has("unable to connect to proxy") || has("proxyerror") || has("tunnel connection failed") || has("407 proxy"))
        {
            return Problem::new(Code::ServiceDown, "The video download service is having trouble.")
                .fix("Try again in a few minutes, or upload the video file instead.")
                .detail("the proxy could not be used");
        }
        let problem = classify(&stderr);
        // From a server, a refused media address, or a page with no video in it, is YouTube turning the address away.
        if self.routed
            && problem.code == Code::Unexpected
            && (has("http error 403") || has("403 forbidden") || has("requested format is not available"))
        {
            return blocked("YouTube").detail(problem.message);
        }
        problem
    }
}

/// Whether another route could get past `error`. What is true of the video itself (private, age limit, gone) is not tried again.
pub(crate) fn worth_another(error: &anyhow::Error, route: &Route) -> bool {
    if is_stall(error) {
        return true;
    }
    let Some(problem) = error.chain().find_map(|cause| cause.downcast_ref::<Problem>()) else {
        return false;
    };
    match problem.code {
        Code::Blocked | Code::Busy | Code::Unexpected | Code::NoInternet | Code::ServiceDown | Code::TookTooLong | Code::Interrupted => true,
        // Another proxy address may be in another country.
        Code::GeoBlocked => route.proxied(),
        _ => false,
    }
}

/// `text` with every configured proxy's address and password taken out: for the log of a program that failed.
pub(crate) fn hide_secrets(text: &str) -> String {
    match std::env::var(PROXY) {
        Ok(value) => addresses(&value).iter().fold(text.to_string(), |text, address| without(&text, address)),
        Err(_) => text.to_string(),
    }
}

fn addresses(value: &str) -> Vec<String> {
    value.split(|c: char| c == ',' || c.is_whitespace()).filter(|part| !part.is_empty()).map(String::from).collect()
}

/// What ends the host part of an address. Unencoded in a password, yt-dlp takes the address to end there and prints the
/// start of the password as a bad port.
const ENDS_HOST: [char; 4] = ['/', '?', '#', '\\'];

/// Only `http://[user[:password]@]host:port`, with or without a final `/`.
fn usable(address: &str) -> bool {
    let Some(rest) = address.strip_prefix("http://") else {
        return false;
    };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if rest.contains(ENDS_HOST) {
        return false;
    }
    let host_port = rest.rsplit_once('@').map_or(rest, |(_, host_port)| host_port);
    host_port.rsplit_once(':').is_some_and(|(host, port)| {
        !host.is_empty()
            && (!host.contains(':') || (host.starts_with('[') && host.ends_with(']')))
            && port.bytes().all(|byte| byte.is_ascii_digit())
            && port.parse::<u16>().is_ok_and(|port| port > 0)
    })
}

/// `text` with the parts of a proxy `address` (which may still hold `{session}`) replaced.
fn without(text: &str, address: &str) -> String {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest).trim_end_matches('/');
    let (login, host) = rest.rsplit_once('@').unwrap_or(("", rest));
    let (user, password) = login.split_once(':').unwrap_or((login, ""));
    // A program may print the login decoded, or, when it cannot read the address, only the piece up to a mark.
    let decoded = [percent_decoded(user), percent_decoded(password)];
    let mut secrets: Vec<&str> = [address, login, user, password, host, host.split(':').next().unwrap_or_default()]
        .into_iter()
        .chain(decoded.iter().map(String::as_str))
        .chain(login.split(ENDS_HOST))
        .chain(password.split(ENDS_HOST))
        .flat_map(|part| part.split(SESSION))
        .filter(|part| part.len() >= 4)
        .collect();
    secrets.sort_by_key(|part| std::cmp::Reverse(part.len()));
    secrets.iter().fold(text.to_string(), |text, secret| text.replace(secret, "[proxy]"))
}

fn percent_decoded(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut at = 0;
    while let Some(&byte) = text.as_bytes().get(at) {
        let code = (byte == b'%').then(|| text.get(at + 1..at + 3)).flatten();
        match code.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            Some(decoded) => {
                bytes.push(decoded);
                at += 3;
            }
            None => {
                bytes.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The same for one video and try while this process runs, so that the address a video's details were asked from is the one
/// its media is fetched from (YouTube ties media links to it). Another run gets another.
fn session(url: &str, attempt: usize) -> String {
    static RUN: OnceLock<u128> = OnceLock::new();
    let run = RUN.get_or_init(|| {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos()) ^ u128::from(std::process::id())
    });
    Sha256::digest(format!("{run}|{attempt}|{url}").as_bytes()).iter().take(5).map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIDEO: &str = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
    const PAID: &str = "http://name-{session}:hunter2pass@gate.example.net:7000";

    fn net(vars: &[(&str, &str)]) -> Net {
        Net::from_vars(|name| vars.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string()))
    }

    fn args(command: &Command) -> Vec<String> {
        command.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect()
    }

    fn env(command: &Command, name: &str) -> Option<String> {
        command
            .get_envs()
            .find(|(key, _)| *key == name)
            .and_then(|(_, value)| value.map(|value| value.to_string_lossy().into_owned()))
    }

    #[test]
    fn nothing_changes_when_nothing_is_set_or_the_site_is_not_youtube() {
        let off = net(&[]);
        assert!(!off.applies(VIDEO));
        assert_eq!(off.tries(), 1);
        let usual = Duration::from_secs(7200);
        assert_eq!(off.download_limit(VIDEO, usual), usual);
        let mut command = Command::new("yt-dlp");
        off.route(VIDEO, 0).unwrap().apply(&mut command);
        assert!(args(&command).is_empty() && env(&command, "http_proxy").is_none());

        let on = net(&[(PROXY, PAID)]);
        assert!(on.applies(VIDEO) && on.applies("https://youtu.be/abc"));
        assert!(!on.applies("https://www.twitch.tv/videos/1"));
        assert!(!on.route("https://kick.com/x/videos/1", 0).unwrap().proxied());
        assert_eq!(on.download_limit(VIDEO, usual), DOWNLOAD_LIMIT);
    }

    #[test]
    fn the_proxy_goes_in_the_environment_and_never_on_the_command_line() {
        let mut command = Command::new("yt-dlp");
        net(&[(PROXY, PAID)]).route(VIDEO, 0).unwrap().apply(&mut command);
        let proxy = env(&command, "http_proxy").unwrap();
        assert!(proxy.starts_with("http://name-") && proxy.ends_with(":hunter2pass@gate.example.net:7000"), "{proxy}");
        assert!(!proxy.contains(SESSION));
        for name in ["https_proxy", "HTTP_PROXY", "HTTPS_PROXY"] {
            assert_eq!(env(&command, name).as_deref(), Some(proxy.as_str()), "{name}");
        }
        assert!(!args(&command).join(" ").contains("hunter2"));
    }

    #[test]
    fn a_video_keeps_its_address_for_a_try_and_gets_a_new_one_for_the_next() {
        let net = net(&[(PROXY, PAID)]);
        let proxy = |url: &str, attempt| net.route(url, attempt).unwrap().proxy.unwrap();
        assert_eq!(proxy(VIDEO, 0), proxy(VIDEO, 0));
        assert_ne!(proxy(VIDEO, 0), proxy(VIDEO, 1));
        assert_ne!(proxy(VIDEO, 0), proxy("https://youtu.be/aaaaaaaaaaa", 0));
    }

    #[test]
    fn addresses_are_tried_in_order_and_so_are_player_clients() {
        let net = net(&[(PROXY, "http://cheap.example:80, http://dear.example:80"), (POT_URL, "http://127.0.0.1:4416"), (PLUGIN_DIR, "/plugins")]);
        assert_eq!(net.tries(), 3);
        let tried: Vec<(String, Vec<String>)> = (0..3)
            .map(|attempt| {
                let mut command = Command::new("yt-dlp");
                net.route(VIDEO, attempt).unwrap().apply(&mut command);
                (env(&command, "http_proxy").unwrap(), args(&command))
            })
            .collect();
        assert_eq!(tried.iter().map(|(proxy, _)| proxy.as_str()).collect::<Vec<_>>(), ["http://cheap.example:80", "http://dear.example:80", "http://dear.example:80"]);
        let token = ["--plugin-dirs", "/plugins", "--extractor-args", "youtubepot-bgutilhttp:base_url=http://127.0.0.1:4416"];
        assert_eq!(tried[0].1, token);
        assert_eq!(tried[1].1[4..], ["--extractor-args", "youtube:player_client=mweb"]);
    }

    #[test]
    fn a_proxy_that_cannot_be_used_stops_the_fetch_instead_of_going_without_it() {
        for bad in [
            "socks5://u:p@host:1",
            "https://host:1",
            "host:1",
            "http://u:p@",
            "http://fine:1,nonsense",
            "http://u:p@host",
            "http://u:p@host:port",
            "http://u:p@host:1/path",
            "http://u:p#q@host:1",
            "http://u:p/q@host:1",
            "http://u:p?q@host:1",
        ] {
            let error = net(&[(PROXY, bad)]).route(VIDEO, 0).map(|_| ()).unwrap_err();
            let problem = Problem::of(&error);
            assert_eq!(problem.code, Code::ServiceDown, "{bad}");
            assert!(!format!("{problem:?}").contains("u:p@"), "{problem:?}");
        }
    }

    #[test]
    fn a_usable_address_has_a_host_and_a_numeric_port() {
        for good in [PAID, "http://gate.example:80", "http://gate.example:80/", "http://u:p%23%2F@[::1]:8080", "http://u:p@q@gate.example:1"] {
            assert!(usable(good), "{good}");
        }
    }

    #[test]
    fn a_password_is_masked_in_pieces_and_decoded() {
        let printed = "Failed to parse: 'custname:Abc' near Sup3rTail; login Sup3r#tail";
        let hidden = without(printed, "http://custname:Abc#Sup3rTail@gate.example:80");
        assert!(!hidden.contains("Abc") && !hidden.contains("Sup3rTail"), "{hidden}");
        assert!(!without(printed, "http://custname:Sup3r%23tail@gate.example:80").contains("Sup3r#tail"));
    }

    #[test]
    fn tries_are_bounded() {
        assert_eq!(net(&[(PROXY, PAID), (TRIES, "99")]).tries(), MOST_TRIES);
        assert_eq!(net(&[(PROXY, PAID), (TRIES, "0")]).tries(), 1);
        assert_eq!(net(&[(TRIES, "4")]).tries(), 1, "tries alone turn nothing on");
    }

    #[test]
    fn what_a_program_prints_never_shows_the_proxy() {
        let route = net(&[(PROXY, PAID)]).route(VIDEO, 0).unwrap();
        let proxy = route.proxy.clone().unwrap();
        let printed = format!("ERROR: [youtube] abc: failed via {proxy} (gate.example.net:7000, hunter2pass)");
        let problem = route.explain(&printed);
        let shown = format!("{problem:?}");
        for secret in ["hunter2", "gate.example", "name-"] {
            assert!(!shown.contains(secret), "{shown}");
        }
        assert!(!without(&printed, PAID).contains("hunter2"));
    }

    #[test]
    fn from_a_server_a_refusal_reads_as_blocked_and_a_dead_proxy_as_our_trouble() {
        let routed = net(&[(PROXY, PAID)]).route(VIDEO, 0).unwrap();
        for stderr in [
            "ERROR: unable to download video data: HTTP Error 403: Forbidden",
            "[https @ 0x1] HTTP error 403 Forbidden\nERROR: ffmpeg exited with code 8",
            "ERROR: [youtube] abc: Requested format is not available. Use --list-formats",
            "ERROR: [youtube] abc: Sign in to confirm you're not a bot",
        ] {
            assert_eq!(routed.explain(stderr).code, Code::Blocked, "{stderr}");
        }
        let dead = "ERROR: [youtube] abc: Unable to download API page: ('Unable to connect to proxy', OSError('Tunnel connection failed: 407 Proxy Authentication Required'))";
        assert_eq!(routed.explain(dead).code, Code::ServiceDown);
        // On a person's own Mac nothing is read differently.
        assert_eq!(Route::default().explain("ERROR: unable to download video data: HTTP Error 403: Forbidden").code, Code::Unexpected);
    }

    #[test]
    fn only_what_another_address_could_fix_is_tried_again() {
        let routed = net(&[(PROXY, PAID)]).route(VIDEO, 0).unwrap();
        let again = |code| worth_another(&Problem::new(code, "x").into(), &routed);
        for code in [Code::Blocked, Code::Busy, Code::Unexpected, Code::ServiceDown, Code::TookTooLong, Code::GeoBlocked] {
            assert!(again(code), "{code:?}");
        }
        for code in [Code::Private, Code::AgeRestricted, Code::NotFound, Code::TooLong, Code::NotAVideo, Code::Cancelled, Code::NoSpace] {
            assert!(!again(code), "{code:?}");
        }
        assert!(!worth_another(&Problem::new(Code::GeoBlocked, "x").into(), &Route::default()));
    }
}
