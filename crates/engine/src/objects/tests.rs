use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::fs::FsStore;
use super::index::{Index, Kind};
use super::sync::{classify, Policy};
use super::*;

struct Rig {
    base: PathBuf,
    home: PathBuf,
    objects: Objects,
}

fn rig(name: &str, policy: Policy) -> Rig {
    let base = crate::testdir::removed(std::env::temp_dir().join(format!("clipkit-objects-{name}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&base);
    let (home, bucket) = (base.join("home"), base.join("bucket"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&bucket).unwrap();
    let home = home.canonicalize().unwrap();
    let objects = Objects::new(Arc::new(FsStore::new(bucket)), "pre/users/7", home.clone(), policy);
    Rig { base, home, objects }
}

impl Rig {
    fn write(&self, relative: &str, bytes: usize) -> PathBuf {
        let path = self.home.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, vec![7u8; bytes]).unwrap();
        path
    }

    fn bucket_keys(&self) -> Vec<String> {
        self.objects.store().list("").unwrap().into_iter().map(|item| item.key).collect()
    }

    fn index(&self) -> Index {
        Index::open(&self.home).unwrap()
    }

    /// A video folder as a finished job leaves it.
    fn video(&self, key: &str) {
        self.write(&format!("videos/{key}/sections/00-60-1080.mp4"), 4000);
        self.write(&format!("videos/{key}/audio.m4a"), 300);
        self.write(&format!("videos/{key}/speech.wav"), 500);
        self.write(&format!("videos/{key}/previews/c1.mp4"), 900);
        self.write(&format!("videos/{key}/covers/c1.jpg"), 40);
        self.write(&format!("videos/{key}/transcript.json"), 10);
        self.write(&format!("videos/{key}/drafts/c1/piece.mp4"), 20);
        self.write(&format!("videos/{key}/chat/c1/previews/rev.mp4"), 20);
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

#[test]
fn keys_are_the_prefix_then_the_path_inside_the_home_and_a_prefix_is_only_plain_pieces() {
    let rig = rig("keys", Policy::default());
    assert_eq!(rig.objects.key_of("videos/abc/previews/c1.mp4"), "pre/users/7/videos/abc/previews/c1.mp4");
    let bare = Objects::new(Arc::new(FsStore::new(rig.base.join("b2"))), "", rig.home.clone(), Policy::default());
    assert_eq!(bare.key_of("uploads/a.mp4"), "uploads/a.mp4");
    assert_eq!(clean_prefix("/users/../9//a b/./c_d-e.f/"), "users/9/ab/c_d-e.f");
    assert_eq!(clean_prefix("../.."), "");
    // A home keeps the id it was given the first time.
    let (first, second) = (home_id(&rig.home).unwrap(), home_id(&rig.home).unwrap());
    assert!(first.starts_with("h-") && first.len() == 26 && first == second, "{first}");
    assert_ne!(home_id(&rig.home.join("other")).unwrap(), first, "another home is another id");
}

#[test]
fn only_media_in_the_known_places_is_stored_and_sources_are_told_from_outputs() {
    for (path, kind) in [
        ("uploads/a-talk.mp4", Some(Kind::Source)),
        ("videos/abc/sections/x.mp4", Some(Kind::Source)),
        ("videos/abc/audio.m4a", Some(Kind::Source)),
        ("videos/abc/speech.wav", Some(Kind::Source)),
        ("videos/abc/previews/c1.mp4", Some(Kind::Output)),
        ("videos/abc/covers/c1.jpg", Some(Kind::Output)),
        ("exports/My Talk/clip 1.mp4", Some(Kind::Output)),
    ] {
        assert_eq!(classify(path), kind, "{path}");
    }
    for path in [
        "videos/abc/transcript.json", "videos/abc/drafts/c1/piece.mp4", "videos/abc/chat/c1/previews/r.mp4", "videos/abc/sections/x.mp4.part", "videos/a b/previews/c.mp4",
        "uploads/readme.txt", "settings.json", "models/speech/ggml.bin", "art/logo.png", "logs/a.mp4", "previews/c1.mp4", "videos/abc/frames/f.jpg",
    ] {
        assert_eq!(classify(path), None, "{path}");
    }
}

#[test]
fn a_path_is_inside_the_home_only_when_it_really_is() {
    let rig = rig("inside", Policy::default());
    let outside = rig.base.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.mp4"), b"x").unwrap();
    std::fs::create_dir_all(rig.home.join("uploads")).unwrap();
    std::os::unix::fs::symlink(&outside, rig.home.join("uploads/link")).unwrap();
    let home = rig.home.to_string_lossy().into_owned();
    assert_eq!(rig.objects.relative(&rig.home.join("videos/k/previews/gone.mp4")).as_deref(), Some("videos/k/previews/gone.mp4"), "not on the disk is fine");
    assert_eq!(rig.objects.relative(Path::new(&format!("{home}/uploads/../uploads/a.mp4"))), None);
    assert_eq!(rig.objects.relative(&outside.join("secret.mp4")), None);
    assert_eq!(rig.objects.relative(&rig.home.join("uploads/link/secret.mp4")), None, "a link out does not lead in");
    assert_eq!(rig.objects.relative(Path::new("relative/a.mp4")), None);
    assert_eq!(rig.objects.relative(&rig.home), None);
}

#[test]
fn a_finished_video_goes_to_the_bucket_and_its_sources_leave_the_disk_and_come_back_when_asked() {
    let rig = rig("offload", Policy::default());
    rig.video("abc");
    let upload = rig.write("uploads/talk.mp4", 6000);
    std::fs::write(rig.home.join("videos/abc/video.json"), format!(r#"{{"info":{{"origin":"{}"}}}}"#, upload.display())).unwrap();
    rig.write("exports/Talk/clip.mp4", 800);

    let sent = rig.objects.offload_video("abc").unwrap();
    assert_eq!(sent, 7, "3 sources + preview + cover + export + the upload: {:?}", rig.bucket_keys());
    assert_eq!(
        rig.bucket_keys(),
        [
            "pre/users/7/exports/Talk/clip.mp4",
            "pre/users/7/uploads/talk.mp4",
            "pre/users/7/videos/abc/audio.m4a",
            "pre/users/7/videos/abc/covers/c1.jpg",
            "pre/users/7/videos/abc/previews/c1.mp4",
            "pre/users/7/videos/abc/sections/00-60-1080.mp4",
            "pre/users/7/videos/abc/speech.wav",
        ]
    );
    // Sources are gone from the disk; clips, covers and the small records stay.
    for gone in ["videos/abc/sections/00-60-1080.mp4", "videos/abc/audio.m4a", "videos/abc/speech.wav", "uploads/talk.mp4"] {
        assert!(!rig.home.join(gone).exists(), "{gone}");
    }
    for kept in ["videos/abc/previews/c1.mp4", "videos/abc/covers/c1.jpg", "videos/abc/transcript.json", "exports/Talk/clip.mp4", "videos/abc/drafts/c1/piece.mp4"] {
        assert!(rig.home.join(kept).exists(), "{kept}");
    }
    assert_eq!(rig.objects.offload_video("abc").unwrap(), 0, "nothing new, nothing sent");

    // A clip made again is sent again; the cover is not.
    std::thread::sleep(Duration::from_millis(1100));
    rig.write("videos/abc/previews/c1.mp4", 901);
    assert_eq!(rig.objects.offload_video("abc").unwrap(), 1);

    // The next job brings the sources back where the engine looks for them.
    assert_eq!(rig.objects.restore_video("abc").unwrap(), 4);
    assert_eq!(std::fs::metadata(rig.home.join("videos/abc/sections/00-60-1080.mp4")).unwrap().len(), 4000);
    assert_eq!(std::fs::metadata(rig.home.join("uploads/talk.mp4")).unwrap().len(), 6000);
    assert_eq!(rig.objects.restore_video("abc").unwrap(), 0);
    // And a job's end removes them again, with no new upload.
    assert_eq!(rig.objects.offload_video("abc").unwrap(), 0);
    assert!(!rig.home.join("videos/abc/audio.m4a").exists());
}

#[test]
fn a_file_that_could_not_be_stored_is_never_removed_from_the_disk() {
    let rig = rig("nostore", Policy::default());
    rig.video("abc");
    // The bucket's place is a file, so nothing can be stored there.
    let broken = Objects::new(Arc::new(FsStore::new(rig.base.join("bucket/pre"))), "pre/users/7", rig.home.clone(), Policy::default());
    std::fs::remove_dir_all(rig.base.join("bucket")).unwrap();
    std::fs::write(rig.base.join("bucket"), b"not a folder").unwrap();
    assert!(broken.offload_video("abc").is_err());
    assert!(rig.home.join("videos/abc/sections/00-60-1080.mp4").exists());
    assert!(rig.index().all().unwrap().is_empty());
}

#[test]
fn the_browser_is_sent_to_the_bucket_only_for_a_file_it_has_as_it_is() {
    let rig = rig("redirect", Policy::default());
    rig.video("abc");
    let preview = rig.home.join("videos/abc/previews/c1.mp4");
    assert_eq!(rig.objects.redirect_for(&preview, None), None, "not stored yet: the disk serves it");
    rig.objects.offload_video("abc").unwrap();
    let link = rig.objects.redirect_for(&preview, None).expect("stored and the same");
    assert!(link.contains("pre/users/7/videos/abc/previews/c1.mp4") && link.contains("ttl=3600") && !link.contains("name="), "{link}");
    let saved = rig.objects.redirect_for(&preview, Some("Clip 1.mp4")).unwrap();
    assert!(saved.contains("name=Clip 1.mp4"), "{saved}");
    // Made again since: the new file is the one to show.
    std::thread::sleep(Duration::from_millis(1100));
    rig.write("videos/abc/previews/c1.mp4", 5);
    assert_eq!(rig.objects.redirect_for(&preview, None), None);
    // Gone from the disk (trimmed): the bucket's copy is shown.
    rig.objects.offload_video("abc").unwrap();
    std::fs::remove_file(&preview).unwrap();
    assert!(rig.objects.redirect_for(&preview, None).is_some());
    // Never for what is not the home's, or not a stored kind of file.
    assert_eq!(rig.objects.redirect_for(Path::new("/etc/passwd"), None), None);
    assert_eq!(rig.objects.redirect_for(&rig.home.join("videos/abc/transcript.json"), None), None);
}

#[test]
fn sources_are_deleted_after_the_days_kept_and_clips_never() {
    let rig = rig("retention", Policy { keep_sources: Duration::from_secs(7 * 86400), ..Policy::default() });
    rig.video("abc");
    rig.objects.offload_video("abc").unwrap();
    let day = 86400;
    let stored = rig.index().get("videos/abc/previews/c1.mp4").unwrap().unwrap().stored_at;
    // Day 6: all there.
    let report = rig.objects.cleanup_at(stored + 6 * day).unwrap();
    assert_eq!((report.expired, rig.bucket_keys().len()), (0, 5));
    // Day 8: the three sources go, the clip and cover stay.
    let report = rig.objects.cleanup_at(stored + 8 * day).unwrap();
    assert_eq!(report.expired, 3, "{report:?}");
    assert_eq!(rig.bucket_keys(), ["pre/users/7/videos/abc/covers/c1.jpg", "pre/users/7/videos/abc/previews/c1.mp4"]);
    assert_eq!(rig.index().all().unwrap().len(), 2);
    assert!(rig.home.join("videos/abc/previews/c1.mp4").exists());
}

#[test]
fn the_cache_trims_the_least_recently_used_first_and_keeps_what_is_in_use_or_changed() {
    let rig = rig("evict", Policy { cache_bytes: 2500, ..Policy::default() });
    let names = ["videos/aa/previews/old.mp4", "videos/aa/previews/mid.mp4", "videos/aa/previews/new.mp4", "videos/bb/previews/busy.mp4", "videos/aa/previews/fresh.mp4"];
    for name in names {
        rig.write(name, 1000);
    }
    let index = rig.index();
    rig.objects.offload_video("aa").unwrap();
    rig.objects.offload_video("bb").unwrap();
    let at = 10_000_000;
    for (name, used) in [(names[0], at - 90_000), (names[1], at - 80_000), (names[2], at - 70_000), (names[3], at - 100_000), (names[4], at - 10)] {
        index.touch(name, used).unwrap();
    }
    // 5000 bytes on the disk, cap 2500: the oldest go, but not `fresh` (used a moment ago) nor video bb's (protected).
    let (evicted, freed) = rig.objects.evict_at(at, Some("bb")).unwrap();
    assert_eq!((evicted, freed), (3, 3000));
    let left: Vec<bool> = names.iter().map(|name| rig.home.join(name).exists()).collect();
    assert_eq!(left, [false, false, false, true, true]);
    // The bucket still has all of them, and the redirect serves an evicted one.
    assert_eq!(rig.bucket_keys().len(), 5);
    assert!(rig.objects.redirect_for(&rig.home.join(names[0]), None).is_some());
    // Asking for it brings it back (and it is then the most recently used).
    rig.objects.fetch(names[0]).unwrap();
    assert!(rig.home.join(names[0]).exists());
    // A file changed since it was stored is the only copy: it is never trimmed.
    std::thread::sleep(Duration::from_millis(1100));
    rig.write(names[3], 7);
    index.touch(names[3], 1).unwrap();
    let tiny = Objects::new(Arc::new(FsStore::new(rig.base.join("bucket"))), "pre/users/7", rig.home.clone(), Policy { cache_bytes: 0, ..Policy::default() });
    tiny.evict_at(at, None).unwrap();
    assert!(rig.home.join(names[3]).exists());
}

#[test]
fn an_idle_source_leaves_the_disk_at_the_daily_cleanup() {
    let rig = rig("idle", Policy::default());
    rig.video("abc");
    rig.objects.offload_video("abc").unwrap();
    rig.objects.restore_video("abc").unwrap();
    assert!(rig.home.join("videos/abc/audio.m4a").exists());
    let used = rig.index().get("videos/abc/audio.m4a").unwrap().unwrap().last_access;
    let report = rig.objects.cleanup_at(used + 60).unwrap();
    assert_eq!(report.evicted, 0, "used a minute ago");
    let report = rig.objects.cleanup_at(used + 2 * 3600).unwrap();
    assert_eq!(report.evicted, 3, "{report:?}");
    assert!(!rig.home.join("videos/abc/audio.m4a").exists() && rig.home.join("videos/abc/previews/c1.mp4").exists());
}

#[test]
fn deleting_a_video_deletes_its_objects_and_its_upload_and_no_other_videos() {
    let rig = rig("forget", Policy::default());
    rig.video("abc");
    rig.video("def");
    let upload = rig.write("uploads/talk.mp4", 60);
    std::fs::write(rig.home.join("videos/abc/video.json"), format!(r#"{{"info":{{"origin":"{}"}}}}"#, upload.display())).unwrap();
    rig.objects.offload_video("abc").unwrap();
    rig.objects.offload_video("def").unwrap();
    // The index is lost: the bucket's listing still finds the objects to delete.
    std::fs::remove_file(rig.home.join("objects.db")).unwrap();
    assert_eq!(rig.objects.forget_video("abc").unwrap(), 6, "{:?}", rig.bucket_keys());
    assert!(rig.bucket_keys().iter().all(|key| key.contains("/videos/def/")), "{:?}", rig.bucket_keys());
    assert!(rig.objects.forget_video("abc").is_ok(), "asking again is fine");
}

#[test]
fn the_keys_of_the_s3_settings_never_show_in_debug_output_or_a_missing_one_is_named() {
    let config = S3Config {
        endpoint: "https://x.r2.cloudflarestorage.com".into(),
        region: "auto".into(),
        bucket: "b".into(),
        access_key_id: "AKIA-SECRET-ID".into(),
        secret_access_key: "very-secret".into(),
        prefix: String::new(),
        path_style: false,
    };
    let shown = format!("{config:?}");
    assert!(!shown.contains("AKIA") && !shown.contains("very-secret") && shown.contains("hidden"), "{shown}");
}
