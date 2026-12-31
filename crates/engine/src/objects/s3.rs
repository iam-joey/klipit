//! An S3-compatible bucket (Cloudflare R2, Backblaze B2, AWS S3, MinIO) over plain HTTPS with `ureq`.
//!
//! `rusty-s3` only makes and signs the addresses (it has no network code), so this adds no async runtime: each call signs a short-lived
//! address and sends it with the `ureq` the engine already uses. A file bigger than [`SINGLE_PUT`] goes in parts of [`PART`] bytes
//! (multipart upload), read from the disk one part at a time. Errors never carry the address (it holds the signature and the key id).

// `ureq::Error` is big; each request here is retried and turned into a small error of ours at once.
#![allow(clippy::result_large_err)]

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use rusty_s3::actions::{CreateMultipartUpload, ListObjectsV2, S3Action};
use rusty_s3::{Bucket, Credentials, UrlStyle};

use super::{media_type, ObjectInfo, ObjectStore, S3Config};

/// Files up to this size go in one request.
pub const SINGLE_PUT: u64 = 64 * 1024 * 1024;
/// The size of a part of a bigger file (R2 wants every part but the last to be the same size; S3 allows 5 MiB to 5 GiB).
pub const PART: usize = 32 * 1024 * 1024;
/// How long a signed address for one request of ours stays good.
const REQUEST_TTL: Duration = Duration::from_secs(3600);
const TRIES: usize = 3;

pub struct S3Store {
    bucket: Bucket,
    credentials: Credentials,
    agent: ureq::Agent,
}

impl S3Store {
    pub fn new(config: &S3Config) -> Result<S3Store> {
        let endpoint = config.endpoint.parse().map_err(|_| anyhow!("CLIPKIT_S3_ENDPOINT is not an address"))?;
        let style = if config.path_style { UrlStyle::Path } else { UrlStyle::VirtualHost };
        let bucket = Bucket::new(endpoint, style, config.bucket.clone(), config.region.clone()).map_err(|error| anyhow!("the bucket settings are not usable: {error}"))?;
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout_read(Duration::from_secs(120))
            .timeout_write(Duration::from_secs(120))
            .build();
        Ok(S3Store { bucket, credentials: Credentials::new(config.access_key_id.clone(), config.secret_access_key.clone()), agent })
    }

    /// A link anyone who has it can write `key` with, in one request (up to 5 GiB), until `ttl` is over.
    pub fn presigned_put(&self, key: &str, ttl: Duration) -> String {
        self.bucket.put_object(Some(&self.credentials), key).sign(ttl).to_string()
    }

    /// Makes the bucket (for a local MinIO and the tests; a bucket on R2 or S3 is made in their dashboard). One that is already there is fine.
    pub fn create_bucket(&self) -> Result<()> {
        let url = self.bucket.create_bucket(&self.credentials).sign(REQUEST_TTL);
        match self.send("make bucket", || self.agent.put(url.as_str()).call()) {
            Ok(_) => Ok(()),
            Err(error) if error.to_string().contains("BucketAlreadyOwnedByYou") => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Whether the bucket can be reached with these keys (lists one key).
    pub fn check(&self) -> Result<()> {
        self.list_page("", None, 1).map(|_| ())
    }

    fn list_page(&self, prefix: &str, token: Option<&str>, max: usize) -> Result<(Vec<ObjectInfo>, Option<String>)> {
        let mut action = ListObjectsV2::new(&self.bucket, Some(&self.credentials));
        action.with_prefix(prefix);
        action.with_max_keys(max);
        if let Some(token) = token {
            action.with_continuation_token(token);
        }
        let url = action.sign(REQUEST_TTL);
        let body = self.send("list", || self.agent.get(url.as_str()).call())?.into_string().context("list answer unreadable")?;
        let parsed = ListObjectsV2::parse_response(&body).map_err(|error| anyhow!("the list answer was not understood: {error}"))?;
        let found = parsed.contents.into_iter().map(|item| ObjectInfo { key: item.key, size: item.size.unwrap_or(0) }).collect();
        Ok((found, parsed.next_continuation_token))
    }

    /// Runs `request` up to [`TRIES`] times (a server error or a broken connection is tried again), with an error that tells what failed
    /// and never shows the address.
    fn send(&self, what: &str, request: impl Fn() -> std::result::Result<ureq::Response, ureq::Error>) -> Result<ureq::Response> {
        let mut last = String::new();
        for attempt in 0..TRIES {
            match request() {
                Ok(response) => return Ok(response),
                Err(ureq::Error::Status(code, response)) => {
                    let text = response.into_string().unwrap_or_default();
                    // The service's own word for what went wrong (`<Code>NoSuchBucket</Code>`), nothing else of the answer.
                    let word = text.split("<Code>").nth(1).and_then(|rest| rest.split("</Code>").next()).unwrap_or("").chars().take(60).collect::<String>();
                    last = format!("{what}: the storage service answered {code} {word}").trim().to_string();
                    if code < 500 && code != 429 {
                        bail!("{last}");
                    }
                }
                Err(ureq::Error::Transport(transport)) => last = format!("{what}: could not reach the storage service ({:?})", transport.kind()),
            }
            if attempt + 1 < TRIES {
                std::thread::sleep(Duration::from_millis(400 * (attempt as u64 + 1)));
            }
        }
        bail!("{last}")
    }

    fn put_whole(&self, key: &str, file: &Path, len: u64) -> Result<()> {
        let url = self.bucket.put_object(Some(&self.credentials), key).sign(REQUEST_TTL);
        self.send("upload", || {
            let source = File::open(file).map_err(ureq::Error::from)?;
            self.agent.put(url.as_str()).set("Content-Length", &len.to_string()).send(source)
        })?;
        Ok(())
    }

    fn put_parts(&self, key: &str, file: &Path) -> Result<()> {
        let create = self.bucket.create_multipart_upload(Some(&self.credentials), key);
        let url = create.sign(REQUEST_TTL);
        let answer = self.send("upload", || self.agent.post(url.as_str()).call())?.into_string().context("answer unreadable")?;
        let upload_id = CreateMultipartUpload::parse_response(&answer).map_err(|error| anyhow!("the upload start was not understood: {error}"))?.upload_id().to_string();
        let sent = self.send_parts(key, file, &upload_id);
        match sent {
            Ok(etags) => {
                let refs = etags.iter().map(String::as_str);
                let complete = self.bucket.complete_multipart_upload(Some(&self.credentials), key, &upload_id, refs);
                let url = complete.clone().sign(REQUEST_TTL);
                let body = complete.body();
                let answer = self.send("upload", || self.agent.post(url.as_str()).send_string(&body))?.into_string().unwrap_or_default();
                // The service can answer 200 and still say it failed.
                if answer.contains("<Error>") {
                    let word = answer.split("<Code>").nth(1).and_then(|rest| rest.split("</Code>").next()).unwrap_or("");
                    bail!("upload: the storage service could not finish the upload ({word})");
                }
                Ok(())
            }
            Err(error) => {
                let abort = self.bucket.abort_multipart_upload(Some(&self.credentials), key, &upload_id).sign(REQUEST_TTL);
                let _ = self.agent.delete(abort.as_str()).call();
                Err(error)
            }
        }
    }

    fn send_parts(&self, key: &str, file: &Path, upload_id: &str) -> Result<Vec<String>> {
        let mut source = File::open(file).with_context(|| format!("could not read {}", file.display()))?;
        let mut etags = Vec::new();
        let mut buffer = vec![0u8; PART];
        loop {
            let mut filled = 0;
            while filled < PART {
                let n = source.read(&mut buffer[filled..])?;
                if n == 0 {
                    break;
                }
                filled += n;
            }
            if filled == 0 && !etags.is_empty() {
                break;
            }
            let number = u16::try_from(etags.len() + 1).map_err(|_| anyhow!("the file has too many parts"))?;
            let url = self.bucket.upload_part(Some(&self.credentials), key, number, upload_id).sign(REQUEST_TTL);
            let part = &buffer[..filled];
            let response = self.send("upload", || self.agent.put(url.as_str()).set("Content-Length", &part.len().to_string()).send_bytes(part))?;
            let etag = response.header("ETag").ok_or_else(|| anyhow!("upload: the service gave no tag for a part"))?.to_string();
            etags.push(etag);
            if filled < PART {
                break;
            }
        }
        Ok(etags)
    }
}

impl ObjectStore for S3Store {
    fn put(&self, key: &str, file: &Path) -> Result<()> {
        let len = std::fs::metadata(file).with_context(|| format!("could not read {}", file.display()))?.len();
        if len <= SINGLE_PUT {
            self.put_whole(key, file, len)
        } else {
            self.put_parts(key, file)
        }
    }

    fn get(&self, key: &str, dest: &Path) -> Result<u64> {
        let url = self.bucket.get_object(Some(&self.credentials), key).sign(REQUEST_TTL);
        let response = self.send("download", || self.agent.get(url.as_str()).call())?;
        let expected = response.header("Content-Length").and_then(|value| value.parse::<u64>().ok());
        if let Some(folder) = dest.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let part = crate::paths::partial(dest);
        let copied = (|| -> Result<u64> {
            let mut out = File::create(&part)?;
            let n = std::io::copy(&mut response.into_reader(), &mut out)?;
            out.flush()?;
            Ok(n)
        })();
        match copied {
            Ok(n) if expected.is_none_or(|len| len == n) => {
                std::fs::rename(&part, dest)?;
                Ok(n)
            }
            Ok(n) => {
                let _ = std::fs::remove_file(&part);
                bail!("download: only {n} bytes of {} arrived", expected.unwrap_or(0))
            }
            Err(error) => {
                let _ = std::fs::remove_file(&part);
                Err(error.context("download did not finish"))
            }
        }
    }

    fn presigned_get(&self, key: &str, ttl: Duration, download_name: Option<&str>) -> Result<String> {
        let mut action = self.bucket.get_object(Some(&self.credentials), key);
        if let Some(kind) = media_type(Path::new(key)) {
            action.query_mut().insert("response-content-type", kind);
        }
        if let Some(name) = download_name {
            action.query_mut().insert("response-content-disposition", super::content_disposition(name));
        }
        Ok(action.sign(ttl).to_string())
    }

    fn delete(&self, key: &str) -> Result<()> {
        let url = self.bucket.delete_object(Some(&self.credentials), key).sign(REQUEST_TTL);
        match self.send("delete", || self.agent.delete(url.as_str()).call()) {
            Ok(_) => Ok(()),
            Err(error) if error.to_string().contains("answered 404") => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn list(&self, prefix: &str) -> Result<Vec<ObjectInfo>> {
        let mut all = Vec::new();
        let mut token = None;
        loop {
            let (mut page, next) = self.list_page(prefix, token.as_deref(), 1000)?;
            all.append(&mut page);
            match next {
                Some(next) => token = Some(next),
                None => return Ok(all),
            }
        }
    }
}
