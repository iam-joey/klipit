//! The object store a step reads and writes: R2 (or any S3 service) in the cloud, set with the engine's `CLIPKIT_STORAGE=s3`
//! and `CLIPKIT_S3_*` variables; a folder for local runs and tests (`CLIPKIT_STEP_STORE=fs:/some/folder`).

use std::path::Path;
use std::time::Duration;

use anyhow::{anyhow, Result};
use clipkit_engine::objects::{self, fs::FsStore, s3::S3Store, ObjectStore};
use clipkit_engine::problem::{Code, Problem};
use serde::de::DeserializeOwned;
use serde::Serialize;

pub struct Store {
    inner: Box<dyn ObjectStore>,
    /// The whole store sits under this (`CLIPKIT_S3_PREFIX`), with a slash at the end; usually empty.
    prefix: String,
}

impl Store {
    pub fn from_env() -> Result<Store> {
        if let Some(folder) = std::env::var("CLIPKIT_STEP_STORE").ok().and_then(|value| value.strip_prefix("fs:").map(str::to_string)) {
            return Ok(Store { inner: Box::new(FsStore::new(folder)), prefix: String::new() });
        }
        let config = objects::config_from_env()
            .map_err(|problem| anyhow!("{}", problem.message))?
            .ok_or_else(|| Problem::new(Code::BadInput, "No object store is set (CLIPKIT_STORAGE=s3, or CLIPKIT_STEP_STORE=fs:<folder>)."))?;
        let prefix = if config.prefix.is_empty() { String::new() } else { format!("{}/", config.prefix) };
        Ok(Store { inner: Box::new(S3Store::new(&config)?), prefix })
    }

    #[cfg(test)]
    pub fn folder(root: &Path) -> Store {
        Store { inner: Box::new(FsStore::new(root)), prefix: String::new() }
    }

    fn full(&self, key: &str) -> String {
        format!("{}{key}", self.prefix)
    }

    pub fn exists(&self, key: &str) -> Result<bool> {
        let full = self.full(key);
        Ok(self.inner.list(&full)?.iter().any(|object| object.key == full))
    }

    pub fn get(&self, key: &str, dest: &Path) -> Result<u64> {
        self.inner.get(&self.full(key), dest)
    }

    pub fn put(&self, key: &str, file: &Path) -> Result<()> {
        self.inner.put(&self.full(key), file)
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
        let link = self.inner.presigned_get(&self.full(key), Duration::from_secs(2 * 3600), None)?;
        // The folder store's links are the files themselves.
        Ok(link.strip_prefix("file://").and_then(|path| path.split_once('?')).map_or(link.clone(), |(path, _)| path.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_stands_in_for_the_bucket() {
        let root = std::env::temp_dir().join(format!("clipkit-step-store-{}", std::process::id()));
        let scratch = root.join("scratch");
        std::fs::create_dir_all(&scratch).unwrap();
        let store = Store::folder(&root.join("bucket"));
        assert!(!store.exists("u/a/x.json").unwrap());
        store.put_json("u/a/x.json", &vec![1, 2], &scratch).unwrap();
        // A key that only starts the same is not the key.
        assert!(!store.exists("u/a/x").unwrap() && store.exists("u/a/x.json").unwrap());
        assert_eq!(store.get_json::<Vec<u8>>("u/a/x.json", &scratch).unwrap(), [1, 2]);
        assert!(store.copy_if_there("u/a/x.json", "cache/y.json", &scratch).unwrap());
        assert!(!store.copy_if_there("cache/none", "u/a/z", &scratch).unwrap());
        assert_eq!(store.link("cache/y.json").unwrap(), root.join("bucket/cache/y.json").display().to_string());
        std::fs::remove_dir_all(root).unwrap();
    }
}
