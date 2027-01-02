use std::{
    env, fs,
    io::{self, BufRead},
    path::PathBuf,
};

use serde_json::Value;

/// Reads the level of the agent that runs this command.
pub fn current() -> io::Result<String> {
    if let Ok(thread) = env::var("CODEX_THREAD_ID") {
        return codex(&thread);
    }
    // Claude Code's log lags behind a change of mode, so ask the wrapper what the screen shows.
    let mode = crate::pty::shown_mode()?.ok_or_else(|| {
        io::Error::other(
            "submit $y-perms in Codex or /y-perms in a y claude session to read its level",
        )
    })?;
    Ok(claude_level(&mode))
}

/// Reads the level that a Codex session recorded in its log.
fn codex(thread: &str) -> io::Result<String> {
    let log = session_log(&format!("-{thread}.jsonl"))?;
    let mut turn = None;
    for line in io::BufReader::new(fs::File::open(log)?).lines() {
        let line = line?;
        if line.contains("\"turn_context\"")
            && let Ok(entry) = serde_json::from_str::<Value>(&line)
            && entry["type"] == "turn_context"
        {
            turn = Some(entry);
        }
    }
    turn.and_then(|turn| level(&turn["payload"]))
        .ok_or_else(|| io::Error::other("the session has no permission level yet"))
}

fn session_log(suffix: &str) -> io::Result<PathBuf> {
    let home = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|home| home.join(".codex")))
        .ok_or_else(|| io::Error::other("the Codex home folder is unavailable"))?;
    let mut folders = vec![home.join("sessions")];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                folders.push(entry.path());
            } else if entry.file_name().to_string_lossy().ends_with(suffix) {
                return Ok(entry.path());
            }
        }
    }
    Err(io::Error::other("the session log is unavailable"))
}

/// Names a mode from the status line as Claude Code's documentation does.
pub fn claude_level(mode: &str) -> String {
    let name = mode.trim_end_matches(" mode");
    name[..1].to_uppercase() + &name[1..]
}

#[test]
fn names_every_claude_mode() {
    for (mode, level) in [
        ("manual mode", "Manual"),
        ("accept edits", "Accept edits"),
        ("plan mode", "Plan"),
        ("auto mode", "Auto"),
        ("don't ask", "Don't ask"),
        ("bypass permissions", "Bypass permissions"),
    ] {
        assert_eq!(claude_level(mode), level);
    }
}

/// Names the level as Codex's permission menu does. Other combinations are custom.
fn level(turn: &Value) -> Option<String> {
    let profile = turn["active_permission_profile"]["id"].as_str();
    if let Some(name) = profile.filter(|id| !id.starts_with(':')) {
        return Some(name.into());
    }
    let sandbox = turn["sandbox_policy"]["type"].as_str()?;
    let approval = turn["approval_policy"].as_str().unwrap_or("granular");
    let reviewer = turn["approvals_reviewer"].as_str().unwrap_or("user");
    Some(match (sandbox, approval, reviewer) {
        ("workspace-write", "on-request", "user") => "Ask for approval".into(),
        ("workspace-write", "on-request", "auto_review") => "Approve for me".into(),
        ("danger-full-access", "never", _) => "Full Access".into(),
        ("read-only", "on-request", "user") => "Read Only".into(),
        _ => format!("Custom ({sandbox}, {approval}, {reviewer})"),
    })
}

#[test]
fn names_levels_like_the_codex_permission_menu() {
    let turn = |sandbox: &str, approval: &str, reviewer: &str| {
        serde_json::json!({
            "sandbox_policy": { "type": sandbox },
            "approval_policy": approval,
            "approvals_reviewer": reviewer,
        })
    };
    for (sandbox, approval, reviewer, expected) in [
        ("workspace-write", "on-request", "user", "Ask for approval"),
        (
            "workspace-write",
            "on-request",
            "auto_review",
            "Approve for me",
        ),
        ("danger-full-access", "never", "user", "Full Access"),
        ("read-only", "on-request", "user", "Read Only"),
        (
            "read-only",
            "on-request",
            "auto_review",
            "Custom (read-only, on-request, auto_review)",
        ),
    ] {
        assert_eq!(
            level(&turn(sandbox, approval, reviewer)).as_deref(),
            Some(expected)
        );
    }
    let mut named = turn("workspace-write", "on-request", "user");
    named["active_permission_profile"]["id"] = "locked-down".into();
    assert_eq!(level(&named).as_deref(), Some("locked-down"));
}
