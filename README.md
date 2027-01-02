# Y

Y wraps interactive terminal programs. The Windows tray handles direct requests and offers optional legacy agent integration. See [FUNCTIONALITY.md](docs/FUNCTIONALITY.md) for commands, approval behavior, and verification.

## Install from the CLI

| Installer | Windows install command |
| --- | --- |
| Cargo | `cargo install --git https://github.com/seaweed8888/y.git --locked` |
| Scoop | `scoop install https://github.com/seaweed8888/y/releases/latest/download/y-windows.json` |
| WinGet | `winget install --exact --id Seaweed8888.Y` once the package is listed in the community source |

Cargo builds from source and requires Rust, the MSVC build tools, and the Windows SDK. Scoop downloads the prebuilt x64 bundle. The [release workflow](.github/workflows/release.yml) publishes the Scoop manifest and a WinGet manifest bundle when you push a version tag such as `v1.1.0`. If you publish the release on the GitHub website instead, the workflow adds the files once its checks pass. Until then the release is empty and the Scoop command fails.

Before the WinGet community listing is available, download `Y-WinGet.zip` from a release, extract it, and run `winget install --manifest .\Y-WinGet` against the extracted directory. Local manifests must be enabled in WinGet. The same manifest files can be submitted to the community repository.

If you downloaded `Y-Windows.zip` directly, extract it and open PowerShell in the `y-windows` folder. Run `.\setup.ps1 -Cli` to add the bundle to your user PATH. Then run `y codex` in a new terminal. Run `.\setup.ps1 -Cli -Remove` before moving or deleting the extracted folder.

For an update, use the same install channel. Reinstall with Cargo, run `scoop update y-windows` or `winget upgrade --exact --id Seaweed8888.Y`, or extract the new ZIP over the existing portable install after closing its Y sessions. Start a fresh terminal and run `y --version` to confirm which version Windows resolves. Then run `y codex`.

## Wrap a terminal program

Run `y codex` in a regular console or inside VS Code's integrated terminal to start Codex inside Y. Codex must already be installed and available on PATH.

```powershell
y codex
.\out\YHook.exe run -- pwsh
```

`y codex` starts with Y all enabled. Like plain `codex`, it uses Codex's background server if one is running. Add `--no-daemon` for a private server or `--remote <address>` for a remote one. In the wrapped terminal, submit `$y-to-all off` to return to manual approvals or `$y-to-all` to enable automatic approvals again. Either works on its own or alongside prompt text. Submit one Y permission command per prompt. Codex arguments follow `codex`, as in `y codex resume`. Codex app sessions use the app's approval controls.

### Change the Codex permission level

Submit one of these in the wrapped terminal from an empty prompt. Y passes the level commands to Codex's own `/permissions` command, which must accept a profile name as it does in Codex 0.180.0.

| Command | Result |
| --- | --- |
| `$y-ask-for-approval` | Ask for approval |
| `$y-approve-for-me` | Approve for me |
| `$y-full-access` | Full Access, after you confirm Codex's warning |
| `$y-read-only` | Read Only |
| `$y-perms` | Outputs the current level and nothing else |
| `$y-to-all` | Y answers approval prompts for you, which is the default in `y codex` |
| `$y-to-all off` | You answer approval prompts yourself |

Answer an open approval before you change the level. The level lasts for the session. Codex refuses a level that your organization disables and says so. Only the terminal accepts the level commands, so an agent cannot use Y to raise its own access. `$y-perms` is a skill, so install the skills first. If it cannot find `y`, the background server started before you installed Y. Once its sessions are idle, run `codex app-server daemon restart` from a new terminal. It reports the level in effect for the turn that runs it. A named permission profile prints its own name, and any other combination prints as `Custom (sandbox, approval, reviewer)`.

Levels and Y all are separate. With Y all on, Y still answers the approval prompts that Ask for approval and Read Only produce. Submit `$y-to-all off` to answer them yourself.

A new session starts at the level in your Codex configuration. For example, `sandbox_mode = "danger-full-access"` in `config.toml` starts it without a sandbox until you choose another level.

To check your setup, start `y codex`, submit `$y-read-only`, then submit `$y-perms`. It prints `Read Only`.

### Approvals

Y accepts the highlighted one-time option in recognized Codex command, terminal input, network, permission grant, file-edit, and MCP menus, including when the reason says that human approval is required. An exact line prompt can be opted in with `y run --yes-prompt "Continue? [y/N]" -- <program>`. Unknown layouts and project questions stay manual.

To diagnose an approval, enable the optional JSON Lines log and use the usual launcher.

```powershell
$env:Y_APPROVAL_LOG = Join-Path $env:TEMP 'y-approvals.jsonl'
y codex
```

Each entry includes the Y process ID, timestamp in Unix milliseconds, and source. `automatic` means Y sent the approval. `manual` means Y forwarded Enter or `y` on a recognized menu with the one-time option selected. Entries describe input sent to Codex and omit command text. A missing entry means the source is unknown.

## Install the skills

Copy the `y-*` folders from `skills` into your agent's user skills directory. `Y-Windows.zip` includes them. Cargo, Scoop, and WinGet do not install them for you.

The Windows tray offers optional Codex and Claude Code hooks through `y setup`. Use `y setup codex --remove` to unregister a previous Codex hook setup.

## Build and run

Install [Rust](https://rustup.rs/) with the MSVC toolchain and the Visual Studio C++ build tools with the Windows SDK. From the repo root in PowerShell:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\build.ps1 -Test
.\out\Y.exe
```

The build produces `out\Y.exe` and `out\YHook.exe`. `build.ps1` links the C runtime statically, so both run on Windows 11 without a separate runtime installation. Cargo installs use the Visual C++ runtime on the machine. Quit Y before rebuilding. Run `powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\package.ps1` after a build to create `out\Y-Windows.zip`.

Setup adds hooks to existing agent configuration folders and backs up any file it changes. Use `-Agent Codex` or `-Agent Claude` with `setup.ps1` to connect just one agent. In Codex, open `/hooks` and trust the Y entries. Restart any agent sessions that were open during setup.

## Use the Windows tray

- **Popup.** Allow, deny, or hand back a permission request. When a turn finishes, reply to continue the same session. The popup opens without taking focus.
- **Workspaces.** Click the Y notification-area icon or **Sessions** in the popup. Filter by folder and select a session.
- **Repeat Y.** For an agent session that permits unattended approvals, select the session and choose **Turn on**. Y answers supported permission prompts for that session with **Allow** after one second. Y leaves the agent's permission settings and sandbox in place.
- **Pause Y.** Return queued requests to their callers and turn off Y all and every Repeat Y switch. Closing the dashboard keeps Y running in the notification area.
- **Ask.** Run `.\out\YHook.exe ask "Which deployment target?"` to ask a question in the popup.

Y and the agent hooks run under the same Windows account and desktop session. Plans and structured questions stay in the agent. Claude Code 2.1.163 or later supports replies from the popup. The session list and Repeat Y settings reset when Y exits.

Start Y with `.\out\Y.exe --tray` to keep the dashboard closed until you need it. In PowerShell, set `$env:Y_NO_STOP = '1'` before launching a scripted agent run to skip completion popups.

Run `setup.ps1 -Remove` before moving or deleting the checkout.

## Direct Y requests (`$y-to-all`)

Outside a wrapped session, Y all is a mode for approval prompts sent directly to Y. Start the tray app with `y start`, then run `y to-all` or `y '$y-to-all'` in PowerShell. Y answers each local Y prompt with **Allow** after one second, just as if you chose **Allow** yourself. The mode works without setting up an agent and lasts until you pause or quit Y. In the Codex CLI, invoke [`$y-to-all`](skills/y-to-all/SKILL.md) to run the same standalone command.

Use `y request "Publish the local report?"` to send a prompt from a script. It prints `allow`, `deny`, or `defer` when Y returns a decision. The command exits successfully only on `allow`. The caller decides whether to proceed and applies its own permission policy.

## Verify changes

Windows CI runs Cargo, Scoop, WinGet, and ZIP installs on every branch push. It installs the pushed Git revision with Cargo and serves the candidate ZIPs to Scoop and WinGet on the runner. Before a tagged release can publish, every install channel must upgrade from the previous release, resolve the candidate version on PATH, launch with plain `y codex`, answer a one-time approval automatically, and log its source. CI also checks Rust formatting and unit tests, CLI setup, and Y all using a simulated Codex session. CI and tagged releases also run the tray smoke test. To run it on an interactive Windows desktop, quit Y and build first.

The [skill workflow](.github/workflows/skills.yml) submits every `$y-*` command to the real Codex terminal app with a local stand-in for the model. Each command runs on Codex's background server with colors and on a private server without them, because Codex draws its prompt differently in each. With Codex on PATH, run the same check with `cargo test --test skill_commands -- --include-ignored`. It confirms each level in Codex's status line and session log. It does not test a real model's replies or whether Codex's sandbox enforces the level.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\tests\windows-smoke.ps1
```

The smoke test uses synthetic direct and agent requests to exercise Y all, workspace filtering, Repeat Y, the popup, and replies. See [PRODUCT.md](docs/PRODUCT.md) for product scope and [DESIGN.md](docs/DESIGN.md) for UI conventions.

## License

[MIT](LICENSE).
