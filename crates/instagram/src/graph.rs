//! Meta's Graph API, the part Clipkit uses to post a Reel (the "Instagram API with Facebook Login"): log in, list the Pages and their Instagram
//! accounts, put a cover picture on a Page, make a container, upload the video from this Mac, wait until Instagram has processed it, publish it.
//!
//! The rules the callers rely on:
//! * what was sent to Instagram is reported as it happens ([`Stage`]), so that a restart knows what is safe to do again;
//! * "publish" is never asked for twice for one container, and when its outcome is not known (a timeout) the answer is [`Failure::Unsure`],
//!   which stops and asks the person, rather than risking a double post;
//! * a token goes in a header, never in an address, and nothing that is logged or shown has one in it (see [`crate::redact`]).

use std::path::Path;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::redact::{clean, redact};

/// Instagram takes a caption of at most this many characters.
pub const CAPTION_LIMIT: usize = 2200;

/// The version of the Graph API used unless another is asked for.
pub const GRAPH_VERSION: &str = "v23.0";

/// Where the real client talks to, and how patiently. The defaults are Meta's.
#[derive(Debug, Clone)]
pub struct GraphSettings {
    pub graph_base: String,
    pub upload_base: String,
    /// Where the Facebook login dialog is (the page the browser is sent to).
    pub login_base: String,
    pub version: String,
    /// How often a container is asked whether Instagram has finished with the video, and for how long.
    pub poll_every: Duration,
    pub poll_for: Duration,
    /// When set, the video's upload is slowed to take about this long, so that its progress can be watched (the practice mode).
    pub upload_takes: Option<Duration>,
    /// How long to wait before sending the video again when the upload server failed it (it sometimes fails a good file once).
    pub upload_retry_wait: Duration,
}

impl GraphSettings {
    pub fn new(version: &str) -> Self {
        Self {
            graph_base: "https://graph.facebook.com".into(),
            upload_base: "https://rupload.facebook.com".into(),
            login_base: "https://www.facebook.com".into(),
            version: version.to_string(),
            poll_every: Duration::from_secs(10),
            poll_for: Duration::from_secs(6 * 60),
            upload_takes: None,
            upload_retry_wait: Duration::from_secs(5),
        }
    }

    /// The same, with every address set to one server (a fake one, for tests and the practice mode).
    pub fn at(version: &str, base: &str) -> Self {
        let base = base.trim_end_matches('/');
        Self { graph_base: base.into(), upload_base: base.into(), login_base: base.into(), ..Self::new(version) }
    }
}

/// Why a call did not work, and what to do about it.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// Trouble that may pass: try again later (after `retry_after` seconds when Instagram says how long).
    Temporary { message: String, retry_after: Option<u64> },
    /// It will not work however often it is tried (the video, the caption, a restricted page): tell the person.
    Permanent(String),
    /// The page's login is no longer good: the person has to connect it again.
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

pub(crate) fn temporary(message: &str) -> Failure {
    Failure::Temporary { message: message.to_string(), retry_after: None }
}

/// What a failed call to Instagram means: its own answer, or no usable answer at all.
pub(crate) fn from_ureq(error: ureq::Error) -> Failure {
    match error {
        ureq::Error::Status(status, response) => {
            let text = response.into_string().unwrap_or_default();
            let body = serde_json::from_str::<Value>(&text).unwrap_or_else(|_| if text.trim().is_empty() { Value::Null } else { serde_json::json!({ "debug_info": { "message": text.trim().chars().take(300).collect::<String>() } }) });
            explain(status, &body)
        }
        ureq::Error::Transport(error) => temporary(&format!("Could not reach Instagram ({}).", clean(error.kind()))),
    }
}

/// What Instagram said went wrong, in plain words, and what kind of trouble it is.
pub fn explain(status: u16, body: &Value) -> Failure {
    let error = &body["error"];
    let code = error["code"].as_i64().unwrap_or(0);
    let sub = error["error_subcode"].as_i64().unwrap_or(0);
    // The upload host (rupload) answers in its own shape: `{"debug_info": {"type": ..., "message": ...}}`.
    let debug = &body["debug_info"];
    let fallback = match (debug["type"].as_str(), debug["message"].as_str()) {
        (Some(kind), Some(message)) => format!("{kind}: {message}"),
        (None, Some(message)) => message.to_string(),
        (Some(kind), None) => kind.to_string(),
        (None, None) => {
            let raw = body.to_string();
            if body.is_null() || raw == "{}" { format!("HTTP {status}, no reason given") } else { format!("HTTP {status}: {}", raw.chars().take(300).collect::<String>()) }
        }
    };
    let said = error["error_user_msg"].as_str().or(error["message"].as_str()).map(str::to_string).unwrap_or(fallback);
    let said = redact(&said);
    match (code, sub) {
        (190, _) => Failure::Login("Instagram says this page's login is no longer valid.".into()),
        (_, 2207042) => Failure::Temporary { message: "Instagram's limit of posts for one day is reached for this page.".into(), retry_after: Some(3 * 3600) },
        (_, 2207050) | (_, 2207051) => Failure::Permanent("Instagram has restricted this page for now (it limits accounts that post a lot very fast). Wait a day, then try again.".into()),
        (_, 2207026) | (352, _) => Failure::Permanent("Instagram does not accept this video's format.".into()),
        (_, 2207020) | (_, 2207008) => Failure::ContainerGone("Instagram dropped the upload; starting it again.".into()),
        (_, 2207040) => Failure::Permanent("The caption has too many hashtags or @mentions for Instagram.".into()),
        (_, 2207057) => Failure::Permanent("Instagram did not accept the cover frame.".into()),
        (9007, _) | (_, 2207027) => Failure::Temporary { message: "Instagram is still processing the video.".into(), retry_after: Some(30) },
        (4, _) | (17, _) | (32, _) | (613, _) | (80000..=80014, _) => Failure::Temporary { message: "Instagram asks to slow down for a while.".into(), retry_after: Some(900) },
        (1, _) | (2, _) | (_, 2207001) | (_, 2207003) | (_, 2207053) => temporary("Instagram had a problem on its side."),
        (10, _) | (200..=299, _) => Failure::Permanent(format!("Meta says this app is not allowed to do that: add the permission to your Meta app, then connect again. ({said})")),
        _ if status >= 500 => temporary("Instagram had a problem on its side."),
        _ if status == 429 => Failure::Temporary { message: "Instagram asks to slow down for a while.".into(), retry_after: Some(900) },
        _ => Failure::Permanent(format!("Instagram refused it: {said}")),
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
    /// The account's profile picture, when Meta gives one.
    pub ig_picture: Option<String>,
}

/// A picture put on a Page without publishing it: its number (to delete it again) and a public address Instagram can read it from.
#[derive(Debug, Clone, PartialEq)]
pub struct PagePhoto {
    pub id: String,
    pub url: String,
}

/// How far a post got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// A container was made (its id comes with this); the video is about to be uploaded.
    Container,
    /// The video is uploaded; Instagram is processing it.
    Processing,
    /// "Publish" is about to be asked for. From here on, whether it went out is not known unless Instagram says.
    Publish,
}

/// Something that moved while a Reel was going up, between the steps of [`Stage`]: for the progress bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    /// This many of the video's bytes (of this many) have been handed over to Instagram.
    Uploaded { sent: u64, total: u64 },
    /// Instagram was asked how far it is with the video (the `checks`-th time, `waited` after it began) and had not finished: it gives no percentage.
    Waiting { checks: u32, waited: Duration },
}

/// What the cover of the Reel is.
#[derive(Debug, Clone, PartialEq)]
pub enum Cover {
    /// Instagram picks (the first frame).
    Instagram,
    /// A picture at a public address (`cover_url`).
    Url(String),
    /// A frame of the video, this many milliseconds in (`thumb_offset`).
    Frame(u64),
}

/// One Reel to post.
pub struct Reel<'a> {
    pub file: &'a Path,
    pub caption: &'a str,
    pub share_to_feed: bool,
    pub cover: Cover,
    /// A container made by an earlier try, to carry on with.
    pub container: Option<String>,
    /// Whether the video was already sent to that container.
    pub uploaded: bool,
    /// Told when the post gets further. Must be written down before the call goes on.
    pub progress: &'a dyn Fn(Stage, Option<&str>),
    /// Told how far the upload is and how long Instagram has been processing. Only for showing: nothing depends on it.
    pub moved: &'a dyn Fn(Moved),
}

/// What a successful post gives back.
#[derive(Debug, Clone, PartialEq)]
pub struct Published {
    pub media_id: String,
    pub permalink: Option<String>,
}

/// Instagram takes a Reel of at most this many bytes.
pub const REEL_BYTES_LIMIT: u64 = 300 * 1024 * 1024;

/// The video file must be there and small enough, before anything is sent.
pub fn check_file(file: &Path) -> Result<(), Failure> {
    let size = std::fs::metadata(file).map_err(|_| Failure::Permanent("The video file is gone from this Mac.".into()))?.len();
    if size > REEL_BYTES_LIMIT {
        return Err(Failure::Permanent(format!("The video is {} MB; Instagram takes Reels of at most 300 MB.", size / (1024 * 1024))));
    }
    Ok(())
}

pub fn check_caption(caption: &str) -> Result<(), Failure> {
    let count = caption.chars().count();
    if count > CAPTION_LIMIT {
        return Err(Failure::Permanent(format!("The caption is {count} characters; Instagram takes at most {CAPTION_LIMIT}.")));
    }
    Ok(())
}

pub struct Client {
    settings: GraphSettings,
    pub(crate) agent: ureq::Agent,
    /// Insight metrics Instagram said it does not know for Reels: not asked for again (until the app is opened again).
    rejected: std::sync::Mutex<Vec<String>>,
}

impl Client {
    pub fn new(settings: GraphSettings) -> Self {
        Self { settings, agent: ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(20)).build(), rejected: std::sync::Mutex::new(Vec::new()) }
    }

    pub fn settings(&self) -> &GraphSettings {
        &self.settings
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}/{}/{}", self.settings.graph_base.trim_end_matches('/'), self.settings.version, path.trim_start_matches('/'))
    }

    /// One call; the answer's JSON, or why not. The token goes in a header, never in the address.
    fn call(&self, request: ureq::Request, token: Option<&str>, body: Body) -> Result<Value, Failure> {
        let mut request = request.timeout(Duration::from_secs(60));
        if let Some(token) = token {
            request = request.set("Authorization", &format!("Bearer {token}"));
        }
        let sent = match body {
            Body::None => request.call(),
            Body::Form(form) => request.send_form(form),
            Body::Multipart { boundary, bytes } => request.set("Content-Type", &format!("multipart/form-data; boundary={boundary}")).send_bytes(&bytes),
        };
        match sent {
            Ok(response) => response.into_json().map_err(|_| temporary("Instagram sent an answer that could not be read.")),
            Err(error) => Err(from_ureq(error)),
        }
    }

    pub(crate) fn get(&self, path: &str, query: &[(&str, &str)], token: Option<&str>) -> Result<Value, Failure> {
        let mut request = self.agent.get(&self.url(path));
        for (key, value) in query {
            request = request.query(key, value);
        }
        self.call(request, token, Body::None)
    }

    pub(crate) fn post(&self, path: &str, form: &[(&str, &str)], token: &str) -> Result<Value, Failure> {
        self.call(self.agent.post(&self.url(path)), Some(token), Body::Form(form))
    }

    // ---- logging in and finding the accounts

    /// The address the browser is sent to for the Facebook login dialog.
    pub fn login_url(&self, app_id: &str, redirect: &str, state: &str, scopes: &[&str]) -> String {
        self.login_url_with(app_id, redirect, state, scopes, false)
    }

    /// The same; `rerequest` makes Facebook ask again about permissions the person said no to before (`auth_type=rerequest`).
    pub fn login_url_with(&self, app_id: &str, redirect: &str, state: &str, scopes: &[&str], rerequest: bool) -> String {
        format!(
            "{}/{}/dialog/oauth?client_id={}&redirect_uri={}&state={}&response_type=code&scope={}{}",
            self.settings.login_base.trim_end_matches('/'),
            self.settings.version,
            encode(app_id),
            encode(redirect),
            encode(state),
            encode(&scopes.join(",")),
            if rerequest { "&auth_type=rerequest" } else { "" },
        )
    }

    /// A short-lived user token (an hour or two) for the code the login dialog sent back. Needs the Meta app's id and secret.
    pub fn user_token_for_code(&self, app_id: &str, app_secret: &str, redirect: &str, code: &str) -> Result<String, Failure> {
        let request = self
            .agent
            .get(&self.url("oauth/access_token"))
            .query("client_id", app_id)
            .query("client_secret", app_secret)
            .query("redirect_uri", redirect)
            .query("code", code);
        let said = self.call(request, None, Body::None)?;
        said["access_token"].as_str().map(str::to_string).ok_or_else(|| Failure::Permanent("Meta did not give a login.".into()))
    }

    /// A long-lived user token (about 60 days) for a short-lived one. Needs the Meta app's id and secret.
    pub fn long_lived_user_token(&self, app_id: &str, app_secret: &str, short: &str) -> Result<String, Failure> {
        let request = self
            .agent
            .get(&self.url("oauth/access_token"))
            .query("grant_type", "fb_exchange_token")
            .query("client_id", app_id)
            .query("client_secret", app_secret)
            .query("fb_exchange_token", short);
        let said = self.call(request, Some(short), Body::None)?;
        said["access_token"].as_str().map(str::to_string).ok_or_else(|| Failure::Permanent("Meta did not give a long-lived login.".into()))
    }

    /// The Facebook Pages a user manages, with each Page's own token (which does not expire) and the Instagram account linked to it.
    /// A Page with no Instagram account is left out. Pages that sit in a Meta business portfolio are not always in `me/accounts`, so the
    /// portfolios' own and client Pages are read too (that needs `business_management`; if it is missing they are simply not found).
    pub fn pages(&self, user_token: &str) -> Result<Vec<PageInfo>, Failure> {
        const FIELDS: &str = "id,name,access_token,instagram_business_account{id,username,profile_picture_url}";
        let mut raw: Vec<Value> = Vec::new();
        let said = self.get("me/accounts", &[("fields", FIELDS), ("limit", "100")], Some(user_token))?;
        raw.extend(said["data"].as_array().cloned().unwrap_or_default());
        if let Ok(businesses) = self.get("me/businesses", &[("fields", "id"), ("limit", "100")], Some(user_token)) {
            for business in businesses["data"].as_array().cloned().unwrap_or_default() {
                let Some(id) = business["id"].as_str() else { continue };
                for edge in ["owned_pages", "client_pages"] {
                    if let Ok(said) = self.get(&format!("{id}/{edge}"), &[("fields", FIELDS), ("limit", "100")], Some(user_token)) {
                        raw.extend(said["data"].as_array().cloned().unwrap_or_default());
                    }
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        let mut found = Vec::new();
        for mut page in raw {
            let Some(page_id) = page["id"].as_str().map(str::to_string) else { continue };
            if !seen.insert(page_id.clone()) {
                continue;
            }
            if page["access_token"].as_str().is_none() || page["instagram_business_account"]["id"].as_str().is_none() {
                if let Ok(more) = self.get(&page_id, &[("fields", FIELDS)], Some(user_token)) {
                    page = more;
                }
            }
            let account = &page["instagram_business_account"];
            let (Some(page_token), Some(ig_user_id)) = (page["access_token"].as_str(), account["id"].as_str()) else { continue };
            found.push(PageInfo {
                page_id,
                page_name: page["name"].as_str().unwrap_or("").to_string(),
                page_token: page_token.to_string(),
                ig_user_id: ig_user_id.to_string(),
                ig_username: account["username"].as_str().unwrap_or("").to_string(),
                ig_picture: account["profile_picture_url"].as_str().map(str::to_string),
            });
        }
        Ok(found)
    }

    /// What Facebook let this login see, in plain words, for when no account is found: the Pages it lists and the permissions granted.
    pub fn what_login_sees(&self, user_token: &str) -> String {
        let pages = self
            .get("me/accounts", &[("fields", "name,instagram_business_account"), ("limit", "100")], Some(user_token))
            .map(|said| {
                let list = said["data"].as_array().cloned().unwrap_or_default();
                let named: Vec<String> = list
                    .iter()
                    .map(|page| {
                        let name = page["name"].as_str().unwrap_or("(no name)");
                        if page["instagram_business_account"]["id"].is_string() { format!("{name} (has Instagram)") } else { format!("{name} (no Instagram linked)") }
                    })
                    .collect();
                if named.is_empty() { "Pages Facebook gave: none".to_string() } else { format!("Pages Facebook gave: {}", named.join(", ")) }
            })
            .unwrap_or_else(|_| "Pages Facebook gave: could not ask".to_string());
        let granted = self
            .get("me/permissions", &[], Some(user_token))
            .map(|said| {
                let list = said["data"].as_array().cloned().unwrap_or_default();
                let mut yes = Vec::new();
                let mut no = Vec::new();
                for item in list {
                    let name = item["permission"].as_str().unwrap_or("").to_string();
                    if item["status"].as_str() == Some("granted") { yes.push(name) } else { no.push(name) }
                }
                format!("Permissions granted: {}{}", if yes.is_empty() { "none".to_string() } else { yes.join(", ") }, if no.is_empty() { String::new() } else { format!(" · declined: {}", no.join(", ")) })
            })
            .unwrap_or_else(|_| "Permissions granted: could not ask".to_string());
        format!("{pages}\n{granted}")
    }

    /// When a token stops working, in seconds since 1970: `None` for one that never expires. Needs the Meta app's id and secret.
    pub fn token_expiry(&self, app_id: &str, app_secret: &str, token: &str) -> Result<Option<i64>, Failure> {
        let app_token = format!("{app_id}|{app_secret}");
        let request = self.agent.get(&self.url("debug_token")).query("input_token", token);
        let said = self.call(request, Some(&app_token), Body::None)?;
        let data = &said["data"];
        if data["is_valid"].as_bool() == Some(false) {
            return Err(Failure::Login("Meta says this login is no longer valid.".into()));
        }
        Ok(data["expires_at"].as_i64().filter(|at| *at > 0))
    }

    /// The account's user name and profile picture: also proves the page's login works.
    pub fn account(&self, ig_user_id: &str, token: &str) -> Result<(String, Option<String>), Failure> {
        let said = self.get(ig_user_id, &[("fields", "username,profile_picture_url")], Some(token))?;
        Ok((said["username"].as_str().unwrap_or("(no user name)").to_string(), said["profile_picture_url"].as_str().map(str::to_string)))
    }

    // ---- a cover picture

    /// Puts a picture on a Page as a photo that is not published (nobody sees it on the Page), and reads back the address Instagram can
    /// fetch it from. Needs the Page's token and the `pages_manage_posts` permission.
    pub fn page_photo(&self, page_id: &str, token: &str, file: &Path) -> Result<PagePhoto, Failure> {
        let bytes = std::fs::read(file).map_err(|_| Failure::Permanent("The cover picture cannot be read.".into()))?;
        let name = file.file_name().map_or_else(|| "cover.jpg".to_string(), |name| name.to_string_lossy().replace('"', ""));
        let boundary = format!("clipkit{:016x}", crate::now_nanos());
        let mut body = Vec::with_capacity(bytes.len() + 512);
        for (key, value) in [("published", "false")] {
            body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{key}\"\r\n\r\n{value}\r\n").as_bytes());
        }
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"source\"; filename=\"{name}\"\r\nContent-Type: image/jpeg\r\n\r\n").as_bytes());
        body.extend_from_slice(&bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let made = self.call(self.agent.post(&self.url(&format!("{page_id}/photos"))), Some(token), Body::Multipart { boundary, bytes: body })?;
        let id = made["id"].as_str().ok_or_else(|| temporary("Facebook did not say where the picture is."))?.to_string();
        let said = self.get(&id, &[("fields", "images")], Some(token))?;
        let url = said["images"][0]["source"].as_str().ok_or_else(|| temporary("Facebook did not give an address for the picture."))?.to_string();
        Ok(PagePhoto { id, url })
    }

    /// Deletes something this app made (a Page photo). Whether it worked is of no importance to the caller.
    pub fn delete(&self, id: &str, token: &str) -> Result<(), Failure> {
        self.call(self.agent.delete(&self.url(id)), Some(token), Body::None).map(|_| ())
    }

    // ---- posting the Reel

    fn upload(&self, container: &str, file: &Path, token: &str, moved: &dyn Fn(Moved)) -> Result<(), Failure> {
        let size = std::fs::metadata(file).map_err(|_| Failure::Permanent("The video file is gone from this Mac.".into()))?.len();
        let file = std::fs::File::open(file).map_err(|_| Failure::Permanent("The video file cannot be read.".into()))?;
        let address = format!("{}/ig-api-upload/{}/{container}", self.settings.upload_base.trim_end_matches('/'), self.settings.version);
        // Meta documents one request for the whole file (`offset` "generally 0", `file_size`); sending it in pieces at other offsets is not
        // documented. So the file goes in one request, streamed, and the bytes handed over are counted for the progress bar.
        let body = Counting::new(file, size, self.settings.upload_takes, moved);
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
                moved(Moved::Uploaded { sent: size, total: size });
                Ok(())
            }
            Err(error) => Err(from_ureq(error)),
        }
    }

    /// How far a container is: `status_code` ("IN_PROGRESS", "FINISHED", "PUBLISHED", "ERROR", "EXPIRED").
    pub fn container_status(&self, container: &str, token: &str) -> Result<String, Failure> {
        let said = self.get(container, &[("fields", "status_code")], Some(token))?;
        Ok(said["status_code"].as_str().unwrap_or("").to_string())
    }

    /// Waits until Instagram has processed the video.
    fn wait_until_ready(&self, container: &str, token: &str, moved: &dyn Fn(Moved)) -> Result<(), Failure> {
        let began = Instant::now();
        let mut checks = 0;
        loop {
            let said = self.get(container, &[("fields", "status_code,status")], Some(token))?;
            match said["status_code"].as_str().unwrap_or("") {
                "FINISHED" => return Ok(()),
                "ERROR" => {
                    let detail = said["status"].as_str().unwrap_or("");
                    return Err(if detail.contains("2207026") {
                        Failure::Permanent("Instagram does not accept this video's format.".into())
                    } else {
                        Failure::Permanent(format!("Instagram could not process the video ({}).", redact(detail)))
                    });
                }
                "EXPIRED" => return Err(Failure::ContainerGone("Instagram dropped the upload; starting it again.".into())),
                // PUBLISHED here means an earlier try got all the way: the caller finds that out first (see `post_reel`).
                _ => {}
            }
            checks += 1;
            moved(Moved::Waiting { checks, waited: began.elapsed() });
            if began.elapsed() >= self.settings.poll_for {
                return Err(temporary("Instagram is taking long to process the video."));
            }
            std::thread::sleep(self.settings.poll_every);
        }
    }

    pub fn permalink(&self, media: &str, token: &str) -> Option<String> {
        self.get(media, &[("fields", "permalink")], Some(token)).ok().and_then(|said| said["permalink"].as_str().map(str::to_string))
    }

    /// Makes a container and sends the video into it. The upload server sometimes fails a good file ("ProcessingFailedError") and takes
    /// it on the next try, so a failed upload is tried again, on a fresh container, before the person is asked to look. A login that ran
    /// out is not tried again.
    fn fresh_upload(&self, ig_user_id: &str, token: &str, reel: &Reel) -> Result<String, Failure> {
        let mut form = vec![("media_type", "REELS"), ("upload_type", "resumable"), ("caption", reel.caption), ("share_to_feed", if reel.share_to_feed { "true" } else { "false" })];
        let offset;
        match &reel.cover {
            Cover::Instagram => {}
            Cover::Url(url) => form.push(("cover_url", url)),
            Cover::Frame(millis) => {
                offset = millis.to_string();
                form.push(("thumb_offset", &offset));
            }
        }
        let mut tries = 1;
        loop {
            let made = self.post(&format!("{ig_user_id}/media"), &form, token)?;
            let id = made["id"].as_str().ok_or_else(|| temporary("Instagram did not start the upload."))?.to_string();
            (reel.progress)(Stage::Container, Some(&id));
            match self.upload(&id, reel.file, token, reel.moved) {
                Ok(()) => return Ok(id),
                Err(failure) if tries < UPLOAD_TRIES && !matches!(failure, Failure::Login(_)) => {
                    tries += 1;
                    std::thread::sleep(self.settings.upload_retry_wait);
                }
                Err(failure) => return Err(failure),
            }
        }
    }

    /// Posts a Reel to the Instagram account `ig_user_id` with that account's Page token: make a container, upload the file, wait, publish.
    pub fn post_reel(&self, ig_user_id: &str, token: &str, reel: &Reel) -> Result<Published, Failure> {
        check_caption(reel.caption)?;
        check_file(reel.file)?;
        // A container from an earlier try is carried on with, after asking where it stands: it may even be published already.
        let mut container = reel.container.clone();
        if let Some(existing) = &container {
            match self.container_status(existing, token) {
                Ok(status) if status == "PUBLISHED" => {
                    return Ok(Published { media_id: existing.clone(), permalink: None });
                }
                Ok(status) if matches!(status.as_str(), "EXPIRED" | "ERROR") => container = None,
                Err(Failure::ContainerGone(_)) => container = None,
                Err(other @ (Failure::Login(_) | Failure::Permanent(_))) => return Err(other),
                _ => {}
            }
        }
        let container = match container {
            Some(container) if reel.uploaded => container,
            // A container from a failed try may no longer take a video ("The ig container is not in the status to upload a video"),
            // so when sending it there fails, a fresh container is made.
            Some(container) => match self.upload(&container, reel.file, token, reel.moved) {
                Ok(()) => container,
                Err(failure @ Failure::Login(_)) => return Err(failure),
                Err(_) => self.fresh_upload(ig_user_id, token, reel)?,
            },
            None => self.fresh_upload(ig_user_id, token, reel)?,
        };
        (reel.progress)(Stage::Processing, Some(&container));
        self.wait_until_ready(&container, token, reel.moved)?;
        // From here on "publish" may have gone out whatever happens next.
        (reel.progress)(Stage::Publish, None);
        let published = match self.post(&format!("{ig_user_id}/media_publish"), &[("creation_id", &container)], token) {
            Ok(said) => said,
            // An answer that says "slow down" or "no" for sure means it did not publish. Trouble without such an answer (no reply, an unreadable
            // one, a 5xx) cannot be told from a post that went out: that is for the person to look at, never for a blind retry.
            Err(Failure::Temporary { retry_after: None, .. }) => {
                return Err(Failure::Unsure("The answer to \"publish\" was lost, so I cannot tell whether it went out.".into()))
            }
            Err(other) => return Err(other),
        };
        let media = published["id"].as_str().ok_or_else(|| Failure::Unsure("Instagram's answer to \"publish\" had no post number.".into()))?.to_string();
        let permalink = self.permalink(&media, token);
        Ok(Published { media_id: media, permalink })
    }
}

/// The numbers Instagram keeps for a Reel. Each is `None` when Instagram did not give it (too early, or the metric is not available).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Numbers {
    pub views: Option<u64>,
    pub reach: Option<u64>,
    pub likes: Option<u64>,
    pub comments: Option<u64>,
    pub shares: Option<u64>,
    pub saved: Option<u64>,
    pub total_interactions: Option<u64>,
    /// How long people watched on average, in milliseconds.
    pub avg_watch_ms: Option<u64>,
    /// All the time the Reel was watched, replays included, in milliseconds.
    pub total_watch_ms: Option<u64>,
}

/// The metrics asked for, by Meta's names for Reels (see the Instagram Platform reference for IG Media Insights). `views` replaced `plays` in 2025.
pub const INSIGHT_METRICS: [&str; 9] = ["views", "reach", "likes", "comments", "shares", "saved", "total_interactions", "ig_reels_avg_watch_time", "ig_reels_video_view_total_time"];

impl Numbers {
    pub fn is_empty(&self) -> bool {
        *self == Numbers::default()
    }

    fn slot(&mut self, metric: &str) -> Option<&mut Option<u64>> {
        Some(match metric {
            "views" => &mut self.views,
            "reach" => &mut self.reach,
            "likes" => &mut self.likes,
            "comments" => &mut self.comments,
            "shares" => &mut self.shares,
            "saved" => &mut self.saved,
            "total_interactions" => &mut self.total_interactions,
            "ig_reels_avg_watch_time" => &mut self.avg_watch_ms,
            "ig_reels_video_view_total_time" => &mut self.total_watch_ms,
            _ => return None,
        })
    }

    /// Reads the answer of `GET /{media}/insights`: `data[].values[0].value` (or `total_value.value`) for each metric. An empty `data` is
    /// "no numbers yet", not zero.
    pub fn from_insights(said: &Value) -> Self {
        let mut numbers = Numbers::default();
        for item in said["data"].as_array().map(Vec::as_slice).unwrap_or_default() {
            let value = item["values"][0]["value"].as_f64().or_else(|| item["total_value"]["value"].as_f64());
            if let (Some(name), Some(value)) = (item["name"].as_str(), value.filter(|value| value.is_finite() && *value >= 0.0)) {
                if let Some(slot) = numbers.slot(name) {
                    *slot = Some(value.round() as u64);
                }
            }
        }
        numbers
    }

    /// Takes what `other` has where this has nothing.
    fn fill_from(&mut self, other: Numbers) {
        self.views = self.views.or(other.views);
        self.reach = self.reach.or(other.reach);
        self.likes = self.likes.or(other.likes);
        self.comments = self.comments.or(other.comments);
        self.shares = self.shares.or(other.shares);
        self.saved = self.saved.or(other.saved);
        self.total_interactions = self.total_interactions.or(other.total_interactions);
        self.avg_watch_ms = self.avg_watch_ms.or(other.avg_watch_ms);
        self.total_watch_ms = self.total_watch_ms.or(other.total_watch_ms);
    }
}

/// How a Reel is doing, as read just now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaStats {
    pub numbers: Numbers,
    /// The Reel's cover picture at an address that works for a while.
    pub thumbnail_url: Option<String>,
}

/// Why the numbers of a Reel could not be read.
#[derive(Debug, Clone, PartialEq)]
pub enum InsightsError {
    /// The login was made before Clipkit asked for `instagram_manage_insights` (or it was not given): connect the account again.
    NeedsPermission(String),
    Failed(Failure),
}

/// Whether Meta's answer says "this login may not read that" (the permission is missing), rather than something about the Reel itself.
pub(crate) fn is_permission_error(body: &Value) -> bool {
    let error = &body["error"];
    let code = error["code"].as_i64().unwrap_or(0);
    let message = error["message"].as_str().unwrap_or("").to_lowercase();
    // Code 10 also says "not enough viewers" for Stories: that is about the media, not about the login.
    if code == 10 && message.contains("viewers") {
        return false;
    }
    matches!(code, 3 | 10) || (200..=299).contains(&code) || message.contains("permission")
}

impl Client {
    fn insights(&self, media: &str, metrics: &[&str], token: &str) -> Result<Numbers, InsightsError> {
        let joined = metrics.join(",");
        let request = self.agent.get(&self.url(&format!("{media}/insights"))).query("metric", &joined).timeout(Duration::from_secs(60)).set("Authorization", &format!("Bearer {token}"));
        match request.call() {
            Ok(response) => response.into_json().map(|said| Numbers::from_insights(&said)).map_err(|_| InsightsError::Failed(temporary("Instagram sent an answer that could not be read."))),
            Err(ureq::Error::Status(status, response)) => {
                let text = response.into_string().unwrap_or_default();
                let body = serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
                if is_permission_error(&body) {
                    let said = body["error"]["message"].as_str().unwrap_or("no reason given");
                    Err(InsightsError::NeedsPermission(redact(said)))
                } else {
                    Err(InsightsError::Failed(explain(status, &body)))
                }
            }
            Err(error) => Err(InsightsError::Failed(from_ureq(error))),
        }
    }

    /// How a posted Reel is doing: its insights (views, reach, likes, comments, shares, saves, average and total watch time), the cover picture,
    /// and the like and comment counts as a fallback for those two. One metric Instagram does not know does not lose the others: when the
    /// whole request is refused as a bad request, the metrics are asked one by one and the refused ones are remembered and left out.
    pub fn media_stats(&self, media: &str, token: &str) -> Result<MediaStats, InsightsError> {
        let rejected = self.rejected.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        let wanted: Vec<&str> = INSIGHT_METRICS.iter().copied().filter(|metric| !rejected.iter().any(|no| no == metric)).collect();
        let mut numbers = Numbers::default();
        let mut refused: Option<Failure> = None;
        match self.insights(media, &wanted, token) {
            Ok(found) => numbers = found,
            Err(InsightsError::Failed(failure @ Failure::Permanent(_))) if wanted.len() > 1 => {
                refused = Some(failure);
                let mut worked = false;
                let mut bad = Vec::new();
                for metric in &wanted {
                    match self.insights(media, &[metric], token) {
                        Ok(found) => {
                            worked = true;
                            numbers.fill_from(found);
                        }
                        Err(InsightsError::Failed(Failure::Permanent(_))) => bad.push(metric.to_string()),
                        Err(other) => return Err(other),
                    }
                }
                // Only when some metric did work is the failure the metric's own: otherwise it is about this Reel (too old, not a Reel).
                if worked {
                    refused = None;
                    self.rejected.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).extend(bad);
                }
            }
            Err(other) => return Err(other),
        }
        let mut thumbnail_url = None;
        if let Ok(said) = self.get(media, &[("fields", "like_count,comments_count,thumbnail_url")], Some(token)) {
            let count = |name: &str| said[name].as_i64().filter(|count| *count >= 0).map(|count| count as u64);
            numbers.fill_from(Numbers { likes: count("like_count"), comments: count("comments_count"), ..Numbers::default() });
            thumbnail_url = said["thumbnail_url"].as_str().map(str::to_string);
        }
        match refused {
            Some(failure) if numbers.is_empty() => Err(InsightsError::Failed(failure)),
            _ => Ok(MediaStats { numbers, thumbnail_url }),
        }
    }
}

/// How many times the video is sent before a failed upload is shown to the person.
const UPLOAD_TRIES: u32 = 3;

/// A reader that counts what is read from it and tells how far it is, at most once per whole percent. With `takes` set it also sleeps so
/// that the whole file takes about that long (the practice mode).
struct Counting<'a, R> {
    inner: R,
    sent: u64,
    total: u64,
    percent: u64,
    takes: Option<Duration>,
    moved: &'a dyn Fn(Moved),
}

impl<'a, R> Counting<'a, R> {
    fn new(inner: R, total: u64, takes: Option<Duration>, moved: &'a dyn Fn(Moved)) -> Self {
        Self { inner, sent: 0, total, percent: 0, takes, moved }
    }
}

impl<R: std::io::Read> std::io::Read for Counting<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let end = buf.len().min(64 * 1024);
        let read = self.inner.read(&mut buf[..end])?;
        if read > 0 {
            self.sent += read as u64;
            if let Some(takes) = self.takes {
                std::thread::sleep(takes.mul_f64(read as f64 / self.total.max(1) as f64));
            }
            let percent = self.sent * 100 / self.total.max(1);
            // The last byte is reported by the caller once Instagram has answered: until then it is not known to have arrived.
            if percent > self.percent && self.sent < self.total {
                self.percent = percent;
                (self.moved)(Moved::Uploaded { sent: self.sent, total: self.total });
            }
        }
        Ok(read)
    }
}

enum Body<'a> {
    None,
    Form(&'a [(&'a str, &'a str)]),
    Multipart { boundary: String, bytes: Vec<u8> },
}

/// Percent-encodes a value for an address.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Reads a form or query string (`a=1&b=two%20words`) into pairs.
pub fn pairs(text: &str) -> Vec<(String, String)> {
    text.split('&')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            (decode(key), decode(value))
        })
        .collect()
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'+' => out.push(b' '),
            b'%' if bytes.get(at + 1..at + 3).is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit)) => {
                out.push(u8::from_str_radix(&text[at + 1..at + 3], 16).unwrap_or(b'?'));
                at += 2;
            }
            other => out.push(other),
        }
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
