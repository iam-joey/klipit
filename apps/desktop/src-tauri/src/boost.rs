//! Boost: what the window asks to run a posted reel as a paid Instagram ad. The work and every safety rule are `clipkit_instagram::boost`'s;
//! this file only carries the window's questions there. Nothing here starts a boost by itself.

use clipkit_engine::problem::{Code, Problem};
use clipkit_instagram::ads::AdAccount;
use clipkit_instagram::boost::{Boost, BoostRequest, BoostSetup, BoostStatus};
use tauri::State;

use crate::commands::{blocking, open_with_mac, Reply};
use crate::guard;
use crate::instagram::{problem, Posting, CONNECT_JOB};
use crate::jobs::Jobs;

/// Whether Boost is set up (the ads login and an ad account), the ad account chosen, and the most one boost may cost.
#[tauri::command]
pub async fn instagram_boost_status(posting: State<'_, Posting>) -> Reply<BoostStatus> {
    let boosts = posting.boosts.clone();
    // Asking the Keychain starts a program, so not on the window's thread.
    blocking(move || Ok(boosts.status())).await
}

/// "Set up Boost": the Facebook login again, with the ads permissions added, in the person's browser (it waits up to five minutes, or until the
/// same Stop button as the Instagram login). Gives back the ad accounts to choose from.
#[tauri::command]
pub async fn instagram_boost_set_up(posting: State<'_, Posting>, jobs: State<'_, Jobs>) -> Reply<BoostSetup> {
    let Some(cancel) = jobs.start(CONNECT_JOB) else {
        return Err(Problem::new(Code::BadInput, "A login is already waiting for Facebook.").fix("Finish it in the browser, or press Stop."));
    };
    let boosts = posting.boosts.clone();
    let result = blocking(move || {
        let open = |url: &str| -> anyhow::Result<()> {
            guard::check_web_address(url)?;
            tracing::info!("opening the Facebook login for Boost in the browser");
            Ok(open_with_mac(&[url.as_ref()])?)
        };
        boosts.set_up(&cancel, &open).map_err(problem)
    })
    .await;
    jobs.finish(CONNECT_JOB);
    result
}

/// The ad accounts the ads login can use.
#[tauri::command]
pub async fn instagram_boost_ad_accounts(posting: State<'_, Posting>) -> Reply<Vec<AdAccount>> {
    let boosts = posting.boosts.clone();
    blocking(move || boosts.ad_accounts().map_err(problem)).await
}

#[tauri::command]
pub async fn instagram_boost_choose_account(posting: State<'_, Posting>, id: String) -> Reply<BoostStatus> {
    let boosts = posting.boosts.clone();
    blocking(move || boosts.choose_ad_account(&id).map_err(problem)).await
}

/// The most one boost may cost, in whole units of the ad account's currency.
#[tauri::command]
pub async fn instagram_boost_set_cap(posting: State<'_, Posting>, max: u32) -> Reply<BoostStatus> {
    let boosts = posting.boosts.clone();
    blocking(move || boosts.set_cap(max).map_err(problem)).await
}

/// Every boost, oldest first.
#[tauri::command]
pub fn instagram_boosts(posting: State<Posting>) -> Vec<Boost> {
    posting.boosts.list()
}

/// Starts a boost (the dialog's confirm button, and nothing else). All the checks are made again here; see `clipkit_instagram::boost`.
#[tauri::command]
pub async fn instagram_boost_start(posting: State<'_, Posting>, request: BoostRequest) -> Reply<Boost> {
    let boosts = posting.boosts.clone();
    blocking(move || boosts.start(request).map_err(problem)).await
}

/// Asks Meta about the boosts that were not asked about in the last half hour, then gives the list.
#[tauri::command]
pub async fn instagram_boost_refresh(posting: State<'_, Posting>) -> Reply<Vec<Boost>> {
    let boosts = posting.boosts.clone();
    blocking(move || {
        boosts.refresh();
        Ok(boosts.list())
    })
    .await
}

#[tauri::command]
pub async fn instagram_boost_pause(posting: State<'_, Posting>, id: String) -> Reply<Boost> {
    let boosts = posting.boosts.clone();
    blocking(move || boosts.pause(&id).map_err(problem)).await
}

#[tauri::command]
pub async fn instagram_boost_resume(posting: State<'_, Posting>, id: String) -> Reply<Boost> {
    let boosts = posting.boosts.clone();
    blocking(move || boosts.resume(&id).map_err(problem)).await
}

/// Stops a boost for good.
#[tauri::command]
pub async fn instagram_boost_stop(posting: State<'_, Posting>, id: String) -> Reply<Boost> {
    let boosts = posting.boosts.clone();
    blocking(move || boosts.stop(&id).map_err(problem)).await
}
