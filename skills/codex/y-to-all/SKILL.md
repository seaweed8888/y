---
name: y-to-all
description: Turn Y all on or off for a standalone PTY session or enable direct local approvals on Windows.
---

Use the PTY instructions for Codex approvals and the tray instructions for direct Y requests.

Report an error if a user prompt includes multiple Y permission commands, including repeated commands. Tell the user to submit each command separately and leave the current setting in place. The wrapped terminal handles this check before sending the prompt.

While Y all is enabled, proceed with every in-scope action that the active permissions allow. Handle routine implementation choices. Ask the user for product direction, preferences that affect the result, or information needed to proceed. Use the tool's approval flow when the host requires authorization.

When the tool shell has both `Y_PTY_CLI` and `Y_PTY_CONTROL`, use the executable named in `Y_PTY_CLI`. In PowerShell, run `& $env:Y_PTY_CLI to-all`. In a POSIX shell, run `"$Y_PTY_CLI" to-all`. Use the same executable with `to-all off` to disable. Confirm the result only after the command succeeds. The wrapper selects the one-time approval in recognized Codex command, terminal input, network, permission grant, edit, and MCP prompts. Send project decisions and required clarifications to the user.

Without both control variables, run nothing and continue with the rest of the prompt. A `y codex` terminal applies the command itself when the user submits the prompt, and Codex's background server does not pass the variables to the tool shell. If the setting did not change, tell the user to submit `$y-to-all` or `$y-to-all off` on its own in a `y codex` terminal. A new `y codex` session starts with Y all enabled. For Codex app sessions, use the app's approval controls.

Run `y to-all` outside the PTY only when the user asks to enable direct Windows `y request` approvals in the tray. Use `y` on PATH or the current checkout build at `.\out\YHook.exe`. If the tray is stopped, start it with the same CLI's `start --tray` command and retry once. **Pause Y** turns off direct approvals.
