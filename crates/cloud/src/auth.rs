//! Accounts: password hashing (argon2id), session tokens, the sign-up modes and the sign-in rate limit. The routes that use them
//! are in `routes.rs`; everything here is plain functions so that it is tested without a server.

use std::collections::HashMap;
use std::sync::Mutex;

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use sha2::{Digest, Sha256};

/// How long a session lasts.
pub const SESSION_SECONDS: i64 = 30 * 24 * 60 * 60;
pub const MIN_PASSWORD: usize = 10;

/// Who may sign up (`CLIPKIT_SIGNUPS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signups {
    Open,
    Invite,
    Closed,
}

impl std::str::FromStr for Signups {
    type Err = String;
    fn from_str(text: &str) -> Result<Self, String> {
        match text.trim().to_ascii_lowercase().as_str() {
            "open" => Ok(Signups::Open),
            "invite" | "" => Ok(Signups::Invite),
            "closed" => Ok(Signups::Closed),
            other => Err(format!("CLIPKIT_SIGNUPS is open, invite or closed, not {other:?}")),
        }
    }
}

/// Why a sign-up was refused; the message is what the person reads.
#[derive(Debug, PartialEq, Eq)]
pub enum SignupRefusal {
    Closed,
    BadInvite,
}

/// Checks the mode and the invite code (`codes` is the operator's list).
pub fn check_signup(mode: Signups, codes: &[String], given: Option<&str>) -> Result<(), SignupRefusal> {
    match mode {
        Signups::Open => Ok(()),
        Signups::Closed => Err(SignupRefusal::Closed),
        Signups::Invite => {
            let given = given.map(str::trim).filter(|code| !code.is_empty()).ok_or(SignupRefusal::BadInvite)?;
            if codes.iter().any(|code| same(code, given)) { Ok(()) } else { Err(SignupRefusal::BadInvite) }
        }
    }
}

/// Compares without stopping at the first difference.
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |left, (x, y)| left | (x ^ y)) == 0
}

/// Lower case, no spaces, and the shape of an address; `None` when it is not one.
pub fn clean_email(email: &str) -> Option<String> {
    let email = email.trim().to_ascii_lowercase();
    let (local, domain) = email.split_once('@')?;
    let fine = email.len() <= 254 && !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.') && !email.chars().any(|c| c.is_whitespace() || c.is_control()) && !domain.contains('@');
    fine.then_some(email)
}

/// `n` random bytes from the system.
pub fn random_bytes<const N: usize>() -> [u8; N] {
    use std::io::Read;
    let mut bytes = [0u8; N];
    std::fs::File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut bytes)).expect("the system's random numbers (/dev/urandom)");
    bytes
}

pub fn random_hex<const N: usize>() -> String {
    random_bytes::<N>().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A password as the PHC string that is stored (`$argon2id$...`), with its own random salt.
pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::encode_b64(&random_bytes::<16>()).map_err(|error| error.to_string())?;
    Argon2::default().hash_password(password.as_bytes(), &salt).map(|hash| hash.to_string()).map_err(|error| error.to_string())
}

pub fn verify_password(password: &str, stored: &str) -> bool {
    PasswordHash::new(stored).is_ok_and(|hash| Argon2::default().verify_password(password.as_bytes(), &hash).is_ok())
}

/// What the cookie holds. Only its hash is kept in the database, so a copy of the database signs nobody in.
pub fn new_session_token() -> String {
    random_hex::<32>()
}

pub fn session_hash(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Counts failed sign-ins per key (an email, an address) in a sliding window. Time is given by the caller (seconds).
pub struct RateLimit {
    max: usize,
    window: i64,
    failures: Mutex<HashMap<String, Vec<i64>>>,
}

impl RateLimit {
    pub fn new(max: usize, window_seconds: i64) -> Self {
        Self { max, window: window_seconds, failures: Mutex::new(HashMap::new()) }
    }

    /// Whether `key` may try now: fewer than `max` failures in the window.
    pub fn allowed(&self, key: &str, now: i64) -> bool {
        let mut failures = self.failures.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match failures.get_mut(key) {
            Some(times) => {
                times.retain(|at| now - at < self.window);
                if times.is_empty() {
                    failures.remove(key);
                    true
                } else {
                    times.len() < self.max
                }
            }
            None => true,
        }
    }

    pub fn fail(&self, key: &str, now: i64) {
        let mut failures = self.failures.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        failures.entry(key.to_string()).or_default().push(now);
        // The map does not grow without end: forget keys whose failures are all old.
        if failures.len() > 10_000 {
            failures.retain(|_, times| times.iter().any(|at| now - at < self.window));
        }
    }

    pub fn clear(&self, key: &str) {
        self.failures.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    #[test]
    fn a_password_hashes_to_argon2id_with_its_own_salt_and_verifies() {
        let one = hash_password("correct horse battery").unwrap();
        let two = hash_password("correct horse battery").unwrap();
        assert!(one.starts_with("$argon2id$"));
        assert_ne!(one, two);
        assert!(verify_password("correct horse battery", &one));
        assert!(!verify_password("correct horse batterz", &one));
        assert!(!verify_password("anything", "not a hash"));
    }

    #[test]
    fn emails_are_cleaned_and_odd_ones_refused() {
        assert_eq!(clean_email("  Ada@Example.COM "), Some("ada@example.com".into()));
        for bad in ["", "ada", "ada@", "@example.com", "ada@example", "a b@example.com", "a@@example.com", "ada@.com"] {
            assert_eq!(clean_email(bad), None, "{bad}");
        }
    }

    #[test]
    fn signup_modes() {
        let codes = vec!["alpha".to_string(), "beta".to_string()];
        assert_eq!(check_signup(Signups::Open, &codes, None), Ok(()));
        assert_eq!(check_signup(Signups::Closed, &codes, Some("alpha")), Err(SignupRefusal::Closed));
        assert_eq!(check_signup(Signups::Invite, &codes, Some("beta")), Ok(()));
        assert_eq!(check_signup(Signups::Invite, &codes, Some(" alpha ")), Ok(()));
        assert_eq!(check_signup(Signups::Invite, &codes, Some("gamma")), Err(SignupRefusal::BadInvite));
        assert_eq!(check_signup(Signups::Invite, &codes, None), Err(SignupRefusal::BadInvite));
        assert_eq!(check_signup(Signups::Invite, &codes, Some("")), Err(SignupRefusal::BadInvite));
        // No codes configured: nobody gets in by invite.
        assert_eq!(check_signup(Signups::Invite, &[], Some("")), Err(SignupRefusal::BadInvite));
        assert_eq!("closed".parse::<Signups>(), Ok(Signups::Closed));
        assert_eq!("".parse::<Signups>(), Ok(Signups::Invite));
        assert!("sometimes".parse::<Signups>().is_err());
    }

    #[test]
    fn sessions_work_until_they_expire_and_are_stored_only_as_a_hash() {
        let db = Db::in_memory().unwrap();
        let id = db.create_user("ada@example.com", "hash", 100).unwrap().unwrap();
        assert_eq!(db.create_user("ada@example.com", "other", 101).unwrap(), None, "the email is taken");
        let token = new_session_token();
        assert_eq!(token.len(), 64);
        db.add_session(&session_hash(&token), id, 100, 100 + SESSION_SECONDS).unwrap();
        assert_ne!(session_hash(&token), token);
        assert_eq!(db.user_of_session(&session_hash(&token), 200).unwrap().map(|user| user.id), Some(id));
        assert!(db.user_of_session(&session_hash("another"), 200).unwrap().is_none());
        // The last second it is good, and at the expiry it is not (and is deleted).
        assert!(db.user_of_session(&session_hash(&token), 100 + SESSION_SECONDS - 1).unwrap().is_some());
        assert!(db.user_of_session(&session_hash(&token), 100 + SESSION_SECONDS).unwrap().is_none());
        assert!(db.user_of_session(&session_hash(&token), 150).unwrap().is_none(), "it was deleted");
    }

    #[test]
    fn logout_and_disabling_end_a_session() {
        let db = Db::in_memory().unwrap();
        let id = db.create_user("ada@example.com", "hash", 0).unwrap().unwrap();
        db.add_session("one", id, 0, 1000).unwrap();
        db.add_session("two", id, 0, 1000).unwrap();
        db.delete_session("one").unwrap();
        assert!(db.user_of_session("one", 1).unwrap().is_none());
        assert!(db.user_of_session("two", 1).unwrap().is_some());
        db.set_disabled("ada@example.com", true).unwrap();
        assert!(db.user_of_session("two", 1).unwrap().is_none());
        assert_eq!(db.delete_expired_sessions(2000).unwrap(), 1);
    }

    #[test]
    fn the_rate_limit_blocks_after_max_failures_and_frees_after_the_window() {
        let limit = RateLimit::new(3, 60);
        for at in [0, 1, 2] {
            assert!(limit.allowed("ada", at));
            limit.fail("ada", at);
        }
        assert!(!limit.allowed("ada", 3));
        assert!(limit.allowed("bob", 3), "another key is not affected");
        assert!(!limit.allowed("ada", 59));
        assert!(limit.allowed("ada", 61), "the failures at 0 and 1 are out of the window; one is left");
        limit.fail("ada", 61);
        assert!(limit.allowed("ada", 61));
        limit.fail("ada", 61);
        assert!(!limit.allowed("ada", 61));
        assert!(limit.allowed("ada", 200), "all are old");
        limit.clear("ada");
        assert!(limit.allowed("ada", 63));
    }
}
