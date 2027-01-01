//! Sound effects: short sounds on the moments that matter, mixed so they never drown the voice.
//!
//! Three steps, each with its own inputs and outputs:
//! 1. [`Library`]: a folder of sounds with a labels file (name, kind, loudness).
//! 2. [`plan`]: the placement rules read a clip file's cuts, highlighted words and the punchlines
//!    the model marked, and make cues (which sound, when, how loud). They are saved in the clip file,
//!    so the editor can show and move them.
//! 3. [`mix`]: at export, the cues are laid over the voice. The voice is levelled first, the
//!    sounds go on top, and the sum is held at -14 LUFS under a limiter.
//!
//! Sounds are off in every clip until someone turns them on ([`controls`]), because the levels
//! need listening to first.

pub mod controls;
mod library;
mod mix;
mod place;
mod rules;
pub mod run;
mod voice;

pub use library::{Kind, Library, Sound};
pub use mix::{
    loudness, mix, mix_for_export, mix_for_look, mix_long, mix_voice, source_audio, voice_only, Mixed, Quick,
    TARGET_LUFS,
};
pub use place::{plan, starts};
pub use voice::proxy as voice_proxy;
pub use rules::Rules;
