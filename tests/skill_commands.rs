//! Runs every Y skill command in the real Codex TUI against a local stand-in model.
//! Needs Codex on PATH: `cargo test --test skill_commands -- --include-ignored`
#![cfg(windows)]

use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    iter,
    net::{TcpListener, TcpStream},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

const SKILLS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/skills");
const WAIT: Duration = Duration::from_secs(45);
const SKILL_MENU: &str = "enter insert";
const DETACHED_PROCESS: u32 = 8;

struct Codex {
    child: Child,
    stdin: ChildStdin,
    screen: Arc<Mutex<vt100::Parser>>,
    outputs: mpsc::Receiver<String>,
    home: PathBuf,
}

impl Codex {
    /// Starts on Codex's background server with colors, or on a private server without them.
    /// Codex draws its composer differently with colors. Only a private server inherits Y's
    /// environment.
    fn start(name: &str, background: bool) -> Self {
        let model = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = model.local_addr().unwrap().port();
        let (sender, outputs) = mpsc::channel();
        thread::spawn(move || {
            for request in model.incoming() {
                let sender = sender.clone();
                thread::spawn(move || answer(request.unwrap(), &sender));
            }
        });

        let home = Path::new(env!("CARGO_TARGET_TMPDIR"))
            // The server's socket path must stay under 108 characters.
            .join(format!(
                "{name}-{}-{}",
                std::process::id(),
                u8::from(background)
            ));
        let workspace = home.join("workspace");
        for skill in fs::read_dir(SKILLS).unwrap() {
            let skill = skill.unwrap();
            let copy = workspace.join(".agents/skills").join(skill.file_name());
            fs::create_dir_all(&copy).unwrap();
            fs::copy(skill.path().join("SKILL.md"), copy.join("SKILL.md")).unwrap();
        }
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

        // The PTY restores the registry PATH and TEMP. Set them again so Codex's sandbox stays in
        // this folder and skips the Microsoft Store PowerShell, which it cannot start.
        let path = env::var("PATH").unwrap();
        let folders = path.split(';').filter(|dir| !dir.contains("WindowsApps"));
        let y = Path::new(env!("CARGO_BIN_EXE_y")).parent().unwrap();
        let path = iter::once(y.to_str().unwrap())
            .chain(folders)
            .collect::<Vec<_>>()
            .join(";");
        let shim = format!(
            "@echo off\r\nset \"PATH={path}\"\r\nset \"TEMP={0}\"\r\nset \"TMP={0}\"\r\ncodex %*\r\n",
            workspace.display()
        );
        fs::write(home.join("codex.cmd"), shim).unwrap();
        let mut command = command(Path::new(env!("CARGO_BIN_EXE_y")), &home);
        command.arg("codex");
        if background {
            assert!(server(&home, "start"), "Could not start the Codex server");
            command.env("COLORTERM", "truecolor").env_remove("NO_COLOR");
        } else {
            command.arg("--no-daemon").env("NO_COLOR", "1");
        }
        let mut child = command
            .current_dir(workspace)
            .env("PATH", format!("{};{path}", home.display()))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Y copies the size of its console. Without one, it uses 100 by 30 like the screen here.
            .creation_flags(DETACHED_PROCESS)
            .spawn()
            .unwrap();
        let screen = Arc::new(Mutex::new(vt100::Parser::new(30, 100, 0)));
        let mut stdout = child.stdout.take().unwrap();
        let display = Arc::clone(&screen);
        thread::spawn(move || {
            let mut buffer = [0; 8192];
            while let Ok(count @ 1..) = stdout.read(&mut buffer) {
                display.lock().unwrap().process(&buffer[..count]);
            }
        });
        let codex = Self {
            stdin: child.stdin.take().unwrap(),
            child,
            screen,
            outputs,
            home,
        };
        codex.see("stand-in default");
        codex
    }

    fn wait_for(&self, goal: &str, reached: impl Fn(&vt100::Screen) -> bool) {
        let started = Instant::now();
        while !reached(self.screen.lock().unwrap().screen()) {
            assert!(
                started.elapsed() < WAIT,
                "Codex did not show {goal}:\n{}",
                self.screen.lock().unwrap().screen().contents()
            );
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn see(&self, text: &str) {
        self.wait_for(text, |screen| screen.contents().contains(text));
    }

    fn shows(&self, text: &str) -> bool {
        let screen = self.screen.lock().unwrap();
        screen.screen().contents().contains(text)
    }

    /// Types like a person at a Windows console, which sends each key press and release.
    fn type_keys(&mut self, text: &str) {
        for character in text.chars() {
            let code = character as u32;
            // Letters, Space and Enter have their own key codes. 189 is a punctuation key.
            let key = match character {
                '0'..='9' | 'a'..='z' | 'A'..='Z' | ' ' | '\r' => {
                    character.to_ascii_uppercase() as u32
                }
                _ => 189,
            };
            let events = format!("\x1b[{key};0;{code};1;0;1_\x1b[{key};0;{code};0;0;1_");
            self.stdin.write_all(events.as_bytes()).unwrap();
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn press_enter(&mut self) {
        // Codex treats Enter right after fast input as part of a paste.
        thread::sleep(Duration::from_millis(400));
        self.type_keys("\r");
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
        let result = self.outputs.recv_timeout(WAIT).unwrap_or_else(|_| {
            panic!(
                "Codex did not run the command:\n{}",
                self.screen.lock().unwrap().screen().contents()
            )
        });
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

fn command(program: &Path, home: &Path) -> Command {
    let mut command = Command::new(program);
    for (variable, _) in env::vars_os() {
        let name = variable.to_string_lossy().to_uppercase();
        if name.starts_with("CODEX_") || name.starts_with("Y_") {
            command.env_remove(variable);
        }
    }
    command.env("CODEX_HOME", home);
    command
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
        let _ = self.child.kill();
        let _ = self.child.wait();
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
fn answer(mut stream: TcpStream, outputs: &mpsc::Sender<String>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        if line.trim().is_empty() {
            break;
        }
        if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let request: Value = serde_json::from_slice(&body).unwrap_or_default();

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
    let mut events = String::new();
    for event in [
        json!({ "type": "response.created", "response": { "id": "response" } }),
        json!({ "type": "response.output_item.done", "item": item }),
        json!({ "type": "response.completed", "response": { "id": "response", "usage": {
            "input_tokens": 0, "output_tokens": 0, "total_tokens": 0
        } } }),
    ] {
        events += &format!(
            "event: {}\ndata: {event}\n\n",
            event["type"].as_str().unwrap()
        );
    }
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{events}",
        events.len()
    );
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
        assert_eq!(codex.output(), server);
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
    let source = include_str!("skill_commands.rs");
    for entry in fs::read_dir(SKILLS).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        // y-windows is a guide. The others are commands.
        if name != "y-windows" {
            let test = format!("fn {}()", name.replace('-', "_"));
            assert!(source.contains(&test), "{name} has no test");
        }
    }
}
