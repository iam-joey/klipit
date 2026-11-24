//! The product's name, where it is kept in one place: `app.json` at the top of the repository.
//!
//! "Clipkit" is a working name. The display name, the bundle id and the name of the folders on the Mac
//! (Application Support, Movies) all come from that one file, and the app's window title and bundle are made from it
//! too (`apps/desktop/scripts/sync-name.mjs`), so renaming is a one-line change there.

use std::sync::OnceLock;

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct Brand {
    /// What people see: the window title, the menu, the texts.
    pub name: String,
    /// The Mac's bundle id.
    pub identifier: String,
    /// The name of the folders it keeps on the Mac.
    pub folder: String,
}

pub fn get() -> &'static Brand {
    static BRAND: OnceLock<Brand> = OnceLock::new();
    BRAND.get_or_init(|| {
        serde_json::from_str(include_str!("../../../app.json"))
            .expect("app.json is checked by a test")
    })
}

/// The name people see.
pub fn name() -> &'static str {
    &get().name
}

/// The name of the folders it keeps on the Mac.
pub fn folder() -> &'static str {
    &get().folder
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_one_config_file_is_readable_and_complete() {
        let brand = get();
        assert!(!brand.name.is_empty() && !brand.folder.is_empty());
        assert!(
            brand.identifier.contains('.') && !brand.identifier.contains(' '),
            "{}",
            brand.identifier
        );
        assert!(!brand.folder.contains('/'));
    }
}
