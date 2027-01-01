use std::{env, ffi::OsString, io::IsTerminal, process::ExitCode};

#[path = "cli/perms.rs"]
mod perms;
#[path = "cli/pty.rs"]
mod pty;

fn main() -> ExitCode {
    let mut args: Vec<_> = env::args_os().skip(1).collect();
    match args.first().and_then(|arg| arg.to_str()) {
        Some("--version") if args.len() == 1 => {
            println!("y {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("perms") if args.len() == 1 => match perms::current() {
            Ok(level) => {
                println!("{level}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("Could not read the permission level: {error}.");
                ExitCode::FAILURE
            }
        },
        Some("run") => pty::run_cli(&args[1..]),
        Some("codex") if !legacy_codex_hook(&args) => {
            if args.get(1).is_some_and(|arg| arg == "--to-all") {
                args.remove(1);
            }
            if !args[1..]
                .iter()
                .take_while(|arg| *arg != "--")
                .any(|arg| arg == "--no-daemon")
            {
                args.insert(1, "--no-daemon".into());
            }
            pty::launch(&args, None, true)
        }
        Some("to-all" | "$y-to-all") => {
            let armed = match &args[1..] {
                [] => true,
                [off] if off == "off" => false,
                _ => {
                    eprintln!("Usage: y to-all [off]");
                    return ExitCode::from(2);
                }
            };
            match pty::set_armed(armed) {
                Ok(true) => {
                    let status = if armed { "on" } else { "off" };
                    println!("Y all is {status} for this PTY session.");
                    ExitCode::SUCCESS
                }
                Ok(false) if armed => enable_y_all(),
                Ok(false) => {
                    eprintln!(
                        "Pause Y from the Windows tray for direct requests, or run y to-all off inside a Y PTY."
                    );
                    ExitCode::FAILURE
                }
                Err(error) => {
                    eprintln!("Could not change Y all for this PTY session: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => native(&args),
    }
}

fn legacy_codex_hook(args: &[OsString]) -> bool {
    // Previous Windows setups call YHook.exe with a single codex argument and JSON on stdin.
    cfg!(windows)
        && args.len() == 1
        && !std::io::stdin().is_terminal()
        && env::current_exe().is_ok_and(|exe| {
            exe.file_stem()
                .is_some_and(|name| name.eq_ignore_ascii_case("YHook"))
        })
}
#[cfg(windows)]
#[path = "cli/setup.rs"]
mod setup;

#[cfg(windows)]
fn native(args: &[OsString]) -> ExitCode {
    use std::{
        env, io,
        time::{SystemTime, UNIX_EPOCH},
    };
    use y::{
        pipe,
        protocol::{self, Packet},
    };

    let mode = args.first().map(|arg| arg.to_string_lossy());
    let mode = mode.as_deref();
    match mode {
        Some("setup") => return setup::run(&args[1..]),
        Some("start") if args.len() == 1 || (args.len() == 2 && args[1] == "--tray") => {
            return setup::start(args.len() == 2);
        }
        _ => {}
    }
    let ask = mode == Some("ask") && args.len() >= 2;
    let request = mode == Some("request") && args.len() >= 2;
    let packet = if ask || request {
        let message = args[1..]
            .iter()
            .map(|arg| arg.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        if message.trim().is_empty() {
            eprintln!(
                "{}",
                if ask {
                    "Enter a question for Y."
                } else {
                    "Describe the request for Y."
                }
            );
            return ExitCode::from(2);
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        Some(Packet {
            agent: if ask { "ask" } else { "local" }.into(),
            event: if ask { "Ask" } else { "PermissionRequest" }.into(),
            session: format!("{}-{now}", std::process::id()),
            workspace: protocol::current_directory(),
            tool: request.then(|| "this request".into()),
            body: Some(protocol::clip(&message, 12000)),
            ..Packet::default()
        })
    } else if let (1, Some(agent @ ("claude" | "codex"))) = (args.len(), mode) {
        let input = protocol::hook_input(io::stdin().lock());
        let entry = env::var("CLAUDE_CODE_ENTRYPOINT").ok();
        input.ok().and_then(|input| {
            protocol::parse_hook(
                agent,
                &input,
                env::var("Y_NO_STOP").as_deref() == Ok("1"),
                entry.as_deref(),
            )
        })
    } else {
        eprintln!(
            "Usage: y codex [args...], y run -- <program>, y to-all [off], y perms, y start [--tray], y ask \"Question\", y request \"Description\", or y setup <codex|claude> [--remove]"
        );
        return ExitCode::from(2);
    };

    if let Some(packet) = packet {
        match pipe::exchange(&packet) {
            Ok(answer) if request => {
                let decision = match answer.decision.as_deref() {
                    Some("allow") => "allow",
                    Some("deny") => "deny",
                    _ => "defer",
                };
                println!("{decision}");
                return if decision == "allow" {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                };
            }
            Err(error) if request => {
                eprintln!("Could not receive a decision from Y: {error}");
                return ExitCode::FAILURE;
            }
            Ok(answer) if ask && answer.decision.as_deref() == Some("text") => {
                println!("{}", answer.body.as_deref().unwrap_or(""));
            }
            Ok(_) | Err(_) if ask => {
                eprintln!("Y did not receive an answer.");
                return ExitCode::FAILURE;
            }
            Ok(answer) => {
                if let Some(output) = protocol::hook_answer(&packet.event, &packet.agent, &answer) {
                    println!("{output}");
                }
            }
            Err(_) => {}
        }
    }
    ExitCode::SUCCESS
}

#[cfg(windows)]
fn enable_y_all() -> std::process::ExitCode {
    use std::process::ExitCode;
    use y::{pipe, protocol::Packet};

    match pipe::exchange(&Packet {
        event: "EnableYAll".into(),
        ..Packet::default()
    }) {
        Ok(answer) if answer.decision.as_deref() == Some("enabled") => {
            println!("Y all is on for local Y requests.");
            return ExitCode::SUCCESS;
        }
        Ok(answer) if answer.decision.as_deref() == Some("paused") => {
            eprintln!("Resume Y from the tray before enabling Y all.");
        }
        Ok(_) => eprintln!("The running Y app does not support Y all."),
        Err(error) => eprintln!("Start Y before enabling Y all: {error}"),
    }
    ExitCode::FAILURE
}

#[cfg(not(windows))]
fn native(_: &[OsString]) -> ExitCode {
    eprintln!(
        "Usage: y codex [args...], y run -- <program> [args...], y perms, or y to-all [off] from inside a Y PTY"
    );
    ExitCode::from(2)
}

#[cfg(not(windows))]
fn enable_y_all() -> ExitCode {
    eprintln!("Run y to-all from inside a Y PTY on this platform.");
    ExitCode::FAILURE
}
