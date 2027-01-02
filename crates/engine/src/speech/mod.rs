//! The transcript: every spoken word with the time it is said.
//!
//! Everything that can turn sound into words is a [`SpeechModel`], and the
//! rest of the engine only sees that trait. A model that runs on this Mac is
//! a line in the catalogue in [`models`]; a cloud service is one new file and
//! a line in the catalogue in [`services`].

pub mod captions;
pub mod deepgram;
pub mod fake;
pub mod groq;
pub mod hindi;
pub mod keyterms;
pub mod models;
mod phrases;
pub mod proofread;
pub mod roman;
pub mod services;
pub mod sources;
pub mod speakers;
pub mod subtitles;
pub mod usage;
pub mod whisper_cpp;

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::model::untrusted;
use crate::model::prices::SpeechUsage;
use crate::problem::{Code, Problem};
use crate::{intake, paths};

pub const TRANSCRIPT_FILE: &str = "transcript.json";
pub const QUICK_FILE: &str = "transcript-quick.json";
/// A word the model gave less than this chance of being right is doubtful,
/// and the editor shows it in yellow.
pub const DOUBTFUL_BELOW: f32 = 0.5;

/// A repeat is a loop once the same phrase, from one word to a whole
/// sentence, comes this many times in a row and covers this many words.
/// People do say "go, go, go, go, go, go"; a stuck model says one thing for
/// minutes.
const LOOP_REPEATS: usize = 5;
const LOOP_WORDS: usize = 12;
const LOOP_LONGEST_PHRASE: usize = 12;
/// How many repeats of a loop are kept when hearing it again did not help.
const LOOP_KEEP: usize = 2;
/// A model that writes words without finding where they are said gives them
/// all the same instant. This many in a row is a stretch where it lost its
/// place: usually a sentence it invented a repeat of, or speech under noise.
const LOST_WORDS: usize = 4;
/// A stuck stretch is heard again together with this many seconds either side.
const REHEAR_MARGIN: f64 = 2.0;
/// How much of the work the first listen is. The rest is hearing stuck stretches again.
const FIRST_LISTEN: f64 = 0.9;
/// How far [`transcribe`]'s progress is when a cloud service has been sent all the sound: after it the service listens,
/// which does not move until the reply is there.
pub const CLOUD_UPLOAD_END: f64 = deepgram::SENDING * FIRST_LISTEN;
/// A model sometimes gives a quickly spoken word almost no time at all, which
/// would make its caption flash by. Such a word shares the time of the word
/// before it.
const SHORTEST_WORD: f64 = 0.08;

/// Speech with punctuation breaks into sentences at the punctuation, and at a
/// silence this long. [`phrases`] breaks up speech without any. No sentence has
/// more words than `SENTENCE_LONGEST`.
const SENTENCE_GAP: f64 = 2.0;
const SENTENCE_LONGEST: usize = 50;
/// A punctuated transcript ends a sentence at least once in this many words.
const WORDS_A_MARK: usize = 40;
const SENTENCE_ENDS: [char; 5] = ['.', '?', '!', '…', '।'];
const ABBREVIATIONS: [&str; 8] = ["mr.", "mrs.", "ms.", "dr.", "vs.", "st.", "jr.", "sr."];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Word {
    /// The word as written, with its punctuation: "asleep,"
    pub text: String,
    /// Seconds from the start of the video.
    pub start: f64,
    pub end: f64,
    /// How sure the model was, from 0 to 1.
    pub confidence: f32,
}

impl Word {
    pub fn doubtful(&self) -> bool {
        self.confidence < DOUBTFUL_BELOW
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sentence {
    pub text: String,
    pub start: f64,
    pub end: f64,
    /// Where its words sit in the transcript's word list.
    pub first_word: usize,
    pub word_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transcript {
    pub language: String,
    /// The speech model that wrote it, or "captions" for the site's own.
    pub model: String,
    pub words: Vec<Word>,
    pub sentences: Vec<Sentence>,
}

/// The start of the name a transcript made from the person's own subtitles has in `model` (the rest tells one file from another).
const SUBTITLES_PREFIX: &str = "subtitles-";

impl Transcript {
    /// Whether it was read from the person's own subtitle file rather than made by listening.
    pub fn from_subtitles(&self) -> bool {
        self.model.starts_with(SUBTITLES_PREFIX)
    }

    /// Who wrote it, in words for people: "from your subtitles", or "by deepgram".
    pub fn written(&self) -> String {
        if self.from_subtitles() {
            "from your subtitles".to_string()
        } else {
            format!("by {}", self.model)
        }
    }
}

/// What a speech model made of a sound file.
#[derive(Debug, Clone)]
pub struct Heard {
    /// The language spoken, as a two-letter code.
    pub language: String,
    /// The words in order, timed on the file's own clock. Words the model
    /// could not place in the sound all end at one instant.
    pub words: Vec<Word>,
}

pub trait SpeechModel {
    /// Short stable name, saved in the transcript.
    fn id(&self) -> &str;
    /// Whether it can be used right now. If not, the error says why in words
    /// for the user: a model not downloaded, a key missing or refused.
    fn ready(&self) -> Result<()>;
    /// Whether, asked for Hindi ([`hindi::HINDI`]), it keeps the English words of Hinglish as English and writes the Hindi
    /// ones in Devanagari. A model that does is listened to a little first, to find out whether the speech is Hinglish,
    /// since once it is told or finds out that the speech is English it leaves every Hindi word out.
    fn keeps_mixed_languages(&self) -> bool {
        false
    }

    /// Names and subjects of the video (its guests, its show, its places) for a model that can be told what to listen for: it then
    /// writes them as they are spelled here. Most models cannot, and this does nothing.
    fn listen_for(&self, _terms: &[String]) {}

    /// The requests a paid service has answered since this was last called, with what each costs. A model on this computer
    /// has none.
    fn take_usage(&self) -> Vec<SpeechUsage> {
        Vec::new()
    }

    /// Listens to `audio`. `language` is the spoken language as a two-letter
    /// code, or `None` for the model to work it out. `on_progress` gets how
    /// much of the work is done, from 0 to 1.
    fn hear(
        &self,
        audio: &Path,
        language: Option<&str>,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<Heard>;

    /// The words in one stretch of `audio`, timed on `audio`'s own clock. The
    /// stretch is cut out to its own small file first, so a model never reads
    /// (or is sent) more than it has to hear.
    fn hear_between(
        &self,
        audio: &Path,
        language: &str,
        (start, end): (f64, f64),
    ) -> Result<Vec<Word>> {
        paths::in_scratch_dir("stretch", |workdir| {
            let stretch = workdir.join("stretch.wav");
            intake::media::cut(audio, start, end - start, &stretch)?;
            let mut words = self.hear(&stretch, Some(language), &mut |_| {})?.words;
            for word in &mut words {
                word.start = ms(word.start + start);
                word.end = ms(word.end + start);
            }
            Ok(words)
        })
    }
}

/// The speech model or cloud service called `id`.
pub fn open(id: &str) -> Result<Box<dyn SpeechModel>> {
    if id == fake::ID && fake::enabled() {
        return Ok(Box::new(fake::FakeSpeech));
    }
    match services::find(id) {
        Some(service) => Ok(service.open()),
        None => models::find(id).map(models::open).ok_or_else(|| {
            Problem::new(
                Code::BadInput,
                format!("There is no speech model or service called \"{id}\"."),
            )
            .into()
        }),
    }
}

/// The transcript already saved in `folder`. One saved with words out of order (before they were put in order as they were
/// heard) is put right and saved again.
pub fn saved(folder: &Path) -> Result<Transcript> {
    let file = folder.join(TRANSCRIPT_FILE);
    let mut transcript: Transcript = paths::read_json(&file).ok_or_else(|| {
        Problem::new(Code::NoTranscript, "This video has no transcript yet.")
            .fix("Make the transcript first.")
    })?;
    if put_in_order(&mut transcript.words) {
        transcript.sentences = sentences(&transcript.words, &transcript.language, &speakers::read(folder));
        paths::write_atomic(&file, &serde_json::to_string(&transcript)?)?;
    }
    Ok(transcript)
}

/// What a transcript made from a person's subtitle file is called as its "model": the same file gives the same name, a changed one another.
fn subtitles_id(bytes: &[u8]) -> String {
    format!("{SUBTITLES_PREFIX}{:08x}", intake::fnv1a(bytes) & 0xFFFF_FFFF)
}

/// The words of the video in `folder` read from the subtitle file `file`, saved as its transcript, with no speech model asked. `language` is the
/// spoken language when the person said it; else the video's own, or Hindi when the file is in Devanagari. A file in Devanagari goes through the same step
/// as a Hindi transcript, [`roman::ensure`]: the person's own language model writes it in Roman letters when there is one that can be asked (a request for
/// text, not for listening), else it is spelled plainly, and captions are never in a script the fonts cannot draw. Names are not proofread: the person's
/// subtitles are taken as they are. Returns the transcript and, in plain words, what to tell the person about how the file lies against the video
/// (see [`subtitles::fit`]). A file already saved as this video's transcript is not read again.
pub fn use_subtitles(
    folder: &Path,
    file: &Path,
    language: Option<&str>,
    info: &intake::VideoInfo,
) -> Result<(Transcript, Option<String>)> {
    let bytes = std::fs::read(file).map_err(|error| {
        Problem::new(Code::BadInput, format!("The subtitle file {} could not be read.", file.display()))
            .fix("Pick the subtitle file again.")
            .detail(error.to_string())
    })?;
    let cues = subtitles::parse(&bytes)?;
    let warning = subtitles::fit(&cues, info.duration)?;
    let id = subtitles_id(&bytes);
    if let Ok(mut saved) = saved(folder) {
        if saved.model == id {
            roman::ensure(folder, &mut saved)?;
            return Ok((saved, warning));
        }
    }
    let mut words = subtitles::words(&cues);
    put_in_order(&mut words);
    share_time(&mut words);
    let language = if words.iter().any(|word| hindi::has_devanagari(&word.text)) { hindi::HINDI.to_string() } else { language.unwrap_or_else(|| info.spoken_language()).to_string() };
    tracing::info!(words = words.len(), cues = cues.len(), language, "the person's own subtitles read as the transcript");
    let (_, mut transcript) = save(folder.join(TRANSCRIPT_FILE), language, &id, words)?;
    roman::ensure(folder, &mut transcript)?;
    Ok((transcript, warning))
}

/// Transcribes the video in `folder` and saves the result there. A transcript
/// already made by the same model is returned as it is.
pub fn transcribe(
    folder: &Path,
    model: &dyn SpeechModel,
    language: Option<&str>,
    on_progress: &mut dyn FnMut(f64),
) -> Result<(PathBuf, Transcript)> {
    let file = folder.join(TRANSCRIPT_FILE);
    if let Ok(mut saved) = saved(folder) {
        if saved.model == model.id() && language.is_none_or(|language| language == saved.language) {
            tracing::debug!(
                speech = model.id(),
                words = saved.words.len(),
                "transcript already made"
            );
            // One made before Hindi was written in Roman letters is written so now, and names are proofread once.
            roman::ensure(folder, &mut saved)?;
            proofread::ensure(folder, &mut saved, intake::open(folder).ok().map(|manifest| manifest.info).as_ref())?;
            return Ok((file, saved));
        }
    }
    let audio = intake::speech_file(folder)?;
    // A missing model or a refused key is found out now, not after minutes of work.
    model.ready()?;
    // What the site says about the video: the names in it are given to a model that can listen for them, and to the proofreading.
    let info = intake::open(folder).ok().map(|manifest| manifest.info);
    if let Some(info) = &info {
        let terms = keyterms::from_info(info);
        tracing::info!(terms = terms.len(), "names of the video to listen for");
        model.listen_for(&terms);
    }
    let began = std::time::Instant::now();
    tracing::info!(
        speech = model.id(),
        requested_language = language,
        "transcription started"
    );
    let heard = listen(model, &audio, language, on_progress);
    // What was billed is noted however the listening ended.
    note_usage(folder, model);
    let (language, mut words) = heard?;
    if words.is_empty() {
        return Err(Problem::no_speech("No speech was found in this video.").into());
    }
    // Hearing a stretch again can bring a word that starts before the one the stretch is joined to.
    put_in_order(&mut words);
    share_time(&mut words);
    tracing::info!(
        speech = model.id(),
        language,
        words = words.len(),
        secs = crate::logging::secs(began.elapsed()),
        "transcription done"
    );
    let (file, mut transcript) = save(file, language, model.id(), words)?;
    // Hindi comes back in Devanagari: written in Roman letters, which is how captions are made for it.
    roman::ensure(folder, &mut transcript)?;
    // The names and words it heard wrongly are fixed by the person's own model, one word for each word.
    proofread::ensure(folder, &mut transcript, info.as_ref())?;
    on_progress(1.0);
    Ok((file, transcript))
}

/// Whether a language code is English ("en", "en-US").
fn is_english(code: &str) -> bool {
    code == "en" || code.starts_with("en-")
}

/// Listens to the whole of `audio`, and again to what was heard badly. Returns the language and the words.
fn listen(model: &dyn SpeechModel, audio: &Path, language: Option<&str>, on_progress: &mut dyn FnMut(f64)) -> Result<(String, Vec<Word>)> {
    let seconds = intake::media::probe(audio).ok().map(|probe| probe.duration);
    // Hinglish is found out before the whole is listened to: left to find the language itself, a model calls it English and
    // writes only the English words.
    let language = match language {
        None if hindi_among_english(model, audio, seconds) => Some(hindi::HINDI),
        language => language,
    };
    let mut heard = model.hear(audio, language, &mut |done| {
        on_progress(done * FIRST_LISTEN)
    })?;
    if language.is_none() {
        heard = hear_again_if_hindi(model, audio, heard, seconds);
        // Heard as English, Hindi said somewhere the few listens did not reach is still left out: listen to where talk has no words
        // (only English: it is what Hinglish is taken for, and other languages do not get the extra listens).
        if heard.language == "en" && model.keeps_mixed_languages() {
            if let Some(loudness) = seconds.and_then(|seconds| loudness_of(audio, seconds)) {
                heard = hear_hindi_left_out(model, audio, heard, &loudness);
            }
        }
    }
    let Heard {
        language,
        mut words,
    } = heard;
    put_in_order(&mut words);
    // A stretch where the model got stuck is heard again on its own, so that
    // nothing said before it can lead the model astray a second time.
    let words = repair(
        words,
        &mut |range| model.hear_between(audio, &language, range),
        &mut |done| on_progress(FIRST_LISTEN + done * (1.0 - FIRST_LISTEN)),
    );
    Ok((language, words))
}

/// Saves what the listening was billed for with the video, and charges it (Clipkit Cloud charges a user's credits).
fn note_usage(folder: &Path, model: &dyn SpeechModel) {
    let used = model.take_usage();
    if used.is_empty() {
        return;
    }
    let (seconds, usd) = used.iter().fold((0.0, 0.0), |(seconds, usd), one| (seconds + one.seconds, usd + one.cost_usd));
    tracing::info!(speech = model.id(), requests = used.len(), billed_secs = seconds, cost_usd = usd, "speech billed");
    crate::credits::charge_speech(model.id(), seconds / 60.0, usd);
    if let Err(error) = usage::add(folder, used) {
        tracing::warn!("what the speech service was billed for was not saved: {error:#}");
    }
    crate::costs::record(folder);
}

/// Whether the speech has Hindi in it, Hinglish or Hindi among English: a few short stretches are listened to, by a model
/// that keeps both languages, and are Hindi if it writes Hindi words in them. English is only ever listened to for these
/// few stretches, never twice. Not finding out (no such model, a stretch that could not be heard) is not Hindi.
fn hindi_among_english(model: &dyn SpeechModel, audio: &Path, seconds: Option<f64>) -> bool {
    if !model.keeps_mixed_languages() {
        return false;
    }
    let mut heard = Vec::new();
    for (start, length) in hindi::listening_windows(seconds.unwrap_or(0.0)) {
        let until = seconds.map_or(start + length, |seconds| (start + length).min(seconds));
        match model.hear_between(audio, hindi::HINDI, (start, until)) {
            Ok(words) => heard.extend(words),
            Err(error) => tracing::warn!("a stretch could not be listened to for Hindi: {error:#}"),
        }
    }
    let hindi = hindi::has_hindi_in_it(&heard);
    tracing::info!(speech = model.id(), words = heard.len(), hindi, "listened for Hindi among the English");
    hindi
}

/// How loud each second of `audio` is next to the rest of it (0 to 1); `None` when the sound could not be read.
fn loudness_of(audio: &Path, seconds: f64) -> Option<Vec<f32>> {
    match crate::moments::sound::measure(audio, seconds) {
        Ok(sound) => Some(sound.loudness_rank),
        Err(error) => {
            tracing::warn!("the loudness of the sound could not be measured to look for Hindi: {error:#}");
            None
        }
    }
}

/// Hindi that a listen with the language left to the model (which found English) did not write: wherever someone talks (`loudness`)
/// and the transcript has hardly a word, that stretch is heard again with the mix of languages, and what it hears takes the place of
/// what was there when it has Hindi in it. English alone, or nothing, changes nothing. The language becomes Hindi when the Hindi found
/// is enough to call the speech Hinglish.
fn hear_hindi_left_out(model: &dyn SpeechModel, audio: &Path, heard: Heard, loudness: &[f32]) -> Heard {
    let stretches = hindi::unheard_stretches(&heard.words, loudness);
    if stretches.is_empty() {
        return heard;
    }
    let Heard { mut language, mut words } = heard;
    let mut taken = 0;
    for &range in &stretches {
        match model.hear_between(audio, hindi::HINDI, range) {
            Ok(found) if hindi::found_hindi(&found) => {
                words = hindi::replace_between(words, found, range);
                taken += 1;
            }
            Ok(_) => {}
            Err(error) => tracing::warn!("a stretch with no words could not be listened to for Hindi: {error:#}"),
        }
    }
    if hindi::has_hindi_in_it(&words) {
        language = hindi::HINDI.to_string();
    }
    tracing::info!(stretches = stretches.len(), with_hindi = taken, language, "listened again where talk had no words");
    Heard { language, words }
}

/// A language the model found by itself is doubted when it is Urdu, when the words are Hindi ones (Hinglish heard as English),
/// or when there are hardly any words for the sound: the sound is then heard again with the language said to be Hindi, and
/// that is kept unless it lost many of the words. Hinglish is often called English, with one word written for a whole reel.
fn hear_again_if_hindi(
    model: &dyn SpeechModel,
    audio: &Path,
    heard: Heard,
    seconds: Option<f64>,
) -> Heard {
    if !hindi::worth_hearing_as_hindi(&heard.language, &heard.words, seconds) {
        return heard;
    }
    tracing::info!(
        speech = model.id(),
        found = heard.language,
        words = heard.words.len(),
        "the language may be Hindi: hearing it again as Hindi"
    );
    match model.hear(audio, Some(hindi::HINDI), &mut |_| {}) {
        Ok(forced) if hindi::keep_forced(&heard.words, &forced.words) => forced,
        Ok(_) => heard,
        Err(error) => {
            tracing::warn!("hearing it again as Hindi failed, so the first transcript is kept: {error:#}");
            heard
        }
    }
}

fn save(
    file: PathBuf,
    language: String,
    model: &str,
    mut words: Vec<Word>,
) -> Result<(PathBuf, Transcript)> {
    // Words from a service or a site's captions are a stranger's text: what cannot be seen in them is not kept.
    for word in &mut words {
        if word.text.chars().any(untrusted::unseen) {
            word.text = untrusted::visible(&word.text);
        }
    }
    words.retain(|word| !word.text.trim().is_empty());
    let voices = file.parent().map(speakers::read).unwrap_or_default();
    let transcript = Transcript {
        sentences: sentences(&words, &language, &voices),
        language,
        model: model.to_string(),
        words,
    };
    paths::write_atomic(&file, &serde_json::to_string(&transcript)?)?;
    Ok((file, transcript))
}

/// A transcript from the site's own captions, when the video has them with
/// word timings. It is ready in seconds, has no punctuation, and is only good
/// enough for picking clips.
pub fn from_captions(folder: &Path) -> Result<Option<(PathBuf, Transcript)>> {
    let manifest = intake::open(folder)?;
    let Some(captions) = intake::fetch_captions(folder, &manifest)? else {
        return Ok(None);
    };
    let words = captions::parse_json3(&std::fs::read_to_string(captions)?)?;
    if words.is_empty() {
        return Ok(None);
    }
    save(
        folder.join(QUICK_FILE),
        manifest.info.spoken_language().to_string(),
        "captions",
        words,
    )
    .map(Some)
}

/// Makes every word start no earlier than the word before it, keeping the words as they were written.
fn put_in_order(words: &mut [Word]) -> bool {
    in_order(
        words
            .iter_mut()
            .map(|word| (&mut word.start, &mut word.end)),
    )
}

/// Makes the times of a run of words, given as (start, end), never go back: a word that starts before the one before it
/// starts with it instead, and still ends after it starts. A speech service that hears two people talking over each other
/// writes the words of one after the other, with the second's times going back; the words are in the order they are to be
/// read, so it is the times that are wrong. Returns whether anything was changed.
pub(crate) fn in_order<'a>(times: impl Iterator<Item = (&'a mut f64, &'a mut f64)>) -> bool {
    let (mut changed, mut floor) = (false, f64::MIN);
    for (start, end) in times {
        if *start < floor {
            (*start, changed) = (floor, true);
            *end = end.max(floor);
        }
        floor = *start;
    }
    changed
}

/// The longest that saying `text` plausibly takes. A word's timing comes from
/// where it ends, so without this limit a word after a pause would seem to
/// last for the whole pause.
pub(crate) fn longest_word(text: &str) -> f64 {
    0.3 + 0.06 * letters(text) as f64
}

/// How many letters and digits a word has, leaving out its punctuation.
pub(crate) fn letters(text: &str) -> usize {
    text.chars()
        .filter(|letter| letter.is_alphanumeric())
        .count()
}

fn join(words: &[Word]) -> String {
    words
        .iter()
        .map(|word| word.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Rounds seconds to a whole millisecond.
pub(crate) fn ms(seconds: f64) -> f64 {
    (seconds * 1000.0).round() / 1000.0
}

/// Text reduced to what is compared when looking for repeats: "Hey," -> "hey"
pub(crate) fn plain(text: &str) -> String {
    text.chars()
        .filter(|letter| letter.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// A run of words that cannot be trusted as it stands.
#[derive(Debug, PartialEq)]
struct Stuck {
    first_word: usize,
    word_count: usize,
    /// How many of its words are kept, marked doubtful, when hearing the
    /// stretch again does not help.
    keep: usize,
}

impl Stuck {
    fn end(&self) -> usize {
        self.first_word + self.word_count
    }
}

/// Runs where the same word, phrase or sentence repeats over and over.
fn find_loops(words: &[Word]) -> Vec<Stuck> {
    let keys: Vec<String> = words.iter().map(|word| plain(&word.text)).collect();
    let mut loops = Vec::new();
    let mut at = 0;
    while at < keys.len() {
        let longest = (1..=LOOP_LONGEST_PHRASE)
            .map(|phrase| {
                let repeated = (at + phrase..keys.len())
                    .take_while(|&index| keys[index] == keys[index - phrase])
                    .count();
                (phrase + repeated, phrase)
            })
            .filter(|&(word_count, phrase)| word_count >= LOOP_WORDS.max(phrase * LOOP_REPEATS))
            // The shortest phrase wins a tie: "hey hey hey" repeats "hey", not "hey hey".
            .max_by_key(|&(word_count, phrase)| (word_count, std::cmp::Reverse(phrase)));
        match longest {
            Some((word_count, phrase)) => {
                loops.push(Stuck {
                    first_word: at,
                    word_count,
                    keep: phrase * LOOP_KEEP,
                });
                at += word_count;
            }
            None => at += 1,
        }
    }
    loops
}

/// Runs of words that all end at the same instant: the model wrote them
/// without finding where in the sound they are.
fn find_lost(words: &[Word]) -> Vec<Stuck> {
    let mut lost = Vec::new();
    let mut at = 0;
    while at < words.len() {
        let word_count = words[at..]
            .iter()
            .take_while(|word| word.end == words[at].end)
            .count();
        if word_count >= LOST_WORDS {
            lost.push(Stuck {
                first_word: at,
                word_count,
                keep: word_count,
            });
        }
        at += word_count;
    }
    lost
}

/// Every stuck run, in order, with runs that overlap joined into one.
fn find_stuck(words: &[Word]) -> Vec<Stuck> {
    let mut found = find_loops(words);
    found.extend(find_lost(words));
    found.sort_by_key(|run| run.first_word);
    let mut stuck: Vec<Stuck> = Vec::new();
    for run in found {
        match stuck.last_mut() {
            Some(last) if run.first_word < last.end() => {
                last.word_count = last.word_count.max(run.end() - last.first_word);
                last.keep = last.keep.min(run.keep);
            }
            _ => stuck.push(run),
        }
    }
    stuck
}

/// A stretch of time to hear again: stuck runs that sit close together, and
/// what is said around them.
struct Stretch {
    from: f64,
    until: f64,
    /// Which of the stuck runs are inside it.
    runs: std::ops::Range<usize>,
}

fn stretches(words: &[Word], stuck: &[Stuck]) -> Vec<Stretch> {
    let mut stretches: Vec<Stretch> = Vec::new();
    for (index, run) in stuck.iter().enumerate() {
        // A run is heard again from a little before it starts to a little
        // after the next word that does have a place.
        let from = words[run.first_word].start - REHEAR_MARGIN;
        let until = words
            .get(run.end())
            .map_or(words[run.end() - 1].end, |next| next.start)
            + REHEAR_MARGIN;
        match stretches.last_mut() {
            Some(last) if from <= last.until => {
                last.until = last.until.max(until);
                last.runs.end = index + 1;
            }
            _ => stretches.push(Stretch {
                from,
                until,
                runs: index..index + 1,
            }),
        }
    }
    stretches
}

/// Replaces each stuck stretch with what `redo` hears there. If that is stuck
/// too, or fails, the stretch stays as it was, with the words that had no
/// place marked doubtful and each loop cut down to two repeats, also doubtful.
/// `on_progress` gets how much of the hearing again is done, from 0 to 1.
fn repair(
    words: Vec<Word>,
    redo: &mut dyn FnMut((f64, f64)) -> Result<Vec<Word>>,
    on_progress: &mut dyn FnMut(f64),
) -> Vec<Word> {
    let stuck = find_stuck(&words);
    if stuck.is_empty() {
        return words;
    }
    let stretches = stretches(&words, &stuck);
    let mut repaired = Vec::with_capacity(words.len());
    let mut done = 0;
    for (index, stretch) in stretches.iter().enumerate() {
        let first_word = words
            .partition_point(|word| word.end <= stretch.from)
            .max(done);
        let end_word = words.partition_point(|word| word.start < stretch.until);
        repaired.extend_from_slice(&words[done..first_word]);
        // A word that is still being said when the stretch runs out is heard to its end.
        let until = stretch.until.max(words[end_word - 1].end);
        match redo((words[first_word].start, until)) {
            Ok(again) if find_stuck(&again).is_empty() => repaired.extend(again),
            _ => {
                let mut at = first_word;
                for run in &stuck[stretch.runs.clone()] {
                    repaired.extend_from_slice(&words[at..run.first_word]);
                    repaired.extend(words[run.first_word..run.first_word + run.keep].iter().map(
                        |word| Word {
                            confidence: 0.0,
                            ..word.clone()
                        },
                    ));
                    at = run.end();
                }
                repaired.extend_from_slice(&words[at..end_word]);
            }
        }
        done = end_word;
        on_progress((index + 1) as f64 / stretches.len() as f64);
    }
    repaired.extend_from_slice(&words[done..]);
    repaired
}

/// Gives a too-short word some time. After a pause it takes it from the
/// pause. Otherwise it splits the time of the word it follows straight on
/// from between the two, by how many letters each has.
fn share_time(words: &mut [Word]) {
    let size = |word: &Word| letters(&word.text).max(1) as f64;
    for index in 1..words.len() {
        let (before, after) = words.split_at_mut(index);
        let (previous, word) = (&mut before[index - 1], &mut after[0]);
        if word.end - word.start >= SHORTEST_WORD {
            continue;
        }
        if previous.end < word.start {
            word.start = ms(previous.end.max(word.end - longest_word(&word.text)));
        } else if previous.end - previous.start >= 2.0 * SHORTEST_WORD {
            // Only a word with time to spare gives any up, so a run of words
            // with no place cannot eat away the word they follow.
            let share = size(previous) / (size(previous) + size(word));
            let meet = ms(previous.start + (word.end - previous.start) * share);
            previous.end = meet;
            word.start = meet;
        }
    }
}

fn ends_sentence(word: &str) -> bool {
    let bare = word.trim_end_matches(['"', '\'', '”', '’', ')']);
    bare.ends_with(SENTENCE_ENDS) && !ABBREVIATIONS.contains(&bare.to_lowercase().as_str())
}

/// The sentences of `words`, said in `language`, by `voices` (empty when they were not told apart). With punctuation they
/// end where it says, at a long silence and at the longest length; without, [`phrases`] finds where a phrase ends.
fn sentences(words: &[Word], language: &str, voices: &[speakers::Voice]) -> Vec<Sentence> {
    // A stray full stop in a transcript without punctuation says nothing about the rest of it.
    let marks = words.iter().filter(|word| ends_sentence(&word.text)).count();
    let punctuated = marks * WORDS_A_MARK >= words.len();
    let mut ends = Vec::new();
    let mut from = 0;
    for (index, word) in words.iter().enumerate() {
        if ends_sentence(&word.text) || words.get(index + 1).is_none_or(|next| next.start - word.end >= SENTENCE_GAP) {
            if punctuated {
                // A run too long for one sentence is cut at the longest length, as it always was.
                ends.extend((from + SENTENCE_LONGEST..index + 1).step_by(SENTENCE_LONGEST));
                ends.push(index + 1);
            } else {
                phrases::split(words, from..index + 1, voices, language, &mut ends);
            }
            from = index + 1;
        }
    }
    let mut first_word = 0;
    ends.into_iter()
        .map(|end| {
            let spoken = &words[first_word..end];
            let sentence = Sentence {
                text: join(spoken),
                start: spoken[0].start,
                end: spoken[spoken.len() - 1].end,
                first_word,
                word_count: spoken.len(),
            };
            first_word = end;
            sentence
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::scratch;
    use std::cell::RefCell;

    /// Words half a second apart, each 0.3 seconds long.
    fn said(text: &str) -> Vec<Word> {
        text.split_whitespace()
            .enumerate()
            .map(|(index, word)| Word {
                text: word.to_string(),
                start: index as f64 * 0.5,
                end: index as f64 * 0.5 + 0.3,
                confidence: 0.9,
            })
            .collect()
    }

    /// The same words, each moved `seconds` later.
    fn later(words: Vec<Word>, seconds: f64) -> Vec<Word> {
        words
            .into_iter()
            .map(|word| Word {
                start: word.start + seconds,
                end: word.end + seconds,
                ..word
            })
            .collect()
    }

    /// Words the model could not place: they all sit at one instant.
    fn lost(text: &str, at: f64) -> Vec<Word> {
        said(text)
            .into_iter()
            .map(|word| Word {
                start: at,
                end: at,
                ..word
            })
            .collect()
    }

    #[test]
    fn a_word_repeated_for_ages_is_a_loop() {
        let words = said(&format!("so I said {} and left", "Hey, ".repeat(40)));
        assert_eq!(
            find_stuck(&words),
            [Stuck {
                first_word: 3,
                word_count: 40,
                keep: 2
            }]
        );
    }

    #[test]
    fn a_repeated_phrase_is_a_loop() {
        let words = said(&format!("okay {} bye", "thank you so much ".repeat(6)));
        assert_eq!(
            find_stuck(&words),
            [Stuck {
                first_word: 1,
                word_count: 24,
                keep: 8
            }]
        );
    }

    #[test]
    fn a_sentence_repeated_for_ages_is_a_loop() {
        let words = said(&format!(
            "okay. {} Anyway.",
            "I'm going to be on this thing. ".repeat(16)
        ));
        assert_eq!(
            find_stuck(&words),
            [Stuck {
                first_word: 1,
                word_count: 112,
                keep: 14
            }]
        );
    }

    #[test]
    fn an_excited_person_is_not_a_loop() {
        assert_eq!(
            find_stuck(&said(
                "Go, go, go, go, go, go! No no no no. Let it go, let it go, let it go."
            )),
            []
        );
    }

    #[test]
    fn words_with_no_place_in_the_sound_are_stuck() {
        let words = [
            said("look at this"),
            lost("dude's face bro look at", 5.0),
            later(said("him go"), 6.0),
        ]
        .concat();
        assert_eq!(
            find_stuck(&words),
            [Stuck {
                first_word: 3,
                word_count: 5,
                keep: 5
            }]
        );
        // Two or three quick words landing together is ordinary.
        assert_eq!(
            find_stuck(&[said("thanks"), lost("for watching this", 3.0)].concat()),
            []
        );
    }

    /// "so", then a loop from 10 seconds, then "then we" from 30 seconds.
    fn looping(phrase: &str, times: usize) -> Vec<Word> {
        [
            said("so"),
            later(said(&phrase.repeat(times)), 10.0),
            later(said("then"), 30.0),
            later(said("we"), 40.0),
        ]
        .concat()
    }

    /// Repairs `words` with a second listen that always hears `again`.
    /// Returns the result and the stretches it asked to hear.
    fn reheard(words: Vec<Word>, again: Vec<Word>) -> (Vec<Word>, Vec<(f64, f64)>) {
        let mut asked = Vec::new();
        let repaired = repair(
            words,
            &mut |range| {
                asked.push(range);
                Ok(again.clone())
            },
            &mut |_| {},
        );
        (repaired, asked)
    }

    #[test]
    fn a_stuck_stretch_is_replaced_by_what_a_second_listen_hears() {
        let mut asked = Vec::new();
        let mut progress = Vec::new();
        let repaired = repair(
            looping("hey ", 20),
            &mut |range| {
                asked.push(range);
                Ok(later(said("hey you then"), 10.0))
            },
            &mut |done| progress.push(done),
        );
        assert_eq!(join(&repaired), "so hey you then we");
        // Heard again from the loop's start to two seconds after the next word begins.
        assert_eq!(asked, [(10.0, 32.0)]);
        assert_eq!(progress, [1.0]);
    }

    #[test]
    fn a_stretch_that_stays_stuck_is_cut_down_and_marked_doubtful() {
        let repaired = repair(
            looping("thank you ", 10),
            &mut |_| Ok(said(&"thank you ".repeat(10))),
            &mut |_| {},
        );
        assert_eq!(join(&repaired), "so thank you thank you then we");
        assert_eq!(
            repaired.iter().map(Word::doubtful).collect::<Vec<_>>(),
            [false, true, true, true, true, false, false]
        );

        let failed = repair(
            looping("thank you ", 10),
            &mut |_| anyhow::bail!("no model"),
            &mut |_| {},
        );
        assert_eq!(join(&failed), "so thank you thank you then we");
    }

    #[test]
    fn words_with_no_place_are_heard_again_with_their_surroundings() {
        // "face" is within two seconds of the lost words, so it is heard again with them.
        let words = || {
            [
                said("look at his"),
                later(said("face"), 8.5),
                lost("bro he be mad", 10.0),
                later(said("oh wow"), 10.1),
                later(said("later on"), 20.0),
            ]
            .concat()
        };
        let (repaired, asked) = reheard(words(), later(said("face bro oh wow"), 8.5));
        assert_eq!(join(&repaired), "look at his face bro oh wow later on");
        assert_eq!(asked, [(8.5, 12.1)]);

        // When that fails, the words that had no place stay, marked doubtful.
        let failed = repair(words(), &mut |_| anyhow::bail!("no model"), &mut |_| {});
        assert_eq!(
            join(&failed),
            "look at his face bro he be mad oh wow later on"
        );
        assert_eq!(
            failed
                .iter()
                .filter(|word| word.doubtful())
                .map(|word| word.text.as_str())
                .collect::<Vec<_>>(),
            ["bro", "he", "be", "mad"]
        );
    }

    #[test]
    fn stuck_runs_close_together_are_heard_again_in_one_go() {
        let words = [
            said("one"),
            lost("a b c d", 10.0),
            later(said("two"), 11.0),
            lost("e f g h", 12.0),
            later(said("three"), 13.0),
            lost("i j k l", 60.0),
        ]
        .concat();
        assert_eq!(reheard(words, Vec::new()).1, [(10.0, 15.0), (60.0, 62.0)]);
    }

    #[test]
    fn a_word_squeezed_to_nothing_shares_the_time_of_the_one_before() {
        let word = |text: &str, start: f64, end: f64| Word {
            text: text.into(),
            start,
            end,
            confidence: 0.9,
        };
        // "Hm" comes after a pause, so it takes its time from the pause.
        let mut words = [
            word("I'm", 10.0, 10.42),
            word("going", 10.42, 10.44),
            word("now.", 10.44, 10.9),
            word("Hm", 11.3, 11.32),
        ];
        share_time(&mut words);
        assert_eq!(
            words,
            [
                word("I'm", 10.0, 10.126),
                word("going", 10.126, 10.44),
                word("now.", 10.44, 10.9),
                word("Hm", 10.9, 11.32)
            ]
        );

        // Words with no place take time from the word before them only while it has some to spare.
        let mut bunched = [
            word("wait", 5.0, 5.3),
            word("a", 5.3, 5.3),
            word("b", 5.3, 5.3),
            word("c", 5.3, 5.3),
        ];
        share_time(&mut bunched);
        assert_eq!(
            bunched,
            [
                word("wait", 5.0, 5.24),
                word("a", 5.24, 5.3),
                word("b", 5.3, 5.3),
                word("c", 5.3, 5.3)
            ]
        );
    }

    #[test]
    fn sentences_follow_the_punctuation() {
        let words = said("So Dr. Huberman said \"no.\" Is that right? Yes!");
        let found = sentences(&words, "en", &[]);
        assert_eq!(
            found.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(),
            ["So Dr. Huberman said \"no.\"", "Is that right?", "Yes!"]
        );
        assert_eq!((found[1].first_word, found[1].word_count), (5, 3));
        assert_eq!((found[1].start, found[1].end), (2.5, 3.8));
    }

    #[test]
    fn a_long_silence_ends_a_sentence() {
        let mut words = said("and then I. Wait what happened");
        for word in &mut words[5..] {
            word.start += 3.0;
            word.end += 3.0;
        }
        assert_eq!(
            sentences(&words, "en", &[])
                .iter()
                .map(|s| s.text.as_str())
                .collect::<Vec<_>>(),
            ["and then I.", "Wait what", "happened"]
        );
    }

    #[test]
    fn speech_without_punctuation_breaks_at_pauses_and_at_a_longest_length() {
        let mut words = said("hello everyone welcome back");
        words[2].start += 0.5;
        words[2].end += 0.5;
        words[3].start += 0.5;
        words[3].end += 0.5;
        assert_eq!(
            sentences(&words, "en", &[])
                .iter()
                .map(|s| s.text.as_str())
                .collect::<Vec<_>>(),
            ["hello everyone", "welcome back"]
        );

        let mut droning = said(&"word ".repeat(120));
        for (index, word) in droning.iter_mut().enumerate() {
            word.text = format!("word{index}");
        }
        // Nothing tells one place from another, so it is cut near the middles until no part is too long.
        assert_eq!(
            sentences(&droning, "en", &[])
                .iter()
                .map(|s| s.word_count)
                .collect::<Vec<_>>(),
            [30, 30, 30, 30]
        );
    }

    /// The text of the sentences of made-up `said`, a pause of `silence` seconds put before each word named in `pauses`.
    fn phrases_of(text: &str, language: &str, pauses: &[(usize, f64)], voices: &[speakers::Voice]) -> Vec<String> {
        let mut words = said(text);
        for &(from, silence) in pauses {
            words[from..].iter_mut().for_each(|word| {
                word.start += silence;
                word.end += silence;
            });
        }
        sentences(&words, language, voices).into_iter().map(|sentence| sentence.text).collect()
    }

    /// Hinglish as a model without punctuation writes it, in one run with no pauses.
    const HINGLISH: &str = "aaj hum baat karenge ki subah uthna itna mushkil kyun lagta hai aur raat ko der tak \
        jaagne se kya hota hai toh sabse pehle apna phone doosre kamre mein rakho uske baad ek chhota sa alarm lagao jo tumhe uthne par \
        majboor kare aur dheere dheere yeh aadat ban jaati hai lekin shuru ke kuch din bahut bhaari lagte hain toh himmat mat haaro";

    #[test]
    fn hinglish_without_punctuation_is_cut_where_a_phrase_ends() {
        assert_eq!(
            phrases_of(HINGLISH, "hi", &[], &[]),
            [
                "aaj hum baat karenge ki subah uthna itna mushkil kyun lagta hai",
                "aur raat ko der tak jaagne se kya hota hai",
                "toh sabse pehle apna phone doosre kamre mein rakho",
                "uske baad ek chhota sa alarm lagao jo tumhe uthne par majboor kare",
                "aur dheere dheere yeh aadat ban jaati hai",
                "lekin shuru ke kuch din bahut bhaari lagte hain toh himmat mat haaro",
            ]
        );
    }

    #[test]
    fn english_without_punctuation_is_cut_before_a_word_that_opens_something() {
        let text = "i started the channel when i was living in a very small room with two other people and nobody \
            watched anything for months but i kept going because i liked the work and then one morning a video about \
            cheap lunches got picked up and everything changed after that so now i tell people to make the boring one too";
        let found = phrases_of(text, "en", &[], &[]);
        assert!(found.len() >= 3, "{found:?}");
        for sentence in &found[1..] {
            let first = sentence.split(' ').next().unwrap();
            assert!(["and", "but", "because", "so", "now", "when", "i"].contains(&first), "{found:?}");
        }
        let last_words: Vec<&str> = found.iter().map(|sentence| sentence.rsplit(' ').next().unwrap()).collect();
        assert!(last_words.iter().all(|word| !["a", "the", "and", "to", "of", "with", "i", "very"].contains(word)), "{found:?}");
    }

    #[test]
    fn a_pause_inside_a_phrase_does_not_end_it_and_a_long_one_does() {
        // A breath after "toh usse aapko jaane ki" and before "hai": both are the middle of a phrase.
        let text = "toh usse aapko jaane ki bahut himmat milti hai phir aap shuru karo";
        assert_eq!(phrases_of(text, "hi", &[(5, 0.7), (8, 0.7)], &[]), [text]);
        assert_eq!(
            phrases_of(text, "hi", &[(9, 0.7)], &[]),
            ["toh usse aapko jaane ki bahut himmat milti hai", "phir aap shuru karo"]
        );
        assert_eq!(phrases_of(text, "hi", &[(5, 1.5)], &[]).len(), 2);
    }

    #[test]
    fn an_if_and_a_which_was_are_not_left_unfinished_and_an_english_the_is_not_the_hindi_were() {
        // A breath after "jaate ho", which waits for its "tab", after "jo tha", and after an English "the".
        for text in [
            "lekin jab aap bahar jaate ho dusre shehar mein tab pata chalta hai",
            "unki purani dukaan jo thi usne poori bech di",
            "unki jo dikkatein hain unko pehle dekhna padega",
            "every single team in the whole league",
        ] {
            let after = text.split(' ').position(|word| ["ho", "thi", "the", "hain"].contains(&word)).unwrap() + 1;
            assert_eq!(phrases_of(text, "hi", &[(after, 0.7)], &[]), [text]);
        }
        assert_eq!(phrases_of("woh sab bahar se aaye the usne dekha", "hi", &[(6, 0.7)], &[]).len(), 2);
    }

    #[test]
    fn another_voice_ends_a_phrase_and_a_single_stray_word_of_it_does_not() {
        let text = "yeh kaam kaise shuru kiya aapne bas ek din socha aur kar diya";
        // Words are half a second apart: the second voice comes in at the seventh.
        let voice = |start: f64, end: f64, speaker| speakers::Voice { start, end, speaker };
        assert_eq!(
            phrases_of(text, "hi", &[], &[voice(0.0, 2.8, 0), voice(3.0, 6.4, 1)]),
            ["yeh kaam kaise shuru kiya aapne", "bas ek din socha aur kar diya"]
        );
        assert_eq!(
            phrases_of(text, "hi", &[], &[voice(0.0, 2.8, 0), voice(3.0, 3.3, 1), voice(3.5, 6.4, 0)]),
            [text]
        );
    }

    /// How sentences were made from punctuated speech before phrases were looked for.
    fn as_before(words: &[Word]) -> Vec<(usize, usize)> {
        let mut found = Vec::new();
        let mut first = 0;
        for (index, word) in words.iter().enumerate() {
            let pause = words.get(index + 1).is_none_or(|next| next.start - word.end >= SENTENCE_GAP);
            if ends_sentence(&word.text) || pause || index + 1 - first >= SENTENCE_LONGEST {
                found.push((first, index + 1 - first));
                first = index + 1;
            }
        }
        found
    }

    #[test]
    fn punctuated_speech_is_split_exactly_as_it_was() {
        let mut seed = 7u64;
        let mut next = move |below: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % below
        };
        let mut tried = 0;
        while tried < 2000 {
            let (mut at, every) = (0.0, 2 + next(70));
            let words: Vec<Word> = (0..1 + next(200))
                .map(|_| {
                    at += [0.0, 0.1, 0.7, 1.5, 2.5][next(5) as usize];
                    let mark = if next(every) == 0 { "." } else { "" };
                    let text = format!("{}{mark}", ["so", "and", "hai", "toh", "we", "went", "the", "na"][next(8) as usize]);
                    let word = Word { text, start: at, end: at + 0.3, confidence: 0.9 };
                    at += 0.3;
                    word
                })
                .collect();
            if words.iter().filter(|word| ends_sentence(&word.text)).count() * WORDS_A_MARK < words.len() {
                continue;
            }
            tried += 1;
            let found: Vec<(usize, usize)> = sentences(&words, "hi", &[]).iter().map(|sentence| (sentence.first_word, sentence.word_count)).collect();
            assert_eq!(found, as_before(&words), "{words:?}");
        }
    }

    #[test]
    fn the_hindi_word_lists_are_for_hindi_and_hinglish_only() {
        // A pause after "so", "could", "this" or "us" ends an English phrase.
        for (text, after) in [("yes i think so we left", 4), ("as fast as we could they ran", 5), ("he does it like this every day", 5), ("you should come and join us we start soon", 6)] {
            assert_eq!(phrases_of(text, "en", &[(after, 0.7)], &[]).len(), 2, "{text}");
        }
        // "na" is a word of its own in Telugu, and in Hinglish the end of the one before.
        let text = "nenu cheppanu na vinandi meeru";
        assert_eq!(phrases_of(text, "te", &[(2, 0.7)], &[]), ["nenu cheppanu", "na vinandi meeru"]);
        assert_eq!(phrases_of(text, "hi", &[(2, 0.7)], &[]), [text]);
    }

    #[test]
    fn a_change_of_voice_does_not_part_a_word_from_the_one_it_needs() {
        let voice = |start: f64, end: f64, speaker| speakers::Voice { start, end, speaker };
        // The second voice is marked from "little" on, right after "a".
        let text = "that is nice and minimal and white a little hectic though";
        assert_eq!(phrases_of(text, "en", &[], &[voice(0.0, 3.8, 0), voice(4.0, 6.0, 1)]), [text]);
    }

    #[test]
    fn one_stray_full_stop_does_not_make_a_transcript_punctuated() {
        let text = format!("{HINGLISH}.");
        assert_eq!(phrases_of(&text, "hi", &[], &[]).len(), 6);
    }

    /// Hears a fixed set of words and counts how often it was asked.
    struct Fake {
        id: &'static str,
        words: Vec<Word>,
        runs: RefCell<Vec<&'static str>>,
    }

    impl SpeechModel for Fake {
        fn id(&self) -> &str {
            self.id
        }
        fn ready(&self) -> Result<()> {
            Ok(())
        }
        fn hear(
            &self,
            _audio: &Path,
            language: Option<&str>,
            on_progress: &mut dyn FnMut(f64),
        ) -> Result<Heard> {
            self.runs.borrow_mut().push(if language.is_some() {
                "words"
            } else {
                "language and words"
            });
            on_progress(1.0);
            Ok(Heard {
                language: language.unwrap_or("en").to_string(),
                words: self.words.clone(),
            })
        }
        // The real one cuts the sound with ffmpeg; this one has no sound to cut.
        fn hear_between(
            &self,
            _audio: &Path,
            _language: &str,
            _range: (f64, f64),
        ) -> Result<Vec<Word>> {
            self.runs.borrow_mut().push("redo");
            Ok(said("hey"))
        }
    }

    /// Hears a different thing when it is asked for Hindi than when it finds the language itself.
    struct Hinglish {
        found: Heard,
        forced: Vec<Word>,
        asked: RefCell<Vec<Option<String>>>,
    }

    impl SpeechModel for Hinglish {
        fn id(&self) -> &str {
            "hinglish"
        }
        fn ready(&self) -> Result<()> {
            Ok(())
        }
        fn hear(
            &self,
            _audio: &Path,
            language: Option<&str>,
            _on_progress: &mut dyn FnMut(f64),
        ) -> Result<Heard> {
            self.asked.borrow_mut().push(language.map(str::to_string));
            Ok(match language {
                Some(language) => Heard {
                    language: language.to_string(),
                    words: self.forced.clone(),
                },
                None => Heard {
                    language: self.found.language.clone(),
                    words: self.found.words.clone(),
                },
            })
        }
    }

    fn hinglish(found: &str, heard: &str, forced: &str) -> Hinglish {
        Hinglish {
            found: Heard {
                language: found.into(),
                words: said(heard),
            },
            forced: said(forced),
            asked: RefCell::new(Vec::new()),
        }
    }

    const LONG_HINGLISH: &str = "yeh bahut important hai kyunki aap log ko samajh nahi aata ki paisa kaise kamate hain aur kya karna chahiye";

    #[test]
    fn a_reel_the_model_calls_english_with_one_word_is_heard_again_as_hindi() {
        // What happened to a real Hinglish reel: one word found, and 57 once Hindi was asked for.
        let model = hinglish("en", "Yes", &"word ".repeat(57));
        let heard = hear_again_if_hindi(&model, Path::new("x.wav"), model.found.clone(), Some(23.0));
        assert_eq!((heard.language.as_str(), heard.words.len()), ("hi", 57));
        assert_eq!(*model.asked.borrow(), [Some("hi".to_string())]);
    }

    #[test]
    fn hinglish_the_model_wrote_in_latin_letters_as_english_is_heard_again_as_hindi() {
        let model = hinglish("en", LONG_HINGLISH, &format!("{LONG_HINGLISH} aur"));
        let heard = hear_again_if_hindi(&model, Path::new("x.wav"), model.found.clone(), None);
        assert_eq!(heard.language, "hi");
        // Urdu is what Hindi speech is also taken for.
        let model = hinglish("ur", "x y z", "यह है और");
        assert_eq!(hear_again_if_hindi(&model, Path::new("x.wav"), model.found.clone(), None).language, "hi");
    }

    #[test]
    fn english_is_not_heard_again_and_a_hindi_listen_that_lost_the_words_is_not_kept() {
        let english = "the main thing to me is that we make the show for people who like to listen to it every week";
        let model = hinglish("en", english, "x");
        let heard = hear_again_if_hindi(&model, Path::new("x.wav"), model.found.clone(), Some(10.0));
        assert_eq!((heard.language.as_str(), model.asked.borrow().len()), ("en", 0));
        // Words that look Hindi, but Hindi made far fewer of them: the first listen stands.
        let model = hinglish("en", LONG_HINGLISH, "kya");
        let heard = hear_again_if_hindi(&model, Path::new("x.wav"), model.found.clone(), None);
        assert_eq!((heard.language.as_str(), model.asked.borrow().len()), ("en", 1));
        assert_eq!(heard.words.len(), LONG_HINGLISH.split(' ').count());
    }

    #[test]
    fn hindi_found_by_the_model_is_not_doubted_and_a_failed_second_listen_keeps_the_first() {
        let model = hinglish("hi", "Yes", "x");
        assert_eq!(hear_again_if_hindi(&model, Path::new("x.wav"), model.found.clone(), Some(60.0)).language, "hi");
        assert!(model.asked.borrow().is_empty());

        struct Refuses;
        impl SpeechModel for Refuses {
            fn id(&self) -> &str {
                "refuses"
            }
            fn ready(&self) -> Result<()> {
                Ok(())
            }
            fn hear(&self, _: &Path, _: Option<&str>, _: &mut dyn FnMut(f64)) -> Result<Heard> {
                Err(Problem::new(Code::BadInput, "No Hindi.").into())
            }
        }
        let first = Heard { language: "en".into(), words: said("Yes") };
        let heard = hear_again_if_hindi(&Refuses, Path::new("x.wav"), first, Some(60.0));
        assert_eq!((heard.language.as_str(), heard.words.len()), ("en", 1));
    }

    /// A model that keeps the Hindi and English of Hinglish apart, with what a short listen of the sound brings.
    struct Mixed {
        stretch: Result<Vec<Word>, &'static str>,
        keeps: bool,
        asked: RefCell<Vec<Option<String>>>,
        stretches: RefCell<Vec<(String, (f64, f64))>>,
    }

    impl SpeechModel for Mixed {
        fn id(&self) -> &str {
            "mixed"
        }
        fn ready(&self) -> Result<()> {
            Ok(())
        }
        fn keeps_mixed_languages(&self) -> bool {
            self.keeps
        }
        fn hear(&self, _: &Path, language: Option<&str>, _: &mut dyn FnMut(f64)) -> Result<Heard> {
            self.asked.borrow_mut().push(language.map(str::to_string));
            Ok(Heard {
                language: language.unwrap_or("en").to_string(),
                words: said("hello there"),
            })
        }
        fn hear_between(&self, _: &Path, language: &str, range: (f64, f64)) -> Result<Vec<Word>> {
            self.stretches.borrow_mut().push((language.to_string(), range));
            self.stretch.clone().map_err(|error| Problem::new(Code::BadInput, error).into())
        }
    }

    fn mixed(keeps: bool, stretch: Result<Vec<Word>, &'static str>) -> Mixed {
        Mixed { stretch, keeps, asked: RefCell::new(Vec::new()), stretches: RefCell::new(Vec::new()) }
    }

    const HINGLISH_MIXED: &str = "earth को process करोगे you need China आपके पास option ही नहीं है और जब तक आप option search करोगे";

    #[test]
    fn hindi_said_between_english_is_found_by_listening_to_a_few_stretches_with_the_mix_of_languages() {
        let model = mixed(true, Ok(said(HINGLISH_MIXED)));
        assert!(hindi_among_english(&model, Path::new("x.wav"), Some(3600.0)));
        let stretches = model.stretches.borrow();
        assert_eq!(stretches.len(), 3);
        assert!(stretches.iter().all(|(language, (from, until))| language == "hi" && until - from == 30.0));
        // A short recording is listened to once, at its start, and never past its end.
        let model = mixed(true, Ok(said(HINGLISH_MIXED)));
        assert!(hindi_among_english(&model, Path::new("x.wav"), Some(20.0)));
        assert_eq!(*model.stretches.borrow(), [("hi".to_string(), (0.0, 20.0))]);
    }

    #[test]
    fn english_a_model_without_the_mix_and_a_listen_that_failed_are_not_hindi() {
        let english = said("the main thing to me is that we make the show for people who like to listen to it every week");
        assert!(!hindi_among_english(&mixed(true, Ok(english.clone())), Path::new("x.wav"), Some(600.0)));
        // A model that cannot keep both languages is not asked at all.
        let model = mixed(false, Ok(said(HINGLISH_MIXED)));
        assert!(!hindi_among_english(&model, Path::new("x.wav"), Some(600.0)));
        assert!(model.stretches.borrow().is_empty());
        assert!(!hindi_among_english(&mixed(true, Err("no")), Path::new("x.wav"), Some(600.0)));
    }

    #[test]
    fn a_video_with_hindi_in_it_is_listened_to_as_hindi_straight_away_and_english_as_before() {
        let model = mixed(true, Ok(said(HINGLISH_MIXED)));
        let (_, transcript) = transcribe(&with_sound("transcript-hinglish-mix"), &model, None, &mut |_| {}).unwrap();
        // One listen for all of it, as Hindi: the language is never left to the model, which would drop the Hindi words.
        assert_eq!(*model.asked.borrow(), [Some("hi".to_string())]);
        assert_eq!(transcript.language, "hi");

        let model = mixed(true, Ok(said("the main thing to me is that we make the show for people")));
        transcribe(&with_sound("transcript-english-mix"), &model, None, &mut |_| {}).unwrap();
        assert_eq!(*model.asked.borrow(), [None]);

        // A language said by the person is used as it is, with no listening to find out.
        let model = mixed(true, Ok(said(HINGLISH_MIXED)));
        transcribe(&with_sound("transcript-said-english"), &model, Some("en"), &mut |_| {}).unwrap();
        assert_eq!(*model.asked.borrow(), [Some("en".to_string())]);
        assert!(model.stretches.borrow().is_empty());
    }

    #[test]
    fn hindi_the_english_listen_left_out_is_heard_again_where_talk_has_no_words_and_takes_the_place_of_what_was_there() {
        // 60 seconds of talk: words to second 20, two words in 20 to 40 (a Hindi stretch left out), words again after.
        let loud = vec![0.7f32; 60];
        let mut words: Vec<Word> = (0..20).chain(40..60).map(|second| at_word(&format!("w{second}"), second as f64, second as f64 + 0.5)).collect();
        words.push(at_word("Yes", 25.0, 25.5));
        put_in_order(&mut words);
        let heard = Heard { language: "en".into(), words };
        // What the listen again hears, timed inside the gap on the recording's own clock.
        let hindi_words: Vec<Word> = "मैं यह बात कहूंगा कि हमारा देश बहुत बड़ा है और इसकी history बहुत पुरानी है and that is why we study it"
            .split(' ')
            .enumerate()
            .map(|(at, text)| at_word(text, 22.0 + at as f64 * 0.6, 22.0 + at as f64 * 0.6 + 0.4))
            .collect();
        let model = mixed(true, Ok(hindi_words));
        let found = hear_hindi_left_out(&model, Path::new("x.wav"), heard, &loud);
        // Only the stretch was heard again, as Hindi, and what it heard is in the words now, in time order.
        let stretches = model.stretches.borrow();
        assert!(!stretches.is_empty() && stretches.iter().all(|(language, (from, until))| language == "hi" && *from >= 10.0 && *until <= 50.0), "{stretches:?}");
        assert!(found.words.iter().any(|word| word.text == "बात"), "{:?}", found.words.iter().map(|word| word.text.as_str()).collect::<Vec<_>>());
        assert!(found.words.windows(2).all(|pair| pair[0].start <= pair[1].start));
        assert!(found.words.iter().any(|word| word.text == "w0") && found.words.iter().any(|word| word.text == "w59"));
    }

    #[test]
    fn english_with_a_quiet_stretch_a_laugh_or_a_listen_with_no_hindi_in_it_is_left_exactly_as_it_was() {
        let loud = vec![0.7f32; 60];
        let words: Vec<Word> = (0..20).chain(40..60).map(|second| at_word(&format!("w{second}"), second as f64, second as f64 + 0.5)).collect();
        let before: Vec<(String, f64)> = words.iter().map(|word| (word.text.clone(), word.start)).collect();
        let after = |heard: Heard| heard.words.iter().map(|word| (word.text.clone(), word.start)).collect::<Vec<_>>();
        // The stretch is heard again and is English (or nothing): nothing changes, and the language stays.
        for stretch in [Ok(said("so that is the point of all this talk here in the middle of it")), Ok(Vec::new()), Err("no")] {
            let model = mixed(true, stretch);
            let heard = hear_hindi_left_out(&model, Path::new("x.wav"), Heard { language: "en".into(), words: words.clone() }, &loud);
            assert_eq!(heard.language, "en");
            assert_eq!(after(heard), before);
            assert!(!model.stretches.borrow().is_empty());
        }
        // A quiet stretch is a pause: nothing is heard again at all.
        let mut quiet = vec![0.7f32; 60];
        for rank in &mut quiet[20..40] {
            *rank = 0.02;
        }
        let model = mixed(true, Ok(said(HINGLISH_MIXED)));
        let heard = hear_hindi_left_out(&model, Path::new("x.wav"), Heard { language: "en".into(), words }, &quiet);
        assert!(model.stretches.borrow().is_empty() && heard.language == "en");
    }

    fn at_word(text: &str, start: f64, end: f64) -> Word {
        Word { text: text.to_string(), start, end, confidence: 0.9 }
    }

    #[test]
    fn hindi_is_saved_in_roman_letters_with_the_words_as_heard_kept_beside_it() {
        let folder = with_sound("transcript-roman");
        let mut transcript = Transcript {
            language: "hi".into(),
            model: "fake".into(),
            sentences: Vec::new(),
            words: said("मैं नहीं जानता important है।"),
        };
        transcript.sentences = sentences(&transcript.words, "en", &[]);
        save(folder.join(TRANSCRIPT_FILE), "hi".into(), "fake", transcript.words.clone()).unwrap();
        roman::ensure_with(&folder, &mut transcript, || None).unwrap();
        let reread = saved(&folder).unwrap();
        assert_eq!(
            reread.words.iter().map(|word| word.text.as_str()).collect::<Vec<_>>(),
            ["main", "nahi", "jaanta", "important", "hai."]
        );
        assert_eq!(reread.sentences.len(), 1);
        assert!(folder.join(roman::NATIVE_FILE).is_file());
        // Written once: with nothing left in Devanagari there is nothing to do the second time.
        let mut again = reread.clone();
        roman::ensure_with(&folder, &mut again, || panic!("no model is needed")).unwrap();
        assert_eq!(again, reread);
    }

    /// A work folder with a stand-in for the video's sound in it.
    fn with_sound(name: &str) -> PathBuf {
        let folder = scratch(name);
        std::fs::write(folder.join(intake::SPEECH_FILE), "").unwrap();
        folder
    }

    #[test]
    fn a_video_with_no_talking_or_no_sound_is_a_plain_problem() {
        let silent = Fake {
            id: "small",
            words: Vec::new(),
            runs: RefCell::new(Vec::new()),
        };
        let folder = with_sound("transcript-silent");
        let problem = Problem::of(&transcribe(&folder, &silent, None, &mut |_| {}).unwrap_err());
        assert_eq!(
            (problem.code, problem.message.as_str()),
            (Code::NoSpeech, "No speech was found in this video.")
        );
        // Nothing is saved, so the next try listens again.
        assert!(!folder.join(TRANSCRIPT_FILE).exists());

        let problem = Problem::of(
            &transcribe(&scratch("transcript-no-sound"), &silent, None, &mut |_| {}).unwrap_err(),
        );
        assert_eq!(problem.code, Code::BadFile);
        assert_eq!(silent.runs.borrow().len(), 1);
    }

    #[test]
    fn a_model_that_is_not_ready_is_not_asked_to_listen() {
        struct NotReady;
        impl SpeechModel for NotReady {
            fn id(&self) -> &str {
                "not-ready"
            }
            fn ready(&self) -> Result<()> {
                Err(Problem::no_credit("Deepgram", "deepgram").into())
            }
            fn hear(
                &self,
                _audio: &Path,
                _language: Option<&str>,
                _on_progress: &mut dyn FnMut(f64),
            ) -> Result<Heard> {
                panic!("asked to listen")
            }
        }
        let problem = Problem::of(
            &transcribe(
                &with_sound("transcript-not-ready"),
                &NotReady,
                None,
                &mut |_| {},
            )
            .unwrap_err(),
        );
        assert_eq!(problem.code, Code::NoCredit);
    }

    #[test]
    fn a_transcript_is_made_once_per_model() {
        let folder = with_sound("transcript-cache");
        let fake = |id| Fake {
            id,
            words: said("Hello there. How are you?"),
            runs: RefCell::new(Vec::new()),
        };

        let first = fake("small");
        let (file, transcript) = transcribe(&folder, &first, None, &mut |_| {}).unwrap();
        assert_eq!(*first.runs.borrow(), ["language and words"]);
        assert_eq!(
            (
                transcript.language.as_str(),
                transcript.model.as_str(),
                transcript.words.len(),
                transcript.sentences.len()
            ),
            ("en", "small", 5, 2)
        );
        assert_eq!(
            paths::read_json::<Transcript>(&file),
            Some(transcript.clone())
        );

        let again = fake("small");
        assert_eq!(
            transcribe(&folder, &again, None, &mut |_| {}).unwrap().1,
            transcript
        );
        assert_eq!(
            transcribe(&folder, &again, Some("en"), &mut |_| {})
                .unwrap()
                .1,
            transcript
        );
        assert!(again.runs.borrow().is_empty());

        let other_language = fake("small");
        transcribe(&folder, &other_language, Some("hi"), &mut |_| {}).unwrap();
        assert_eq!(*other_language.runs.borrow(), ["words"]);

        let other_model = fake("large");
        assert_eq!(
            transcribe(&folder, &other_model, None, &mut |_| {})
                .unwrap()
                .1
                .model,
            "large"
        );
        assert_eq!(*other_model.runs.borrow(), ["language and words"]);
    }

    #[test]
    fn a_stuck_stretch_is_heard_again_on_its_own() {
        let folder = with_sound("transcript-loop");
        let model = Fake {
            id: "small",
            words: said(&format!("so {} then.", "hey ".repeat(30))),
            runs: RefCell::new(Vec::new()),
        };
        let mut progress = Vec::new();
        let (_, transcript) =
            transcribe(&folder, &model, Some("en"), &mut |done| progress.push(done)).unwrap();
        assert_eq!(*model.runs.borrow(), ["words", "redo"]);
        assert_eq!(join(&transcript.words), "hey");
        assert_eq!(progress, [0.9, 1.0, 1.0]);
    }

    fn at(text: &str, start: f64, end: f64) -> Word {
        Word {
            text: text.into(),
            start,
            end,
            confidence: 0.9,
        }
    }

    /// What Deepgram wrote for two people talking over each other in the GTA 6 video: "I'm" is timed before "have".
    fn talked_over() -> Vec<Word> {
        vec![
            at("this", 474.685, 474.845),
            at("bank", 474.845, 475.245),
            at("have", 475.245, 475.485),
            at("I'm", 475.085, 476.045),
            at("only", 476.045, 476.285),
            at("going.", 476.285, 476.445),
        ]
    }

    #[test]
    fn a_word_timed_before_the_one_before_it_starts_with_it_instead() {
        let mut words = talked_over();
        put_in_order(&mut words);
        assert_eq!(join(&words), "this bank have I'm only going.");
        assert_eq!((words[3].start, words[3].end), (475.245, 476.045));
        assert!(words.windows(2).all(|pair| pair[0].start <= pair[1].start));

        // A word that is wholly before the one it follows does not end before it starts.
        let mut doubled = vec![
            at("gonna", 10.5, 11.1),
            at("bail.", 11.1, 11.26),
            at("I'm", 10.7, 10.8),
            at("just", 10.8, 10.9),
        ];
        put_in_order(&mut doubled);
        assert!(doubled.iter().all(|word| word.start <= word.end));
        assert!(doubled
            .windows(2)
            .all(|pair| pair[0].start <= pair[1].start));

        // Words already in order are left alone.
        let mut fine = said("one two three");
        assert!(!put_in_order(&mut fine));
        assert_eq!(fine, said("one two three"));
    }

    #[test]
    fn a_transcript_comes_out_in_order_even_when_the_model_wrote_it_out_of_order() {
        let folder = with_sound("transcript-talked-over");
        let model = Fake {
            id: "deepgram",
            words: talked_over(),
            runs: RefCell::new(Vec::new()),
        };
        let (file, transcript) = transcribe(&folder, &model, Some("en"), &mut |_| {}).unwrap();
        assert_eq!(join(&transcript.words), "this bank have I'm only going.");
        assert!(transcript
            .words
            .windows(2)
            .all(|pair| pair[0].start <= pair[1].start));
        assert_eq!(paths::read_json::<Transcript>(&file), Some(transcript));
    }

    #[test]
    fn a_transcript_saved_out_of_order_is_put_right_when_it_is_opened() {
        let folder = scratch("transcript-saved-out-of-order");
        let words = talked_over();
        let old = Transcript {
            language: "en".into(),
            model: "deepgram".into(),
            sentences: sentences(&words, "en", &[]),
            words,
        };
        std::fs::write(
            folder.join(TRANSCRIPT_FILE),
            serde_json::to_string(&old).unwrap(),
        )
        .unwrap();

        let opened = saved(&folder).unwrap();
        assert_eq!(join(&opened.words), "this bank have I'm only going.");
        assert!(opened
            .words
            .windows(2)
            .all(|pair| pair[0].start <= pair[1].start));
        assert_eq!(opened.sentences, sentences(&opened.words, "en", &[]));
        // It is saved that way, so it is not put right again.
        assert_eq!(
            paths::read_json::<Transcript>(&folder.join(TRANSCRIPT_FILE)),
            Some(opened)
        );
    }

    #[test]
    fn the_persons_subtitles_become_the_transcript_without_asking_a_model_and_are_not_read_again() {
        let folder = scratch("subtitles-transcript");
        let info = crate::chat::session::tests::manifest().info;
        let file = folder.join("mine.srt");
        std::fs::write(&file, "1\n00:00:01,000 --> 00:00:03,000\nSo, what do we do?\n\n2\n00:00:03,500 --> 00:00:05,000\nWe begin.\n").unwrap();
        let before = crate::model::ASKED_OFFLINE.with(std::cell::Cell::get);
        let _offline = crate::model::offline();
        let (transcript, warning) = use_subtitles(&folder, &file, None, &info).unwrap();
        assert!(transcript.model.starts_with("subtitles-"), "{}", transcript.model);
        assert_eq!(transcript.language, "en");
        assert_eq!(transcript.words.iter().map(|word| word.text.as_str()).collect::<Vec<_>>(), ["So,", "what", "do", "we", "do?", "We", "begin."]);
        assert!((transcript.words[0].start - 1.0).abs() < 1e-9 && (transcript.words[4].end - 3.0).abs() < 1e-9);
        assert!(transcript.words.iter().all(|word| !word.doubtful()));
        assert_eq!(transcript.sentences.len(), 2, "split at the full stop and the question mark: {:?}", transcript.sentences);
        // The video is 100 s long and the subtitles stop at 5 s: used, and the part without words is said.
        assert!(warning.unwrap().contains("stop at 0:05"));
        // The same file is what the saved transcript is; saved() reads it back like any other.
        assert_eq!(saved(&folder).unwrap(), transcript);
        assert_eq!(use_subtitles(&folder, &file, None, &info).unwrap().0, transcript);
        // A changed file is another transcript.
        std::fs::write(&file, "1\n00:00:01,000 --> 00:00:02,000\nChanged.\n").unwrap();
        assert_ne!(use_subtitles(&folder, &file, None, &info).unwrap().0.model, transcript.model);
        // English subtitles never ask a language model for anything.
        assert_eq!(crate::model::ASKED_OFFLINE.with(std::cell::Cell::get), before);
    }

    #[test]
    fn subtitles_in_devanagari_go_through_the_step_a_hindi_transcript_goes_through_and_come_out_in_roman_letters() {
        let folder = scratch("subtitles-hindi");
        let info = crate::chat::session::tests::manifest().info;
        let file = folder.join("hindi.vtt");
        std::fs::write(&file, "WEBVTT\n\n00:00:01.000 --> 00:00:04.000\nमैं बहुत खुश हूँ।\n").unwrap();
        let before = crate::model::ASKED_OFFLINE.with(std::cell::Cell::get);
        // Offline, the language model cannot be asked: the words are spelled plainly, and that was the only request tried.
        let _offline = crate::model::offline();
        let (transcript, _) = use_subtitles(&folder, &file, Some("en"), &info).unwrap();
        assert_eq!(crate::model::ASKED_OFFLINE.with(std::cell::Cell::get), before + 1);
        assert_eq!(transcript.language, "hi", "Devanagari is Hindi whatever was said");
        assert_eq!(transcript.words.len(), 4);
        assert!(transcript.words.iter().all(|word| !hindi::has_devanagari(&word.text)), "{:?}", transcript.words);
        assert!(transcript.words.windows(2).all(|pair| pair[0].end <= pair[1].start + 1e-9));
        // What is saved is the Roman one too.
        assert!(saved(&folder).unwrap().words.iter().all(|word| !hindi::has_devanagari(&word.text)));
    }

    #[test]
    fn subtitles_for_another_cut_of_the_video_are_refused_and_nothing_is_saved() {
        let folder = scratch("subtitles-mismatch");
        let info = crate::chat::session::tests::manifest().info;
        let file = folder.join("long.srt");
        std::fs::write(&file, "1\n00:00:01,000 --> 00:00:03,000\nhello\n\n2\n00:09:00,000 --> 00:09:03,000\nfar too late\n").unwrap();
        let problem = Problem::of(&use_subtitles(&folder, &file, None, &info).unwrap_err());
        assert!(problem.message.contains("9:03") && problem.message.contains("1:40") && problem.message.contains("longer cut"), "{}", problem.message);
        assert!(!folder.join(TRANSCRIPT_FILE).exists());
        // A file that is not there, or not subtitles, is a plain problem too.
        assert_eq!(Problem::of(&use_subtitles(&folder, &folder.join("none.srt"), None, &info).unwrap_err()).code, Code::BadInput);
        std::fs::write(&file, "not subtitles").unwrap();
        assert!(Problem::of(&use_subtitles(&folder, &file, None, &info).unwrap_err()).message.contains("does not look like a subtitle file"));
    }

}
