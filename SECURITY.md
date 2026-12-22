# Security policy

## Reporting a problem

Please do not open a public issue for a security problem.

Report it privately with GitHub's "Report a vulnerability" button on the repository's **Security** tab (private vulnerability reporting). Say what you found, how to reproduce it, and what you think it could do. If you cannot use GitHub, open an issue that says only "I have a security report, how can I send it privately?" and leave out the details.

We will answer within a few days, tell you what we plan to do, and credit you in the fix if you like.

## What is in scope

- The Clipkit engine, the desktop app, the (upcoming) web server, and the build and release scripts in this repository.
- Anything that lets a video, a link, a transcript, a model reply or a downloaded file run code, read files it should not, reach the network where it should not, or leak a key.

## What is not

- Problems in other programs Clipkit runs (FFmpeg, yt-dlp, whisper.cpp, Node.js). Please report those to their own projects. If Clipkit makes the problem worse, tell us.
- Problems that need an attacker to already control your computer or your account.

## Keys and your data

Clipkit has no server of its own. Keys you give it (Deepgram, Meta/Instagram) are kept in the macOS Keychain on the Mac app, and are not written to logs (the logs are scrubbed of tokens and keys). Videos and clips stay on your computer unless you choose to post them. An earlier internal review is in [docs/SECURITY-REVIEW.md](docs/SECURITY-REVIEW.md).

## Supported versions

Clipkit has not had a stable release yet. Fixes go to the latest version on the main branch.
