//! Temporary files and folders for the tests of every crate: removed when the test is over, whether it passed or panicked. The app does
//! not use this.
//!
//! Each test runs on a thread of its own, so what a thread asked for is removed when it ends. What is still there when the process ends
//! (a thread a test left running may have written it again) is removed then. Only a test run that is killed leaves anything behind.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

/// Every path asked for by this process.
static ALL: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// The paths one thread asked for.
struct Mine(Vec<PathBuf>);

impl Drop for Mine {
    fn drop(&mut self) {
        self.0.iter().for_each(|path| remove(path));
    }
}

thread_local!(static MINE: RefCell<Mine> = const { RefCell::new(Mine(Vec::new())) });

fn all() -> MutexGuard<'static, Vec<PathBuf>> {
    ALL.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Removes a file or a folder, if it is there. A link is removed itself, never what it points to.
fn remove(path: &Path) {
    let _ = match path.symlink_metadata() {
        Ok(found) if found.is_dir() => std::fs::remove_dir_all(path),
        _ => std::fs::remove_file(path),
    };
}

extern "C" fn remove_all() {
    all().iter().for_each(|path| remove(path));
}

extern "C" {
    fn atexit(callback: extern "C" fn()) -> std::ffi::c_int;
}

/// `path`, a file or folder that is removed when the test on this thread is over.
pub fn removed(path: PathBuf) -> PathBuf {
    let path = removed_at_the_end(path);
    MINE.with(|mine| mine.borrow_mut().0.push(path.clone()));
    path
}

/// `path`, removed when the process ends: for what the tests of a run share.
pub fn removed_at_the_end(path: PathBuf) -> PathBuf {
    let mut all = all();
    if all.is_empty() {
        // SAFETY: the C library's own, given a function that takes and returns nothing and does not unwind.
        unsafe { atexit(remove_all) };
    }
    if !all.contains(&path) {
        all.push(path.clone());
    }
    path
}

/// A new empty folder in the temporary folder, its name beginning with `name`, removed when the test is over.
pub fn folder(name: &str) -> PathBuf {
    static NUMBER: AtomicUsize = AtomicUsize::new(0);
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let folder = removed(std::env::temp_dir().join(format!("{name}-{}-{number}", std::process::id())));
    remove(&folder);
    std::fs::create_dir_all(&folder).expect("a folder for the test");
    folder
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_test_asked_for_is_gone_when_its_thread_ends_even_by_a_panic() {
        let mut made = Vec::new();
        for panics in [false, true] {
            let (send, receive) = std::sync::mpsc::channel();
            let test = std::thread::spawn(move || {
                let folder = folder("clipkit-test-testdir");
                std::fs::write(folder.join("file"), "x").unwrap();
                let file = removed(folder.with_extension("json"));
                std::fs::write(&file, "x").unwrap();
                send.send([folder, file]).unwrap();
                assert!(!panics, "a test that fails");
            });
            assert_eq!(test.join().is_err(), panics);
            made.extend(receive.recv().unwrap());
        }
        assert_eq!(made.iter().filter(|path| path.exists()).count(), 0, "{made:?}");
    }
}
