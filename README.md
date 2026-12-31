# Y

Y wraps interactive terminal programs. The Windows tray handles direct requests and offers optional legacy agent integration. See [FUNCTIONALITY.md](FUNCTIONALITY.md) for commands, approval behavior, and verification.

## Install from the CLI

| Installer | Windows install command |
| --- | --- |
| Cargo | `cargo install --git https://github.com/seaweed8888/y.git --locked` |
| Scoop | `scoop install https://github.com/seaweed8888/y/releases/latest/download/y-windows.json` |
| WinGet | `winget install --exact --id Seaweed8888.Y` once the package is listed in the community source |

Cargo builds from source and requires Rust, the MSVC build tools, and the Windows SDK. Scoop downloads the prebuilt x64 bundle. The [release workflow](.github/workflows/release.yml) publishes the Scoop manifest and a WinGet manifest bundle when you push a version tag such as `v1.0.2`.

Before the WinGet community listing is available, download `Y-WinGet.zip` from a release, extract it, and run `winget install --manifest .\Y-WinGet` against the extracted directory. Local manifests must be enabled in WinGet. The same manifest files can be submitted to the community repository.

If you downloaded `Y-Windows.zip` directly, extract it and open PowerShell in the `y-windows` folder. Run `.\setup.ps1 -Cli` to add the bundle to your user PATH. Then run `y codex` in a new terminal. Run `.\setup.ps1 -Cli -Remove` before moving or deleting the extracted folder.

## Wrap a terminal program

Run `y codex` in a regular console or inside VS Code's integrated terminal to start Codex inside Y. Codex must already be installed and available on PATH.

```powershell
y codex
.\out\YHook.exe run -- pwsh
```

`y codex` starts with Codex's usual approval behavior. In the wrapped Codex terminal, include `$y-to-all` anywhere in a prompt to enable Y approvals for that session, or `$y-to-all off` to return to Codex's usual approval flow. Either works on its own. Submit one Y permission command per prompt. You can opt in at launch with `y codex --to-all`. Codex arguments follow `codex`, for example `y codex resume`. Codex app sessions use the app's approval controls.

Y accepts the highlighted one-time option in recognized Codex command, terminal input, network, permission grant, file-edit, and MCP menus. An exact line prompt can be opted in with `y run --yes-prompt "Continue? [y/N]" -- <program>`. Unknown layouts and human-required checkpoints stay manual.

## Install the skills

Copy `y-to-all` and `y-windows` from `.agents/skills` into your agent's user skills directory. The Windows bundle includes both skill folders.

The Windows tray offers optional Codex and Claude Code hooks through `y setup`. Use `y setup codex --remove` to unregister a previous Codex hook setup.

## Build and run

Install [Rust](https://rustup.rs/) with the MSVC toolchain and the Visual Studio C++ build tools with the Windows SDK. From the repo root in PowerShell:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\build.ps1 -Test
.\out\Y.exe
```

The build produces `out\Y.exe` and `out\YHook.exe`. Both run on Windows 11 without a separate runtime installation. Quit Y before rebuilding. Run `powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\package.ps1` after a build to create `out\Y-Windows.zip`.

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

Outside a wrapped session, Y all is a mode for approval prompts sent directly to Y. Start the tray app with `y start`, then run `y to-all` or `y '$y-to-all'` in PowerShell. Y answers each local Y prompt with **Allow** after one second, just as if you chose **Allow** yourself. The mode works without setting up an agent and lasts until you pause or quit Y. In the Codex CLI, invoke [`$y-to-all`](.agents/skills/y-to-all/SKILL.md) to run the same standalone command.

Use `y request "Publish the local report?"` to send a prompt from a script. It prints `allow`, `deny`, or `defer` when Y returns a decision. The command exits successfully only on `allow`. The caller decides whether to proceed and applies its own permission policy.

## Verify changes

Windows CI runs Cargo, Scoop, and WinGet installs on every branch push. It installs the pushed Git revision with Cargo and serves the candidate ZIPs to Scoop and WinGet on the runner. Each install must run `y codex` successfully before a tagged release can publish. CI also checks Rust formatting and unit tests, CLI setup, and Y all using a simulated Codex session. CI and tagged releases also run the tray smoke test. To run it on an interactive Windows desktop, quit Y and build first.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\tests\windows-smoke.ps1
```

The smoke test uses synthetic direct and agent requests to exercise Y all, workspace filtering, Repeat Y, the popup, and replies. See [PRODUCT.md](PRODUCT.md) for product scope and [DESIGN.md](DESIGN.md) for UI conventions.

## License

[MIT](LICENSE).
