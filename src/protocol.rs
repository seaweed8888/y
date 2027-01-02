use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::{
    env,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read},
    path::PathBuf,
};

pub const MAX_PACKET: usize = 128 * 1024;
const MAX_HOOK_INPUT: u64 = 4 * 1024 * 1024;

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Packet {
    #[serde(deserialize_with = "empty_if_null")]
    pub agent: String,
    #[serde(deserialize_with = "empty_if_null")]
    pub event: String,
    #[serde(deserialize_with = "empty_if_null")]
    pub session: String,
    #[serde(deserialize_with = "empty_if_null")]
    pub workspace: String,
    pub turn: Option<String>,
    pub tool: Option<String>,
    pub call: Option<String>,
    pub body: Option<String>,
    pub detail: Option<String>,
    pub decision: Option<String>,
}

fn empty_if_null<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

impl Packet {
    pub fn waits(&self) -> bool {
        matches!(self.event.as_str(), "PermissionRequest" | "Stop" | "Ask")
    }

    pub fn timeout_seconds(&self) -> u64 {
        match self.event.as_str() {
            "Ask" => 300,
            "Stop" => 90,
            "PermissionRequest" => 120,
            _ => 3,
        }
    }

    pub fn answer(decision: &str, body: Option<String>) -> Self {
        Self {
            decision: Some(decision.into()),
            body,
            ..Self::default()
        }
    }
}

pub fn hook_input(reader: impl Read) -> io::Result<Vec<u8>> {
    let mut input = Vec::new();
    reader.take(MAX_HOOK_INPUT + 1).read_to_end(&mut input)?;
    if input.len() as u64 > MAX_HOOK_INPUT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Hook input is too large",
        ));
    }
    Ok(input)
}

pub fn supported_tool(tool: Option<&str>) -> bool {
    tool.is_some_and(|tool| {
        !tool.trim().is_empty() && !matches!(tool, "ExitPlanMode" | "AskUserQuestion")
    })
}

pub fn clip(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((pos, _)) => format!("{}…", &text[..pos]),
        None => text.into(),
    }
}

pub fn current_directory() -> String {
    env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .to_string_lossy()
        .into_owned()
}

pub fn parse_hook(agent: &str, input: &[u8], no_stop: bool, entry: Option<&str>) -> Option<Packet> {
    let value: Value = serde_json::from_slice(input).ok()?;
    let field = |key| value.get(key).and_then(Value::as_str);
    let session = field("session_id")?;
    if session.trim().is_empty() || session.len() > 240 {
        return None;
    }
    let kind = field("hook_event_name")?;
    let mut request = Packet {
        agent: agent.into(),
        event: kind.into(),
        session: session.into(),
        workspace: field("cwd")
            .map(|cwd| clip(cwd, 2048))
            .unwrap_or_else(current_directory),
        turn: field("turn_id").map(|id| clip(id, 180)),
        ..Packet::default()
    };
    match kind {
        "SessionStart" | "SessionEnd" | "UserPromptSubmit" | "Interrupt" | "StopFailure" => {}
        "Stop" => {
            let message = field("last_assistant_message").filter(|s| !s.trim().is_empty());
            let interactive = agent != "claude"
                || entry.is_none_or(|entry| {
                    matches!(entry, "cli" | "claude-desktop" | "claude-vscode")
                });
            match message {
                Some(message) if !no_stop && interactive && field("agent_id").is_none() => {
                    request.body = Some(clip(message, 12000));
                }
                _ => request.event = "TurnEnded".into(),
            }
        }
        "PermissionRequest" | "PostToolUse" | "PostToolUseFailure" => {
            let tool = field("tool_name");
            if !supported_tool(tool) || field("permission_mode") == Some("dontAsk") {
                return None;
            }
            let payload = value.get("tool_input").filter(|item| !item.is_null());
            let serialized = payload.map(Value::to_string);
            let tool_field = |key| {
                payload
                    .and_then(|item| item.get(key))
                    .and_then(Value::as_str)
            };
            request.tool = tool.map(|tool| clip(tool, 180));
            request.call = if agent == "claude" {
                // Claude Code gives the call an ID only after it runs, so match it by its input.
                serialized.as_ref().map(|input| {
                    let mut hasher = DefaultHasher::new();
                    input.hash(&mut hasher);
                    hasher.finish().to_string()
                })
            } else {
                field("tool_use_id")
                    .map(|id| clip(id, 200))
                    .or_else(|| serialized.as_ref().filter(|s| s.len() <= 4000).cloned())
            };
            request.body = tool_field("command")
                .or_else(|| tool_field("patch"))
                .or(serialized.as_deref())
                .map(|s| clip(s, 12000));
            request.detail = tool_field("description").map(|s| clip(s, 800));
        }
        _ => return None,
    }
    Some(request)
}

pub fn hook_answer(event: &str, agent: &str, response: &Packet) -> Option<Value> {
    match (event, response.decision.as_deref()) {
        ("PermissionRequest", Some("allow")) => Some(json!({
            "hookSpecificOutput": { "hookEventName": event, "decision": { "behavior": "allow" } }
        })),
        ("PermissionRequest", Some("deny")) => Some(json!({
            "hookSpecificOutput": {
                "hookEventName": event,
                "decision": { "behavior": "deny", "message": "The user denied this in Y." }
            }
        })),
        ("Stop", Some("text")) => {
            let text = response.body.as_deref()?.trim();
            if text.is_empty() {
                return None;
            }
            let reply = format!("The user replied from Y: {text}");
            if agent == "claude" {
                Some(
                    json!({ "hookSpecificOutput": { "hookEventName": "Stop", "additionalContext": reply } }),
                )
            } else {
                Some(json!({ "decision": "block", "reason": reply }))
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approvals_and_structured_questions() {
        let input = |tool| {
            json!({
                "hook_event_name": "PermissionRequest", "session_id": "one", "tool_name": tool,
                "tool_input": { "command": "git diff", "description": "Review edits" }
            })
            .to_string()
        };
        let request = parse_hook("codex", input("Bash").as_bytes(), false, None).unwrap();
        assert_eq!(request.body.as_deref(), Some("git diff"));
        assert_eq!(
            hook_answer(
                &request.event,
                &request.agent,
                &Packet::answer("allow", None)
            )
            .unwrap(),
            json!({"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}})
        );
        assert!(parse_hook("claude", input("AskUserQuestion").as_bytes(), false, None).is_none());
        assert!(parse_hook("claude", input("ExitPlanMode").as_bytes(), false, None).is_none());
    }

    #[test]
    fn a_finished_claude_call_matches_its_request() {
        // Recorded from Claude Code 2.1.341, which adds tool_use_id only after the call runs.
        let call = |event: &str, id: Option<&str>, command: &str| {
            let input = json!({
                "session_id": "one", "permission_mode": "default", "hook_event_name": event,
                "tool_name": "Bash", "tool_use_id": id,
                "tool_input": { "command": command, "description": "Make a file" }
            });
            parse_hook("claude", input.to_string().as_bytes(), false, None)
                .unwrap()
                .call
        };
        let asked = call("PermissionRequest", None, "touch made.txt");
        assert!(asked.is_some());
        assert_eq!(
            asked,
            call("PostToolUse", Some("toolu_1"), "touch made.txt")
        );
        assert_ne!(
            asked,
            call("PostToolUse", Some("toolu_2"), "touch other.txt")
        );
    }

    #[test]
    fn accepts_existing_desktop_reply_frames() {
        let reply: Packet = serde_json::from_str(
            r#"{"Agent":null,"Event":null,"Session":null,"Workspace":null,"Decision":"allow"}"#,
        )
        .unwrap();
        assert_eq!(reply.decision.as_deref(), Some("allow"));
    }

    #[test]
    fn stop_replies_use_the_agent_protocol() {
        let input =
            br#"{"hook_event_name":"Stop","session_id":"one","last_assistant_message":"Done."}"#;
        assert_eq!(
            parse_hook("claude", input, false, Some("sdk-cli"))
                .unwrap()
                .event,
            "TurnEnded"
        );
        let reply = Packet::answer("text", Some("Run tests".into()));
        assert_eq!(
            hook_answer("Stop", "codex", &reply).unwrap()["decision"],
            "block"
        );
        assert!(hook_answer("Stop", "claude", &reply).unwrap()["hookSpecificOutput"]["additionalContext"]
            .as_str().unwrap().ends_with("Run tests"));
    }
}
