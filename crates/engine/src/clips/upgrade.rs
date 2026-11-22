//! Keeping old clip files open: each version of the format knows how to become
//! the next one, so a file made years ago is upgraded one step at a time.
//!
//! Version 0 is the prototype's clip, bundled with what it needs to be read
//! (see [`super::prototype`]). Version 1 is the first real format. When the
//! format changes, VERSION goes up by one and one step is added here that
//! turns a file of the old version into one of the new.

use anyhow::Result;
use serde_json::Value;

use super::{prototype, VERSION};
use crate::problem::{Code, Problem};

/// How a file of version `from` becomes one of version `from + 1`.
pub struct Upgrade {
    pub from: u32,
    pub run: fn(Value) -> Result<Value>,
}

/// Every step there is, in no particular order.
const STEPS: &[Upgrade] = &[Upgrade { from: 0, run: prototype::to_version_1 }];

/// `file` as a file of the current version.
pub fn upgrade(file: Value) -> Result<Value> {
    upgrade_with(file, STEPS, VERSION)
}

fn upgrade_with(mut file: Value, steps: &[Upgrade], current: u32) -> Result<Value> {
    loop {
        let version = file.get("version").and_then(Value::as_u64).ok_or_else(|| Problem::new(Code::BadFile, "This is not a clip file: it does not say which version of the format it is.").fix("Make the clip again."))?;
        if version == u64::from(current) {
            return Ok(file);
        }
        if version > u64::from(current) {
            return Err(Problem::new(Code::BadFile, format!("This clip file was made by a newer Clipkit (format version {version}; this one reads up to {current}).")).fix("Update Clipkit to open it.").into());
        }
        let step = steps.iter().find(|step| u64::from(step.from) == version).ok_or_else(|| Problem::new(Code::BadFile, format!("This clip file is from format version {version}, which Clipkit can no longer upgrade.")).fix("Make the clip again."))?;
        file = (step.run)(file)?;
        // A step that does not move the file on by exactly one version would loop for ever or skip one.
        if file.get("version").and_then(Value::as_u64) != Some(u64::from(step.from) + 1) {
            return Err(Problem::new(Code::Unexpected, format!("The upgrade from format version {version} did not produce version {}.", step.from + 1)).into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::made;
    use super::*;
    use serde_json::json;

    /// A made-up change to the format: version 2 calls the title "headline".
    fn to_two(mut file: Value) -> Result<Value> {
        let hook = file.as_object_mut().and_then(|fields| fields.remove("hook")).unwrap_or_default();
        file["headline"] = hook;
        file["version"] = json!(2);
        Ok(file)
    }

    #[test]
    fn a_file_of_the_current_version_is_left_alone() {
        let file = serde_json::to_value(made()).unwrap();
        assert_eq!(upgrade(file.clone()).unwrap(), file);
    }

    #[test]
    fn an_old_file_is_upgraded_one_step_at_a_time() {
        let steps = [Upgrade { from: 1, run: to_two }, Upgrade { from: 2, run: |mut file| {
            file["version"] = json!(3);
            file["steps"] = json!([]);
            Ok(file)
        } }];
        let one = serde_json::to_value(made()).unwrap();
        let three = upgrade_with(one.clone(), &steps, 3).unwrap();
        assert_eq!((three["version"].clone(), three["headline"]["lines"].clone()), (json!(3), one["hook"]["lines"].clone()));
        assert!(three.get("hook").is_none());
        // A file already at version 2 only takes the last step.
        let two = to_two(one).unwrap();
        assert_eq!(upgrade_with(two, &steps, 3).unwrap()["version"], json!(3));
    }

    #[test]
    fn a_file_that_cannot_be_upgraded_is_refused_in_plain_words() {
        let problem = |file: Value, steps: &[Upgrade], current| Problem::of(&upgrade_with(file, steps, current).unwrap_err());
        let new = problem(json!({"version": 5}), &[], 1);
        assert_eq!(new.code, Code::BadFile);
        assert!(new.message.contains("newer Clipkit") && new.fix.unwrap().contains("Update"));
        assert!(problem(json!({"version": 1}), &[], 2).message.contains("can no longer upgrade"));
        assert!(problem(json!({"title": "no version"}), &[], 1).message.contains("not a clip file"));
        // A step that forgets to change the version cannot send the upgrade round in circles.
        assert_eq!(problem(json!({"version": 1}), &[Upgrade { from: 1, run: Ok }], 2).code, Code::Unexpected);
    }
}
