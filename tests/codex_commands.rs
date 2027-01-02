//! Runs every Codex skill command in the real Codex TUI against a local stand-in model.
//! Needs Codex on PATH: `cargo test --test codex_commands -- --include-ignored`
#![cfg(windows)]

mod tui;

use std::{
    env, fs,
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use serde_json::{Value, json};
use tui::Tui;

const SKILLS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/skills/codex");
const SKILL_MENU: &str = "enter insert";

struct Codex {
    tui: Tui,
    outputs: mpsc::Receiver<String>,
    home: PathBuf,
}

impl Codex {
    /// Starts on Codex's background server with colors, or on a private server without them.
    /// Codex draws its composer differently with colors. Only a private server inherits Y's
    /// environment.
    fn start(name: &str, background: bool) -> Self {
        let (port, outputs) = tui::serve(reply);
        let home = Path::new(env!("CARGO_TARGET_TMPDIR"))
            // The server's socket path must stay under 108 characters.
            .join(format!(
                "{name}-{}-{}",
                std::process::id(),
                u8::from(background)
            ));
        let workspace = home.join("workspace");
        tui::copy_skills(SKILLS, &workspace.join(".agents/skills"));
        let config = format!(
            "model = 'stand-in'\nmodel_provider = 'local'\ncheck_for_update_on_startup = false\n\
             [analytics]\nenabled = false\n\
             [tui]\nstatus_line = ['model-with-reasoning', 'permissions', 'approval-mode']\n\
             [model_providers.local]\nname = 'local'\nbase_url = 'http://127.0.0.1:{port}/v1'\nwire_api = 'responses'\n\
             [windows]\nsandbox = 'unelevated'\n\
             [projects.'{}']\ntrust_level = 'trusted'\n",
            workspace.display().to_string().to_lowercase()
        );
        fs::write(home.join("config.toml"), config).unwrap();

        let path = tui::shim("codex", &home);
        let mut command = command(Path::new(env!("CARGO_BIN_EXE_y")), &home);
        command.arg("codex");
        if background {
            assert!(
                elevated() || server(&home, "start"),
                "Could not start the Codex server"
            );
            command.env("COLORTERM", "truecolor").env_remove("NO_COLOR");
        } else {
            command.arg("--no-daemon").env("NO_COLOR", "1");
        }
        command.current_dir(workspace).env("PATH", path);
        let codex = Self {
            tui: Tui::start(&mut command),
            outputs,
            home,
        };
        codex.see("stand-in default");
        codex
    }

    /// Submits a prompt once Codex shows it in the composer, which holds the cursor.
    fn submit(&mut self, text: &str) {
        self.type_keys(text);
        let prompt = format!("› {text}");
        self.wait_for(&prompt, |screen| {
            let (row, _) = screen.cursor_position();
            let mut rows = screen.rows(0, screen.size().1);
            rows.nth(row.into()).is_some_and(|row| row.trim() == prompt)
        });
        if text.starts_with('$') && !text.contains(' ') {
            self.see(SKILL_MENU);
        }
        self.press_enter();
    }

    /// Submits a skill command that the first Enter completed from the skill menu.
    fn submit_completed(&mut self) {
        self.wait_for("a closed skill menu", |screen| {
            !screen.contents().contains(SKILL_MENU)
        });
        self.press_enter();
    }

    /// Submits $y-perms and returns what its command printed.
    fn perms(&mut self) -> String {
        self.submit("$y-perms");
        self.submit_completed();
        self.output()
    }

    fn output(&self) -> String {
        let result = self.receive(&self.outputs);
        let (_, output) = result.split_once("Output:\n").expect(&result);
        output.replace("\r\n", "\n")
    }

    fn select(&mut self, command: &str, label: &str) {
        self.submit(command);
        self.check(label);
    }

    fn check(&mut self, label: &str) {
        if label == "Full Access" {
            self.see("Enable full access?");
            self.press_enter();
        }
        // The status line changes once the level applies. Codex can hold a prompt sent before that.
        let status = match label {
            "Read Only" | "Full Access" => label.into(),
            _ => format!("Workspace · {label}"),
        };
        self.see(&format!("stand-in default · {status}"));
        assert_eq!(self.perms(), format!("{label}\n"));
    }
}

impl Deref for Codex {
    type Target = Tui;

    fn deref(&self) -> &Tui {
        &self.tui
    }
}

impl DerefMut for Codex {
    fn deref_mut(&mut self) -> &mut Tui {
        &mut self.tui
    }
}

fn command(program: &Path, home: &Path) -> Command {
    let mut command = tui::command(program);
    command.env("CODEX_HOME", home);
    command
}

/// Codex refuses its background server to administrators, which GitHub's runners are. It then
/// starts a private server itself.
fn elevated() -> bool {
    let whoami = Path::new(&env::var_os("SystemRoot").unwrap()).join("System32/whoami.exe");
    let groups = Command::new(whoami).arg("/groups").output().unwrap();
    String::from_utf8_lossy(&groups.stdout).contains("S-1-16-12288")
}

/// Controls the background server for one test home.
fn server(home: &Path, action: &str) -> bool {
    command(&home.join("codex.cmd"), home)
        .args(["app-server", "daemon", action])
        .env("TEST_SERVER", "background")
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Runs a check on each server.
fn on_each_server(name: &str, check: impl Fn(&mut Codex)) {
    for background in [true, false] {
        check(&mut Codex::start(name, background));
    }
}

impl Drop for Codex {
    fn drop(&mut self) {
        self.stop();
        // Stopping the server leaves its updater, which keeps the test's output open.
        let updater = self.home.join("app-server-daemon/daemon-updater.pid");
        if let Ok(updater) = fs::read_to_string(updater) {
            let updater: Value = serde_json::from_str(&updater).unwrap_or_default();
            let _ = Command::new("taskkill")
                .args(["/F", "/PID", &updater["pid"].to_string()])
                .output();
            server(&self.home, "stop");
        }
        let _ = fs::remove_dir_all(&self.home);
    }
}

/// Runs the first backticked command in the prompt or skill, then reports its output.
fn reply(request: &Value, outputs: &mpsc::Sender<String>) -> Vec<Value> {
    let mut item = json!({
        "type": "message", "role": "assistant", "id": "reply",
        "content": [{ "type": "output_text", "text": "Done." }]
    });
    let has_tools = request["tools"].as_array().is_some_and(|t| !t.is_empty());
    if let Some(last) = request["input"].as_array().and_then(|input| input.last())
        && has_tools
    {
        if let Some(output) = last["output"].as_str() {
            outputs.send(output.into()).unwrap();
        } else if let Some(command) = last["content"][0]["text"]
            .as_str()
            .and_then(|text| text.split('`').nth(1))
        {
            let mut arguments = json!({ "cmd": command });
            if command.contains("needs-approval") {
                arguments["sandbox_permissions"] = "require_escalated".into();
                arguments["justification"] = "Run the test command?".into();
            }
            item = json!({
                "type": "function_call", "call_id": "call", "name": "exec_command",
                "arguments": arguments.to_string()
            });
        }
    }
    vec![
        json!({ "type": "response.created", "response": { "id": "response" } }),
        json!({ "type": "response.output_item.done", "item": item }),
        json!({ "type": "response.completed", "response": { "id": "response", "usage": {
            "input_tokens": 0, "output_tokens": 0, "total_tokens": 0
        } } }),
    ]
}

#[test]
#[ignore = "needs Codex"]
fn y_ask_for_approval() {
    // Codex starts a trusted project in this level, so leave it first.
    on_each_server("ask-for-approval", |codex| {
        codex.select("$y-read-only", "Read Only");
        codex.select("$y-ask-for-approval", "Ask for approval");
    });
}

#[test]
#[ignore = "needs Codex"]
fn y_approve_for_me() {
    on_each_server("approve-for-me", |codex| {
        codex.select("$y-approve-for-me", "Approve for me");
    });
}

#[test]
#[ignore = "needs Codex"]
fn y_full_access() {
    on_each_server("full-access", |codex| {
        codex.select("$y-full-access", "Full Access");
    });
}

#[test]
#[ignore = "needs Codex"]
fn y_read_only() {
    on_each_server("read-only", |codex| {
        codex.submit("$y-read-on");
        codex.submit_completed();
        codex.check("Read Only");
    });
}

#[test]
#[ignore = "needs Codex"]
fn y_perms() {
    for (background, server) in [(true, "background\n"), (false, "\n")] {
        let mut codex = Codex::start("perms", background);
        assert_eq!(codex.perms(), "Ask for approval\n");
        // Confirm which server ran the command. Codex can fall back to a private one.
        codex.submit("Run `Write-Output \"$env:TEST_SERVER\"`");
        assert_eq!(codex.output(), if elevated() { "\n" } else { server });
    }
}

#[test]
#[ignore = "needs Codex"]
fn y_to_all() {
    on_each_server("to-all", check_y_to_all);
}

fn check_y_to_all(codex: &mut Codex) {
    let prompt = "Run `Write-Output needs-approval`";
    let question = "Would you like to run the following command?";
    codex.submit("$y-to-all off");
    codex.submit(prompt);
    codex.see(question);
    thread::sleep(Duration::from_secs(1));
    assert!(codex.shows(question), "Y approved while off");

    // Y holds a command typed here. A level command must not accept the open request.
    codex.type_keys("$y-read-only\r");
    thread::sleep(Duration::from_secs(2));
    assert!(
        codex.shows(question),
        "A level command answered an approval"
    );
    codex.type_keys("$y-to-all off\r");
    thread::sleep(Duration::from_secs(1));
    assert!(codex.shows(question), "Turning Y off answered an approval");

    codex.type_keys("$y-to-all\r");
    assert_eq!(codex.output(), "needs-approval\n");

    // Alongside other text, Y applies the command when the user submits the prompt.
    codex.submit("Carry on $y-to-all off please");
    codex.output();
    codex.submit(prompt);
    codex.see(question);
    thread::sleep(Duration::from_secs(1));
    assert!(
        codex.shows(question),
        "Y approved after a prompt turned it off"
    );
}

#[test]
fn every_skill_command_has_a_test() {
    tui::assert_skills_have_tests(SKILLS, include_str!("codex_commands.rs"));
}
