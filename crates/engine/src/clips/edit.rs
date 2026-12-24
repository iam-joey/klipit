//! Edits as steps: every change to a clip file is a small step recorded on
//! the file, holding what each changed place said before and after, so that
//! undo gives back exactly what was there.
//!
//! A place in the file is named by a path such as `/words/12/fix` or
//! `/hook/highlight`. Setting a place to nothing removes it. A step may change
//! several places at once, so that two things that must agree (the kept parts
//! and the cuts between them) change together or not at all.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{check, ClipFile};
use crate::problem::{Code, Problem};

/// One place in the file, and what it said before and after.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    /// Where, as a JSON pointer: "/words/12/fix"
    pub path: String,
    /// `None` when the place was empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Value>,
}

/// What one edit changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub changes: Vec<Change>,
}

/// Places in the file that an edit may not touch: the history is only ever
/// changed by making and undoing edits, and the version only by upgrading.
const OFF_LIMITS: [&str; 2] = ["/steps", "/version"];

fn cannot(message: impl Into<String>) -> anyhow::Error {
    Problem::new(Code::BadInput, message).into()
}

/// Puts `value` at `path` in `document` (removing the place when it is `None`)
/// and returns what was there.
fn put(document: &mut Value, path: &str, value: Option<Value>) -> Result<Option<Value>> {
    if OFF_LIMITS.iter().any(|place| {
        path.strip_prefix(place)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }) {
        return Err(cannot(format!(
            "The place {path} in a clip file cannot be edited."
        )));
    }
    let (parent, last) = path
        .rsplit_once('/')
        .filter(|_| path.starts_with('/'))
        .ok_or_else(|| cannot(format!("\"{path}\" does not name a place in a clip file.")))?;
    let last = last.replace("~1", "/").replace("~0", "~");
    let missing = || cannot(format!("There is nothing at {path} to change."));
    match document.pointer_mut(parent).ok_or_else(missing)? {
        Value::Object(fields) => Ok(match value {
            Some(value) => fields.insert(last, value),
            None => fields.remove(&last),
        }),
        Value::Array(items) => {
            let slot = last
                .parse::<usize>()
                .ok()
                .and_then(|index| items.get_mut(index))
                .ok_or_else(missing)?;
            // An item of a list is replaced, never added or taken out; the whole list is set for that.
            let value = value.ok_or_else(|| {
                cannot(format!(
                    "An item of a list cannot be removed on its own: {path}."
                ))
            })?;
            Ok(Some(std::mem::replace(slot, value)))
        }
        _ => Err(missing()),
    }
}

/// Where the file keeps the studio choice it was styled with.
pub const STUDIO_CHOICE: &str = "/studio_choice";
/// The parts of the file that say how a clip looks and sounds: an edit of one of them is not what the recorded studio choice was.
const LOOK_PLACES: [&str; 8] = [
    "/recipe",
    "/captions",
    "/effects",
    "/music",
    "/parts",
    "/layout_settings",
    "/zooms",
    "/sounds",
];

impl ClipFile {
    /// Puts `text` as the Instagram post caption, as one edit that can be undone. Says whether it changed anything.
    pub fn set_post(&mut self, text: &str) -> Result<bool> {
        let text = text.trim();
        if self.post.as_deref() == Some(text) {
            return Ok(false);
        }
        self.edit(vec![(
            "/post".into(),
            Some(Value::String(text.to_string())),
        )])?;
        Ok(true)
    }

    /// The file with `changes` made, in order, to the places they name; the
    /// file itself when they leave it broken is not touched.
    fn with(
        &self,
        changes: impl Iterator<Item = (String, Option<Value>)>,
    ) -> Result<(Self, Vec<Change>)> {
        let mut document = serde_json::to_value(self)?;
        let mut made = Vec::new();
        for (path, after) in changes {
            let before = put(&mut document, &path, after.clone())?;
            made.push(Change {
                path,
                before,
                after,
            });
        }
        let edited: Self = serde_json::from_value(document).map_err(|error| {
            Problem::new(
                Code::BadInput,
                "That change does not fit what a clip file holds.",
            )
            .detail(error.to_string())
        })?;
        if let Some(reason) = check::broken(&edited) {
            return Err(Problem::new(
                Code::BadInput,
                format!("That change would break the clip: {reason}."),
            )
            .into());
        }
        Ok((edited, made))
    }

    /// Makes one edit: sets each place to its new value, and records the step.
    /// A change that would leave the clip broken is refused and nothing changes.
    pub fn edit(&mut self, mut places: Vec<(String, Option<Value>)>) -> Result<()> {
        // An edit of how the clip looks makes the studio choice recorded on it stale, unless the edit is the studio putting a choice on; undoing the edit
        // brings the record back with the rest.
        let restyles = places.iter().any(|(path, _)| {
            LOOK_PLACES.iter().any(|place| {
                path == place
                    || path
                        .strip_prefix(place)
                        .is_some_and(|rest| rest.starts_with('/'))
            })
        });
        if restyles
            && self.studio_choice.is_some()
            && places.iter().all(|(path, _)| path != STUDIO_CHOICE)
        {
            places.push((STUDIO_CHOICE.into(), None));
        }
        let (mut edited, changes) = self.with(places.into_iter())?;
        edited.steps.push(Step { changes });
        *self = edited;
        Ok(())
    }

    /// Takes back the last step, giving back exactly what the file said before it.
    pub fn undo(&mut self) -> Result<Option<Step>> {
        let Some(step) = self.steps.last().cloned() else {
            return Ok(None);
        };
        let (mut edited, _) = self.with(
            step.changes
                .iter()
                .rev()
                .map(|change| (change.path.clone(), change.before.clone())),
        )?;
        edited.steps.pop();
        *self = edited;
        Ok(Some(step))
    }

    /// Makes a step that was undone again.
    fn redo(&mut self, step: Step) -> Result<()> {
        let (mut edited, _) = self.with(
            step.changes
                .iter()
                .map(|change| (change.path.clone(), change.after.clone())),
        )?;
        edited.steps.push(step);
        *self = edited;
        Ok(())
    }
}

/// A clip open for editing. What was undone is remembered here, not in the
/// file, so that making a change and undoing it leaves the file exactly as it was.
#[derive(Debug, Clone)]
pub struct Session {
    pub clip: ClipFile,
    undone: Vec<Step>,
}

impl Session {
    pub fn new(clip: ClipFile) -> Self {
        Self {
            clip,
            undone: Vec::new(),
        }
    }

    /// A session on `clip` that has the steps in `undone` waiting to be made again (a chat that is opened again after a restart
    /// keeps them in its own file: they are not in the clip file).
    pub fn resume(clip: ClipFile, undone: Vec<Step>) -> Self {
        Self { clip, undone }
    }

    /// What was undone and can be made again, oldest undo first.
    pub fn undone(&self) -> &[Step] {
        &self.undone
    }

    /// Runs `change` on the clip, which makes edits through the clip's own methods (`add_effect`, `cut_range`...). Those that
    /// make an edit leave nothing to redo, as [`Session::edit`] does.
    pub fn change<T>(&mut self, change: impl FnOnce(&mut ClipFile) -> Result<T>) -> Result<T> {
        let steps = self.clip.steps.len();
        let made = change(&mut self.clip)?;
        if self.clip.steps.len() != steps {
            self.undone.clear();
        }
        Ok(made)
    }

    /// A new change: it can no longer be followed by what was undone before it.
    pub fn edit(&mut self, places: Vec<(String, Option<Value>)>) -> Result<()> {
        self.clip.edit(places)?;
        self.undone.clear();
        Ok(())
    }

    /// Says whether there was anything to undo.
    pub fn undo(&mut self) -> Result<bool> {
        let step = self.clip.undo()?;
        let done = step.is_some();
        self.undone.extend(step);
        Ok(done)
    }

    /// Says whether there was anything to redo.
    pub fn redo(&mut self) -> Result<bool> {
        let Some(step) = self.undone.last().cloned() else {
            return Ok(false);
        };
        self.clip.redo(step)?;
        self.undone.pop();
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::made;
    use super::super::{caption, load, save};
    use super::*;
    use crate::process::scratch;
    use serde_json::json;

    fn set(path: &str, value: Value) -> Vec<(String, Option<Value>)> {
        vec![(path.to_string(), Some(value))]
    }

    #[test]
    fn a_change_is_recorded_as_a_step_and_changes_the_clip() {
        let mut clip = made();
        clip.edit(set("/words/0/fix", json!({"change": "text", "text": "We"})))
            .unwrap();
        assert_eq!(caption(&clip.words[0]), Some("We"));
        let step = &clip.steps[0];
        assert_eq!(
            (
                step.changes[0].before.clone(),
                step.changes[0].after.clone()
            ),
            (None, Some(json!({"change": "text", "text": "We"})))
        );
        // A place can be emptied again.
        clip.edit(vec![("/words/0/fix".into(), None)]).unwrap();
        assert_eq!(clip.words[0].fix, None);
        assert_eq!(clip.steps.len(), 2);
    }

    #[test]
    fn a_change_followed_by_undo_gives_back_exactly_the_same_file() {
        let folder = scratch("clips-undo");
        let (path, clip) = (folder.join("clip.json"), made());
        save(&path, &clip).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();

        let mut session = Session::new(load(&path).unwrap());
        // Several kinds of place: a number, a caption fix, a list, a nested map and one place that was not there.
        for places in [
            set("/words/2/fix", json!({"change": "removed"})),
            set("/hook/highlight", json!([0, 2])),
            set("/captions/style", json!("bold")),
            set("/zooms", json!([{"at": 11.0, "zoom": 1.12}])),
            set("/parts/0/speaker", json!("host")),
            set("/kept/0/start", json!(9.9)),
            set("/layout_settings/gaming", json!({"cap_y": 838})),
        ] {
            session.edit(places).unwrap();
        }
        assert_eq!(session.clip.steps.len(), 7);
        for _ in 0..7 {
            assert!(session.undo().unwrap());
        }
        assert!(!session.undo().unwrap());
        save(&path, &session.clip).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    }

    #[test]
    fn redo_makes_an_undone_change_again_until_a_new_change_is_made() {
        let mut session = Session::new(made());
        session.edit(set("/captions/style", json!("bold"))).unwrap();
        let edited = session.clip.clone();
        assert!(session.undo().unwrap());
        assert_eq!(session.clip.captions.style, "speaker_colour");
        assert!(session.redo().unwrap());
        assert_eq!(session.clip, edited);
        assert!(!session.redo().unwrap());

        session.undo().unwrap();
        session
            .edit(set("/captions/keywords", json!(["wild"])))
            .unwrap();
        assert!(!session.redo().unwrap());
    }

    #[test]
    fn a_step_changes_several_places_together_or_not_at_all() {
        let mut clip = made();
        // Joining the first two kept parts needs one cut fewer: both change in one step.
        let mut kept = serde_json::to_value(&clip.kept).unwrap();
        let end = kept[1]["end"].clone();
        kept[0]["end"] = end;
        kept.as_array_mut().unwrap().remove(1);
        let mut cuts = serde_json::to_value(&clip.cuts).unwrap();
        cuts.as_array_mut().unwrap().remove(0);
        let original = clip.clone();
        clip.edit(vec![
            ("/kept".into(), Some(kept)),
            ("/cuts".into(), Some(cuts)),
        ])
        .unwrap();
        assert_eq!(
            (clip.kept.len(), clip.cuts.len(), clip.steps.len()),
            (2, 1, 1)
        );
        clip.undo().unwrap();
        assert_eq!(clip, original);

        // Changing only one of them leaves the clip broken, so it is refused whole.
        let error = clip
            .edit(vec![("/cuts".into(), Some(json!([])))])
            .unwrap_err();
        let problem = Problem::of(&error);
        assert_eq!(problem.code, Code::BadInput);
        assert!(
            problem
                .message
                .contains("needs 2 cuts between them, but has 0"),
            "{}",
            problem.message
        );
        assert_eq!(clip, original);
    }

    #[test]
    fn edits_that_make_no_sense_are_refused_and_change_nothing() {
        let mut clip = made();
        let original = clip.clone();
        for places in [
            set("/steps", json!([])),
            set("/version", json!(2)),
            set("/words/99/fix", json!({"change": "removed"})),
            set("/nowhere/at/all", json!(1)),
            set("/words/0/colour", json!("red")),
            set("/captions/style", json!(3)),
            set("words", json!(1)),
            vec![("/words/0".into(), None)],
        ] {
            let message = Problem::of(&clip.edit(places.clone()).unwrap_err()).message;
            assert!(!message.is_empty(), "{places:?}");
            assert_eq!(clip, original, "{places:?}");
        }
        assert_eq!(Problem::of(&clip.edit(set("/hook/highlight", json!([40]))).unwrap_err()).message, "That change would break the clip: the hook highlights word 40, but the title has only 4 words.");
    }

    #[test]
    fn undo_with_nothing_to_undo_does_nothing() {
        let mut clip = made();
        assert_eq!(clip.undo().unwrap(), None);
    }

    /// The same check on a clip file made from a real video: set CLIPKIT_REAL_CLIP
    /// to its path and run with `--ignored`.
    #[test]
    #[ignore = "needs a real clip file"]
    fn undo_on_a_real_clip_file_gives_back_the_same_bytes() {
        let path = std::path::PathBuf::from(
            std::env::var("CLIPKIT_REAL_CLIP").expect("CLIPKIT_REAL_CLIP"),
        );
        let before = std::fs::read(&path).unwrap();
        let copy = scratch("clips-real-undo").join("clip.json");
        std::fs::write(&copy, &before).unwrap();
        let mut session = Session::new(load(&copy).unwrap());
        session
            .edit(set("/words/1/fix", json!({"change": "removed"})))
            .unwrap();
        session.edit(set("/hook/highlight", json!([0]))).unwrap();
        session.edit(set("/captions/style", json!("bold"))).unwrap();
        assert_ne!(
            serde_json::to_string(&session.clip).unwrap(),
            String::from_utf8_lossy(&before)
        );
        while session.undo().unwrap() {}
        save(&copy, &session.clip).unwrap();
        assert_eq!(std::fs::read(&copy).unwrap(), before);
    }
}
