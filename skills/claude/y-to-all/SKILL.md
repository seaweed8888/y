---
name: y-to-all
description: Turn Y all on or off for a wrapped Claude Code session or enable direct local approvals on Windows.
argument-hint: "[off]"
disable-model-invocation: true
---

A `y claude` terminal applies `/y-to-all` and `/y-to-all off` when the user presses Enter. On their own they never reach you. You are reading this because the prompt had other text or came from somewhere else, such as Remote Control or a session without Y.

Report an error if the prompt includes more than one Y permission command, including repeated commands. Tell the user to submit each command separately and leave the current setting in place.

Otherwise, apply the setting when the tool shell has both `Y_PTY_CLI` and `Y_PTY_CONTROL`. Applying it again is harmless. In Bash, run `"$Y_PTY_CLI" to-all`. In PowerShell, run `& $env:Y_PTY_CLI to-all`. Use the same executable with `to-all off` when `off` follows the command. Confirm the result only after the command succeeds, then continue with the rest of the prompt.

Without both variables, run nothing and continue with the rest of the prompt. Tell the user that Y all works in a session started with `y claude`, which turns it on from the start. In the Claude Code app, use its own approval controls.

While Y all is on, the wrapper selects the one-time approval in recognized Claude Code command, file, fetch, search, and MCP prompts. Proceed with every in-scope action that the active permission level allows. Send plans, project decisions, and required clarifications to the user.

Run `y to-all` outside the wrapper only when the user asks to enable direct Windows `y request` approvals in the tray. Use `y` on PATH or the current checkout build at `.\out\YHook.exe`. If the tray is stopped, start it with the same CLI's `start --tray` command and retry once. **Pause Y** turns off direct approvals.

Arguments: $ARGUMENTS
