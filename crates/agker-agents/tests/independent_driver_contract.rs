//! Independent offline adapter-boundary checks. No vendor CLI or account is used.
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agker_agents::{TurnEvent, TurnSpec, run_turn_with_script};

async fn fixture(
    agent: &str,
    script: &str,
) -> (agker_agents::TurnResult, Arc<Mutex<Vec<TurnEvent>>>) {
    let mut spec = TurnSpec::new("unused-offline-fixture", "offline review");
    spec.agent = agent.into();
    fixture_spec(spec, script).await
}

async fn fixture_spec(
    spec: TurnSpec,
    script: &str,
) -> (agker_agents::TurnResult, Arc<Mutex<Vec<TurnEvent>>>) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let output = Arc::clone(&events);
    let result = run_turn_with_script(script, spec, move |event| {
        output.lock().unwrap().push(event);
    })
    .expect("spawn only the temporary fixture script");
    let result = tokio::time::timeout(Duration::from_secs(10), result.wait())
        .await
        .expect("fixture must not leave the protocol waiting forever")
        .expect("wait for temporary fixture script");
    (result, events)
}

fn acp_fixture(scenario: &str) -> String {
    let python = r##"#!/usr/bin/python3 -I
import json, sys
scenario = SCENARIO

def send(value):
    print(json.dumps(value), flush=True)

def update(session, text):
    send({"jsonrpc":"2.0", "method":"session/update", "params": {
        "sessionId":session, "update":{"sessionUpdate":"agent_message_chunk", "content":{"type":"text", "text":text}}}})

for line in sys.stdin:
    request = json.loads(line)
    method = request.get("method")
    if "id" not in request:
        continue
    response = {"jsonrpc":"2.0", "id":request["id"]}
    if method == "initialize":
        result = {"protocolVersion":1, "agentCapabilities":{"loadSession":True}, "authMethods":[]}
    elif method in ("session/new", "session/load", "session/resume"):
        original = request.get("params", {}).get("sessionId", "fixture-native")
        session = "wrong-native-id" if scenario == "resume-mismatch" else original
        if method != "session/new" and scenario == "replay":
            update(original, "OLD_HISTORY_MUST_NOT_BE_NEW_OUTPUT")
        result = {"sessionId":session, "models":{"currentModelId":"native-default", "availableModels":[
            {"modelId":"native-default", "name":"Default"}, {"modelId":"requested-model", "name":"Requested"}]},
            "configOptions":[{"id":"model-choice", "name":"Model", "category":"model", "type":"select",
                "currentValue":"native-default", "options":[{"value":"requested-model", "name":"Requested"}]}]}
    elif method in ("session/set_model", "session/set_config_option"):
        if scenario == "model-rejected":
            response["error"] = {"code":-32602, "message":"FIXTURE_MODEL_REJECTED"}
            send(response)
            continue
        result = {}
    elif method == "session/prompt":
        session = request["params"]["sessionId"]
        if scenario == "wrong-session-update":
            update("unrelated-conversation-native", "FOREIGN_OUTPUT_MUST_NOT_APPEAR")
        update(session, "CURRENT_REPLY" if scenario != "model-rejected" else "PROMPT_SENT_AFTER_MODEL_REJECTION")
        result = {} if scenario == "missing-stop-reason" else {"stopReason":"end_turn"}
    else:
        result = {}
    response["result"] = result
    if method == "session/prompt" and scenario == "natural-nonzero-exit":
        import os
        send(response)
        os._exit(7)
    send(response)
"##;
    python.replace("SCENARIO", &serde_json::to_string(scenario).unwrap())
}

#[tokio::test]
async fn acp_natural_nonzero_exit_is_not_synthesized_as_success() {
    for _ in 0..8 {
        let (result, events) = fixture("opencode", &acp_fixture("natural-nonzero-exit")).await;
        assert_ne!(
            result.code,
            0,
            "A naturally failing ACP process must not become a successful managed shutdown: {:?}",
            events.lock().unwrap()
        );
    }
}

#[tokio::test]
async fn acp_missing_stop_reason_is_not_completed_response() {
    let (result, events) = fixture("opencode", &acp_fixture("missing-stop-reason")).await;
    let events = events.lock().unwrap();
    assert!(
        result.code != 0
            || events
                .iter()
                .any(|event| matches!(event, TurnEvent::Result { is_error: true, .. })),
        "A malformed prompt response must not synthesize success: {events:?}"
    );
}

#[tokio::test]
async fn native_cli_resume_cannot_adopt_a_different_authoritative_id() {
    for (agent, frame) in [
        (
            "claude",
            r#"{"type":"system","subtype":"init","session_id":"unexpected-native-id"}"#,
        ),
        (
            "codex",
            r#"{"type":"thread.started","thread_id":"unexpected-native-id"}"#,
        ),
    ] {
        let mut spec = TurnSpec::new("unused", "continue exact session");
        spec.agent = agent.into();
        spec.resume = Some("original-native-id".into());
        let script = format!("#!/bin/sh\nprintf '%s\\n' '{frame}'\n");
        let (result, events) = fixture_spec(spec, &script).await;
        let events = events.lock().unwrap();
        assert!(
            !events.iter().any(
                |event| matches!(event, TurnEvent::Session { id } if id == "unexpected-native-id")
            ),
            "{agent}: a mismatched authoritative native ID must not replace the saved binding: {events:?}"
        );
        assert!(
            result.code != 0
                || events
                    .iter()
                    .any(|event| matches!(event, TurnEvent::Result { is_error: true, .. })),
            "{agent}: a different native session must fail closed: {events:?}"
        );
    }
}

#[tokio::test]
async fn acp_resume_cannot_replace_requested_native_session_id() {
    let mut spec = TurnSpec::new("unused", "continue");
    spec.agent = "opencode".into();
    spec.resume = Some("original-native-id".into());
    let (result, events) = fixture_spec(spec, &acp_fixture("resume-mismatch")).await;
    let events = events.lock().unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, TurnEvent::Session { id } if id == "wrong-native-id")),
        "An unexpected native ID must not overwrite the conversation binding: {events:?}"
    );
    assert!(
        result.code != 0
            || events
                .iter()
                .any(|event| matches!(event, TurnEvent::Result { is_error: true, .. })),
        "A different recovered session must fail closed: {events:?}"
    );
}

#[tokio::test]
async fn acp_session_load_replay_is_not_current_turn_answer() {
    let mut spec = TurnSpec::new("unused", "continue");
    spec.agent = "opencode".into();
    spec.resume = Some("original-native-id".into());
    let (_, events) = fixture_spec(spec, &acp_fixture("replay")).await;
    let events = events.lock().unwrap();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, TurnEvent::Text { delta } if delta == "CURRENT_REPLY")),
        "The live answer must be consumed: {events:?}"
    );
    assert!(
        !events.iter().any(
            |event| matches!(event, TurnEvent::Text { delta } if delta.contains("OLD_HISTORY"))
        ),
        "Session restoration can replay old messages before prompt starts: {events:?}"
    );
}

#[tokio::test]
async fn acp_foreign_session_update_cannot_become_current_answer() {
    let (_, events) = fixture("opencode", &acp_fixture("wrong-session-update")).await;
    let events = events.lock().unwrap();
    assert!(
        !events.iter().any(
            |event| matches!(event, TurnEvent::Text { delta } if delta.contains("FOREIGN_OUTPUT"))
        ),
        "A notification must belong to the selected native session: {events:?}"
    );
}

#[tokio::test]
async fn acp_explicit_model_rejection_cannot_fall_back_to_default_model() {
    let mut spec = TurnSpec::new("unused", "offline model selection");
    spec.agent = "kimi".into();
    spec.model = Some("requested-model".into());
    let (result, events) = fixture_spec(spec, &acp_fixture("model-rejected")).await;
    let events = events.lock().unwrap();
    assert!(!events.iter().any(|event| matches!(event, TurnEvent::Text { delta } if delta.contains("PROMPT_SENT_AFTER_MODEL_REJECTION"))),
        "Rejecting the requested model must prevent an unintended native-default request: {events:?}");
    assert!(
        result.code != 0
            || events
                .iter()
                .any(|event| matches!(event, TurnEvent::Result { is_error: true, .. })),
        "Explicit model failure cannot appear successful: {events:?}"
    );
}

#[tokio::test]
async fn stdout_from_descendant_cannot_append_session_after_exited() {
    let (_, events) = fixture(
        "claude",
        r#"#!/bin/sh
printf '%s\n' '{"type":"result","result":"done","is_error":false}'
(sleep 0.20; printf '%s\n' '{"type":"system","subtype":"init","session_id":"late-descendant-id"}') &
exit 0
"#,
    )
    .await;
    // The fixture deliberately keeps its stdout pipe alive in a descendant.
    // Wait for that owned fixture to finish before inspecting callback order.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let events = events.lock().unwrap();
    let exit = events
        .iter()
        .position(|event| matches!(event, TurnEvent::Exited { .. }))
        .expect("one process terminal event");
    assert_eq!(
        exit + 1,
        events.len(),
        "Exited must be the final callback, observed {events:?}"
    );
}

#[tokio::test]
async fn codex_unknown_envelope_cannot_impersonate_completed_message() {
    let (_, events) = fixture(
        "codex",
        r#"#!/bin/sh
printf '%s\n' '{"type":"future.diagnostic","item":{"type":"agent_message","text":"not a completed item"}}'
printf '%s\n' '{"type":"turn.completed","usage":{"input_tokens":0,"output_tokens":0}}'
"#,
    )
    .await;
    let events = events.lock().unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, TurnEvent::Text { .. })),
        "Only documented completed message envelopes may become answer text: {events:?}"
    );
}

#[tokio::test]
async fn stderr_protocol_lookalike_does_not_establish_native_session() {
    let (result, events) = fixture(
        "claude",
        r#"#!/bin/sh
printf '%s\n' '{"type":"system","subtype":"init","session_id":"stderr-only"}' >&2
printf '%s\n' '{"type":"result","result":"ok","is_error":false}'
"#,
    )
    .await;
    assert_eq!(result.parse_errors, 0);
    assert!(
        !events
            .lock()
            .unwrap()
            .iter()
            .any(|event| matches!(event, TurnEvent::Session { .. })),
        "Diagnostics must not select a resumable session"
    );
}

#[tokio::test]
async fn syntactically_valid_unknown_json_is_not_protocol_success_evidence() {
    let (result, events) = fixture(
        "claude",
        r#"#!/bin/sh
printf '%s\n' '{"type":"future.provider.event","payload":"not an answer"}'
"#,
    )
    .await;
    assert_eq!(
        result.parse_errors, 0,
        "parse_errors measures JSON syntax only"
    );
    assert_eq!(
        *events.lock().unwrap(),
        vec![TurnEvent::Started, TurnEvent::Exited { code: 0 }],
        "Exit zero with valid JSON does not itself establish a completed answer"
    );
}

#[tokio::test]
async fn nonzero_process_exit_is_not_overridden_by_success_result_frame() {
    let (result, events) = fixture(
        "claude",
        r#"#!/bin/sh
printf '%s\n' '{"type":"result","result":"partial success","is_error":false}'
exit 7
"#,
    )
    .await;
    assert_eq!(result.code, 7);
    assert_eq!(
        events.lock().unwrap().last(),
        Some(&TurnEvent::Exited { code: 7 })
    );
}
