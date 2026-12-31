---
name: y-windows
description: Set up, remove, or troubleshoot Y's Windows 11 tray app and Codex permission hooks, including per-session Repeat Y.
---

Use this skill for requests about the Y tray app. Y receives local Codex hook events and presents permission requests and replies in a Windows popup.

If the Y CLI is on PATH, run `y setup codex` when the user asks to connect Y. It registers the Codex hooks, installs this skill if missing, and starts the tray app. Run `y setup codex --remove` when the user asks to disconnect it.

Otherwise, locate `setup.ps1` and `out/Y.exe`. In a downloaded bundle, they are next to this skill file and in its `out` directory. In the source repository, they are at the repo root and its `out` directory.

- To connect Y when the user requests setup, run `setup.ps1 -Agent Codex` from that directory and launch `out/Y.exe`. If the binaries are missing, use the packaged build or build the source checkout with `build.ps1`.
- Have the user open `/hooks` and trust the Y entries, then restart any Codex sessions that were open during setup. Each session must emit local hook events under the same Windows account and desktop session as Y.
- The user enables **Repeat Y** per session from the dashboard. It allows supported permission requests after a two-second grace period. **Pause Y** returns pending requests to their agents and clears all Repeat Y switches.
- For troubleshooting, check whether Y is running, whether the Codex hooks are installed and trusted, and whether the session appears in the dashboard. This skill provides setup guidance. The desktop app answers the hook events.
- To disconnect Y at the user's request, run `setup.ps1 -Agent Codex -Remove` before the bundle is moved or deleted.
