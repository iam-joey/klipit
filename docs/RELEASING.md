# Releasing the Mac app

What there is, what the founder has to buy or set up, and the exact steps to put a version in people's hands.
Everything here is built and tested **except** what needs an Apple account (marked **untested**).

## What a build makes

`cd apps/desktop && npm run tauri:build` (about two minutes when nothing changed; it fetches, signs and builds everything):

| File (in `work/app`) | What it is |
|---|---|
| `Clipkit.dmg` | The installer: a window with the app and an Applications shortcut. This is what people download. |
| `Clipkit.app`, `Clipkit.zip` | The app, and a zip of it for copying to another Mac. |
| `update/Clipkit.app.tar.gz` and `.sig` | What the automatic updater downloads, and its signature. |
| `update/latest.json` | The update feed: the newest version and where its archive is. |

The file names follow the product name in `app.json` (the name is not final).

Signing is ad hoc until a Developer ID is in the environment (see below). Ad hoc runs on every Apple-silicon Mac, but
the first open takes the extra steps on the download page (`site/download/index.html`).

## What the founder has to set up

### 1. An Apple Developer account (US$99 a year): needed to remove the "unidentified developer" step

Without it the app still works; every new person does the "Open Anyway" steps once. With it, the .dmg opens like any
other Mac app, with no warning.

1. Enrol at <https://developer.apple.com/programs/enroll/> (an individual account needs only an Apple ID and a card;
   a company account also needs a D-U-N-S number and takes longer). Approval can take a day or two.
2. Make the certificate **Developer ID Application**: Xcode → Settings → Accounts → (the team) → Manage Certificates →
   **+** → *Developer ID Application*. (Or at developer.apple.com → Certificates, IDs & Profiles → **+**, and install the
   downloaded certificate by double-clicking it.) It lands in the Mac's login Keychain; build on that Mac.
3. Find the identity's exact name, which is the signing setting:
   `security find-identity -v -p codesigning` shows a line like
   `"Developer ID Application: Your Name (ABCDE12345)"`. The 10 characters in brackets are the **Team ID**.
4. Let the build talk to Apple's notary service. Either:
   - an **app-specific password**: <https://account.apple.com> → Sign-In and Security → App-Specific Passwords → make one
     named "notarise"; or
   - an **App Store Connect API key** (better for a build server): App Store Connect → Users and Access → Integrations →
     Keys → generate one with the *Developer* role; keep the `.p8` file, the key ID and the issuer ID.
5. Build with them in the environment:

   ```sh
   cd ~/clipkit/apps/desktop
   export APPLE_SIGNING_IDENTITY="Developer ID Application: Your Name (ABCDE12345)"
   export APPLE_ID="you@example.com"  APPLE_PASSWORD="abcd-efgh-ijkl-mnop"  APPLE_TEAM_ID="ABCDE12345"
   #   or:  APPLE_API_ISSUER=...  APPLE_API_KEY=<key id>  APPLE_API_KEY_PATH=/path/AuthKey_XXXX.p8
   npm run tauri:build
   ```

   With only some of the notarisation settings the build stops and says which are missing. With a signing identity and no
   notarisation settings it signs but skips Apple's notary service (fine for trying it; people would still get a warning).

What the build then does (**untested: no certificate tonight**): signs every program inside the app, inside out, with the
hardened runtime and Apple's secure timestamp (`scripts/sign-tools.mjs`); Tauri signs and notarises the app and staples the
ticket; the installer is made from that app, signed, notarised and stapled; the app, the .dmg and the stapled ticket are
checked with `codesign`, `stapler validate` and `spctl`. The hardened runtime part **was** tried tonight with an ad hoc
signature (`node scripts/build-app.mjs --hardened`, or `node scripts/sign-tools.mjs --hardened`): every program and the
captions run under it, and Node and yt-dlp do not run without the entitlements in `scripts/entitlements-tools.plist`
(`allow-jit`, `allow-unsigned-executable-memory`, `disable-library-validation`; the app's own are in
`src-tauri/entitlements.plist`). If Apple's notary rejects something, `xcrun notarytool log <id> --keychain-profile ...`
names the file; the likely cause is a program inside the app that is not signed, and `signables()` in
`scripts/sign-tools.mjs` is the list to add it to. yt-dlp is a folder (`tools/yt-dlp`: the program and about a hundred libraries
in `_internal`); `signables()` finds every Mach-O file in it by its first bytes (not by its name), signs the libraries before the
program, and `fetch-tools` has already taken out what is not needed (an unused copy of Python in a framework folder, and the Intel
half of every file). The **hardened-runtime run of the whole folder was tried with an ad hoc signature** (`node scripts/sign-tools.mjs
--hardened`): the program starts and downloads. The real-certificate path is as untested as for the other programs.

Check the result: `spctl -a -vvv -t install work/app/Clipkit.dmg` should say *accepted, source=Notarized Developer ID*, and
`xcrun stapler validate work/app/Clipkit.dmg` *The validate action worked!*

### 2. The updater key (already made; **back it up**)

Made tonight and kept outside the repository: `~/.clipkit-secrets/updater.key` (private, no password) and
`updater.key.pub` (its public half, which is in `src-tauri/tauri.conf.json`). It signs every update archive; the app
refuses any update not signed by it. **If the private key is lost, installed apps can never be updated automatically**
(people would have to download a new version by hand), and if someone else gets it they can push an update to everyone.
Copy it to a password manager now. To build on another Mac, copy the file there, or point
`TAURI_SIGNING_PRIVATE_KEY_PATH` at it (a password goes in `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`). The key is separate
from Apple's: updates need it with or without a Developer ID.

### 3. Where the files are published: **a decision**

The app looks for updates at `https://github.com/iam-joey/klipit/releases/latest/download/latest.json` (`plugins.updater.endpoints`
in `src-tauri/tauri.conf.json`), and the download page links to the release's `Clipkit.dmg`. **`iam-joey/klipit` is a
private repository, and nobody can download the files of a private repository's releases without a GitHub login**, so
neither the button nor the updater would work for anyone else. Pick one:

- make the repository public (the licences page and `THIRD_PARTY_NOTICES` already say where each bundled program's source
  is, which the GPL asks for), or
- make a separate **public** repository only for releases (e.g. `iam-joey/clipkit-releases`) and change `website` in
  `app.json` and `plugins.updater.endpoints` in `tauri.conf.json` to it, or
- put the files on any web host (Cloudflare R2, S3 and so on) and point the same two settings at it.

## Publishing a version (nothing is published automatically)

1. Choose the version number, `x.y.z`, and set it in three places: `apps/desktop/src-tauri/tauri.conf.json` (`version`, the
   one the app and the updater use), `apps/desktop/src-tauri/Cargo.toml` and `apps/desktop/package.json`.
2. `npm run tauri:build` (signed and notarised as above).
3. Try it: open `work/app/Clipkit.dmg`, drag the app out, open it.
4. Publish. With GitHub, from the repository:

   ```sh
   gh release create v0.1.0 work/app/Clipkit.dmg work/app/update/Clipkit.app.tar.gz work/app/update/latest.json \
     --title "Clipkit 0.1.0" --notes "What is new in this version."
   ```

   `latest.json` must be on the **latest** release (`/releases/latest/download/` points to the newest release that is not a
   pre-release) and its `url` must be the archive's address on that release: the build writes it that way from
   `app.json`'s `website` and the version. Running apps pick up the new version within hours of opening or on
   *Settings → About → Check for updates*.
5. Update the download page's link/version if the host changed (`site/download/index.html`, the `APP` line at the end).

To check an update path without publishing: `node scripts/test-update.mjs` builds 0.1.0 and 0.1.1, serves the update from
this Mac and watches 0.1.0 update itself and restart. `node scripts/clean-mac-test.mjs` installs from the .dmg into a
bare environment and makes one video into clips.

## Morning steps (things only a person at the Mac can do)

1. **Open the .dmg** (`work/app/Clipkit.dmg`) in Finder and look at its window: the app on the left, an arrow, the
   Applications shortcut on the right. (Its layout was checked in the file, not on screen: the build ran unattended.)
2. **A real new Mac user account**: System Settings → Users & Groups → Add User (a standard account), switch to it,
   download or copy the .dmg there, install, open (the "Open Anyway" steps), install Claude Code in that account and run a
   video. The scripted clean-Mac test is close, but only a real account proves there is nothing in the way of the user's
   own folders and the first-open dialogs.
3. **First open of a real download**: put the .dmg somewhere it can be downloaded (an AirDrop or a browser download on another
   Mac adds the "quarantine" mark that triggers Gatekeeper; copying with Terminal does not) and follow the download page's
   steps with a screen recording; replace the placeholder pictures in `site/download/index.html` with real screenshots.
4. Decide about the Apple account (above), the repository/host for releases, and Intel (below); then publish.

## Decisions left open

- **Apple Developer account** (US$99 a year): the build is ready for it, nothing else changes.
- **Where releases live**: see 3 above.
- **Intel Macs**: everything is Apple silicon (arm64) only: the Node, ffmpeg, whisper-cli (built with Metal) and yt-dlp in
  `scripts/tools.json` are the arm64 ones, and the app is built for arm64. An Intel Mac gets the "this app is not
  supported" message. Supporting them means the x86_64 builds of all four, a universal app (or a second .dmg) and a second
  entry in `latest.json` (`darwin-x86_64`); the speech model would run slowly on the CPU. Not planned until someone asks.
- **Mac App Store**: not part of this. It needs the sandbox, a different certificate (Apple Distribution) and a build
  without the updater and without GPL ffmpeg (the LGPL/VideoToolbox build); decide after the website release.
- **The product's name** (`app.json`): changing it changes the file names, bundle identifier and data folder; do it before
  the first public release, since the updater and people's data folders follow the bundle identifier.
