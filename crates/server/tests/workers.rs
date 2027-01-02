//! The server runs the app core, so Instagram's background workers run in the server's own process, on the server's data folder.

use std::sync::Arc;

use clipkit_app::{Config, Core, Host};
use clipkit_instagram::service::WebLogin;
use clipkit_server::events::{Broadcast, WebBrowser};

#[tokio::test(flavor = "multi_thread")]
async fn starting_the_core_the_way_the_server_does_runs_the_post_worker_and_the_stats_refresher_on_the_data_folder() {
    let home = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-server-workers-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    // This binary runs only this test, so the variables are its own.
    std::env::set_var("CLIPKIT_HOME", &home);
    std::env::set_var("CLIPKIT_SECRET_STORE", "env");
    std::env::remove_var("CLIPKIT_IG_PRACTICE");
    let events = Arc::new(Broadcast::default());
    let host = Host::new(events.clone(), Arc::new(WebBrowser(events)));
    let web = WebLogin { public_url: None, trust_proxy: false, port: 47830 };
    let core = Core::start(Config { version: "test".into(), web: Some(web) }, host).unwrap();
    let workers = core.instagram_workers();
    assert!(workers.contains(&"instagram-posts") && workers.contains(&"instagram-stats"), "{workers:?}");
    let status = core.instagram_status().await.unwrap();
    assert!(status.web && status.redirect_ok && status.redirect_url == "http://localhost:47830/instagram/callback", "{status:?}");
    // The accounts file, the queue, the readings and the boosts are all in `paths::home()`, which is the server's data folder.
    assert_eq!(clipkit_engine::paths::home(), home);
    core.shut_down();
}
