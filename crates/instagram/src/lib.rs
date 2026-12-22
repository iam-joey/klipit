//! Posting a Reel to Instagram from the Mac app, through Meta's official Graph API ("Instagram API with Facebook Login").
//!
//! Each person brings their own free Meta app (an App ID and App Secret, kept in the Keychain), logs in with Facebook once in their own
//! browser, and Clipkit keeps each Instagram account's Page token (also in the Keychain). A post is a saved record ([`queue::Post`]) that a
//! worker carries out: export the clip, put the cover on the Page as an unpublished photo, upload the video straight from this Mac, wait
//! for Instagram, publish. Instagram's API has no scheduling, so a post for later waits in the saved queue and goes out when the worker finds
//! its time has come while Clipkit is running.
//!
//! * [`graph`]: the Graph API calls, and what each failure means. Shared with the autopilot helper.
//! * [`service`]: the person's Meta app, the login and the connected accounts.
//! * [`queue`]: the posts, saved, and the worker.
//! * [`stats`]: how each posted Reel is doing (views, likes, watch time), asked for again and again for a while and kept.
//! * [`boost_pick`]: which posted Reel is worth boosting, which is not, and why, from the same numbers.
//! * [`lessons`]: what works: which kinds of clips do best, learned from the posted Reels' numbers.
//! * [`ads`] and [`boost`]: running a posted Reel as a paid ad (the Marketing API), with the money safety rules, only when the person sets Boost up.
//! * [`fake`]: a stand-in for Meta on a local port, for the tests and the practice mode.

pub mod ads;
pub mod boost;
pub mod boost_pick;
pub mod fake;
pub mod graph;
pub mod lessons;
pub mod queue;
pub mod redact;
pub mod secrets;
pub mod service;
pub mod stats;

pub use graph::{Failure, GraphSettings};

/// The port the app listens on while the person logs in. It is fixed, because the address is typed into the person's Meta app.
pub const REDIRECT_PORT: u16 = 47813;
pub const REDIRECT_PATH: &str = "/instagram/callback";

/// The address the Facebook login sends the browser back to, which the person pastes into their Meta app.
pub fn redirect_url() -> String {
    format!("http://localhost:{REDIRECT_PORT}{REDIRECT_PATH}")
}

/// The redirect address when the app is reached at a public web address (`https://clipkit.example.com`, with or without a trailing slash):
/// the server there answers `/instagram/callback`, which is the path the person pastes into their Meta app.
pub fn redirect_url_at(public_url: &str) -> String {
    format!("{}{REDIRECT_PATH}", public_url.trim_end_matches('/'))
}

/// What the app asks Facebook for: listing the Pages and their Instagram accounts, publishing Reels, putting the cover picture on a Page
/// as a photo that is not published, and reading how each Reel is doing (`instagram_manage_insights`).
pub const SCOPES: [&str; 7] =
    ["instagram_basic", "instagram_content_publish", "instagram_manage_insights", "pages_show_list", "pages_read_engagement", "pages_manage_posts", "business_management"];

pub(crate) fn now_nanos() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos() as u64)
}

#[cfg(test)]
mod tests;
