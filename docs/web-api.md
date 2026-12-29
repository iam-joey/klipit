# Clipkit web API

`clipkit-server` runs the Clipkit engine as an HTTP server and serves the web UI, so a browser is the whole app. The API is
the desktop app's own commands over HTTP: the same names, the same arguments, the same answers and the same errors.

## Running it

```sh
npm run build:web          # in apps/desktop: builds the browser UI into apps/desktop/dist-web
cargo run -p clipkit-server -- --ui apps/desktop/dist-web
# Clipkit is at http://127.0.0.1:47820/
```

| Flag | Env | Default | |
|---|---|---|---|
| `--host` | `CLIPKIT_HOST` | `127.0.0.1` | Address to listen on. Anything but this machine needs a token. |
| `--port` | `CLIPKIT_PORT` | `47820` | |
| `--ui <dir>` | `CLIPKIT_UI` | `ui` beside the program, else `apps/desktop/dist-web` | The built web UI. A missing folder is a warning, the API still runs. |
| `--token` | `CLIPKIT_TOKEN` | none | See Security. |
| `--public-url` | `CLIPKIT_PUBLIC_URL` | none | Where the server is reached from outside. See Instagram login. |
| `--cors-origin <origin>` | | none | A page of another site that may call the API from the browser. Repeatable. Off by default. |

Everything the app keeps (settings, videos, uploads) is in the engine's home folder (`CLIPKIT_HOME` when set).

## Security

- It listens on `127.0.0.1` unless told otherwise.
- When `--host` is anything but this machine (`0.0.0.0`, a LAN address, a name), a token is required: `CLIPKIT_TOKEN`, or one made up and printed at start (`http://host:port/?token=...`). Requests carry it as `Authorization: Bearer <token>`, or in the cookie `clipkit_token`, which opening `/?token=<token>` sets (HttpOnly, SameSite=Strict) before redirecting to `/`. The event stream needs only the cookie. Without it every `/api/...` address answers `401` with a `Problem` (code `not_signed_in`). The page itself (the built UI, which holds nothing of yours) is served without it, so that a browser with no token gets the screen that asks for it. A wrong `/?token=` is sent back to `/?wrong_token=1` (no cookie is set), where that screen says the token was not right.
- Put it behind HTTPS (a reverse proxy) before exposing it beyond a trusted network: the token is a password and the server speaks plain HTTP.
- With no token (this machine only), a request whose `Host` is not `localhost`/`127.0.0.1`/the bound or public host is refused, which stops a web page from pointing its own name at your machine (DNS rebinding). Any request that is not a GET and carries an `Origin` of another site is refused (`403`).
- No CORS headers unless `--cors-origin` is given.
- `GET /api/file` serves only what is below (see there). `POST /api/upload` only accepts video, sound and picture files.

## Endpoints

### `POST /api/cmd/{name}`

`{name}` is the exact Tauri command name. The body is the JSON object the UI passes to `invoke(name, args)`, with camelCase keys as Tauri takes them (snake_case is accepted too); no body is `{}`.

- Success: `200`, the command's return value as JSON (`null` for a command that returns nothing).
- Failure: the same `Problem` JSON the Tauri command rejects with, `{ code, message, fix, subject, detail }` (see `crates/engine/src/problem.rs` for the codes), with a status that fits: `400` bad input, `404` not found / no such command, `409` busy or cancelled, `502` an outside service failed, `504` took too long, `500` anything else. A command that is not available in the web app answers `501`.
- A wrong or missing argument is `400` with code `bad_input`.

Commands that take time return at once with a job and report with events (below), as on the desktop.

### `GET /api/events`

Server-Sent Events. Every event the desktop emits to its window is sent as `event: <name>` / `data: <the same JSON>`. Names:

| Event | Payload |
|---|---|
| `engine` | Job, clip, transcript, camera, download and Instagram events (`{ "type": ..., ... }`), as the desktop's `engine` channel. |
| `chat` | The chat editor's messages (`started`, `event`, `done`, `failed`), as the desktop's `chat` channel. |
| `web` | Web app only: `{ "type": "open_url", "url": "https://..." }`: the server wants the person's browser to open this page (the Facebook login). Open it in a new tab. |

The desktop's `update` events (the app's own updater) are not sent. A keep-alive comment (`: ping`) comes every 15 seconds. A listener that falls far behind misses events: ask the commands again (`job_line`, `get_job`) after reconnecting.

### `GET /api/file?path=<absolute path>[&download=1]`

Streams a file the app made: videos with HTTP `Range` (`206`, `Content-Range`, `Accept-Ranges: bytes`) so that seeking works, pictures and sound. Replaces the desktop's asset protocol (`convertFileSrc`). With `download=1` it sends `Content-Disposition: attachment; filename=<basename>`.

Only files of a known kind (mp4, m4v, mov, webm, mkv, avi, mp3, m4a, aac, wav, ogg, flac, jpg, png, webp, gif) inside the app's folders are served: each video's work folder (`videos`), the studio's pictures (`art`, `pictures`), the uploads folder, and the export folders (the one in Settings, and the default movies folder). The path must be absolute, with no `..`; links are resolved first, so one that leads outside does not get through. Anything else is `404` with a `Problem`.

**With object storage** (`CLIPKIT_STORAGE=s3`, see `cloud-foundation.md`, "Storage"): for a file the bucket holds (and that is not newer on the disk), the answer is instead `302 Found` with `Location` set to a presigned link to the bucket (good for `CLIPKIT_URL_TTL` seconds, 1 hour by default; with `download=1` it carries the `Content-Disposition` name) and `Cache-Control: no-store`. `<video>`, `<img>` and links follow it as they are; `Range` requests then go straight to the bucket. The path is checked as above first, so a path outside the caller's home is `404` and never gets a link. Files not in the bucket are streamed as described. The bucket needs a CORS rule that allows `GET` (and the `Range` header) from the app's address only if a page fetches a file with `fetch()`; plain `<video src>` and `<img src>` need none.

### `POST /api/upload`

`multipart/form-data` with one file part (any field name). The first file is saved in the uploads folder (`<home>/uploads`) under a new unique name and the answer is `{ "path": "<absolute path>" }`, which can be used anywhere a local file path is taken (`find_clips` `input`, a logo or background picture, a post cover) and is served by `/api/file`. Failures are a `Problem` (`400` not a video, sound or picture file / nothing uploaded). The body is streamed to disk; there is no size limit but the disk's. With object storage the saved file is then sent to the bucket in the background (the answer does not wait for it).

### `GET /api/health`

`{ "ok": true, "version": "<the app's version>", "busy": <bool> }` (`busy` is true while any video job is running or waiting in a line; the Cloud gateway keeps a busy worker up), or `401` when a token is needed and not sent.

### Everything else

The built web UI (`--ui`), with `index.html` for any address that is not a file (the UI's own routes). An unknown `/api/...` address is `404` with a `Problem`, not the page. (`crates/server` and the Cloud gateway both do this; each has a test that the pages below answer `200` with the index.) `/instagram/callback` is not a page of the app: it is the server's way back from Meta's login, answered before the UI.

### The app's pages

The web UI has real addresses (react-router, `apps/desktop/src/routes.ts` and `App.tsx`). The desktop app's window keeps them after a `#` (`#/videos/abc`) because its own asset protocol has no fallback to the index; a browser gets plain paths.

| Address | Page |
|---|---|
| `/signin` | Sign in or make an account (Cloud only). Signed out anywhere else goes here and comes back to where it was headed. |
| `/` | Home: paste a link or upload, Find clips; the videos made before below. |
| `/videos/:id` | One video: live progress while it is made, then its clips. `:id` is the video's key (`youtube-abc`, letters, digits, `-`, `_`), or `job.<n>` while a link is still being fetched (swapped for the key as soon as it is known). |
| `/clips` | My clips: every clip of every video (`list_clips`), best or newest first, with "Not posted yet". |
| `/clips/:id` | One clip: preview, chat, Style Studio (`?style=1`), Post to Instagram (`?post=1`), download. `:id` is `<video key>.<clip id>`: a clip id (`3-kai-waited`) is only unique inside its video, and a key never has a dot, so the first dot splits them. |
| `/posted` | Posted reels and how they are doing. |
| `/styles` | Your saved style and the ready-made styles. |
| `/settings` | Settings (Instagram, models, folders). In Cloud it is in the account menu. |
| `/welcome` | First launch: the checklist (`?intro=welcome\|missing\|check`). In Cloud: a short welcome, shown once after sign-up. |
| `/library` | Speech models on this machine. Not in Cloud. |

Anything else is "Page not found".

## Cloud mode (`CLIPKIT_MODE=cloud`)

Set by the Clipkit Cloud gateway on every worker it starts (`docs/cloud-foundation.md`); unset (or anything but `cloud`) is the mode everything above describes, and nothing in this section applies. In the cloud:

- **`mode` in the settings.** `get_settings` (and `save_settings`, `chat_set_model`: every answer that is a `Settings`) has the field `mode`: `"cloud"` or `"local"`. It comes from the environment: a `mode` sent to `save_settings` is ignored and it is never written to `settings.json`. The UI hides what does not apply when it says `"cloud"`.
- **Paths stay inside the home folder** (`CLIPKIT_HOME`). A path must be absolute, with no `..`, and once links are followed inside the home; a file not made yet is judged by the nearest folder that exists. Otherwise the command answers `400` `bad_input`, "That file or folder is outside your Clipkit space.". This covers `find_clips` (`options.input` when it is not an `http(s)://` link, `options.subtitles`, `options.studio.logo` / `bgImage`), `restyle` (`options.studio.logo` / `bgImage`), `save_my_style` (`choice.logo` / `bgImage`), `instagram_post` (`request.cover`) and `save_settings` (`export_folder`, `music_folder`). `GET /api/file` also serves nothing outside the home, whatever the other folders say. With no export folder chosen, finished videos go to `<home>/exports` (not `~/Movies`).
- **Operator's AI and speech.** AI and speech keys are read only from the operator's environment (`DEEPGRAM_API_KEY`, `CLIPKIT_ANTHROPIC_API_KEY`, ... see `crates/engine/src/secrets.rs`); the Keychain is never used and no saved key for them is read. `save_speech_key`, `remove_speech_key`, `add_api_provider`, `download_model` and `remove_model` answer `400` `bad_input`, "... is set up by the operator of Clipkit Cloud.". Instagram's keys and tokens are still kept per person, in the encrypted file `secrets.enc` of the home folder (`CLIPKIT_SECRETS_PASSPHRASE`).
- **Native things** (`allow_picture`, `show_in_finder`, `open_logs_folder`, `save_cover`, ...) are already not in the web app (`501`, above); the core's `save_cover` also refuses in the cloud.
- **Waiting for a free slot.** With `CLIPKIT_GATEWAY_URL` set (the gateway's address; the worker's `CLIPKIT_TOKEN` is sent as `Authorization: Bearer`), a job takes a slot of the machine before its heavy part (the make line: rendering clips, restyle, show more, camera, export) and gives it back when that ends, however it ends. While every slot is taken the job is `running` and its `JobView` (in `engine` events `{ "type": "job", "job": ... }`, `get_job`, `job_line`) carries

  ```json
  "slot_wait": { "position": 2 }
  ```

  `position` is the gateway's place in line, 1 being next. `slot_wait` is `null` otherwise, and goes back to `null` (in a new `job` event) when the slot is granted. Stopping the job (`cancel_job`) while it waits leaves the line and ends it `cancelled`. A gateway that does not answer for about 30 seconds ends the job with code `service_down`. Without `CLIPKIT_GATEWAY_URL` there is no wait and `slot_wait` is always `null`.

## Instagram login

Facebook Login only accepts an `https` address to send the browser back to (plain `http` only for `localhost`). In the server the way back is a route of the server itself, `GET /instagram/callback`, which finishes the login in the same process: it checks `state` against the login that waits, hands over the code (or Facebook's "cancelled"), waits for the code to be swapped and the accounts found, and shows a small page, "Instagram is connected" or "Instagram was not connected" and why. The page also says so to the tab that has Clipkit open (`BroadcastChannel("clipkit-instagram")`, message `{type:"instagram-login", ok}`), and the Settings screen looks at the accounts again. The route needs no token (Facebook's redirect carries none); `state` is its secret. There is no second listener on 47813 in the server (the desktop app keeps its own).

The address Facebook is sent back to (`redirect_url` in `instagram_status`, which is what goes into the Meta app's "Valid OAuth Redirect URIs") is, in this order:

1. `--public-url` (`CLIPKIT_PUBLIC_URL`) plus `/instagram/callback`: `--public-url https://clipkit.example.com`. The safe choice: nothing a request says can change it.
2. With `--trust-proxy` (`CLIPKIT_TRUST_PROXY`) and no `--public-url`: the address of the request, from `X-Forwarded-Host` and `X-Forwarded-Proto` (else `Host`, `http`). Only for a reverse proxy you control that sets those headers itself; anyone who can reach the server directly could otherwise make the login come back to an address of their choosing. It is also the last address an Instagram command was asked at, so it suits one address, not several.
3. Otherwise `http://localhost:<port>/instagram/callback`, which works when the browser is on the machine that runs the server.

A login is refused (a `Problem` with a fix, `400`; no tab is opened) when the address would be plain `http` on a name that is not `localhost`, `127.0.0.1` or `::1`, or when it would be `localhost` while the page was opened from another machine. `instagram_status` says the same ahead of time: `redirect_ok` and `redirect_problem`. How to get https: `docs/self-host-https.md`.

`instagram_connect` and `instagram_boost_set_up` (the same route) ask the browser to open the login page with a `web` event (`open_url`) and then wait up to five minutes for the answer.

Instagram's files (accounts, post queue, stats, boosts) are in the data folder. The Meta app's keys and the tokens are in the secret store (the Keychain on a Mac, else the encrypted file in the data folder; `CLIPKIT_SECRET_STORE`), never in a plain file. The post worker, the stats refresher (which also refreshes boosts) and boost recovery run in the server process.

<!-- commands:begin (made by crates/server/tests/docs.rs; do not edit by hand) -->
### Commands

All are `POST /api/cmd/{name}`. Arguments are the JSON object's keys (`camelCase` or `snake_case`); a type written `Option<T>` may be left out. Types are the Rust types of the app core (`crates/app`, `crates/engine`, `crates/instagram`); they serialize exactly as the desktop app's commands do.

| Command | Arguments | Returns |
|---|---|---|
| `about` | none | `About` |
| `add_api_provider` | `preset`: `String`, `model`: `Option<String>`, `key`: `String` | `()` |
| `api_presets` | none | `Vec<&'static ApiPreset>` |
| `app_info` | none | `AppInfo` |
| `cancel_job` | `id`: `i64` | `bool` |
| `chat_apply_to_all` | `key`: `String`, `clip`: `String`, `turn`: `u32` | `()` |
| `chat_close` | `key`: `String`, `clip`: `String` | `()` |
| `chat_models` | none | `Vec<ChatModel>` |
| `chat_open` | `key`: `String`, `clip`: `String` | `ChatView` |
| `chat_redo` | `key`: `String`, `clip`: `String` | `()` |
| `chat_send` | `key`: `String`, `clip`: `String`, `text`: `String` | `()` |
| `chat_set_model` | `model`: `String` | `Settings` |
| `chat_status` | none | `Availability` |
| `chat_stop` | `key`: `String`, `clip`: `String` | `()` |
| `chat_undo` | `key`: `String`, `clip`: `String` | `()` |
| `chat_undo_on_all` | `key`: `String`, `clip`: `String`, `turn`: `u32` | `()` |
| `check_thinking` | `live`: `bool` | `Thinking` |
| `choices` | none | `Choices` |
| `clear_my_style` | none | `()` |
| `clear_stats` | none | `()` |
| `current_job` | none | `Option<JobView>` |
| `delete_old_videos` | `days`: `u32` | `Freed` |
| `delete_video` | `key`: `String` | `Freed` |
| `download_model` | `id`: `String` | `()` |
| `estimate_job` | `options`: `FindOptions` | `Estimate` |
| `export_clips` | `key`: `String`, `ids`: `Vec<String>`, `size`: `String` | `JobView` |
| `export_place` | `key`: `String` | `ExportPlace` |
| `find_clips` | `options`: `FindOptions` | `JobView` |
| `free_up_video` | `key`: `String` | `Freed` |
| `get_job` | `id`: `i64` | `Option<JobView>` |
| `get_settings` | none | `Settings` |
| `guess_type` | `input`: `String` | `String` |
| `health_check` | none | `Health` |
| `instagram_boost_ad_accounts` | none | `Vec<AdAccount>` |
| `instagram_boost_choose_account` | `id`: `String` | `BoostStatus` |
| `instagram_boost_pause` | `id`: `String` | `Boost` |
| `instagram_boost_picks` | none | `BoostPicks` |
| `instagram_boost_refresh` | none | `Vec<Boost>` |
| `instagram_boost_resume` | `id`: `String` | `Boost` |
| `instagram_boost_set_cap` | `max`: `u32` | `BoostStatus` |
| `instagram_boost_set_up` | none | `BoostSetup` |
| `instagram_boost_start` | `request`: `BoostRequest` | `Boost` |
| `instagram_boost_status` | none | `BoostStatus` |
| `instagram_boost_stop` | `id`: `String` | `Boost` |
| `instagram_boosts` | none | `Vec<Boost>` |
| `instagram_cancel_connect` | none | `bool` |
| `instagram_check_accounts` | none | `Vec<Account>` |
| `instagram_connect` | none | `InstagramStatus` |
| `instagram_lessons` | none | `Lessons` |
| `instagram_post` | `request`: `PostRequest` | `Vec<Post>` |
| `instagram_posts` | `videoKey`: `Option<String>` | `Vec<Post>` |
| `instagram_refresh_stats` | none | `RefreshedStats` |
| `instagram_remove_account` | `id`: `String` | `InstagramStatus` |
| `instagram_remove_post` | `id`: `String` | `bool` |
| `instagram_retry` | `id`: `String` | `Post` |
| `instagram_save_app` | `appId`: `String`, `appSecret`: `String` | `InstagramStatus` |
| `instagram_stats` | none | `Vec<PostStats>` |
| `instagram_status` | none | `InstagramStatus` |
| `job_line` | none | `Vec<JobView>` |
| `library` | none | `Vec<LocalModel>` |
| `licences` | none | `Licences` |
| `list_clips` | none | `Vec<ClipListing>` |
| `list_videos` | none | `Vec<VideoSummary>` |
| `log_from_window` | `level`: `String`, `source`: `String`, `message`: `String` | `()` |
| `make_cover` | `key`: `String`, `clip`: `String` | `PathBuf` |
| `music_folder_status` | none | `FolderStatus` |
| `my_style` | none | `Option<StyleChoice>` |
| `open_video` | `key`: `String` | `Results` |
| `pause_download` | `id`: `String` | `bool` |
| `recent_logs` | none | `String` |
| `remove_ai_key` | `service`: `String` | `bool` |
| `remove_model` | `id`: `String` | `bool` |
| `remove_speech_key` | `service`: `String` | `bool` |
| `render_preview` | `key`: `String`, `clip`: `String`, `size`: `Option<u32>` | `Preview` |
| `restyle` | `key`: `String`, `options`: `Restyle` | `JobView` |
| `run_details` | `key`: `String` | `Vec<String>` |
| `save_ai_key` | `service`: `String`, `key`: `String` | `()` |
| `save_my_style` | `choice`: `StyleChoice` | `StyleChoice` |
| `save_settings` | `settings`: `Settings` | `Settings` |
| `save_speech_key` | `service`: `String`, `key`: `String` | `()` |
| `send_report` | `note`: `String` | `Sent` |
| `set_camera` | `key`: `String`, `rect`: `Option<Rect>` | `JobView` |
| `set_ticks` | `key`: `String`, `ids`: `Vec<String>` | `()` |
| `show_more` | `key`: `String` | `JobView` |
| `speech_sources` | none | `Vec<Source>` |
| `stats_text` | none | `String` |
| `storage_usage` | none | `Usage` |
| `studio_frame` | `key`: `String`, `clip`: `String`, `at`: `f64` | `Frame` |
| `studio_look` | `key`: `String`, `clip`: `String`, `keys`: `Option<Vec<String>>` | `Look` |
| `studio_picture` | `key`: `String`, `clip`: `String` | `PictureFound` |
| `studio_preview_copy` | `key`: `String`, `clip`: `String` | `Picture` |
| `style_blocked` | `choice`: `StyleChoice`, `kind`: `String` | `Vec<Blocked>` |
| `style_catalog` | `kind`: `Option<String>` | `Served<'static>` |
| `this_mac` | none | `ThisMac` |
| `transcript_text` | `key`: `String` | `String` |
| `usage_report` | none | `UsageReport` |

### Not available in the web app

These answer `501` with the problem "This is not available in the web app." (11 commands).

| Command | Why |
|---|---|
| `allow_picture` | lets the desktop window open one picture file; the web app serves pictures from its own folders (upload one with `/api/upload`) |
| `check_for_update` | the desktop app's own updater |
| `copy_text` | the Mac's clipboard; the browser has its own (`navigator.clipboard`) |
| `install_update` | the desktop app's own updater |
| `open_logs_folder` | opens Finder; use `recent_logs` or `send_report` |
| `open_sign_in` | opens Terminal on the Mac; sign in to the thinking model on the machine the server runs on |
| `open_url` | opens the Mac's browser; the browser opens links itself |
| `save_cover` | writes to a path chosen in a native save dialog; use `make_cover` and download the picture from `/api/file?...&download=1` |
| `show_in_finder` | opens Finder |
| `ui_probe_report` | the desktop window's test probe |
| `update_status` | the desktop app's own updater |
<!-- commands:end -->
