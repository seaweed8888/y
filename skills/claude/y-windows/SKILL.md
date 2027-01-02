---
name: y-windows
description: Run and troubleshoot the standalone Y PTY, Windows tray, and local requests for Claude Code.
---

Use `y` on PATH or the checkout build at `.\out\YHook.exe`.

- Start Claude Code with `y claude`. Y all starts on, and every argument after `claude` goes to Claude Code. For other interactive programs, use `y run -- <program> [args...]`.
- In the wrapped terminal, include `/y-to-all` or `/y-to-all off` in a prompt, with at most one permission command per submission. Each wrapper owns its approval setting. The Bash and PowerShell tools can also run `to-all` or `to-all off` through the executable named in `Y_PTY_CLI`.
- To change Claude Code's permission level, the user submits `/y-manual`, `/y-accept-edits`, `/y-plan`, `/y-auto`, or `/y-bypass-permissions` without other text in the wrapped terminal. Bypass permissions needs a session started with `--allow-dangerously-skip-permissions`. Claude Code offers Don't ask only at launch, with `y claude --permission-mode dontAsk`. `/y-perms` outputs the current level. Levels and Y all are separate settings.
- Use `y start --tray` for local `y request` or `y ask` prompts. Outside a wrapped session, `y to-all` enables automatic approval for direct requests. **Pause Y** turns off direct approvals.
- To review Claude Code's requests and reply from the tray, run `y setup claude`. To undo it, run `y setup claude --remove` with the matching installation. Both back up the settings file, and removal keeps the skills.
