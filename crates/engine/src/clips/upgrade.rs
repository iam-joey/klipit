//! Keeping old clip files open: each version of the format knows how to become
//! the next one, so a file made years ago is upgraded one step at a time.
//!
//! Version 0 is the prototype's clip, bundled with what it needs to be read
//! (see [`super::prototype`]). Version 1 is the first real format. Version 2 keeps
//! swear words as said: the clip says what to do about them ([`super::SwearMode`]) and
//! no longer holds the stars. When the
//! format changes, VERSION goes up by one and one step is added here that
//! turns a file of the old version into one of the new.

use anyhow::Result;
use serde_json::{json, Value};

use super::{prototype, VERSION};
use crate::problem::{Code, Problem, OWN_FILE};

/// How a file of version `from` becomes one of version `from + 1`.
pub struct Upgrade {
    pub from: u32,
    pub run: fn(Value) -> Result<Value>,
}

/// Every step there is, in no particular order.
const STEPS: &[Upgrade] = &[
    Upgrade {
        from: 0,
        run: prototype::to_version_1,
    },
    Upgrade {
        from: 1,
        run: to_version_2,
    },
];

/// The step from version 1 to version 2. Version 1 starred swear words by itself and kept the stars as the word's caption.
/// They are taken out, so that a clip shows its words as said unless the person chooses to star them. A caption a person
/// wrote is kept, unless it was a swear too, which version 1 had starred as well and cannot be told from the rest.
fn to_version_2(mut file: Value) -> Result<Value> {
    for word in file
        .get_mut("words")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if word.pointer("/fix/starred").and_then(Value::as_bool) == Some(true) {
            if let Some(fields) = word.as_object_mut() {
                fields.remove("fix");
            }
        }
    }
    file["version"] = json!(2);
    Ok(file)
}

/// `file` as a file of the current version.
pub fn upgrade(file: Value) -> Result<Value> {
    upgrade_with(file, STEPS, VERSION)
}

fn upgrade_with(mut file: Value, steps: &[Upgrade], current: u32) -> Result<Value> {
    loop {
        let version = file.get("version").and_then(Value::as_u64).ok_or_else(|| {
            Problem::new(
                Code::BadFile,
                "This is not a clip file: it does not say which version of the format it is.",
            )
            .fix("Make the clip again.")
            .about(OWN_FILE)
        })?;
        if version == u64::from(current) {
            return Ok(file);
        }
        if version > u64::from(current) {
            return Err(Problem::new(Code::BadFile, format!("This clip file was made by a newer Clipkit (format version {version}; this one reads up to {current}).")).fix("Update Clipkit to open it.").about(OWN_FILE).into());
        }
        let step = steps.iter().find(|step| u64::from(step.from) == version).ok_or_else(|| Problem::new(Code::BadFile, format!("This clip file is from format version {version}, which Clipkit can no longer upgrade.")).fix("Make the clip again.").about(OWN_FILE))?;
        file = (step.run)(file)?;
        // A step that does not move the file on by exactly one version would loop for ever or skip one.
        if file.get("version").and_then(Value::as_u64) != Some(u64::from(step.from) + 1) {
            return Err(Problem::new(
                Code::Unexpected,
                format!(
                    "The upgrade from format version {version} did not produce version {}.",
                    step.from + 1
                ),
            )
            .into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::made;
    use super::*;

    /// A made-up change to the format: version 2 calls the title "headline".
    fn to_two(mut file: Value) -> Result<Value> {
        let hook = file
            .as_object_mut()
            .and_then(|fields| fields.remove("hook"))
            .unwrap_or_default();
        file["headline"] = hook;
        file["version"] = json!(2);
        Ok(file)
    }

    #[test]
    fn a_version_1_clip_loses_the_stars_it_was_given_and_shows_its_words_as_said() {
        let mut one = serde_json::to_value(made()).unwrap();
        one["version"] = json!(1);
        one["captions"].as_object_mut().unwrap().remove("swears");
        one["words"][4]["fix"] = json!({"change": "text", "text": "f***ing", "starred": true});
        one["words"][2]["fix"] = json!({"change": "text", "text": "THAT"});
        one["words"][1]["fix"] = json!({"change": "removed"});
        let new = upgrade(one).unwrap();
        assert_eq!(new["version"], json!(VERSION));
        assert!(new["words"][4].get("fix").is_none());
        assert_eq!(
            new["words"][2]["fix"],
            json!({"change": "text", "text": "THAT"})
        );
        assert_eq!(new["words"][1]["fix"], json!({"change": "removed"}));
        let clip: super::super::ClipFile = serde_json::from_value(new).unwrap();
        assert_eq!(clip.captions.swears, super::super::SwearMode::Show);
        assert_eq!(super::super::caption(&clip.words[4]), Some("fucking"));
    }

    #[test]
    fn a_file_of_the_current_version_is_left_alone() {
        let file = serde_json::to_value(made()).unwrap();
        assert_eq!(upgrade(file.clone()).unwrap(), file);
    }

    #[test]
    fn an_old_file_is_upgraded_one_step_at_a_time() {
        let steps = [
            Upgrade {
                from: 1,
                run: to_two,
            },
            Upgrade {
                from: 2,
                run: |mut file| {
                    file["version"] = json!(3);
                    file["steps"] = json!([]);
                    Ok(file)
                },
            },
        ];
        let mut one = serde_json::to_value(made()).unwrap();
        one["version"] = json!(1);
        let three = upgrade_with(one.clone(), &steps, 3).unwrap();
        assert_eq!(
            (three["version"].clone(), three["headline"]["lines"].clone()),
            (json!(3), one["hook"]["lines"].clone())
        );
        assert!(three.get("hook").is_none());
        // A file already at version 2 only takes the last step.
        let two = to_two(one).unwrap();
        assert_eq!(upgrade_with(two, &steps, 3).unwrap()["version"], json!(3));
    }

    #[test]
    fn a_file_that_cannot_be_upgraded_is_refused_in_plain_words() {
        let problem = |file: Value, steps: &[Upgrade], current| {
            Problem::of(&upgrade_with(file, steps, current).unwrap_err())
        };
        let new = problem(json!({"version": 5}), &[], 1);
        assert_eq!(new.code, Code::BadFile);
        assert!(new.message.contains("newer Clipkit") && new.fix.unwrap().contains("Update"));
        assert!(problem(json!({"version": 1}), &[], 2)
            .message
            .contains("can no longer upgrade"));
        assert!(problem(json!({"title": "no version"}), &[], 1)
            .message
            .contains("not a clip file"));
        // A step that forgets to change the version cannot send the upgrade round in circles.
        assert_eq!(
            problem(json!({"version": 1}), &[Upgrade { from: 1, run: Ok }], 2).code,
            Code::Unexpected
        );
    }
}
