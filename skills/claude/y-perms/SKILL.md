---
name: y-perms
description: Output the current Claude Code permission level and nothing else.
disable-model-invocation: true
---

In a `y claude` terminal, Y adds the current level to this command when the user submits it. Reply with that level exactly as written and nothing else, and do not run any tools.

If no level follows, tell the user to submit `/y-perms` without other text in a `y claude` session. The status line below the prompt also shows the level.

Level: $ARGUMENTS
