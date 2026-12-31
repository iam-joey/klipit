//! The object store a step reads and writes: R2 (or any S3 service) in the cloud, a folder for local runs and tests.
//!
//! A step is not given the bucket. It is given a grant: for each file of its own job it may read or write, one signed
//! address (`grant.rs` makes them, on a machine that opens no one's video). Whoever takes over a step that is reading a
//! stranger's file gets that job's files and nothing else. The bucket's keys (`CLIPKIT_STORAGE=s3` and `CLIPKIT_S3_*`, or
//! `CLIPKIT_STEP_STORE=fs:<folder>`) are used to make grants, and by a step run by hand without one.

// `ureq::Error` is big; each request is tried and turned into a small error of ours at once.
#![allow(clippy::result_large_err)]

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use clipkit_engine::objects::{self, s3::S3Store, ObjectStore};
use clipkit_engine::problem::{Code, Problem};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The addresses of one file: `https://…` signed for one method, or a path on this computer (the folder store).
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Access {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub get: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub put: Option<String>,
}

/// How long a grant is good: longer than a whole job may take.
const GRANT_TTL: Duration = Duration::from_secs(2 * 3600);
const TRIES: u64 = 3;

pub enum Store {
    /// A folder, and the whole of it.
    Folder(PathBuf),
    /// The bucket, with its keys. Everything sits under `prefix` (`CLIPKIT_S3_PREFIX`), usually empty.
    Bucket { inner: Box<S3Store>, prefix: String },
    /// Only the files named, each at its address.
    Granted(BTreeMap<String, Access>),
}

fn web(address: &str) -> bool {
    address.starts_with("https://") || address.starts_with("http://")
}

fn copy(from: &Path, to: &Path) -> Result<u64> {
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let part = to.with_extension("part");
    let bytes = std::fs::copy(from, &part)?;
    std::fs::rename(part, to)?;
    Ok(bytes)
}

/// One request, tried again after a server error or a broken connection. An error never carries the address: it is a
/// password while it lasts.
fn send(what: &str, request: impl Fn() -> std::result::Result<ureq::Response, ureq::Error>) -> Result<Option<ureq::Response>> {
    let mut last = String::new();
    for attempt in 0..TRIES {
        match request() {
            Ok(response) => return Ok(Some(response)),
            Err(ureq::Error::Status(404, _)) => return Ok(None),
            // The range asked of an empty file: the file is there.
            Err(ureq::Error::Status(416, response)) => return Ok(Some(response)),
            Err(ureq::Error::Status(code, _)) => {
                last = format!("{what}: the storage service answered {code}");
                if code < 500 && code != 429 {
                    break;
                }
            }
            Err(ureq::Error::Transport(transport)) => last = format!("{what}: could not reach the storage service ({:?})", transport.kind()),
        }
        std::thread::sleep(Duration::from_millis(400 * (attempt + 1)));
    }
    bail!("{last}")
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15)).timeout_read(Duration::from_secs(120)).timeout_write(Duration::from_secs(120)).redirects(0).build()
}

impl Store {
    /// The grant when the step was given one; otherwise the bucket or folder of the environment.
    pub fn open(grant: Option<&BTreeMap<String, Access>>) -> Result<Store> {
        match grant {
            Some(grant) => Ok(Store::Granted(grant.clone())),
            None => Store::from_env(),
        }
    }

    pub fn from_env() -> Result<Store> {
        if let Some(folder) = std::env::var("CLIPKIT_STEP_STORE").ok().and_then(|value| value.strip_prefix("fs:").map(PathBuf::from)) {
            return Ok(Store::Folder(folder));
        }
        let config = objects::config_from_env()
            .map_err(|problem| anyhow!("{}", problem.message))?
            .ok_or_else(|| Problem::new(Code::BadInput, "No object store is set (CLIPKIT_STORAGE=s3, or CLIPKIT_STEP_STORE=fs:<folder>)."))?;
        let prefix = if config.prefix.is_empty() { String::new() } else { format!("{}/", config.prefix) };
        Ok(Store::Bucket { inner: Box::new(S3Store::new(&config)?), prefix })
    }

    fn check(key: &str) -> Result<()> {
        if key.is_empty() || key.split('/').any(|piece| piece.is_empty() || piece == "." || piece == "..") {
            bail!("not a key");
        }
        Ok(())
    }

    fn granted<'a>(grant: &'a BTreeMap<String, Access>, key: &str, pick: fn(&'a Access) -> Option<&'a String>) -> Result<&'a str> {
        grant.get(key).and_then(pick).map(String::as_str).ok_or_else(|| anyhow!("this step was not given access to {key}"))
    }

    /// The addresses of `key` for the methods asked, for a step's grant.
    pub fn grant(&self, key: &str, get: bool, put: bool) -> Result<Access> {
        Store::check(key)?;
        Ok(match self {
            Store::Folder(root) => {
                let path = root.join(key).display().to_string();
                Access { get: get.then(|| path.clone()), put: put.then_some(path) }
            }
            Store::Bucket { inner, prefix } => {
                let full = format!("{prefix}{key}");
                Access { get: get.then(|| inner.presigned_get(&full, GRANT_TTL, None)).transpose()?, put: put.then(|| inner.presigned_put(&full, GRANT_TTL)) }
            }
            Store::Granted(_) => bail!("a grant cannot make another"),
        })
    }

    pub fn exists(&self, key: &str) -> Result<bool> {
        Store::check(key)?;
        match self {
            Store::Folder(root) => Ok(root.join(key).is_file()),
            Store::Bucket { inner, prefix } => {
                let full = format!("{prefix}{key}");
                Ok(inner.list(&full)?.iter().any(|object| object.key == full))
            }
            Store::Granted(grant) => {
                let address = Store::granted(grant, key, |access| access.get.as_ref())?;
                if !web(address) {
                    return Ok(Path::new(address).is_file());
                }
                // One byte: a signed address is for one method, so it cannot be asked with HEAD.
                Ok(send("look", || agent().get(address).set("Range", "bytes=0-0").call())?.is_some())
            }
        }
    }

    pub fn get(&self, key: &str, dest: &Path) -> Result<u64> {
        Store::check(key)?;
        match self {
            Store::Folder(root) => copy(&root.join(key), dest),
            Store::Bucket { inner, prefix } => inner.get(&format!("{prefix}{key}"), dest),
            Store::Granted(grant) => {
                let address = Store::granted(grant, key, |access| access.get.as_ref())?;
                if !web(address) {
                    return copy(Path::new(address), dest);
                }
                let response = send("download", || agent().get(address).call())?.ok_or_else(|| anyhow!("download: {key} is not there"))?;
                let expected = response.header("Content-Length").and_then(|value| value.parse::<u64>().ok());
                if let Some(folder) = dest.parent() {
                    std::fs::create_dir_all(folder)?;
                }
                let part = dest.with_extension("part");
                let mut out = File::create(&part)?;
                let bytes = std::io::copy(&mut response.into_reader(), &mut out).map_err(|error| anyhow!("download: broke off ({:?})", error.kind()))?;
                out.flush()?;
                if expected.is_some_and(|length| length != bytes) {
                    bail!("download: only part of {key} arrived");
                }
                std::fs::rename(part, dest)?;
                Ok(bytes)
            }
        }
    }

    pub fn put(&self, key: &str, file: &Path) -> Result<()> {
        Store::check(key)?;
        match self {
            Store::Folder(root) => copy(file, &root.join(key)).map(|_| ()),
            Store::Bucket { inner, prefix } => inner.put(&format!("{prefix}{key}"), file),
            Store::Granted(grant) => {
                let address = Store::granted(grant, key, |access| access.put.as_ref())?;
                if !web(address) {
                    return copy(file, Path::new(address)).map(|_| ());
                }
                let length = std::fs::metadata(file)?.len().to_string();
                let kind = objects::media_type(Path::new(key));
                let sent = send("upload", || {
                    let mut request = agent().put(address).set("Content-Length", &length);
                    if let Some(kind) = kind {
                        request = request.set("Content-Type", kind);
                    }
                    request.send(File::open(file).map_err(ureq::Error::from)?)
                })?;
                sent.map(|_| ()).ok_or_else(|| anyhow!("upload: the bucket is not there"))
            }
        }
    }

    /// Copies `from` to `to` when `from` is there; says whether it was. Done through this machine's disk.
    pub fn copy_if_there(&self, from: &str, to: &str, scratch: &Path) -> Result<bool> {
        if !self.exists(from)? {
            return Ok(false);
        }
        let file = scratch.join("copy");
        self.get(from, &file)?;
        self.put(to, &file)?;
        std::fs::remove_file(file)?;
        Ok(true)
    }

    pub fn get_json<T: DeserializeOwned>(&self, key: &str, scratch: &Path) -> Result<T> {
        let file = scratch.join("get.json");
        self.get(key, &file)?;
        let value = serde_json::from_slice(&std::fs::read(&file)?)?;
        std::fs::remove_file(file)?;
        Ok(value)
    }

    pub fn put_json(&self, key: &str, value: &impl Serialize, scratch: &Path) -> Result<()> {
        let file = scratch.join("put.json");
        std::fs::write(&file, serde_json::to_vec(value)?)?;
        self.put(key, &file)?;
        std::fs::remove_file(file)?;
        Ok(())
    }

    /// An address ffmpeg can read `key` from, a piece at a time. It is a password while it lasts: never logged or returned.
    pub fn link(&self, key: &str) -> Result<String> {
        Store::check(key)?;
        match self {
            Store::Granted(grant) => Store::granted(grant, key, |access| access.get.as_ref()).map(str::to_string),
            _ => self.grant(key, true, false)?.get.ok_or_else(|| anyhow!("no address")),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("clipkit-step-{name}-{}", std::process::id()));
        std::fs::create_dir_all(root.join("scratch")).unwrap();
        root
    }

    #[test]
    fn a_folder_stands_in_for_the_bucket() {
        let root = folder("store");
        let scratch = root.join("scratch");
        let store = Store::Folder(root.join("bucket"));
        assert!(!store.exists("u/a/x.json").unwrap());
        store.put_json("u/a/x.json", &vec![1, 2], &scratch).unwrap();
        assert!(!store.exists("u/a/x").unwrap() && store.exists("u/a/x.json").unwrap());
        assert_eq!(store.get_json::<Vec<u8>>("u/a/x.json", &scratch).unwrap(), [1, 2]);
        assert!(store.copy_if_there("u/a/x.json", "cache/y.json", &scratch).unwrap());
        assert!(!store.copy_if_there("cache/none", "u/a/z", &scratch).unwrap());
        assert_eq!(store.link("cache/y.json").unwrap(), root.join("bucket/cache/y.json").display().to_string());
        assert!(store.get("../x", &scratch.join("x")).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_grant_reaches_only_what_it_names_and_only_that_way() {
        let root = folder("grant");
        let scratch = root.join("scratch");
        let bucket = Store::Folder(root.join("bucket"));
        bucket.put_json("u/a/mine", &1, &scratch).unwrap();
        bucket.put_json("u/b/theirs", &2, &scratch).unwrap();
        let store = Store::Granted(BTreeMap::from([("u/a/mine".to_string(), bucket.grant("u/a/mine", true, false).unwrap())]));
        assert_eq!(store.get_json::<u8>("u/a/mine", &scratch).unwrap(), 1);
        for denied in [store.exists("u/b/theirs").map(|_| ()), store.get("u/b/theirs", &scratch.join("t")).map(|_| ()), store.put_json("u/a/mine", &3, &scratch), store.link("u/b/theirs").map(|_| ())] {
            assert!(denied.unwrap_err().to_string().contains("not given access"));
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Answers each request with the next status, and keeps the request lines.
    fn server(statuses: Vec<&'static str>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/b/key?X-Amz-Signature=secret-signature", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            statuses
                .into_iter()
                .map(|status| {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let (mut head, mut length) = (String::new(), 0);
                    loop {
                        let mut line = String::new();
                        reader.read_line(&mut line).unwrap();
                        if line == "\r\n" {
                            break;
                        }
                        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                            length = value.trim().parse().unwrap();
                        }
                        head.push_str(&line);
                    }
                    reader.take(length).read_to_end(&mut Vec::new()).unwrap();
                    write!(stream, "HTTP/1.1 {status}\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").unwrap();
                    head
                })
                .collect()
        });
        (address, handle)
    }

    #[test]
    fn a_signed_address_is_read_and_written_and_never_told() {
        let root = folder("web");
        let file = root.join("scratch/f");
        std::fs::write(&file, "abc").unwrap();
        let (address, seen) = server(vec!["206 Partial Content", "404 Not Found", "200 OK", "403 Forbidden"]);
        let store = Store::Granted(BTreeMap::from([("u/a/c.mp4".to_string(), Access { get: Some(address.clone()), put: Some(address) })]));
        assert!(store.exists("u/a/c.mp4").unwrap());
        assert!(!store.exists("u/a/c.mp4").unwrap());
        store.put("u/a/c.mp4", &file).unwrap();
        let refused = format!("{:#}", store.get("u/a/c.mp4", &file).unwrap_err());
        assert!(refused.contains("403") && !refused.contains("secret-signature"), "{refused}");
        let seen = seen.join().unwrap();
        assert!(seen[0].contains("Range: bytes=0-0") && seen[2].starts_with("PUT ") && seen[2].contains("Content-Type: video/mp4"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
