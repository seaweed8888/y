# Y functionality

Y runs terminal programs in a pseudoterminal (PTY). On Windows, it also provides a tray app for direct requests and optional Codex and Claude Code hooks. Each wrapped process has its own Y all setting.

## Terminal wrapper

| Command | Behavior |
| --- | --- |
| `y codex [<args>...]` | Starts with Y all on. Codex uses its background server if one is running, as plain `codex` does. Y uses the current working directory and forwards every argument, such as `resume`, `--remote <address>`, or `--no-daemon` for a private server. |
| `y codex --to-all [<args>...]` | Explicit spelling of the same startup behavior. `--to-all` goes immediately after `codex`. |
| `y claude [<args>...]` | Starts Claude Code with Y all on and forwards every argument, such as `--continue` or `--permission-mode plan`. `--to-all` can go immediately after `claude`. |
| `y run -- <program> [<args>...]` | Wraps another terminal program. The child sees a PTY, receives terminal input, and writes terminal output through Y. |
| `y run --yes-prompt "Continue? [y/N]" -- <program> [<args>...]` | Registers one final visible line for Y all. The text must end in `[y/N]` or `[Y/n]`. Once armed, Y sends `y` followed by Enter when that line matches. |
| `y to-all [off]` | Sets Y all for the wrapper identified by the current environment. The command reports success after that wrapper acknowledges the change. |
| `y '$y-to-all' [off]` | PowerShell spelling of the same control command. |
| `y perms` | Prints the agent's permission level. In Codex it works only from a command that Codex runs, because it reads `CODEX_THREAD_ID` and that session's log for the current turn. In `y claude` it asks the wrapper, which reads Claude Code's status line. |
| `y --version` | Prints the installed version. |

Y forwards screen redraws, tracks terminal size, and returns the child's exit code on Windows. On Linux, Y uses the terminal attached to its standard streams when available. On Windows it can launch executables and resolve `.cmd`, `.bat`, and `.ps1` shims. Batch files and PowerShell scripts follow their host shell's argument rules. The wrapper needs the child program installed locally.

### Turning Y all on and off

- Inside wrapped Codex, submit `$y-to-all` to turn on Y all, or `$y-to-all off` to turn it off. In wrapped Claude Code, submit `/y-to-all` or `/y-to-all off`. The `$` spelling works there too. Y applies it when you press Enter, alone or alongside prompt text. Y reads the prompt from the screen, so submit the directive alone if the prompt has blank lines. In terminals that send plain text instead of Windows key events, Y also removes the directive before passing the rest to the agent.
- With an approval open, Y holds a typed command until Enter, so its letters cannot answer the menu. The Y all commands then take effect. Esc or Ctrl+C discards the held text.
- Submit one directive at a time. Repeated or conflicting directives in one prompt are rejected and leave the current setting in place.
- A child process can use the executable named in `Y_PTY_CLI`. In PowerShell use `& $env:Y_PTY_CLI to-all` or `& $env:Y_PTY_CLI to-all off`. The wrapper supplies the matching `Y_PTY_CONTROL` endpoint. Each endpoint belongs to one running wrapper. Commands that Codex runs on its background server do not receive these variables, so only the terminal can change Y all there. Claude Code's Bash and PowerShell tools do receive them.
- For a session in the Codex or Claude Code desktop app, use the app's approval controls. Closing the wrapped session ends its Y all setting.

### Changing the Codex permission level

| Command | Codex profile | `$y-perms` prints |
| --- | --- | --- |
| `$y-ask-for-approval` | `:ask-for-approval` | `Ask for approval` |
| `$y-approve-for-me` | `:approve-for-me` | `Approve for me` |
| `$y-full-access` | `:danger-full-access` | `Full Access` |
| `$y-read-only` | `:read-only` | `Read Only` |

- The command must be the whole prompt. Y replaces it with Codex's `/permissions <profile>` and presses Enter once the composer shows only that text. If that takes more than five seconds, Y leaves the level alone and says so.
- Codex checks and applies the level. It asks for confirmation before Full Access and refuses a level that your organization disables. The level lasts for the session.
- With an approval open, Y rejects a level command with "Answer the open request first."
- Only keyboard input to the wrapped terminal can change the level. The level skills tell the agent not to change permissions itself.
- `$y-perms` is a skill that runs `y perms`, so `y` must be on the PATH of the server that runs it. A background server keeps the PATH it started with. A named permission profile prints its own name. Other combinations print as `Custom (sandbox, approval, reviewer)`.
- Levels and Y all are separate. With Y all on, Y still answers the approval prompts that a level produces.

### Changing the Claude Code permission level

| Command | Status line | `--permission-mode` | `/y-perms` prints |
| --- | --- | --- | --- |
| `/y-manual` | `manual mode on` | `manual` or `default` | `Manual` |
| `/y-accept-edits` | `accept edits on` | `acceptEdits` | `Accept edits` |
| `/y-plan` | `plan mode on` | `plan` | `Plan` |
| `/y-auto` | `auto mode on` | `auto` | `Auto` |
| `/y-bypass-permissions` | `bypass permissions on` | `bypassPermissions` | `Bypass permissions` |
| `/y-dont-ask` | `don't ask on` | `dontAsk` | `Don't ask` |

- The command must be the whole prompt. Y clears it from the composer and presses Shift+Tab until the status line shows the level. Claude Code has no command that sets a level by name.
- Claude Code's command menu can complete a partly typed name. If you press Enter on `/y-pl` with `/y-plan` highlighted, Y handles `/y-plan`.
- With an approval open, Y rejects a level command with "Answer the open request first." While Claude is working, Y says "Wait for Claude to finish, then change the level." The keys pass through other levels, which could approve a request from the running turn.
- If a level never appears, Y stops once the levels repeat, which is normally at the one you had. It says that Claude Code does not offer the level and names the one that is on. Your account, organization, or settings decide whether Auto and Bypass permissions are available.
- Bypass permissions is available only if the session starts with `--allow-dangerously-skip-permissions`, `--dangerously-skip-permissions`, or `--permission-mode bypassPermissions`. Claude Code asks you to accept its warning the first time, and Y leaves that to you.
- Don't ask denies every request that your permission rules do not already allow. Claude Code offers it only at launch. `/y-dont-ask` explains how to continue the conversation with `y claude --continue --permission-mode dontAsk`.
- Only keyboard input to the wrapped terminal can change the level. Claude cannot invoke the command skills itself.
- Y adds the level from the status line to `/y-perms`, and the skill has Claude reply with it. No tool runs, so it works at every level.
- Levels and Y all are separate. In Don't ask and Bypass permissions, Claude Code shows few or no approval prompts for Y to answer.

### Approval behavior

| Visible prompt | Y all action |
| --- | --- |
| Run a command, send input to an existing terminal, or make file edits | Selects the highlighted one-time approval. |
| Grant network access | Selects **Yes, just this once**. |
| Grant permissions | Selects **Yes, grant these permissions for this turn**. |
| Confirm a recognized one-field MCP tool or request | Submits the highlighted **Allow** choice. |
| Claude Code asks to run a Bash or PowerShell command, read or edit a file, fetch a page, search the web, or call an MCP tool | Selects **1. Yes**, for that request only. |
| Claude Code shows a plan, a multiple-choice question, or a startup warning | Leaves the choice to the user. |
| Registered `--yes-prompt` line | Answers only the registered line. |
| Persistent approvals, project questions, or unknown layouts | Leaves the choice to the user. |

Y reads the rendered screen. The prompt needs to be visible, with the supported choice highlighted. A status update elsewhere on the screen does not make an unchanged approval eligible again. Manual input takes precedence while the current approval stays on screen. The agent still controls the permission and sandbox settings. When redirected input closes during a plain `y run`, Y sends the platform's terminal EOF keys. On Windows the console commits a partial final line before EOF. Full-screen programs can handle those keys differently. Wrapped agents and registered line prompts keep the PTY open for approval input.

### Approval-source log

Set `Y_APPROVAL_LOG` to a writable file path before starting `y codex` or `y claude`. Y appends an `approval_submitted` JSON record with `pid`, `unix_ms`, and `source`. The source is `automatic` when Y sends the reply and `manual` when it forwards your own one-time approval from a recognized menu. The log omits commands and records submission at the PTY boundary. A missing entry means the source is unknown.

## Windows tray and hooks

| Feature | Behavior |
| --- | --- |
| `y start` and `y start --tray` | Start Y with the dashboard open or hidden. A repeated tray-only launch leaves the existing dashboard alone. From a checkout use `out\Y.exe` directly. |
| **Workspaces** | Open the dashboard from the notification-area icon or the popup. Pick a folder to filter sessions and select a session to see its current activity and request. With no sessions selected, the dashboard can copy the suggested hook setup command. |
| **Permission popup** | Shows the origin, workspace, and request without taking focus. Choose **Allow** or **Deny**, or close the popup to hand the request back. The dashboard offers **Allow**, **Deny**, and **Hand back** for the selected request. |
| **Completion replies** | Reply from the popup or dashboard to continue the originating agent session. Use **Dismiss** to close a completion request. Claude Code 2.1.163 or later supports replies. |
| `y ask "Question"` | Opens a popup for a text reply, which the command prints. If no reply arrives, the command fails. |
| `y request "Description"` | Opens a direct approval request. Prints `allow`, `deny`, or `defer` when Y responds. Exits successfully on `allow`. The caller decides what to do with the result. |
| **Y all** for direct requests | Run `y to-all` outside a wrapped PTY with the tray active. Y allows direct `y request` prompts after one second. No hooks are required. The dashboard can also show and toggle this mode from a direct request. |
| **Repeat Y** | Select a Codex or Claude session in the dashboard and choose **Turn on**. Supported approval requests for that session receive **Allow** after one second. |
| **Pause Y** and **Resume Y** | Pause hands pending requests back and turns off direct Y all and all Repeat Y switches. Resume accepts requests again. PTY settings live in their own sessions. |
| **Close** and **Quit** | Closing the dashboard keeps Y in the notification area. Quit ends the tray session, including its session history and approval switches. |

Hooks and the desktop app use local Windows IPC within the same user account and desktop session. Plans and structured agent questions stay in the agent. Interrupted, completed, or disconnected calls are withdrawn. Claude Code keeps its own prompt open beside the popup, so you can answer in either place. It reports interruptions in version 2.1.335 or later. Set `Y_NO_STOP=1` before a scripted agent run to suppress completion popups.

### Hook setup and removal

`y setup codex` and `y setup claude` register hooks and start the tray. Add `--no-start` to register without starting it, or `--remove` to remove Y registrations. In a checkout, run `setup.ps1` to configure both agents or use `-Agent Codex` or `-Agent Claude` for one. The script preserves existing hook entries and backs up the settings file when replacing it. In Codex, trust the entries with `/hooks`. Restart any already-running sessions of either agent.

Setup registers Claude Code's `Interrupt` hook only for version 2.1.335 or later, because older versions stop at startup to warn about a hook they do not know. Run `y setup claude` again after you update from an older version. Setup also installs the matching `y-windows` guide for each agent and leaves a copy that you edited alone.

## Install, build, and verify

- Cargo builds the two binaries from source. Windows needs the MSVC tools and Windows SDK. Cargo installs use the Visual C++ runtime on the machine. `build.ps1` links it statically.
- Scoop and WinGet install the prebuilt x64 bundle. The release assets include a Scoop manifest and a local WinGet manifest bundle.
- For a portable install, extract `Y-Windows.zip` and run `setup.ps1 -Cli` from the `y-windows` directory. Run `setup.ps1 -Cli -Remove` before moving or deleting it. The ZIP also ships the Codex skills in `skills\codex` and the Claude Code skills in `skills\claude`. Cargo, Scoop, and WinGet do not install the skills.
- On Windows, `build.ps1 -Test` runs the Rust tests and produces the release binaries. `package.ps1` produces the portable ZIP. `release-packages.ps1 -Version <version>` also produces the installer assets.
- Pushing a `v*` tag runs the release workflow, which first runs every skill command in the real agents. It uses the newest release that has files as the upgrade baseline and refuses a version that is not newer. It creates the release, or adds the files to one already published on the GitHub website. It then installs the published release from its public links.

| Check | Coverage |
| --- | --- |
| `cargo fmt --all -- --check` and `cargo test --locked` | Formatting, prompt parsing, inline directives, terminal output handling, hook protocol, and session state. |
| `tests\wrapper-cli.ps1 -Installer Build` | Local Windows ConPTY launch of `y codex` and `y claude`, startup Y all, in-session control, approval menu types and reasons for both agents, questions and plans left alone, `y perms` at every Claude Code level, redraws, exact line matching, redirected input EOF, and child exit status. Use `-Cli` for a separate build path. |
| `tests\wrapper-cli.ps1 -Installer Cargo`, `Scoop`, `WinGet`, or `ZIP` | Candidate version on PATH, plain `y codex` and `y claude` launches, and a one-time approval in each with an `automatic` log entry. Add `-UpgradeFrom <version>` to start from the previous release, as the release workflow does. Scoop, WinGet, and ZIP upgrades need that release's files in `out\previous-release`. Scoop, WinGet, and ZIP runs change the user PATH or installed packages while they run. |
| `cargo test --test codex_commands -- --include-ignored` | Every `$y-*` command in the real Codex terminal app with a stand-in model, on Codex's background server with colors and on a private server without them. Needs Codex on PATH. Checks the status line and recorded level, not sandbox enforcement or a real model's replies. An administrator terminal skips the background server, which Codex does not start there. |
| `cargo test --test claude_commands -- --include-ignored` | Every `/y-*` command in the real Claude Code terminal app with a stand-in model, in both of its renderers and with the prompt symbols of Windows Terminal and of the classic console. Also approves Bash, PowerShell, file, web, and MCP requests and leaves questions, plans, and startup warnings open. Allows, denies, and replies from the tray with hooks from `y setup`, unless Y's tray is already open. Needs Claude Code on PATH. Checks the status line and recorded level, not enforcement or a real model's replies. |
| `tests\wrapper-cli.ps1 -Installer <channel> -Published` | The same install checks for the latest public release instead of the local build. |
| `tests\setup-cli.ps1` | Managed hook setup and removal for both agents with isolated settings, including the Claude Code version check. |
| `tests\windows-smoke.ps1` | Tray and popup behavior on an interactive Windows desktop, including CLI and dashboard Y all, decisions, replies, filtering, Repeat Y, pause, and Claude Code requests that are answered in the terminal or interrupted. |
