//! Boost: what the screen asks to run a posted reel as a paid Instagram ad. The work and every safety rule are `clipkit_instagram::boost`'s;
//! this file only carries the screen's questions there. Nothing here starts a boost by itself.

use clipkit_engine::problem::{Code, Problem};
use clipkit_instagram::ads::AdAccount;
use clipkit_instagram::boost::{Boost, BoostRequest, BoostSetup, BoostStatus};

use crate::instagram::CONNECT_JOB;
use crate::{blocking, guard, problem, Core, Reply};

impl Core {
    /// Whether Boost is set up (the ads login and an ad account), the ad account chosen, and the most one boost may cost.
    pub async fn instagram_boost_status(&self) -> Reply<BoostStatus> {
        let boosts = self.posting.boosts.clone();
        // Asking the Keychain starts a program, so not on the caller's thread.
        blocking(move || Ok(boosts.status())).await
    }

    /// "Set up Boost": the Facebook login again, with the ads permissions added, in the person's browser (it waits up to five minutes, or until the
    /// same Stop button as the Instagram login). Gives back the ad accounts to choose from.
    pub async fn instagram_boost_set_up(&self) -> Reply<BoostSetup> {
        let Some(cancel) = self.jobs.start(CONNECT_JOB) else {
            return Err(Problem::new(Code::BadInput, "A login is already waiting for Facebook.").fix("Finish it in the browser, or press Stop."));
        };
        let boosts = self.posting.boosts.clone();
        let browser = self.host.browser.clone();
        let result = blocking(move || {
            let open = |url: &str| -> anyhow::Result<()> {
                guard::check_web_address(url)?;
                tracing::info!("opening the Facebook login for Boost in the browser");
                Ok(browser.open(url)?)
            };
            boosts.set_up(&cancel, &open).map_err(problem)
        })
        .await;
        self.jobs.finish(CONNECT_JOB);
        result
    }

    /// The ad accounts the ads login can use.
    pub async fn instagram_boost_ad_accounts(&self) -> Reply<Vec<AdAccount>> {
        let boosts = self.posting.boosts.clone();
        blocking(move || boosts.ad_accounts().map_err(problem)).await
    }

    pub async fn instagram_boost_choose_account(&self, id: String) -> Reply<BoostStatus> {
        let boosts = self.posting.boosts.clone();
        blocking(move || boosts.choose_ad_account(&id).map_err(problem)).await
    }

    /// The most one boost may cost, in whole units of the ad account's currency.
    pub async fn instagram_boost_set_cap(&self, max: u32) -> Reply<BoostStatus> {
        let boosts = self.posting.boosts.clone();
        blocking(move || boosts.set_cap(max).map_err(problem)).await
    }

    /// Every boost, oldest first.
    pub async fn instagram_boosts(&self) -> Reply<Vec<Boost>> {
        Ok(self.posting.boosts.list())
    }

    /// Starts a boost (the dialog's confirm button, and nothing else). All the checks are made again here; see `clipkit_instagram::boost`.
    pub async fn instagram_boost_start(&self, request: BoostRequest) -> Reply<Boost> {
        let boosts = self.posting.boosts.clone();
        blocking(move || boosts.start(request).map_err(problem)).await
    }

    /// Asks Meta about the boosts that were not asked about in the last half hour, then gives the list.
    pub async fn instagram_boost_refresh(&self) -> Reply<Vec<Boost>> {
        let boosts = self.posting.boosts.clone();
        blocking(move || {
            boosts.refresh();
            Ok(boosts.list())
        })
        .await
    }

    pub async fn instagram_boost_pause(&self, id: String) -> Reply<Boost> {
        let boosts = self.posting.boosts.clone();
        blocking(move || boosts.pause(&id).map_err(problem)).await
    }

    pub async fn instagram_boost_resume(&self, id: String) -> Reply<Boost> {
        let boosts = self.posting.boosts.clone();
        blocking(move || boosts.resume(&id).map_err(problem)).await
    }

    /// Stops a boost for good.
    pub async fn instagram_boost_stop(&self, id: String) -> Reply<Boost> {
        let boosts = self.posting.boosts.clone();
        blocking(move || boosts.stop(&id).map_err(problem)).await
    }
}
