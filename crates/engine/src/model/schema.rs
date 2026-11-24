//! Checks a model's reply against the JSON schema it was given.
//!
//! Covers the parts of JSON Schema that Clipkit's own schemas use: `type`,
//! `enum`, `properties`, `required`, `additionalProperties: false`, `items`,
//! and the minimum/maximum bounds on numbers, strings and arrays.

use serde_json::Value;

/// `Ok` when `value` matches `schema`; otherwise the first mismatch, worded
/// so it can be sent back to the model.
pub fn check(schema: &Value, value: &Value) -> Result<(), String> {
    check_at(schema, value, "reply")
}

fn check_at(schema: &Value, value: &Value, path: &str) -> Result<(), String> {
    if let Some(expected) = schema.get("type") {
        let names: Vec<&str> = match expected {
            Value::String(name) => vec![name.as_str()],
            Value::Array(names) => names.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        if !names.is_empty() && !names.iter().any(|name| has_type(value, name)) {
            return Err(format!("{path} must be {}", names.join(" or ")));
        }
    }
    if let Some(options) = schema.get("enum").and_then(Value::as_array) {
        if !options.contains(value) {
            let listed: Vec<String> = options.iter().map(Value::to_string).collect();
            return Err(format!("{path} must be one of {}", listed.join(", ")));
        }
    }
    if let Some(number) = value.as_f64() {
        if let Some(min) = schema.get("minimum").and_then(Value::as_f64) {
            if number < min {
                return Err(format!("{path} must be at least {min}"));
            }
        }
        if let Some(max) = schema.get("maximum").and_then(Value::as_f64) {
            if number > max {
                return Err(format!("{path} must be at most {max}"));
            }
        }
    }
    if let Some(text) = value.as_str() {
        let length = text.chars().count() as u64;
        if schema
            .get("minLength")
            .and_then(Value::as_u64)
            .is_some_and(|min| length < min)
        {
            return Err(format!("{path} is too short"));
        }
        if schema
            .get("maxLength")
            .and_then(Value::as_u64)
            .is_some_and(|max| length > max)
        {
            return Err(format!("{path} is too long"));
        }
    }
    if let Some(items) = value.as_array() {
        let count = items.len() as u64;
        if schema
            .get("minItems")
            .and_then(Value::as_u64)
            .is_some_and(|min| count < min)
        {
            return Err(format!("{path} has too few items"));
        }
        if schema
            .get("maxItems")
            .and_then(Value::as_u64)
            .is_some_and(|max| count > max)
        {
            return Err(format!("{path} has too many items"));
        }
        if let Some(item_schema) = schema.get("items") {
            for (index, item) in items.iter().enumerate() {
                check_at(item_schema, item, &format!("{path}[{index}]"))?;
            }
        }
    }
    if let Some(object) = value.as_object() {
        let properties = schema.get("properties").and_then(Value::as_object);
        for name in schema
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !object.contains_key(name) {
                return Err(format!("{path}.{name} is missing"));
            }
        }
        for (name, item) in object {
            match properties.and_then(|properties| properties.get(name)) {
                Some(property_schema) => {
                    check_at(property_schema, item, &format!("{path}.{name}"))?
                }
                None if schema.get("additionalProperties") == Some(&Value::Bool(false)) => {
                    return Err(format!("{path}.{name} is not an allowed field"));
                }
                None => {}
            }
        }
    }
    Ok(())
}

fn has_type(value: &Value, name: &str) -> bool {
    match name {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        "number" => value.is_number(),
        // 3.0 counts as an integer, as it does in JSON Schema.
        "integer" => value.as_f64().is_some_and(|number| number.fract() == 0.0),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn clip_schema() -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["clips"],
            "properties": {
                "clips": {
                    "type": "array",
                    "minItems": 1,
                    "items": {
                        "type": "object",
                        "required": ["first", "last", "score", "category"],
                        "properties": {
                            "first": {"type": "integer", "minimum": 0},
                            "last": {"type": "integer", "minimum": 0},
                            "score": {"type": "number", "minimum": 0, "maximum": 10},
                            "category": {"enum": ["funny", "fail"]},
                            "title": {"type": "string", "maxLength": 20}
                        }
                    }
                }
            }
        })
    }

    #[test]
    fn accepts_a_matching_reply() {
        let reply = json!({"clips": [{"first": 3, "last": 9, "score": 8.5, "category": "funny", "title": "Short title"}]});
        assert_eq!(check(&clip_schema(), &reply), Ok(()));
    }

    #[test]
    fn names_the_field_that_is_wrong() {
        let cases = [
            (json!({"clips": []}), "reply.clips has too few items"),
            (
                json!({"clips": [{"first": 3, "last": 9, "score": 8}]}),
                "reply.clips[0].category is missing",
            ),
            (
                json!({"clips": [{"first": 3.5, "last": 9, "score": 8, "category": "fail"}]}),
                "reply.clips[0].first must be integer",
            ),
            (
                json!({"clips": [{"first": 3, "last": 9, "score": 11, "category": "fail"}]}),
                "reply.clips[0].score must be at most 10",
            ),
            (
                json!({"clips": [{"first": 3, "last": 9, "score": 8, "category": "sad"}]}),
                "reply.clips[0].category must be one of \"funny\", \"fail\"",
            ),
            (
                json!({"clips": [{"first": 1, "last": 2, "score": 1, "category": "fail", "title": "A title that is far too long"}]}),
                "reply.clips[0].title is too long",
            ),
            (
                json!({"clips": [{"first": 1, "last": 2, "score": 1, "category": "fail"}], "note": "hi"}),
                "reply.note is not an allowed field",
            ),
            (json!("clips"), "reply must be object"),
        ];
        for (reply, expected) in cases {
            assert_eq!(check(&clip_schema(), &reply), Err(expected.to_string()));
        }
    }
}
