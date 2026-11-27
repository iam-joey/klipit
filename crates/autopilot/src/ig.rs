//! Posting a Reel to Instagram. A [`Publisher`] does it; the real one speaks Meta's official Graph API (the Reels publishing flow of "Instagram
//! API with Facebook Login": make a container, upload the file from this Mac, wait until Instagram has processed it, publish it), and a
//! dry-run one only pretends, for as long as no page is connected.
//!
//! The rules the rest of the program relies on:
//! * what was sent to Instagram is written down as it happens ([`Phase`]), so that a restart knows what is safe to do again;
//! * "publish" is never asked for twice for one container, and when its outcome is not known (a timeout) the answer is [`Failure::Unsure`],
//!   which stops everything and asks the founder, rather than risking a double post.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::secrets::{instagram_account, Secrets};
use crate::store::{Account, Phase};

/// Instagram takes a caption of at most this many characters.
pub const CAPTION_LIMIT: usize = 2200;
/// What the media id of a pretended post starts with.
pub const PRACTICE_PREFIX: &str = "practice-";

fn check_caption(caption: &str) -> Result<(), Failure> {
    let count = caption.chars().count();
    if count > CAPTION_LIMIT {
        return Err(Failure::Permanent(format!("The caption is {count} characters; Instagram takes at most {CAPTION_LIMIT}.")));
    }
    Ok(())
}

fn temporary(message: &str) -> Failure {
    Failure::Temporary { message: message.to_string(), retry_after: None }
}

/// What a failed call to Instagram means: its own answer, or no usable answer at all.
fn from_ureq(error: ureq::Error) -> Failure {
    match error {
        ureq::Error::Status(status, response) => explain(status, &response.into_json::<Value>().unwrap_or(Value::Null)),
        ureq::Error::Transport(error) => temporary(&format!("Could not reach Instagram ({}).", crate::log::clean(error.kind()))),
    }
}

/// What a successful post gives back.
#[derive(Debug, Clone, PartialEq)]
pub struct Published {
    pub media_id: String,
    pub permalink: Option<String>,
    /// It only pretended (the dry-run publisher): nothing is on Instagram.
    pub pretend: bool,
}

/// Why a post did not go out, and what to do about it.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// Trouble that may pass: try again later (after `retry_after` seconds when Instagram says how long).
    Temporary { message: String, retry_after: Option<u64> },
    /// It will not work however often it is tried (the video, the caption, a restricted page): tell the founder.
    Permanent(String),
    /// The page's login is no longer good: the founder has to connect it again.
    Login(String),
    /// "Publish" was asked for and the answer was lost: it may or may not be on Instagram.
    Unsure(String),
    /// Instagram forgot the container (it expired): start again with a new one.
    ContainerGone(String),
}

impl Failure {
    pub fn message(&self) -> &str {
        match self {
            Failure::Temporary { message, .. } | Failure::Permanent(message) | Failure::Login(message) | Failure::Unsure(message) | Failure::ContainerGone(message) => message,
        }
    }
}

/// One post to make.
pub struct PostJob<'a> {
    pub account: &'a Account,
    pub file: &'a Path,
    pub caption: &'a str,
    /// A container made by an earlier try, to carry on with.
    pub container: Option<String>,
    /// Told when the post gets further: the phase, and the container when there is one. Must be written down before the call goes on.
    pub progress: &'a dyn Fn(Phase, Option<&str>),
}

pub trait Publisher: Send + Sync {
    fn publish(&self, job: &PostJob) -> Result<Published, Failure>;

    /// After a restart that cut a post short in the middle of publishing: did it go out? `Ok(None)` is "no, not published".
    fn check(&self, account: &Account, container: &str) -> Result<Option<Published>, Failure>;

    /// Whether the page's login works now: the page's user name.
    fn who(&self, account: &Account) -> Result<String, Failure>;
}

/// Uses the dry-run publisher for the practice page and the real one for every connected page.
pub struct Router {
    pub live: Box<dyn Publisher>,
    pub dry: Box<dyn Publisher>,
}

impl Router {
    fn pick(&self, account: &Account) -> &dyn Publisher {
        if account.live {
            self.live.as_ref()
        } else {
            self.dry.as_ref()
        }
    }
}

impl Publisher for Router {
    fn publish(&self, job: &PostJob) -> Result<Published, Failure> {
        self.pick(job.account).publish(job)
    }

    fn check(&self, account: &Account, container: &str) -> Result<Option<Published>, Failure> {
        self.pick(account).check(account, container)
    }

    fn who(&self, account: &Account) -> Result<String, Failure> {
        self.pick(account).who(account)
    }
}

/// Pretends to post: checks what a real post would check (the file, the caption) and says it went out.
pub struct DryRun;

impl Publisher for DryRun {
    fn publish(&self, job: &PostJob) -> Result<Published, Failure> {
        if !job.file.is_file() {
            return Err(Failure::Permanent("The video file is gone from this Mac.".into()));
        }
        check_caption(job.caption)?;
        let id = format!("{PRACTICE_PREFIX}{}", job.file.file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().chars().take(24).collect()));
        tracing::info!(page = %job.account.name, "practice post (nothing is sent to Instagram)");
        (job.progress)(Phase::Container, Some(&id));
        (job.progress)(Phase::Publish, None);
        Ok(Published { media_id: id, permalink: None, pretend: true })
    }

    fn check(&self, _account: &Account, _container: &str) -> Result<Option<Published>, Failure> {
        Ok(None)
    }

    fn who(&self, account: &Account) -> Result<String, Failure> {
        Ok(format!("{} (practice page: nothing is really posted)", account.name))
    }
}

/// Where the real publisher talks to, and how patiently. The defaults are Meta's.
#[derive(Debug, Clone)]
pub struct GraphSettings {
    pub graph_base: String,
    pub upload_base: String,
    pub version: String,
    /// How often a container is asked whether Instagram has finished with the video, and for how long.
    pub poll_every: Duration,
    pub poll_for: Duration,
}

impl GraphSettings {
    pub fn new(version: &str) -> Self {
        Self {
            graph_base: std::env::var("CLIPKIT_AUTOPILOT_GRAPH_BASE").unwrap_or_else(|_| "https://graph.facebook.com".into()),
            upload_base: std::env::var("CLIPKIT_AUTOPILOT_UPLOAD_BASE").unwrap_or_else(|_| "https://rupload.facebook.com".into()),
            version: version.to_string(),
            poll_every: Duration::from_secs(10),
            poll_for: Duration::from_secs(6 * 60),
        }
    }
}

pub struct Graph {
    settings: GraphSettings,
    secrets: std::sync::Arc<Secrets>,
    agent: ureq::Agent,
}

/// What Instagram said went wrong, in plain words for the founder, and what kind of trouble it is.
fn explain(status: u16, body: &Value) -> Failure {
    let error = &body["error"];
    let code = error["code"].as_i64().unwrap_or(0);
    let sub = error["error_subcode"].as_i64().unwrap_or(0);
    let said = error["error_user_msg"].as_str().or(error["message"].as_str()).unwrap_or("no reason given");
    let said = crate::log::redact(said);
    match (code, sub) {
        (190, _) => Failure::Login("Instagram says this page's login is no longer valid.".into()),
        (_, 2207042) => Failure::Temporary { message: "Instagram's limit of posts for one day is reached for this page.".into(), retry_after: Some(3 * 3600) },
        (_, 2207050) | (_, 2207051) => Failure::Permanent("Instagram has restricted this page for now (it limits accounts that post a lot very fast). Wait a day, then try again.".into()),
        (_, 2207026) | (352, _) => Failure::Permanent("Instagram does not accept this video's format.".into()),
        (_, 2207020) | (_, 2207008) => Failure::ContainerGone("Instagram dropped the upload; starting it again.".into()),
        (_, 2207040) => Failure::Permanent("The caption has too many hashtags or @mentions for Instagram.".into()),
        (_, 2207057) => Failure::Permanent("Instagram did not accept the cover frame.".into()),
        (9007, _) | (_, 2207027) => Failure::Temporary { message: "Instagram is still processing the video.".into(), retry_after: Some(30) },
        (4, _) | (17, _) | (32, _) | (613, _) | (80002, _) => Failure::Temporary { message: "Instagram asks to slow down for a while.".into(), retry_after: Some(900) },
        (1, _) | (2, _) | (_, 2207001) | (_, 2207003) | (_, 2207053) => temporary("Instagram had a problem on its side."),
        _ if status >= 500 => temporary("Instagram had a problem on its side."),
        _ if status == 429 => Failure::Temporary { message: "Instagram asks to slow down for a while.".into(), retry_after: Some(900) },
        _ => Failure::Permanent(format!("Instagram refused it: {said}")),
    }
}

impl Graph {
    pub fn new(settings: GraphSettings, secrets: std::sync::Arc<Secrets>) -> Self {
        Self { settings, secrets, agent: ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(20)).build() }
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{}/{}", self.settings.graph_base.trim_end_matches('/'), self.settings.version, path.trim_start_matches('/'))
    }

    fn token(&self, account: &Account) -> Result<String, Failure> {
        self.secrets
            .get(&instagram_account(&account.name))
            .ok_or_else(|| Failure::Login(format!("There is no login saved for the page \"{}\". Run `clipkit-autopilot accounts add`.", account.name)))
    }

    /// One call; the answer's JSON, or why not. The token goes in a header, never in the address.
    fn call(&self, request: ureq::Request, token: &str, form: Option<&[(&str, &str)]>) -> Result<Value, Failure> {
        let request = request.set("Authorization", &format!("Bearer {token}")).timeout(Duration::from_secs(60));
        let sent = match form {
            Some(form) => request.send_form(form),
            None => request.call(),
        };
        match sent {
            Ok(response) => response.into_json().map_err(|_| temporary("Instagram sent an answer that could not be read.")),
            Err(error) => Err(from_ureq(error)),
        }
    }

    fn get(&self, path: &str, query: &[(&str, &str)], token: &str) -> Result<Value, Failure> {
        let mut request = self.agent.get(&self.url(path));
        for (key, value) in query {
            request = request.query(key, value);
        }
        self.call(request, token, None)
    }

    fn post(&self, path: &str, form: &[(&str, &str)], token: &str) -> Result<Value, Failure> {
        self.call(self.agent.post(&self.url(path)), token, Some(form))
    }

    fn upload(&self, container: &str, file: &Path, token: &str) -> Result<(), Failure> {
        let size = std::fs::metadata(file).map_err(|_| Failure::Permanent("The video file is gone from this Mac.".into()))?.len();
        let body = std::fs::File::open(file).map_err(|_| Failure::Permanent("The video file cannot be read.".into()))?;
        let address = format!("{}/ig-api-upload/{}/{container}", self.settings.upload_base.trim_end_matches('/'), self.settings.version);
        let sent = self
            .agent
            .post(&address)
            .set("Authorization", &format!("OAuth {token}"))
            .set("offset", "0")
            .set("file_size", &size.to_string())
            .set("Content-Type", "application/octet-stream")
            .set("Content-Length", &size.to_string())
            .timeout(Duration::from_secs(1800))
            .send(body);
        match sent {
            Ok(response) => {
                let said: Value = response.into_json().unwrap_or(Value::Null);
                if said["success"].as_bool() == Some(false) {
                    return Err(temporary("Instagram did not accept the upload."));
                }
                Ok(())
            }
            Err(error) => Err(from_ureq(error)),
        }
    }

    /// Waits until Instagram has processed the video.
    fn wait_until_ready(&self, container: &str, token: &str) -> Result<(), Failure> {
        let began = Instant::now();
        loop {
            let said = self.get(container, &[("fields", "status_code,status")], token)?;
            match said["status_code"].as_str().unwrap_or("") {
                "FINISHED" => return Ok(()),
                "ERROR" => {
                    let detail = said["status"].as_str().unwrap_or("");
                    return Err(if detail.contains("2207026") {
                        Failure::Permanent("Instagram does not accept this video's format.".into())
                    } else {
                        Failure::Permanent(format!("Instagram could not process the video ({}).", crate::log::redact(detail)))
                    });
                }
                "EXPIRED" => return Err(Failure::ContainerGone("Instagram dropped the upload; starting it again.".into())),
                // PUBLISHED here means an earlier try got all the way: the caller finds that out first (see `publish`).
                _ => {}
            }
            if began.elapsed() >= self.settings.poll_for {
                return Err(temporary("Instagram is taking long to process the video."));
            }
            std::thread::sleep(self.settings.poll_every);
        }
    }

    fn permalink(&self, media: &str, token: &str) -> Option<String> {
        self.get(media, &[("fields", "permalink")], token).ok().and_then(|said| said["permalink"].as_str().map(str::to_string))
    }

    // ---- connecting a page (used by `accounts add`)

    /// A long-lived user token (about 60 days) for a short-lived one, which needs the Meta app's id and secret.
    pub fn long_lived_user_token(&self, app_id: &str, app_secret: &str, short: &str) -> Result<String, Failure> {
        let request = self
            .agent
            .get(&self.url("oauth/access_token"))
            .query("grant_type", "fb_exchange_token")
            .query("client_id", app_id)
            .query("client_secret", app_secret)
            .query("fb_exchange_token", short);
        let said = self.call(request, short, None)?;
        said["access_token"].as_str().map(str::to_string).ok_or_else(|| Failure::Permanent("Meta did not give a long-lived login.".into()))
    }

    /// The Facebook Pages a user manages, with each Page's own token (which does not expire) and the Instagram account linked to it.
    pub fn pages(&self, user_token: &str) -> Result<Vec<PageInfo>, Failure> {
        let said = self.get("me/accounts", &[("fields", "id,name,access_token,instagram_business_account{id,username}"), ("limit", "100")], user_token)?;
        Ok(said["data"]
            .as_array()
            .map(|pages| {
                pages
                    .iter()
                    .filter_map(|page| {
                        Some(PageInfo {
                            page_id: page["id"].as_str()?.to_string(),
                            page_name: page["name"].as_str().unwrap_or("").to_string(),
                            page_token: page["access_token"].as_str()?.to_string(),
                            ig_user_id: page["instagram_business_account"]["id"].as_str()?.to_string(),
                            ig_username: page["instagram_business_account"]["username"].as_str().unwrap_or("").to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    /// When a token stops working, in seconds since 1970: `None` for one that never expires. Needs the Meta app's id and secret.
    pub fn token_expiry(&self, app_id: &str, app_secret: &str, token: &str) -> Result<Option<i64>, Failure> {
        let app_token = format!("{app_id}|{app_secret}");
        let request = self.agent.get(&self.url("debug_token")).query("input_token", token);
        let said = self.call(request, &app_token, None)?;
        let data = &said["data"];
        if data["is_valid"].as_bool() == Some(false) {
            return Err(Failure::Login("Meta says this login is no longer valid.".into()));
        }
        Ok(data["expires_at"].as_i64().filter(|at| *at > 0))
    }
}

/// A Facebook Page and the Instagram account linked to it.
#[derive(Debug, Clone, PartialEq)]
pub struct PageInfo {
    pub page_id: String,
    pub page_name: String,
    pub page_token: String,
    pub ig_user_id: String,
    pub ig_username: String,
}

impl Publisher for Graph {
    fn publish(&self, job: &PostJob) -> Result<Published, Failure> {
        let account = job.account;
        let token = self.token(account)?;
        let ig = account
            .ig_user_id
            .as_deref()
            .ok_or_else(|| Failure::Login(format!("The page \"{}\" has no Instagram account id saved.", account.name)))?;
        check_caption(job.caption)?;
        // A container from an earlier try is carried on with, after asking where it stands: it may even be published already.
        let mut container = job.container.clone();
        if let Some(existing) = &container {
            match self.get(existing, &[("fields", "status_code")], &token) {
                Ok(said) if said["status_code"].as_str() == Some("PUBLISHED") => {
                    return Ok(Published { media_id: existing.clone(), permalink: None, pretend: false });
                }
                Ok(said) if matches!(said["status_code"].as_str(), Some("EXPIRED") | Some("ERROR")) => container = None,
                Err(Failure::ContainerGone(_)) => container = None,
                Err(other @ (Failure::Login(_) | Failure::Permanent(_))) => return Err(other),
                _ => {}
            }
        }
        let container = match container {
            Some(container) => container,
            None => {
                let made = self.post(
                    &format!("{ig}/media"),
                    &[("media_type", "REELS"), ("upload_type", "resumable"), ("caption", job.caption), ("share_to_feed", "true")],
                    &token,
                )?;
                let id = made["id"].as_str().ok_or_else(|| temporary("Instagram did not start the upload."))?.to_string();
                (job.progress)(Phase::Container, Some(&id));
                self.upload(&id, job.file, &token)?;
                id
            }
        };
        self.wait_until_ready(&container, &token)?;
        // From here on "publish" may have gone out whatever happens next.
        (job.progress)(Phase::Publish, None);
        let published = match self.post(&format!("{ig}/media_publish"), &[("creation_id", &container)], &token) {
            Ok(said) => said,
            // An answer that says "slow down" or "no" for sure means it did not publish. Trouble without such an answer (no reply, an unreadable
            // one, a 5xx) cannot be told from a post that went out: that is for the founder to look at, never for a blind retry.
            Err(Failure::Temporary { retry_after: None, .. }) => {
                return Err(Failure::Unsure("The answer to \"publish\" was lost, so I cannot tell whether it went out.".into()))
            }
            Err(other) => return Err(other),
        };
        let media = published["id"].as_str().ok_or_else(|| Failure::Unsure("Instagram's answer to \"publish\" had no post number.".into()))?.to_string();
        let permalink = self.permalink(&media, &token);
        Ok(Published { media_id: media, permalink, pretend: false })
    }

    fn check(&self, account: &Account, container: &str) -> Result<Option<Published>, Failure> {
        let token = self.token(account)?;
        let said = self.get(container, &[("fields", "status_code")], &token)?;
        Ok((said["status_code"].as_str() == Some("PUBLISHED")).then(|| Published { media_id: container.to_string(), permalink: None, pretend: false }))
    }

    fn who(&self, account: &Account) -> Result<String, Failure> {
        let token = self.token(account)?;
        let ig = account.ig_user_id.as_deref().ok_or_else(|| Failure::Login("no Instagram account id saved".into()))?;
        let said = self.get(ig, &[("fields", "username")], &token)?;
        Ok(said["username"].as_str().unwrap_or("(no user name)").to_string())
    }
}
