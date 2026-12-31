---
name: y-to-all
description: Turn Y all on or off for a standalone PTY session or enable direct local approvals on Windows.
---

When the user invokes `$y-to-all`, run Y's native CLI. Use `to-all` to enable it or `to-all off` if the user asks to turn it off.

While Y all is enabled, proceed with every in-scope action that the active permissions allow. Ask the user only for clarification needed to complete their request. Use the tool's approval flow when the host requires authorization.

When the tool shell has both `Y_PTY_CLI` and `Y_PTY_CONTROL`, use the executable named in `Y_PTY_CLI`. In PowerShell, run `& $env:Y_PTY_CLI to-all`. In a POSIX shell, run `"$Y_PTY_CLI" to-all`. Use the same executable with `to-all off` to disable. Confirm the result only after the command succeeds. The wrapper selects the one-time approval in recognized Codex command, terminal input, network, permission grant, edit, and MCP prompts. Send clarification questions to the user.

A tool shell can lack `Y_PTY_CLI` or `Y_PTY_CONTROL` even when Codex was launched by Y. If the session is known to be wrapped but either variable is missing, explain that this tool shell cannot change the wrapper's approval setting. Start Codex with `y codex`, or resume with `y codex resume`. Both start with Y all enabled.

Outside a Y PTY, `y to-all` on Windows automatically allows direct `y request` prompts in the tray app. The host controls approval prompts for its own tools in this mode. Use `y` on PATH or the current checkout build at `.\out\YHook.exe`. If the tray is stopped, start it with the same CLI's `start --tray` command and retry once. **Pause Y** turns off direct approvals.
