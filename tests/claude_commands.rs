//! Runs every Claude Code skill command and approval in the real Claude Code TUI against a local
//! stand-in model. Needs Claude Code on PATH:
//! `cargo test --test claude_commands -- --include-ignored`
#![cfg(windows)]

mod tui;

use std::{
    fs,
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use serde_json::{Value, json};
use tui::Tui;

const SKILLS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/skills/claude");
const KEY: &str = "sk-ant-api03-stand-in-key-for-local-tests-only-0123456789";
static CALLS: AtomicUsize = AtomicUsize::new(1);
/// Every level, with its launch value and the status line that shows it.
const MANUAL: [&str; 3] = ["manual", "manual mode on", "Manual"];
const ACCEPT_EDITS: [&str; 3] = ["acceptEdits", "accept edits on", "Accept edits"];
const PLAN: [&str; 3] = ["plan", "plan mode on", "Plan"];
const AUTO: [&str; 3] = ["auto", "auto mode on", "Auto"];
const DONT_ASK: [&str; 3] = ["dontAsk", "don't ask on", "Don't ask"];
const BYPASS: [&str; 3] = [
    "bypassPermissions",
    "bypass permissions on",
    "Bypass permissions",
];

/// How a test starts Claude Code.
#[derive(Clone, Copy)]
struct Launch {
    /// The fullscreen renderer opens menus above the composer, and the classic one below it. Its
    /// tests also run as in the classic Windows console, where Claude Code draws plain symbols.
    classic: bool,
    /// Answers the questions that Claude Code asks at startup about the folder and about Bypass
    /// permissions.
    trusted: bool,
    accepted: bool,
}

struct Claude {
    tui: Tui,
    prompts: mpsc::Receiver<String>,
    home: PathBuf,
    marker: char,
}

impl Claude {
    fn start(name: &str, args: &[&str], launch: Launch) -> Self {
        let (port, prompts) = tui::serve(reply);
        let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "claude-{name}-{}-{}",
            std::process::id(),
            u8::from(launch.classic)
        ));
        let workspace = home.join("workspace");
        fs::create_dir_all(&workspace).unwrap();
        tui::copy_skills(SKILLS, &home.join("skills"));
        let project = workspace.display().to_string().replace('\\', "/");
        let state = json!({
            "hasCompletedOnboarding": true, "theme": "dark", "lastOnboardingVersion": "2.1.341",
            "customApiKeyResponses": { "approved": [&KEY[KEY.len() - 20..]], "rejected": [] },
            "projects": { project: {
                "hasTrustDialogAccepted": launch.trusted, "hasCompletedProjectOnboarding": true
            } }
        });
        fs::write(home.join(".claude.json"), state.to_string()).unwrap();
        let settings = json!({ "skipDangerousModePermissionPrompt": launch.accepted });
        fs::write(home.join("settings.json"), settings.to_string()).unwrap();

        let server = json!({ "type": "http", "url": format!("http://127.0.0.1:{port}/mcp") });
        let servers = json!({ "mcpServers": { "demo": server } });
        fs::write(home.join("mcp.json"), servers.to_string()).unwrap();

        let mut command = tui::command(Path::new(env!("CARGO_BIN_EXE_y")));
        command
            .arg("claude")
            .args(args)
            .arg("--mcp-config")
            .arg(home.join("mcp.json"))
            .current_dir(workspace)
            .env("PATH", tui::shim("claude", &home))
            .env("CLAUDE_CONFIG_DIR", &home)
            .env("ANTHROPIC_BASE_URL", format!("http://127.0.0.1:{port}"))
            .env("ANTHROPIC_API_KEY", KEY)
            .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
            .env("CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL", "1")
            .env("CLAUDE_CODE_USE_POWERSHELL_TOOL", "1")
            .env("DISABLE_AUTOUPDATER", "1")
            .env("Y_APPROVAL_LOG", home.join("approvals.jsonl"));
        if launch.classic {
            command.env("CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN", "1");
            for terminal in ["WT_SESSION", "TERM", "TERM_PROGRAM", "TERMINAL_EMULATOR"] {
                command.env_remove(terminal);
            }
        } else {
            command.env("WT_SESSION", "1");
        }
        Self {
            tui: Tui::start(&mut command),
            prompts,
            home,
            marker: if launch.classic { '>' } else { '❯' },
        }
    }

    /// Types a prompt and waits until the composer shows it.
    fn draft(&mut self, text: &str) {
        self.type_keys(text);
        let prompt = format!("{} {text}", self.marker);
        self.wait_for(text, |screen| {
            screen
                .rows(0, screen.size().1)
                .any(|row| row.replace('\u{a0}', " ").trim() == prompt)
        });
    }

    fn submit(&mut self, text: &str) {
        self.draft(text);
        self.press_enter();
    }

    /// Submits /y-perms and returns what Claude Code tells the model to answer.
    fn perms(&mut self) -> String {
        self.submit("/y-perms");
        let prompt = self.receive(&self.prompts);
        let (_, level) = prompt.trim().rsplit_once("Level: ").expect(&prompt);
        level.to_owned()
    }

    fn check(&mut self, [_, status, level]: [&str; 3]) {
        self.see(status);
        assert_eq!(self.perms(), level);
        self.ready();
    }

    /// Waits for the end of a turn.
    fn ready(&self) {
        self.wait_for("the end of the turn", |screen| {
            let text = screen.contents();
            text.contains("Done.") && !text.contains("esc to interrupt")
        });
    }

    /// Makes the model call a tool.
    fn call(&mut self, tool: &str, input: &Value) {
        self.paste(&format!("Use {tool} {input}"));
        self.wait_for("the pasted prompt", |screen| {
            screen.rows(0, screen.size().1).any(|row| {
                // Claude Code shows a placeholder for a long paste.
                let row = row.replace('\u{a0}', " ");
                row.strip_prefix(self.marker)
                    .is_some_and(|row| row.starts_with(" Use ") || row.starts_with(" [Pasted text"))
            })
        });
        self.press_enter();
    }

    fn approvals(&self) -> usize {
        fs::read_to_string(self.home.join("approvals.jsonl"))
            .unwrap()
            .matches("automatic")
            .count()
    }

    /// Checks that Y leaves what the screen shows to the user.
    fn stays(&self, question: &str) {
        self.see(question);
        let before = self.approvals();
        thread::sleep(Duration::from_secs(2));
        assert!(
            self.shows(question),
            "Y answered {question}:\n{}",
            self.text()
        );
        assert_eq!(self.approvals(), before, "Y tried to answer {question}");
    }
}

impl Deref for Claude {
    type Target = Tui;

    fn deref(&self) -> &Tui {
        &self.tui
    }
}

impl DerefMut for Claude {
    fn deref_mut(&mut self) -> &mut Tui {
        &mut self.tui
    }
}

impl Drop for Claude {
    fn drop(&mut self) {
        self.stop();
        let _ = fs::remove_dir_all(&self.home);
    }
}

/// Runs a check in each renderer.
fn in_each_renderer(name: &str, args: &[&str], check: impl Fn(&mut Claude)) {
    for classic in [false, true] {
        let launch = Launch {
            classic,
            trusted: true,
            accepted: true,
        };
        let mut claude = Claude::start(name, args, launch);
        claude.see(" on");
        check(&mut claude);
    }
}

/// Serves one MCP tool.
fn answer_mcp(method: &str, request: &Value) -> Vec<Value> {
    let result = match method {
        "initialize" => json!({
            "protocolVersion": request["params"]["protocolVersion"],
            "capabilities": { "tools": {} }, "serverInfo": { "name": "demo", "version": "1" }
        }),
        "tools/list" => json!({ "tools": [
            { "name": "echo", "description": "Echo", "inputSchema": { "type": "object" } }
        ] }),
        "tools/call" => json!({ "content": [{ "type": "text", "text": "Echoed" }] }),
        _ => return Vec::new(),
    };
    vec![json!({ "jsonrpc": "2.0", "id": request["id"], "result": result })]
}

/// The tool call that a prompt asks for. Claude Code can wrap a long paste in its own text.
fn tool_call(text: &str) -> Option<(&str, Value)> {
    let (tool, input) = text.split_once("Use ")?.1.split_once(' ')?;
    Some((
        tool,
        serde_json::from_str(&input[..=input.rfind('}')?]).ok()?,
    ))
}

/// Calls the tool that the prompt names, or reports the prompt and ends the turn.
fn reply(request: &Value, prompts: &mpsc::Sender<String>) -> Vec<Value> {
    if let Some(method) = request["method"].as_str() {
        return answer_mcp(method, request);
    }
    let mut block = json!({ "type": "text", "text": "" });
    let mut delta = json!({ "type": "text_delta", "text": "Done." });
    let messages = request["messages"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    // Claude Code appends a system message to the user's, and asks for a title without tools.
    let last = messages.iter().rfind(|message| message["role"] == "user");
    let has_tools = request["tools"].as_array().is_some_and(|t| !t.is_empty());
    if let Some(last) = last.filter(|_| has_tools) {
        let content = last["content"].as_array().and_then(|parts| parts.last());
        let content = content.unwrap_or(&last["content"]);
        let text = ["text", "content"]
            .iter()
            .find_map(|part| content[part].as_str())
            .or(content.as_str());
        // After an interrupted turn, the prompt stays last once its call has run.
        let called = |input: &Value| {
            messages
                .iter()
                .filter_map(|message| message["content"].as_array())
                .flatten()
                .any(|part| part["type"] == "tool_use" && part["input"] == *input)
        };
        if let Some((tool, input)) = text.and_then(tool_call).filter(|(_, input)| !called(input)) {
            let id = format!("toolu_{}", CALLS.fetch_add(1, Ordering::Relaxed));
            block = json!({ "type": "tool_use", "id": id, "name": tool, "input": {} });
            delta = json!({ "type": "input_json_delta", "partial_json": input.to_string() });
        } else {
            if text == Some("Take your time") {
                thread::sleep(Duration::from_secs(6));
            }
            let _ = prompts.send(text.map_or_else(|| content.to_string(), str::to_owned));
        }
    }
    let reason = if block["type"] == "text" {
        "end_turn"
    } else {
        "tool_use"
    };
    vec![
        json!({ "type": "message_start", "message": {
            "id": "msg_1", "type": "message", "role": "assistant", "model": request["model"],
            "content": [], "stop_reason": null, "stop_sequence": null,
            "usage": { "input_tokens": 1, "output_tokens": 1 }
        } }),
        json!({ "type": "content_block_start", "index": 0, "content_block": block }),
        json!({ "type": "content_block_delta", "index": 0, "delta": delta }),
        json!({ "type": "content_block_stop", "index": 0 }),
        json!({
            "type": "message_delta", "usage": { "output_tokens": 1 },
            "delta": { "stop_reason": reason, "stop_sequence": null }
        }),
        json!({ "type": "message_stop" }),
    ]
}

#[test]
#[ignore = "needs Claude Code"]
fn y_manual() {
    in_each_renderer("manual", &["--permission-mode", PLAN[0]], |claude| {
        claude.see(PLAN[1]);
        claude.submit("/y-manual");
        claude.check(MANUAL);
    });
}

#[test]
#[ignore = "needs Claude Code"]
fn y_accept_edits() {
    in_each_renderer("edits", &["--permission-mode", MANUAL[0]], |claude| {
        claude.see(MANUAL[1]);
        claude.submit("/y-accept-edits");
        claude.check(ACCEPT_EDITS);
    });
}

#[test]
#[ignore = "needs Claude Code"]
fn y_plan() {
    in_each_renderer("plan", &["--permission-mode", MANUAL[0]], |claude| {
        claude.see(MANUAL[1]);
        // Enter runs the command that the menu highlights.
        claude.draft("/y-pl");
        claude.see("Switch Claude Code to the Plan");
        claude.press_enter();
        claude.check(PLAN);

        // The keys that change the level could answer a request from a running turn.
        claude.submit("Take your time");
        claude.see("esc to interrupt");
        claude.submit("/y-manual");
        claude.receive(&claude.prompts);
        claude.ready();
        claude.check(PLAN);
        claude.submit("/y-manual");
        claude.check(MANUAL);
    });
}

#[test]
#[ignore = "needs Claude Code"]
fn y_auto() {
    in_each_renderer("auto", &["--permission-mode", MANUAL[0]], |claude| {
        claude.see(MANUAL[1]);
        claude.submit("/y-auto");
        claude.check(AUTO);
    });
}

#[test]
#[ignore = "needs Claude Code"]
fn y_bypass_permissions() {
    let allowed = [
        "--allow-dangerously-skip-permissions",
        "--permission-mode",
        MANUAL[0],
    ];
    in_each_renderer("bypass", &allowed, |claude| {
        claude.see(MANUAL[1]);
        claude.submit("/y-bypass-permissions");
        claude.check(BYPASS);
        claude.submit("/y-manual");
        claude.check(MANUAL);
    });
    // Without the option, Claude Code does not offer the level, so Y returns to the first one.
    in_each_renderer("no-bypass", &allowed[1..], |claude| {
        claude.see(MANUAL[1]);
        claude.submit("/y-bypass-permissions");
        claude.check(MANUAL);
    });
}

#[test]
#[ignore = "needs Claude Code"]
fn y_dont_ask() {
    in_each_renderer("ask", &["--permission-mode", MANUAL[0]], |claude| {
        claude.see(MANUAL[1]);
        claude.submit("/y-dont-ask");
        let prompt = claude.receive(&claude.prompts);
        assert!(prompt.contains("y claude --continue --permission-mode dontAsk"));
        claude.ready();
    });
    in_each_renderer("dont-ask", &["--permission-mode", DONT_ASK[0]], |claude| {
        claude.check(DONT_ASK);
    });
}

#[test]
#[ignore = "needs Claude Code"]
fn y_perms() {
    for level in [MANUAL, ACCEPT_EDITS, PLAN, AUTO, BYPASS] {
        let name = format!("perms-{}", level[0]);
        in_each_renderer(&name, &["--permission-mode", level[0]], |claude| {
            claude.check(level);
        });
    }
    // Claude can also read its level from a shell.
    in_each_renderer("perms-cli", &["--permission-mode", MANUAL[0]], |claude| {
        claude.see(MANUAL[1]);
        claude.call("Bash", &json!({ "command": "y perms" }));
        assert_eq!(claude.receive(&claude.prompts), MANUAL[2]);
    });
}

#[test]
#[ignore = "needs Claude Code"]
fn y_to_all() {
    in_each_renderer("to-all", &["--permission-mode", MANUAL[0]], check_y_to_all);
}

fn check_y_to_all(claude: &mut Claude) {
    let question = "Do you want to proceed?";
    let touch = json!({ "command": "touch made.txt", "description": "Make a file" });
    claude.see(MANUAL[1]);
    claude.submit("/y-to-all off");
    claude.call("Bash", &touch);
    claude.stays(question);

    // Y holds a command typed here. A level command must not accept the open request.
    claude.type_keys("/y-plan\r");
    claude.stays(question);
    claude.type_keys("/y-to-all off\r");
    claude.stays(question);

    claude.type_keys("/y-to-all\r");
    claude.receive(&claude.prompts);
    claude.ready();
    assert!(claude.home.join("workspace/made.txt").exists());

    // Alongside other text, Y applies the command when the user submits the prompt.
    claude.submit("Carry on /y-to-all off please");
    let prompt = claude.receive(&claude.prompts);
    assert!(prompt.contains("Carry on /y-to-all off please"), "{prompt}");
    claude.ready();
    claude.call("Bash", &json!({ "command": "touch more.txt" }));
    claude.stays(question);

    // The menu completes this command too.
    claude.type_keys("\x1b");
    claude.see("What should Claude do instead?");
    claude.draft("/y-to");
    claude.see("Turn Y all on or off");
    claude.press_enter();
    claude.call("Bash", &json!({ "command": "touch last.txt" }));
    claude.receive(&claude.prompts);
    assert!(claude.home.join("workspace/last.txt").exists());
}

#[test]
#[ignore = "needs Claude Code"]
fn approves_every_kind_of_request_and_leaves_questions() {
    in_each_renderer("kinds", &["--permission-mode", MANUAL[0]], |claude| {
        claude.see(MANUAL[1]);
        let workspace = claude.home.join("workspace");
        let existing = workspace.join("old.txt");
        fs::write(&existing, "alpha\n").unwrap();
        let long: Vec<String> = (1..=40).map(|i| format!("echo {i} > long.txt")).collect();
        let lines = "line\n".repeat(80);
        let subagent = json!({ "command": "touch sub.txt" });
        for (tool, input) in [
            ("Bash", json!({ "command": "touch a.txt" })),
            ("Bash", json!({ "command": long.join("\n") })),
            ("PowerShell", json!({ "command": "New-Item made.txt" })),
            ("mcp__demo__echo", json!({ "text": "hi" })),
            ("Read", json!({ "file_path": "C:\\Windows\\win.ini" })),
            ("Read", json!({ "file_path": existing })),
            (
                "Edit",
                json!({ "file_path": existing, "old_string": "alpha", "new_string": "beta" }),
            ),
            (
                "Write",
                json!({ "file_path": workspace.join("new.txt"), "content": lines }),
            ),
            (
                "WebFetch",
                json!({ "url": "https://example.com/", "prompt": "Summarize" }),
            ),
            ("WebSearch", json!({ "query": "example" })),
            (
                "Agent",
                json!({
                    "description": "Make a file", "prompt": format!("Use Bash {subagent}"),
                    "subagent_type": "general-purpose"
                }),
            ),
        ] {
            let before = claude.approvals();
            claude.call(tool, &input);
            claude.receive(&claude.prompts);
            if tool == "Agent" {
                // The main turn can end before the subagent asks.
                let made = workspace.join("sub.txt");
                claude.wait_for("a finished subagent", |_| made.exists());
            }
            claude.ready();
            // Claude Code reads files in its workspace without asking.
            let asks = input["file_path"] != json!(existing) || tool != "Read";
            assert_eq!(
                claude.approvals() > before,
                asks,
                "{tool} {input}:\n{}",
                claude.text()
            );
            claude.submit("/clear");
            claude.wait_for("an empty conversation", |screen| {
                !screen.contents().contains("Done.")
            });
        }
        assert_eq!(fs::read_to_string(&existing).unwrap(), "beta\n");
        assert_eq!(
            fs::read_to_string(workspace.join("new.txt")).unwrap(),
            lines
        );

        let options = json!([{ "label": "Yes", "description": "One" }, { "label": "No", "description": "Two" }]);
        let question = json!({ "questions": [{
            "question": "Do you want to deploy?", "header": "Deploy", "multiSelect": false, "options": options
        }] });
        claude.call("AskUserQuestion", &question);
        claude.stays("Do you want to deploy?");
    });
}

#[test]
#[ignore = "needs Claude Code"]
fn leaves_plans_and_startup_warnings() {
    in_each_renderer("plans", &["--permission-mode", PLAN[0]], |claude| {
        claude.see(PLAN[1]);
        claude.call("ExitPlanMode", &json!({ "plan": "Do it" }));
        claude.wait_for("the plan", |screen| {
            let text = screen.contents();
            text.contains("esc to cancel") || text.contains("Done.")
        });
        // Newer versions read the plan from a file and name it in an error.
        if claude.shows("Done.") {
            let error = claude.receive(&claude.prompts);
            let path = error.split("there is no file at ").nth(1).expect(&error);
            let path = &path[..path.find(".md").unwrap() + 3];
            fs::create_dir_all(Path::new(path).parent().unwrap()).unwrap();
            fs::write(path, "Do it").unwrap();
            claude.call("ExitPlanMode", &json!({}));
        }
        claude.stays("1. Yes");
        claude.see(" 2. ");
    });
    for classic in [false, true] {
        for (trusted, question) in [(false, "Yes, I trust this "), (true, "Yes, I accept")] {
            let launch = Launch {
                classic,
                trusted,
                accepted: false,
            };
            let claude = Claude::start("warnings", &["--permission-mode", BYPASS[0]], launch);
            claude.stays(question);
        }
    }
}

#[test]
fn every_skill_command_has_a_test() {
    tui::assert_skills_have_tests(SKILLS, include_str!("claude_commands.rs"));
}
