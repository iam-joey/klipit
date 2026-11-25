# Music beds

Every track here was synthesised by `sounds/make_music.py` (drums, bass, bells, pads and piano made from sine waves,
noise and filters). No recordings, samples, loops or songs from anyone else are in it, so there is nothing to credit.

Licence of all nine tracks: CC0 1.0 (public domain dedication, https://creativecommons.org/publicdomain/zero/1.0/).
Source: this repository, `sounds/make_music.py`. The list the app reads is `tracks.json` (title, family, the moods it fits, tempo, licence, source).

They are stand-ins for testing the mixing, ducking and beat finding, in the families the reel study found
(slowed/phonk/funk, hip-hop, pop/dance, piano/strings, cinematic). Third-party free tracks were looked at and left out: the
CC0 ones on OpenGameArt are home-made loops whose YouTube/Instagram copyright claims are reported by users, which a reel
maker cannot risk. Any track added later must be redistributable, with its licence and link written in `tracks.json`.

## Moods

Each track says which moods of a clip it fits (`moods` in `tracks.json`: hype, inspiring, emotional, serious, chill, funny); the
picker tags each clip with one, and the clip's music is chosen from the tracks that fit it (see `crates/engine/src/music/select.rs`).
Two beds were added to cover every mood with at least two tracks: `dark-drone` (serious) and `bouncy-pluck` (funny). The coverage is
thin (two or three tracks a mood, all synthesised), so a clip's choice repeats quickly; a larger licensed or CC0 library is a later task.

## Songs the study found (suggested_songs.json)

`suggested_songs.json` lists, for each style recipe, the songs most used on its reels in the study, with how many reels use
each and how loud the music sat against the voice. It is names only (song and artist): no audio is here or in the app.

## Songs for the clip's music card (songs.json)

`songs.json` is the catalog the music card draws from: for each song its title and artist as Instagram names them (the study's song
identification), the moods it fits, how many of the study's reels use it, where its drop is (seconds from the start of the song) and
whether the copy it was measured on is the very version the reels use (`exact`). Names and numbers only: no audio is here or in the
app. An export is made "with song" (the clip's track mixed under the voice; in the shipped app that is a CC0 bed here or a sound file the person
picked themselves) or "clean" (the voice alone), and either way the card names the song the person adds in Instagram's own music picker,
under Instagram's licence.
Built by `research/music-songs/build_songs.py` from the private test library's drops (`cargo run --example song_drops`).
A song with a track of the same id in the library (the private test library in a development build) is played by the preview;
otherwise the preview plays a shipped CC0 bed of the mood.

## Private test library (not part of the repository or the app)

For listening to samples that sound like the real reels there is a folder of the study's commercial songs outside this
repository (`~/clipkit-research/music-test`, licence "private test only"). A development build reads it only when
`CLIPKIT_MUSIC_TEST` names it; a release build ignores the variable; `.gitignore` excludes `music-test/`; and
`apps/desktop/scripts/check-bundle.mjs` fails an app that holds such a track. Never copy those files here.
