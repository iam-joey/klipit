// Boost: running a posted reel as a paid Instagram ad (apps/desktop/src-tauri/src/boost.rs, crates/instagram/src/boost.rs).
// Money is always in whole units of the ad account's currency (rupees, not paise).

export type BoostGoal = "profile_visits" | "profile_engagement" | "post_engagement";

/** Open ones (creating, in_review, running, paused, needs_payment, problem) stop the reel from being boosted again. */
export type BoostStage = "creating" | "failed" | "in_review" | "running" | "paused" | "finished" | "rejected" | "needs_payment" | "stopped" | "problem";

/** One ad account the person can pay ads from. `status` is Meta's `account_status`: 1 is active. */
export interface AdAccount {
  id: string;
  name: string;
  currency: string;
  status: number;
}

/** Whether Boost is set up, and the limit. */
export interface BoostStatus {
  /** The Facebook login with the ads permissions was done. */
  logged_in: boolean;
  ad_account: AdAccount | null;
  /** Both the login and an ad account: boosting is possible. */
  ready: boolean;
  /** The most one boost may cost, in whole units of the ad account's currency; null while it has to be set (an account not in rupees). */
  cap: number | null;
  /** The cap is the built-in default (INR 500): the person has not set one. */
  cap_is_default: boolean;
  most_days: number;
  practice: boolean;
  scopes: string[];
}

export interface BoostSetup {
  status: BoostStatus;
  ad_accounts: AdAccount[];
}

export interface BoostNumbers {
  /** Money spent so far. */
  spend: number;
  reach: number;
  impressions: number;
  clicks: number;
  /** What the goal is about (profile visits...), when Meta says it; `result_label` says what it counts. */
  results: number | null;
  result_label: string;
  cost_per_result: number | null;
  taken_at: number;
}

export interface Boost {
  id: string;
  key: string;
  post_id: string;
  media_id: string;
  account: string;
  username: string;
  ad_account: string;
  currency: string;
  goal: BoostGoal;
  daily: number;
  days: number;
  /** The most it can cost: daily x days. */
  total: number;
  countries: string[];
  age_min: number;
  age_max: number;
  stage: BoostStage;
  /** Why it was rejected, stopped short or failed, in plain words. */
  reason: string | null;
  created_at: number;
  start_at: number;
  end_at: number;
  numbers: BoostNumbers | null;
  /** When Meta was last asked, in seconds since 1970 (0: never). */
  last_checked: number;
  final_read: boolean;
  /** Things made at Meta that Clipkit could not remove: look in Ads Manager. */
  leftovers: string[];
}

export interface BoostRequest {
  post_id: string;
  /** Made once when the dialog opens: the same key twice is one boost. */
  key: string;
  daily: number;
  days: number;
  goal: BoostGoal;
  countries: string[];
  age_min: number;
  age_max: number;
  /** The total the person was shown and agreed to. The engine refuses when it is not daily x days. */
  confirmed_total: number;
  confirmed: boolean;
}

/** The `subject` of the problem that means "Set up Boost first". */
export const BOOST_SETUP_SUBJECT = "boost_setup";
