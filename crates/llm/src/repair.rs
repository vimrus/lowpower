use app_core::CoreResult;

use crate::protocol_decoder;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairRequest {
    pub raw_output: String,
    pub schema: String,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairResponse {
    pub repaired: bool,
    pub payload: String,
}

pub fn build_repair_prompt(request: &RepairRequest) -> String {
    let errors = if request.errors.is_empty() {
        "[]".to_owned()
    } else {
        request.errors.join("\n")
    };
    format!(
        concat!(
            "你是 Growthing 的格式修复器。只能修复输出格式，不能新增事实。\n",
            "只输出扁平对象，不要解释。\n",
            "协议: {{\"repaired\":true,\"payload\":\"{{...}}\"}}\n\n",
            "SCHEMA:\n{schema}\n\n",
            "RAW_OUTPUT:\n{raw_output}\n\n",
            "ERRORS:\n{errors}\n"
        ),
        schema = request.schema,
        raw_output = request.raw_output,
        errors = errors
    )
}

pub fn parse_repair_output(output: &str) -> CoreResult<RepairResponse> {
    let value = protocol_decoder::parse_structured_output(output)?;

    let repaired = value
        .get("repaired")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let payload = value
        .get("payload")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();

    Ok(RepairResponse { repaired, payload })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_repair_prompt_with_errors() {
        let prompt = build_repair_prompt(&RepairRequest {
            raw_output: "broken".to_owned(),
            schema: "{\"kind\":\"analysis\"}".to_owned(),
            errors: vec!["missing kind".to_owned()],
        });
        assert!(prompt.contains("RAW_OUTPUT"));
        assert!(prompt.contains("missing kind"));
    }

    #[test]
    fn parses_repair_output() {
        let response = parse_repair_output(
            "{\"repaired\":true,\"payload\":\"{\\\"kind\\\":\\\"analysis\\\"}\"}",
        )
        .expect("repair");
        assert!(response.repaired);
        assert_eq!(response.payload, "{\"kind\":\"analysis\"}");
    }
}
