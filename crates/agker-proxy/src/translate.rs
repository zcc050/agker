//! Wire-protocol translation. Pure functions, no I/O.
//!
//! The single upstream wire is OpenAI Chat; every other protocol is translated
//! to and from it. Tool calling is reduced to the OpenAI `tools`/`tool_calls`
//! model (Anthropic `input_schema` → JSON schema parameters), which is enough
//! for the common tool loop.

use serde_json::{Map, Value, json};

/// Anthropic Messages request → OpenAI Chat Completions request body.
pub fn anthropic_to_openai(req: &Value) -> Result<Value, String> {
    let mut messages: Vec<Value> = Vec::new();

    if let Some(system) = req.get("system") {
        let text = system_text(system);
        if !text.is_empty() {
            messages.push(json!({ "role": "system", "content": text }));
        }
    }

    let input = req
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(|| "missing `messages` array".to_string())?;

    for message in input {
        let role = message
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("user");
        match message.get("content") {
            Some(Value::String(text)) => {
                messages.push(json!({ "role": role, "content": text }));
            }
            Some(Value::Array(blocks)) => {
                if role == "assistant" {
                    push_assistant_blocks(&mut messages, blocks);
                } else {
                    push_user_blocks(&mut messages, role, blocks);
                }
            }
            _ => {}
        }
    }

    if messages.is_empty() {
        return Err("request produced no chat messages".to_string());
    }

    let mut out = Map::new();
    out.insert(
        "model".into(),
        req.get("model")
            .cloned()
            .unwrap_or(Value::String(String::new())),
    );
    out.insert("messages".into(), Value::Array(messages));
    for key in ["max_tokens", "temperature", "top_p", "stream"] {
        if let Some(value) = req.get(key) {
            out.insert(key.into(), value.clone());
        }
    }
    if let Some(stop) = req.get("stop_sequences") {
        out.insert("stop".into(), stop.clone());
    }
    if let Some(tools) = req.get("tools").and_then(Value::as_array) {
        let functions: Vec<Value> = tools
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.get("name").cloned().unwrap_or(Value::String(String::new())),
                        "description": tool.get("description").cloned().unwrap_or(Value::String(String::new())),
                        "parameters": tool
                            .get("input_schema")
                            .cloned()
                            .unwrap_or_else(|| json!({ "type": "object" })),
                    }
                })
            })
            .collect();
        if !functions.is_empty() {
            out.insert("tools".into(), Value::Array(functions));
        }
    }

    Ok(Value::Object(out))
}

fn push_assistant_blocks(messages: &mut Vec<Value>, blocks: &[Value]) {
    let mut text = String::new();
    let mut tool_calls: Vec<Value> = Vec::new();
    for block in blocks {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(fragment) = block.get("text").and_then(Value::as_str) {
                    text.push_str(fragment);
                }
            }
            Some("tool_use") => {
                let id = block.get("id").and_then(Value::as_str).unwrap_or("");
                let name = block.get("name").and_then(Value::as_str).unwrap_or("");
                let input = block.get("input").cloned().unwrap_or_else(|| json!({}));
                let arguments = serde_json::to_string(&input).unwrap_or_else(|_| "{}".to_string());
                tool_calls.push(json!({
                    "id": id,
                    "type": "function",
                    "function": { "name": name, "arguments": arguments }
                }));
            }
            _ => {}
        }
    }

    let mut message = Map::new();
    message.insert("role".into(), json!("assistant"));
    if text.is_empty() {
        message.insert("content".into(), Value::Null);
    } else {
        message.insert("content".into(), Value::String(text));
    }
    if !tool_calls.is_empty() {
        message.insert("tool_calls".into(), Value::Array(tool_calls));
    }
    messages.push(Value::Object(message));
}

fn push_user_blocks(messages: &mut Vec<Value>, role: &str, blocks: &[Value]) {
    let mut text = String::new();
    // Tool results become separate `role: tool` turns in the OpenAI wire.
    let mut tool_messages: Vec<Value> = Vec::new();
    for block in blocks {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(fragment) = block.get("text").and_then(Value::as_str) {
                    text.push_str(fragment);
                }
            }
            Some("tool_result") => {
                let id = block
                    .get("tool_use_id")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let content = tool_result_text(block);
                tool_messages.push(json!({
                    "role": "tool",
                    "tool_call_id": id,
                    "content": content
                }));
            }
            _ => {}
        }
    }
    messages.extend(tool_messages);
    if !text.is_empty() {
        messages.push(json!({ "role": role, "content": text }));
    }
}

/// OpenAI Chat Completions response → Anthropic Messages response.
pub fn openai_to_anthropic(resp: &Value, requested_model: &str) -> Value {
    let mut content: Vec<Value> = Vec::new();
    let mut stop_reason = "end_turn";

    let (input_tokens, output_tokens) = resp
        .get("usage")
        .map(|usage| {
            (
                usage
                    .get("prompt_tokens")
                    .and_then(Value::as_i64)
                    .unwrap_or(0),
                usage
                    .get("completion_tokens")
                    .and_then(Value::as_i64)
                    .unwrap_or(0),
            )
        })
        .unwrap_or((0, 0));

    if let Some(choice) = resp.get("choices").and_then(|c| c.get(0)) {
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            stop_reason = map_stop_reason(reason);
        }
        if let Some(message) = choice.get("message") {
            if let Some(text) = message.get("content").and_then(Value::as_str)
                && !text.is_empty()
            {
                content.push(json!({ "type": "text", "text": text }));
            }
            if let Some(tool_calls) = message.get("tool_calls").and_then(Value::as_array) {
                for call in tool_calls {
                    let id = call.get("id").and_then(Value::as_str).unwrap_or("");
                    let function = call.get("function");
                    let name = function
                        .and_then(|f| f.get("name"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let arguments = function
                        .and_then(|f| f.get("arguments"))
                        .and_then(Value::as_str)
                        .unwrap_or("{}");
                    let input = serde_json::from_str(arguments).unwrap_or_else(|_| json!({}));
                    content.push(json!({
                        "type": "tool_use",
                        "id": id,
                        "name": name,
                        "input": input
                    }));
                    stop_reason = "tool_use";
                }
            }
        }
    }

    let id = format!(
        "msg_{}",
        resp.get("id").and_then(Value::as_str).unwrap_or("agker")
    );
    let model = if requested_model.is_empty() {
        resp.get("model")
            .cloned()
            .unwrap_or(Value::String(String::new()))
    } else {
        Value::String(requested_model.to_string())
    };

    json!({
        "id": id,
        "type": "message",
        "role": "assistant",
        "model": model,
        "content": content,
        "stop_reason": stop_reason,
        "stop_sequence": Value::Null,
        "usage": { "input_tokens": input_tokens, "output_tokens": output_tokens }
    })
}

/// OpenAI Chat SSE body → Anthropic Messages SSE body.
///
/// The upstream body is read in full first, so this is a re-encoding rather than
/// a live pipe; the ordering of events is what clients depend on.
pub fn chat_sse_to_anthropic_sse(bytes: &[u8], requested_model: &str) -> String {
    let payload = String::from_utf8_lossy(bytes);
    let mut deltas: Vec<String> = Vec::new();
    let mut finish_reason: Option<String> = None;
    let mut first_id: Option<String> = None;
    let mut upstream_model: Option<String> = None;
    let mut input_tokens: i64 = 0;
    let mut output_tokens: i64 = 0;
    // Chat tool calls arrive as indexed fragments; preserve their ids, names
    // and JSON arguments instead of silently turning a tool run into empty text.
    let mut tools = std::collections::BTreeMap::<u64, (String, String, String)>::new();

    for line in payload.lines() {
        let Some(rest) = line.strip_prefix("data:") else {
            continue;
        };
        let data = rest.trim();
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        let Ok(chunk) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        if first_id.is_none()
            && let Some(id) = chunk.get("id").and_then(Value::as_str)
        {
            first_id = Some(id.to_string());
        }
        if upstream_model.is_none()
            && let Some(model) = chunk.get("model").and_then(Value::as_str)
        {
            upstream_model = Some(model.to_string());
        }
        if let Some(usage) = chunk.get("usage") {
            input_tokens = usage
                .get("prompt_tokens")
                .and_then(Value::as_i64)
                .unwrap_or(input_tokens);
            output_tokens = usage
                .get("completion_tokens")
                .and_then(Value::as_i64)
                .unwrap_or(output_tokens);
        }
        if let Some(choice) = chunk.get("choices").and_then(|c| c.get(0)) {
            if let Some(calls) = choice
                .pointer("/delta/tool_calls")
                .and_then(Value::as_array)
            {
                for call in calls {
                    let entry = tools
                        .entry(call.get("index").and_then(Value::as_u64).unwrap_or(0))
                        .or_default();
                    if let Some(id) = call.get("id").and_then(Value::as_str) {
                        entry.0.push_str(id);
                    }
                    if let Some(name) = call.pointer("/function/name").and_then(Value::as_str) {
                        entry.1.push_str(name);
                    }
                    if let Some(args) = call.pointer("/function/arguments").and_then(Value::as_str)
                    {
                        entry.2.push_str(args);
                    }
                }
            }
            if let Some(text) = choice
                .get("delta")
                .and_then(|d| d.get("content"))
                .and_then(Value::as_str)
                && !text.is_empty()
            {
                deltas.push(text.to_string());
            }
            if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
                finish_reason = Some(reason.to_string());
            }
        }
    }

    let id = format!("msg_{}", first_id.unwrap_or_else(|| "agker".to_string()));
    let model = if requested_model.is_empty() {
        Value::String(upstream_model.unwrap_or_default())
    } else {
        Value::String(requested_model.to_string())
    };
    let stop_reason = finish_reason
        .as_deref()
        .map(map_stop_reason)
        .unwrap_or("end_turn");

    let mut out = String::new();
    push_sse(
        &mut out,
        "message_start",
        &json!({
            "type": "message_start",
            "message": {
                "id": id,
                "type": "message",
                "role": "assistant",
                "model": model,
                "content": [],
                "stop_reason": Value::Null,
                "stop_sequence": Value::Null,
                "usage": { "input_tokens": input_tokens, "output_tokens": 0 }
            }
        }),
    );
    push_sse(
        &mut out,
        "content_block_start",
        &json!({
            "type": "content_block_start",
            "index": 0,
            "content_block": { "type": "text", "text": "" }
        }),
    );
    for delta in &deltas {
        push_sse(
            &mut out,
            "content_block_delta",
            &json!({
                "type": "content_block_delta",
                "index": 0,
                "delta": { "type": "text_delta", "text": delta }
            }),
        );
    }
    push_sse(
        &mut out,
        "content_block_stop",
        &json!({ "type": "content_block_stop", "index": 0 }),
    );
    for (offset, (_upstream_index, (id, name, arguments))) in tools.into_iter().enumerate() {
        let index = offset + 1;
        push_sse(
            &mut out,
            "content_block_start",
            &json!({
                "type":"content_block_start", "index":index,
                "content_block":{"type":"tool_use","id":id,"name":name,"input":{}}
            }),
        );
        push_sse(
            &mut out,
            "content_block_delta",
            &json!({
                "type":"content_block_delta", "index":index,
                "delta":{"type":"input_json_delta","partial_json":arguments}
            }),
        );
        push_sse(
            &mut out,
            "content_block_stop",
            &json!({"type":"content_block_stop","index":index}),
        );
    }
    push_sse(
        &mut out,
        "message_delta",
        &json!({
            "type": "message_delta",
            "delta": { "stop_reason": stop_reason, "stop_sequence": Value::Null },
            "usage": { "output_tokens": output_tokens }
        }),
    );
    push_sse(&mut out, "message_stop", &json!({ "type": "message_stop" }));
    out
}

/// OpenAI Responses request → OpenAI Chat Completions request body.
pub fn responses_to_openai(req: &Value) -> Result<Value, String> {
    let mut messages: Vec<Value> = Vec::new();
    if let Some(instructions) = req.get("instructions").and_then(Value::as_str)
        && !instructions.is_empty()
    {
        messages.push(json!({ "role": "system", "content": instructions }));
    }
    match req.get("input") {
        Some(Value::String(text)) => {
            messages.push(json!({ "role": "user", "content": text }));
        }
        Some(Value::Array(items)) => {
            for item in items {
                let role = item.get("role").and_then(Value::as_str).unwrap_or("user");
                let text = responses_content_text(item.get("content"));
                if !text.is_empty() {
                    messages.push(json!({ "role": role, "content": text }));
                }
            }
        }
        _ => {}
    }
    if messages.is_empty() {
        return Err("responses request has no usable input".to_string());
    }

    let mut out = Map::new();
    out.insert(
        "model".into(),
        req.get("model")
            .cloned()
            .unwrap_or(Value::String(String::new())),
    );
    out.insert("messages".into(), Value::Array(messages));
    if let Some(max) = req
        .get("max_output_tokens")
        .or_else(|| req.get("max_tokens"))
    {
        out.insert("max_tokens".into(), max.clone());
    }
    if let Some(temperature) = req.get("temperature") {
        out.insert("temperature".into(), temperature.clone());
    }
    Ok(Value::Object(out))
}

/// OpenAI Chat Completions response → OpenAI Responses object.
pub fn openai_to_responses(resp: &Value, requested_model: &str) -> Value {
    let mut text = String::new();
    if let Some(choice) = resp.get("choices").and_then(|c| c.get(0))
        && let Some(content) = choice
            .get("message")
            .and_then(|m| m.get("content"))
            .and_then(Value::as_str)
    {
        text.push_str(content);
    }
    let id = format!(
        "resp_{}",
        resp.get("id").and_then(Value::as_str).unwrap_or("agker")
    );
    let model = if requested_model.is_empty() {
        resp.get("model")
            .cloned()
            .unwrap_or(Value::String(String::new()))
    } else {
        Value::String(requested_model.to_string())
    };
    json!({
        "id": id,
        "object": "response",
        "model": model,
        "status": "completed",
        "output": [{
            "type": "message",
            "role": "assistant",
            "content": [{ "type": "output_text", "text": text }]
        }]
    })
}

fn system_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

fn tool_result_text(block: &Value) -> String {
    match block.get("content") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

fn responses_content_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

pub(crate) fn map_stop_reason(reason: &str) -> &'static str {
    match reason {
        "stop" => "end_turn",
        "length" => "max_tokens",
        "tool_calls" | "function_call" => "tool_use",
        "content_filter" => "end_turn",
        _ => "end_turn",
    }
}

fn push_sse(out: &mut String, event: &str, data: &Value) {
    out.push_str("event: ");
    out.push_str(event);
    out.push('\n');
    out.push_str("data: ");
    out.push_str(&data.to_string());
    out.push('\n');
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anthropic_system_and_tools_map_to_function() {
        let req = json!({
            "model": "gpt-4o",
            "max_tokens": 64,
            "system": "be terse",
            "messages": [{ "role": "user", "content": "hi" }],
            "tools": [{ "name": "lookup", "description": "d", "input_schema": { "type": "object" } }]
        });
        let out = anthropic_to_openai(&req).expect("translate");
        assert_eq!(out["messages"][0]["role"], "system");
        assert_eq!(out["messages"][1]["role"], "user");
        assert_eq!(out["max_tokens"], 64);
        assert_eq!(out["tools"][0]["type"], "function");
        assert_eq!(out["tools"][0]["function"]["name"], "lookup");
    }

    #[test]
    fn openai_response_maps_back_to_anthropic_text() {
        let resp = json!({
            "id": "chatcmpl-1",
            "choices": [{ "message": { "role": "assistant", "content": "hello" }, "finish_reason": "stop" }],
            "usage": { "prompt_tokens": 4, "completion_tokens": 2 }
        });
        let out = openai_to_anthropic(&resp, "gpt-4o");
        assert_eq!(out["type"], "message");
        assert_eq!(out["content"][0]["type"], "text");
        assert_eq!(out["content"][0]["text"], "hello");
        assert_eq!(out["stop_reason"], "end_turn");
        assert_eq!(out["usage"]["input_tokens"], 4);
        assert_eq!(out["usage"]["output_tokens"], 2);
    }
}
