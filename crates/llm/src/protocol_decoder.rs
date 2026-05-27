use std::collections::BTreeMap;

use app_core::{CoreError, CoreResult};
use serde_json::Value;

pub fn parse_structured_output(output: &str) -> CoreResult<Value> {
    // Try raw output first, then cleaned output (stripped of code fences,
    // thinking tags, etc.), then finally key=value fallback.
    if let Ok(value) = parse_json_object(output) {
        return Ok(value);
    }
    let cleaned = clean_llm_output(output);
    if cleaned != output {
        if let Ok(value) = parse_json_object(&cleaned) {
            return Ok(value);
        }
        if let Ok(value) = parse_key_value_object(&cleaned) {
            return Ok(value);
        }
    }
    parse_key_value_object(output)
}

fn clean_llm_output(output: &str) -> String {
    let mut cleaned = output.to_owned();

    // Strip ```json ... ``` or ``` ... ``` code fences
    cleaned = strip_code_fences(&cleaned);

    // Strip <｜end▁of▁thinking｜> /  / <think> / </think> tags
    for tag in &["<｜end▁of▁thinking｜>", "", "<think>", "</think>"] {
        cleaned = cleaned.replace(tag, "");
    }

    let trimmed = cleaned.trim().to_owned();
    trimmed
}

fn strip_code_fences(text: &str) -> String {
    // Remove ```json and ``` markers, keeping the content between them
    let mut result = text.to_owned();
    for fence in &["```json", "```"] {
        if let Some(start) = result.find(fence) {
            let after_start = start + fence.len();
            if let Some(end) = result[after_start..].find("```") {
                let inner = result[after_start..after_start + end].to_owned();
                let before = result[..start].to_owned();
                let after = result[after_start + end + 3..].to_owned();
                result = format!("{before}{inner}{after}");
            }
        }
    }
    result
}

fn parse_json_object(output: &str) -> CoreResult<Value> {
    let trimmed = output.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Llm(
            "llm output did not contain a json object".to_owned(),
        ));
    }

    if let Ok(value) = serde_json::from_str(trimmed) {
        return ensure_json_object(value);
    }

    if let Some(extracted) = extract_first_json_object(trimmed) {
        let value: Value = serde_json::from_str(extracted)
            .map_err(|error| CoreError::Llm(format!("failed to parse json object: {error}")))?;
        return ensure_json_object(value);
    }

    Err(CoreError::Llm(
        "llm output did not contain a flat json object".to_owned(),
    ))
}

fn ensure_json_object(value: Value) -> CoreResult<Value> {
    if !value.is_object() {
        return Err(CoreError::Llm(
            "llm output did not contain a flat json object".to_owned(),
        ));
    }
    Ok(value)
}

fn extract_first_json_object(output: &str) -> Option<&str> {
    for (start, ch) in output.char_indices() {
        if ch != '{' {
            continue;
        }

        let mut depth = 0_u32;
        let mut in_string = false;
        let mut escaped = false;

        for (offset, current) in output[start..].char_indices() {
            if in_string {
                if escaped {
                    escaped = false;
                    continue;
                }
                match current {
                    '\\' => escaped = true,
                    '"' => in_string = false,
                    _ => {}
                }
                continue;
            }

            match current {
                '"' => in_string = true,
                '{' => depth += 1,
                '}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        let end = start + offset + current.len_utf8();
                        return Some(&output[start..end]);
                    }
                }
                _ => {}
            }
        }
    }

    None
}

fn parse_key_value_object(output: &str) -> CoreResult<Value> {
    let mut values = BTreeMap::new();
    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(CoreError::Llm(
                "llm output did not contain a flat json object or key=value protocol".to_owned(),
            ));
        };
        let key = key.trim();
        let value = value.trim();
        if key.is_empty() {
            return Err(CoreError::Llm(
                "llm output did not contain a flat json object or key=value protocol".to_owned(),
            ));
        }
        values.insert(key.to_owned(), parse_scalar(value));
    }

    if values.is_empty() {
        return Err(CoreError::Llm(
            "llm output did not contain a flat json object or key=value protocol".to_owned(),
        ));
    }

    let object = values.into_iter().collect();
    Ok(Value::Object(object))
}

fn parse_scalar(value: &str) -> Value {
    match value {
        "true" | "True" => Value::Bool(true),
        "false" | "False" => Value::Bool(false),
        _ => {
            if let Ok(number) = value.parse::<f64>() {
                if let Some(number) = serde_json::Number::from_f64(number) {
                    return Value::Number(number);
                }
            }
            Value::String(value.to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_flat_json_object() {
        let value = parse_structured_output(
            "{\"kind\":\"analysis\",\"need_clarify\":false,\"confidence\":0.91}",
        )
        .expect("json");
        assert_eq!(value["kind"], "analysis");
        assert_eq!(value["need_clarify"], false);
    }

    #[test]
    fn accepts_key_value_fallback() {
        let value = parse_structured_output("kind=analysis\nneed_clarify=false\nconfidence=0.8")
            .expect("kv");
        assert_eq!(value["kind"], "analysis");
        assert_eq!(value["need_clarify"], false);
        assert_eq!(value["confidence"], 0.8);
    }

    #[test]
    fn accepts_json_with_noise() {
        let value = parse_structured_output(
            "noise\n{\"kind\":\"analysis\",\"need_clarify\":false,\"confidence\":0.91}\ntrailing",
        )
        .expect("noise should be tolerated");
        assert_eq!(value["kind"], "analysis");
        assert_eq!(value["need_clarify"], false);
    }

    #[test]
    fn accepts_json_after_thinking_tags() {
        let value = parse_structured_output(
            "<think>\n需要先想一想\n</think>\n{\"summary\":\"ok\",\"facts\":[],\"assumptions\":[],\"warnings\":[],\"next_steps\":[]}",
        )
        .expect("thinking tags should be tolerated");
        assert_eq!(value["summary"], "ok");
    }

    #[test]
    fn accepts_json_in_markdown_code_fence() {
        let value =
            parse_structured_output("```json\n{\"kind\":\"catalog_request\",\"notes\":[]}\n```")
                .expect("json in code fence");
        assert_eq!(value["kind"], "catalog_request");
    }

    #[test]
    fn accepts_json_in_plain_code_fence() {
        let value = parse_structured_output(
            "```\n{\"kind\":\"catalog_request\",\"notes\":[\"test\"]}\n```",
        )
        .expect("json in plain code fence");
        assert_eq!(value["kind"], "catalog_request");
    }

    #[test]
    fn accepts_json_after_deepseek_think_tags() {
        let value = parse_structured_output(
            " response\n需要思考一下\n\n{\"kind\":\"catalog_request\",\"notes\":[]}",
        )
        .expect("deepseek think tags should be tolerated");
        assert_eq!(value["kind"], "catalog_request");
    }

    #[test]
    fn key_value_in_code_fence() {
        let value = parse_structured_output("```\nkind=analysis\nconfidence=0.9\n```")
            .expect("kv in code fence");
        assert_eq!(value["kind"], "analysis");
        assert_eq!(value["confidence"], 0.9);
    }
}
