# Y

Y wraps Codex, Claude Code, and other interactive terminal programs. It answers their approval prompts and switches their permission levels from the prompt. The Windows tray handles direct requests and offers optional Codex and Claude Code hooks. See [FUNCTIONALITY.md](docs/FUNCTIONALITY.md) for commands, approval behavior, and verification.

## Install from the CLI

| Installer | Windows install command |
| --- | --- |
| Cargo | `cargo install --git https://github.com/seaweed8888/y.git --locked` |
| Scoop | `scoop install https://github.com/seaweed8888/y/releases/latest/download/y-windows.json` |
| WinGet | `winget install --exact --id Seaweed8888.Y` once the package is listed in the community source |

Cargo builds from source and requires Rust, the MSVC build tools, and the Windows SDK. Scoop downloads the prebuilt x64 bundle. The [release workflow](.github/workflows/release.yml) publishes the Scoop manifest and a WinGet manifest bundle when you push a version tag such as `v1.1.0`. If you publish the release on the GitHub website instead, the workflow adds the files once its checks pass. Until then the release is empty and the Scoop command fails.

Before the WinGet community listing is available, download `Y-WinGet.zip` from a release, extract it, and run `winget install --manifest .\Y-WinGet` against the extracted directory. Local manifests must be enabled in WinGet. The same manifest files can be submitted to the community repository.

If you downloaded `Y-Windows.zip` directly, extract it and open PowerShell in the `y-windows` folder. Run `.\setup.ps1 -Cli` to add the bundle to your user PATH. Then run `y codex` or `y claude` in a new terminal. Run `.\setup.ps1 -Cli -Remove` before moving or deleting the extracted folder.

For an update, use the same install channel. Reinstall with Cargo, run `scoop update y-windows` or `winget upgrade --exact --id Seaweed8888.Y`, or extract the new ZIP over the existing portable install after closing its Y sessions. Start a fresh terminal and run `y --version` to confirm which version Windows resolves. Then run `y codex` or `y claude`.

## Wrap a terminal program

Run `y codex` or `y claude` in a regular console or inside VS Code's integrated terminal to start the agent inside Y. The agent must already be installed and available on PATH.

```powershell
y codex
y claude
.\out\YHook.exe run -- pwsh
```

Both start with Y all on, so Y answers approval prompts for you. Arguments follow the agent's name, as in `y codex resume` or `y claude --continue`. Sessions in the Codex and Claude Code desktop apps use the app's approval controls.

Codex and Claude Code have different permission levels, so each has its own commands. Codex commands start with `$` and Claude Code commands start with `/`. Submit one Y permission command per prompt.

Levels and Y all are separate. With Y all on, Y still answers the approval prompts that a level produces. Turn Y all off to answer them yourself. Answer an open approval before you change the level. Only the terminal accepts the level commands, so an agent cannot use Y to raise its own access.

### Codex commands

| Command | Result |
| --- | --- |
| `$y-ask-for-approval` | Ask for approval |
| `$y-approve-for-me` | Approve for me |
| `$y-full-access` | Full Access, after you confirm Codex's warning |
| `$y-read-only` | Read Only |
| `$y-perms` | Outputs the current level and nothing else |
| `$y-to-all` | Y answers approval prompts for you, which is the default in `y codex` |
| `$y-to-all off` | You answer approval prompts yourself |

Submit a level command from an empty prompt. `$y-to-all` works on its own or alongside prompt text. Y passes the level commands to Codex's own `/permissions` command, which must accept a profile name as it does in Codex 0.180.0. The level lasts for the session. Codex refuses a level that your organization disables and says so.

Like plain `codex`, `y codex` uses Codex's background server if one is running. Add `--no-daemon` for a private server or `--remote <address>` for a remote one.

`$y-perms` is a skill, so [install the skills](#install-the-skills) first. If it cannot find `y`, the background server started before you installed Y. Once its sessions are idle, run `codex app-server daemon restart` from a new terminal. It reports the level in effect for the turn that runs it. A named permission profile prints its own name, and any other combination prints as `Custom (sandbox, approval, reviewer)`.

A new session starts at the level in your Codex configuration. For example, `sandbox_mode = "danger-full-access"` in `config.toml` starts it without a sandbox until you choose another level.

To check your setup, start `y codex`, submit `$y-read-only`, then submit `$y-perms`. It prints `Read Only`.

### Claude Code commands

[Install the skills](#install-the-skills) first, so Claude Code lists these commands when you type `/y`.

| Command | Result |
| --- | --- |
| `/y-manual` | Manual. Claude asks before edits and commands. |
| `/y-accept-edits` | Accept edits. File edits in the workspace need no approval. |
| `/y-plan` | Plan. Claude reads and plans without changing files. |
| `/y-auto` | Auto. Claude Code's own classifier reviews actions instead of you. |
| `/y-bypass-permissions` | Bypass permissions. Needs a session started with `y claude --allow-dangerously-skip-permissions`. |
| `/y-dont-ask` | Don't ask. Claude Code offers it only at launch, so this tells you to run `y claude --continue --permission-mode dontAsk`. |
| `/y-perms` | Outputs the current level and nothing else |
| `/y-to-all` | Y answers approval prompts for you, which is the default in `y claude` |
| `/y-to-all off` | You answer approval prompts yourself |

Submit a level command from an empty prompt while Claude is idle. Y presses Shift+Tab until the status line shows the level. If your account or organization does not offer a level, Y goes through the others once, stops, and names the level that is on. To start at a level, pass Claude Code's own flag, as in `y claude --permission-mode plan`.

`/y-to-all` works on its own or alongside prompt text. `$y-to-all` also works in `y claude`.

To check your setup, start `y claude`, submit `/y-plan`, then submit `/y-perms`. It prints `Plan`.

### Approvals

Y accepts the highlighted one-time option in recognized Codex command, terminal input, network, permission grant, file-edit, and MCP menus, including when the reason says that human approval is required. In Claude Code it accepts **Yes** for one Bash or PowerShell command, file read or edit, web fetch, web search, or MCP tool call. Claude's plans, its multiple-choice questions, and its startup warnings stay with you. An exact line prompt can be opted in with `y run --yes-prompt "Continue? [y/N]" -- <program>`. Unknown layouts and project questions stay manual. Y's Claude Code support is tested with versions 2.1.341 and 2.1.358.

To diagnose an approval, enable the optional JSON Lines log and use the usual launcher for either agent.

```powershell
$env:Y_APPROVAL_LOG = Join-Path $env:TEMP 'y-approvals.jsonl'
y codex
```

Each entry includes the Y process ID, timestamp in Unix milliseconds, and source. `automatic` means Y sent the approval. `manual` means Y forwarded your own one-time approval from a recognized menu. Entries describe input sent to the agent and omit command text. A missing entry means the source is unknown.

## Install the skills

The skills are separate for each agent. From the extracted `Y-Windows.zip` or the repo root, copy the folders for the agents that you use:

```powershell
# Codex
New-Item -ItemType Directory -Force "$HOME\.agents\skills" | Out-Null
Copy-Item -Recurse -Force .\skills\codex\* "$HOME\.agents\skills"
# Claude Code
New-Item -ItemType Directory -Force "$HOME\.claude\skills" | Out-Null
Copy-Item -Recurse -Force .\skills\claude\* "$HOME\.claude\skills"
```

Cargo, Scoop, and WinGet do not install them for you. Older releases kept one set of `y-*` folders. If you copied those into `.claude\skills`, this replaces the three that Claude Code also uses. Delete the other Codex folders there.

The Windows tray offers optional Codex and Claude Code hooks through `y setup codex` and `y setup claude`. Add `--remove` to unregister them.

## Build and run

Install [Rust](https://rustup.rs/) with the MSVC toolchain and the Visual Studio C++ build tools with the Windows SDK. From the repo root in PowerShell:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\build.ps1 -Test
.\out\Y.exe
```

The build produces `out\Y.exe` and `out\YHook.exe`. `build.ps1` links the C runtime statically, so both run on Windows 11 without a separate runtime installation. Cargo installs use the Visual C++ runtime on the machine. Quit Y before rebuilding. Run `powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\package.ps1` after a build to create `out\Y-Windows.zip`.

Setup adds hooks to existing agent configuration folders and backs up any file it changes. Use `-Agent Codex` or `-Agent Claude` with `setup.ps1` to connect just one agent. In Codex, open `/hooks` and trust the Y entries. Claude Code needs no extra step. Restart any agent sessions that were open during setup.

## Use the Windows tray

- **Popup.** Allow, deny, or hand back a permission request. When a turn finishes, reply to continue the same session. The popup opens without taking focus.
- **Workspaces.** Click the Y notification-area icon or **Sessions** in the popup. Filter by folder and select a session.
- **Repeat Y.** For an agent session that permits unattended approvals, select the session and choose **Turn on**. Y answers supported permission prompts for that session with **Allow** after one second. Y leaves the agent's permission settings and sandbox in place.
- **Pause Y.** Return queued requests to their callers and turn off Y all and every Repeat Y switch. Closing the dashboard keeps Y running in the notification area.
- **Ask.** Run `.\out\YHook.exe ask "Which deployment target?"` to ask a question in the popup.

Y and the agent hooks run under the same Windows account and desktop session. Plans and structured questions stay in the agent. Claude Code 2.1.163 or later supports replies from the popup. If you answer a Claude Code request in the terminal first, its popup closes. Interrupting Claude also closes it in version 2.1.335 or later. After you update Claude Code past that version, run `y setup claude` again. The session list and Repeat Y settings reset when Y exits.

Start Y with `.\out\Y.exe --tray` to keep the dashboard closed until you need it. In PowerShell, set `$env:Y_NO_STOP = '1'` before launching a scripted agent run to skip completion popups.

Run `setup.ps1 -Remove` before moving or deleting the checkout.

## Direct Y requests (`$y-to-all`)

Outside a wrapped session, Y all is a mode for approval prompts sent directly to Y. Start the tray app with `y start`, then run `y to-all` or `y '$y-to-all'` in PowerShell. Y answers each local Y prompt with **Allow** after one second, just as if you chose **Allow** yourself. The mode works without setting up an agent and lasts until you pause or quit Y. In Codex, [`$y-to-all`](skills/codex/y-to-all/SKILL.md) can run the same command when you ask for direct approvals. In Claude Code, use [`/y-to-all`](skills/claude/y-to-all/SKILL.md).

Use `y request "Publish the local report?"` to send a prompt from a script. It prints `allow`, `deny`, or `defer` when Y returns a decision. The command exits successfully only on `allow`. The caller decides whether to proceed and applies its own permission policy.

## Verify changes

Windows CI runs Cargo, Scoop, WinGet, and ZIP installs on every branch push. It installs the pushed Git revision with Cargo and serves the candidate ZIPs to Scoop and WinGet on the runner. Before a tagged release can publish, every install channel must upgrade from the previous release, resolve the candidate version on PATH, launch with plain `y codex` and `y claude`, answer a one-time approval automatically, and log its source. CI also checks Rust formatting and unit tests, CLI setup, and Y all using simulated Codex and Claude Code sessions. CI and tagged releases also run the tray smoke test. To run it on an interactive Windows desktop, quit Y and build first.

The [skill workflow](.github/workflows/skills.yml) has one job per agent. Each submits every command to the real terminal app with a local stand-in for the model. With the agent on PATH, run the same checks yourself:

```powershell
cargo test --test codex_commands -- --include-ignored
cargo test --test claude_commands -- --include-ignored
```

- **Codex.** Each command runs on Codex's background server with colors and on a private server without them, because Codex draws its prompt differently in each. The checks confirm each level in Codex's status line and session log. Codex does not start its background server from an administrator terminal, so the checks skip that half there.
- **Claude Code.** Each command runs in both of Claude Code's renderers, once as in Windows Terminal and once as in the classic console, where Claude Code draws a plain `>` prompt. The checks confirm each level in the status line and session log. They also approve one of each supported request and confirm that questions, plans, and startup warnings stay open. One test answers, denies, and replies from the tray. It skips itself while your own Y tray is open.

These checks do not test a real model's replies or whether the agent enforces the level.

Pushes and releases use fixed agent versions. The same workflow also runs every day with the newest Codex and Claude Code, so a failure there alone means that an agent update broke Y. A tagged release publishes only after the skill workflow passes. The [published release workflow](.github/workflows/published.yml) then installs Y from its public links with Cargo, Scoop, the WinGet manifests, and the ZIP.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\tests\windows-smoke.ps1
```

The smoke test uses synthetic direct and agent requests to exercise Y all, workspace filtering, Repeat Y, the popup, and replies. See [PRODUCT.md](docs/PRODUCT.md) for product scope and [DESIGN.md](docs/DESIGN.md) for UI conventions.

## License

[MIT](LICENSE).
