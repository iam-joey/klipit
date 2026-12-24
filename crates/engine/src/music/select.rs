//! Choosing a clip's music by its mood: one of the songs in the person's music folder tagged with that mood (else the nearest mood it has),
//! the least used in the run among those, where in it the clip starts (so that the song's drop plays at the clip's peak line) and how loud the
//! bed sits. Nothing else is ever chosen: with no
//! music folder, or a folder with no song, a clip has no music.

use std::path::Path;

use super::beats::LISTEN_SECONDS;
use super::{analysis, levels, Analysis, Library, Listed, Mood};
use crate::clips::{ClipFile, Music};
use crate::problem::{Code, Problem};

/// Where in a clip the peak is taken to be when picking found none: the study's reels peak about 30% in.
const USUAL_PEAK: f64 = 0.3;

/// How far into the clip its peak (strongest line) is, from 0 to 1: what picking said, else the study's usual.
pub fn peak_of(clip: &ClipFile) -> f64 {
    clip.scorecard
        .as_ref()
        .and_then(|card| card.peak_at)
        .map_or(USUAL_PEAK, f64::from)
}

/// The mood a clip's music is chosen for: what picking said, else the study's default.
pub fn mood_of(clip: &ClipFile) -> Mood {
    clip.scorecard
        .as_ref()
        .and_then(|card| card.mood)
        .unwrap_or(Mood::Inspiring)
}

/// The moods to fall back on when the folder has no song of a clip's own mood, nearest first. Serious, emotional and chill lean on each other
/// (slow, low, quiet), hype and inspiring on each other (driving, uplifting); funny goes to chill, then hype. Hype is the last resort for the
/// calm moods, and for those it is never reached while a song of another mood is left (see [`pools`]).
pub fn fallback(mood: Mood) -> [Mood; 5] {
    use Mood::*;
    match mood {
        Hype => [Inspiring, Funny, Serious, Chill, Emotional],
        Inspiring => [Hype, Chill, Emotional, Funny, Serious],
        Emotional => [Serious, Chill, Inspiring, Funny, Hype],
        Serious => [Emotional, Chill, Inspiring, Funny, Hype],
        Chill => [Emotional, Serious, Inspiring, Funny, Hype],
        Funny => [Chill, Hype, Inspiring, Emotional, Serious],
    }
}

/// The songs of the folder by how well they fit `mood`: its own songs, then those of each fallback mood in turn. A serious or emotional clip
/// never takes a song tagged hype from a fallback mood (a phonk song under a sad story), so for those the hype pool is always empty. Empty
/// pools are kept, so each pool stays at its place in the order.
fn pools(library: &Library, mood: Mood) -> Vec<Vec<&Listed>> {
    let calm = matches!(mood, Mood::Serious | Mood::Emotional);
    std::iter::once(mood)
        .chain(fallback(mood))
        .enumerate()
        .map(|(rank, wanted)| {
            library
                .mine()
                .filter(|listed| listed.track.moods.contains(&wanted))
                .filter(|listed| !(calm && rank > 0 && listed.track.moods.contains(&Mood::Hype)))
                .collect()
        })
        .collect()
}

/// The songs a clip of `mood` may have: the folder's songs of that mood when it has any, else those of the nearest fallback mood that has
/// some, else (nothing fits at all) every song. A folder without tags counts every song as hype and inspiring.
fn candidates(library: &Library, mood: Mood) -> Vec<&Listed> {
    pools(library, mood)
        .into_iter()
        .find(|pool| !pool.is_empty())
        .unwrap_or_else(|| library.mine().collect())
}

/// The song for `clip`, whose run has put `used` (a song once for each clip it is on) under other clips. Fit comes before variety: only the
/// songs [`candidates`] gives are in question, and among them a song whose drop can be put near the clip's peak comes first (a drop that
/// would play far from the strongest line is not worth the variety), then the least used one in this run, then the one the clip's id picks
/// (stable for a clip, different between clips). A song of the right mood is repeated before any song of another mood is taken. `None`
/// when the folder has no song.
pub fn choose<'a>(
    home: &Path,
    library: &'a Library,
    clip: &ClipFile,
    mood: Mood,
    used: &[String],
) -> Option<&'a Listed> {
    let mut pool = candidates(library, mood);
    let aligned: Vec<&Listed> = pool
        .iter()
        .copied()
        .filter(|listed| drop_near_peak(home, listed, clip))
        .collect();
    if !aligned.is_empty() {
        pool = aligned;
    }
    let uses = |listed: &Listed| used.iter().filter(|id| **id == listed.track.id).count();
    let least = pool.iter().map(|listed| uses(listed)).min()?;
    pick_by(
        pool.into_iter()
            .filter(|listed| uses(listed) == least)
            .collect(),
        &clip.id,
    )
}

/// One of `group`, by a hash of `seed`: the same for the same seed, different for different ones.
fn pick_by<T: Copy>(group: Vec<T>, seed: &str) -> Option<T> {
    let hash = seed.bytes().fold(2166136261u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16777619)
    });
    group.get(hash as usize % group.len().max(1)).copied()
}

/// How much shorter than LISTEN_SECONDS (seconds) the heard part of a track may be and still be a cut-off one.
const LISTEN_SLACK: f64 = 0.5;

/// How far (seconds) a song's drop may land from the clip's peak and still count as on it.
const NEAR_PEAK: f64 = 4.0;

/// Whether `song` can be started so that its drop plays near the clip's peak. A song with no drop, or that cannot be listened to, plays
/// from its start and is not held against.
fn drop_near_peak(home: &Path, song: &Listed, clip: &ClipFile) -> bool {
    let Ok(found) = analysis(home, &song.path) else {
        return true;
    };
    let Some(drop) = found.drop else { return true };
    let peak = peak_of(clip);
    let on_clip = drop - offset_for(&found, clip.seconds(), peak);
    (on_clip - peak * clip.seconds()).abs() <= NEAR_PEAK
}

/// Another song for an account that does not have `song`: one of the same mood (else the nearest moods, else any) by another artist when
/// both are known, a different one for each clip (`seed`) but the same for a clip every time.
pub fn backup_for<'a>(
    library: &'a Library,
    song: &Listed,
    mood: Mood,
    seed: &str,
) -> Option<&'a Listed> {
    let other = |listed: &Listed| {
        listed.track.id != song.track.id
            && (listed.track.artist.is_none() || listed.track.artist != song.track.artist)
    };
    let all: Vec<&Listed> = library.mine().collect();
    pools(library, mood)
        .iter()
        .chain(std::iter::once(&all))
        .find_map(|pool| {
            pick_by(
                pool.iter()
                    .copied()
                    .filter(|listed| other(listed))
                    .collect(),
                &format!("{seed}/{}", song.track.id),
            )
        })
}

/// Where in a track the clip starts so that the track's `drop` plays `peak` of the way through a clip `clip_seconds` long; the start of the
/// track when it has no drop or the drop comes before the peak could (the music cannot start before its start), and, for a track whose
/// length is known (`track_seconds`), never so late that the track ends before the clip does.
pub fn start_in(
    drop: Option<f64>,
    track_seconds: Option<f64>,
    clip_seconds: f64,
    peak: f64,
) -> f64 {
    let Some(drop) = drop else { return 0.0 };
    let latest = track_seconds.map_or(f64::INFINITY, |seconds| (seconds - clip_seconds).max(0.0));
    (drop - peak * clip_seconds).clamp(0.0, latest)
}

/// [`start_in`] for a track that was listened to: only the first LISTEN_SECONDS of a longer one are, which says nothing of its length. What was
/// heard of a longer track comes out a few milliseconds short of LISTEN_SECONDS (119.979 s), so a little short of it counts as cut off too.
pub fn offset_for(found: &Analysis, clip_seconds: f64, peak: f64) -> f64 {
    let length = (found.seconds < LISTEN_SECONDS - LISTEN_SLACK).then_some(found.seconds);
    start_in(found.drop, length, clip_seconds, peak)
}

/// The bed for `clip`: [`choose`]'s song (the songs of the clips before it in `used`), started where its drop meets the clip's peak, at the
/// mood's level for the clip's language. `None` when there is no song to choose from.
pub fn bed_for(
    home: &Path,
    library: &Library,
    clip: &ClipFile,
    mood: Mood,
    used: &[String],
) -> Option<Music> {
    let listed = choose(home, library, clip, mood, used)?;
    Some(bed_with(home, listed, clip, mood))
}

/// What is said when a clip is to be given a song and there is none: no music folder, or one with no songs.
pub fn no_song() -> Problem {
    Problem::new(
        Code::BadInput,
        "There is no song to choose from: no music folder is set, or it has no songs.",
    )
    .fix("Choose a music folder with songs in Settings.")
}

/// The bed for `clip` with this song: started where its drop meets the clip's peak, at the mood's level for the clip's language.
pub fn bed_with(home: &Path, listed: &Listed, clip: &ClipFile, mood: Mood) -> Music {
    let mut music = Music::new(listed.track.id.clone());
    if let Ok(found) = analysis(home, &listed.path) {
        music.offset = offset_for(&found, clip.seconds(), peak_of(clip));
    }
    music.mood = Some(mood);
    music.level = levels::level_for(home, &clip.video.language, mood);
    music
}

#[cfg(all(test, feature = "private-music"))]
mod tests {
    use super::*;
    use crate::music::testing::own_library;
    use crate::process::scratch;
    use std::collections::HashMap;

    /// A music folder of songs (id, moods), the files not real sound, and its library.
    fn folder(label: &str, songs: &[(&str, &[&str])]) -> (std::path::PathBuf, Library) {
        let home = scratch(&format!("{label}-home"));
        let songs: Vec<_> = songs
            .iter()
            .map(|(id, moods)| (*id, *id, None, *moods))
            .collect();
        own_library(&home, label, &songs);
        let library = Library::open(&home).unwrap();
        (home, library)
    }

    fn clip(id: &str) -> ClipFile {
        let mut clip = crate::clips::tests::made();
        clip.id = id.into();
        clip
    }

    /// The songs a run of clips of these moods is given, each clip knowing the songs of the ones before it.
    fn run(home: &Path, library: &Library, moods: &[Mood]) -> Vec<String> {
        let mut used: Vec<String> = Vec::new();
        for (number, mood) in moods.iter().enumerate() {
            let music = bed_for(
                home,
                library,
                &clip(&format!("clip-{number}")),
                *mood,
                &used,
            )
            .unwrap();
            used.extend(music.used());
        }
        used
    }

    fn uses(songs: &[String]) -> HashMap<&str, usize> {
        let mut counted = HashMap::new();
        for song in songs {
            *counted.entry(song.as_str()).or_default() += 1;
        }
        counted
    }

    #[test]
    fn a_clip_gets_a_song_of_its_own_mood_before_variety_is_thought_of_and_repeats_one_rather_than_take_another_mood(
    ) {
        // The founder's test: one serious song among many of other moods.
        let (home, library) = folder(
            "select-fit",
            &[
                ("serious-1", &["serious"]),
                ("emotional-1", &["emotional"]),
                ("hype-1", &["hype", "inspiring"]),
                ("hype-2", &["hype"]),
                ("hype-3", &["hype", "inspiring"]),
                ("chill-1", &["chill"]),
            ],
        );
        // Ten serious clips all take the one serious song.
        assert_eq!(
            uses(&run(&home, &library, &[Mood::Serious; 10])),
            HashMap::from([("serious-1", 10)])
        );
        // Hype clips go round the three hype songs, the least used first.
        assert_eq!(
            uses(&run(&home, &library, &[Mood::Hype; 6])),
            HashMap::from([("hype-1", 2), ("hype-2", 2), ("hype-3", 2)])
        );
        // Two songs of the mood share the clips evenly, and a clip gets the same song every time.
        let (home, library) = folder(
            "select-two",
            &[
                ("s-1", &["serious"]),
                ("s-2", &["serious"]),
                ("h-1", &["hype"]),
            ],
        );
        let songs = run(&home, &library, &[Mood::Serious; 9]);
        let mut counts: Vec<usize> = uses(&songs).values().copied().collect();
        counts.sort();
        assert_eq!(counts, [4, 5]);
        assert!(!songs.contains(&"h-1".to_string()));
        let again = clip("clip-0");
        assert_eq!(
            choose(&home, &library, &again, Mood::Serious, &[]),
            choose(&home, &library, &again, Mood::Serious, &[])
        );
    }

    #[test]
    fn a_mood_the_folder_has_no_song_for_falls_back_to_the_nearest_mood_and_never_to_hype_while_a_calm_song_is_left(
    ) {
        let pick = |songs: &[(&str, &[&str])], mood: Mood| {
            let (home, library) = folder("select-fallback", songs);
            choose(&home, &library, &clip("x"), mood, &[])
                .unwrap()
                .track
                .id
                .clone()
        };
        let all: &[(&str, &[&str])] = &[
            ("hype", &["hype"]),
            ("inspiring", &["inspiring"]),
            ("emotional", &["emotional"]),
            ("serious", &["serious"]),
            ("chill", &["chill"]),
            ("funny", &["funny"]),
        ];
        let without = |gone: &[&str]| {
            all.iter()
                .copied()
                .filter(|(id, _)| !gone.contains(id))
                .collect::<Vec<_>>()
        };
        // Each mood with its own song takes it.
        for mood in Mood::ALL {
            assert_eq!(pick(all, mood), mood.name());
        }
        // The written-down order: serious, emotional and chill lean on each other, hype and inspiring on each other, funny goes to chill, then hype.
        assert_eq!(pick(&without(&["serious"]), Mood::Serious), "emotional");
        assert_eq!(pick(&without(&["emotional"]), Mood::Emotional), "serious");
        assert_eq!(pick(&without(&["chill"]), Mood::Chill), "emotional");
        assert_eq!(pick(&without(&["hype"]), Mood::Hype), "inspiring");
        assert_eq!(pick(&without(&["inspiring"]), Mood::Inspiring), "hype");
        assert_eq!(pick(&without(&["funny"]), Mood::Funny), "chill");
        assert_eq!(pick(&without(&["funny", "chill"]), Mood::Funny), "hype");
        // Without serious or emotional songs, a serious or emotional clip goes to chill, never to a hype or phonk song.
        for mood in [Mood::Serious, Mood::Emotional] {
            assert_eq!(pick(&without(&["serious", "emotional"]), mood), "chill");
        }
        // A song tagged hype and chill is not taken for such a clip while a chill song that is not hype is there.
        let both: &[(&str, &[&str])] = &[
            ("phonk", &["hype", "chill"]),
            ("quiet", &["chill"]),
            ("drive", &["hype", "inspiring"]),
        ];
        for mood in [Mood::Serious, Mood::Emotional] {
            assert_eq!(pick(both, mood), "quiet");
        }
        // Only hype and inspiring songs (or untagged files, which are that): any of them is still better than no music.
        let driving: &[(&str, &[&str])] =
            &[("a", &["hype", "inspiring"]), ("b", &["hype", "inspiring"])];
        for mood in Mood::ALL {
            assert!(
                ["a", "b"].contains(&pick(driving, mood).as_str()),
                "{mood:?}"
            );
        }
    }

    #[test]
    fn only_the_folders_songs_are_chosen_and_no_songs_is_no_music() {
        let (home, library) = folder("select-mine", &[("a", &["hype"]), ("b", &["chill"])]);
        let mut with_bed = library.clone();
        let mut bed = library.tracks[0].clone();
        (bed.mine, bed.track.id) = (false, "shipped-bed".into());
        with_bed.tracks.insert(0, bed.clone());
        for mood in Mood::ALL {
            for number in 0..10 {
                assert!(
                    choose(
                        &home,
                        &with_bed,
                        &clip(&format!("clip-{number}")),
                        mood,
                        &[]
                    )
                    .unwrap()
                    .mine
                );
            }
        }
        let beds = Library { tracks: vec![bed] };
        assert!(choose(&home, &beds, &clip("x"), Mood::Hype, &[]).is_none());
        assert!(bed_for(&home, &beds, &clip("x"), Mood::Hype, &[]).is_none());
        assert!(choose(&home, &Library::default(), &clip("x"), Mood::Hype, &[]).is_none());
        // One song: every clip has it.
        let (home, one) = folder("select-one", &[("only", &["chill"])]);
        assert_eq!(
            uses(&run(&home, &one, &[Mood::Serious; 3])),
            HashMap::from([("only", 3)])
        );
    }

    /// Sets what listening to the file of `song` found, as if it had been listened to (the files are not real sound): the file gets a content
    /// of its own, so that it has its own place in the cache.
    fn heard(home: &Path, library: &Library, song: &str, drop: Option<f64>, seconds: f64) {
        use sha2::{Digest, Sha256};
        let file = &library.find(song).unwrap().path;
        std::fs::write(file, format!("the sound of {song}")).unwrap();
        let digest: String = Sha256::digest(std::fs::read(file).unwrap())[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let found = Analysis {
            bpm: 100.0,
            beats: vec![],
            seconds,
            drop,
        };
        std::fs::create_dir_all(home.join("music-cache")).unwrap();
        std::fs::write(
            home.join("music-cache").join(format!("{digest}-v2.json")),
            serde_json::to_string(&found).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn a_song_whose_drop_can_land_near_the_peak_comes_before_one_whose_drop_would_play_far_from_it()
    {
        let (home, library) = folder(
            "select-drop",
            &[
                ("early", &["serious"]),
                ("late", &["serious"]),
                ("flat", &["serious"]),
            ],
        );
        // A clip with its strongest line 60% in: a drop at 3 s cannot be put there (the song would have to start before its start), one
        // 22 s after the line's own time in the song can, and a song with no drop is not held against.
        let mut clip = clip("a-clip");
        clip.scorecard.as_mut().unwrap().peak_at = Some(0.6);
        clip.kept.truncate(1);
        clip.kept[0].end = clip.kept[0].start + 30.0;
        let peak_seconds = 0.6 * clip.seconds();
        assert_eq!(clip.seconds(), 30.0);
        heard(&home, &library, "early", Some(3.0), LISTEN_SECONDS);
        heard(
            &home,
            &library,
            "late",
            Some(peak_seconds + 22.0),
            LISTEN_SECONDS,
        );
        heard(&home, &library, "flat", None, LISTEN_SECONDS);
        let mut used: Vec<String> = Vec::new();
        for _ in 0..6 {
            let song = choose(&home, &library, &clip, Mood::Serious, &used).unwrap();
            assert_ne!(song.track.id, "early");
            used.push(song.track.id.clone());
        }
        assert!(
            used.iter().any(|song| song == "late") && used.iter().any(|song| song == "flat"),
            "{used:?}"
        );
        // With no song that can line up, it is the least used one as before.
        let (home, library) = folder("select-drop-none", &[("early", &["serious"])]);
        heard(&home, &library, "early", Some(3.0), LISTEN_SECONDS);
        assert_eq!(
            choose(&home, &library, &clip, Mood::Serious, &[])
                .unwrap()
                .track
                .id,
            "early"
        );
    }

    #[test]
    fn a_song_is_started_where_its_drop_meets_the_peak_and_a_longer_song_than_was_heard_is_not_taken_to_end_there(
    ) {
        let found = |drop, seconds| Analysis {
            bpm: 120.0,
            beats: vec![],
            seconds,
            drop,
        };
        // A 40 s clip that peaks 30% in (12 s): the drop at 40 s plays at 12 s, so the clip starts 28 s in.
        assert_eq!(offset_for(&found(Some(40.0), 100.0), 40.0, 0.3), 28.0);
        // A drop earlier than the peak cannot be put there: the track starts at its start.
        assert_eq!(offset_for(&found(Some(5.0), 100.0), 40.0, 0.3), 0.0);
        // No drop: the start of the track. A track listened to whole that would end before the clip does: the latest start that fills the clip.
        assert_eq!(offset_for(&found(None, 100.0), 40.0, 0.3), 0.0);
        assert_eq!(offset_for(&found(Some(98.0), 100.0), 40.0, 0.3), 60.0);
        // Only the first LISTEN_SECONDS of a longer track are listened to: it goes on past what was heard, so the start is not held back.
        // Listening comes out a few milliseconds short of that (119.979 s), which is the same.
        for heard in [LISTEN_SECONDS, 119.979] {
            assert_eq!(offset_for(&found(Some(118.0), heard), 40.0, 0.3), 106.0);
            assert_eq!(
                offset_for(&found(Some(102.1), heard), 38.6, 0.3),
                102.1 - 0.3 * 38.6
            );
        }
        // A track that really is a little under two minutes ends there.
        assert_eq!(offset_for(&found(Some(110.0), 110.0), 40.0, 0.3), 70.0);
    }

    #[test]
    fn a_bed_is_a_song_at_the_moods_level_for_the_clips_language_and_the_card_follows_it() {
        let (home, library) = folder("select-level", &[("a", &["hype"]), ("b", &["serious"])]);
        let english = clip("a-clip");
        let mut hindi = english.clone();
        hindi.video.language = "hi".into();
        for (mood, usual, in_hindi) in [(Mood::Hype, -6.0, -11.0), (Mood::Serious, -11.0, -13.0)] {
            let (en, hi) = (
                bed_for(&home, &library, &english, mood, &[]).unwrap(),
                bed_for(&home, &library, &hindi, mood, &[]).unwrap(),
            );
            assert_eq!(
                (en.mood, en.level, en.song.clone()),
                (Some(mood), usual, None)
            );
            assert_eq!(
                (hi.mood, hi.level, hi.track.as_str()),
                (Some(mood), in_hindi, en.track.as_str())
            );
        }
        // The card's Instagram volume is worked from the bed's level, so it is lower for the Hindi clip.
        let volume = |clip: &ClipFile| {
            let mut with_music = clip.clone();
            with_music
                .set_music(bed_for(&home, &library, clip, Mood::Hype, &[]).unwrap())
                .unwrap();
            crate::music::card::for_clip(&home, &with_music)
                .unwrap()
                .volume
        };
        assert_eq!((volume(&english), volume(&hindi)), (50, 30));
    }
}
