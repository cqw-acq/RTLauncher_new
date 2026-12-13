use serde_json::{self, Value as JsonValue};
use std::collections::HashMap;
pub(super) fn parse_toml(content: &str) -> HashMap<String, JsonValue> {
    let mut result: HashMap<String, JsonValue> = HashMap::new();
    let mut arrays: HashMap<String, Vec<JsonValue>> = HashMap::new();
    let mut current_table: String = String::new();
    let mut current_array: String = String::new();
    let mut current_obj: Option<HashMap<String, JsonValue>> = None;
    let mut multiline_buffer: Option<(String, String)> = None;
    let mut multiline_end_marker: Option<String> = None;
    for line in content.lines() {
        if let Some((key, ref mut buf)) = multiline_buffer.as_mut() {
            let line_trimmed = line.trim();
            if let Some(end_marker) = &multiline_end_marker {
                if line_trimmed.ends_with(end_marker) {
                    let end_idx = line_trimmed.len() - end_marker.len();
                    let remaining = &line_trimmed[..end_idx];
                    if !buf.is_empty() && !buf.ends_with('\n') {
                        buf.push('\n');
                    }
                    buf.push_str(remaining);
                    let final_value = buf.trim().to_string();
                    let value_obj = JsonValue::String(final_value);
                    let key_owned = key.clone();
                    if !current_array.is_empty() && current_obj.is_some() {
                        current_obj.as_mut().unwrap().insert(key_owned, value_obj);
                    } else if !current_table.is_empty() {
                        let entry = result
                            .entry(current_table.clone())
                            .or_insert_with(|| JsonValue::Object(serde_json::Map::new()));
                        if let Some(obj) = entry.as_object_mut() {
                            obj.insert(key_owned, value_obj);
                        }
                    } else {
                        result.insert(key_owned, value_obj);
                    }
                    multiline_buffer = None;
                    multiline_end_marker = None;
                    continue;
                }
            }
            if !buf.is_empty() {
                buf.push('\n');
            }
            buf.push_str(line);
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with("[[") && trimmed.ends_with("]]") {
            if let Some(obj) = current_obj.take() {
                arrays
                    .entry(current_array.clone())
                    .or_insert_with(Vec::new)
                    .push(JsonValue::Object(serde_json::Map::from_iter(
                        obj.into_iter().collect::<Vec<_>>(),
                    )));
            }
            current_array = trimmed[2..trimmed.len() - 2].to_string();
            current_table = String::new();
            current_obj = Some(HashMap::new());
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if let Some(obj) = current_obj.take() {
                arrays
                    .entry(current_array.clone())
                    .or_insert_with(Vec::new)
                    .push(JsonValue::Object(serde_json::Map::from_iter(
                        obj.into_iter().collect::<Vec<_>>(),
                    )));
            }
            current_table = trimmed[1..trimmed.len() - 1].to_string();
            current_array = String::new();
            current_obj = None;
            continue;
        }
        if let Some(eq_pos) = trimmed.find('=') {
            let key = trimmed[..eq_pos].trim().to_string();
            let raw_value = trimmed[eq_pos + 1..].trim();
            if raw_value.starts_with("\"\"\"") {
                let rest = &raw_value[3..];
                if rest.ends_with("\"\"\"") && rest.len() >= 3 {
                    let inner = &rest[..rest.len() - 3];
                    let value = JsonValue::String(inner.trim().to_string());
                    insert_toml_value(
                        &mut result,
                        &mut current_table,
                        &mut current_array,
                        &mut current_obj,
                        key,
                        value,
                    );
                } else {
                    multiline_buffer = Some((key, rest.to_string()));
                    multiline_end_marker = Some("\"\"\"".to_string());
                }
                continue;
            }
            if raw_value.starts_with("'''") {
                let rest = &raw_value[3..];
                if rest.ends_with("'''") && rest.len() >= 3 {
                    let inner = &rest[..rest.len() - 3];
                    let value = JsonValue::String(inner.trim().to_string());
                    insert_toml_value(
                        &mut result,
                        &mut current_table,
                        &mut current_array,
                        &mut current_obj,
                        key,
                        value,
                    );
                } else {
                    multiline_buffer = Some((key, rest.to_string()));
                    multiline_end_marker = Some("'''".to_string());
                }
                continue;
            }
            let value = parse_toml_value(raw_value);
            insert_toml_value(
                &mut result,
                &mut current_table,
                &mut current_array,
                &mut current_obj,
                key,
                value,
            );
        }
    }
    if let Some((key, buf)) = multiline_buffer.take() {
        let value = JsonValue::String(buf.trim().to_string());
        if !current_array.is_empty() && current_obj.is_some() {
            current_obj.as_mut().unwrap().insert(key, value);
        } else if !current_table.is_empty() {
            let entry = result
                .entry(current_table.clone())
                .or_insert_with(|| JsonValue::Object(serde_json::Map::new()));
            if let Some(obj) = entry.as_object_mut() {
                obj.insert(key, value);
            }
        } else {
            result.insert(key, value);
        }
    }
    if let Some(obj) = current_obj.take() {
        arrays
            .entry(current_array.clone())
            .or_insert_with(Vec::new)
            .push(JsonValue::Object(serde_json::Map::from_iter(
                obj.into_iter().collect::<Vec<_>>(),
            )));
    }
    for (k, v) in arrays {
        result.insert(k, JsonValue::Array(v));
    }
    result
}
fn insert_toml_value(
    result: &mut HashMap<String, JsonValue>,
    current_table: &mut String,
    current_array: &mut String,
    current_obj: &mut Option<HashMap<String, JsonValue>>,
    key: String,
    value: JsonValue,
) {
    if !current_array.is_empty() && current_obj.is_some() {
        current_obj.as_mut().unwrap().insert(key, value);
    } else if !current_table.is_empty() {
        let entry = result
            .entry(current_table.clone())
            .or_insert_with(|| JsonValue::Object(serde_json::Map::new()));
        if let Some(obj) = entry.as_object_mut() {
            obj.insert(key, value);
        }
    } else {
        result.insert(key, value);
    }
}
fn parse_toml_value(raw: &str) -> JsonValue {
    let s = raw.trim();
    if s.starts_with('"') && s.ends_with('"') && s.len() >= 2 {
        return JsonValue::String(s[1..s.len() - 1].to_string());
    }
    if s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2 {
        return JsonValue::String(s[1..s.len() - 1].to_string());
    }
    if s == "true" {
        return JsonValue::Bool(true);
    }
    if s == "false" {
        return JsonValue::Bool(false);
    }
    if let Ok(num) = s.parse::<i64>() {
        return JsonValue::Number(serde_json::Number::from(num));
    }
    if let Ok(num) = s.parse::<f64>() {
        if let Some(n) = serde_json::Number::from_f64(num) {
            return JsonValue::Number(n);
        }
    }
    JsonValue::String(s.to_string())
}
