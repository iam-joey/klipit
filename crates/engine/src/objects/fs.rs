//! A folder standing in for a bucket: for tests of the storage logic that need no service. Links are `file://` addresses.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Result};

use super::{ObjectInfo, ObjectStore};

pub struct FsStore {
    root: PathBuf,
}

impl FsStore {
    pub fn new(root: impl Into<PathBuf>) -> FsStore {
        FsStore { root: root.into() }
    }

    fn path(&self, key: &str) -> Result<PathBuf> {
        if key.is_empty() || key.starts_with('/') || key.split('/').any(|piece| piece.is_empty() || piece == "..") {
            bail!("not a key");
        }
        Ok(self.root.join(key))
    }
}

impl ObjectStore for FsStore {
    fn put(&self, key: &str, file: &Path) -> Result<()> {
        let to = self.path(key)?;
        std::fs::create_dir_all(to.parent().expect("a folder"))?;
        std::fs::copy(file, to)?;
        Ok(())
    }

    fn get(&self, key: &str, dest: &Path) -> Result<u64> {
        let from = self.path(key)?;
        if let Some(folder) = dest.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let part = crate::paths::partial(dest);
        let n = std::fs::copy(from, &part)?;
        std::fs::rename(part, dest)?;
        Ok(n)
    }

    fn presigned_get(&self, key: &str, ttl: Duration, download_name: Option<&str>) -> Result<String> {
        let name = download_name.map(|name| format!("&name={name}")).unwrap_or_default();
        Ok(format!("file://{}?ttl={}{name}", self.path(key)?.display(), ttl.as_secs()))
    }

    fn delete(&self, key: &str) -> Result<()> {
        match std::fs::remove_file(self.path(key)?) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    fn list(&self, prefix: &str) -> Result<Vec<ObjectInfo>> {
        fn walk(folder: &Path, root: &Path, out: &mut Vec<ObjectInfo>) {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, root, out);
                } else if let Ok(rel) = path.strip_prefix(root) {
                    out.push(ObjectInfo { key: rel.to_string_lossy().replace('\\', "/"), size: entry.metadata().map_or(0, |meta| meta.len()) });
                }
            }
        }
        let mut all = Vec::new();
        walk(&self.root, &self.root, &mut all);
        all.retain(|item| item.key.starts_with(prefix));
        all.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(all)
    }
}
