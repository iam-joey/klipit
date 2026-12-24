//! The keys, for a system with no Keychain: one encrypted file, `secrets.enc`, in the data folder.
//!
//! It is what a Linux server, a Docker volume or a Windows PC has in place of the Mac's Keychain ([`crate::secrets`] picks which). The file holds every
//! key as one JSON object, sealed with ChaCha20-Poly1305 (a new random nonce each time it is written, the header as the authenticated data).
//!
//! Where the sealing key comes from is the one choice that matters, and what each gives:
//! - `CLIPKIT_SECRETS_PASSPHRASE` set: the key is made from it (PBKDF2-HMAC-SHA256, 210,000 rounds, a salt kept in the file). Nothing that can read the data
//!   folder can read the keys. This is what to use for a server.
//! - not set: a random key is made once and kept in `secrets.key` beside the file, for its owner only. A backup of the file alone, or a copy of it posted by
//!   mistake, shows nothing; a program that runs as the same user (or a backup that takes the whole folder) can read both. It is the same trust the Keychain
//!   gives the programs of one login, without the Keychain's prompts, and is the best a program can do with no secret of its own.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{anyhow, bail, Context, Result};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};

const MAGIC: &[u8; 6] = b"CKSEC1";
const BY_KEY_FILE: u8 = 0;
const BY_PASSPHRASE: u8 = 1;
const ROUNDS: u32 = 210_000;
const HEADER: usize = MAGIC.len() + 1 + 16;
const NONCE: usize = 12;

/// The file of keys in `dir`, and how it is opened.
pub struct Vault<'a> {
    pub dir: &'a Path,
    pub passphrase: Option<&'a str>,
}

/// One read-and-write at a time in this program (two programs at once are not guarded against, as with any file that is written whole).
static TURN: Mutex<()> = Mutex::new(());

fn name(service: &str, account: &str) -> String {
    format!("{service}/{account}")
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes)
        .map_err(|error| anyhow!("no random numbers to make a key from: {error}"))?;
    Ok(bytes)
}

impl Vault<'_> {
    fn file(&self) -> PathBuf {
        self.dir.join("secrets.enc")
    }

    fn key_file(&self) -> PathBuf {
        self.dir.join("secrets.key")
    }

    /// The sealing key for a file made `mode`, with `salt`.
    fn key(&self, mode: u8, salt: &[u8], make: bool) -> Result<[u8; 32]> {
        let mut key = [0u8; 32];
        match mode {
            BY_PASSPHRASE => {
                let passphrase = self.passphrase.filter(|text| !text.is_empty()).ok_or_else(|| anyhow!("the saved keys are locked with a passphrase: set CLIPKIT_SECRETS_PASSPHRASE to it"))?;
                pbkdf2::pbkdf2_hmac::<sha2::Sha256>(passphrase.as_bytes(), salt, ROUNDS, &mut key);
            }
            _ => {
                let file = self.key_file();
                match std::fs::read(&file) {
                    Ok(bytes) if bytes.len() == 32 => key.copy_from_slice(&bytes),
                    Ok(_) => bail!("{} is not a key file", file.display()),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound && make => {
                        key = random()?;
                        write_private(&file, &key)?;
                    }
                    Err(error) => {
                        return Err(anyhow!(error)).with_context(|| {
                            format!(
                                "could not read {}; without it the saved keys cannot be opened",
                                file.display()
                            )
                        })
                    }
                }
            }
        }
        Ok(key)
    }

    fn read(&self) -> Result<BTreeMap<String, String>> {
        let bytes = match std::fs::read(self.file()) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(BTreeMap::new())
            }
            Err(error) => return Err(error.into()),
        };
        if bytes.len() < HEADER + NONCE || &bytes[..MAGIC.len()] != MAGIC {
            bail!("{} is not a file of keys", self.file().display());
        }
        let (header, rest) = bytes.split_at(HEADER);
        let (nonce, sealed) = rest.split_at(NONCE);
        let key = self.key(header[MAGIC.len()], &header[MAGIC.len() + 1..], false)?;
        let opened = ChaCha20Poly1305::new(Key::from_slice(&key))
            .decrypt(Nonce::from_slice(nonce), Payload { msg: sealed, aad: header })
            .map_err(|_| anyhow!("the saved keys could not be opened: wrong passphrase, or secrets.key is not the one they were made with"))?;
        Ok(serde_json::from_slice(&opened)?)
    }

    fn write(&self, keys: &BTreeMap<String, String>) -> Result<()> {
        // A file that is there keeps the way it was locked; a new one is locked with the passphrase when there is one.
        let mode = match std::fs::read(self.file()) {
            Ok(old) if old.len() > MAGIC.len() => old[MAGIC.len()],
            _ if self.passphrase.is_some_and(|text| !text.is_empty()) => BY_PASSPHRASE,
            _ => BY_KEY_FILE,
        };
        let salt: [u8; 16] = random()?;
        let nonce: [u8; NONCE] = random()?;
        let mut header = MAGIC.to_vec();
        header.push(mode);
        header.extend_from_slice(&salt);
        // An old file keeps its salt (so that a passphrase made for it still opens it).
        if let Ok(old) = std::fs::read(self.file()) {
            if old.len() >= HEADER {
                header[MAGIC.len() + 1..HEADER].copy_from_slice(&old[MAGIC.len() + 1..HEADER]);
            }
        }
        let key = self.key(mode, &header[MAGIC.len() + 1..], true)?;
        let sealed = ChaCha20Poly1305::new(Key::from_slice(&key))
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: &serde_json::to_vec(keys)?,
                    aad: &header,
                },
            )
            .map_err(|_| anyhow!("the keys could not be sealed"))?;
        let mut out = header;
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed);
        std::fs::create_dir_all(self.dir)?;
        write_private(&self.file(), &out)
    }

    pub fn get(&self, service: &str, account: &str) -> Option<String> {
        let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        self.read()
            .map_err(|error| tracing::warn!("{error:#}"))
            .ok()?
            .remove(&name(service, account))
            .filter(|key| !key.is_empty())
    }

    pub fn set(&self, service: &str, account: &str, secret: &str) -> Result<()> {
        let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut keys = self.read()?;
        keys.insert(name(service, account), secret.to_string());
        self.write(&keys)
    }

    pub fn remove(&self, service: &str, account: &str) -> Result<bool> {
        let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut keys = self.read()?;
        let had = keys.remove(&name(service, account)).is_some();
        if had {
            self.write(&keys)?;
        }
        Ok(had)
    }
}

/// Writes `bytes` to `file` (through a `.part` file, so that a crash leaves the old one), readable by its owner only.
fn write_private(file: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let part = crate::paths::partial(file);
    let _ = std::fs::remove_file(&part);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(&part)?.write_all(bytes)?;
    std::fs::rename(&part, file).with_context(|| format!("could not save {}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        crate::process::scratch(&format!("vault-{name}"))
    }

    #[test]
    fn a_key_is_saved_read_and_removed_and_is_not_in_the_file_as_written() {
        let dir = folder("roundtrip");
        let vault = Vault {
            dir: &dir,
            passphrase: None,
        };
        assert_eq!(vault.get("clipkit", "deepgram"), None);
        vault.set("clipkit", "deepgram", "dg-secret-123").unwrap();
        vault.set("clipkit", "other", "o-456").unwrap();
        vault.set("other-service", "deepgram", "elsewhere").unwrap();
        assert_eq!(
            vault.get("clipkit", "deepgram").as_deref(),
            Some("dg-secret-123")
        );
        assert_eq!(
            vault.get("other-service", "deepgram").as_deref(),
            Some("elsewhere")
        );
        let raw = std::fs::read(dir.join("secrets.enc")).unwrap();
        assert!(
            !String::from_utf8_lossy(&raw).contains("dg-secret-123"),
            "the file holds the key in the clear"
        );
        assert!(vault.remove("clipkit", "deepgram").unwrap());
        assert!(!vault.remove("clipkit", "deepgram").unwrap());
        assert_eq!(vault.get("clipkit", "deepgram"), None);
        assert_eq!(vault.get("clipkit", "other").as_deref(), Some("o-456"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for file in ["secrets.enc", "secrets.key"] {
                assert_eq!(
                    dir.join(file).metadata().unwrap().permissions().mode() & 0o777,
                    0o600,
                    "{file}"
                );
            }
        }
    }

    #[test]
    fn a_passphrase_locks_the_file_and_the_wrong_one_opens_nothing() {
        let dir = folder("passphrase");
        let vault = Vault {
            dir: &dir,
            passphrase: Some("correct horse"),
        };
        vault.set("clipkit", "a", "key-a").unwrap();
        assert!(
            !dir.join("secrets.key").exists(),
            "a passphrase needs no key file"
        );
        assert_eq!(vault.get("clipkit", "a").as_deref(), Some("key-a"));
        assert_eq!(
            Vault {
                dir: &dir,
                passphrase: Some("wrong")
            }
            .get("clipkit", "a"),
            None
        );
        assert_eq!(
            Vault {
                dir: &dir,
                passphrase: None
            }
            .get("clipkit", "a"),
            None
        );
        assert!(
            Vault {
                dir: &dir,
                passphrase: None
            }
            .set("clipkit", "b", "key-b")
            .is_err(),
            "a locked file is not overwritten by a program that cannot read it"
        );
        // Saving with the passphrase keeps it openable.
        vault.set("clipkit", "b", "key-b").unwrap();
        assert_eq!(vault.get("clipkit", "b").as_deref(), Some("key-b"));
        assert_eq!(vault.get("clipkit", "a").as_deref(), Some("key-a"));
    }

    #[test]
    fn a_damaged_file_or_a_lost_key_file_gives_nothing_and_is_not_made_worse() {
        let dir = folder("damaged");
        let vault = Vault {
            dir: &dir,
            passphrase: None,
        };
        vault.set("clipkit", "a", "key-a").unwrap();
        let sealed = std::fs::read(dir.join("secrets.enc")).unwrap();
        let mut flipped = sealed.clone();
        *flipped.last_mut().unwrap() ^= 1;
        std::fs::write(dir.join("secrets.enc"), &flipped).unwrap();
        assert_eq!(vault.get("clipkit", "a"), None);
        std::fs::write(dir.join("secrets.enc"), &sealed).unwrap();
        std::fs::write(dir.join("secrets.key"), [0u8; 32]).unwrap();
        assert_eq!(
            vault.get("clipkit", "a"),
            None,
            "another key file opens nothing"
        );
        std::fs::write(dir.join("secrets.enc"), b"not a vault").unwrap();
        assert!(vault.set("clipkit", "b", "x").is_err());
        assert_eq!(
            std::fs::read(dir.join("secrets.enc")).unwrap(),
            b"not a vault"
        );
    }
}
