// What the engine sends, as plain data. These mirror the engine's own types (crates/engine) field for field.

import type { AdAccount, Boost, BoostRequest, BoostSetup, BoostStatus } from "./boost";

/** The one shape of every error: crates/engine/src/problem.rs. */
export interface Problem {
  code: string;
  /** What went wrong, in one plain sentence. */
  message: string;
  /** What the person can do about it. */
  fix: string | null;
  /** The model, service or program it is about. */
  subject: string | null;
  /** The technical reason, for the "Details" link. */
  detail: string | null;
}

/** What a job is expected to cost (crates/engine/src/credits.rs). */
export interface JobEstimate {
  /** What it costs the service, in US dollars. */
  usd: number;
  /** What the person is charged: 1 credit is 1 US cent of that. 0 when credits are not in force. */
  credits: number;
  /** The video's length, when it could be found out. */
  minutes: number | null;
  /** The length could not be told and was assumed. */
  approximate: boolean;
}

export interface AppInfo {
  home: string;
  models_folder: string;
  videos_folder: string;
  default_export_folder: string;
}

/** What is done about swear words: as said, starred in the captions, or starred and the word muted or bleeped in the sound. */
/** What the music folder holds. */
export interface MusicFolderStatus {
  folder: string | null;
  /** False when a folder is set but is not there (moved or unplugged). */
  found: boolean;
  songs: number;
  /** How many songs fit each mood (a song can fit several). */
  by_mood: [string, number][];
}

export type ExportSongs = "with" | "clean";

export type SwearMode = "show" | "star" | "star_mute" | "star_bleep";

export interface Settings {
  /** Which server this is: "cloud" (Clipkit Cloud's worker) trims the screens to uploads and downloads. Missing on the desktop and self-hosted. */
  mode?: "cloud" | "local";
  setup_done: boolean;
  /** null: the first speech source that is ready. */
  speech_model: string | null;
  /** null: the first thinking model that is ready. */
  thinking_model: string | null;
  /** The model chosen on each thinking provider, by provider id. Missing or "": Sonnet for Claude Code, Codex's own for Codex, the service's own for an API key. */
  thinking_models: Record<string, string>;
  /** What the chat editor runs on: "claude" (Claude Code) or an API service's id; null: Claude Code, or in Cloud the first service with a key. */
  chat_provider?: string | null;
  /** null: the app's default export folder. */
  export_folder: string | null;
  /** The folder of your own songs the clips' music is chosen from; null: no music. */
  music_folder: string | null;
  /** What an export has: the clip's song under the voice, or the voice alone with a card naming the song to add in Instagram. */
  export_songs: ExportSongs;
  sounds_on: boolean;
  /** 1 is as the sound library labels it; 0 to 2. */
  sounds_volume: number;
  /** For new videos: "show" (as said) until the person chooses otherwise. */
  swears: SwearMode;
  /** The model the chat editor runs on, by full id (`chatModels()`); null is Sonnet. */
  chat_model: string | null;
  /** How many videos are rendered at once: "auto" lets the engine decide from this Mac (see `thisMac()`). */
  videos_at_once: VideosAtOnce;
}

export type VideosAtOnce = "auto" | "1" | "2";

/** What the engine knows about this Mac, for the "Videos made at the same time" setting. */
export interface ThisMac {
  /** "MacBook Air · 24 GB · 8 cores". */
  line: string;
  /** What Auto means now: 1 or 2. */
  auto: number;
  /** A plain sentence about why Auto is what it is. */
  auto_why: string;
  /** The warning to show when the person chooses 2 and `auto` is 1; null when Auto is already 2. */
  warn_two: string | null;
}

export interface SpeechSource {
  id: string;
  label: string;
  kind: "cloud" | "local";
  ready: boolean;
  problem: Problem | null;
  is_default: boolean;
  good_for: string;
  approx_mb: number | null;
}

export type ThinkingState = "ready" | "not_installed" | "not_signed_in" | "at_limit" | "failed";

/** One model a person can pick for a thinking provider. `id` is what the program is given ("" is the program's own). */
export interface ModelChoice {
  id: string;
  label: string;
  note: string;
  /** What it costs at API prices, in US dollars per million tokens; null when that is not known. */
  price: Price | null;
  /** An earlier model: Settings lists it only after "Show older models". */
  older: boolean;
  /** What it costs relative to the others: "$", "$$" or "$$$"; empty for a model a plan pays for. */
  cost?: string;
  /** What it is good for: "pick" (finding clips), "chat" (the chat editor), "vision" (looking at pictures). */
  jobs?: string[];
}

/** US dollars per million tokens. */
export interface Price {
  id: string;
  label: string;
  input: number;
  output: number;
  cache_read: number | null;
}

/** What the requests to the thinking model for one video came to, at API prices. */
export interface AiCost {
  calls: number;
  /** Requests whose cost is not known. */
  unpriced_calls: number;
  /** US dollars over the requests whose cost is known; null when none is. */
  usd: number | null;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
  /** The models that did the work, such as "Sonnet 5.5". */
  models: string[];
  /** Made through Claude Code on a subscription: the money is not charged. */
  included_in_plan: boolean;
}

/** An estimate of what the cloud speech service charged for the video's sound. */
export interface SpeechCost {
  service: string;
  minutes: number;
  usd: number;
}

export interface VideoCost {
  ai: AiCost | null;
  speech: SpeechCost | null;
}

export interface ModelUsage {
  model: string;
  calls: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
  usd: number | null;
}

export interface UsagePeriod {
  calls: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
  usd: number;
  by_model: ModelUsage[];
}

/** The thinking model's use over the last day, the last week and all time, at API prices. */
export interface UsageReport {
  last_24_hours: UsagePeriod;
  last_7_days: UsagePeriod;
  all_time: UsagePeriod;
}

export interface ThinkingOption {
  id: string;
  label: string;
  state: ThinkingState;
  plan: string | null;
  /** The model that will be used (as the program is given it); null when there is nothing to show. */
  model: string | null;
  /** Its name for people, such as "Sonnet"; null when the program picks its own. */
  model_label: string | null;
  /** What can be picked. Empty for an API service, whose model is typed. */
  models: ModelChoice[];
  problem: Problem | null;
  sign_in: string | null;
  /** Its key can be typed in Settings (an API service on your own computer; in Cloud the operator sets it). */
  key_here?: boolean;
}

export interface Thinking {
  options: ThinkingOption[];
  /** The model that will be used. */
  using: string | null;
  /** The model whose fix to show; null when none is installed. */
  fix: string | null;
}

export interface ApiPreset {
  id: string;
  label: string;
  model: string;
  keys_at: string;
}

export interface LocalModel {
  id: string;
  label: string;
  good_for: string;
  approx_mb: number;
  installed: boolean;
  partial_bytes: number;
  bytes: number | null;
  path: string;
}

export type DownloadState = "running" | "paused" | "failed" | "done";

/** Everything the engine reports while something runs (src-tauri/src/events.rs). */
/** How long each step of a quick look took, in seconds. */
export interface QuickLookTimings {
  /** Drawing the caption pictures again; 0 when they were up to date. */
  captions: number;
  sound: number;
  pieces: number;
  join: number;
  total: number;
}

/** A quick look at a clip (the engine's `preview`): the same file every time, with a `version` that changes whenever the picture does. */
export interface QuickLook {
  clip: string;
  /** The video to play (ask `assetUrl` for its address and add `?v=<version>`). */
  file: string;
  version: string;
  seconds: number;
  width: number;
  height: number;
  /** The video is made in pieces; how many, and how many of them were made now (the rest were kept from before). */
  pieces: number;
  made: number;
  /** How many pictures of pieces (the first stage, most of the work) were made now: none for an edit that is not a crop, a layout or a cut. */
  bases_made: number;
  captions_redrawn: boolean;
  sound_kept: boolean;
  /** Nothing about the clip had changed since the last look. */
  unchanged: boolean;
  timings: QuickLookTimings;
}

export type EngineEvent =
  | { type: "download"; id: string; state: DownloadState; done: number; total: number; problem: Problem | null }
  /** A job's whole state, sent whenever it changes (progress at most a few times a second). */
  | { type: "job"; job: JobView }
  /** A clip's preview is ready: its card can be shown (ask `openVideo` for it). */
  | { type: "clip"; video_key: string; clip_id: string }
  /** More of the transcript has been written. `text` is new words only; join them to the earlier ones. */
  | { type: "transcript"; video_key: string; text: string }
  /** The facecam picture for a gaming video is ready, or its box changed (ask `openVideo`). */
  | { type: "camera"; video_key: string }
  /** The app's own update: looked for, downloading, or ready to install. */
  | { type: "update"; status: UpdateStatus }
  /** A post to Instagram changed: a step further, posted, or failed. */
  | { type: "instagram"; post: InstagramPost };

// ---------------------------------------------------------------------------------------------------------------------
// Posting to Instagram (apps/desktop/src-tauri/src/instagram.rs, crates/instagram).
// ---------------------------------------------------------------------------------------------------------------------

/** One connected Instagram account (a professional account linked to a Facebook Page). */
export interface InstagramAccount {
  ig_user_id: string;
  username: string;
  picture: string | null;
  page_id: string;
  page_name: string;
  /** Its login stopped working: it has to be connected again. */
  needs_reconnect: boolean;
  /** Posting works, but the login cannot read how a reel is doing (it was made before Clipkit asked for that): connecting again fixes it. */
  needs_stats_reconnect: boolean;
}

/** What Settings → Instagram shows. The App Secret never comes to the window: only whether one is saved. */
export interface InstagramStatus {
  /** The address to paste into the Meta app as a valid OAuth redirect. */
  redirect_url: string;
  app_id: string | null;
  has_secret: boolean;
  accounts: InstagramAccount[];
  /** The practice mode: a stand-in for Meta runs inside the app and nothing is really posted. */
  practice: boolean;
  /** The permissions the login asks for. */
  scopes: string[];
  /** Facebook can send the browser back to `redirect_url` (https, or this machine). When false, `redirect_problem` says why and how to fix it. */
  redirect_ok: boolean;
  redirect_problem: string | null;
  /** The web app: the server answers the login itself. */
  web: boolean;
}

export type InstagramState = "queued" | "exporting" | "uploading" | "processing" | "publishing" | "posted" | "failed";

/** How far the step a post is at has got (the progress bar). */
export interface InstagramProgress {
  /** When the step began, in seconds since 1970: the time "Instagram is processing it" has taken is counted from here. */
  since: number;
  /** 0 to 1 within the step, when it can be told (the export and the upload); null while Instagram processes and publishes. */
  fraction: number | null;
  /** While the video goes up: the bytes handed over, and the size of the file (0 before then). */
  bytes_sent: number;
  bytes_total: number;
}

/** One clip going to one Instagram account. */
export interface InstagramPost {
  id: string;
  video_key: string;
  clip_id: string;
  title: string;
  account: string;
  username: string;
  caption: string;
  cover: string | null;
  share_to_feed: boolean;
  /** When to post, in seconds since 1970; null is "now". */
  post_at: number | null;
  state: InstagramState;
  progress: InstagramProgress;
  /** The step it was at when it failed (never "queued", "posted" or "failed"); null when it did not fail or the step is not known. */
  failed_step: InstagramState | null;
  /** In plain words: what is happening, or why it failed. */
  detail: string | null;
  /** How the cover went when it did not go as planned (a frame of the video stands in for the picture). */
  cover_note: string | null;
  late_secs: number | null;
  late_closed: boolean;
  media_id: string | null;
  permalink: string | null;
  attempts: number;
  /** When the next automatic try is, after a passing trouble. */
  retry_at: number | null;
  /** Publishing was asked for and the answer was lost: whether it is on Instagram is not known. */
  unsure: boolean;
  created_at: number;
  updated_at: number;
  posted_at: number | null;
  practice: boolean;
  /** What the clip was like when it went out; absent or null for a post made before this was kept. */
  recipe?: InstagramRecipe | null;
}

/** What a clip was like when it was posted: the few facts that can explain how its reel did. */
export interface InstagramRecipe {
  title: string;
  seconds: number;
  music_on: boolean;
  hook_on: boolean;
  /** "podcast" or "gaming"; null when not known. */
  kind: string | null;
  caption_look: string;
  template: string | null;
  language: string | null;
}

export interface InstagramPostRequest {
  video_key: string;
  clip_id: string;
  title: string;
  /** The Instagram account ids to post to. */
  accounts: string[];
  caption: string;
  /** A picture the person chose for the cover; null is the clip's own cover. */
  cover: string | null;
  share_to_feed: boolean;
  /** When to post, in seconds since 1970; null is now. */
  post_at: number | null;
}

/** The numbers Instagram keeps for a reel. Each is null when Instagram did not give it. Watch times are in milliseconds. */
export interface InstagramNumbers {
  views: number | null;
  reach: number | null;
  likes: number | null;
  comments: number | null;
  shares: number | null;
  saved: number | null;
  total_interactions: number | null;
  /** How long people watched on average. */
  avg_watch_ms: number | null;
  /** All the time the reel was watched, replays included. */
  total_watch_ms: number | null;
}

/** One reading of a reel's numbers, with the time it was taken (seconds since 1970). */
export interface InstagramSnapshot extends InstagramNumbers {
  taken_at: number;
}

/** What is kept of how one posted reel is doing: its readings, oldest first, and when Instagram was last asked. */
export interface InstagramPostStats {
  post_id: string;
  media_id: string;
  /** When Instagram was last asked about it, in seconds since 1970. */
  last_try: number;
  /** The reel's cover at an address Instagram gave (it stops working after a while, and is renewed). */
  thumbnail_url: string | null;
  /** Why the last ask did not work, in plain words; null when it did. */
  note: string | null;
  snapshots: InstagramSnapshot[];
}

/** What the Refresh button gives back: every reel's readings, and which accounts cannot be read until they are connected again. */
export interface InstagramStatsRefresh {
  stats: InstagramPostStats[];
  round: { read: number; failed: number; needs_reconnect: string[] };
}

/** One thing learned from the posted reels: "Clips with a hook at the start got 2.3× more views (5 vs 4 posts)". */
export interface InstagramLesson {
  factor: "hook" | "music" | "kind" | "length" | "captions" | "hour" | "weekend" | "account";
  /** What was compared: views, shares per view, or the average watch time. */
  metric: "views" | "share_rate" | "watch_time";
  text: string;
  /** What else the same groups show ("They were shared more per view, too."). */
  also: string[];
  ratio: number;
  better_posts: number;
  other_posts: number;
}

/** The reel with the most views two days after posting. */
export interface InstagramBestReel {
  post_id: string;
  title: string;
  caption: string;
  username: string;
  permalink: string | null;
  posted_at: number;
  views: number;
  /** The views are from the first reading Clipkit took (the reel was posted before stats began), not from two days after posting. */
  from_first_reading: boolean;
  /** What it was like, in a few words each: "Hook at the start", "No music", "Podcast", "38 s long". */
  traits: string[];
}

/** What works: lessons from the reels' numbers, each reel compared at the same age (two days after posting). */
export interface InstagramLessons {
  /** "not_enough": too few reels have had their two days; "nothing_stands_out": enough, but no difference is big enough to call. */
  status: "not_enough" | "nothing_stands_out" | "ready";
  /** Reels that could be compared. */
  counted: number;
  /** Reels needed before lessons are looked for. */
  needed: number;
  /** Reels still waiting for their two days. */
  waiting: number;
  /** Of the reels counted, how many are counted by the first numbers Clipkit saw, since they were posted before it began reading numbers. */
  from_first_reading: number;
  lessons: InstagramLesson[];
  best: InstagramBestReel | null;
}

/** The verdict on boosting one reel. */
export type BoostVerdict = "good" | "maybe" | "dont" | "too_early" | "already_boosted" | "too_old";

export interface BoostPick {
  post_id: string;
  verdict: BoostVerdict;
  /** One line in plain words: "People share it 3× more than your other reels". */
  reason: string;
  /** 1.0 is a usual reel of the account; null when the reel was not scored. */
  score: number | null;
}

/** Which reels are worth boosting, worked out from each reel's numbers against the account's own usual. */
export interface BoostPicks {
  /** One for each posted reel. */
  picks: BoostPick[];
  /** The ids of the reels called "Good to boost", best first; at most two. */
  best: string[];
}

export type Screen = "setup" | "home" | "posted" | "library" | "settings";

// ---------------------------------------------------------------------------------------------------------------------
// Phase 13: the installed app: version, licences, stats and updates (apps/desktop/src-tauri/src/{about,updates}.rs).
// ---------------------------------------------------------------------------------------------------------------------

export interface About {
  name: string;
  version: string;
}

/** One thing inside the app, from THIRD_PARTY_NOTICES.txt (crates/engine/src/notices.rs). */
export interface Notice {
  name: string;
  /** Short: "MIT". */
  licence: string;
  /** Where it comes from and where its source and licence text are. */
  details: string;
}

export interface Licences {
  intro: string;
  notices: Notice[];
  /** The folder with the full text of each licence; null in a development build that has not fetched the tools. */
  texts_folder: string | null;
}

export type UpdateStatus =
  | { state: "idle" }
  | { state: "checking" }
  | { state: "up_to_date" }
  | { state: "downloading"; version: string; done: number; total: number | null }
  /** Downloaded and checked: installing it and restarting is one press away. */
  | { state: "ready"; version: string; notes: string | null }
  | { state: "failed"; problem: Problem };

// ---------------------------------------------------------------------------------------------------------------------
// Phase 11: videos, jobs and results. These mirror crates/engine/src/{library,results,runner}.rs field for field.
// ---------------------------------------------------------------------------------------------------------------------

export type ContentType = "podcast" | "gaming";
/** What is cut from each clip: "auto" is by the kind of video (podcast: pauses and fillers; gaming: fillers only). */
export type Cleanup = "auto" | "pauses_and_fillers" | "fillers_only" | "nothing";
export type ClipCount = "auto" | "3" | "5" | "10" | "all";
/** Which clips to look for in a podcast: short ones (15-25 s, Podcast Punch), long ones (35-60 s, Title-Bar) or both. */
export type ClipLength = "short" | "long" | "both";
/** The edit style the new clips get, when one is chosen. Not chosen (null) gives each clip the style that goes with its length, or the person's own saved style. */
export type EditStyle = "punch" | "title_bar" | "dark_one_word";

/** Everything the Home screen sends with "Find clips". */
export interface FindOptions {
  /** A video link, or the full path of a video file. */
  input: string;
  /** "auto": the app tells the kind from what the site says about the video (or the file's name) when the job is started. */
  content_type: ContentType | "auto";
  count: ClipCount;
  /** The shortest and longest clip, in seconds. null: short and long clips by `lengths` (a podcast), else 20 to 60. */
  length: [number, number] | null;
  /** Short clips, long clips or both. Podcasts only; a length range in `length` takes its place. */
  lengths: ClipLength;
  /** Podcasts only; not used when `layout` or `style` is chosen. null: not chosen. */
  edit_style: EditStyle | null;
  /** The part of the video to look at, in seconds. null: from the start / to the end. */
  from: number | null;
  to: number | null;
  /** In the person's own words, e.g. "only the funny parts". */
  instruction: string | null;
  /** A layout id from `choices()`. null: the engine chooses for each clip. */
  layout: string | null;
  /** A caption style id from `choices()`. null: the kind of video's own. */
  style: string | null;
  cleanup: Cleanup;
  sounds_on: boolean;
  /** 1 is as the sound library labels it; 0 to 2. */
  sounds_volume: number;
  swears: SwearMode;
  /** The language spoken: "en" (English) or "hi" (Hindi and Hinglish; captions are written in Roman letters). null or left out: found from the sound. */
  language?: SpokenLanguage | null;
  /** The full path of the person's own subtitle file (.srt or .vtt), used as the words of the video instead of listening to it. Left out: the video is listened to. */
  subtitles?: string | null;
  /**
   * A look from Style Studio for the new clips. Podcasts only; not used when `layout` or `style` is chosen. null or left out: the
   * person's own saved style (`myStyle()`) when they have one and no `edit_style` is chosen, else the edit style.
   */
  studio?: StyleChoice | null;
}

/** The languages the Home screen offers; any other two-letter code the engine knows can be sent too. */
export type SpokenLanguage = "en" | "hi";

export interface Choice {
  id: string;
  label: string;
}

/** The layouts, caption styles and clip categories the engine knows, for the menus. */
export interface Choices {
  layouts: Choice[];
  styles: Choice[];
  categories: Choice[];
}

export type JobKind = "find" | "restyle" | "more" | "camera" | "export";
export type JobState = "queued" | "running" | "done" | "failed" | "cancelled";
export type StepId = "download" | "transcript" | "picking" | "rendering";

/** One of the four steps shown while clips are made. */
export interface StepView {
  id: StepId;
  label: string;
  state: "waiting" | "running" | "done";
  /** 0 to 1 within the step, when known. */
  fraction: number | null;
  /** Whole minutes left for the step, when the engine can tell. */
  minutes_left: number | null;
  /** A short line about what it is doing. */
  note: string | null;
}

export interface JobView {
  id: number;
  kind: JobKind;
  /** null until the video is known (the first seconds of a download). */
  video_key: string | null;
  title: string | null;
  state: JobState;
  /** The four steps, always in this order. For a job that only renders (restyle, export) the other steps are "done". */
  steps: StepView[];
  note: string | null;
  /** Set when state is "failed". code "blocked" is the YouTube block: offer the file drop. */
  problem: Problem | null;
  /** Clips whose preview (or, for an export, final file) is ready, out of how many are being made, once known. */
  clips_done: number;
  clips_total: number | null;
  /**
   * Whether the clips can be looked at. A find says so once its best five clips have their preview (the rest are made after, best
   * first, while the job goes on); the other jobs work on clips that are there already, so it is always true for them.
   */
  results_ready: boolean;
  /**
   * Set while the job waits for its turn in a line: state "queued" (not started at all), or state "running" with some steps done
   * (fetched or picked, waiting for the next line). `place` counts the video being worked on as 1st, so the first to wait is 2nd.
   * `behind` is the title (or the link, until the title is known) of the video just ahead. null when the job is not waiting.
   */
  waiting: { place: number; behind: string } | null;
  /** Clipkit Cloud: set while the job waits for a free slot among everyone's videos (`position` 1 is next); null or missing otherwise. */
  slot_wait?: { position: number } | null;
  started_at: number;
  finished_at: number | null;
}

export type VideoState = "working" | "ready" | "failed" | "cancelled";

/** One line of the library of past videos. */
export interface VideoSummary {
  key: string;
  title: string;
  origin: string;
  channel: string | null;
  duration: number;
  width: number;
  height: number;
  content_type: ContentType | null;
  state: VideoState;
  clips: number;
  /** Clips that have a finished file in the export folder. */
  exported: number;
  /** Unix seconds. */
  updated_at: number;
  /** A picture of the video: a file path, shown with `assetUrl`. */
  poster: string | null;
  problem: Problem | null;
  /** What the thinking model cost for this video; null when it was not asked anything. */
  cost: AiCost | null;
  /** Seconds the last find of this video took, from asking to the clips being made; null until one has finished. */
  took_secs: number | null;
}

/** One video's share of the room Clipkit takes on this Mac. */
export interface VideoUse {
  key: string;
  title: string;
  state: VideoState;
  /** Unix seconds: when the video was last worked on. */
  updated_at: number;
  clips: number;
  /** Everything the video keeps, in bytes. */
  bytes: number;
  /** What "Free up space" would give back, in bytes (0 when there is nothing big to free). */
  freeable_bytes: number;
}

/** The room Clipkit takes on this Mac. */
export interface StorageUsage {
  /** All of Clipkit's folder: videos, speech models, settings. */
  total_bytes: number;
  /** The part of it that is videos. */
  videos_bytes: number;
  /** The videos, the biggest first. */
  videos: VideoUse[];
}

/** What a deletion gave back. */
export interface Freed {
  videos: number;
  bytes: number;
  /** Videos left alone because they are being worked on. */
  skipped: number;
}

export interface Scores {
  hook: number;
  moment: number;
  stands_alone: number;
  energy: number;
  share: number;
}

export interface ExportedFile {
  /** "720p", "1080p" or "4K". */
  size: string;
  path: string;
}

/** One clip card. */
/** A song to add in Instagram, and where to start it. */
export interface SongPick {
  title: string;
  artist: string;
  /** Where to start the song in Instagram's picker, as m:ss. */
  start: string;
  start_seconds: number;
  /** False when the start is only close (Instagram may have another cut of the song than the file it was found in). */
  exact: boolean;
}

/** What to do in Instagram to put music under a clip (a clean export is the voice alone; a with-song one already has a bed). */
export interface SongCard {
  song: SongPick;
  /** For an account that does not have the first song (a business account's library is smaller). */
  backup: SongPick | null;
  /** Where in the clip its strongest line is, as m:ss. */
  peak: string;
  /** How to start the song, as a sentence: where, and that its big moment lands on the strongest line (or where it lands when it cannot). */
  start_line: string;
  /** How loud to set the music, in percent; the clip's own audio stays at 100. */
  volume: number;
  /** The whole card as plain text, which is what Copy copies and what the text file next to the export holds. */
  text: string;
}

/** One thing the study of hit reels moved a clip's score for. */
export interface ScoreAdjustment {
  points: number;
  reason: string;
}

export interface Card {
  id: string;
  /** The hook title. */
  title: string;
  /** The raw total the engine ranks clips by. It sits between about 3 and 7, so it is not what a person is shown; see `shown`. */
  total: number;
  /** Out of 10: the score a person sees, the raw total on the engine's fixed curve. A really good clip reads 8 or more. */
  shown: number;
  /** The word beside it: "Weak" (under 5), "Good", "Strong" (7 or more) or "Banger" (8 or more). */
  label: string;
  /** "funny", "first_reaction"... */
  category: string;
  category_label: string;
  /** One line on why it was picked. */
  reason: string;
  scores: Scores | null;
  /** What moved the score besides the five ratings: points (negative to take) and a plain reason each. Empty, or absent, for clips made before it was recorded. */
  adjustments?: ScoreAdjustment[];
  seconds: number;
  risky: boolean;
  /** How many words in it the speech model was unsure of. More than 0 shows the "Check captions" badge. */
  doubtful_words: number;
  /** Set when the clip is shorter than the minimum after cleanup. */
  length_note: string | null;
  /** What the first sentence is: "question", "quote", "command", "bold_claim", "open_loop", "story", "number" or "other". Absent for clips made before it was recorded. */
  hook_type?: string | null;
  /** Who would send the clip to whom, and why. Absent for clips made before it was recorded. */
  share_reason?: string | null;
  /** Whether it was picked as a "short" or a "long" clip. Absent for clips made before it was recorded. */
  length_kind?: "short" | "long" | null;
  /** The name of the style preset on the clip ("podcast_punch", "title_bar_podcast", "dark_one_word"), null when it has none. */
  recipe?: string | null;
  /** A playable preview file (shown with `assetUrl`), null until it has been rendered. */
  preview: string | null;
  /** Changes whenever the preview is rendered again: add it to the address (`?v=`) so a cached copy is not played. */
  preview_version: number;
  poster: string | null;
  layout: string;
  style: string;
  sounds_on: boolean;
  /** Whether the clip has a song under it. */
  music_on: boolean;
  /** Whether the clip opens with its best moment (the hook): its style says so. A clip with no room for a lead plays from its beginning all the same. */
  hook_on: boolean;
  /** The 18+ parts of the clip (nudity or sexual content in the frames, as the model that looked at them said), as stretches of the source video. Empty for a clip with none and for one made before they were recorded. */
  mature?: MatureRange[];
  /** Whether those parts are blurred in the clip's reel: it has some and the blur is not turned off. */
  blur_mature?: boolean;
  swears: SwearMode;
  ticked: boolean;
  exported: ExportedFile[];
  /** The song to add in Instagram; absent or null when the clip has no music. */
  song?: SongCard | null;
  /** The Instagram cover (a JPG, shown with `assetUrl`), when it is made and is of the clip as it is now; null until then. */
  cover?: string | null;
  /** Changes whenever the cover is made again: add it to the address (`?v=`) so a cached copy is not shown. */
  cover_version?: number;
  /** The Instagram post caption, ready to paste; absent or null for a clip made before captions were written. */
  post?: string | null;
}

export interface SizeOption {
  id: "720" | "1080" | "2160";
  label: "720p" | "1080p" | "4K";
  is_default: boolean;
  /** Whether the video's own picture is big enough to fill this size. False for the 4K of a video that is not 4K: its text and graphics are drawn at 4K, but the video is only as sharp as the original. */
  picture_fills: boolean;
}

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** A gaming video's camera, for the person to confirm, drag or say there is none. Boxes are in pixels of the video. */
export interface FacecamAsk {
  /** A picture from the video, shown with `assetUrl`. */
  frame: string;
  video_width: number;
  video_height: number;
  /** Where the engine thinks the camera is; null: it found no clean one (then offer: draw one, or use the full frame on blur). */
  box: Rect | null;
  /** The person has already confirmed it. */
  confirmed: boolean;
}

/** Where finished clips go: the export folder of the settings, the video's own folder inside it, and in plain words why nothing can be saved there (null when it can). */
export interface ExportPlace {
  root: string;
  folder: string;
  problem: string | null;
}

/** Everything the Results screen draws for one video. */
/** One clip in the list of all clips; with its video it names the clip's page (`/clips/<video_key>.<id>`). */
export interface ClipListing {
  video_key: string;
  video_title: string;
  /** Unix seconds: when the video last changed ("newest" goes by it). */
  video_updated_at: number;
  content_type: ContentType | null;
  id: string;
  title: string;
  total: number;
  /** Out of 10: the score a person sees, and its word ("Banger"). */
  shown: number;
  label: string;
  /** "funny", "first_reaction"... */
  category: string | null;
  preview: string | null;
  poster: string | null;
  /** How many sizes the clip has been exported at. */
  exported: number;
}

export interface Results {
  video: VideoSummary;
  /** The job running or last run for this video, if any. */
  job: JobView | null;
  /** Clips shown so far, best first. */
  clips: Card[];
  /** How many lower-scored clips "Show more clips" could still add. */
  more_available: number;
  /** The export sizes this video can do, smallest first. */
  sizes: SizeOption[];
  /** For a gaming video once its layouts are planned; null otherwise. */
  facecam: FacecamAsk | null;
  /** Where "Export selected" puts the files (the Settings folder, plus the video's own folder): one folder for each clip inside it. */
  export_folder: string;
  /** The thinking model that picked the clips, by name ("Sonnet"), when it is known. */
  picked_with: string | null;
  /** What the AI cost for this video. */
  cost: VideoCost;
  /** The downloaded video was cleared to free up space: the clips can be looked at, but an edit or an export downloads it again first. */
  picture_cleared: boolean;
}

/** One 18+ stretch of a gaming clip, in seconds of the source video. */
export interface MatureRange {
  start: number;
  end: number;
  /** "nudity" or "sexual". */
  kind: string;
  /** One line: what is shown. */
  reason: string;
}

/** Changes to every clip of a video, re-rendered without asking the model again. Leave a field out to leave it as it is. */
export interface RestyleOptions {
  /** A layout id, or "auto" to let the engine choose for each clip. */
  layout?: string;
  style?: string;
  sounds_on?: boolean;
  sounds_volume?: number;
  /** The clip files keep the words as said, so this can be changed back. */
  swears?: SwearMode;
  /** false takes the song off every clip; true gives each clip that has none a song from the music folder (refused when there is no song to choose from). */
  music?: boolean;
  /** true puts the best moment first on every clip (the hook, for gaming videos); false takes it off every clip. */
  hook?: boolean;
  /** true blurs the 18+ parts of every clip that has some; false shows them. A clip with none is not touched. Can go with a Style Studio look. */
  blur_mature?: boolean;
  /** A look from Style Studio (see `applyStyle`). Not together with `layout`, `style`, `music` or `hook`. */
  studio?: StyleChoice;
  /** Only this clip, by its id; every clip of the video when left out. */
  clip?: string;
}

// ---------------------------------------------------------------------------------------------------------------------
// Style Studio: the list of options and the one style choice (crates/engine/src/studio; the list is studio/catalog.json).
// ---------------------------------------------------------------------------------------------------------------------

/** The kinds of video the studio knows. */
export type StyleKind = "podcast" | "gaming";
/** `ready`: the engine draws it today. `to_build`: in the list to see what is coming; choosing it is refused. */
export type StyleStatus = "ready" | "to_build";

/** One choice per group of the list, by the group's id, plus the music's numbers. The window and the saved file use these names. */
export interface StyleChoice {
  /** How a shot with one person is shown; `frame2`, `frame3` and `frame4` are how the shots with two, three and four people are. */
  frame: string;
  frame2: string;
  frame3: string;
  frame4: string;
  size: string;
  capLook: string;
  capAnim: string;
  capPos: string;
  headline: string;
  /** Where the title sits: `auto` (where it always was), `top`, `middle` or `bottom`. */
  titlePos: string;
  template: string;
  bg: string;
  /** Whether the speaker is cut out of the picture with a line round them. */
  cutout: string;
  pad: string;
  look: string;
  music: string;
  opening: string;
  emph: string;
  cuts: string;
  /** How the clip starts: `on` (its best five to seven seconds first, then from its beginning) or `off` (from its beginning). */
  bestFirst: string;
  ending: string;
  /** How the card of the ending comes in, the person's mark on the picture (their logo or handle) and where that is. */
  cardIn: string;
  watermark: string;
  markPos: string;
  /** How loud the music sits under the voice at most (dB, -30 to -6; the clip's mood and language can make it quieter), how loud it is against the
   * voice where a rise ends (dB, -12 to 0) and how long the rise takes (seconds, 2 to 10). The peak and the length are for `music: "rise"`. */
  musicVolume: number;
  musicPeak: number;
  musicRise: number;
  /** The person's handle, for the "handle" ending (`ending: "handle"`); null otherwise. */
  handle: string | null;
  /** The line under the headline, for `headline: "sub"` (the same on every clip it is put on); null otherwise. */
  subLine: string | null;
  /**
   * What the options that need the person's own words, colours or files take. Each is only there once the list has an option that needs it
   * (the studio reads which from the option's mapping), and is left out of what is sent while it is empty: the logo of the logo ending, the name
   * of a post card (its handle is `handle`), a poll's question and answers, a comment, the colour, the two colours or the picture of a background.
   */
  logo?: string | null;
  name?: string | null;
  pollQuestion?: string | null;
  pollA?: string | null;
  pollB?: string | null;
  commentText?: string | null;
  bgColour?: string | null;
  bgFrom?: string | null;
  bgTo?: string | null;
  bgImage?: string | null;
}

/** The ids of the groups: the fields of a StyleChoice that hold an option id. */
export type StyleGroupId = Exclude<keyof StyleChoice, "musicVolume" | "musicPeak" | "musicRise" | "handle" | "subLine" | "logo" | "name" | "pollQuestion" | "pollA" | "pollB" | "commentText" | "bgColour" | "bgFrom" | "bgTo" | "bgImage">;

export interface StyleOption {
  /** Stable: a choice names an option by it. */
  id: string;
  label: string;
  /** Another name for it on a gaming video. */
  gaming_label?: string;
  /** A few words for a tooltip: what the option shows. */
  tip?: string;
  /** The same for a gaming video, when the option is another thing there. */
  gaming_tip?: string;
  status: StyleStatus;
  applies: StyleKind[];
  /** For whoever builds on the engine: how a ready option becomes an engine setting. Not for showing. */
  maps_to?: Record<string, unknown>;
}

export interface StyleGroup {
  id: StyleGroupId;
  label: string;
  hint?: string;
  /** The choice is a move that the screen can play on the preview. */
  play?: boolean;
  /** The group matters only while another group has one of these options chosen (group id to option ids): the screen shows it only then. */
  when?: Partial<Record<StyleGroupId, string[]>>;
  options: StyleOption[];
}

/** A number a section takes besides its choices (the music's). */
export interface StyleNumber {
  id: "volume" | "peak" | "rise";
  label: string;
  unit: string;
  min: number;
  max: number;
  default: number;
  /** The options that use it. */
  used_by: string[];
  /** Whether the screen has a slider for it; one that is not shown keeps the value the clip has. */
  shown: boolean;
  /** What the two ends of its slider say: the screen shows no numbers. */
  low?: string;
  high?: string;
}

export interface StyleSection {
  id: string;
  /** "01" to "06". */
  number: string;
  title: string;
  sub: string;
  gaming_sub?: string;
  numbers?: StyleNumber[];
  /** Whether the screen offers it as a step. The others (the cards, the moves) are set by the templates and kept as a clip has them. */
  offered: boolean;
  groups: StyleGroup[];
}

/** A ready-made style: a choice for some groups, the rest as the kind of video's defaults. */
export interface ReadyMadeStyle {
  id: string;
  kind: StyleKind;
  label: string;
  description: string;
  tags: string[];
  set: Partial<Record<StyleGroupId, string>>;
  /** Ready when every option in it is. */
  status: StyleStatus;
}

export interface StyleKindInfo {
  id: StyleKind;
  label: string;
  enabled: boolean;
}

/** The whole Style Studio list: six sections of groups of options, the defaults of each kind of video, and the ready-made styles. */
export interface StyleCatalog {
  version: number;
  /** The kind of video the list was served for: the options shown are those that apply to it, with its names. */
  kind: StyleKind;
  kinds: StyleKindInfo[];
  /** The option of every group a new video gets when nothing else is chosen (the music's numbers are in the sections). */
  defaults: Record<StyleKind, Record<StyleGroupId, string>>;
  sections: StyleSection[];
  styles: ReadyMadeStyle[];
  /** What the engine takes of the words a person types; the window reads its limits and a poll's usual words from here. */
  limits: StyleLimits;
  /** What picking each ready option brings along (a card goes with the Centred frame...): the same for every choice, so it comes with the list and a pick needs no round trip. */
  picks: StylePick[];
}

/** The longest of each typed text (letters) and what a poll says when nothing is typed (`Catalog.limits`). */
export interface StyleLimits {
  sub_line: number;
  handle: number;
  name: number;
  question: number;
  answer: number;
  comment: number;
  poll: { question: string; a: string; b: string };
}

/** One piece of the picture: a place in the video (pixels) and a place on the 1080 x 1920 frame. The names are the layout's own ("picture", "face", "game"). */
export interface StudioRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** A part of a clip as the engine plans it: from `start` (seconds of the whole video) the layout shows these pieces of the picture. */
export interface StudioPart {
  start: number;
  layout: string;
  speaker?: string | null;
  crop?: Record<string, StudioRect>;
  backdrop?: { from: number; step: number; slices: string[] };
  /** Where the faces of the people in the part land on the frame (hair to chin). */
  faces?: StudioRect[];
}

/** How one layout places a clip: what the clip file holds once the clip is made again with it. */
export interface StudioPlan {
  parts: StudioPart[];
  zooms: { at: number; zoom: number }[];
  /** For each layout the plan uses: `placement` (each piece's rectangle on the frame) and `safe_zones` (room for the headline and captions). */
  layout_settings: Record<string, { placement?: Record<string, StudioRect>; safe_zones?: { title: StudioRect; captions: StudioRect } } | undefined>;
  /** The shots this plan shows whole because the people in them are too small to cut out, by group of the list (`frame2`...): how many, of how many such shots. */
  uncut?: Record<string, { shots: number; uncut: number }>;
}

/**
 * A clip as the Style Studio screen draws it: the clip file as saved (words, headline, what it looks like now, in the form the captions
 * package reads: packages/captions/src/clipfile.ts), where its picture is, and how every layout of the list places it. Written by the engine
 * (`crates/engine/src/studio/look.rs`); nothing is written to the clip.
 */
/** The video a clip is drawn from. `playable`: the window can play `file` as it is; when not (AV1, a file outside Clipkit's folder), `studioPreviewCopy` makes a small copy it can. */
export interface StudioPicture {
  file: string;
  source_start: number;
  playable: boolean;
}

/** An option that does not go with the rest of the choice: `group` and `option` are ids of the list; `reason` says what to do. */
export interface StyleBlocked {
  group: string;
  option: string;
  /** What is wrong, in a short sentence. */
  reason: string;
  /** What to do about it. */
  fix: string;
}

/** What picking an option sets besides the option itself (a card goes with the Centred frame...): group id to option id. Listed only for options that need something. */
export interface StylePick {
  group: string;
  option: string;
  set: Partial<Record<StyleGroupId, string>>;
}

/** One frame of a clip's picture as a picture file the engine made, and who is a person in it. */
export interface StudioFrame {
  file: string;
  /** The frame's matte (white where a person is, see-through elsewhere), a file beside it; null when nobody can be cut out of the frame cleanly. */
  matte: string | null;
}

export interface StudioLook {
  clip: Record<string, unknown> & { id: string; kept: { start: number; end: number }[]; parts: StudioPart[]; video: { width: number; height: number }; studio_choice?: StyleChoice | null };
  /** null when the video was cleared to free up space (`picture_missing` says so). `source_start`: the moment of the whole video at the file's time zero. */
  picture: StudioPicture | null;
  picture_missing: string | null;
  /** The video's frames a second, to the nearest whole (30 when an older engine does not say): a move at a cut is drawn in whole frames. */
  fps?: number;
  /** By plan key: `frame:{one-person frame}` followed by `+{people}{option}` for each group the clip has shots for (`frame:solo+2stacked`), and a card's layout name. */
  plans: Record<string, StudioPlan>;
  /** Layouts that cannot be planned for this clip, with the reason in plain words. */
  unplanned: Record<string, string>;
  /** For a gaming clip: its title as the title box draws it (the hook has its emoji as a character, which the box cannot draw). */
  gaming_title?: { text: string | null; emoji: string | null; off?: boolean } | null;
  /** The shots of the clip with two, three and four people on screen together, by the group of the list that says how they are shown (`frame2`, `frame3`, `frame4`).
   * A group that is not here has no such shot in this clip, and is not offered. */
  groups?: Record<string, { shots: number; uncut: number }>;
  /** For each of those groups, a moment of the whole video (seconds) in the clip's longest shot with that many people: where the stills of that group's options are taken. */
  moments?: Record<string, number>;
  /** The options that are not for this clip (every option of a group it has no shots for), with the reason in plain words. */
  blocked?: StyleBlocked[];
  /** The same plans for each shape and padding, by `"{size}|{pad}"` (`"1:1|rounded"`: size `9:16`, `1:1` or `4:5`; pad `none`, `padded` or `rounded`), except the usual
   * `9:16|none`, which is `plans`. A layout made for 9:16 only (the cards) is not in them. Missing in an older engine: then `plans` are used. All plan the captions under the
   * picture; `"{size}|{pad}|whole"` holds the solo frame's plan (`speaker_focus`) for captions that are off or over the picture, when its picture fills the frame. */
  shaped?: Record<string, Record<string, StudioPlan>>;
  /** How round the corners of a picture with rounded corners are (pixels on the frame): the plan for `rounded` is the `padded` one, and for `corners` the `none`
   * one, with this on each piece that has no roundness of its own. */
  corner_radius?: number;
  /** The pictures that ship with the app for a background of the list, by the option's id (`head`): files the window can ask to show (`showPicture`). */
  art?: Record<string, string>;
  /** How much of the clip its matte is too poor to draw with (0 to 1), when the clip was made with a look that cuts the speaker out. */
  matte_poor?: number;
  /** What "Best moment first" would play before this clip (seconds of the whole video): the clip's own best moment, or the one the rules choose for a clip that has none. null when nothing can play. */
  lead?: { start: number; end: number } | null;
  /** Why nothing can play first on this clip, in a plain sentence; null when something can. */
  no_lead?: string | null;
}

// ---------------------------------------------------------------------------------------------------------------------
// The chat editor: one conversation per clip, run by the person's own Claude Code (src-tauri/src/chat.rs, crates/engine/src/chat).
// ---------------------------------------------------------------------------------------------------------------------

/** Whether a chat can be started: Claude Code installed, new enough and signed in. */
export interface ChatAvailability {
  state: "ready" | "not_installed" | "not_signed_in" | "too_old";
  version: string | null;
  problem: Problem | null;
}

export interface ChatModel {
  /** Claude Code's model id as it always was, else "provider:model". */
  id: string;
  label: string;
  note: string;
  /** Where it runs: "claude" (Claude Code) or an API service's id. */
  provider?: string;
  /** "$", "$$" or "$$$"; empty for Claude Code, which a plan pays for. */
  cost?: string;
}

/** One thing the model did, as a friendly line ("Added zoom at 0:12"). `ok` is false for a call that did not work. */
export interface ChatChip {
  icon: string;
  text: string;
  ok: boolean;
}

/** A clip a change was also made on ("apply to all clips"). */
export interface ChatSpread {
  clip: string;
  turn: number;
  ok: boolean;
  problem: string | null;
}

/** One turn of a conversation, as it is kept on the disk. */
export interface ChatTurn {
  n: number;
  at: number;
  /** What the person said; "/undo" and "/redo" for the buttons. */
  user: string;
  assistant: string;
  chips: ChatChip[];
  /** What the turn changed in the clip; null when it changed nothing. */
  edits: { turn: number; steps: number; notes: string[] } | null;
  preview: string | null;
  /** Done by a button, with no model: an undo, a redo, or a change applied from another clip. */
  direct: boolean;
  /** Turned away before the model was asked: it was not about editing the clip. */
  blocked: boolean;
  stopped: boolean;
  export_asked: boolean;
  spread: ChatSpread[];
  error: string | null;
  /** Whether the change can be made on the other clips too (a look, a caption style, a layout). */
  carries: boolean;
}

export interface ChatView {
  key: string;
  clip: string;
  /** The clip's hook title. */
  title: string;
  model: string;
  models: ChatModel[];
  turns: ChatTurn[];
  can_undo: boolean;
  can_redo: boolean;
  /** The newest preview made for the clip as it is now, when there is one (shown with `assetUrl`). */
  preview: string | null;
  /** How many other clips the video has. */
  others: number;
  busy: boolean;
}

/** What the engine says while a turn runs (crates/engine/src/chat/driver.rs `Event`). */
export type ChatEvent =
  | { type: "text"; delta: string }
  | { type: "activity"; text: string }
  | { type: "chip"; chip: ChatChip }
  | { type: "note"; text: string }
  | { type: "preview"; file: string; rev: number; took_ms: number }
  | { type: "export_asked" };

export type ChatMessage =
  | { type: "started"; key: string; clip: string; turn: number }
  | { type: "event"; key: string; clip: string; turn: number; event: ChatEvent }
  | { type: "done"; key: string; clip: string; turn: ChatTurn; can_undo: boolean; can_redo: boolean }
  | { type: "failed"; key: string; clip: string; problem: Problem };

/** What only the engine can say for the first-launch checklist (crates/engine/src/health.rs). */
export interface Health {
  disk: { free_gb: number | null; /** Under 10 GB. */ low: boolean };
  /** Each program inside the app (and the caption program), and whether it started. */
  tools: { name: string; ok: boolean; version: string }[];
}

/** What "Send report" did (crates/engine/src/report.rs): the zip is `path`. `how` is "saved" until there is a server to send it to. */
export interface ReportSent {
  path: string;
  how: "saved" | "uploaded";
}

export type LogLevel = "error" | "warn" | "info" | "debug";
/** What a window log line is about: an uncaught error, an unhandled promise rejection, the React error boundary, or a pressed button. */
export type LogSource = "error" | "rejection" | "react" | "action" | "studio";

/** Everything the window can ask of the engine. A failed request rejects with a Problem. */
export interface Bridge {
  appInfo(): Promise<AppInfo>;
  getSettings(): Promise<Settings>;
  saveSettings(settings: Settings): Promise<Settings>;
  speechSources(): Promise<SpeechSource[]>;
  /** With `live`, the model is also asked one tiny question, which takes a few seconds. */
  checkThinking(live: boolean): Promise<Thinking>;
  saveSpeechKey(service: string, key: string): Promise<void>;
  removeSpeechKey(service: string): Promise<boolean>;
  /** Keeps the API key of Anthropic, Gemini or OpenRouter and asks the service whether it works. */
  saveAiKey(service: string, key: string): Promise<void>;
  removeAiKey(service: string): Promise<boolean>;
  apiPresets(): Promise<ApiPreset[]>;
  addApiProvider(preset: string, model: string | null, key: string): Promise<void>;
  library(): Promise<LocalModel[]>;
  downloadModel(id: string): Promise<void>;
  pauseDownload(id: string): Promise<boolean>;
  removeModel(id: string): Promise<boolean>;
  openSignIn(id: string): Promise<void>;
  openUrl(url: string): Promise<void>;
  showInFinder(path: string): Promise<void>;
  /** The layouts, caption styles and categories for the menus. */
  choices(): Promise<Choices>;
  /** The app's guess for the Podcast / Gaming switch, from the link or file. */
  guessType(input: string): Promise<ContentType>;
  /** What "Find clips" would cost, for the button: `credits` is 0 outside Clipkit Cloud (nothing is shown then). Looks the video's length up. */
  estimateJob(options: FindOptions): Promise<JobEstimate>;
  /** "Find clips": returns at once; the job reports with `job` events. A video already being made is refused. */
  findClips(options: FindOptions): Promise<JobView>;
  /** Every past video, newest first. */
  listVideos(): Promise<VideoSummary[]>;
  /** A past (or running) video with its clips, from the library, with no new transcript. */
  openVideo(key: string): Promise<Results>;
  /** Every clip of every video that has a preview (the "My clips" page): videos newest first, the best clip first within each. Read from the library alone, so it is quick. */
  listClips(): Promise<ClipListing[]>;
  /** The room Clipkit takes on this Mac: in all, and for each video (the biggest first). */
  storageUsage(): Promise<StorageUsage>;
  /** Deletes a video: its downloaded picture and sound, transcript, clips and previews. Finished clips in the export folder stay. Refused (busy) while a job is working on it. */
  deleteVideo(key: string): Promise<Freed>;
  /** Frees the big downloaded picture and the temporary pieces of a video; its clips and previews stay. Refused (busy) while a job is working on it. */
  freeUpVideo(key: string): Promise<Freed>;
  /** Deletes every video last worked on more than `days` days ago, except any that is being worked on. */
  deleteOldVideos(days: number): Promise<Freed>;
  /** The job running or waiting now, if any; asked once when the app opens, to carry on showing it. */
  currentJob(): Promise<JobView | null>;
  /** Every job that has not ended, oldest first: the one being worked on and the ones waiting in line. */
  jobLine(): Promise<JobView[]>;
  /** What the engine knows about this Mac and what "Auto" means on it. */
  thisMac(): Promise<ThisMac>;
  /** Plain-text lines about how a finished video was made (time, memory, heat), already worded by the engine. Empty when there are none. */
  runDetails(key: string): Promise<string[]>;
  /** One job by number, as it is now (also after it has finished). null when there is no such job. */
  getJob(id: number): Promise<JobView | null>;
  cancelJob(id: number): Promise<boolean>;
  /** Saves which cards are ticked. */
  setTicks(key: string, ids: string[]): Promise<void>;
  /** Re-renders every clip with the new look (the model is not asked again). */
  restyle(key: string, options: RestyleOptions): Promise<JobView>;
  /** The Style Studio list: sections, groups and options with their status and reference reels, and the ready-made styles. */
  styleCatalog(kind?: StyleKind): Promise<StyleCatalog>;
  /** The options that cannot be picked with what `choice` has (a card with another frame, a card at 1:1), with why in plain words: the window switches them off. And what picking each option brings along. */
  styleBlocked(choice: StyleChoice, kind?: StyleKind): Promise<StyleBlocked[]>;
  /** Makes one clip again with a style choice (a restyle job of that clip; the model is not asked). Rejects with a Problem in plain words (an option not built yet, a missing handle) before anything changes. */
  applyStyle(key: string, clip: string, choice: StyleChoice): Promise<JobView>;
  /** Makes every clip of a video again with a style choice. */
  applyStyleToAll(key: string, choice: StyleChoice): Promise<JobView>;
  /** The style the person saved as their own for new videos; null when there is none. */
  myStyle(): Promise<StyleChoice | null>;
  /** Saves a choice as the person's own style for new videos. Rejects as `applyStyle` does; the earlier one stays. Returns what was saved. */
  saveMyStyle(choice: StyleChoice): Promise<StyleChoice>;
  /** Forgets the saved style: new videos get the usual look again. */
  clearMyStyle(): Promise<void>;
  /** A clip as the Style Studio screen draws it (see `StudioLook`). Takes a moment: it reads the clip's saved scan and cuts no picture. */
  /** `keys`: only the plans with those keys (`StudioLook.plans`), for a frame picked after the screen opened; without them, the plans the screen needs first. */
  studioLook(key: string, clip: string, keys?: string[]): Promise<StudioLook>;
  /** Where the clip's picture is and whether the window can play it: what `studioLook` says of its picture, without waiting for the planning, so that the copy for a picture that is not `playable` can be started at once. */
  studioPicture(key: string, clip: string): Promise<Pick<StudioLook, "picture" | "picture_missing">>;
  /** A small copy of the clip's picture that the window can play, for a picture that is not `playable` (a few seconds the first time; kept after). */
  studioPreviewCopy(key: string, clip: string): Promise<StudioPicture>;
  /**
   * One frame of the clip's picture as a small picture file, the one shown `at` seconds of the whole video (made in a fraction of a second the first time; kept
   * after): what the small stills of the Style Studio are drawn from. The file's path, for `assetUrl`; null where no such file is made (the mock-up in a
   * browser, which takes the frame from the video it plays).
   */
  studioFrame(key: string, clip: string, at: number): Promise<StudioFrame | null>;
  /** Makes the next batch of lower-scored clips. */
  showMore(key: string): Promise<JobView>;
  /** Confirms or moves the facecam box (pixels of the video), or null for "use the full frame on blur". Re-renders. */
  setCamera(key: string, box: Rect | null): Promise<JobView>;
  /** Makes the finished files of the ticked clips at one size (`SizeOption.id`) in the export folder. */
  exportClips(key: string, ids: string[], size: string): Promise<JobView>;
  /** Where an export of this video's clips would go now, and whether files can be saved there. No folder is made; where the Mac's permissions allow it, an empty file is made there and removed at once to be sure. */
  exportPlace(key: string): Promise<ExportPlace>;
  /** The transcript written so far, for a screen opened part-way. */
  transcriptText(key: string): Promise<string>;
  /** A quick look at one clip as it is now: a small video made in a second or two, for the editing loop. Ask again after every edit; only what the edit touched is made again. `size` is 540 (the default), 720 or 1080. */
  renderPreview(key: string, clip: string, size?: number): Promise<QuickLook>;
  /** The Instagram cover of a clip, made now when it is not made yet or the clip changed since (a few seconds). Returns the picture's file (shown with `assetUrl`). */
  makeCover(key: string, clip: string): Promise<string>;
  /** Asks where to save the cover and saves it there; false when the person closes the dialog. */
  saveCover(key: string, clip: string, suggestedName: string): Promise<boolean>;
  /** An address the window can play or show for a file on this Mac (a preview, a picture). */
  assetUrl(path: string): string;
  /** The Mac's file picker for a video file. null when the person cancels. */
  chooseFile(): Promise<string | null>;
  /** The Mac's file picker for a subtitle file (.srt or .vtt). null when the person cancels. */
  chooseSubtitles(): Promise<string | null>;
  /** A video file was dropped on the window: its full path. */
  onFileDrop(listener: (path: string) => void): Promise<() => void>;
  /** The Mac's file picker for a picture (PNG, JPEG or WebP): a logo, a background. null when the person cancels. */
  chooseImage(): Promise<string | null>;
  /** An address the window can show a picture file the person chose with `chooseImage` at (the file is made showable first). */
  showPicture(path: string): Promise<string>;
  /** The Mac's folder picker. null when the person cancels. */
  chooseFolder(start: string | null): Promise<string | null>;
  /** The music folder in use and how many songs it holds, in all and for each mood. */
  musicFolderStatus(): Promise<MusicFolderStatus>;
  onEvent(listener: (event: EngineEvent) => void): Promise<() => void>;
  /** The Meta app's keys (the secret only as saved or not), the address to paste into it and the connected accounts. */
  instagramStatus(): Promise<InstagramStatus>;
  /** Keeps the App ID and App Secret in the Keychain. An empty secret keeps the one saved. */
  instagramSaveApp(appId: string, appSecret: string): Promise<InstagramStatus>;
  /** Opens the browser for the Facebook login and waits for it (up to five minutes, or until `instagramCancelConnect`). */
  instagramConnect(): Promise<InstagramStatus>;
  instagramCancelConnect(): Promise<boolean>;
  /** Boost (running a posted reel as an ad): whether it is set up, and the most one boost may cost. */
  instagramBoostStatus(): Promise<BoostStatus>;
  /** "Set up Boost": the Facebook login again with the ads permissions (stopped with `instagramCancelConnect`), then the ad accounts to choose from. */
  instagramBoostSetUp(): Promise<BoostSetup>;
  instagramBoostAdAccounts(): Promise<AdAccount[]>;
  instagramBoostChooseAccount(id: string): Promise<BoostStatus>;
  /** The most one boost may cost, in whole units of the ad account's currency. */
  instagramBoostSetCap(max: number): Promise<BoostStatus>;
  /** Every boost. */
  instagramBoosts(): Promise<Boost[]>;
  /** The confirm button of the Boost dialog, and nothing else starts a boost. The engine checks everything again. */
  instagramBoostStart(request: BoostRequest): Promise<Boost>;
  /** Asks Meta about the boosts not asked about in the last half hour, then gives the list. */
  instagramBoostRefresh(): Promise<Boost[]>;
  instagramBoostPause(id: string): Promise<Boost>;
  instagramBoostResume(id: string): Promise<Boost>;
  /** For good. */
  instagramBoostStop(id: string): Promise<Boost>;
  instagramRemoveAccount(id: string): Promise<InstagramStatus>;
  /** Asks Instagram about each account: one whose login stopped working is marked for reconnecting. */
  instagramCheckAccounts(): Promise<InstagramAccount[]>;
  /** The posts, of one video when a key is given. Changes come as `instagram` events. */
  instagramPosts(videoKey?: string): Promise<InstagramPost[]>;
  /** Queues a post for each chosen account; the clip is exported at full quality, then sent. */
  instagramPost(request: InstagramPostRequest): Promise<InstagramPost[]>;
  /** How each posted reel is doing: the readings kept so far, one entry per post that was asked about (matched to a post by `post_id`). */
  instagramStats(): Promise<InstagramPostStats[]>;
  /** The Refresh button: asks Instagram about every posted reel now. */
  instagramRefreshStats(): Promise<InstagramStatsRefresh>;
  /** What works: the lessons learned from the posted reels' numbers, and the best reel so far. */
  instagramLessons(): Promise<InstagramLessons>;
  /** Which posted reels are worth boosting, and which are not, with a line of why. */
  instagramBoostPicks(): Promise<BoostPicks>;
  instagramRetry(id: string): Promise<InstagramPost>;
  /** Cancels a post that waits for its time, or clears one that is over. */
  instagramRemovePost(id: string): Promise<boolean>;
  about(): Promise<About>;
  /** What is inside the app and under which licence. */
  licences(): Promise<Licences>;
  /** Times and counts of past jobs as plain text, for testers to paste: no video names, links or text. */
  statsText(): Promise<string>;
  clearStats(): Promise<void>;
  /** Writes a line in the debug log (the engine's own file). Never rejects: a log that cannot be written is not an error. */
  logFromWindow(level: LogLevel, source: LogSource, message: string): Promise<void>;
  /** Shows the folder the debug logs are kept in, in Finder. */
  openLogsFolder(): Promise<void>;
  /** The last lines of the debug log as plain text, with keys, tokens and link queries already removed. */
  recentLogs(): Promise<string>;
  /** The thinking model's use (tokens and API-price cost) over the last day, the last week and all time. */
  usageReport(): Promise<UsageReport>;
  /** The checklist's disk room and whether each program inside the app starts. */
  healthCheck(): Promise<Health>;
  /** Makes the report zip (logs, settings, recent jobs; secrets and private words taken out) and hands it over, with the person's note. */
  sendReport(note: string): Promise<ReportSent>;
  /** Puts text on the Mac's clipboard. */
  copyText(text: string): Promise<void>;
  updateStatus(): Promise<UpdateStatus>;
  /** Asks for an update now; returns at once and the answer comes as `update` events. */
  checkForUpdate(): Promise<UpdateStatus>;
  /** Installs the downloaded update and starts the app again. */
  installUpdate(): Promise<void>;
  /** A menu item asked for a screen. */
  onNavigate(listener: (screen: Screen) => void): Promise<() => void>;

  /** Whether Claude Code is installed, new enough and signed in: asked when a chat is opened. */
  chatStatus(): Promise<ChatAvailability>;
  /** The models the chat can run on. */
  chatModels(): Promise<ChatModel[]>;
  /** Opens the chat of a clip (closing any other) with what was said before. No program runs until the first message. */
  chatOpen(key: string, clip: string): Promise<ChatView>;
  /** Closes the chat: its Claude Code program ends; the history stays. */
  chatClose(key: string, clip: string): Promise<void>;
  /** Says something. Returns at once; the answer comes as `onChat` messages. */
  chatSend(key: string, clip: string, text: string): Promise<void>;
  /** Stops the turn that is running. What it already changed stays and can be undone. */
  chatStop(key: string, clip: string): Promise<void>;
  /** Takes back the last change, with no model. The answer comes as `onChat` messages. */
  chatUndo(key: string, clip: string): Promise<void>;
  chatRedo(key: string, clip: string): Promise<void>;
  /** Makes the change of one turn on the video's other clips too. */
  chatApplyToAll(key: string, clip: string, turn: number): Promise<void>;
  chatUndoOnAll(key: string, clip: string, turn: number): Promise<void>;
  /** Chooses the model the chat runs on, from the next message. */
  chatSetModel(model: string): Promise<Settings>;
  onChat(listener: (message: ChatMessage) => void): Promise<() => void>;
}
