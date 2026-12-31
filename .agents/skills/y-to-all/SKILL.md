---
name: y-to-all
description: Turn Y all on or off for a standalone PTY session or enable direct local approvals on Windows.
---

When the user invokes `$y-to-all`, run Y's native CLI. Use `to-all` to enable it or `to-all off` if the user asks to turn it off.

While Y all is enabled, proceed with every in-scope action that the active permissions allow. Handle routine implementation choices. Ask the user for product direction, preferences that affect the result, or information needed to proceed. Use the tool's approval flow when the host requires authorization.

When the tool shell has both `Y_PTY_CLI` and `Y_PTY_CONTROL`, use the executable named in `Y_PTY_CLI`. In PowerShell, run `& $env:Y_PTY_CLI to-all`. In a POSIX shell, run `"$Y_PTY_CLI" to-all`. Use the same executable with `to-all off` to disable. Confirm the result only after the command succeeds. The wrapper selects the one-time approval in recognized Codex command, terminal input, network, permission grant, edit, and MCP prompts. Send project decisions and required clarifications to the user.

In a `y codex` terminal, the wrapper handles standalone `$y-to-all` and `$y-to-all off` directly, even when a tool shell lacks the control variables. Confirm that Y all is on for the wrapped session only after its CLI acknowledges it. If a wrapped session lacks the control variables, use the standalone command in that terminal. A tray confirmation applies to direct Y requests. `y codex` and `y codex resume` both start with Y all off.

Outside a Y PTY, `y to-all` on Windows automatically allows direct `y request` prompts in the tray app. The host controls approval prompts for its own tools in this mode. Use `y` on PATH or the current checkout build at `.\out\YHook.exe`. If the tray is stopped, start it with the same CLI's `start --tray` command and retry once. **Pause Y** turns off direct approvals.
