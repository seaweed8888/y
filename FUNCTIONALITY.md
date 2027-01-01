# Y functionality

Y runs terminal programs in a pseudoterminal (PTY). On Windows, it also provides a tray app for direct requests and optional Codex and Claude Code hooks. Each wrapped process has its own Y all setting.

## Terminal wrapper

| Command | Behavior |
| --- | --- |
| `y codex [<args>...]` | Starts with Y all on and passes `--no-daemon` so Codex runs its server inside the wrapped session. Y uses the current working directory and forwards arguments such as `resume` and `--version`. |
| `y codex --to-all [<args>...]` | Explicit spelling of the same startup behavior. `--to-all` goes immediately after `codex`. |
| `y run -- <program> [<args>...]` | Wraps another terminal program. The child sees a PTY, receives terminal input, and writes terminal output through Y. |
| `y run --yes-prompt "Continue? [y/N]" -- <program> [<args>...]` | Registers one final visible line for Y all. The text must end in `[y/N]` or `[Y/n]`. Once armed, Y sends `y` followed by Enter when that line matches. |
| `y to-all [off]` | Sets Y all for the wrapper identified by the current environment. The command reports success after that wrapper acknowledges the change. |
| `y '$y-to-all' [off]` | PowerShell spelling of the same control command. |

Y forwards screen redraws, tracks terminal size, and returns the child's exit code on Windows. On Linux, Y uses the terminal attached to its standard streams when available. On Windows it can launch executables and resolve `.cmd`, `.bat`, and `.ps1` shims. Batch files and PowerShell scripts follow their host shell's argument rules. The wrapper needs the child program installed locally.

### Turning Y all on and off

- Inside wrapped Codex, submit `$y-to-all` to turn on Y all, or `$y-to-all off` to turn it off. You can submit the directive alone or include it with prompt text. Y removes the directive before handing text to Codex. `$y-to-all then ...` also works.
- Submit one directive at a time. Repeated or conflicting directives in one prompt are rejected and leave the current setting in place.
- A child process can use the executable named in `Y_PTY_CLI`. In PowerShell use `& $env:Y_PTY_CLI to-all` or `& $env:Y_PTY_CLI to-all off`. The wrapper supplies the matching `Y_PTY_CONTROL` endpoint. Each endpoint belongs to one running wrapper.
- For a Codex app session, use the app's approval controls. Closing the wrapped session ends its Y all setting.

### Approval behavior

| Visible prompt | Y all action |
| --- | --- |
| Run a command, send input to an existing terminal, or make file edits | Selects the highlighted one-time approval. |
| Grant network access | Selects **Yes, just this once**. |
| Grant permissions | Selects **Yes, grant these permissions for this turn**. |
| Confirm a recognized one-field MCP tool or request | Submits the highlighted **Allow** choice. |
| Registered `--yes-prompt` line | Answers only the registered line. |
| Persistent approvals, project questions, or unknown layouts | Leaves the choice to the user. |

Y reads the rendered screen. The prompt needs to be visible, with the supported choice highlighted. A status update elsewhere on the screen does not make an unchanged approval eligible again. Manual input takes precedence while the current approval stays on screen. The agent still controls the permission and sandbox settings. When redirected input closes during a plain `y run`, Y sends the platform's terminal EOF keys. On Windows the console commits a partial final line before EOF. Full-screen programs can handle those keys differently. Wrapped Codex and registered line prompts keep the PTY open for approval input.

### Approval-source log

Set `Y_APPROVAL_LOG` to a writable file path before starting `y codex`. Y appends an `approval_submitted` JSON record with `pid`, `unix_ms`, and `source`. The source is `automatic` when Y sends the reply and `manual` when it forwards Enter or `y` on a recognized menu with the one-time option selected. The log omits commands and records submission at the PTY boundary. A missing entry means the source is unknown.

## Windows tray and hooks

| Feature | Behavior |
| --- | --- |
| `y start` and `y start --tray` | Start Y with the dashboard open or hidden. A repeated tray-only launch leaves the existing dashboard alone. From a checkout use `out\Y.exe` directly. |
| **Workspaces** | Open the dashboard from the notification-area icon or the popup. Pick a folder to filter sessions and select a session to see its current activity and request. With no sessions selected, the dashboard can copy the suggested hook setup command. |
| **Permission popup** | Shows the origin, workspace, and request without taking focus. Choose **Allow**, **Deny**, or **Hand back**. The dashboard also offers these actions for the selected request. |
| **Completion replies** | Reply from the popup or dashboard to continue the originating agent session. Use **Dismiss** to close a completion request. Claude Code 2.1.163 or later supports replies. |
| `y ask "Question"` | Opens a popup for a text reply, which the command prints. If no reply arrives, the command fails. |
| `y request "Description"` | Opens a direct approval request. Prints `allow`, `deny`, or `defer` when Y responds. Exits successfully on `allow`. The caller decides what to do with the result. |
| **Y all** for direct requests | Run `y to-all` outside a wrapped PTY with the tray active. Y allows direct `y request` prompts after one second. No hooks are required. The dashboard can also show and toggle this mode from a direct request. |
| **Repeat Y** | Select a Codex or Claude session in the dashboard and choose **Turn on**. Supported approval requests for that session receive **Allow** after one second. |
| **Pause Y** and **Resume Y** | Pause hands pending requests back and turns off direct Y all and all Repeat Y switches. Resume accepts requests again. PTY settings live in their own sessions. |
| **Close** and **Quit** | Closing the dashboard keeps Y in the notification area. Quit ends the tray session, including its session history and approval switches. |

Hooks and the desktop app use local Windows IPC within the same user account and desktop session. Plans and structured agent questions stay in the agent. Interrupted, completed, or disconnected calls are withdrawn. Set `Y_NO_STOP=1` before a scripted agent run to suppress completion popups.

### Hook setup and removal

`y setup codex` and `y setup claude` register hooks and start the tray. Add `--no-start` to register without starting it, or `--remove` to remove Y registrations. In a checkout, run `setup.ps1` to configure both agents or use `-Agent Codex` or `-Agent Claude` for one. The script preserves existing hook entries and backs up the settings file when replacing it. In Codex, trust the entries with `/hooks` and restart any already-running sessions.

## Install, build, and verify

- Cargo builds the two binaries from source. Windows needs the MSVC tools and Windows SDK.
- Scoop and WinGet install the prebuilt x64 bundle. The release assets include a Scoop manifest and a local WinGet manifest bundle.
- For a portable install, extract `Y-Windows.zip` and run `setup.ps1 -Cli` from the `y-windows` directory. Run `setup.ps1 -Cli -Remove` before moving or deleting it. The ZIP also ships the `y-to-all` and `y-windows` skills.
- On Windows, `build.ps1 -Test` runs the Rust tests and produces the release binaries. `package.ps1` produces the portable ZIP. `release-packages.ps1 -Version <version>` also produces the installer assets.

| Check | Coverage |
| --- | --- |
| `cargo fmt --all -- --check` and `cargo test --locked` | Formatting, prompt parsing, inline directives, terminal output handling, hook protocol, and session state. |
| `tests\wrapper-cli.ps1 -Installer Build` | Local Windows ConPTY launch, startup Y all, in-session control, approval menu types and reasons, redraws, exact line matching, redirected input EOF, and child exit status. Use `-Cli` for a separate build path. |
| `tests\wrapper-cli.ps1 -Installer Cargo`, `Scoop`, `WinGet`, or `ZIP` | Candidate version on PATH, plain `y codex` launch, and a one-time approval with an `automatic` log entry. |
| `tests\setup-cli.ps1` | Managed hook setup and removal with isolated agent settings. |
| `tests\windows-smoke.ps1` | Tray and popup behavior on an interactive Windows desktop, including CLI and dashboard Y all, decisions, replies, filtering, Repeat Y, and pause. |
