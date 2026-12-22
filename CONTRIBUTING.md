# Contributing to Clipkit

Thanks for wanting to help. Clipkit is early software, so small, focused changes are the easiest to review and merge.

## Before you start

- For anything bigger than a bug fix, open an issue first and say what you want to do. It saves you building something we cannot merge.
- Look through the open issues. Ones marked "good first issue" are a gentle start.
- By contributing you agree that your work is released under the project's licence, the [AGPL-3.0](LICENSE) (version 3 or any later version). You keep your copyright.

## Setting up

You need Rust (stable), a recent Node.js, and, for the Mac app, macOS on Apple silicon with the Xcode command line tools. See the README for the commands.

```sh
cargo test --workspace                       # the engine and the Rust crates
cd packages/captions && npm install && npm test
cd apps/desktop && npm install && npx tsc --noEmit && npx vitest run
```

Tests do not need an internet connection, an API key or a real video. Please keep it that way: a test that needs one should be marked `#[ignore]` and say why.

## Making a change

1. Fork the repository and make a branch.
2. Keep the change small and on one topic. Do not reformat files you are not otherwise changing.
3. Add or update a test when you fix a bug or add behaviour.
4. Run the checks above and make sure they pass.
5. Open a pull request. Say what changed and why, and how you tried it. A screenshot helps for anything on screen.

## Style

- Rust: `cargo fmt` is not enforced yet; follow the style of the file you are in. Errors the user can see use the `Problem` type with a plain sentence and a fix.
- TypeScript: strict mode, no `any`. Follow the file you are in.
- Words on screen are plain and short. Say what happened and what to do next.

## Things we will not merge

- Code that sends a user's video, transcript or keys anywhere the user did not choose.
- Audio, fonts, pictures or models without a licence we can redistribute. If you add an asset, add its source and licence to `docs/oss/third-party.md`.
- Anything copied from a project whose licence is not compatible with the AGPL-3.0.

## The `private-music` feature

You may see `#[cfg(feature = "private-music")]` and `VITE_CLIPKIT_MUSIC` in the code. That is a feature that is off in every public build and that we do not accept changes to or documentation for. Leave it as it is.

## Reporting bugs

Open an issue with what you did, what you expected, what happened, your operating system and the Clipkit version. If a log helps, remove anything private from it first. For security problems, do not open a public issue: see [SECURITY.md](SECURITY.md).
