#[cfg(windows)]
#[path = "cli/setup.rs"]
mod setup;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use std::{
        env, io,
        process::ExitCode,
        time::{SystemTime, UNIX_EPOCH},
    };
    use y::{
        pipe,
        protocol::{self, Packet},
    };

    let args: Vec<_> = env::args_os().skip(1).collect();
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
    let packet = if ask {
        let question = args[1..]
            .iter()
            .map(|arg| arg.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        if question.trim().is_empty() {
            eprintln!("Enter a question for Y.");
            return ExitCode::from(2);
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        Some(Packet {
            agent: "ask".into(),
            event: "Ask".into(),
            session: format!("{}-{now}", std::process::id()),
            workspace: protocol::current_directory(),
            body: Some(protocol::clip(&question, 12000)),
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
            "Usage: y setup <codex|claude> [--remove], y start [--tray], or y ask \"Your question\""
        );
        return ExitCode::from(2);
    };

    if let Some(packet) = packet {
        match pipe::exchange(&packet) {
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

#[cfg(not(windows))]
fn main() {
    eprintln!("YHook requires Windows.");
}
