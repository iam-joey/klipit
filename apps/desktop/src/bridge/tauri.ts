import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open, save } from "@tauri-apps/plugin-dialog";
import { toProblem } from "../lib/problem";
import type { Bridge, ChatMessage, EngineEvent, Screen } from "./types";

/** One request to the engine. Whatever goes wrong comes back as a Problem. */
async function ask<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (thrown) {
    throw toProblem(thrown);
  }
}

export const tauriBridge: Bridge = {
  appInfo: () => ask("app_info"),
  getSettings: () => ask("get_settings"),
  musicFolderStatus: () => ask("music_folder_status"),
  saveSettings: (settings) => ask("save_settings", { settings }),
  speechSources: () => ask("speech_sources"),
  checkThinking: (live) => ask("check_thinking", { live }),
  saveSpeechKey: (service, key) => ask("save_speech_key", { service, key }),
  removeSpeechKey: (service) => ask("remove_speech_key", { service }),
  apiPresets: () => ask("api_presets"),
  addApiProvider: (preset, model, key) => ask("add_api_provider", { preset, model, key }),
  library: () => ask("library"),
  downloadModel: (id) => ask("download_model", { id }),
  pauseDownload: (id) => ask("pause_download", { id }),
  removeModel: (id) => ask("remove_model", { id }),
  openSignIn: (id) => ask("open_sign_in", { id }),
  openUrl: (url) => ask("open_url", { url }),
  showInFinder: (path) => ask("show_in_finder", { path }),
  choices: () => ask("choices"),
  guessType: (input) => ask("guess_type", { input }),
  findClips: (options) => ask("find_clips", { options }),
  listVideos: () => ask("list_videos"),
  openVideo: (key) => ask("open_video", { key }),
  storageUsage: () => ask("storage_usage"),
  deleteVideo: (key) => ask("delete_video", { key }),
  freeUpVideo: (key) => ask("free_up_video", { key }),
  deleteOldVideos: (days) => ask("delete_old_videos", { days }),
  currentJob: () => ask("current_job"),
  jobLine: () => ask("job_line"),
  thisMac: () => ask("this_mac"),
  runDetails: (key) => ask("run_details", { key }),
  getJob: (id) => ask("get_job", { id }),
  cancelJob: (id) => ask("cancel_job", { id }),
  setTicks: (key, ids) => ask("set_ticks", { key, ids }),
  restyle: (key, options) => ask("restyle", { key, options }),
  styleCatalog: (kind = "podcast") => ask("style_catalog", { kind }),
  styleBlocked: (choice, kind = "podcast") => ask("style_blocked", { choice, kind }),
  applyStyle: (key, clip, choice) => ask("restyle", { key, options: { studio: choice, clip } }),
  applyStyleToAll: (key, choice) => ask("restyle", { key, options: { studio: choice } }),
  studioLook: (key, clip, keys) => ask("studio_look", { key, clip, keys: keys ?? null }),
  studioPicture: (key, clip) => ask("studio_picture", { key, clip }),
  studioPreviewCopy: (key, clip) => ask("studio_preview_copy", { key, clip }),
  studioFrame: (key, clip, at) => ask("studio_frame", { key, clip, at }),
  myStyle: () => ask("my_style"),
  saveMyStyle: (choice) => ask("save_my_style", { choice }),
  clearMyStyle: () => ask("clear_my_style"),
  showMore: (key) => ask("show_more", { key }),
  setCamera: (key, box) => ask("set_camera", { key, rect: box }),
  exportClips: (key, ids, size) => ask("export_clips", { key, ids, size }),
  exportPlace: (key) => ask("export_place", { key }),
  transcriptText: (key) => ask("transcript_text", { key }),
  makeCover: (key, clip) => ask("make_cover", { key, clip }),
  async saveCover(key, clip, suggestedName) {
    const chosen = await save({ title: "Save the cover", defaultPath: suggestedName, filters: [{ name: "Picture", extensions: ["jpg"] }] });
    if (!chosen) return false;
    await ask("save_cover", { key, clip, dest: chosen });
    return true;
  },
  renderPreview: (key, clip, size) => ask("render_preview", { key, clip, size: size ?? null }),
  about: () => ask("about"),
  licences: () => ask("licences"),
  statsText: () => ask("stats_text"),
  clearStats: () => ask("clear_stats"),
  // A line that cannot be logged is not worth a second error: this one never rejects.
  logFromWindow: (level, source, message) => invoke<void>("log_from_window", { level, source, message }).catch(() => {}),
  openLogsFolder: () => ask("open_logs_folder"),
  recentLogs: () => ask("recent_logs"),
  usageReport: () => ask("usage_report"),
  healthCheck: () => ask("health_check"),
  sendReport: (note) => ask("send_report", { note }),
  copyText: (text) => ask("copy_text", { text }),
  updateStatus: () => ask("update_status"),
  checkForUpdate: () => ask("check_for_update"),
  installUpdate: () => ask("install_update"),
  assetUrl: (path) => convertFileSrc(path),
  async chooseFile() {
    const chosen = await open({ multiple: false, title: "Choose a video", filters: [{ name: "Video", extensions: ["mp4", "mov", "m4v", "mkv", "webm", "avi", "mp3", "m4a", "wav"] }] });
    return typeof chosen === "string" ? chosen : null;
  },
  async chooseSubtitles() {
    const chosen = await open({ multiple: false, title: "Choose a subtitle file", filters: [{ name: "Subtitles", extensions: ["srt", "vtt"] }] });
    return typeof chosen === "string" ? chosen : null;
  },
  onFileDrop: (listener) => getCurrentWebview().onDragDropEvent((event) => {
    if (event.payload.type === "drop" && event.payload.paths[0]) listener(event.payload.paths[0]);
  }),
  async chooseImage() {
    const chosen = await open({ multiple: false, title: "Choose a picture", filters: [{ name: "Picture", extensions: ["png", "jpg", "jpeg", "webp"] }] });
    return typeof chosen === "string" ? chosen : null;
  },
  async showPicture(path) {
    await ask("allow_picture", { path });
    return convertFileSrc(path);
  },
  async chooseFolder(start) {
    const chosen = await open({ directory: true, multiple: false, defaultPath: start ?? undefined, title: "Choose a folder" });
    return typeof chosen === "string" ? chosen : null;
  },
  onEvent: (listener) => listen<EngineEvent>("engine", (message) => listener(message.payload)),
  instagramStatus: () => ask("instagram_status"),
  instagramSaveApp: (appId, appSecret) => ask("instagram_save_app", { appId, appSecret }),
  instagramConnect: () => ask("instagram_connect"),
  instagramCancelConnect: () => ask("instagram_cancel_connect"),
  instagramBoostStatus: () => ask("instagram_boost_status"),
  instagramBoostSetUp: () => ask("instagram_boost_set_up"),
  instagramBoostAdAccounts: () => ask("instagram_boost_ad_accounts"),
  instagramBoostChooseAccount: (id) => ask("instagram_boost_choose_account", { id }),
  instagramBoostSetCap: (max) => ask("instagram_boost_set_cap", { max }),
  instagramBoosts: () => ask("instagram_boosts"),
  instagramBoostStart: (request) => ask("instagram_boost_start", { request }),
  instagramBoostRefresh: () => ask("instagram_boost_refresh"),
  instagramBoostPause: (id) => ask("instagram_boost_pause", { id }),
  instagramBoostResume: (id) => ask("instagram_boost_resume", { id }),
  instagramBoostStop: (id) => ask("instagram_boost_stop", { id }),
  instagramRemoveAccount: (id) => ask("instagram_remove_account", { id }),
  instagramCheckAccounts: () => ask("instagram_check_accounts"),
  instagramPosts: (videoKey) => ask("instagram_posts", { videoKey: videoKey ?? null }),
  instagramStats: () => ask("instagram_stats"),
  instagramRefreshStats: () => ask("instagram_refresh_stats"),
  instagramLessons: () => ask("instagram_lessons"),
  instagramBoostPicks: () => ask("instagram_boost_picks"),
  instagramPost: (request) => ask("instagram_post", { request }),
  instagramRetry: (id) => ask("instagram_retry", { id }),
  instagramRemovePost: (id) => ask("instagram_remove_post", { id }),
  onNavigate: (listener) => listen<Screen>("navigate", (message) => listener(message.payload)),
  chatStatus: () => ask("chat_status"),
  chatModels: () => ask("chat_models"),
  chatOpen: (key, clip) => ask("chat_open", { key, clip }),
  chatClose: (key, clip) => ask("chat_close", { key, clip }),
  chatSend: (key, clip, text) => ask("chat_send", { key, clip, text }),
  chatStop: (key, clip) => ask("chat_stop", { key, clip }),
  chatUndo: (key, clip) => ask("chat_undo", { key, clip }),
  chatRedo: (key, clip) => ask("chat_redo", { key, clip }),
  chatApplyToAll: (key, clip, turn) => ask("chat_apply_to_all", { key, clip, turn }),
  chatUndoOnAll: (key, clip, turn) => ask("chat_undo_on_all", { key, clip, turn }),
  chatSetModel: (model) => ask("chat_set_model", { model }),
  onChat: (listener) => listen<ChatMessage>("chat", (message) => listener(message.payload)),
};
