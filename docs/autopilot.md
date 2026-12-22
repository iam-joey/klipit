# Clipkit Autopilot

A small helper that lives on the Mac mini. You send a video link to a Telegram bot, it makes the clips, sends them back to you, and the ones you approve are posted to your Instagram pages, now or at a time you choose.

It is for one person only. It is **not** part of the Mac app: it is its own program (`clipkit-autopilot`), with its own folder, so it never touches the app's library.

## What you need

- The Mac mini, switched on (and not asleep) at the times you want things posted. Instagram has no "post later" for apps, so the helper posts at the moment you chose.
- Claude Code signed in on that Mac (run `claude` once). The same Claude Code the app uses.
- The Clipkit app installed in Applications (the helper borrows its video tools), and your Deepgram key saved (the app's Settings, or `clipkit keys set deepgram`).
- A Telegram account.

## Set it up (about 15 minutes, then Instagram later)

### 1. Make the Telegram bot

1. Open Telegram and search for **@BotFather**. Open it and press **Start**.
2. Send `/newbot`.
3. It asks for a name (anything, for example *Clipkit Helper*), then a username that must end in `bot` (for example *my_clipkit_helper_bot*).
4. BotFather answers with a long **token** (numbers, a colon, letters). Keep that message open.

### 2. Put the program on the Mac mini

From the repository folder:

```
cargo build --release -p clipkit-autopilot
```

The program is then `target/release/clipkit-autopilot`. (Or `cargo install --path crates/autopilot` to put it on your path.)

### 3. Give it the bot token

```
clipkit-autopilot telegram set-token
```

Paste the token when it asks. It does not show as you type, and it is saved in the Mac's Keychain (service `clipkit-autopilot`), never in a file or a log.

### 4. Tell it where your songs are (builds with the `private-music` feature only)

In a build with the `private-music` feature, the clips are made with a song inside, from your music folder:

```
clipkit-autopilot config set music_folder /Users/you/Music/my-songs
```

(Times are understood as Indian time. To change that: `clipkit-autopilot config set timezone Europe/London`.)

### 5. Check everything

```
clipkit-autopilot doctor
```

It lists what works (✓), what is only a note (!), and what must be fixed (✗), and says what to do about each. It never prints a secret.

### 6. Start it as a service

```
clipkit-autopilot install-service
```

This installs a background service for your user. It starts when you log in, starts again by itself if it ever crashes, and writes its log to `~/Library/Logs/Clipkit Autopilot`. To stop and remove it: `clipkit-autopilot uninstall-service`.

### 7. Pair your Telegram

Only one Telegram account can ever use the bot. To make it yours:

1. Open your bot in Telegram and send `/start`.
2. On the Mac mini run `clipkit-autopilot pair`. It shows an 8-letter code (it is also in the log). The code is never sent to Telegram.
3. Type that code in the chat with the bot. It says *Paired*.

Everyone else who writes to the bot is ignored without any answer.

You are now in **practice mode**: the bot makes real clips and sends them, and "posting" is only pretended (it tells you "Practice run"). This is on purpose until an Instagram page is connected.

## Connect an Instagram page

Each page must be an Instagram **Creator account linked to a Facebook Page**, and you must manage that Facebook Page. The full one-time Meta checklist (making the free developer app and what to tick) is in `docs/research/instagram-autopilot.md`, section 3. In short:

1. At developers.facebook.com make an app (type Business, "Manage messaging & content on Instagram"), and in it choose **API setup with Facebook login**.
2. In the app's **Settings → Basic** copy the **App ID** and the **App Secret** (press Show).
3. Open **Tools → Graph API Explorer**, choose your app, press **Get User Access Token**, tick `instagram_basic`, `instagram_content_publish`, `pages_show_list`, `pages_read_engagement`, and generate. Copy the token. It is only good for an hour or two; the helper turns it into a lasting login for each page.
4. On the Mac mini:

   ```
   clipkit-autopilot accounts add
   ```

   Choose 1. It asks for the App ID, the App Secret, and the token (the secrets do not show as you type), looks up your Facebook Pages and the Instagram accounts linked to them, and lets you name each (for example *Podcast Page*) and say whether it is for `podcast` or `gaming` clips. Do it once per page (it offers to continue with the next from the same list).

   (Choice 2 is for when you already have a page's own token and its Instagram account number.)

5. Restart the service so it knows the new page: `clipkit-autopilot install-service`.

The page's login is kept in the Keychain (service `clipkit-autopilot`, account `ig-<page name>`). `clipkit-autopilot accounts list` shows what is set up; `clipkit-autopilot accounts remove "Podcast Page"` forgets a page. The helper looks at every page's login once a day and tells you in Telegram if one stopped working (then run `accounts add` again).

Only Meta's official way is used. No Instagram password is ever asked for or kept.

## Using it

**Send a link.** Paste a YouTube or Twitch link into the chat. You can add words: `gaming`, `podcast`, `hindi`, `shorts only`, `long`, `5 clips`, or the name of a page. The bot answers with what it understood and buttons to change the **kind** (Podcast / Gaming), the **length** (Short / Long / Both) and the **page** to post to. Press **Start**. You can send several links; they wait their turn.

**Watch it work.** One message changes as it goes (downloading, writing down what is said, choosing moments, making clip 2 of 5). **Stop** cancels.

**Approve the clips.** Each clip arrives as a video, then a card with its title, score and label, and the Instagram caption. Under it:

- **Post now**: posted within a few seconds.
- **Schedule**: pick *In 1 hour*, *Today 6 pm*, *Today 9 pm*, *Tomorrow 9 am*, or press **Type a time** and write it in your own words: `tomorrow 7:30pm`, `27 Nov 18:00`, `in 3 hours`, `saturday 8pm`. The bot repeats the exact day and time back to you. Or press **Approve, time later** to decide the time after.
- **Skip**.
- **Change page** (only when you have more than one page) and **Edit caption** (your next message becomes the caption).

**Spread the approved clips.** After approving several, send `/approved` and press *Every 2 / 3 / 6 / 24 hours* (the first goes now), or type: `post all approved every 3 hours starting tomorrow 9am`.

**Commands:** `/queue` (what is waiting, with a Cancel button each), `/accounts`, `/status`, `/approved`, `/cancel`, `/help`.

**What if the Mac was off or asleep?** When it wakes, a post that is less than 2 hours late is posted. A later one is not posted by itself: the bot asks *Post it now, or skip it?* (Change the 2 hours with `clipkit-autopilot config set late_hours 4`.)

**If a post fails.** Temporary trouble (Instagram busy, no internet) is retried after 1 minute, 5 minutes, 15 minutes, 1 hour, then 2 hours, up to 6 tries; you are told once at the first failure and again at the end. Anything that will not get better (a refused video, a page Instagram has restricted, a login that stopped) is explained in plain words with **Try again** and **Skip** buttons. If Instagram's answer to "publish" is ever lost, the bot does not guess: it asks whether the clip is on the page. A clip is never posted twice to the same page.

## Where things are

| What | Where |
| --- | --- |
| Its own folder (memory, clips, settings) | `~/Library/Application Support/Clipkit Autopilot` |
| Log (secrets removed) | `~/Library/Logs/Clipkit Autopilot` |
| The service file | `~/Library/LaunchAgents/com.clipkit.autopilot.plist` |
| Bot token and page logins | Keychain, service `clipkit-autopilot` |

To keep the Mac mini awake: System Settings → Energy → turn on "Prevent automatic sleeping when the display is off".

## What is not verified yet

These need your real Instagram pages to test, and are listed in the research file too:

- Whether a Reel posted by an app in Meta's *Development mode* is visible to everyone (test: post one practice Reel and look at it from a phone not logged in to Instagram; if it is hidden, switch the Meta app to *Live*).
- Whether Meta accepts the upload straight from the Mac for your app (the "resumable upload"). If it refuses, `doctor` and the failure message will say so.
- Instagram's cover image: a cover can only be set from a public web address, so the helper lets Instagram use the video's own first frame.
- Meta changes its rules and names often; the Graph API version is in `clipkit-autopilot config show` (`graph_version`).
