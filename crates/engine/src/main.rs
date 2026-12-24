use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use clap::{Parser, Subcommand};
use clipkit_engine::captions;
use clipkit_engine::clips;
use clipkit_engine::cover;
use clipkit_engine::effects;
use clipkit_engine::export::{self, batch, Cancel, Size};
use clipkit_engine::intake;
use clipkit_engine::layouts;
use clipkit_engine::make;
use clipkit_engine::model::{self, AskOptions, ProviderStatus};
use clipkit_engine::moments;
#[cfg(feature = "private-music")]
use clipkit_engine::music;
use clipkit_engine::paths;
use clipkit_engine::picks::{self, Category, LengthKind};
use clipkit_engine::post;
use clipkit_engine::preview;
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::recipes;
use clipkit_engine::sounds;
use clipkit_engine::speech::sources::{self, Kind};
use clipkit_engine::speech::{self, models, services};

#[derive(Parser)]
#[command(
    name = "clipkit",
    version,
    about = "Turns a long video into scored, captioned vertical clips."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Check which models are installed and signed in.
    Doctor {
        /// Print the result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Save a report to send to the team (logs, settings, recent jobs: no keys, no video words) on the Desktop.
    Report {
        /// What went wrong, in your words.
        #[arg(long, default_value = "")]
        note: String,
        /// Write the zip here instead of delivering it to the Desktop.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Bring a video in from a link or a file: its details and its sound.
    Fetch {
        /// A video link, or the path of a video file.
        input: String,
        /// Also fetch the picture for these ranges, in source seconds: 61.4-90.2,99.8-134
        #[arg(long)]
        sections: Option<String>,
        /// The tallest picture to download for those ranges.
        #[arg(long, default_value_t = 1080)]
        quality: u32,
    },
    /// Write down every word said in a video, with the time it is said.
    Transcribe {
        /// A video link, or the path of a video file.
        input: String,
        /// Which speech model or cloud service to use, by the name `clipkit models`
        /// shows; a cloud service with a saved key, else a downloaded model, when not given.
        #[arg(long)]
        model: Option<String>,
        /// The spoken language as a two-letter code, such as en or hi; detected when not given.
        #[arg(long)]
        language: Option<String>,
        /// Use the site's own captions instead of a speech model: ready in
        /// seconds, but only good enough for picking clips.
        #[arg(long)]
        quick: bool,
    },
    /// Find the moments of a video worth reading closely, from its sound and its transcript.
    Moments {
        /// A video link, or the path of a video file, with its transcript already made.
        input: String,
        /// The kind of video, which picks the word list: podcast or gaming.
        #[arg(long = "type")]
        content_type: Option<String>,
    },
    /// Find what happens inside each clip, for the effects and edits that follow: who talks, faces that smile or are surprised, laughs, loud parts, stressed words and dead air (after clips; the faces come from the layouts' scan, made now if it is not there).
    ClipMoments {
        /// A video link, or the path of a video file, with its clip files already made.
        input: String,
        /// Only the clip whose name starts with this.
        #[arg(long)]
        clip: Option<String>,
        /// Only these kinds, separated by commas: speaker, expression, laugh, loud, emphasis, dead_air.
        #[arg(long, value_delimiter = ',')]
        kind: Vec<String>,
        /// The kind of video: podcast or gaming; the one its picks were made for when not given.
        #[arg(long = "type")]
        content_type: Option<String>,
        /// The tallest picture the scan reads from the downloaded clip parts.
        #[arg(long, default_value_t = 1080)]
        quality: u32,
    },
    /// Pick, score and title the best clips of a video, with your own language model.
    Pick {
        /// A video link, or the path of a video file, with its transcript already made.
        input: String,
        /// What to look for, in your own words: "only the funny parts".
        #[arg(long)]
        instruction: Option<String>,
        /// Only these categories, separated by commas: funny, freakout, fail, discovery, first_reaction, hot_take.
        #[arg(long, value_delimiter = ',')]
        categories: Vec<String>,
        /// Which clips to look for: short (15-25 s), long (35-60 s) or both (the default); or a range in seconds such as 20-60.
        #[arg(long)]
        length: Option<String>,
        /// How many clips; about one for every five minutes of video, and at least five, when not given.
        #[arg(long)]
        count: Option<usize>,
        /// Look only at the video from this time on, in seconds or as 1:30 or 1:02:05.
        #[arg(long)]
        from: Option<String>,
        /// Look only at the video up to this time.
        #[arg(long)]
        to: Option<String>,
        /// The kind of video: podcast or gaming; worked out from the video when not given.
        #[arg(long = "type")]
        content_type: Option<String>,
    },
    /// Make a clip file for each of the best saved picks of a video, with its long pauses and fillers cut.
    Clips {
        /// A video link, or the path of a video file, with its transcript and picks already made.
        input: String,
    },
    /// Decide how each clip fills the vertical frame: crops, safe zones for the title and captions, and zooms.
    Layouts {
        /// A video link, or the path of a video file, with its clip files already made.
        input: String,
        /// Use this layout for every clip, instead of choosing one: speaker_focus, band_on_black, facecam_above_gameplay, full_frame_on_blur or full_frame_on_dark.
        #[arg(long)]
        layout: Option<String>,
        /// The kind of video: podcast or gaming; the one its picks were made for when not given.
        #[arg(long = "type")]
        content_type: Option<String>,
        /// The tallest picture to download for the parts the clips use.
        #[arg(long, default_value_t = 1080)]
        quality: u32,
        /// Only the clip whose name starts with this.
        #[arg(long)]
        clip: Option<String>,
    },
    /// Draw each clip's captions and hook title as transparent pictures with the times they change (after layouts).
    Captions {
        /// A video link, or the path of a video file, with its clip files already planned by `layouts`.
        input: String,
        /// Draw every clip in this style instead of the one its file names: speaker_colour, plain, bold, minimal or glow.
        #[arg(long)]
        style: Option<String>,
        /// The kind of video: podcast or gaming; the one its picks were made for when not given.
        #[arg(long = "type")]
        content_type: Option<String>,
        /// Frames per second of the video the text goes over.
        #[arg(long)]
        fps: Option<u32>,
        /// Only the clip whose name starts with this.
        #[arg(long)]
        clip: Option<String>,
    },
    /// Plan each clip's sound effects into its clip file (after clips), turn them on or off, and write the sound track of each clip for listening.
    Sounds {
        /// A video link, or the path of a video file, with its clip files already made.
        input: String,
        /// Only the clip whose name starts with this.
        #[arg(long)]
        clip: Option<String>,
        /// Turn the sounds on for the export. They are off until you do, because the levels need listening to.
        #[arg(long, conflicts_with = "off")]
        on: bool,
        /// Turn the sounds off for the export.
        #[arg(long)]
        off: bool,
        /// One volume for all the sounds of the clip: 1 is as the library labels them, 0 to 2.
        #[arg(long)]
        volume: Option<f64>,
        /// Add one sound to a clip (with --clip), such as boom@12.5: its name and the second of the clip it plays at.
        #[arg(long, requires = "clip")]
        add: Option<String>,
        /// Take away the sound with this number from a clip (with --clip), as the list shows it.
        #[arg(long, requires = "clip")]
        remove: Option<usize>,
        /// Write each clip's sound track, with its sounds, into this folder to listen to.
        #[arg(long)]
        mix: Option<PathBuf>,
        /// With --mix: write the voice alone, as the export is with the sounds off.
        #[arg(long, requires = "mix")]
        plain: bool,
        /// With --mix: write .wav files instead of .m4a.
        #[arg(long, requires = "mix")]
        wav: bool,
    },
    /// Put effects on a clip (zoom, push_in, shake, flash, whip, emphasis, sticker, progress_bar, look), cut a stretch out of it, take effects off or undo (after clips; captions are drawn again when an effect changes them). Effects are off until you add one. Times are seconds into the clip.
    Effects {
        /// A video link, the path of a video file, or the path of the video's work folder, with its clip files already made.
        input: String,
        /// The clip, as the start of its name (`all` for every clip, for list and clear).
        clip: String,
        /// The times are seconds of the source video, as the clip file keeps them, not seconds into the clip.
        #[arg(long, global = true)]
        source: bool,
        /// Do not draw the caption pictures again after an edit that changes them: for editing with `clipkit preview`, which draws what it
        /// needs. Make the videos with `clipkit make` or the app, which draw them first.
        #[arg(long, global = true)]
        lazy_captions: bool,
        #[command(subcommand)]
        action: EffectsAction,
    },
    /// Put a music bed under a clip (set), take it off (clear), or see the clip's music and the library (list). Songs come from your music folder (the music_folder setting in settings.json); with none set there is no music. The bed sits under the voice and is pulled down by it. A final export has it, or is the voice alone with the song to add in Instagram on the clip's card (see list).
    #[cfg(feature = "private-music")]
    Music {
        /// The path of the video's work folder, with its clip files already made.
        input: String,
        /// The clip, as the start of its name (`all` for every clip, for list and clear).
        clip: String,
        #[command(subcommand)]
        action: MusicAction,
    },
    /// Apply a style preset to a clip in one go (podcast_punch, title_bar_podcast, dark_one_word): its layout, caption mode and place, title bar, look, opening, end card and effects. It is one edit of the clip file, so `clipkit effects ... undo` takes it back (after clips and layouts; captions are drawn again).
    Style {
        /// A video link, the path of a video file, or the path of the video's work folder, with its clip files already made.
        input: String,
        /// The clip, as the start of its name (`all` for every clip).
        clip: String,
        /// Do not draw the usual caption pictures again (for editing with `clipkit preview`, which draws what it needs).
        #[arg(long, global = true)]
        lazy_captions: bool,
        #[command(subcommand)]
        action: StyleAction,
    },
    /// Everything, from a video link or file to finished clips: fetch, transcript, moments, pick, clips, layouts, captions, sounds, export. A run that was stopped carries on from where it left off.
    Make {
        /// A video link, or the path of a video file.
        input: String,
        #[command(flatten)]
        export: ExportArgs,
        /// Turn the sounds on for the export (they are off until you do).
        #[arg(long)]
        sounds: bool,
        /// What to do about swear words: show (as said, the default), star (f*** in the captions), star_mute (starred, and silent in the sound) or star_bleep (starred, and a beep in the sound).
        #[arg(long)]
        swears: Option<String>,
        /// Which speech model or cloud service to transcribe with; the one `clipkit models` marks when not given.
        #[arg(long)]
        model: Option<String>,
        /// The spoken language as a two-letter code; detected when not given.
        #[arg(long)]
        language: Option<String>,
        /// Your own subtitles (a .srt or .vtt file) to use as the words of the video, instead of listening to it: no speech model is asked.
        #[arg(long)]
        subtitles: Option<PathBuf>,
        /// The kind of video: podcast or gaming; worked out from the video when not given.
        #[arg(long = "type")]
        content_type: Option<String>,
        /// Use this layout for every clip: speaker_focus, band_on_black, facecam_above_gameplay, full_frame_on_blur or full_frame_on_dark.
        #[arg(long)]
        layout: Option<String>,
        /// Draw every clip's captions in this style.
        #[arg(long)]
        style: Option<String>,
        /// What to look for, in your own words: "only the funny parts".
        #[arg(long)]
        instruction: Option<String>,
        /// Only these categories, separated by commas.
        #[arg(long, value_delimiter = ',')]
        categories: Vec<String>,
        /// Which clips to make: short (15-25 s), long (35-60 s) or both (the default); or a range in seconds such as 20-60.
        #[arg(long)]
        length: Option<String>,
        /// The edit style of the clips: mix (the default: short clips Podcast Punch, long ones Title-Bar Podcast), punch, title_bar or dark_one_word.
        /// Not used when --layout or --style is given.
        #[arg(long)]
        edit_style: Option<String>,
        /// How many clips.
        #[arg(long)]
        count: Option<usize>,
        /// Clip only from this time of the video on, in seconds or as 1:30 or 1:02:05 (the whole video when not given).
        #[arg(long)]
        from: Option<String>,
        /// Clip only up to this time of the video.
        #[arg(long)]
        to: Option<String>,
    },
    /// Gaming and streamer clips: find a stream's moments from its sound, its chat and its picture, one step at a time.
    Gaming {
        #[command(subcommand)]
        action: GamingAction,
    },
    /// Make the finished vertical video of each clip (1080 x 1920, or 720p or 4K with --size), best first, leaving alone any that have not changed (after captions).
    Export {
        /// A video link, or the path of a video file, with its clips already planned and their captions drawn.
        input: String,
        #[command(flatten)]
        export: ExportArgs,
    },
    /// The Instagram cover of each clip (1080 x 1920 JPG: the hook in big capitals over the speaker's face, from a sharp frame of the source video), written to the video's `covers` folder, or to --out. `export` makes them too, next to each video.
    Cover {
        /// A video link, the path of a video file, or the path of the video's work folder, with its clips planned.
        input: String,
        /// Only the clip whose name starts with this.
        #[arg(long)]
        clip: Option<String>,
        /// The folder for the covers, named after each clip's hook title; the video's `covers` folder when not given.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Writes the Instagram post caption of each clip that has none (hook line, what it says, a call to action, the credit and hashtags), in one request to your model. `export` writes each next to its video.
    Post {
        /// A video link, the path of a video file, or the path of the video's work folder, with its clips made.
        input: String,
        /// Only the clip whose name starts with this.
        #[arg(long)]
        clip: Option<String>,
        /// Write the caption again for clips that have one.
        #[arg(long)]
        force: bool,
    },
    /// A quick look at a clip as it is now: a small video made in a second or two from the clip file (after layouts), for the editing loop. Pieces that an edit did not touch are kept and joined again, so only what changed is made. `export` makes the finished video.
    Preview {
        /// A video link, the path of a video file, or the path of the video's work folder, with its clip files planned.
        input: String,
        /// The clip, as the start of its name.
        clip: String,
        /// 540 (540 x 960, the quick one), 720 or 1080.
        #[arg(long, default_value = "540")]
        size: String,
        /// Print what was made as JSON: the file, its version, what was made and how long each step took.
        #[arg(long)]
        json: bool,
    },
    /// List the speech models and cloud speech services, or download or remove a model.
    Models {
        #[command(subcommand)]
        action: Option<ModelAction>,
        /// Print the list as JSON.
        #[arg(long)]
        json: bool,
    },
    /// List the videos Clipkit keeps on this Mac with the room each takes, or delete one, free up its downloaded picture, or delete the old ones.
    Videos {
        #[command(subcommand)]
        action: Option<VideoAction>,
        /// Print the list as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Save, check or remove your own key for a cloud speech service.
    Keys {
        #[command(subcommand)]
        action: KeyAction,
    },
    /// Talk to your own Claude Code about one clip and watch it edit: say "zoom in when he laughs", "cut the pause", "undo". A spike: no app yet.
    Chat {
        /// The video's work folder (the one with video.json in it).
        folder: PathBuf,
        /// The clip, as the start of its name.
        clip: String,
        /// The model Claude Code uses, by the full id.
        #[arg(long, default_value = clipkit_engine::chat::driver::DEFAULT_MODEL)]
        model: String,
        /// How to carry on a chat that was left: auto (the program's own session when it still has it, else the saved history),
        /// session (only the program's session) or summary (always from the saved history).
        #[arg(long, default_value = "auto")]
        resume: String,
        /// Check only: give the program the wrong secret for the tool server, so that its calls must be refused.
        #[arg(long, hide = true)]
        wrong_secret: bool,
        /// The most the chat may spend, at API prices, as a stop against a runaway.
        #[arg(long, default_value_t = 1.0)]
        budget: f64,
    },
    /// Run the chat editor's evals against your real Claude Code: what people say, and whether the right tool is called or the
    /// request is turned away. Spends a little of your plan; not part of the tests.
    ChatEval {
        /// The video's work folder (use a copy: the evals edit the clip and take each change back).
        folder: PathBuf,
        /// The clip, as the start of its name.
        clip: String,
        /// The model Claude Code uses, by the full id.
        #[arg(long, default_value = clipkit_engine::chat::driver::DEFAULT_MODEL)]
        model: String,
        /// Only the cases whose id contains this.
        #[arg(long)]
        only: Option<String>,
    },
    /// Serve the chat editor's tools for one clip on standard input and output (the Model Context Protocol), for a program that starts it.
    Mcp {
        /// The video's work folder.
        folder: PathBuf,
        /// The clip, as the start of its name.
        clip: String,
    },
    /// Send one prompt to the model and print its JSON reply.
    Ask {
        /// File holding the JSON schema the reply must match.
        #[arg(long)]
        schema: PathBuf,
        /// File holding the prompt; read from stdin when not given.
        #[arg(long)]
        prompt: Option<PathBuf>,
        /// Which model to use, by the name `clipkit doctor` shows; the first
        /// one that is ready when not given.
        #[arg(long)]
        provider: Option<String>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        system: Option<String>,
        /// Seconds to wait for a reply.
        #[arg(long, default_value_t = 600)]
        timeout: u64,
    },
}

#[derive(Subcommand)]
enum GamingAction {
    /// Measure the stream's sound (shouts, laughs, silences broken) and read its chat replay (a YouTube live's), and list the best windows.
    Signals {
        /// A video link, or the path of a video file.
        input: String,
        /// The chat replay file (yt-dlp's live_chat json); fetched from a YouTube link when not given.
        #[arg(long)]
        chat: Option<PathBuf>,
        /// How many windows to list.
        #[arg(long, default_value_t = 30)]
        windows: usize,
    },
    /// The blind viewer test (for measuring, not for users): a model is given only what is inside each clip of the video (its words with their
    /// times and a picture every two seconds, no title) and says whether it opens clearly, has a clear moment, ends naturally and delivers its title.
    Blind {
        /// A video link, or the path of a video file, with its clips made.
        input: String,
        /// Only the first this-many clips (best first).
        #[arg(long)]
        top: Option<usize>,
        /// Ask again: the answers kept from an earlier run are not used.
        #[arg(long)]
        fresh: bool,
        /// Where the per-clip answers are written, as JSON.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// List the best windows by what has been measured so far.
    Windows {
        input: String,
        #[arg(long, default_value_t = 30)]
        windows: usize,
    },
    /// Write down only the parts of the stream around the best windows (the speech service is paid by the minute).
    Transcribe {
        input: String,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        language: Option<String>,
        /// How many windows to write down the setup of.
        #[arg(long, default_value_t = clipkit_engine::gaming::HEARD_WINDOWS)]
        windows: usize,
        /// The most hours of sound the speech service is sent.
        #[arg(long, default_value_t = clipkit_engine::gaming::HEARD_HOURS)]
        hours: f64,
    },
    /// For each clip made from the stream: where it is, why it was picked and which signals fire in it, as JSON.
    Explain { input: String },
    /// Download the picture of the best windows and read it: where the streamer's camera is, how it moves, how the game cuts.
    Look {
        input: String,
        #[arg(long, default_value_t = clipkit_engine::gaming::LOOK_WINDOWS)]
        windows: usize,
    },
}

#[derive(Subcommand)]
enum EffectsAction {
    /// Show the clip's effects, numbered.
    List,
    /// Add an effect: `add zoom 12.3 13.1`, `add flash 20`, `add sticker 8 --set emoji=fire`, `add progress_bar`.
    Add {
        /// zoom, push_in, shake, flash, whip, emphasis, sticker, progress_bar or look.
        kind: String,
        /// When it starts. A look or a progress bar without one is on the whole clip.
        from: Option<String>,
        /// When it ends; the kind's usual length after the start when not given.
        to: Option<String>,
        /// From 0.05 to 1: how much. 0.5 when not given.
        #[arg(long)]
        strength: Option<f64>,
        /// A setting of the kind, as name=value (focus=[0.5,0.3], emoji=fire, name=warm, direction=right, colour=#ffe23d...). May be given more than once.
        #[arg(long = "set")]
        set: Vec<String>,
        /// A sound from the sound library to play with it, such as whoosh or pop.
        #[arg(long)]
        sfx: Option<String>,
    },
    /// Take away the effect with this number, as `list` shows it.
    Remove { number: usize },
    /// Take away every effect.
    Clear,
    /// Give the whole clip a colour look: warm, cool, punchy, bw, film, dark or teal (teal and orange); `none` takes it away.
    Look { name: String },
    /// Cut a stretch out of the clip, the dead air for instance: everything after it moves up, with its captions, sounds and effects.
    Cut { from: String, to: String },
    /// Take back the last change made to the clip file.
    Undo,
    /// Replace every effect with those in a JSON file (a list of effects as the clip file keeps them, in seconds of the source video).
    Apply { file: PathBuf },
}

#[derive(Subcommand)]
#[cfg(feature = "private-music")]
enum MusicAction {
    /// Show the clip's music, the card it gives (the song to add in Instagram, where to start it and how loud) and the tracks of the library (the songs of your music folder marked *), with their family, moods, tempo and licence.
    List,
    /// Put a track under the clip: the id of a library track, or the path of any sound file (WAV, MP3, M4A).
    Set {
        track: String,
        /// Seconds into the track where the clip starts. 0 when not given.
        #[arg(long)]
        offset: Option<f64>,
        /// How loud the bed is against the voice while the voice speaks, in dB: -6 (the usual) is clearly under it, 0 as loud. From -40 to 6.
        #[arg(long, allow_hyphen_values = true)]
        level: Option<f64>,
        /// How far the voice pulls the bed down from where it rests in a pause, in dB (3 when not given).
        #[arg(long)]
        duck: Option<f64>,
        /// How much more the bed rises when the voice has stopped for over half a second, in dB (2 when not given).
        #[arg(long)]
        swell: Option<f64>,
        /// Fade in at the start, in milliseconds (300 when not given).
        #[arg(long)]
        fade_in: Option<u32>,
        /// Fade out at the end, in milliseconds (1200 when not given).
        #[arg(long)]
        fade_out: Option<u32>,
        /// A track shorter than the clip ends with the track instead of starting over.
        #[arg(long)]
        no_loop: bool,
    },
    /// Choose music for the clip (or every clip, with `all`) by its mood: a song that fits, different songs for different clips, started so its
    /// drop lands on the clip's strongest line, the bed lower under emotional and serious clips. Moods: hype, inspiring, emotional, serious, chill, funny.
    Auto {
        /// Use this mood for every clip instead of each clip's own (the one picking found).
        #[arg(long)]
        mood: Option<String>,
    },
    /// Take the music away from the clip.
    Clear,
    /// Find the tempo and the beats of a track (a library id or a sound file), and where they fall in the clip when it has music.
    Beats { track: String },
}

#[derive(Subcommand)]
enum StyleAction {
    /// List the presets, and say which one each clip has.
    List,
    /// Put a preset on the clip.
    Apply {
        /// The name of a preset, as `list` shows it.
        preset: String,
        /// Your handle for the end card, such as @yourname.
        #[arg(long)]
        handle: Option<String>,
        /// The full path of your logo (PNG, JPEG or WebP) for the end card.
        #[arg(long)]
        logo: Option<PathBuf>,
        /// The text of the title bar, when the clip's own hook is not what you want there.
        #[arg(long)]
        title: Option<String>,
        /// The emoji at the end of the title bar, by the name of its sticker (skull, fire, eyes...).
        #[arg(long)]
        emoji: Option<String>,
        /// A gaming style only: the last half second of the clip's picture and sound fades out, instead of the sound fading for a fifth of a second and the picture stopping dead.
        #[arg(long)]
        soft_landing: bool,
    },
}

/// What `export` and `make` both say about the finished videos.
#[derive(clap::Args)]
struct ExportArgs {
    /// preview (the Mac's hardware encoder, for a quick look; it always has the song under the voice) or final (x264 at a high quality: the file to post).
    #[arg(long, default_value = "final")]
    mode: String,
    /// For a final export: `with` (the clip's song mixed under the voice, ready to post) or `clean` (the voice alone, to add the song in Instagram). Either way the
    /// song to add is in a text file in each clip's folder; a clean video's name ends in " (clean)".
    #[arg(long, default_value = "with")]
    music: String,
    /// The size of the videos: 720, 1080 (the usual one) or 2160 (4K). A video offers only the sizes its picture can fill (`clipkit fetch` and
    /// `clipkit export` say which); 4K is downloaded only when it is asked for.
    #[arg(long)]
    size: Option<String>,
    /// The folder for the videos; Movies/Clipkit/<the video's title> when not given.
    #[arg(long)]
    out: Option<PathBuf>,
    /// Only the clip whose name starts with this (for `make`, from the clips on).
    #[arg(long)]
    clip: Option<String>,
    /// Make the videos again even when nothing about them has changed.
    #[arg(long)]
    force: bool,
}

#[derive(Subcommand)]
enum ModelAction {
    /// Download a speech model, carrying on from where an earlier download stopped.
    Download { id: String },
    /// Delete a speech model from this Mac.
    Remove { id: String },
}

#[derive(Subcommand)]
enum VideoAction {
    /// Delete a video: its downloaded picture and sound, its transcript, its clips and previews. Finished clips in the export folder stay.
    Delete { key: String },
    /// Delete only the big downloaded picture and the temporary pieces of a video. Its clips and previews stay, and the picture is downloaded again when an edit or an export needs it.
    Free { key: String },
    /// Delete every video last worked on more than so many days ago. Only lists them unless you say --yes.
    Prune {
        /// How many days.
        #[arg(long, default_value_t = 30)]
        older_than: u32,
        /// Really delete them.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum KeyAction {
    /// Save a key in the Mac's Keychain. The key is read from stdin, so it never shows on the command line.
    Set { service: String },
    /// Ask the service whether it accepts the saved key.
    Check { service: String },
    /// Delete the saved key from the Keychain.
    Remove { service: String },
}

fn main() {
    let cli = Cli::parse();
    // The command line writes to the same log files as the app. Only the name of the command is logged: its options can hold
    // a link, a file's name or words typed for the model.
    clipkit_engine::logging::init("clipkit-cli");
    tracing::info!(
        command = std::env::args().nth(1).unwrap_or_default(),
        version = env!("CARGO_PKG_VERSION"),
        "command started"
    );
    let result = run(cli.command);
    if let Err(error) = &result {
        let problem = Problem::of(error);
        eprintln!("Error: {problem}");
        if let Some(hint) = hint(&problem) {
            eprintln!("  {hint}");
        }
        if let Some(detail) = &problem.detail {
            eprintln!("  ({detail})");
        }
        tracing::error!(code = ?problem.code, "command failed: {}", problem.message);
    } else {
        tracing::info!("command finished");
    }
    clipkit_engine::logging::flush();
    if result.is_err() {
        std::process::exit(1);
    }
}

/// Saves the report for the team, on the Desktop or at `out`.
fn report(note: &str, out: Option<PathBuf>) -> Result<()> {
    let version = env!("CARGO_PKG_VERSION");
    match out {
        Some(path) => {
            clipkit_engine::report::build(version, note, &path)?;
            println!("Report saved: {}", path.display());
        }
        None => {
            let sent = clipkit_engine::report::send(version, note)?;
            println!(
                "Report saved: {}\nSend this file to the Clipkit team.",
                sent.path.display()
            );
        }
    }
    Ok(())
}

/// The command that puts a problem right, when there is one.
fn hint(problem: &Problem) -> Option<String> {
    let subject = problem.subject.as_deref()?;
    match problem.code {
        Code::NoKey | Code::KeyRefused if services::find(subject).is_some() => {
            Some(format!("Run `clipkit keys set {subject}`."))
        }
        Code::NotDownloaded => Some(format!("Run `clipkit models download {subject}`.")),
        _ => None,
    }
}

fn run(command: Commands) -> Result<()> {
    match command {
        Commands::Doctor { json } => doctor(json),
        Commands::Report { note, out } => report(&note, out),
        Commands::Fetch {
            input,
            sections,
            quality,
        } => fetch(&input, sections.as_deref(), quality),
        Commands::Transcribe {
            input,
            model,
            language,
            quick,
        } => transcribe(&input, model, language.as_deref(), quick),
        Commands::Gaming { action } => match action {
            GamingAction::Signals {
                input,
                chat,
                windows,
            } => clipkit_engine::gaming::cli::signals(&input, chat, windows),
            GamingAction::Windows { input, windows } => {
                clipkit_engine::gaming::cli::windows_of(&input, windows)
            }
            GamingAction::Transcribe {
                input,
                model,
                language,
                windows,
                hours,
            } => clipkit_engine::gaming::cli::transcribe(
                &input,
                model,
                language.as_deref(),
                windows,
                hours,
            ),
            GamingAction::Blind {
                input,
                top,
                fresh,
                out,
            } => clipkit_engine::gaming::cli::blind(&input, top, fresh, out),
            GamingAction::Explain { input } => clipkit_engine::gaming::cli::explain(&input),
            GamingAction::Look { input, windows } => {
                clipkit_engine::gaming::cli::look_at(&input, windows)
            }
        },
        Commands::Moments {
            input,
            content_type,
        } => find_moments(&input, content_type.as_deref()),
        Commands::ClipMoments {
            input,
            clip,
            kind,
            content_type,
            quality,
        } => find_clip_moments(
            &input,
            clip.as_deref(),
            &kind,
            content_type.as_deref(),
            quality,
        ),
        Commands::Pick {
            input,
            instruction,
            categories,
            length,
            count,
            from,
            to,
            content_type,
        } => {
            let (length, lengths) = parse_length_choice(length.as_deref())?;
            let categories = categories
                .iter()
                .map(|name| Category::parse(name))
                .collect::<Result<Vec<_>>>()?;
            let (from, to) = (
                from.as_deref().map(parse_time).transpose()?,
                to.as_deref().map(parse_time).transpose()?,
            );
            pick(
                &input,
                &picks::Options {
                    instruction,
                    categories,
                    length,
                    lengths,
                    count,
                    from,
                    to,
                    content_type,
                    ..Default::default()
                },
            )
        }
        Commands::Clips { input } => make_clips(&input),
        Commands::Captions {
            input,
            style,
            content_type,
            fps,
            clip,
        } => draw_captions(
            &input,
            style.as_deref(),
            content_type.as_deref(),
            fps,
            clip.as_deref(),
        ),
        Commands::Sounds {
            input,
            clip,
            on,
            off,
            volume,
            add,
            remove,
            mix,
            plain,
            wav,
        } => {
            let add = add.as_deref().map(parse_sound_cue).transpose()?;
            let on = if on {
                Some(true)
            } else if off {
                Some(false)
            } else {
                None
            };
            make_sounds(
                &input,
                &sounds::run::Options {
                    clip: clip.as_deref(),
                    only: &[],
                    on,
                    volume,
                    add,
                    remove,
                    mix: mix
                        .as_deref()
                        .map(|folder| sounds::run::MixTo { folder, plain, wav }),
                },
            )
        }
        Commands::Preview {
            input,
            clip,
            size,
            json,
        } => quick_look(&input, &clip, &size, json),
        Commands::Cover { input, clip, out } => {
            make_covers(&input, clip.as_deref(), out.as_deref())
        }
        Commands::Post { input, clip, force } => write_posts(&input, clip.as_deref(), force),
        Commands::Effects {
            input,
            clip,
            source,
            lazy_captions,
            action,
        } => edit_effects(&input, &clip, source, lazy_captions, action),
        #[cfg(feature = "private-music")]
        Commands::Music {
            input,
            clip,
            action,
        } => edit_music(&input, &clip, action),
        Commands::Style {
            input,
            clip,
            lazy_captions,
            action,
        } => apply_style(&input, &clip, lazy_captions, action),
        Commands::Make {
            input,
            export,
            sounds,
            swears,
            model,
            language,
            subtitles,
            content_type,
            layout,
            style,
            instruction,
            categories,
            length,
            edit_style,
            count,
            from,
            to,
        } => {
            let (length, lengths) = parse_length_choice(length.as_deref())?;
            let (from, to) = (
                from.as_deref().map(parse_time).transpose()?,
                to.as_deref().map(parse_time).transpose()?,
            );
            let pick = picks::Options {
                instruction,
                categories: categories
                    .iter()
                    .map(|name| Category::parse(name))
                    .collect::<Result<Vec<_>>>()?,
                length,
                lengths,
                count,
                from,
                to,
                ..Default::default()
            };
            let options = make::Options {
                speech_model: model.as_deref(),
                language: language.as_deref(),
                subtitles: subtitles.as_deref(),
                pick,
                content_type: content_type.as_deref(),
                layout: layout.as_deref(),
                style: style.as_deref(),
                edit_style: edit_style
                    .as_deref()
                    .map(recipes::EditStyle::parse)
                    .transpose()?
                    .unwrap_or_default(),
                sounds_on: sounds.then_some(true),
                swears: swears.as_deref().map(clips::SwearMode::parse).transpose()?,
                mode: export::Mode::parse(&export.mode)?,
                songs: export::Songs::parse(&export.music)?,
                size: export.size.as_deref().map(Size::parse).transpose()?,
                out: export.out.as_deref(),
                clip: export.clip.as_deref(),
                force: export.force,
                ..Default::default()
            };
            make_everything(&input, &options)
        }
        Commands::Export { input, export } => export_clips(&input, &export),
        Commands::Layouts {
            input,
            layout,
            content_type,
            quality,
            clip,
        } => plan_layouts(
            &input,
            layout.as_deref(),
            content_type.as_deref(),
            quality,
            clip.as_deref(),
        ),
        Commands::Chat {
            folder,
            clip,
            model,
            resume,
            wrong_secret,
            budget,
        } => chat(&folder, &clip, model, &resume, wrong_secret, budget),
        Commands::ChatEval {
            folder,
            clip,
            model,
            only,
        } => chat_eval(&folder, &clip, model, only.as_deref()),
        Commands::Mcp { folder, clip } => {
            let chat =
                clipkit_engine::chat::session::ClipChat::open(&paths::home(), &folder, &clip)?;
            let server = clipkit_engine::chat::mcp::McpServer::new(
                std::sync::Arc::new(std::sync::Mutex::new(chat)),
                None,
            );
            clipkit_engine::chat::mcp::serve_stdio(&server)
        }
        Commands::Models { action: None, json } => list_sources(json),
        Commands::Videos { action, json } => videos(action, json),
        Commands::Keys {
            action: KeyAction::Set { service },
        } => {
            let spec = speech_service(&service)?;
            eprintln!("Paste the {} key and press Return:", spec.label);
            let mut key = String::new();
            std::io::stdin().read_line(&mut key)?;
            spec.save_key(&key)?;
            println!("Saved. {} accepts the key.", spec.label);
            Ok(())
        }
        Commands::Keys {
            action: KeyAction::Check { service },
        } => {
            let spec = speech_service(&service)?;
            spec.open().ready()?;
            println!("{} accepts the key.", spec.label);
            Ok(())
        }
        Commands::Keys {
            action: KeyAction::Remove { service },
        } => {
            let spec = speech_service(&service)?;
            println!(
                "{}",
                if spec.remove_key()? {
                    format!("Removed the {} key.", spec.label)
                } else {
                    format!("No {} key was saved.", spec.label)
                }
            );
            Ok(())
        }
        Commands::Models {
            action: Some(ModelAction::Download { id }),
            ..
        } => {
            let spec = speech_model(&id)?;
            let mut shown = None;
            let path = spec.download(&mut |done, total| {
                let percent = (done * 100).checked_div(total).unwrap_or(0);
                if shown != Some(percent) {
                    eprintln!(
                        "Downloading {} {percent}% ({} of {} MB)",
                        spec.label,
                        done / 1_000_000,
                        total / 1_000_000
                    );
                    shown = Some(percent);
                }
            })?;
            println!("{}", path.display());
            Ok(())
        }
        Commands::Models {
            action: Some(ModelAction::Remove { id }),
            ..
        } => {
            let spec = speech_model(&id)?;
            println!(
                "{}",
                if spec.remove()? {
                    format!("Removed {}.", spec.label)
                } else {
                    format!("{} was not downloaded.", spec.label)
                }
            );
            Ok(())
        }
        Commands::Ask {
            schema,
            prompt,
            provider,
            model,
            system,
            timeout,
        } => {
            let schema: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(&schema)
                    .with_context(|| format!("could not read {}", schema.display()))?,
            )
            .context("the schema file is not valid JSON")?;
            let prompt = match prompt {
                Some(path) => std::fs::read_to_string(&path)
                    .with_context(|| format!("could not read {}", path.display()))?,
                None => std::io::read_to_string(std::io::stdin())?,
            };
            if prompt.trim().is_empty() {
                bail!("the prompt is empty");
            }
            let providers = model::providers();
            let id = match provider {
                Some(id) => id,
                None => {
                    let statuses: Vec<ProviderStatus> =
                        providers.iter().map(|provider| provider.status()).collect();
                    model::first_ready(&statuses)
                        .ok_or_else(|| {
                            anyhow!("no model is ready; run `clipkit doctor` to see why")
                        })?
                        .to_string()
                }
            };
            let provider = providers
                .iter()
                .find(|provider| provider.id() == id)
                .ok_or_else(|| {
                    anyhow!("there is no model called \"{id}\"; run `clipkit doctor` to list them")
                })?;
            let options = AskOptions {
                system,
                model,
                timeout: Duration::from_secs(timeout),
                ..AskOptions::default()
            };
            let reply = model::ask_json(provider.as_ref(), &prompt, &schema, &options)?;
            println!("{}", serde_json::to_string_pretty(&reply)?);
            Ok(())
        }
    }
}

fn fetch(input: &str, sections: Option<&str>, quality: u32) -> Result<()> {
    let mut last = None;
    let mut show = |progress: intake::Progress| {
        // One line per step, part and whole percent, so a long download does not flood the terminal.
        let point = (
            progress.step,
            progress.part,
            progress.percent.map(|percent| percent as u32),
        );
        if last != Some(point) {
            let part = progress
                .part
                .map(|(number, of)| format!(" part {number} of {of}"))
                .unwrap_or_default();
            let percent = point
                .2
                .map(|percent| format!(" {percent}%"))
                .unwrap_or_default();
            eprintln!("{:?}{part}{percent} {}", progress.step, progress.detail);
            last = Some(point);
        }
    };
    let (folder, mut manifest) = intake::fetch(input, &mut show)?;
    if let Some(text) = sections {
        let ranges = parse_ranges(text)?;
        manifest = intake::fetch_sections(
            &folder,
            &ranges,
            quality,
            &AtomicBool::new(false),
            &mut show,
        )?;
    }
    eprintln!("Work folder: {}", folder.display());
    eprintln!(
        "Export sizes: {}",
        export::size::available_text(&manifest.info)
    );
    println!("{}", serde_json::to_string_pretty(&manifest)?);
    Ok(())
}

/// Where to look up the names, for a name that is not in the list.
const LISTED: &str = "Run `clipkit models` to list them.";

fn speech_model(id: &str) -> Result<&'static models::ModelSpec> {
    models::find(id).ok_or_else(|| {
        Problem::new(
            Code::BadInput,
            format!("There is no speech model called \"{id}\"."),
        )
        .fix(LISTED)
        .into()
    })
}

fn speech_service(id: &str) -> Result<&'static services::ServiceSpec> {
    services::find(id).ok_or_else(|| {
        Problem::new(
            Code::BadInput,
            format!("There is no cloud speech service called \"{id}\"."),
        )
        .fix(LISTED)
        .into()
    })
}

fn transcribe(
    input: &str,
    model: Option<String>,
    language: Option<&str>,
    quick: bool,
) -> Result<()> {
    // With no model given, finding that nothing is set up happens before the video is fetched, not after.
    let model = if quick {
        None
    } else {
        let id = match model.as_deref() {
            Some(id) => id,
            None => sources::default_source()?,
        };
        Some(speech::open(id).map_err(|error| Problem::of(&error).fix(LISTED))?)
    };
    let (folder, _) = intake::fetch(input, &mut |_| {})?;
    let started = Instant::now();
    let (file, transcript) = match &model {
        None => speech::from_captions(&folder)?.ok_or_else(|| {
            anyhow!("this video has no captions with word timings; run it again without --quick")
        })?,
        Some(model) => {
            let mut shown = None;
            speech::transcribe(&folder, model.as_ref(), language, &mut |done| {
                let percent = (done * 100.0).round() as u32;
                if shown != Some(percent) {
                    eprintln!("Transcribing {percent}%");
                    shown = Some(percent);
                }
            })?
        }
    };
    let doubtful = transcript
        .words
        .iter()
        .filter(|word| word.doubtful())
        .count();
    eprintln!(
        "{} words in {} sentences, language {}, {doubtful} doubtful, by {} in {:.0} seconds",
        transcript.words.len(),
        transcript.sentences.len(),
        transcript.language,
        transcript.model,
        started.elapsed().as_secs_f64()
    );
    println!("{}", file.display());
    Ok(())
}

/// How many of the strongest moments the summary lists.
const SUMMARY_MOMENTS: usize = 10;

fn find_moments(input: &str, content_type: Option<&str>) -> Result<()> {
    let (folder, _) = intake::fetch(input, &mut |_| {})?;
    let transcript = speech::saved(&folder)?;
    let started = Instant::now();
    let (file, found) = moments::find(&folder, &transcript, content_type)?;
    println!(
        "{} moments in {} seconds of video, found in {:.1} seconds.",
        found.moments.len(),
        found.seconds(),
        started.elapsed().as_secs_f64()
    );
    if !found.used_words() {
        println!(
            "There is no word list for the language \"{}\", so only the sound was used.",
            transcript.language
        );
    }
    for moment in found.moments.iter().take(SUMMARY_MOMENTS) {
        println!(
            "{}  score {:.2}  {}",
            moments::clock(moment.start),
            moment.score,
            moment.reasons.join("; ")
        );
    }
    if found.moments.len() > SUMMARY_MOMENTS {
        println!(
            "... and {} more, best first, in the file.",
            found.moments.len() - SUMMARY_MOMENTS
        );
    }
    println!("{}", file.display());
    Ok(())
}

fn find_clip_moments(
    input: &str,
    clip: Option<&str>,
    kinds: &[String],
    content_type: Option<&str>,
    quality: u32,
) -> Result<()> {
    use moments::clip::{run, Kind};
    let kinds: Vec<Kind> = kinds
        .iter()
        .map(|name| {
            serde_json::from_value(serde_json::Value::String(name.clone())).map_err(|_| {
                anyhow!("\"{name}\" is not a kind of moment: speaker, expression, laugh, loud, emphasis or dead_air.")
            })
        })
        .collect::<Result<_>>()?;
    let (folder, manifest) = intake::fetch(input, &mut |_| {})?;
    let content_type = content_type_of(&folder, content_type)?;
    let options = run::Options {
        content_type: &content_type,
        clip,
        quality,
    };
    let done = run::run(&paths::home(), &folder, &manifest, &options, &mut |done| {
        println!(
            "{}  {} moments, {:.1} s",
            done.clip.id,
            done.moments.moments.len(),
            done.seconds
        );
        for line in run::listing(&done.clip, &done.moments, &kinds) {
            println!("  {line}");
        }
    })?;
    println!(
        "{} clips. {}",
        done.len(),
        folder.join(moments::clip::FOLDER).display()
    );
    Ok(())
}

fn pick(input: &str, options: &picks::Options) -> Result<()> {
    let (folder, manifest) = intake::fetch(input, &mut |_| {})?;
    let transcript = speech::saved(&folder)?;
    let provider = model::default_provider()?;
    let done = picks::pick(
        &folder,
        &manifest.info,
        &transcript,
        provider.as_ref(),
        options,
    )?;
    let found = &done.picks;
    let read = match found.windows {
        1 => "in one request".to_string(),
        windows => format!("in {windows} windows, ranked together"),
    };
    let best = found.best();
    println!(
        "{} candidate clips from this {} video, read {read}. The best {} are listed.",
        found.picks.len(),
        found.content_type(),
        best.len()
    );
    for (rank, pick) in best.iter().enumerate() {
        let risky = if pick.risky {
            "  RISKY: check before posting"
        } else {
            ""
        };
        let (shown, label) = picks::score_look(&paths::home(), pick.total);
        println!(
            "\n{:>2}. {shown:.1} {label} (raw {:.1})  {}{}  {}-{} ({:.0} s, sentences {}-{}){risky}",
            rank + 1,
            pick.total,
            pick.length_kind
                .map_or(String::new(), |kind| format!("{} ", kind.name())),
            pick.category.label(),
            moments::clock(pick.start),
            moments::clock(pick.end),
            pick.seconds(),
            pick.first,
            pick.last
        );
        println!("    {}", pick.title);
        println!("    why: {}", pick.reason);
        let scores = &pick.scores;
        println!(
            "    hook {} · moment {} · stands alone {} · energy {} · share {}",
            scores.hook, scores.moment, scores.stands_alone, scores.energy, scores.share
        );
        if !pick.punchlines.is_empty() {
            let marked: Vec<String> = pick
                .punchlines
                .iter()
                .map(|tag| format!("{} \"{}\"", tag.kind.name(), tag.words))
                .collect();
            println!("    punchlines: {}", marked.join(", "));
        }
        if !pick.keywords.is_empty() {
            println!("    highlighted words: {}", pick.keywords.join(", "));
        }
        if let Some(note) = &pick.opening_note {
            println!("    opening: {note}");
        }
        if let Some(hook) = pick.hook_type {
            println!(
                "    opens with: {} · share: {}",
                hook.name(),
                pick.share_reason
            );
        }
        if let Some(mood) = pick.mood {
            println!("    mood: {} (the music is chosen by it)", mood.name());
        }
        if pick.nudge != 0.0 {
            println!("    total includes {:+.2} for the opening, the energy of the first seconds, where it peaks and its length", pick.nudge);
        }
    }
    if found.picks.len() > best.len() {
        let more = found.picks.len() - best.len();
        println!(
            "\n{more} more candidate{}, still ranked, {} in the file.",
            if more == 1 { "" } else { "s" },
            if more == 1 { "is" } else { "are" }
        );
    }
    let dropped = &found.dropped;
    println!(
        "\nChecks threw out {} clips from the model: {} naming sentences that are not there, {} sponsor or intro, {} the wrong length, {} the wrong category, {} overlapping a better clip, {} from the show's own cold open, {} ending before the thought is finished, {} for nudity or sexual content on the screen.",
        dropped.total(),
        dropped.invalid,
        dropped.sponsor,
        dropped.length,
        dropped.category,
        dropped.overlap,
        dropped.cold_open,
        dropped.ending + dropped.unfinished_short + dropped.unfinished_end,
        dropped.unsafe_content
    );
    if !found.opening_tested() {
        println!(
            "There are no opening rules for the language \"{}\", so the openings were not tested.",
            transcript.language
        );
    }
    let (calls, model_seconds) = picks::total_usage(&folder);
    println!("This run: {} model calls ({:.0} s of model time), {:.0} s in all. This video so far: {calls} calls, {model_seconds:.0} s.", done.calls, done.model_seconds, done.seconds);
    println!("{}", done.file.display());
    Ok(())
}

fn make_clips(input: &str) -> Result<()> {
    let (folder, manifest) = intake::fetch(input, &mut |_| {})?;
    let transcript = speech::saved(&folder)?;
    // No saved picks is a plain problem here: the model is never asked from this command.
    let found = picks::saved(&folder, &transcript)?;
    let made = clips::make(
        &paths::home(),
        &folder,
        &manifest.info,
        &transcript,
        found.best(),
        found.content_type(),
    )?;
    let edited = made.edited();
    println!(
        "{} clip files, one for each of the best {} of {} picks{}:",
        made.clips.len(),
        made.clips.len(),
        found.picks.len(),
        match edited {
            0 => String::new(),
            1 => " (1 already edited, left as it is)".to_string(),
            edited => format!(" ({edited} already edited, left as they are)"),
        }
    );
    for clip in &made.clips {
        let kept = if clip.kept_edits {
            "  (already edited, left as it is)"
        } else {
            ""
        };
        let short = if clip.too_short {
            format!(
                "  TOO SHORT (under {} s)",
                made.rules.settings.shortest_clip
            )
        } else {
            String::new()
        };
        println!(
            "{:48} \"{}\"  {:.1} s -> {:.1} s  ({} pauses, {} fillers cut){short}{kept}",
            clip.id, clip.title, clip.before, clip.after, clip.pauses, clip.fillers
        );
    }
    if !found.marks_known() {
        println!("These picks were made before the model named highlighted words and punchlines, so the captions have no keywords and the clips no punchlines. Run `clipkit pick` again to get them (it asks the model again).");
    }
    let flagged = made.clips.iter().filter(|clip| clip.too_short).count();
    if flagged > 0 {
        println!("{flagged} of {} clips are under {} s after cleanup. They are kept and flagged in their files (length_note on the scorecard).", made.clips.len(), made.rules.settings.shortest_clip);
    }
    if made.rules.settings.longest_pause.is_none() {
        println!(
            "Pauses are left in for {} videos, so only fillers were cut.",
            found.content_type()
        );
    }
    if made.rules.fillers.is_none() {
        println!(
            "There is no filler list for the language \"{}\", so only pauses were cut.",
            transcript.language
        );
    }
    println!("{}", made.folder.display());
    Ok(())
}

fn plan_layouts(
    input: &str,
    layout: Option<&str>,
    content_type: Option<&str>,
    quality: u32,
    clip: Option<&str>,
) -> Result<()> {
    let (folder, _) = video_folder(input)?;
    let content_type = content_type_of(&folder, content_type)?;
    let options = layouts::run::Options {
        content_type: &content_type,
        layout,
        quality,
    };
    let mut asked = 0;
    let files = layouts::run::select_clips(layouts::run::clip_files(&folder)?, clip)?;
    let done = layouts::run::run_files(
        &paths::home(),
        &folder,
        files,
        &options,
        &AtomicBool::new(false),
        &mut |event| match event {
            layouts::run::Event::Download(progress) => {
                if let (Some((index, count)), Some(percent)) = (progress.part, progress.percent) {
                    eprint!("\rDownloading part {index} of {count}: {percent:.0}%   ");
                }
            }
            layouts::run::Event::Waiting => {}
            layouts::run::Event::Planned(clip) => {
                eprint!("\r{:78}\r", "");
                let shown: Vec<String> = clip
                    .report
                    .seconds
                    .iter()
                    .map(|(name, seconds)| format!("{name} {seconds:.1} s"))
                    .collect();
                let camera = clip.camera.map_or(String::new(), |camera| {
                    format!(
                        "  camera {}x{} at ({}, {}){}",
                        camera.rect.width,
                        camera.rect.height,
                        camera.rect.x,
                        camera.rect.y,
                        if camera.confirmed {
                            " (confirmed)"
                        } else {
                            " (to confirm)"
                        }
                    )
                });
                println!(
                    "{:48} {}  {} parts, most enlarged {:.2}x{camera}",
                    clip.id,
                    shown.join(", "),
                    clip.report.parts,
                    clip.report.most_enlarged
                );
                for fallback in &clip.report.fallbacks {
                    println!(
                        "    {} at {:.1} s fell back to full_frame_on_blur: {}.",
                        fallback.wanted, fallback.at, fallback.reason
                    );
                }
                for ask in &clip.report.asks {
                    println!("    {ask}");
                    asked += 1;
                }
            }
        },
    )?;
    println!(
        "{} clips planned. {}",
        done.len(),
        folder.join(clips::CLIPS_FOLDER).display()
    );
    if asked > 0 {
        println!("{asked} need a person: set \"facecam\" and \"confirmed\": true under \"facecam_above_gameplay\" in the clip's layout_settings, and run this again.");
    }
    Ok(())
}

/// The kind of video: the one asked for, else the one its picks were made for.
fn content_type_of(folder: &std::path::Path, asked: Option<&str>) -> Result<String> {
    Ok(match asked {
        Some(content_type) => content_type.to_string(),
        None => picks::saved(folder, &speech::saved(folder)?)?
            .content_type()
            .to_string(),
    })
}

fn draw_captions(
    input: &str,
    style: Option<&str>,
    content_type: Option<&str>,
    fps: Option<u32>,
    clip: Option<&str>,
) -> Result<()> {
    let (folder, _) = video_folder(input)?;
    let content_type = content_type_of(&folder, content_type)?;
    let files = layouts::run::select_clips(layouts::run::clip_files(&folder)?, clip)?;
    let options = captions::Options {
        content_type: &content_type,
        style,
        fps,
        cancel: None,
    };
    let done = captions::run(&paths::home(), &folder, &files, &options, &mut |clip| {
        println!(
            "{:48} {}  {} pictures, {} changes over {:.1} s, drawn in {:.1} s",
            clip.id,
            clip.style,
            clip.images,
            clip.changes,
            clip.seconds,
            clip.ms as f64 / 1000.0
        );
    })?;
    println!(
        "{} clips drawn. {}",
        done.len(),
        folder.join(captions::CAPTIONS_FOLDER).display()
    );
    Ok(())
}

/// `clipkit chat-eval`: the chat editor's evals, against the real Claude Code.
fn chat_eval(
    folder: &std::path::Path,
    clip: &str,
    model: String,
    only: Option<&str>,
) -> Result<()> {
    use clipkit_engine::chat::driver::{Driver, Options};
    use clipkit_engine::chat::evals;
    let mut driver = Driver::open(
        &paths::home(),
        folder,
        clip,
        Options {
            previews: false,
            ..Options::new(model.clone())
        },
    )?;
    println!(
        "Chat evals on {model} ({} cases in the set)\n",
        evals::CASES.len()
    );
    let outcomes = evals::run(&mut driver, only, &mut |outcome| {
        println!(
            "{} {:<16} {:>5.1}s ${:.4}  {}  | {}",
            if outcome.passed { "PASS" } else { "FAIL" },
            outcome.id,
            outcome.seconds,
            outcome.cost_usd,
            outcome.note,
            outcome
                .reply
                .replace('\n', " ")
                .chars()
                .take(110)
                .collect::<String>()
        );
    })?;
    driver.close();
    let passed = outcomes.iter().filter(|outcome| outcome.passed).count();
    let blocked = outcomes.iter().filter(|outcome| outcome.blocked).count();
    println!(
        "\n{passed} of {} passed ({blocked} turned away by the cheap check, no model call), about ${:.4} at API prices, {:.0}s",
        outcomes.len(),
        outcomes.iter().map(|outcome| outcome.cost_usd).sum::<f64>(),
        outcomes.iter().map(|outcome| outcome.seconds).sum::<f64>()
    );
    if passed < outcomes.len() {
        std::process::exit(1);
    }
    Ok(())
}

/// The work folder of the video `input` names: a link or file of one that was fetched, or the folder itself.
/// `clipkit chat`: a conversation with the person's own Claude Code about one clip. The turns are typed in the terminal (or
/// piped in, one a line); `/undo`, `/redo`, `/state`, `/stats` and `/quit` are commands.
fn chat(
    folder: &std::path::Path,
    clip: &str,
    model: String,
    resume: &str,
    wrong_secret: bool,
    budget: f64,
) -> Result<()> {
    use clipkit_engine::chat::driver::{Driver, Event, Options, ResumeMode};
    use std::io::{BufRead, IsTerminal, Write};
    let mut driver = Driver::open(
        &paths::home(),
        folder,
        clip,
        Options {
            resume: ResumeMode::parse(resume)?,
            wrong_secret,
            budget,
            ..Options::new(model)
        },
    )?;
    let id = driver
        .chat()
        .lock()
        .map_or_else(|_| String::new(), |chat| chat.clip().id.clone());
    let interactive = std::io::stdin().is_terminal();
    println!(
        "Chat about {id} ({} earlier turns). Say what to change. /undo /redo /state /stats /quit",
        driver.history.turns.len()
    );
    let mut show = |event: Event| {
        match event {
        Event::Text { delta } => {
            print!("{delta}");
            let _ = std::io::stdout().flush();
        }
        Event::Activity { text } => println!("\n  ... {text}"),
        Event::Chip { chip } => println!("  {} {}", chip.icon, chip.text),
        Event::Note { text } => println!("  [{text}]"),
        Event::Preview { file, took_ms, .. } => println!(
            "  preview made in {:.1}s: {file}",
            took_ms as f64 / 1000.0
        ),
        Event::ExportAsked => println!(
            "  [It asked to export this clip. In the app this is a button; here, nothing is exported.]"
        ),
    }
    };
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    loop {
        if interactive {
            print!("you> ");
            let _ = std::io::stdout().flush();
        }
        let Some(Ok(line)) = lines.next() else { break };
        let line = line.trim();
        match line {
            "" => continue,
            "/quit" | "/exit" => break,
            "/stats" => print!("{}", driver.stats()),
            "/state" => {
                let state = driver.chat().lock().map(|chat| chat.state()).unwrap_or_default();
                println!("{state}\n({} characters)", state.len());
            }
            "/undo" | "/redo" => {
                driver.direct(line, &mut show)?;
            }
            "/export" => println!("  [An export is not started from the spike: the app asks, and starts it when you say yes.]"),
            _ => {
                if !interactive {
                    println!("you> {line}");
                }
                println!();
                match driver.turn(line, &mut show) {
                    Ok(turn) => {
                        println!(
                            "\n  ({:.1}s, {} tokens read, {} written, {} tool calls{})",
                            turn.latency_ms as f64 / 1000.0,
                            turn.usage.read(),
                            turn.usage.output,
                            turn.tools.len(),
                            turn.error.as_ref().map_or(String::new(), |error| format!(", FAILED: {error}"))
                        );
                    }
                    Err(error) => println!("  [{}]", Problem::of(&error)),
                }
            }
        }
    }
    if let Some(init) = &driver.init {
        println!(
            "session {} on {} ({}); tools: {}",
            init.session,
            init.model,
            init.api_key_source,
            init.tools.join(", ")
        );
    }
    println!(
        "(the tool server turned away {} requests that had no secret)",
        driver.refused()
    );
    driver.close();
    Ok(())
}

fn video_folder(input: &str) -> Result<(PathBuf, intake::Manifest)> {
    let path = std::path::Path::new(input);
    if path.join("video.json").is_file() {
        return Ok((path.to_path_buf(), intake::open(path)?));
    }
    intake::fetch(input, &mut |_| {})
}

/// `clipkit cover`: the cover of each clip, in the work folder or copied to `out`.
fn make_covers(input: &str, clip: Option<&str>, out: Option<&std::path::Path>) -> Result<()> {
    let (folder, manifest) = video_folder(input)?;
    let home = paths::home();
    let files = layouts::run::select_clips(layouts::run::clip_files(&folder)?, clip)?;
    if let Some(out) = out {
        std::fs::create_dir_all(out)?;
    }
    for file in files {
        let clip = clips::load(&file)?;
        let began = Instant::now();
        let made = cover::ensure(&home, &folder, &manifest, &clip)?;
        let shown = match out {
            Some(out) => {
                let target = out.join(format!(
                    "{} - cover.jpg",
                    export::batch::file_stem(&clip.hook.lines.join(" "), &clip.id)
                ));
                std::fs::copy(&made, &target)?;
                target
            }
            None => made,
        };
        println!(
            "{:48} {} ({:.1} s)",
            clip.id,
            shown.display(),
            began.elapsed().as_secs_f64()
        );
    }
    Ok(())
}

/// `clipkit post`: the Instagram caption of each clip, printed.
fn write_posts(input: &str, clip: Option<&str>, force: bool) -> Result<()> {
    let (folder, manifest) = video_folder(input)?;
    let provider = model::default_provider()?;
    let made = post::fill(&folder, &manifest.info, provider.as_ref(), force, clip)?;
    println!("{made} captions written.");
    for file in layouts::run::select_clips(layouts::run::clip_files(&folder)?, clip)? {
        let clip = clips::load(&file)?;
        if let Some(text) = &clip.post {
            println!("\n== {} ==\n{text}", clip.id);
        }
    }
    Ok(())
}

#[cfg(feature = "private-music")]
fn edit_music(input: &str, clip: &str, action: MusicAction) -> Result<()> {
    let (folder, _) = video_folder(input)?;
    let action = match &action {
        MusicAction::List => music::run::Action::List,
        MusicAction::Set {
            track,
            offset,
            level,
            duck,
            swell,
            fade_in,
            fade_out,
            no_loop,
        } => music::run::Action::Set(music::run::Set {
            track,
            offset: *offset,
            level: *level,
            duck: *duck,
            swell: *swell,
            fade_in_ms: *fade_in,
            fade_out_ms: *fade_out,
            no_loop: *no_loop,
        }),
        MusicAction::Auto { mood } => music::run::Action::Auto(
            mood.as_deref()
                .map(|word| {
                    music::Mood::parse(word).ok_or_else(|| {
                        anyhow::anyhow!(
                            "\"{word}\" is not a mood: use hype, inspiring, emotional, serious, chill or funny."
                        )
                    })
                })
                .transpose()?,
        ),
        MusicAction::Clear => music::run::Action::Clear,
        MusicAction::Beats { track } => music::run::Action::Beats(track),
    };
    let home = paths::home();
    music::run::run(
        &home,
        &folder,
        (clip != "all").then_some(clip),
        &action,
        &mut |done| {
            match (&done.music, &done.title) {
                (None, _) => println!("{:48} no music", done.id),
                (Some(music), title) => println!(
                    "{:48} {}{}{}: bed {:+} dB against the voice (ducks {} dB, swells {} dB), from {:.1} s, fades {}/{} ms{}",
                    done.id,
                    music.track,
                    title.as_ref().map_or(String::new(), |title| format!(" ({title})")),
                    music.mood.map_or(String::new(), |mood| format!(" for {}", mood.name())),
                    music.level,
                    music.duck,
                    music.swell,
                    music.offset,
                    music.fade_in_ms,
                    music.fade_out_ms,
                    if music.looped { ", loops" } else { ", plays once" },
                ),
            }
            if let Some(card) = &done.card {
                println!("    To add in Instagram:");
                for line in card.text.lines() {
                    println!("      {line}");
                }
            }
            if let Some(bpm) = done.bpm {
                println!("    {bpm} BPM, {} beats in the clip", done.beats.len());
                match done.drop {
                    Some(drop) => {
                        println!("    the strongest section starts {drop:.1} s into the track")
                    }
                    None => println!("    the track stays level: no drop"),
                }
                println!(
                    "    {}",
                    done.beats
                        .iter()
                        .take(16)
                        .map(|beat| format!("{beat:.2}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                );
            }
        },
    )?;
    if matches!(action, music::run::Action::List) {
        let library = music::Library::open(&home)?;
        match music::Library::music_folder(&home) {
            Some((folder, _)) => println!(
                "\nThe music folder {} has {} songs; the rest are beds for naming by id:",
                folder.display(),
                library.mine().count()
            ),
            None => println!("\nNo music folder is set (music_folder in settings.json): clips have no music. Beds known by id:"),
        }
        for listed in &library.tracks {
            let track = &listed.track;
            println!(
                "{} {:22} {:14} {:>5} BPM  {}  moods: {}  [{}]  {}",
                if listed.mine { "*" } else { " " },
                track.id,
                track.family,
                track.bpm.map_or("?".to_string(), |bpm| format!("{bpm:.0}")),
                track.title,
                track
                    .moods
                    .iter()
                    .map(|mood| mood.name())
                    .collect::<Vec<_>>()
                    .join("/"),
                track.licence,
                track.source
            );
        }
        println!("Any sound file works too: clipkit music <folder> <clip> set /path/to/song.mp3");
    }
    Ok(())
}

fn quick_look(input: &str, clip: &str, size: &str, json: bool) -> Result<()> {
    let (folder, manifest) = video_folder(input)?;
    let options = preview::Options {
        size: Size::parse_look(size)?,
    };
    let look = preview::render(
        &paths::home(),
        &folder,
        &manifest,
        clip,
        &options,
        &Cancel::default(),
    )?;
    if json {
        println!("{}", serde_json::to_string_pretty(&look)?);
    } else {
        let t = look.timings;
        println!(
            "{} {} x {}, {:.1} s: {} of {} pieces made{}{}{}\n  captions {:.2} s, sound {:.2} s, pieces {:.2} s, join {:.2} s, all {:.2} s\n  {}",
            look.clip,
            look.width,
            look.height,
            look.seconds,
            look.made,
            look.pieces,
            if look.captions_redrawn { ", captions drawn" } else { "" },
            if look.sound_kept { ", sound kept" } else { ", sound made" },
            if look.unchanged { ", nothing changed" } else { "" },
            t.captions,
            t.sound,
            t.pieces,
            t.join,
            t.total,
            look.file.display()
        );
    }
    Ok(())
}

fn edit_effects(
    input: &str,
    clip: &str,
    source_clock: bool,
    lazy_captions: bool,
    action: EffectsAction,
) -> Result<()> {
    let (folder, manifest) = video_folder(input)?;
    let params;
    let times = |text: &str| parse_time(text);
    let action = match &action {
        EffectsAction::List => effects::Action::List,
        EffectsAction::Add {
            kind,
            from,
            to,
            strength,
            set,
            sfx,
        } => {
            params = set
                .iter()
                .cloned()
                .chain(sfx.iter().map(|name| format!("sfx={name}")))
                .collect::<Vec<_>>();
            effects::Action::Add(effects::Add {
                kind,
                from: from.as_deref().map(times).transpose()?,
                to: to.as_deref().map(times).transpose()?,
                strength: *strength,
                params: &params,
            })
        }
        EffectsAction::Remove { number } => effects::Action::Remove(*number),
        EffectsAction::Clear => effects::Action::Clear,
        EffectsAction::Look { name } => {
            effects::Action::Look((name != "none").then_some(name.as_str()))
        }
        EffectsAction::Cut { from, to } => effects::Action::Cut {
            from: times(from)?,
            to: times(to)?,
            reason: clips::CutReason::Hand,
        },
        EffectsAction::Undo => effects::Action::Undo,
        EffectsAction::Apply { file } => effects::Action::Apply(file),
    };
    let options = effects::Options {
        clip: (clip != "all").then_some(clip),
        source_clock,
        lazy_captions,
    };
    effects::run(
        &paths::home(),
        &folder,
        &manifest,
        &options,
        &action,
        &mut |done| {
            println!(
                "{:48} {:.1} s, {} effect{}{}",
                done.id,
                done.seconds,
                done.effects.len(),
                if done.effects.len() == 1 { "" } else { "s" },
                if done.redrawn {
                    ", captions drawn again"
                } else {
                    ""
                }
            );
            for listed in &done.effects {
                let effect = &listed.effect;
                let at = match (listed.from, listed.to) {
                    (Some(from), Some(to)) => format!("{from:6.2} - {to:6.2} s"),
                    _ => "cut out".to_string(),
                };
                let params: Vec<String> = effect
                    .params
                    .iter()
                    .map(|(name, value)| format!("{name}={value}"))
                    .collect();
                println!(
                    "    {:>2}. {at:17} {:12} strength {}{}{}",
                    listed.number,
                    effect.kind.name(),
                    effect.strength,
                    if params.is_empty() {
                        String::new()
                    } else {
                        format!("  {}", params.join(" "))
                    },
                    if effect.source == clips::EffectSource::Auto {
                        "  (auto)"
                    } else {
                        ""
                    }
                );
            }
        },
    )?;
    Ok(())
}

fn apply_style(input: &str, clip: &str, lazy_captions: bool, action: StyleAction) -> Result<()> {
    let (folder, manifest) = video_folder(input)?;
    let home = paths::home();
    let custom;
    let action = match &action {
        StyleAction::List => {
            let openings = recipes::openings(&home)?;
            for preset in recipes::presets(&home)? {
                preset.check(&openings)?;
                println!("{:20} {}", preset.name, preset.description);
            }
            recipes::Action::List
        }
        StyleAction::Apply {
            preset,
            handle,
            logo,
            title,
            emoji,
            soft_landing,
        } => {
            custom = recipes::Customise {
                handle: handle.clone(),
                logo: logo
                    .as_ref()
                    .map(|path| path.canonicalize().unwrap_or_else(|_| path.clone())),
                title: title.clone(),
                emoji: emoji.clone(),
                untitled: false,
                watermark: None,
                mark_text: None,
                soft_landing: *soft_landing,
            };
            recipes::Action::Apply {
                preset,
                custom: &custom,
            }
        }
    };
    recipes::run(
        &home,
        &folder,
        &manifest,
        &recipes::Options {
            clip: (clip != "all").then_some(clip),
            lazy_captions,
        },
        &action,
        &mut |done| {
            println!(
                "{:48} {}{}{}",
                done.id,
                done.preset.as_deref().unwrap_or("no style"),
                if done.changed { ", applied" } else { "" },
                if done.redrawn {
                    ", captions drawn again"
                } else {
                    ""
                }
            );
        },
    )?;
    Ok(())
}

fn make_sounds(input: &str, options: &sounds::run::Options) -> Result<()> {
    let (folder, manifest) = intake::fetch(input, &mut |_| {})?;
    let done = sounds::run::run(&paths::home(), &folder, &manifest, options, &mut |clip| {
        println!(
            "{:48} sounds {}, volume {}, {} sound{}",
            clip.id,
            if clip.on { "on" } else { "off" },
            clip.volume,
            clip.cues.len(),
            if clip.cues.len() == 1 { "" } else { "s" }
        );
        for cue in &clip.cues {
            let at = cue
                .start
                .map_or("cut out".to_string(), |start| format!("{start:.2} s"));
            println!(
                "    {:>2}. {at:>9}  {:8} {}{}",
                cue.number,
                cue.name,
                cue.by.name(),
                if cue.volume == 1.0 {
                    String::new()
                } else {
                    format!("  volume {}", cue.volume)
                }
            );
        }
        if let Some((file, mixed)) = &clip.mixed {
            let moved = if mixed.gain.abs() > 0.05 {
                format!(
                    ", {} {:.1} dB to land on -14",
                    if mixed.gain < 0.0 {
                        "lowered"
                    } else {
                        "raised"
                    },
                    mixed.gain.abs()
                )
            } else {
                String::new()
            };
            println!(
                "    -> {}  {:.1} s, {} sounds, {:.1} LUFS, peak {:.1} dBFS{moved}",
                file.display(),
                clip.seconds,
                mixed.sounds,
                mixed.lufs,
                mixed.peak
            );
            if let Some(bed) = &mixed.bed {
                println!(
                    "       music bed: {:+.1} dB against the voice while it speaks{}",
                    bed.speech_db,
                    bed.pause_db.map_or(String::new(), |pause| format!(
                        ", {pause:+.1} dB more in the pauses"
                    ))
                );
            }
        }
    })?;
    println!(
        "{} clips. {}",
        done.len(),
        folder.join(clips::CLIPS_FOLDER).display()
    );
    if options.on.is_none() && done.iter().all(|clip| !clip.on) {
        println!("The sounds are off until you turn them on with --on (the export leaves them out). Listen first with --mix <folder>.");
    }
    Ok(())
}

/// Shows how far a render has got: a line that updates in a terminal, a line for each quarter in a log.
struct ProgressLine {
    shown: Option<u32>,
    terminal: bool,
}

impl ProgressLine {
    fn new() -> Self {
        Self {
            shown: None,
            terminal: std::io::IsTerminal::is_terminal(&std::io::stderr()),
        }
    }

    fn show(&mut self, label: &str, progress: export::Progress) {
        let percent = (progress.fraction() * 100.0) as u32;
        if self.terminal {
            eprint!("\r    {label} {percent:>3}%  {:.1}x   ", progress.speed);
        } else if self
            .shown
            .is_none_or(|shown| percent >= shown + 25 || percent == 100 && shown != 100)
        {
            eprintln!("    {label} {percent}% ({:.1}x)", progress.speed);
        } else {
            return;
        }
        self.shown = Some(percent);
    }

    fn done(&mut self) {
        if self.terminal && self.shown.is_some() {
            eprint!("\r{:50}\r", "");
        }
        self.shown = None;
    }
}

/// One clip's line in the list of what was exported.
fn describe_export(done: &batch::Exported) -> String {
    let report = &done.report;
    let what = match done.status {
        batch::Status::Rendered => format!(
            "mixed in {:.1} s, rendered in {:.1} s",
            done.mix_took.as_secs_f64(),
            done.render_took.as_secs_f64()
        ),
        batch::Status::Unchanged => "unchanged, left as it is".to_string(),
        batch::Status::Renamed => "unchanged, given its new name".to_string(),
    };
    let checks = if report.passed() {
        "checks passed".to_string()
    } else {
        format!("CHECKS FAILED: {}", report.problems.join(" "))
    };
    let warning = done
        .warning
        .as_ref()
        .map_or_else(String::new, |text| format!("; NOTE: {text}"));
    format!(
        "{} x {}, {:.2} fps, {:.2} s, {:.1} MB, {:.1} LUFS; {what}; {checks}{warning}",
        report.width,
        report.height,
        report.fps,
        report.seconds,
        report.bytes as f64 / 1e6,
        report.lufs
    )
}

fn export_clips(input: &str, args: &ExportArgs) -> Result<()> {
    let options = batch::Options {
        mode: export::Mode::parse(&args.mode)?,
        songs: export::Songs::parse(&args.music)?,
        size: args.size.as_deref().map(Size::parse).transpose()?,
        out: args.out.as_deref(),
        clip: args.clip.as_deref(),
        only: &[],
        force: args.force,
    };
    let (folder, manifest) = intake::fetch(input, &mut |_| {})?;
    let size = export::size::choose(&manifest.info, options.size)?;
    eprintln!(
        "Exporting at {}. This video can be exported at {}.",
        size.label(),
        export::size::available_text(&manifest.info)
    );
    let mut line = ProgressLine::new();
    let exported = batch::run(
        &paths::home(),
        &folder,
        &manifest,
        &options,
        &Cancel::default(),
        &mut |event| show_export(&mut line, event),
    )?;
    finish_export(&exported)
}

/// Shows what the export is doing: progress on stderr, each clip listed as it is finished.
fn show_export(line: &mut ProgressLine, event: batch::Event) {
    match event {
        batch::Event::Fetching(progress) => {
            if let Some(((number, of), percent)) = progress
                .part
                .zip(progress.percent)
                .filter(|(_, percent)| *percent as u32 % 25 == 0)
            {
                eprintln!("    downloading the picture, part {number} of {of}: {percent:.0}%");
            }
        }
        batch::Event::Starting {
            number,
            of,
            id,
            file,
        } => eprintln!("[{number}/{of}] {id} -> {}", file.display()),
        batch::Event::Mixing => eprintln!("    mixing the sound"),
        batch::Event::Rendering(progress) => line.show("rendering", progress),
        batch::Event::Finished(done) => {
            line.done();
            println!("{:48} {}", done.id, describe_export(done));
        }
    }
}

fn make_everything(input: &str, options: &make::Options) -> Result<()> {
    let mut line = ProgressLine::new();
    let made = make::run(
        input,
        options,
        &Cancel::default(),
        &mut |event| match event {
            make::Event::Starting { number } => eprintln!(
                "[{number}/{}] {} ...",
                make::PHASES.len(),
                make::PHASES[number - 1]
            ),
            make::Event::Finished {
                number,
                reused,
                note,
            } => println!(
                "[{number}/{}] {}: {} {note}",
                make::PHASES.len(),
                make::PHASES[number - 1],
                if reused { "reused," } else { "done," }
            ),
            make::Event::Working(text) => eprintln!("    {text}"),
            make::Event::Export(event) => show_export(&mut line, event),
            make::Event::Video { .. }
            | make::Event::Progress { .. }
            | make::Event::Transcribing { .. }
            | make::Event::Transcript(_)
            | make::Event::Picked { .. } => {}
        },
    )?;
    finish_export(&made.exported)
}

/// Summarises an export and fails when a file did not pass its checks.
fn finish_export(exported: &[batch::Exported]) -> Result<()> {
    let made = exported
        .iter()
        .filter(|done| done.status == batch::Status::Rendered)
        .count();
    let failed: Vec<&str> = exported
        .iter()
        .filter(|done| !done.report.passed())
        .map(|done| done.id.as_str())
        .collect();
    let folder = exported
        .first()
        .and_then(|done| done.file.parent())
        .map(|folder| folder.display().to_string())
        .unwrap_or_default();
    println!(
        "{} videos: {made} made, {} left as they were. {folder}",
        exported.len(),
        exported.len() - made
    );
    if !failed.is_empty() {
        return Err(Problem::new(
            Code::Unexpected,
            format!(
                "{} of the files did not pass their checks: {}.",
                failed.len(),
                failed.join(", ")
            ),
        )
        .into());
    }
    Ok(())
}

/// "boom@12.5" -> ("boom", 12.5)
fn parse_sound_cue(text: &str) -> Result<(String, f64)> {
    let bad = || {
        Problem::new(
            Code::BadInput,
            format!("\"{text}\" is not a sound and a time such as boom@12.5 or boom@1:02."),
        )
    };
    let (name, seconds) = text.split_once('@').ok_or_else(bad)?;
    Ok((
        name.trim().to_string(),
        parse_time(seconds).map_err(|_| bad())?,
    ))
}

/// "90", "1:30" or "1:02:05" -> seconds
fn parse_time(text: &str) -> Result<f64> {
    let not_a_time = || {
        Problem::new(
            Code::BadInput,
            format!("\"{text}\" is not a time such as 90, 1:30 or 1:02:05."),
        )
    };
    let mut seconds = 0.0;
    for part in text.trim().split(':') {
        seconds = seconds * 60.0 + part.trim().parse::<f64>().map_err(|_| not_a_time())?;
    }
    Ok(seconds)
}

/// What `--length` says: a range in seconds ("20-60"), or the kinds of clip to look for ("short", "long" or "both", which is none named).
fn parse_length_choice(text: Option<&str>) -> Result<(Option<(f64, f64)>, Vec<LengthKind>)> {
    match text.map(|text| text.trim().to_lowercase()).as_deref() {
        None | Some("both") => Ok((None, Vec::new())),
        Some(kind @ ("short" | "long")) => Ok((None, vec![LengthKind::parse(kind)?])),
        Some(range) => Ok((Some(parse_length(range)?), Vec::new())),
    }
}

/// "20-60" -> (20.0, 60.0)
fn parse_length(text: &str) -> Result<(f64, f64)> {
    match parse_ranges(text) {
        Ok(ranges) if ranges.len() == 1 => Ok(ranges[0]),
        _ => Err(Problem::new(
            Code::BadInput,
            format!("\"{text}\" is not a clip length such as short, long, both or 20-60."),
        )
        .into()),
    }
}

fn list_sources(json: bool) -> Result<()> {
    let sources = sources::list();
    if json {
        println!("{}", serde_json::to_string_pretty(&sources)?);
        return Ok(());
    }
    for source in &sources {
        let size = source
            .approx_mb
            .map_or("cloud".to_string(), |mb| format!("{mb} MB"));
        let state = match (source.kind, source.ready) {
            (Kind::Cloud, true) => "key saved",
            (Kind::Cloud, false) => "no key",
            (Kind::Local, true) => "downloaded",
            (Kind::Local, false) => "not downloaded",
        };
        let mark = if source.is_default { '*' } else { ' ' };
        println!(
            "{mark} {:26} {size:>8}  {state:14}  {}. {}",
            source.id, source.label, source.good_for
        );
    }
    match sources.iter().find(|source| source.is_default) {
        Some(source) => println!("Clipkit will use {} (*).", source.id),
        None => println!("{}", sources::no_source()),
    }
    Ok(())
}

/// `clipkit videos`: what each video takes, and deleting. This command line has no runner to ask whether a job is on a video, so it
/// goes by the library and leaves alone one that is being made; the app's own buttons check with the runner.
fn videos(action: Option<VideoAction>, json: bool) -> Result<()> {
    use clipkit_engine::storage;
    let leave_working = |key: &str| -> Result<()> {
        if storage::library_says_working(key)? {
            return Err(storage::still_working().into());
        }
        Ok(())
    };
    match action {
        None => {
            let usage = storage::usage()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&usage)?);
                return Ok(());
            }
            let now = clipkit_engine::library::now();
            for video in &usage.videos {
                println!(
                    "{:>9}  {:>9}  {:>9}  {:40}  {}",
                    size_text(video.bytes),
                    size_text(video.freeable_bytes),
                    days_ago(now, video.updated_at),
                    video.key,
                    video.title
                );
            }
            println!(
                "{} videos. All of Clipkit takes {}, {} of it videos. The second column is what `clipkit videos free <key>` gives back.",
                usage.videos.len(),
                size_text(usage.total_bytes),
                size_text(usage.videos_bytes)
            );
            Ok(())
        }
        Some(VideoAction::Delete { key }) => {
            leave_working(&key)?;
            let freed = storage::delete_video(&key)?;
            println!("Deleted {key}, freeing {}.", size_text(freed.bytes));
            Ok(())
        }
        Some(VideoAction::Free { key }) => {
            leave_working(&key)?;
            let freed = storage::free_up(&key)?;
            println!("Freed {} of {key}.", size_text(freed.bytes));
            Ok(())
        }
        Some(VideoAction::Prune { older_than, yes }) => {
            let old = storage::older_than(older_than, clipkit_engine::library::now())?;
            let mut freed = storage::Freed::default();
            for video in &old {
                if !yes {
                    println!(
                        "{:>9}  {:40}  {}",
                        size_text(video.bytes),
                        video.key,
                        video.title
                    );
                } else if storage::library_says_working(&video.key)? {
                    freed.skipped += 1;
                } else {
                    freed.add(storage::delete_video(&video.key)?);
                }
            }
            if !yes {
                println!(
                    "{} videos not worked on for {older_than} days. Run again with --yes to delete them.",
                    old.len()
                );
            } else {
                println!(
                    "Deleted {} videos, freeing {}.{}",
                    freed.videos,
                    size_text(freed.bytes),
                    if freed.skipped > 0 {
                        format!(" {} left alone because they are being made.", freed.skipped)
                    } else {
                        String::new()
                    }
                );
            }
            Ok(())
        }
    }
}

fn size_text(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else {
        format!("{} MB", bytes / 1_000_000)
    }
}

fn days_ago(now: i64, then: i64) -> String {
    match (now - then) / 86_400 {
        0 => "today".into(),
        1 => "1 day ago".into(),
        days => format!("{days} days ago"),
    }
}

/// "61.4-90.2,99.8-134" -> [(61.4, 90.2), (99.8, 134.0)]
fn parse_ranges(text: &str) -> Result<Vec<(f64, f64)>> {
    text.split(',')
        .map(|range| {
            let (start, end) = range
                .trim()
                .split_once('-')
                .ok_or_else(|| anyhow!("\"{range}\" is not a range like 61.4-90.2"))?;
            let (start, end): (f64, f64) = (start.trim().parse()?, end.trim().parse()?);
            if end <= start {
                bail!("the range {range} ends before it starts");
            }
            Ok((start, end))
        })
        .collect()
}

fn doctor(json: bool) -> Result<()> {
    let statuses: Vec<ProviderStatus> = model::providers()
        .iter()
        .map(|provider| provider.status())
        .collect();
    if json {
        println!("{}", serde_json::to_string_pretty(&statuses)?);
        return Ok(());
    }
    for status in &statuses {
        let name = format!("{} ({})", status.label, status.id);
        if status.ready() {
            let plan = status
                .plan
                .as_deref()
                .map(|plan| format!(", {plan} plan"))
                .unwrap_or_default();
            println!("{name}: ready{plan}");
        } else {
            println!(
                "{name}: {}",
                status
                    .problem
                    .as_ref()
                    .map_or("not ready".to_string(), Problem::to_string)
            );
        }
    }
    match model::first_ready(&statuses) {
        Some(id) => println!("Clipkit will use {id}."),
        None => println!("No model is ready yet."),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_videos_command_lists_by_itself_and_deletes_only_what_it_is_told_to() {
        let parse = |args: &[&str]| {
            Cli::try_parse_from(std::iter::once("clipkit").chain(args.iter().copied()))
                .map(|cli| cli.command)
        };
        assert!(matches!(
            parse(&["videos"]),
            Ok(Commands::Videos {
                action: None,
                json: false
            })
        ));
        assert!(matches!(
            parse(&["videos", "--json"]),
            Ok(Commands::Videos {
                action: None,
                json: true
            })
        ));
        assert!(matches!(
            parse(&["videos", "delete", "youtube-a"]),
            Ok(Commands::Videos { action: Some(VideoAction::Delete { key }), .. }) if key == "youtube-a"
        ));
        assert!(matches!(
            parse(&["videos", "free", "youtube-a"]),
            Ok(Commands::Videos { action: Some(VideoAction::Free { key }), .. }) if key == "youtube-a"
        ));
        // Pruning is a list until it is told --yes, and a month unless told otherwise.
        assert!(matches!(
            parse(&["videos", "prune"]),
            Ok(Commands::Videos {
                action: Some(VideoAction::Prune {
                    older_than: 30,
                    yes: false
                }),
                ..
            })
        ));
        assert!(matches!(
            parse(&["videos", "prune", "--older-than", "60", "--yes"]),
            Ok(Commands::Videos {
                action: Some(VideoAction::Prune {
                    older_than: 60,
                    yes: true
                }),
                ..
            })
        ));
        assert!(
            parse(&["videos", "delete"]).is_err(),
            "a video has to be named"
        );
        assert_eq!(size_text(1_500_000_000), "1.5 GB");
        assert_eq!(size_text(42_000_000), "42 MB");
        assert_eq!(
            days_ago(1_000_000, 1_000_000 - 3 * 86_400 - 5),
            "3 days ago"
        );
        assert_eq!(days_ago(1_000_000, 999_999), "today");
    }

    #[test]
    fn make_takes_a_part_of_the_video_like_the_app_does() {
        let cli = Cli::try_parse_from([
            "clipkit",
            "make",
            "https://youtu.be/x",
            "--from",
            "1:30",
            "--to",
            "1:02:05",
        ])
        .unwrap();
        let Commands::Make { from, to, .. } = cli.command else {
            panic!("not make")
        };
        assert_eq!(
            (
                from.as_deref().map(parse_time).transpose().unwrap(),
                to.as_deref().map(parse_time).transpose().unwrap()
            ),
            (Some(90.0), Some(3725.0))
        );
        // Both are optional: the whole video when they are not given.
        let Commands::Make { from, to, .. } = Cli::try_parse_from(["clipkit", "make", "x.mp4"])
            .unwrap()
            .command
        else {
            panic!("not make")
        };
        assert_eq!((from, to), (None, None));
        assert_eq!(
            Problem::of(&parse_time("soon").unwrap_err()).code,
            Code::BadInput
        );
    }

    #[test]
    fn the_length_is_short_long_both_or_a_range_and_the_edit_style_is_one_there_is() {
        use clipkit_engine::picks::LengthKind;
        assert_eq!(parse_length_choice(None).unwrap(), (None, vec![]));
        assert_eq!(parse_length_choice(Some("Both")).unwrap(), (None, vec![]));
        assert_eq!(
            parse_length_choice(Some("short")).unwrap(),
            (None, vec![LengthKind::Short])
        );
        assert_eq!(
            parse_length_choice(Some("long")).unwrap(),
            (None, vec![LengthKind::Long])
        );
        assert_eq!(
            parse_length_choice(Some("20-40")).unwrap(),
            (Some((20.0, 40.0)), vec![])
        );
        assert_eq!(
            Problem::of(&parse_length_choice(Some("medium")).unwrap_err()).code,
            Code::BadInput
        );
        let Commands::Make { edit_style, .. } = Cli::try_parse_from([
            "clipkit",
            "make",
            "x.mp4",
            "--edit-style",
            "punch",
            "--length",
            "short",
        ])
        .unwrap()
        .command
        else {
            panic!("not make")
        };
        assert_eq!(
            recipes::EditStyle::parse(edit_style.as_deref().unwrap()).unwrap(),
            recipes::EditStyle::Punch
        );
        assert_eq!(
            Problem::of(&recipes::EditStyle::parse("fancy").unwrap_err()).code,
            Code::BadInput
        );
    }
}
