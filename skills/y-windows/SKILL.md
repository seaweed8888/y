---
name: y-windows
description: Run and troubleshoot the standalone Y PTY, Windows tray, and local requests.
---

Use `y` on PATH or the checkout build at `.\out\YHook.exe`.

- Start Codex with `y codex`. Y all starts on. Codex uses its background server if one is running, or a private server with `y codex --no-daemon`. For other interactive programs, use `y run -- <program> [args...]`.
- In the wrapped Codex terminal, include `$y-to-all` or `$y-to-all off` in a prompt, with at most one permission command per submission. Each wrapper owns its approval setting. A tool shell with the wrapper controls can also run `to-all` or `to-all off` through `$env:Y_PTY_CLI`.
- To change Codex's permission level, the user submits `$y-ask-for-approval`, `$y-approve-for-me`, `$y-full-access`, or `$y-read-only` without other text in the wrapped terminal. `$y-perms` outputs the current level. Levels and Y all are separate settings.
- Use `y start --tray` for local `y request` or `y ask` prompts. Outside a wrapped session, `y to-all` enables automatic approval for direct requests. **Pause Y** turns off direct approvals.
- If the user asks to undo an older Codex hook setup, run `y setup codex --remove` with the matching installation. The command backs up the hook configuration and keeps the skills.
