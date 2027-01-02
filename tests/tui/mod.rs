//! Drives an agent's real terminal interface through Y against a local stand-in model.

use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    os::windows::process::CommandExt,
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

pub const WAIT: Duration = Duration::from_secs(45);
const DETACHED_PROCESS: u32 = 8;

pub struct Tui {
    child: Child,
    stdin: ChildStdin,
    screen: Arc<Mutex<vt100::Parser>>,
}

impl Tui {
    pub fn start(command: &mut Command) -> Self {
        let mut child = command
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
        Self {
            stdin: child.stdin.take().unwrap(),
            child,
            screen,
        }
    }

    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    pub fn text(&self) -> String {
        self.screen.lock().unwrap().screen().contents()
    }

    pub fn wait_for(&self, goal: &str, reached: impl Fn(&vt100::Screen) -> bool) {
        let started = Instant::now();
        while !reached(self.screen.lock().unwrap().screen()) {
            assert!(
                started.elapsed() < WAIT,
                "The agent did not show {goal}:\n{}",
                self.text()
            );
            thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn see(&self, text: &str) {
        self.wait_for(text, |screen| screen.contents().contains(text));
    }

    pub fn shows(&self, text: &str) -> bool {
        self.text().contains(text)
    }

    /// Types like a person at a Windows console, which sends each key press and release.
    pub fn type_keys(&mut self, text: &str) {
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

    #[allow(dead_code, reason = "only some agents' tests paste")]
    pub fn paste(&mut self, text: &str) {
        write!(self.stdin, "\x1b[200~{text}\x1b[201~").unwrap();
    }

    pub fn press_enter(&mut self) {
        // Agents treat Enter right after fast input as part of a paste.
        thread::sleep(Duration::from_millis(400));
        self.type_keys("\r");
    }

    /// Waits for what the stand-in model received from the agent.
    pub fn receive(&self, outputs: &mpsc::Receiver<String>) -> String {
        outputs
            .recv_timeout(WAIT)
            .unwrap_or_else(|_| panic!("The agent sent nothing to the model:\n{}", self.text()))
    }
}

/// A command without the settings of an agent or a wrapper that runs the tests.
pub fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    for (variable, _) in env::vars_os() {
        let name = variable.to_string_lossy().to_uppercase();
        if ["CODEX", "CLAUDE", "ANTHROPIC", "Y_"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
        {
            command.env_remove(variable);
        }
    }
    command
}

/// Writes a shim that starts the agent with this build of Y first on PATH. Returns that PATH.
/// The PTY restores the registry PATH and TEMP, so only a shim can set them for the agent.
pub fn shim(agent: &str, home: &Path) -> String {
    let path = env::var("PATH").unwrap();
    // Codex cannot start the Microsoft Store PowerShell in its sandbox.
    let folders = path.split(';').filter(|dir| !dir.contains("WindowsApps"));
    let y = Path::new(env!("CARGO_BIN_EXE_y")).parent().unwrap();
    let path = std::iter::once(y.to_str().unwrap())
        .chain(folders)
        .collect::<Vec<_>>()
        .join(";");
    let shim = format!(
        "@echo off\r\nset \"PATH={path}\"\r\nset \"TEMP={0}\"\r\nset \"TMP={0}\"\r\n{agent} %*\r\n",
        home.join("workspace").display()
    );
    fs::write(home.join(format!("{agent}.cmd")), shim).unwrap();
    format!("{};{path}", home.display())
}

pub fn copy_skills(from: &str, to: &Path) {
    for skill in fs::read_dir(from).unwrap() {
        let skill = skill.unwrap();
        let copy = to.join(skill.file_name());
        fs::create_dir_all(&copy).unwrap();
        fs::copy(skill.path().join("SKILL.md"), copy.join("SKILL.md")).unwrap();
    }
}

/// Checks that the source has a test named after each skill.
pub fn assert_skills_have_tests(skills: &str, source: &str) {
    for entry in fs::read_dir(skills).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        // y-windows is a guide. The others are commands.
        if name != "y-windows" {
            let test = format!("fn {}()", name.replace('-', "_"));
            assert!(source.contains(&test), "{name} has no test");
        }
    }
}

/// Serves a model on a local port. `reply` turns a request into the events of its answer.
pub fn serve(
    reply: fn(&Value, &mpsc::Sender<String>) -> Vec<Value>,
) -> (u16, mpsc::Receiver<String>) {
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = model.local_addr().unwrap().port();
    let (sender, outputs) = mpsc::channel();
    thread::spawn(move || {
        for request in model.incoming() {
            let sender = sender.clone();
            thread::spawn(move || answer(request.unwrap(), |request| reply(request, &sender)));
        }
    });
    (port, outputs)
}

fn answer(mut stream: TcpStream, reply: impl Fn(&Value) -> Vec<Value>) {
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
    let mut events = String::new();
    for event in reply(&serde_json::from_slice(&body).unwrap_or_default()) {
        events += &format!(
            "event: {}\ndata: {event}\n\n",
            event["type"].as_str().unwrap_or("message")
        );
    }
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{events}",
        events.len()
    );
}
