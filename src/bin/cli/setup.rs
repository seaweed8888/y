use std::{
    env,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::{SystemTime, UNIX_EPOCH},
};

const SCRIPT: &str = include_str!("../../../setup.ps1");
const CODEX_SKILL: &str = include_str!("../../../skills/codex/y-windows/SKILL.md");
const CLAUDE_SKILL: &str = include_str!("../../../skills/claude/y-windows/SKILL.md");

struct SetupFiles(PathBuf);

impl Drop for SetupFiles {
    fn drop(&mut self) {
        for file in ["setup.ps1", "SKILL.md"] {
            let _ = fs::remove_file(self.0.join(file));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

pub fn run(args: &[OsString]) -> ExitCode {
    let Some(agent @ ("codex" | "claude")) = args.first().and_then(|arg| arg.to_str()) else {
        eprintln!("Usage: y setup <codex|claude> [--no-start|--remove]");
        return ExitCode::from(2);
    };
    let option = match args.get(1).and_then(|arg| arg.to_str()) {
        None if args.len() == 1 => "",
        Some(flag @ ("--remove" | "--no-start")) if args.len() == 2 => flag,
        _ => {
            eprintln!("Usage: y setup <codex|claude> [--no-start|--remove]");
            return ExitCode::from(2);
        }
    };

    let result = configure(agent, option == "--remove");
    match result {
        Ok(true) if option.is_empty() => start(true),
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("Y setup failed: {error}");
            ExitCode::FAILURE
        }
    }
}

fn configure(agent: &str, remove: bool) -> io::Result<bool> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let folder = env::temp_dir().join(format!("y-setup-{}-{stamp}", std::process::id()));
    fs::create_dir(&folder)?;
    let files = SetupFiles(folder);
    let script = files.0.join("setup.ps1");
    fs::write(&script, SCRIPT)?;

    let windows = env::var_os("SystemRoot").ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "Windows SystemRoot is unavailable")
    })?;
    let powershell = Path::new(&windows).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut command = Command::new(powershell);
    command
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .args(["-Agent", agent, "-ManagedFrom"])
        .arg(env::current_exe()?);
    if remove {
        command.arg("-Remove");
    } else {
        let skill = files.0.join("SKILL.md");
        let text = if agent == "codex" {
            CODEX_SKILL
        } else {
            CLAUDE_SKILL
        };
        fs::write(&skill, text)?;
        command.arg("-SkillSource").arg(skill);
    }
    Ok(command.status()?.success())
}

pub fn start(tray: bool) -> ExitCode {
    let result = desktop().and_then(|exe| {
        let mut command = Command::new(exe);
        if tray {
            command.arg("--tray");
        }
        command.spawn()
    });
    match result {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Could not start the Y desktop app: {error}");
            ExitCode::FAILURE
        }
    }
}

fn desktop() -> io::Result<PathBuf> {
    let executable = env::current_exe()?;
    let resolved = fs::canonicalize(&executable).unwrap_or_else(|_| executable.clone());
    for cli in [&executable, &resolved] {
        let candidate = cli.with_file_name("y-desktop.exe");
        if candidate.is_file() {
            return Ok(candidate);
        }
        if cli
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("yhook.exe"))
        {
            let candidate = cli.with_file_name("Y.exe");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "install both Y executables together",
    ))
}
