use std::{
    env, fs,
    io::{self, BufRead},
    path::{Path, PathBuf},
};

use serde_json::Value;

/// Reads the level that the agent running this command recorded in its session log.
pub fn current() -> io::Result<String> {
    let level = if let Ok(thread) = env::var("CODEX_THREAD_ID") {
        let log = session_log(
            "CODEX_HOME",
            ".codex",
            "sessions",
            &format!("-{thread}.jsonl"),
        )?;
        last_entry(&log, "turn_context")?.and_then(|turn| level(&turn["payload"]))
    } else if let Ok(session) = env::var("CLAUDE_CODE_SESSION_ID") {
        let name = format!("{session}.jsonl");
        let log = session_log("CLAUDE_CONFIG_DIR", ".claude", "projects", &name)?;
        last_entry(&log, "permission-mode")?
            .and_then(|entry| Some(claude_level(entry["permissionMode"].as_str()?)))
    } else {
        return Err(io::Error::other(
            "submit $y-perms in Codex or Claude Code to read its level",
        ));
    };
    level.ok_or_else(|| io::Error::other("the session has no permission level yet"))
}

fn last_entry(log: &Path, kind: &str) -> io::Result<Option<Value>> {
    let marker = format!("\"{kind}\"");
    let mut last = None;
    for line in io::BufReader::new(fs::File::open(log)?).lines() {
        let line = line?;
        if line.contains(&marker)
            && let Ok(entry) = serde_json::from_str::<Value>(&line)
            && entry["type"] == kind
        {
            last = Some(entry);
        }
    }
    Ok(last)
}

fn session_log(variable: &str, home: &str, sessions: &str, suffix: &str) -> io::Result<PathBuf> {
    let home = env::var_os(variable)
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|user| user.join(home)))
        .ok_or_else(|| io::Error::other("the agent's home folder is unavailable"))?;
    let mut folders = vec![home.join(sessions)];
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

/// Names the mode as Claude Code does.
fn claude_level(mode: &str) -> String {
    match mode {
        "default" => "Manual",
        "acceptEdits" => "Accept edits",
        "plan" => "Plan",
        "auto" => "Auto",
        "dontAsk" => "Don't ask",
        "bypassPermissions" => "Bypass permissions",
        other => other,
    }
    .into()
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
