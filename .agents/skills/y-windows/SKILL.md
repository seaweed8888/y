---
name: y-windows
description: Run and troubleshoot the standalone Y PTY, Windows tray, and local requests.
---

Use `y` on PATH or the checkout build at `.\out\YHook.exe`.

- Start Codex with `y codex`. Y all starts enabled. Start another interactive program with `y run -- <program> [args...]` and invoke `$y-to-all` to enable automatic approvals.
- Invoke `$y-to-all` inside a wrapped session to enable it. Use the executable in `$env:Y_PTY_CLI` with `to-all off` to disable it. Each wrapper owns its approval setting.
- Use `y start --tray` for local `y request` or `y ask` prompts. Outside a wrapped session, `y to-all` enables automatic approval for direct requests. **Pause Y** turns off direct approvals.
- If the user asks to undo an older Codex hook setup, run `y setup codex --remove` with the matching installation. The command backs up the hook configuration and keeps the skills.
