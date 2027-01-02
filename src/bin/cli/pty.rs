#[path = "pty_prompt.rs"]
mod prompt;

use crate::perms;

use std::{
    env,
    error::Error,
    ffi::OsString,
    fs::{File, OpenOptions},
    io::{self, IsTerminal, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    process::ExitCode,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use portable_pty::{CommandBuilder, PtySize, native_pty_system};
#[cfg(not(windows))]
use rustix::termios::{self, OptionalActions};

const CONTROL: &str = "Y_PTY_CONTROL";
const CLI: &str = "Y_PTY_CLI";
const CONTROL_TIMEOUT: Duration = Duration::from_secs(1);
/// Asks the wrapper for Claude Code's mode. The other control requests, 1 and 0, set Y all.
const MODE: u8 = b'?';
const FRAME_SETTLE: Duration = Duration::from_millis(125);
const TICK: Duration = Duration::from_millis(25);
const IDLE_TICK: Duration = Duration::from_millis(100);
const STARTUP: Duration = Duration::from_millis(500);
const LEVEL_TIMEOUT: Duration = Duration::from_secs(5);
const TOGGLE: &[u8] = b"$y-to-all";
/// The Codex level commands, with the permission profile that each selects.
const CODEX_LEVELS: [(&str, &str); 4] = [
    ("y-ask-for-approval", ":ask-for-approval"),
    ("y-approve-for-me", ":approve-for-me"),
    ("y-full-access", ":danger-full-access"),
    ("y-read-only", ":read-only"),
];
/// The Claude Code level commands, with the mode that each selects as the status line names it.
const CLAUDE_LEVELS: [(&str, &str); 5] = [
    ("y-manual", "manual mode"),
    ("y-accept-edits", "accept edits"),
    ("y-plan", "plan mode"),
    ("y-auto", "auto mode"),
    ("y-bypass-permissions", BYPASS),
];
/// Claude Code draws the second one in a console that may lack symbols, such as the classic one.
const CLAUDE_MARKERS: [char; 2] = ['❯', '>'];
/// Claude Code offers this mode only at launch, so no command selects it.
const DONT_ASK: &str = "don't ask";
const BYPASS: &str = "bypass permissions";
/// Claude Code ignores keys while a prompt opens, and can show the same prompt twice in a row.
const CLAUDE_RETRY: Duration = Duration::from_secs(1);
const SHIFT_TAB: &[u8] = b"\x1b[Z";
const CLEAR_LINE: &[u8] = b"\x15";
const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Agent {
    Codex,
    Claude,
}

/// The prompts that Y handles itself.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Command {
    All(bool),
    /// Submits this Codex permission profile.
    Profile(&'static str),
    /// Selects this Claude Code permission mode.
    Mode(&'static str),
    /// Tells the Claude Code y-perms skill which mode is on.
    Perms,
}

impl Command {
    fn parse(prompt: &str, agent: Agent) -> Option<Self> {
        let prompt = prompt.trim();
        let claude = agent == Agent::Claude;
        let slash = prompt.starts_with('/');
        let name = prompt
            .strip_prefix(['$', '/'])
            .filter(|_| claude || !slash)?;
        let select = |levels: &[(&str, &'static str)]| {
            levels
                .iter()
                .find(|(level, _)| *level == name)
                .map(|level| level.1)
        };
        match name {
            // Y all takes its $ command in every program.
            "y-to-all" => Some(Self::All(true)),
            "y-to-all off" => Some(Self::All(false)),
            "y-perms" if claude && slash => Some(Self::Perms),
            _ if claude && slash => select(&CLAUDE_LEVELS).map(Self::Mode),
            _ if claude => None,
            _ => select(&CODEX_LEVELS).map(Self::Profile),
        }
    }
}

struct Input {
    writer: Option<Box<dyn Write + Send>>,
    armed: bool,
    command_pending: bool,
    manual_at: Option<Instant>,
    pending_escape: Option<Instant>,
    approval_log: Option<File>,
}

impl Input {
    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let writer = self.writer.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
        writer.write_all(bytes)?;
        writer.flush()
    }

    fn arm(&mut self, armed: bool) {
        self.armed = armed;
        self.manual_at = None;
        set_terminal_title(if armed { "Y all on" } else { "Y all off" });
    }

    fn log_approval(&mut self, source: &str) {
        if let Some(log) = &mut self.approval_log {
            let event = serde_json::json!({
                "event": "approval_submitted",
                "source": source,
                "pid": std::process::id(),
                "unix_ms": SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis(),
            });
            if let Err(error) = log.write_all(format!("{event}\n").as_bytes()) {
                self.approval_log = None;
                eprintln!("Y could not write the approval log: {error}");
            }
        }
    }

    fn flush_idle_escape(&mut self) -> io::Result<()> {
        if self
            .pending_escape
            .is_some_and(|since| since.elapsed() >= IDLE_TICK)
        {
            self.pending_escape = None;
            self.write(b"\x1b")?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct LocalCommands {
    word: Vec<u8>,
    escape: Vec<u8>,
    deferred_escape: bool,
    output: Vec<u8>,
    awaiting_option: bool,
    has_message: bool,
    toggle: Option<bool>,
    multiple: bool,
    pasting: bool,
    skip_lf: bool,
}

impl LocalCommands {
    fn forward(&mut self, input: &mut Input, bytes: &[u8]) -> io::Result<()> {
        let mut output = std::mem::take(&mut self.output);
        output.clear();
        if self.deferred_escape && self.escape == b"\x1b" && input.pending_escape.take().is_none() {
            self.deferred_escape = false;
        }
        for (offset, &byte) in bytes.iter().enumerate() {
            if std::mem::take(&mut self.skip_lf) && byte == b'\n' {
                continue;
            }
            let csi = bytes.get(offset + 1).is_none_or(|&next| next == b'[');
            let Some(byte) = self.forward_escape(byte, csi, &mut output) else {
                continue;
            };

            if !self.pasting {
                match byte {
                    b'\r' | b'\n' => {
                        self.finish_word(&mut output);
                        self.finish_option();
                        if self.multiple {
                            notify(
                                "Y: Multiple permission commands in one prompt. Submit each command separately.",
                            );
                            self.skip_lf = byte == b'\r';
                        } else if let Some(armed) = self.toggle {
                            input.arm(armed);
                            if self.has_message {
                                output.push(byte);
                            }
                            self.skip_lf = byte == b'\r';
                        } else {
                            output.push(byte);
                        }
                        self.clear_submission();
                        continue;
                    }
                    b'\x03' | b'\x15' => self.clear_submission(),
                    b'\x08' | b'\x7f' if self.word.pop().is_some() => continue,
                    _ => {}
                }
            }

            if byte == b'$' {
                self.finish_word(&mut output);
                self.word.push(byte);
                continue;
            }

            if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-') {
                if self.word.is_empty() && !self.awaiting_option {
                    output.push(byte);
                    self.has_message = true;
                } else {
                    // Hold a possible toggle so its y cannot approve a displayed menu.
                    self.word.push(byte);
                    if !TOGGLE.starts_with(&self.word)
                        && !(self.awaiting_option
                            && (b"off".starts_with(&self.word) || b"then".starts_with(&self.word)))
                    {
                        self.forward_word(&mut output);
                    }
                }
                continue;
            }

            let removed = self.finish_word(&mut output);
            if matches!(byte, b' ' | b'\t') && (removed || self.awaiting_option) {
                continue;
            }
            self.finish_option();
            output.push(byte);
            self.has_message |= !byte.is_ascii_whitespace() && !byte.is_ascii_control();
        }

        input.pending_escape = (self.deferred_escape && self.escape == b"\x1b").then(Instant::now);
        input.command_pending =
            !self.word.is_empty() || self.awaiting_option || self.toggle.is_some();
        let result = if output.is_empty() {
            Ok(())
        } else {
            input.write(&output)
        };
        self.output = output;
        result
    }

    fn finish_word(&mut self, output: &mut Vec<u8>) -> bool {
        match self.word.as_slice() {
            TOGGLE => {
                self.finish_option();
                self.awaiting_option = true;
            }
            b"off" if self.awaiting_option => self.record_toggle(false),
            b"then" if self.awaiting_option => self.record_toggle(true),
            _ => {
                self.forward_word(output);
                return false;
            }
        }
        self.word.clear();
        true
    }

    fn record_toggle(&mut self, armed: bool) {
        self.multiple |= self.toggle.replace(armed).is_some();
        self.awaiting_option = false;
    }

    fn finish_option(&mut self) {
        if self.awaiting_option {
            self.record_toggle(true);
        }
    }

    fn forward_word(&mut self, output: &mut Vec<u8>) {
        if !self.word.is_empty() {
            self.finish_option();
            output.append(&mut self.word);
            self.has_message = true;
        }
    }

    fn clear_submission(&mut self) {
        self.word.clear();
        self.awaiting_option = false;
        self.has_message = false;
        self.toggle = None;
        self.multiple = false;
    }

    fn forward_escape(&mut self, byte: u8, csi: bool, output: &mut Vec<u8>) -> Option<u8> {
        if byte == b'\x1b' {
            if self.deferred_escape {
                output.append(&mut self.escape);
            }
            self.deferred_escape =
                csi && (!self.word.is_empty() || self.awaiting_option || self.toggle.is_some());
            self.finish_word(output);
            self.escape.clear();
            self.escape.push(byte);
            if !self.deferred_escape {
                output.push(byte);
            }
            return None;
        }
        if self.escape.is_empty() {
            return Some(byte);
        }
        if self.escape == b"\x1b" && byte != b'[' {
            if std::mem::take(&mut self.deferred_escape) {
                output.push(b'\x1b');
            }
            if !self.pasting {
                self.clear_submission();
            }
            self.escape.clear();
            return Some(byte);
        }

        self.escape.push(byte);
        if !self.deferred_escape {
            output.push(byte);
        }
        if self.escape.len() < 32
            && self.escape[2..]
                .iter()
                .all(|byte| (0x20..=0x3f).contains(byte))
        {
            return None;
        }

        if std::mem::take(&mut self.deferred_escape) {
            // ConPTY encodes Enter as CSI Vk;Sc;Uc;Kd;Cs;Rc _. Keep modified keys intact.
            if win32_key(&self.escape) == Some(&b"\r"[..]) {
                self.escape.clear();
                return Some(b'\r');
            }
            output.extend_from_slice(&self.escape);
        }
        match self.escape.as_slice() {
            PASTE_START => self.pasting = true,
            PASTE_END => self.pasting = false,
            _ => {}
        }
        self.escape.clear();
        None
    }
}

#[test]
fn recognizes_unmodified_windows_approval_keys() {
    assert_eq!(win32_key(b"\x1b[13;28;13;1;288;1_"), Some(&b"\r"[..]));
    assert_eq!(win32_key(b"\x1b[89;21;121;1;0;1_"), Some(&b"y"[..]));
    assert_eq!(win32_key(b"\x1b[49;2;49;1;0;1_"), Some(&b"1"[..]));
    assert!(win32_key(b"\x1b[13;28;13;0;288;1_").is_none());
    assert!(win32_key(b"\x1b[13;28;13;1;8;1_").is_none());
    assert_eq!(
        win32_key(b"\x1b[13;28;13;1;0;1_\x1b[13;28;0;0;0;1_"),
        Some(&b"\r"[..])
    );
    assert!(win32_key(b"\x1b[13;28;13;1;0;1_\x1b[13;28;13;1;0;1_").is_none());
    assert!(win32_key(b"\x1b[13;28;13;1;0;1_\x1b[89;21;0;0;0;1_").is_none());
}

fn win32_key(bytes: &[u8]) -> Option<&'static [u8]> {
    let mut events = bytes.split_inclusive(|&byte| byte == b'_');
    let [key, scan, character, b"1", modifiers, _] = win32_key_fields(events.next()?)? else {
        return None;
    };
    // ConPTY can deliver the Enter press and release in the same read.
    if let Some(release) = events.next() {
        let [released_key, released_scan, _, b"0", _, _] = win32_key_fields(release)? else {
            return None;
        };
        if (released_key, released_scan) != (key, scan) || events.next().is_some() {
            return None;
        }
    }
    let flags = std::str::from_utf8(modifiers).ok()?.parse::<u32>().ok()?;
    if flags & 0x1f != 0 {
        return None;
    }
    match (key, character) {
        (b"13", b"0" | b"13") => Some(&b"\r"[..]),
        (b"89", b"121") => Some(b"y"),
        (b"49" | b"97", b"49") => Some(b"1"),
        _ => None,
    }
}

fn win32_key_fields(bytes: &[u8]) -> Option<[&[u8]; 6]> {
    let mut fields = bytes
        .strip_prefix(b"\x1b[")?
        .strip_suffix(b"_")?
        .split(|&byte| byte == b';');
    let fields_array = [
        fields.next()?,
        fields.next()?,
        fields.next()?,
        fields.next()?,
        fields.next()?,
        fields.next()?,
    ];
    fields.next().is_none().then_some(fields_array)
}

#[cfg(test)]
mod command_tests {
    use std::sync::{Arc, Mutex};

    use super::{
        Agent, Command, Input, LocalCommands, claude_mode, complete, composer, directive, hold,
        split_reports, typed,
    };

    #[derive(Default)]
    struct Capture(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Capture {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn toggles_when_submitting_a_directive_with_or_without_message_text() {
        let capture = Capture::default();
        let sent = Arc::clone(&capture.0);
        let mut input = Input {
            writer: Some(Box::new(capture)),
            armed: false,
            command_pending: false,
            manual_at: None,
            pending_escape: None,
            approval_log: None,
        };
        let mut commands = LocalCommands::default();

        commands.forward(&mut input, b"\x1b[19;").unwrap();
        commands.forward(&mut input, b"4R").unwrap();
        commands.forward(&mut input, b"$y-to-").unwrap();
        assert!(input.command_pending);
        commands.forward(&mut input, b"all check").unwrap();
        assert!(!input.armed);
        commands.forward(&mut input, b" this\r\n").unwrap();
        assert!(input.armed);
        assert!(!input.command_pending);

        commands.forward(&mut input, b"$y-to-all off\r\n").unwrap();
        assert!(!input.armed);
        commands
            .forward(&mut input, b"keep going $y-to-all\r")
            .unwrap();
        assert!(input.armed);

        commands
            .forward(&mut input, b"\x1b[200~please $y-to-all off stop\x1b[201~\r")
            .unwrap();
        assert!(!input.armed);
        commands
            .forward(&mut input, b"\x1b[200~$y-to-all\x1b[201~\r")
            .unwrap();
        assert!(input.armed);
        commands
            .forward(
                &mut input,
                b"try $y-to-all-extra\r$y-to-all then continue\r",
            )
            .unwrap();
        assert_eq!(
            &*sent.lock().unwrap(),
            b"\x1b[19;4Rcheck this\rkeep going \r\x1b[200~please stop\x1b[201~\r\x1b[200~\x1b[201~try $y-to-all-extra\rcontinue\r"
        );
    }

    #[test]
    fn rejects_duplicate_directives_and_cancels_unsubmitted_changes() {
        let capture = Capture::default();
        let sent = Arc::clone(&capture.0);
        let mut input = Input {
            writer: Some(Box::new(capture)),
            armed: false,
            command_pending: false,
            manual_at: None,
            pending_escape: None,
            approval_log: None,
        };
        let mut commands = LocalCommands::default();
        commands
            .forward(&mut input, b"text $y-to-all $y-to-all off\r\n")
            .unwrap();
        commands
            .forward(&mut input, b"$y-to-all$y-to-all\r")
            .unwrap();
        commands
            .forward(&mut input, b"\x1b[200~$y-to-all\n$y-to-all\x1b[201~\r")
            .unwrap();
        assert!(!input.armed);
        assert!(!input.command_pending);
        assert!(!sent.lock().unwrap().contains(&b'\r'));

        commands.forward(&mut input, b"$y-to-all\r").unwrap();
        assert!(input.armed);
        commands
            .forward(&mut input, b"$y-to-all off please\x03\r")
            .unwrap();
        assert!(input.armed);
    }

    #[test]
    fn reads_a_command_only_when_it_is_the_whole_prompt() {
        for (rows, expected) in [
            ("› $y-read-only ", Some(Command::Profile(":read-only"))),
            ("› $y-to-all off", Some(Command::All(false))),
            (
                "\x1b[1m»\x1b[22m $y-read-only",
                Some(Command::Profile(":read-only")),
            ),
            ("› $y-read-only please", None),
            ("› $y-perms", None),
            ("› $y-accept-edits", None),
            ("› /y-read-only", None),
            ("$y-read-only", None),
            ("› $y-read-only\r\n  and more\x1b[A", None),
            (
                "────\r\n› $y-read-only\r\n\r\n  and more\r\n────\x1b[2;8H",
                None,
            ),
            ("› $y-read-only\r\n\r\n› Ask Codex", None),
            (
                "› $y-read-only\r\n\r\n  and more\r\n\r\n  stand-in default · Workspace\x1b[1;8H",
                None,
            ),
            ("› $y-read-only\r\n\r\n  and more\x1b[1;8H", None),
            (
                "› $y-read-only\r\n\r\n  stand-in default · Workspace\x1b[1;8H",
                Some(Command::Profile(":read-only")),
            ),
            (
                "────\r\n› $y-read-only\r\n────\r\n  status\x1b[2A",
                Some(Command::Profile(":read-only")),
            ),
            ("› $y-read-only\r\n────\r\n  status", None),
        ] {
            let mut parser = vt100::Parser::new(5, 60, 0);
            parser.process(rows.replace("› ", "\x1b[1m›\x1b[22m ").as_bytes());
            let command = composer(parser.screen(), Agent::Codex)
                .and_then(|draft| Command::parse(&draft, Agent::Codex));
            assert_eq!(command, expected, "{rows:?}");
        }

        let mut parser = vt100::Parser::new(6, 60, 0);
        parser.process(
            "────\r\n\x1b[1m›\x1b[22m A heading\r\n\r\n  › $y-read-only\r\n────\x1b[4;10H"
                .as_bytes(),
        );
        let draft = composer(parser.screen(), Agent::Codex).unwrap();
        assert!(draft.starts_with("A heading"));
        assert!(draft.ends_with("› $y-read-only"));
        assert_eq!(Command::parse(&draft, Agent::Codex), None);
    }

    #[test]
    fn reads_the_claude_composer_and_mode_between_its_rules() {
        let rule = "─".repeat(60);
        for (draft, expected) in [
            ("❯\u{a0}/y-plan", Some(Command::Mode("plan mode"))),
            ("❯ /y-accept-edits ", Some(Command::Mode("accept edits"))),
            ("❯ /y-to-all off", Some(Command::All(false))),
            ("❯ $y-to-all", Some(Command::All(true))),
            ("❯ $y-plan", None),
            ("❯ $y-perms", None),
            ("❯ /y-perms", Some(Command::Perms)),
            ("❯ /y-perms Auto", None),
            ("❯ /y-read-only", None),
            ("❯ /y-dont-ask", None),
            ("❯ /y-plan please", None),
            ("❯ /y-plan\r\n  and more", None),
            ("! /y-plan", None),
        ] {
            let mut parser = vt100::Parser::new(12, 60, 0);
            // Earlier prompts have the same marker, and a session name sits in the upper rule.
            let screen = format!(
                "❯ /y-auto\r\n\r\n● Done.\r\n{} name ─\r\n{draft}\r\n{rule}\r\n  status\r\n  ⏵⏵ auto mode on",
                "─".repeat(53)
            );
            parser.process(screen.as_bytes());
            let command = composer(parser.screen(), Agent::Claude)
                .and_then(|draft| Command::parse(&draft, Agent::Claude));
            assert_eq!(command, expected, "{draft:?}");
            assert_eq!(claude_mode(parser.screen()), Some("auto mode"));
        }

        // A dialog replaces the composer and has one rule above it.
        let mut parser = vt100::Parser::new(12, 60, 0);
        parser.process(format!("❯ /y-auto\r\n{rule}\r\n Bash command\r\n ❯ 1. Yes").as_bytes());
        assert_eq!(composer(parser.screen(), Agent::Claude), None);
        assert_eq!(claude_mode(parser.screen()), None);
    }

    #[test]
    fn completes_a_claude_command_from_the_open_menu() {
        let rule = "─".repeat(60);
        let status = "  ⏸ manual mode on";
        let menu = "  ❯ /y-plan      Switch Claude Code to the Plan\r\n                 level. (user)\r\n    /y-perms     Output the level.";
        let agent = "● Try this.\r\n  ❯ /y-plan";
        for (above, draft, below, expected) in [
            // The fullscreen renderer opens the menu above the composer, the classic one below.
            (menu, "/y-pl", status, "/y-plan"),
            ("", "/y-pl", menu, "/y-plan"),
            ("", "/yplan", menu, "/y-plan"),
            ("", "/y-pl", status, "/y-pl"),
            // An agent can print text like a menu, so it must match what the user typed.
            (agent, "fix it", status, "fix it"),
            (agent, "/help", status, "/help"),
        ] {
            let mut parser = vt100::Parser::new(16, 60, 0);
            let screen = format!("{above}\r\n{rule}\r\n❯ {draft}\r\n{rule}\r\n{below}");
            for screen in [screen.replace('❯', ">"), screen] {
                parser.process(format!("\x1b[2J\x1b[H{screen}").as_bytes());
                let typed = composer(parser.screen(), Agent::Claude).unwrap();
                assert_eq!(typed, draft);
                assert_eq!(complete(parser.screen(), typed), expected);
            }
        }
    }

    #[test]
    fn separates_mouse_and_focus_reports_from_keys() {
        let (reports, keys) =
            split_reports(b"\x1b[I\x1b[<35;10;5M$y\x1b[<0;1;2m\x1b[A\x1b[O\x1b[<x");
        assert_eq!(reports, b"\x1b[I\x1b[<35;10;5M\x1b[<0;1;2m\x1b[O");
        assert_eq!(keys, b"$y\x1b[A\x1b[<x");
    }

    #[test]
    fn reads_one_y_all_directive_in_a_longer_prompt() {
        for (rows, expected) in [
            ("› fix the tests $y-to-all", Some(true)),
            ("› $y-to-all off, then stop", Some(false)),
            ("› a long prompt that wraps $y-to-all\r\n  off", Some(false)),
            ("› $y-to-all and $y-to-all off", None),
            ("› try $y-to-all-extra", None),
            (
                "› 1. Yes, run\r\n  2. Always allow echo $y-to-all now",
                None,
            ),
        ] {
            let mut parser = vt100::Parser::new(5, 60, 0);
            parser.process(rows.replace("› ", "\x1b[1m›\x1b[22m ").as_bytes());
            let prompt = composer(parser.screen(), Agent::Codex).unwrap();
            assert_eq!(directive(&prompt), expected, "{rows:?}");
        }
        assert_eq!(directive("/y-to-all off then stop"), Some(false));
    }

    #[test]
    fn holds_console_keys_until_enter_submits_the_command() {
        let mut held = String::new();
        // Shift, $, y and Backspace as the console sends them, then plain terminal input.
        let keys = b"\x1b[16;42;0;1;16;1_\x1b[52;5;36;1;16;1_\x1b[52;5;36;0;16;1_\x1b[16;42;0;0;0;1_\x1b[89;21;121;1;0;1_\x1b[89;21;121;0;0;1_\x1b[8;14;8;1;0;1_";
        assert_eq!(typed(keys), "$y\x08");
        assert_eq!(hold(&mut held, &typed(keys)), None);
        assert_eq!(held, "$");
        assert_eq!(hold(&mut held, &typed(b"y-to-all off")), None);
        let enter = typed(b"\x1b[13;28;13;1;0;1_\x1b[13;28;13;0;0;1_");
        assert_eq!(hold(&mut held, &enter).as_deref(), Some("$y-to-all off"));
        assert!(held.is_empty());

        assert_eq!(hold(&mut held, "$y-read-only\x1b"), None);
        assert!(held.is_empty());
        assert_eq!(typed(b"\x1b[0;0;27;1;0;1_\x1b[13;28;13;0;0;1_"), "");
    }

    #[test]
    fn handles_windows_enter_on_local_commands_without_consuming_modified_keys() {
        let capture = Capture::default();
        let sent = Arc::clone(&capture.0);
        let mut input = Input {
            writer: Some(Box::new(capture)),
            armed: false,
            command_pending: false,
            manual_at: None,
            pending_escape: None,
            approval_log: None,
        };
        let mut commands = LocalCommands::default();
        let enter = b"\x1b[13;28;13;1;288;1_";
        for split in 0..=enter.len() {
            commands.forward(&mut input, b"$y-to-all").unwrap();
            commands.forward(&mut input, &enter[..split]).unwrap();
            commands.forward(&mut input, &enter[split..]).unwrap();
            assert!(input.armed, "Enter split at byte {split}");
            assert!(!input.command_pending);
            commands.forward(&mut input, b"$y-to-all off\r").unwrap();
        }
        commands.forward(&mut input, b"$y-to-all\r").unwrap();
        assert!(sent.lock().unwrap().is_empty());

        commands
            .forward(&mut input, b"$y-to-all off\x1b[13;28;13;1;16;1_")
            .unwrap();
        assert!(input.armed);
        assert_eq!(&*sent.lock().unwrap(), b"\x1b[13;28;13;1;16;1_");
        commands
            .forward(&mut input, b"\x1b[13;28;13;1;0;1_")
            .unwrap();
        assert!(!input.armed);

        commands.forward(&mut input, b"$y-to-all\x1b").unwrap();
        input.pending_escape = Some(std::time::Instant::now() - super::IDLE_TICK);
        input.flush_idle_escape().unwrap();
        commands.forward(&mut input, b"\r").unwrap();
        assert!(!input.armed);
        assert!(sent.lock().unwrap().ends_with(b"\x1b\r"));
    }
}

/// The text of the keys pressed in console input. Plain terminal input is already text.
fn typed(bytes: &[u8]) -> String {
    let mut text = String::new();
    for part in bytes.split_inclusive(|&byte| byte == b'_') {
        match win32_key_fields(part) {
            // Key 0 marks text without a key, such as a paste marker.
            Some([key, _, character, b"1", ..]) if key != b"0" => text.extend(
                std::str::from_utf8(character)
                    .ok()
                    .and_then(|code| char::from_u32(code.parse().ok()?))
                    .filter(|&character| character != '\0'),
            ),
            Some(_) => {}
            None => text.push_str(&String::from_utf8_lossy(part)),
        }
    }
    text
}

/// Adds typed text to a held command. Returns the command when Enter submits it.
fn hold(held: &mut String, text: &str) -> Option<String> {
    for character in text.chars() {
        match character {
            '\r' | '\n' => return Some(std::mem::take(held)),
            '\x03' | '\x1b' => {
                held.clear();
                return None;
            }
            '\x08' | '\x7f' => {
                held.pop();
            }
            _ => held.push(character),
        }
    }
    None
}

/// Splits the mouse and focus reports that an agent turns on from the keys the user presses.
fn split_reports(mut bytes: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let (mut reports, mut keys) = (Vec::new(), Vec::new());
    while !bytes.is_empty() {
        let length = if bytes.starts_with(b"\x1b[I") || bytes.starts_with(b"\x1b[O") {
            3
        } else {
            bytes.strip_prefix(b"\x1b[<").map_or(0, |report| {
                report
                    .iter()
                    .position(|byte| !byte.is_ascii_digit() && *byte != b';')
                    .filter(|&end| matches!(report[end], b'M' | b'm'))
                    .map_or(0, |end| end + 4)
            })
        };
        let target = if length > 0 { &mut reports } else { &mut keys };
        let (next, rest) = bytes.split_at(length.max(1));
        target.extend_from_slice(next);
        bytes = rest;
    }
    (reports, keys)
}

/// The prompt in the agent's composer.
fn composer(screen: &vt100::Screen, agent: Agent) -> Option<String> {
    let rows: Vec<String> = screen.rows(0, screen.size().1).collect();
    if agent == Agent::Claude {
        let (top, bottom) = claude_composer(&rows)?;
        let draft: Vec<&str> = rows[top + 1..bottom].iter().map(|row| row.trim()).collect();
        return Some(
            draft
                .join(" ")
                .strip_prefix(CLAUDE_MARKERS)?
                .trim()
                .to_owned(),
        );
    }
    // Codex keeps the cursor in its composer.
    let cursor = usize::from(screen.cursor_position().0);
    let (start, _) = rows[..=cursor]
        .iter()
        .enumerate()
        .rev()
        .find(|(index, row)| {
            let text = row.trim_start_matches(' ');
            let (glyph, _) = text.split_once(' ').unwrap_or_default();
            if !matches!(glyph, "›" | "»") {
                return false;
            }
            // Codex draws the prompt marker in bold. A pasted quotation uses the draft's style.
            let column = (row.len() - text.len()) as u16;
            screen
                .cell(*index as u16, column)
                .is_some_and(|cell| cell.bold())
        })?;
    // A framed composer can contain blank lines. The lower rule ends the draft.
    let frame_rule = start
        .checked_sub(1)
        .map(|above| rows[above].trim_end())
        .filter(|rule| !rule.is_empty() && rule.trim_start().trim_matches('─').is_empty());
    let draft_rows = &rows[start..];
    let end = if let Some(rule) = frame_rule {
        draft_rows.iter().position(|row| row.trim_end() == rule)?
    } else {
        let end = draft_rows
            .iter()
            .position(|row| row.trim().trim_matches('─').is_empty())
            .unwrap_or(draft_rows.len());
        // Without a border, the first blank can be inside the draft. The status and hints form
        // one block below its padding, so only treat a recognizable footer as outside the draft.
        let tail = draft_rows.get(end + 1..).unwrap_or_default();
        if let Some(last) = tail.iter().rposition(|row| !row.trim().is_empty()) {
            let footer = &tail[..=last];
            if footer.iter().any(|row| row.trim().is_empty())
                || !footer.iter().any(|row| {
                    row.contains(" · ")
                        || row.contains("? for shortcuts")
                        || row.contains("f2 to view")
                })
            {
                return None;
            }
        }
        end
    };
    if start + end <= cursor {
        return None;
    }
    let draft = draft_rows[..end]
        .iter()
        .map(|row| row.trim())
        .collect::<Vec<_>>()
        .join(" ");
    let (_, text) = draft.split_once(' ')?;
    Some(text.to_owned())
}

/// The rules around the Claude Code composer. Claude Code indents what an agent prints, so a rule
/// at the left edge is its own. A dialog replaces the composer and has only the upper rule.
fn claude_composer(rows: &[String]) -> Option<(usize, usize)> {
    let rule = |row: &String| row.starts_with("──");
    let bottom = rows.iter().rposition(rule)?;
    let top = rows[..bottom].iter().rposition(rule)?;
    Some((top, bottom))
}

/// The status lines below the Claude Code composer.
fn claude_status(screen: &vt100::Screen) -> Option<String> {
    let rows: Vec<String> = screen.rows(0, screen.size().1).collect();
    let (_, bottom) = claude_composer(&rows)?;
    Some(rows[bottom + 1..].join("\n"))
}

fn claude_mode(screen: &vt100::Screen) -> Option<&'static str> {
    let status = claude_status(screen)?;
    CLAUDE_LEVELS
        .iter()
        .map(|level| level.1)
        .chain([DONT_ASK])
        .find(|mode| status.contains(&format!("{mode} on")))
}

/// Completes a command that the user typed in part. Claude Code opens a menu above or below its
/// composer, and Enter runs the highlighted command instead of filling it in.
fn complete(screen: &vt100::Screen, draft: String) -> String {
    let rows: Vec<String> = screen.rows(0, screen.size().1).collect();
    let Some((top, bottom)) = claude_composer(&rows).filter(|_| draft.starts_with('/')) else {
        return draft;
    };
    let menu = |row: &&String| row.starts_with("  ") && !row.trim().is_empty();
    let above = rows[..top].iter().rev().take_while(menu);
    let below = rows[bottom + 1..].iter().take_while(menu);
    above
        .chain(below)
        .find_map(|row| {
            row.strip_prefix("  ")?
                .strip_prefix(CLAUDE_MARKERS)?
                .split_whitespace()
                .next()
        })
        .filter(|command| {
            // The menu also matches letters that are apart, such as /yplan.
            let mut letters = command.chars();
            draft
                .chars()
                .all(|typed| letters.any(|letter| letter == typed))
        })
        .map_or(draft.clone(), str::to_owned)
}

/// The Y all setting in a prompt with other text. A prompt with more than one changes nothing.
fn directive(prompt: &str) -> Option<bool> {
    // Codex marks a menu choice like a prompt, and an agent can influence the text of a choice.
    let numbered = |(number, _): (&str, &str)| number.parse::<u32>().is_ok();
    if prompt.split_once(". ").is_some_and(numbered) {
        return None;
    }
    let words: Vec<&str> = prompt
        .split_whitespace()
        .map(|word| word.trim_end_matches(['.', ',', ';', ':', '!', '?']))
        .collect();
    let mut found = (0..words.len())
        .filter(|&index| words[index].as_bytes() == TOGGLE || words[index] == "/y-to-all");
    let index = found.next()?;
    found
        .next()
        .is_none()
        .then(|| words.get(index + 1) != Some(&"off"))
}

/// Waits for the screen to reach a state. Returns false if that takes too long.
fn wait_for(display: &Mutex<Display>, reached: impl Fn(&vt100::Screen) -> bool) -> bool {
    let started = Instant::now();
    while !reached(display.lock().unwrap().parser.screen()) {
        if started.elapsed() > LEVEL_TIMEOUT {
            return false;
        }
        thread::sleep(TICK);
    }
    true
}

/// Replaces the submitted prompt with another command and submits that.
fn submit(
    command: &str,
    agent: Agent,
    input: &Mutex<Input>,
    display: &Mutex<Display>,
) -> io::Result<()> {
    let replacement = [CLEAR_LINE, PASTE_START, command.as_bytes(), PASTE_END].concat();
    input.lock().unwrap().write(&replacement)?;
    // Enter could send a draft or accept a menu choice. Wait until the composer holds only this.
    if wait_for(display, |screen| {
        composer(screen, agent).as_deref() == Some(command)
    }) {
        input.lock().unwrap().write(b"\r")
    } else {
        notify("Y: Nothing changed. Submit the command from an empty prompt.");
        Ok(())
    }
}

const UNREADABLE: &str =
    "Y: Could not read Claude Code's permission mode. Press Shift+Tab to change it.";

/// Removes a submitted command from Claude Code's composer. Returns the mode that it then shows,
/// because an open menu can cover it.
fn clear_command(
    input: &Mutex<Input>,
    display: &Mutex<Display>,
) -> io::Result<Option<&'static str>> {
    let command = composer(display.lock().unwrap().parser.screen(), Agent::Claude);
    input.lock().unwrap().write(CLEAR_LINE)?;
    wait_for(display, |screen| {
        composer(screen, Agent::Claude) != command && claude_mode(screen).is_some()
    });
    Ok(claude_mode(display.lock().unwrap().parser.screen()))
}

/// Presses Shift+Tab until Claude Code shows the mode. Claude Code has no command that sets one.
fn select_mode(mode: &str, input: &Mutex<Input>, display: &Mutex<Display>) -> io::Result<()> {
    let mut changed = clear_command(input, display)?.is_some();
    // The keys pass through other modes, which could approve a request from a running turn.
    // Claude Code hides the hint about that turn until the composer is empty.
    thread::sleep(FRAME_SETTLE);
    let status = claude_status(display.lock().unwrap().parser.screen());
    if status.is_some_and(|status| status.contains("esc to interrupt")) {
        notify("Y: Wait for Claude to finish, then change the level.");
        return Ok(());
    }
    let mut seen = Vec::new();
    while changed {
        // A request that opened meanwhile hides the mode, and Shift+Tab would accept it.
        let Some(current) = claude_mode(display.lock().unwrap().parser.screen()) else {
            break;
        };
        if current == mode {
            return Ok(());
        }
        if seen.contains(&current) {
            let hint = if mode == BYPASS {
                " Start it with --allow-dangerously-skip-permissions."
            } else {
                ""
            };
            notify(&format!(
                "Y: Claude Code does not offer {mode} here, so it is in {current}.{hint}"
            ));
            return Ok(());
        }
        seen.push(current);
        input.lock().unwrap().write(SHIFT_TAB)?;
        changed = wait_for(display, |screen| {
            claude_mode(screen).is_some_and(|mode| mode != current)
        });
    }
    notify(UNREADABLE);
    Ok(())
}

fn notify(notice: &str) {
    let stderr = io::stderr();
    if stderr.is_terminal() {
        set_terminal_title(notice);
        // Notify the terminal without moving the agent's cursor or printing into the composer.
        let notification = format!("\x1b]9;{notice}\x07");
        let _ = stderr.lock().write_all(notification.as_bytes());
    } else {
        eprintln!("{notice}");
    }
}

fn set_terminal_title(_title: &str) {
    #[cfg(windows)]
    if io::stdout().is_terminal() {
        use windows_sys::Win32::System::Console::SetConsoleTitleW;
        let wide: Vec<u16> = _title.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { SetConsoleTitleW(wide.as_ptr()) };
    }
}

struct Display {
    parser: vt100::Parser<TerminalEvents>,
    updated: Instant,
}

struct TerminalEvents {
    answer_cursor_query: bool,
    cursor_query: Option<(u16, u16)>,
    cleared: Option<Instant>,
}

impl vt100::Callbacks for TerminalEvents {
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        first: Option<u8>,
        second: Option<u8>,
        params: &[&[u16]],
        command: char,
    ) {
        if first.is_some() || second.is_some() {
            return;
        }
        if self.answer_cursor_query && command == 'n' && params == [&[6]] {
            self.cursor_query = Some(screen.cursor_position());
        }
        // ConPTY clears visible rows before signaling that it erased scrollback.
        if command == 'J' && params == [&[3]] && screen.contents().is_empty() {
            self.cleared = Some(Instant::now());
        }
    }
}

pub fn run_cli(args: &[OsString]) -> ExitCode {
    let (yes_prompt, command) = match args {
        [separator, command @ ..] if separator == "--" => (None, command),
        [flag, pattern, separator, command @ ..] if flag == "--yes-prompt" && separator == "--" => {
            let Some(pattern) = pattern.to_str().filter(|s| {
                !s.contains(['\n', '\r']) && (s.ends_with("[y/N]") || s.ends_with("[Y/n]"))
            }) else {
                eprintln!("Use a single --yes-prompt line ending in [y/N] or [Y/n].");
                return ExitCode::from(2);
            };
            (Some(pattern.trim()), command)
        }
        _ => (None, &[][..]),
    };
    if command.is_empty() {
        eprintln!("Usage: y run [--yes-prompt \"Continue? [y/N]\"] -- <program> [args...]");
        return ExitCode::from(2);
    }
    launch(command, yes_prompt, false)
}

pub fn launch(command: &[OsString], yes_prompt: Option<&str>, armed: bool) -> ExitCode {
    match run(command, yes_prompt, armed) {
        #[cfg(windows)]
        Ok(status) if status > u32::from(u8::MAX) => std::process::exit(status as i32),
        Ok(status) => ExitCode::from(u8::try_from(status).unwrap_or(1)),
        Err(error) => {
            eprintln!("Y could not run the PTY session: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(
    args: &[OsString],
    yes_prompt: Option<&str>,
    armed: bool,
) -> Result<u32, Box<dyn Error + Send + Sync>> {
    #[cfg(windows)]
    let console = std::fs::File::open("CONOUT$").ok();
    #[cfg(not(windows))]
    let console = std::fs::File::open("/dev/tty").ok();
    let size_now = || {
        #[cfg(windows)]
        let dimensions = console.as_ref().and_then(console_size);
        #[cfg(not(windows))]
        let dimensions = termios::tcgetwinsize(io::stdout())
            .or_else(|_| termios::tcgetwinsize(io::stdin()))
            .ok()
            .or_else(|| {
                console
                    .as_ref()
                    .and_then(|tty| termios::tcgetwinsize(tty).ok())
            })
            .map(|size| (size.ws_col, size.ws_row));
        pty_size(dimensions)
    };
    let approval_log = env::var_os("Y_APPROVAL_LOG")
        .filter(|path| !path.is_empty())
        .map(|path| {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .map_err(|error| {
                    io::Error::other(format!("Y could not open the approval log: {error}"))
                })
        })
        .transpose()?;
    let mut size = size_now();
    #[cfg(windows)]
    let shell_rows = console
        .as_ref()
        .filter(|_| io::stdout().is_terminal())
        .and_then(console_info)
        .map_or(0, |info| {
            info.dwCursorPosition
                .Y
                .saturating_sub(info.srWindow.Top)
                .max(0) as usize
        });
    #[cfg(not(windows))]
    let shell_rows = 0;
    let pair = native_pty_system().openpty(size)?;
    let mut reader = pair.master.try_clone_reader()?;
    let input = Arc::new(Mutex::new(Input {
        writer: Some(pair.master.take_writer()?),
        armed,
        command_pending: false,
        manual_at: None,
        pending_escape: None,
        approval_log,
    }));

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|error| io::Error::other(error.to_string()))?;
    let token: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let endpoint = format!("{}:{token}", listener.local_addr()?.port());

    let _raw = RawTerminal::activate()?;
    let mut command = child_command(args);
    command.cwd(env::current_dir()?);
    command.env(CONTROL, endpoint);
    command.env(CLI, env::current_exe()?);
    let agent = match args.first().and_then(|program| program.to_str()) {
        Some("codex") => Some(Agent::Codex),
        Some("claude") => Some(Agent::Claude),
        _ => None,
    };
    if agent == Some(Agent::Claude) {
        // A Codex shell passes this on, and y perms would then report that Codex session.
        command.env_remove("CODEX_THREAD_ID");
    }
    let mut child = pair.slave.spawn_command(command)?;
    drop(pair.slave);

    let display = Arc::new(Mutex::new(Display {
        parser: vt100::Parser::new_with_callbacks(
            size.rows,
            size.cols,
            0,
            TerminalEvents {
                answer_cursor_query: !io::stdin().is_terminal() || !io::stdout().is_terminal(),
                cursor_query: None,
                cleared: None,
            },
        ),
        updated: Instant::now(),
    }));

    let supervisor = thread::current();
    {
        let input = Arc::clone(&input);
        let claude = (agent == Some(Agent::Claude)).then(|| Arc::clone(&display));
        let supervisor = supervisor.clone();
        thread::spawn(move || serve_control(listener, token, &input, claude, &supervisor));
    }
    {
        let input = Arc::clone(&input);
        let display = Arc::clone(&display);
        let send_eof = agent.is_none() && yes_prompt.is_none() && !io::stdin().is_terminal();
        thread::spawn(move || {
            let mut stdin = io::stdin().lock();
            let mut buffer = [0u8; 4096];
            let mut controls = LocalCommands::default();
            let mut held = String::new();
            #[cfg(windows)]
            let mut at_line_start = true;
            loop {
                let count = match stdin.read(&mut buffer) {
                    Ok(0) => {
                        if send_eof {
                            // A console reader expects terminal EOF keys even when our pipe closed.
                            #[cfg(windows)]
                            let eof = if at_line_start {
                                &b"\x1a\r"[..]
                            } else {
                                &b"\r\x1a\r"[..]
                            };
                            #[cfg(not(windows))]
                            let eof = b"\x04\x04";
                            let _ = input.lock().unwrap().write(eof);
                        }
                        break;
                    }
                    Ok(count) => count,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                };
                #[cfg(windows)]
                if send_eof
                    && let Some(&byte) = buffer[..count].iter().rfind(|&&byte| byte != b'\n')
                {
                    at_line_start = byte == b'\r';
                }
                let mut bytes = &buffer[..count];
                let (reports, keys) = split_reports(bytes);
                if agent.is_some() && !reports.is_empty() {
                    // Moving the mouse must not count as an answer or discard a held command.
                    if input.lock().unwrap().write(&reports).is_err() {
                        break;
                    }
                    if keys.is_empty() {
                        continue;
                    }
                    bytes = &keys;
                }
                input.lock().unwrap().manual_at = Some(Instant::now());
                if let Some(agent) = agent {
                    let text = typed(bytes);
                    let (draft, approval) = {
                        let frame = display.lock().unwrap();
                        let screen = frame.parser.screen();
                        (composer(screen, agent), prompt::recognize(screen, None))
                    };
                    // An open approval reads letters as shortcuts, so the y in $y would accept it.
                    let starts =
                        text.starts_with('$') || agent == Agent::Claude && text.starts_with('/');
                    let holding = !held.is_empty() || approval.is_some() && starts;
                    if holding && !text.is_empty() {
                        match hold(&mut held, &text).map(|command| Command::parse(&command, agent))
                        {
                            Some(Some(Command::All(armed))) => input.lock().unwrap().arm(armed),
                            Some(_) => notify("Y: Answer the open request first."),
                            None => {}
                        }
                        continue;
                    }
                    let mut submitted =
                        draft.filter(|_| win32_key(bytes).unwrap_or(bytes) == b"\r");
                    if agent == Agent::Claude {
                        let frame = display.lock().unwrap();
                        submitted = submitted.map(|draft| complete(frame.parser.screen(), draft));
                    }
                    let command = submitted
                        .as_deref()
                        .and_then(|prompt| Command::parse(prompt, agent));
                    if let Some(command) = command {
                        controls = LocalCommands::default();
                        let result = match command {
                            Command::All(armed) => {
                                let mut input = input.lock().unwrap();
                                input.arm(armed);
                                input.write(CLEAR_LINE)
                            }
                            Command::Profile(profile) => {
                                // Codex checks and applies the level in its own command.
                                let command = format!("/permissions {profile}");
                                submit(&command, agent, &input, &display)
                            }
                            Command::Mode(mode) => select_mode(mode, &input, &display),
                            Command::Perms => clear_command(&input, &display).and_then(|mode| {
                                let Some(mode) = mode else {
                                    notify(UNREADABLE);
                                    return Ok(());
                                };
                                let command = format!("/y-perms {}", perms::claude_level(mode));
                                submit(&command, agent, &input, &display)
                            }),
                        };
                        if result.is_err() {
                            break;
                        }
                        continue;
                    }
                    // Codex's background server runs the skill without this wrapper's environment.
                    if approval.is_none()
                        && let Some(armed) = submitted.as_deref().and_then(directive)
                    {
                        input.lock().unwrap().arm(armed);
                    }
                }
                let mut input = input.lock().unwrap();
                let manual_approval = agent.is_some()
                    && input.approval_log.is_some()
                    && !input.command_pending
                    && prompt::manual_approval(
                        display.lock().unwrap().parser.screen(),
                        win32_key(bytes).unwrap_or(bytes),
                    );
                let result = if agent.is_some() {
                    controls.forward(&mut input, bytes)
                } else {
                    input.write(bytes)
                };
                if result.is_err() {
                    break;
                }
                if manual_approval {
                    input.log_approval("manual");
                }
            }
        });
    }

    let started = Instant::now();
    let mut output = Some({
        let display = Arc::clone(&display);
        let input = Arc::clone(&input);
        thread::spawn(move || {
            let result = forward_output(&mut reader, &display, &input, &supervisor, shell_rows);
            supervisor.unpark();
            result
        })
    });

    let mut last_sent = None;
    let mut checked = None;
    let mut observed = None;
    let result = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status.exit_code()),
            Err(error) => {
                let _ = child.kill();
                break Err(error);
            }
            Ok(None) => {}
        }
        if output.as_ref().is_some_and(|thread| thread.is_finished()) {
            if let Err(error) = finish_output(output.take().unwrap()) {
                let _ = child.kill();
                let _ = child.wait();
                break Err(error);
            }
            break child.wait().map(|status| status.exit_code());
        }

        let new_size = size_now();
        if (size.rows, size.cols) != (new_size.rows, new_size.cols)
            && pair.master.resize(new_size).is_ok()
        {
            size = new_size;
            let mut frame = display.lock().unwrap();
            frame.parser.screen_mut().set_size(size.rows, size.cols);
            frame.updated = Instant::now();
        }

        let idle_tick = if started.elapsed() < STARTUP {
            TICK
        } else {
            IDLE_TICK
        };
        let tick = if let Ok(mut input) = input.try_lock() {
            let _ = input.flush_idle_escape();
            if !input.armed || input.command_pending {
                checked = None;
                observed = None;
                idle_tick
            } else {
                let frame = display.lock().unwrap();
                let cleared = frame.parser.callbacks().cleared;
                if checked != Some(frame.updated) {
                    checked = Some(frame.updated);
                    let candidate = prompt::recognize(frame.parser.screen(), yes_prompt);
                    // Status redraws outside the menu must not restart its settling time.
                    if observed.as_ref().is_none_or(|(previous, since)| {
                        previous != &candidate || cleared.is_some_and(|at| at >= *since)
                    }) {
                        observed = Some((candidate, Instant::now()));
                    }
                }
                if let Some((candidate, since)) = &observed
                    && since.elapsed() >= FRAME_SETTLE
                {
                    match candidate {
                        Some((key, reply)) => {
                            let eligible =
                                last_sent.as_ref().is_none_or(|(previous, screen, at)| {
                                    previous != key
                                        || *screen != cleared
                                        || agent == Some(Agent::Claude)
                                            && Instant::elapsed(at) >= CLAUDE_RETRY
                                });
                            if eligible
                                && input.manual_at.is_none_or(|at| at < *since)
                                && input.write(reply).is_ok()
                            {
                                last_sent = Some((key.clone(), cleared, Instant::now()));
                                input.log_approval("automatic");
                            }
                        }
                        None => last_sent = None,
                    }
                }
                // A quiet session only needs periodic child and terminal size checks.
                if frame.updated.elapsed() < FRAME_SETTLE
                    || observed
                        .as_ref()
                        .is_some_and(|(_, since)| since.elapsed() < FRAME_SETTLE)
                {
                    TICK
                } else {
                    idle_tick
                }
            }
        } else {
            idle_tick
        };
        thread::park_timeout(tick);
    };

    input.lock().unwrap().writer.take();
    drop(pair.master);
    if let Some(output) = output {
        finish_output(output)?;
    }
    Ok(result?)
}

fn pty_size(dimensions: Option<(u16, u16)>) -> PtySize {
    let (cols, rows) = dimensions
        .filter(|&(cols, rows)| cols > 0 && rows > 0)
        .unwrap_or((100, 30));
    // The screen parser needs two rows for wrapping and two columns for wide characters.
    PtySize {
        rows: rows.max(2),
        cols: cols.max(2),
        pixel_width: 0,
        pixel_height: 0,
    }
}

#[test]
fn handles_zero_and_tiny_terminal_sizes() {
    let unknown = pty_size(Some((0, 0)));
    assert_eq!((unknown.cols, unknown.rows), (100, 30));
    let tiny = pty_size(Some((1, 1)));
    assert_eq!((tiny.cols, tiny.rows), (2, 2));
    let mut parser = vt100::Parser::new(tiny.rows, tiny.cols, 0);
    parser.process("wide: 雪雪雪\r\nhello".as_bytes());
    assert!(parser.screen().contents().ends_with('o'));
}

fn finish_output(output: thread::JoinHandle<io::Result<()>>) -> io::Result<()> {
    output
        .join()
        .map_err(|_| io::Error::other("PTY output thread stopped"))?
}

#[cfg(not(windows))]
fn child_command(args: &[OsString]) -> CommandBuilder {
    CommandBuilder::from_argv(args.to_vec())
}

#[cfg(windows)]
fn child_command(args: &[OsString]) -> CommandBuilder {
    use std::path::{Path, PathBuf};

    let requested = Path::new(&args[0]);
    let ext = requested
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default();
    if ["exe", "com"]
        .iter()
        .any(|suffix| suffix.eq_ignore_ascii_case(ext))
    {
        return CommandBuilder::from_argv(args.to_vec());
    }
    let resolve = |candidate: PathBuf| {
        if ext.is_empty() {
            let executable = candidate.with_extension("exe");
            if executable.is_file() {
                let mut argv = args.to_vec();
                argv[0] = executable.into_os_string();
                return Some(CommandBuilder::from_argv(argv));
            }
        }
        let script = if ["cmd", "bat", "ps1"]
            .iter()
            .any(|suffix| suffix.eq_ignore_ascii_case(ext))
        {
            Some(candidate).filter(|file| file.is_file())
        } else if ext.is_empty() {
            ["cmd", "bat", "ps1"]
                .iter()
                .map(|suffix| candidate.with_extension(suffix))
                .find(|file| file.is_file())
        } else {
            None
        };
        if let Some(script) = script {
            let script = std::path::absolute(script).ok()?;
            let arguments: Vec<_> = args[1..].iter().map(|arg| arg.to_string_lossy()).collect();
            let invocation =
                serde_json::json!({ "program": script.to_string_lossy(), "arguments": arguments });
            let mut shell = CommandBuilder::new("powershell.exe");
            shell.args(["-NoLogo", "-NoProfile", "-Command",
                "$call = ConvertFrom-Json -InputObject $env:Y_PTY_ARGV; $env:Y_PTY_ARGV = $null; \
                 $program = $call.program; $arguments = @($call.arguments); \
                 & $program @arguments; $ok = $?; if ($null -ne $LASTEXITCODE) { exit $LASTEXITCODE }; if (!$ok) { exit 1 }"]);
            shell.env("Y_PTY_ARGV", invocation.to_string());
            return Some(shell);
        }
        None
    };
    if requested.components().count() > 1 || requested.is_file() {
        resolve(requested.to_path_buf())
    } else {
        env::var_os("PATH")
            .and_then(|path| env::split_paths(&path).find_map(|dir| resolve(dir.join(requested))))
    }
    .unwrap_or_else(|| CommandBuilder::from_argv(args.to_vec()))
}

fn forward_output(
    reader: &mut impl Read,
    display: &Mutex<Display>,
    input: &Mutex<Input>,
    supervisor: &thread::Thread,
    shell_rows: usize,
) -> io::Result<()> {
    let stdout = io::stdout();
    let unicode_console = cfg!(windows) && stdout.is_terminal();
    let mut stdout = stdout.lock();
    let mut buffer = [0u8; 8192];
    let mut pending = 0;
    let mut repaint = ShellRepaint::Normal;
    loop {
        let count = match reader.read(&mut buffer[pending..]) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error)
                if error.kind() == io::ErrorKind::BrokenPipe
                    || (cfg!(unix) && error.raw_os_error() == Some(5)) =>
            {
                break;
            }
            Err(error) => return Err(error),
        };
        let end = pending + count;
        let ready = repaint.preserve(&mut buffer[..end], shell_rows);
        let trailing = if unicode_console {
            end - ready + write_console_utf8(&mut stdout, &buffer[..ready])?
        } else {
            stdout.write_all(&buffer[..end])?;
            0
        };
        stdout.flush()?;

        let mut frame = display.lock().unwrap();
        frame.parser.process(&buffer[..end - trailing]);
        let cursor_query = frame.parser.callbacks_mut().cursor_query.take();
        let new_burst = frame.updated.elapsed() >= TICK;
        frame.updated = Instant::now();
        drop(frame);
        // ConPTY inherits the cursor. A redirected session has no outer terminal to answer its query.
        if let Some((row, column)) = cursor_query {
            input
                .lock()
                .unwrap()
                .write(format!("\x1b[{};{}R", row + 1, column + 1).as_bytes())?;
        }
        if new_burst {
            supervisor.unpark();
        }

        if trailing != 0 {
            buffer.copy_within(end - trailing..end, 0);
        }
        pending = trailing;
    }
    if pending != 0 && write_console_utf8(&mut stdout, &buffer[..pending])? != 0 {
        stdout.write_all("�".as_bytes())?;
    }
    stdout.flush()
}

enum ShellRepaint {
    Normal,
    Leaving,
    Restoring(usize),
}

impl ShellRepaint {
    const HOME: &[u8] = b"\x1b[H";
    const BLANK_ROW: &[u8] = b"\x1b[K\r\n";
    const EXIT_MODES: [&[u8]; 2] = [b"\x1b[?2004l", b"\x1b]7501;state=clear\x1b\\"];

    fn preserve(&mut self, bytes: &mut [u8], shell_rows: usize) -> usize {
        const LEAVE: &[u8] = b"\x1b[?1049l";
        let exit_prefixes = [Self::HOME, Self::EXIT_MODES[0], Self::EXIT_MODES[1]];
        if shell_rows == 0 {
            return bytes.len();
        }

        let mut offset = 0;
        while offset < bytes.len() {
            let rest = &mut bytes[offset..];
            match self {
                Self::Normal if rest.starts_with(LEAVE) => {
                    *self = Self::Leaving;
                    offset += LEAVE.len();
                }
                Self::Normal if LEAVE.starts_with(rest) => break,
                Self::Normal => {
                    offset += rest[1..]
                        .iter()
                        .position(|&byte| byte == b'\x1b')
                        .map_or(rest.len(), |next| next + 1);
                }
                Self::Leaving => {
                    if rest.starts_with(Self::HOME) {
                        match Self::discard_empty_repaint(rest) {
                            Ok(Some(length)) => {
                                offset += length;
                                *self = Self::Normal;
                            }
                            // Bound the lookahead so the output buffer always has room to read.
                            Ok(None) if rest.len() < 4096 => break,
                            _ => {
                                *self = Self::Restoring(shell_rows);
                                offset += Self::HOME.len();
                            }
                        }
                    } else if let Some(mode) =
                        Self::EXIT_MODES.iter().find(|mode| rest.starts_with(mode))
                    {
                        offset += mode.len();
                    } else if exit_prefixes.iter().any(|mode| mode.starts_with(rest)) {
                        break;
                    } else {
                        *self = Self::Normal;
                    }
                }
                Self::Restoring(rows) if rest.starts_with(Self::BLANK_ROW) => {
                    // ConPTY never captured the parent shell's rows above its inherited cursor.
                    rest[..3].fill(b'\r');
                    offset += Self::BLANK_ROW.len();
                    *rows -= 1;
                    if *rows == 0 {
                        *self = Self::Normal;
                    }
                }
                Self::Restoring(_) if Self::BLANK_ROW.starts_with(rest) => break,
                Self::Restoring(_) => *self = Self::Normal,
            }
        }
        offset
    }

    // shortcut: recognize an empty ConPTY exit repaint, with mode resets before or after it.
    // An incomplete prefix needs more input. Other output is left to the normal relay.
    fn discard_empty_repaint(bytes: &mut [u8]) -> Result<Option<usize>, ()> {
        let mut rest = &bytes[Self::HOME.len()..];
        while let Some(next) = rest.strip_prefix(Self::BLANK_ROW) {
            rest = next;
        }
        if Self::BLANK_ROW.starts_with(rest) {
            return Ok(None);
        }
        let mut tail = rest.strip_prefix(b"\x1b[K").ok_or(())?;

        // ConPTY can advance over the last erased row before resetting terminal modes.
        if let Some(params) = tail.strip_prefix(b"\x1b[") {
            let digits = params
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count();
            if digits > 0 && params.get(digits) == Some(&b'C') {
                tail = &params[digits + 1..];
            }
        }

        let mode_start = bytes.len() - tail.len();
        while let Some(next) = Self::EXIT_MODES
            .iter()
            .find_map(|mode| tail.strip_prefix(*mode))
        {
            tail = next;
        }
        let mode_end = bytes.len() - tail.len();
        if Self::EXIT_MODES.iter().any(|mode| mode.starts_with(tail)) {
            return Ok(None);
        }
        let position = tail.strip_prefix(b"\x1b[").ok_or(())?;
        let Some(end) = position
            .iter()
            .position(|byte| !byte.is_ascii_digit() && *byte != b';')
        else {
            return Ok(None);
        };
        let [b'H', after @ ..] = &position[end..] else {
            return Err(());
        };
        const SHOW_CURSOR: &[u8] = b"\x1b[?25h";
        if !after.starts_with(SHOW_CURSOR) {
            return if SHOW_CURSOR.starts_with(after) {
                Ok(None)
            } else {
                Err(())
            };
        }

        // Keep the mode resets, but let the host's restored shell keep its reflowed cursor.
        let length = bytes.len() - after.len();
        bytes[..mode_start].fill(0);
        bytes[mode_end..length].fill(0);
        Ok(Some(length))
    }
}

fn write_console_utf8(output: &mut impl Write, mut bytes: &[u8]) -> io::Result<usize> {
    loop {
        match std::str::from_utf8(bytes) {
            Ok(text) => {
                output.write_all(text.as_bytes())?;
                return Ok(0);
            }
            Err(error) => {
                let (valid, rest) = bytes.split_at(error.valid_up_to());
                output.write_all(valid)?;
                let Some(invalid) = error.error_len() else {
                    return Ok(rest.len());
                };
                output.write_all("�".as_bytes())?;
                bytes = &rest[invalid..];
            }
        }
    }
}

#[test]
fn alternate_screen_repaint_keeps_shell_rows_above_the_inherited_cursor() {
    let mut repaint = ShellRepaint::Normal;
    let mut parser = vt100::Parser::new(15, 60, 0);
    parser.process(b"shell line one\r\nshell line two\r\n\x1b[?1049h");
    let mut buffer = Vec::new();
    let repaint_bytes = b"\x1b[?1049l\x1b[?2004l\x1b]7501;state=clear\x1b\\\x1b[H\x1b[K\r\n\x1b[K\r\n\x1b[K\r\n\x1b[3;1HResume";
    for chunk in repaint_bytes.chunks(2) {
        buffer.extend_from_slice(chunk);
        let ready = repaint.preserve(&mut buffer, 2);
        parser.process(&buffer[..ready]);
        buffer.drain(..ready);
    }
    assert!(buffer.is_empty());
    assert_eq!(
        parser.screen().contents(),
        "shell line one\nshell line two\nResume"
    );
}

#[test]
fn empty_alternate_screen_repaint_leaves_the_host_cursor_after_reflow() {
    for bytes in [
        &b"\x1b[?1049l\x1b[?2004l\x1b]7501;state=clear\x1b\\\x1b[H\x1b[K\r\n\x1b[K\r\n\x1b[K\x1b[3;1H\x1b[?25hResume"[..],
        &b"\x1b[?1049l\x1b[H\x1b[K\r\n\x1b[K\r\n\x1b[K\x1b[29C\x1b[?2004l\x1b]7501;state=clear\x1b\\\x1b[3;1H\x1b[?25hResume"[..],
    ] {
        for chunk_size in [1, 7, bytes.len()] {
            let mut repaint = ShellRepaint::Normal;
            let mut parser = vt100::Parser::new(8, 30, 0);
            parser.process(b"shell line one\r\nwrapped part\r\nshell line two\r\n\x1b[?1049h");
            let mut buffer = Vec::new();
            let mut output = Vec::new();
            for chunk in bytes.chunks(chunk_size) {
                buffer.extend_from_slice(chunk);
                let ready = repaint.preserve(&mut buffer, 2);
                output.extend(buffer.drain(..ready));
            }
            assert!(buffer.is_empty());
            for mode in ShellRepaint::EXIT_MODES {
                assert!(output.windows(mode.len()).any(|window| window == mode));
            }
            parser.process(&output);
            assert_eq!(
                parser.screen().contents(),
                "shell line one\nwrapped part\nshell line two\nResume"
            );
        }
    }
}

#[test]
fn conpty_scrollback_erase_requires_an_empty_visible_screen() {
    let events = TerminalEvents {
        answer_cursor_query: false,
        cursor_query: None,
        cleared: None,
    };
    let mut parser = vt100::Parser::new_with_callbacks(24, 100, 0, events);
    parser.process(b"Approval menu\x1b[3J");
    assert!(parser.callbacks().cleared.is_none());

    parser.process(b"\x1b[H\x1b[K\x1b[");
    parser.process(b"3JApproval menu");
    assert!(parser.callbacks().cleared.is_some());
    assert_eq!(parser.screen().contents(), "Approval menu");
}

#[test]
fn console_output_keeps_split_utf8_and_replaces_invalid_bytes() {
    let mut output = Vec::new();
    let first = b"hello \xf0\x9f";
    let pending = write_console_utf8(&mut output, first).unwrap();
    assert_eq!(pending, 2);
    assert_eq!(output, b"hello ");

    let second = [&first[first.len() - pending..], b"\x98\x80 \xff done"].concat();
    assert_eq!(write_console_utf8(&mut output, &second).unwrap(), 0);
    assert_eq!(output, "hello 😀 � done".as_bytes());
}

#[cfg(windows)]
fn console_size(console: &std::fs::File) -> Option<(u16, u16)> {
    let window = console_info(console)?.srWindow;
    let cols = i32::from(window.Right) - i32::from(window.Left) + 1;
    let rows = i32::from(window.Bottom) - i32::from(window.Top) + 1;
    Some((u16::try_from(cols).ok()?, u16::try_from(rows).ok()?))
}

#[cfg(windows)]
fn console_info(
    console: &std::fs::File,
) -> Option<windows_sys::Win32::System::Console::CONSOLE_SCREEN_BUFFER_INFO> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Console::{
        CONSOLE_SCREEN_BUFFER_INFO, GetConsoleScreenBufferInfo,
    };

    let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
    if unsafe { GetConsoleScreenBufferInfo(console.as_raw_handle(), &mut info) } == 0 {
        return None;
    }

    Some(info)
}

fn serve_control(
    listener: TcpListener,
    token: String,
    input: &Mutex<Input>,
    claude: Option<Arc<Mutex<Display>>>,
    supervisor: &thread::Thread,
) {
    for mut session in listener.incoming().map_while(Result::ok) {
        let _ = session.set_read_timeout(Some(CONTROL_TIMEOUT));
        let _ = session.set_write_timeout(Some(CONTROL_TIMEOUT));
        let mut request = [0u8; 33];
        if session.read_exact(&mut request).is_err() || request[1..] != token.as_bytes()[..] {
            continue;
        }
        match request[0] {
            b'0' | b'1' => {
                input.lock().unwrap().armed = request[0] == b'1';
                supervisor.unpark();
                let _ = session.write_all(&request[..1]);
            }
            MODE => {
                let mode = claude.as_ref().and_then(|display| {
                    // Claude Code can be redrawing its status line.
                    wait_for(display, |screen| claude_mode(screen).is_some());
                    claude_mode(display.lock().unwrap().parser.screen())
                });
                let _ = session.write_all(mode.unwrap_or_default().as_bytes());
            }
            _ => {}
        }
    }
}

/// Sends a request to the wrapper around this command. Returns nothing outside a wrapper.
fn request(action: u8) -> io::Result<Option<TcpStream>> {
    let endpoint = match env::var(CONTROL) {
        Ok(endpoint) => endpoint,
        Err(env::VarError::NotPresent) => return Ok(None),
        Err(error) => return Err(io::Error::other(error)),
    };
    let (port, token) = endpoint
        .split_once(':')
        .and_then(|(port, token)| Some((port.parse::<u16>().ok()?, token)))
        .filter(|(_, token)| token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| io::Error::other("Invalid Y PTY session address"))?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut session = TcpStream::connect_timeout(&address, CONTROL_TIMEOUT)?;
    session.set_read_timeout(Some(CONTROL_TIMEOUT))?;
    session.set_write_timeout(Some(CONTROL_TIMEOUT))?;
    let mut request = [0u8; 33];
    request[0] = action;
    request[1..].copy_from_slice(token.as_bytes());
    session.write_all(&request)?;
    Ok(Some(session))
}

/// The permission mode that Claude Code shows, for a command that runs inside `y claude`.
pub fn shown_mode() -> io::Result<Option<String>> {
    let Some(mut session) = request(MODE)? else {
        return Ok(None);
    };
    session.set_read_timeout(Some(LEVEL_TIMEOUT + CONTROL_TIMEOUT))?;
    let mut mode = String::new();
    session.read_to_string(&mut mode)?;
    Ok(Some(mode).filter(|mode| !mode.is_empty()))
}

pub fn set_armed(enabled: bool) -> io::Result<bool> {
    let action = if enabled { b'1' } else { b'0' };
    let Some(mut session) = request(action)? else {
        return Ok(false);
    };
    let mut reply = [0u8];
    session.read_exact(&mut reply)?;
    if reply[0] != action {
        return Err(io::Error::other(
            "The Y PTY session did not acknowledge the change",
        ));
    }
    Ok(true)
}

struct RawTerminal {
    #[cfg(not(windows))]
    input_mode: termios::Termios,
    #[cfg(windows)]
    input: Option<(windows_sys::Win32::Foundation::HANDLE, u32)>,
    #[cfg(windows)]
    output: Option<(windows_sys::Win32::Foundation::HANDLE, u32)>,
}

impl RawTerminal {
    fn activate() -> io::Result<Option<Self>> {
        #[cfg(not(windows))]
        {
            if !io::stdin().is_terminal() {
                return Ok(None);
            }
            let input = io::stdin();
            let input_mode = termios::tcgetattr(&input)?;
            let mut raw = input_mode.clone();
            raw.make_raw();
            termios::tcsetattr(&input, OptionalActions::Now, &raw)?;
            Ok(Some(Self { input_mode }))
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Console::{
                DISABLE_NEWLINE_AUTO_RETURN, ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT,
                ENABLE_PROCESSED_INPUT, ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_INPUT,
                ENABLE_VIRTUAL_TERMINAL_PROCESSING, ENABLE_WRAP_AT_EOL_OUTPUT, GetConsoleMode,
                GetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleMode,
            };
            let mut guard = Self {
                input: None,
                output: None,
            };
            unsafe {
                let mut previous = 0;
                if io::stdin().is_terminal() {
                    let input = GetStdHandle(STD_INPUT_HANDLE);
                    if GetConsoleMode(input, &mut previous) == 0 {
                        return Err(io::Error::last_os_error());
                    }
                    guard.input = Some((input, previous));
                    let raw_input = previous
                        & !(ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT);
                    if SetConsoleMode(input, raw_input | ENABLE_VIRTUAL_TERMINAL_INPUT) == 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                if io::stdout().is_terminal() {
                    let output = GetStdHandle(STD_OUTPUT_HANDLE);
                    if GetConsoleMode(output, &mut previous) == 0 {
                        return Err(io::Error::last_os_error());
                    }
                    guard.output = Some((output, previous));
                    // Match VT wrapping when a redraw reaches the rightmost column.
                    if SetConsoleMode(
                        output,
                        previous
                            | ENABLE_PROCESSED_OUTPUT
                            | ENABLE_WRAP_AT_EOL_OUTPUT
                            | ENABLE_VIRTUAL_TERMINAL_PROCESSING
                            | DISABLE_NEWLINE_AUTO_RETURN,
                    ) == 0
                    {
                        return Err(io::Error::last_os_error());
                    }
                }
            }
            Ok(Some(guard))
        }
    }
}

impl Drop for RawTerminal {
    fn drop(&mut self) {
        #[cfg(windows)]
        for (handle, mode) in [self.output, self.input].into_iter().flatten() {
            unsafe {
                windows_sys::Win32::System::Console::SetConsoleMode(handle, mode);
            }
        }
        #[cfg(not(windows))]
        let _ = termios::tcsetattr(io::stdin(), OptionalActions::Now, &self.input_mode);
    }
}
