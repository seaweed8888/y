---
name: y-bypass-permissions
description: Switch Claude Code to the Bypass permissions permission level. The user submits it in a Y terminal.
disable-model-invocation: true
---

The Y wrapper handles `/y-bypass-permissions` in the terminal and selects Bypass permissions in Claude Code. You are reading this because that did not happen, so the level has not changed.

Do not change permissions yourself. Tell the user to submit `/y-bypass-permissions` without other text in a `y claude` session, or to press Shift+Tab until the status line shows `bypass permissions on`. Claude Code offers this level only in a session started with `--allow-dangerously-skip-permissions`.
