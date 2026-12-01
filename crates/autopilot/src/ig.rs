//! Posting a Reel to Instagram. A [`Publisher`] does it; the real one speaks Meta's official Graph API (the Reels publishing flow of "Instagram
//! API with Facebook Login": make a container, upload the file from this Mac, wait until Instagram has processed it, publish it), and a
//! dry-run one only pretends, for as long as no page is connected.
//!
//! The rules the rest of the program relies on:
//! * what was sent to Instagram is written down as it happens ([`Phase`]), so that a restart knows what is safe to do again;
//! * "publish" is never asked for twice for one container, and when its outcome is not known (a timeout) the answer is [`Failure::Unsure`],
//!   which stops everything and asks the founder, rather than risking a double post.

use std::path::Path;

use clipkit_instagram::graph::{check_caption, Client, Cover, Reel, Stage};
pub use clipkit_instagram::graph::{Failure, GraphSettings, PageInfo, CAPTION_LIMIT};

use crate::secrets::{instagram_account, Secrets};
use crate::store::{Account, Phase};

/// What the media id of a pretended post starts with.
pub const PRACTICE_PREFIX: &str = "practice-";

/// What a successful post gives back.
#[derive(Debug, Clone, PartialEq)]
pub struct Published {
    pub media_id: String,
    pub permalink: Option<String>,
    /// It only pretended (the dry-run publisher): nothing is on Instagram.
    pub pretend: bool,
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

/// Meta's addresses for the given version, unless `CLIPKIT_AUTOPILOT_GRAPH_BASE` and `CLIPKIT_AUTOPILOT_UPLOAD_BASE` say otherwise (a trial run).
pub fn settings(version: &str) -> GraphSettings {
    let mut settings = GraphSettings::new(version);
    if let Ok(base) = std::env::var("CLIPKIT_AUTOPILOT_GRAPH_BASE") {
        settings.graph_base = base;
    }
    if let Ok(base) = std::env::var("CLIPKIT_AUTOPILOT_UPLOAD_BASE") {
        settings.upload_base = base;
    }
    settings
}

/// The real publisher: Meta's Graph API (the shared client), with each page's token from the Keychain.
pub struct Graph {
    client: Client,
    secrets: std::sync::Arc<Secrets>,
}

impl Graph {
    pub fn new(settings: GraphSettings, secrets: std::sync::Arc<Secrets>) -> Self {
        Self { client: Client::new(settings), secrets }
    }

    fn token(&self, account: &Account) -> Result<String, Failure> {
        self.secrets
            .get(&instagram_account(&account.name))
            .ok_or_else(|| Failure::Login(format!("There is no login saved for the page \"{}\". Run `clipkit-autopilot accounts add`.", account.name)))
    }

    // ---- connecting a page (used by `accounts add`)

    /// A long-lived user token (about 60 days) for a short-lived one, which needs the Meta app's id and secret.
    pub fn long_lived_user_token(&self, app_id: &str, app_secret: &str, short: &str) -> Result<String, Failure> {
        self.client.long_lived_user_token(app_id, app_secret, short)
    }

    /// The Facebook Pages a user manages, with each Page's own token (which does not expire) and the Instagram account linked to it.
    pub fn pages(&self, user_token: &str) -> Result<Vec<PageInfo>, Failure> {
        self.client.pages(user_token)
    }

    /// When a token stops working, in seconds since 1970: `None` for one that never expires. Needs the Meta app's id and secret.
    pub fn token_expiry(&self, app_id: &str, app_secret: &str, token: &str) -> Result<Option<i64>, Failure> {
        self.client.token_expiry(app_id, app_secret, token)
    }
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
        let progress = |stage: Stage, container: Option<&str>| match stage {
            Stage::Container => (job.progress)(Phase::Container, container),
            Stage::Publish => (job.progress)(Phase::Publish, None),
            Stage::Processing => {}
        };
        // A container from an earlier try already has its video.
        let reel = Reel { file: job.file, caption: job.caption, share_to_feed: true, cover: Cover::Instagram, container: job.container.clone(), uploaded: true, progress: &progress, moved: &|_| {} };
        let published = self.client.post_reel(ig, &token, &reel)?;
        Ok(Published { media_id: published.media_id, permalink: published.permalink, pretend: false })
    }

    fn check(&self, account: &Account, container: &str) -> Result<Option<Published>, Failure> {
        let token = self.token(account)?;
        let status = self.client.container_status(container, &token)?;
        Ok((status == "PUBLISHED").then(|| Published { media_id: container.to_string(), permalink: None, pretend: false }))
    }

    fn who(&self, account: &Account) -> Result<String, Failure> {
        let token = self.token(account)?;
        let ig = account.ig_user_id.as_deref().ok_or_else(|| Failure::Login("no Instagram account id saved".into()))?;
        Ok(self.client.account(ig, &token)?.0)
    }
}
