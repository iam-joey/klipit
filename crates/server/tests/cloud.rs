//! `CLIPKIT_MODE=cloud`: what the worker confines and refuses, against the real app core on a scratch home folder (nothing is sent anywhere).
//! This binary runs only this test, so the environment variables are its own.

use std::sync::Arc;

use clipkit_app::{Config, Core, Host};
use clipkit_engine::problem::{Code, Problem};
use clipkit_server::dispatch::{Args, Backend, CoreBackend};
use clipkit_server::events::{Broadcast, WebBrowser};
use serde_json::{json, Value};

async fn call(backend: &CoreBackend, name: &str, args: Value) -> Result<Value, Problem> {
    let Value::Object(map) = args else { panic!("arguments are an object") };
    backend.call(name, Args(map)).await.unwrap_or_else(|| panic!("no command {name}"))
}

fn refused(answer: Result<Value, Problem>, what: &str) -> Problem {
    let problem = answer.err().unwrap_or_else(|| panic!("{what} was not refused"));
    assert_eq!(problem.code, Code::BadInput, "{what}: {problem:?}");
    // Refused for the reason, not because the test sent a badly made argument.
    assert!(!problem.message.contains("argument"), "{what}: {problem:?}");
    problem
}

#[tokio::test(flavor = "multi_thread")]
async fn in_the_cloud_paths_stay_in_the_home_and_the_operators_setup_is_refused_and_locally_nothing_changes() {
    let base = std::env::temp_dir().join(format!("clipkit-server-cloud-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (home, outside) = (base.join("home"), base.join("outside"));
    for dir in [&home, &outside] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let (home, outside) = (home.canonicalize().unwrap(), outside.canonicalize().unwrap());
    std::fs::create_dir_all(home.join("uploads")).unwrap();
    std::fs::write(home.join("uploads/mine.mp4"), b"x").unwrap();
    std::fs::write(outside.join("theirs.mp4"), b"x").unwrap();
    std::fs::write(outside.join("logo.png"), b"x").unwrap();
    std::os::unix::fs::symlink(&outside, home.join("uploads/link")).unwrap();
    std::env::set_var("CLIPKIT_HOME", &home);
    std::env::set_var("CLIPKIT_SECRET_STORE", "env");
    std::env::remove_var("CLIPKIT_MODE");
    std::env::remove_var("CLIPKIT_GATEWAY_URL");
    let events = Arc::new(Broadcast::default());
    let host = Host::new(events.clone(), Arc::new(WebBrowser(events)));
    let core = Arc::new(Core::start(Config { version: "test".into(), web: None }, host).unwrap());
    let backend = CoreBackend(core.clone());
    let out = outside.to_string_lossy().into_owned();
    let inside = home.to_string_lossy().into_owned();

    // ---- local: as before
    let settings = call(&backend, "get_settings", json!({})).await.unwrap();
    assert_eq!(settings["mode"], "local");
    let elsewhere = json!({ "export_folder": format!("{out}/exports") });
    let saved = call(&backend, "save_settings", json!({ "settings": elsewhere })).await.unwrap();
    assert_eq!(saved["export_folder"], format!("{out}/exports"), "any folder is fine on one's own computer");
    let kept = std::fs::read_to_string(home.join("settings.json")).unwrap();
    assert!(!kept.contains("\"mode\""), "the mode is never written to the file: {kept}");
    let key = call(&backend, "save_speech_key", json!({ "service": "deepgram", "key": "dg-1" })).await.unwrap_err();
    assert!(!key.message.contains("Cloud"), "local keys are the person's own: {key:?}");
    call(&backend, "save_settings", json!({ "settings": {} })).await.unwrap();

    // ---- cloud
    std::env::set_var("CLIPKIT_MODE", "cloud");
    let settings = call(&backend, "get_settings", json!({})).await.unwrap();
    assert_eq!(settings["mode"], "cloud");
    // A client that sends the mode back cannot change it.
    let echoed = call(&backend, "save_settings", json!({ "settings": { "mode": "local" } })).await.unwrap();
    assert_eq!(echoed["mode"], "cloud");

    // folders of the settings
    refused(call(&backend, "save_settings", json!({ "settings": { "export_folder": format!("{out}/exports") } })).await, "an export folder outside");
    refused(call(&backend, "save_settings", json!({ "settings": { "export_folder": format!("{inside}/uploads/link/x") } })).await, "an export folder through a link");
    refused(call(&backend, "save_settings", json!({ "settings": { "music_folder": out } })).await, "a music folder outside");
    let ok = call(&backend, "save_settings", json!({ "settings": { "export_folder": format!("{inside}/exports") } })).await.unwrap();
    assert_eq!(ok["export_folder"], format!("{inside}/exports"));
    assert!(clipkit_engine::export::batch::movies_folder().starts_with(&home), "the default export folder is in the home");

    // files named in "Find clips" and in looks
    for (input, why) in [
        (format!("{out}/theirs.mp4"), "a file outside"),
        (format!("{inside}/uploads/../../outside/theirs.mp4"), "a .."),
        (format!("{inside}/uploads/link/theirs.mp4"), "a link that leads out"),
        ("/etc/hosts".to_string(), "a system file"),
        ("uploads/mine.mp4".to_string(), "a relative path"),
    ] {
        refused(call(&backend, "find_clips", json!({ "options": { "input": input, "content_type": "podcast" } })).await, why);
    }
    // links must lead to a public website
    for link in ["http://localhost:8080/x", "http://127.0.0.1/", "http://[::1]/", "http://169.254.169.254/latest/meta-data/", "http://192.168.0.1/", "file:///etc/passwd"] {
        let problem = refused(call(&backend, "find_clips", json!({ "options": { "input": link, "content_type": "podcast" } })).await, link);
        assert!(problem.message.contains("link") || problem.message.contains("web"), "{link}: {problem:?}");
    }
    refused(call(&backend, "find_clips", json!({ "options": { "input": format!("{inside}/uploads/mine.mp4"), "content_type": "podcast", "subtitles": format!("{out}/x.srt") } })).await, "subtitles outside");
    refused(call(&backend, "find_clips", json!({ "options": { "input": format!("{inside}/uploads/mine.mp4"), "content_type": "podcast", "studio": { "logo": format!("{out}/logo.png") } } })).await, "a logo outside");
    refused(call(&backend, "restyle", json!({ "key": "k", "options": { "studio": { "bgImage": format!("{out}/logo.png") } } })).await, "a background outside (restyle)");
    refused(call(&backend, "save_my_style", json!({ "choice": { "logo": format!("{out}/logo.png") } })).await, "a logo outside (my style)");
    refused(call(&backend, "instagram_post", json!({ "request": { "video_key": "k", "clip_id": "c", "title": "t", "accounts": [], "caption": "", "cover": format!("{out}/logo.png"), "share_to_feed": true, "post_at": null } })).await, "a cover outside");
    // `save_cover` is not a web command, but the core method (the desktop's) refuses too.
    let save = refused(core.save_cover("k".into(), "c".into(), format!("{out}/cover.png").into()).await.map(|()| Value::Null), "saving a cover to a folder");
    assert!(save.message.contains("Clipkit Cloud"), "{save:?}");

    // the operator's AI and speech
    for (name, args) in [
        ("save_speech_key", json!({ "service": "deepgram", "key": "dg-1" })),
        ("remove_speech_key", json!({ "service": "deepgram" })),
        ("save_ai_key", json!({ "service": "anthropic", "key": "sk-1" })),
        ("remove_ai_key", json!({ "service": "anthropic" })),
        ("add_api_provider", json!({ "preset": "openai", "key": "sk-1" })),
        ("download_model", json!({ "id": "whisper-small" })),
        ("remove_model", json!({ "id": "whisper-small" })),
    ] {
        let problem = refused(call(&backend, name, args).await, name);
        assert!(problem.message.contains("operator"), "{name}: {problem:?}");
    }

    // /api/file serves nothing outside the home, whatever folders it is given
    let roots = vec![home.clone(), outside.clone()];
    assert!(clipkit_server::files::resolve(&format!("{inside}/uploads/mine.mp4"), &roots).is_ok());
    assert!(clipkit_server::files::resolve(&format!("{out}/theirs.mp4"), &roots).is_err(), "outside the home, even in a listed folder");
    assert!(clipkit_server::files::resolve(&format!("{inside}/uploads/link/theirs.mp4"), &roots).is_err(), "a link out of the home");
    assert!(clipkit_server::files::resolve(&format!("{inside}/uploads/../../outside/theirs.mp4"), &roots).is_err());

    // back to local: the same file is served again
    std::env::remove_var("CLIPKIT_MODE");
    assert!(clipkit_server::files::resolve(&format!("{out}/theirs.mp4"), &roots).is_ok());
    core.shut_down();
}
