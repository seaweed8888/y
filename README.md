# Y for Windows 11

Y shows Codex and Claude Code permission prompts and replies in a bottom-right popup. The notification-area icon opens a dashboard that groups sessions by working folder.

## Install from the CLI

| Installer | Windows install command |
| --- | --- |
| Cargo | `cargo install --git https://github.com/seaweed8888/y.git --locked` |
| Scoop | `scoop install https://github.com/seaweed8888/y/releases/latest/download/y-windows.json` |
| WinGet | `winget install --exact --id Seaweed8888.Y` once the package is listed in the community source |

Cargo builds from source and requires Rust, the MSVC build tools, and the Windows SDK. Scoop downloads the prebuilt x64 bundle. The [release workflow](.github/workflows/release.yml) publishes the Scoop manifest and a WinGet manifest bundle when you push a version tag such as `v0.3.0`.

Before the WinGet community listing is available, download `Y-WinGet.zip` from a release, extract it, and run `winget install --manifest .\Y-WinGet` against the extracted directory. Local manifests must be enabled in WinGet. The same manifest files can be submitted to the community repository.

Ask your Windows agent to install Y using an available package manager, then run one of these setup commands:

```powershell
y setup codex
y setup claude
```

Setup registers the selected agent's hooks and starts the tray app. Codex setup also installs the `$y-windows` skill if missing. In Codex, trust the Y entries in `/hooks` and restart existing sessions. Turn on Repeat Y manually for each session you want to arm.

Use `y start` to open the dashboard and `y ask "Which deployment target?"` to show a question. Run `y setup codex --remove` or `y setup claude --remove` before uninstalling. After upgrading, run setup again to refresh the per-user hook executable. If you previously connected a ZIP or source checkout, remove its hooks with that checkout's `setup.ps1 -Remove` before switching.

## Install as a Codex skill

Download the **Y-Windows** artifact from a successful main-branch [Windows CI run](https://github.com/seaweed8888/y/actions/workflows/windows.yml). The Windows x64 bundle includes the tray app, the hook executable, and the skill.

1. Extract the `y-windows` folder into `%USERPROFILE%\.agents\skills`.
2. Restart Codex and ask `$y-windows` to connect Y. It can run setup and launch the tray app from the extracted folder.
3. In Codex, open `/hooks` and trust the Y entries. Restart any Codex sessions that were open during setup.

If you already connected a source checkout, run its `setup.ps1 -Agent Codex -Remove` before connecting the bundle. To disconnect the bundle, ask `$y-windows` to remove its hooks before deleting the folder.

## Build and run

Install [Rust](https://rustup.rs/) with the MSVC toolchain and the Visual Studio C++ build tools with the Windows SDK. From the repo root in PowerShell:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\build.ps1 -Test
.\out\Y.exe
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\setup.ps1
```

The build produces `out\Y.exe` and `out\YHook.exe`. Both run on Windows 11 without a separate runtime installation. Quit Y before rebuilding. Run `powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\package.ps1` after a build to create `out\Y-Windows.zip`.

Setup adds hooks to existing agent configuration folders and backs up any file it changes. Use `-Agent Codex` or `-Agent Claude` with `setup.ps1` to connect just one agent. In Codex, open `/hooks` and trust the Y entries. Restart any agent sessions that were open during setup.

## Use Y

- **Popup.** Allow, deny, or hand back a permission request. When a turn finishes, reply to continue the same session. The popup opens without taking focus.
- **Workspaces.** Click the Y notification-area icon or **Sessions** in the popup. Filter by folder and select a session.
- **Repeat Y.** Select a session and choose **Turn on**. Y allows each permission request for that session after a two-second grace period. Commands can run without further review while the switch is on.
- **Pause Y.** Hand queued requests back to their agents and turn off Repeat Y for every session. Closing the dashboard keeps Y running in the notification area.
- **Ask.** Run `.\out\YHook.exe ask "Which deployment target?"` to ask a question in the popup.

Y and the agent hooks run under the same Windows account and desktop session. Plans and structured questions stay in the agent. Claude Code 2.1.163 or later supports replies from the popup. The session list and Repeat Y settings reset when Y exits.

Start Y with `.\out\Y.exe --tray` to keep the dashboard closed until you need it. In PowerShell, set `$env:Y_NO_STOP = '1'` before launching a scripted agent run to skip completion popups.

Run `setup.ps1 -Remove` before moving or deleting the checkout.

## Verify changes

Windows CI checks Rust formatting, runs the unit tests, exercises CLI setup against isolated agent settings, and builds the release binaries. On an interactive Windows desktop, quit Y and run the smoke test after building.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\tests\windows-smoke.ps1
```

The smoke test uses synthetic agent requests to exercise workspace filtering, Repeat Y, the popup, and replies. See [PRODUCT.md](PRODUCT.md) for product scope and [DESIGN.md](DESIGN.md) for UI conventions.

## License

[MIT](LICENSE).
