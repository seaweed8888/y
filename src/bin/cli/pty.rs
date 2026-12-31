#[path = "pty_prompt.rs"]
mod prompt;

use std::{
    env,
    error::Error,
    ffi::OsString,
    io::{self, IsTerminal, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    process::ExitCode,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use crossterm::terminal;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};

const CONTROL: &str = "Y_PTY_CONTROL";
const CLI: &str = "Y_PTY_CLI";
const CONTROL_TIMEOUT: Duration = Duration::from_secs(1);
const FRAME_SETTLE: Duration = Duration::from_millis(125);
const APPROVAL_REPEAT: Duration = Duration::from_millis(500);
const TICK: Duration = Duration::from_millis(25);
const ENABLE_COMMAND: &[u8] = b"$y-to-all";
const DISABLE_COMMAND: &[u8] = b"$y-to-all off";
const PASTE_START: &[u8; 6] = b"\x1b[200~";
const PASTE_END: &[u8; 6] = b"\x1b[201~";
const LOCAL_COMMANDS: [(&[u8], bool); 4] = [
    (ENABLE_COMMAND, true),
    (DISABLE_COMMAND, false),
    (b"\x1b[200~$y-to-all\x1b[201~", true),
    (b"\x1b[200~$y-to-all off\x1b[201~", false),
];

struct Input {
    writer: Option<Box<dyn Write + Send>>,
    armed: bool,
    command_pending: bool,
    manual_at: Option<Instant>,
}

impl Input {
    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let writer = self.writer.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
        writer.write_all(bytes)?;
        writer.flush()
    }
}

#[derive(Default)]
struct LocalCommands {
    pending: Vec<u8>,
    forwarding_line: bool,
    recent: [u8; 6],
    pasting: bool,
    skip_lf: bool,
}

#[cfg(test)]
mod command_tests {
    use super::{Input, LocalCommands};

    #[test]
    fn toggles_only_on_standalone_submissions_and_keeps_the_setting() {
        let mut input = Input {
            writer: Some(Box::new(std::io::sink())),
            armed: false,
            command_pending: false,
            manual_at: None,
        };
        let mut commands = LocalCommands::default();
        commands.forward(&mut input, b"\x1b[19;").unwrap();
        commands.forward(&mut input, b"4R").unwrap();
        input.writer = None;
        commands.forward(&mut input, b"$y-to-").unwrap();
        assert!(input.command_pending);
        commands.forward(&mut input, b"all\r\n").unwrap();
        assert!(input.armed);
        assert!(!input.command_pending);
        input.writer = Some(Box::new(std::io::sink()));
        commands.forward(&mut input, b"ordinary message\r").unwrap();
        commands
            .forward(&mut input, b"$y-to-all off please\r")
            .unwrap();
        commands
            .forward(&mut input, b"\x1b[200~text\r$y-to-all off\r\x1b[201~\r")
            .unwrap();
        assert!(input.armed);
        input.writer = None;
        commands
            .forward(&mut input, b"\x1b[200~$y-to-all off\x1b[201~\r")
            .unwrap();
        assert!(!input.armed);
        assert!(!input.command_pending);
    }
}

impl LocalCommands {
    fn forward(&mut self, input: &mut Input, bytes: &[u8]) -> io::Result<()> {
        let mut output = Vec::with_capacity(bytes.len());
        for &byte in bytes {
            if std::mem::take(&mut self.skip_lf) && byte == b'\n' {
                continue;
            }
            self.recent.rotate_left(1);
            self.recent[5] = byte;
            if &self.recent == PASTE_START {
                self.pasting = true;
            } else if &self.recent == PASTE_END {
                self.pasting = false;
            }
            if matches!(byte, b'\r' | b'\n') && !self.pasting {
                if let Some((_, armed)) = LOCAL_COMMANDS
                    .iter()
                    .find(|(command, _)| *command == self.pending)
                {
                    input.armed = *armed;
                    input.manual_at = None;
                    self.skip_lf = byte == b'\r';
                    set_approval_title(*armed);
                    self.pending.clear();
                } else {
                    output.append(&mut self.pending);
                    output.push(byte);
                }
                self.forwarding_line = false;
            } else if self.forwarding_line {
                output.push(byte);
            } else {
                // Hold a possible toggle so its y cannot approve a displayed menu.
                self.pending.push(byte);
                if LOCAL_COMMANDS
                    .iter()
                    .any(|(command, _)| command.starts_with(&self.pending))
                {
                    continue;
                }
                // Terminal reports can arrive before any user has typed into Codex.
                if let Some(csi) = self.pending.strip_prefix(b"\x1b[") {
                    let parameter = |byte: &u8| (0x20..=0x3f).contains(byte);
                    if csi.len() < 32 && csi.iter().all(parameter) {
                        continue;
                    }
                    if csi.split_last().is_some_and(|(last, prefix)| {
                        (0x40..=0x7e).contains(last) && prefix.iter().all(parameter)
                    }) {
                        output.append(&mut self.pending);
                        continue;
                    }
                }
                output.append(&mut self.pending);
                self.forwarding_line = true;
            }
        }
        input.command_pending = !self.pending.is_empty();
        if output.is_empty() {
            Ok(())
        } else {
            input.write(&output)
        }
    }
}

fn set_approval_title(_armed: bool) {
    #[cfg(windows)]
    if io::stdout().is_terminal() {
        use windows_sys::Win32::System::Console::SetConsoleTitleW;
        let title = if _armed { "Y all on" } else { "Y all off" };
        let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { SetConsoleTitleW(wide.as_ptr()) };
    }
}

struct Display {
    parser: vt100::Parser<CursorResponse>,
    updated: Instant,
}

struct CursorResponse {
    enabled: bool,
    requested: Option<(u16, u16)>,
}

impl vt100::Callbacks for CursorResponse {
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        first: Option<u8>,
        second: Option<u8>,
        params: &[&[u16]],
        command: char,
    ) {
        if self.enabled && first.is_none() && second.is_none() && command == 'n' && params == [&[6]]
        {
            self.requested = Some(screen.cursor_position());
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
    let mut size = terminal_size();
    let pair = native_pty_system().openpty(size)?;
    let mut reader = pair.master.try_clone_reader()?;
    let input = Arc::new(Mutex::new(Input {
        writer: Some(pair.master.take_writer()?),
        armed,
        command_pending: false,
        manual_at: None,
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
    let mut child = pair.slave.spawn_command(command)?;
    drop(pair.slave);

    {
        let input = Arc::clone(&input);
        thread::spawn(move || serve_control(listener, token, &input));
    }
    {
        let input = Arc::clone(&input);
        let codex = args.first().is_some_and(|program| program == "codex");
        thread::spawn(move || {
            let mut stdin = io::stdin().lock();
            let mut buffer = [0u8; 4096];
            let mut controls = LocalCommands::default();
            while let Ok(count @ 1..) = stdin.read(&mut buffer) {
                let mut input = input.lock().unwrap();
                input.manual_at = Some(Instant::now());
                let result = if codex {
                    controls.forward(&mut input, &buffer[..count])
                } else {
                    input.write(&buffer[..count])
                };
                if result.is_err() {
                    break;
                }
            }
        });
    }

    let display = Arc::new(Mutex::new(Display {
        parser: vt100::Parser::new_with_callbacks(
            size.rows,
            size.cols,
            0,
            CursorResponse {
                enabled: !io::stdin().is_terminal() || !io::stdout().is_terminal(),
                requested: None,
            },
        ),
        updated: Instant::now(),
    }));
    let mut output = Some({
        let display = Arc::clone(&display);
        let input = Arc::clone(&input);
        thread::spawn(move || forward_output(&mut reader, &display, &input))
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

        let new_size = terminal_size();
        if (size.rows, size.cols) != (new_size.rows, new_size.cols)
            && pair.master.resize(new_size).is_ok()
        {
            size = new_size;
            let mut frame = display.lock().unwrap();
            frame.parser.screen_mut().set_size(size.rows, size.cols);
            frame.updated = Instant::now();
        }

        {
            let frame = display.lock().unwrap();
            let mut input = input.lock().unwrap();
            if !input.armed || input.command_pending {
                checked = None;
                observed = None;
            } else {
                if checked != Some(frame.updated) {
                    checked = Some(frame.updated);
                    let candidate = prompt::recognize(frame.parser.screen(), yes_prompt);
                    // Status redraws outside the menu must not restart its settling time.
                    if observed
                        .as_ref()
                        .is_none_or(|(previous, _)| previous != &candidate)
                    {
                        observed = Some((candidate, Instant::now()));
                    }
                }
                if let Some((candidate, since)) = &observed
                    && since.elapsed() >= FRAME_SETTLE
                {
                    match candidate {
                        Some((key, reply)) => {
                            let repeat = last_sent
                                .as_ref()
                                .filter(|(previous, _)| previous == key)
                                .map(|(_, sent)| *sent);
                            // An identical queued approval can keep the same menu on screen.
                            let eligible = repeat.is_none_or(|sent| {
                                matches!(*reply, b"y" | b"\r")
                                    && frame.updated > sent
                                    && sent.elapsed() >= APPROVAL_REPEAT
                            });
                            if eligible
                                && input.manual_at.is_none_or(|at| at < frame.updated)
                                && input.write(reply).is_ok()
                            {
                                last_sent = Some((key.clone(), Instant::now()));
                            }
                        }
                        None => last_sent = None,
                    }
                }
            }
        }
        thread::sleep(TICK);
    };

    input.lock().unwrap().writer.take();
    drop(pair.master);
    if let Some(output) = output {
        finish_output(output)?;
    }
    Ok(result?)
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
    let paths: Vec<PathBuf> = if requested.components().count() > 1 || requested.is_file() {
        vec![requested.to_path_buf()]
    } else {
        env::var_os("PATH")
            .map(|path| {
                env::split_paths(&path)
                    .map(|dir| dir.join(requested))
                    .collect()
            })
            .unwrap_or_default()
    };
    for candidate in paths {
        if ext.is_empty() {
            let executable = candidate.with_extension("exe");
            if executable.is_file() {
                let mut argv = args.to_vec();
                argv[0] = executable.into_os_string();
                return CommandBuilder::from_argv(argv);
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
            let arguments: Vec<_> = args[1..].iter().map(|arg| arg.to_string_lossy()).collect();
            let invocation =
                serde_json::json!({ "program": script.to_string_lossy(), "arguments": arguments });
            let mut shell = CommandBuilder::new("powershell.exe");
            shell.args(["-NoLogo", "-NoProfile", "-Command",
                "$call = ConvertFrom-Json -InputObject $env:Y_PTY_ARGV; $env:Y_PTY_ARGV = $null; \
                 $program = $call.program; $arguments = @($call.arguments); \
                 & $program @arguments; $ok = $?; if ($null -ne $LASTEXITCODE) { exit $LASTEXITCODE }; if (!$ok) { exit 1 }"]);
            shell.env("Y_PTY_ARGV", invocation.to_string());
            return shell;
        }
    }
    CommandBuilder::from_argv(args.to_vec())
}

fn forward_output(
    reader: &mut impl Read,
    display: &Mutex<Display>,
    input: &Mutex<Input>,
) -> io::Result<()> {
    let stdout = io::stdout();
    let unicode_console = cfg!(windows) && stdout.is_terminal();
    let mut stdout = stdout.lock();
    let mut buffer = [0u8; 8192];
    let mut tail = Vec::new();
    loop {
        let count = match reader.read(&mut buffer) {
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
        let bytes = &buffer[..count];
        if unicode_console {
            tail.extend_from_slice(bytes);
            loop {
                match std::str::from_utf8(&tail) {
                    Ok(text) => {
                        stdout.write_all(text.as_bytes())?;
                        tail.clear();
                        break;
                    }
                    Err(error) => {
                        let valid = error.valid_up_to();
                        stdout.write_all(&tail[..valid])?;
                        let Some(invalid) = error.error_len() else {
                            tail.drain(..valid);
                            break;
                        };
                        stdout.write_all("�".as_bytes())?;
                        tail.drain(..valid + invalid);
                    }
                }
            }
        } else {
            stdout.write_all(bytes)?;
        }
        stdout.flush()?;

        let mut frame = display.lock().unwrap();
        frame.parser.process(bytes);
        // ConPTY inherits the cursor. A redirected session has no outer terminal to answer its query.
        if let Some((row, column)) = frame.parser.callbacks_mut().requested.take() {
            input
                .lock()
                .unwrap()
                .write(format!("\x1b[{};{}R", row + 1, column + 1).as_bytes())?;
        }
        frame.updated = Instant::now();
    }
    if !tail.is_empty() {
        stdout.write_all(String::from_utf8_lossy(&tail).as_bytes())?;
    }
    stdout.flush()
}

fn terminal_size() -> PtySize {
    let (cols, rows) = terminal::size().unwrap_or((100, 30));
    PtySize {
        rows: rows.max(1),
        cols: cols.max(1),
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn serve_control(listener: TcpListener, token: String, input: &Mutex<Input>) {
    for mut session in listener.incoming().map_while(Result::ok) {
        let _ = session.set_read_timeout(Some(CONTROL_TIMEOUT));
        let _ = session.set_write_timeout(Some(CONTROL_TIMEOUT));
        let mut request = [0u8; 33];
        if session.read_exact(&mut request).is_ok()
            && request[1..] == token.as_bytes()[..]
            && matches!(request[0], b'0' | b'1')
        {
            input.lock().unwrap().armed = request[0] == b'1';
            let _ = session.write_all(&request[..1]);
        }
    }
}

pub fn set_armed(enabled: bool) -> io::Result<bool> {
    let endpoint = match env::var(CONTROL) {
        Ok(endpoint) => endpoint,
        Err(env::VarError::NotPresent) => return Ok(false),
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
    let request = if enabled { b'1' } else { b'0' };
    session.write_all(&[request])?;
    session.write_all(token.as_bytes())?;
    let mut reply = [0u8];
    session.read_exact(&mut reply)?;
    if reply[0] != request {
        return Err(io::Error::other(
            "The Y PTY session did not acknowledge the change",
        ));
    }
    Ok(true)
}

struct RawTerminal {
    #[cfg(windows)]
    input: Option<(windows_sys::Win32::Foundation::HANDLE, u32)>,
    #[cfg(windows)]
    output: Option<(windows_sys::Win32::Foundation::HANDLE, u32)>,
}

impl RawTerminal {
    fn activate() -> io::Result<Option<Self>> {
        if !io::stdin().is_terminal() {
            return Ok(None);
        }
        #[cfg(not(windows))]
        {
            terminal::enable_raw_mode()?;
            Ok(Some(Self {}))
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
                let input = GetStdHandle(STD_INPUT_HANDLE);
                let mut previous = 0;
                if GetConsoleMode(input, &mut previous) == 0 {
                    return Err(io::Error::last_os_error());
                }
                guard.input = Some((input, previous));
                let raw_input =
                    previous & !(ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT);
                if SetConsoleMode(input, raw_input | ENABLE_VIRTUAL_TERMINAL_INPUT) == 0 {
                    return Err(io::Error::last_os_error());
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
        let _ = terminal::disable_raw_mode();
    }
}
