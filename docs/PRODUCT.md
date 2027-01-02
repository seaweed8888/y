# Product

<!-- impeccable:product-schema 1 -->

## Platform

Windows 11 desktop

## Users

People running Codex or Claude Code across multiple working folders while another app is in front.

## Product Purpose

Y brings agent approvals and turn-completion replies to a bottom-right popup. The dashboard groups sessions by working folder and shows which requests are waiting.

## Capabilities and Constraints

- Show the originating session, workspace, and request before the user decides.
- Route each decision or reply back to the agent hook that requested it.
- **Y all** allows recognized one-time approvals in the wrapped terminal. It starts on in `y codex` and `y claude` and off in `y run`. Inside Codex, use `$y-to-all off` to turn it off and `$y-to-all` to turn it on. Inside Claude Code, use `/y-to-all off` and `/y-to-all`. Outside the PTY, it allows direct Windows `y request` prompts after one second.
- **Codex permission levels** (`$y-ask-for-approval`, `$y-approve-for-me`, `$y-full-access`, `$y-read-only`) switch Codex's own level from the wrapped terminal, and `$y-perms` prints the current one.
- **Claude Code permission levels** (`/y-manual`, `/y-accept-edits`, `/y-plan`, `/y-auto`, `/y-bypass-permissions`) switch Claude Code's own level from the wrapped terminal, and `/y-perms` prints the current one. Claude Code offers Don't ask only at launch, so `/y-dont-ask` explains how to continue at that level.
- Each agent has its own commands, because their levels differ. Levels and Y all are separate. An agent cannot use Y to raise its own access.
- **Repeat Y** answers supported permission requests for a selected agent session after one second. The agent retains control of its permission settings and sandbox.
- Pause returns queued requests to their callers and turns off Y all and every Repeat Y switch.
- Keep agent communication local to the current Windows account and desktop session. The session list and automatic approval settings reset on exit.

## Stack

Rust with native Win32 windows and controls. Y creates the dashboard and popup on demand and waits on Win32 messages and local named pipes. `build.ps1` links the C runtime statically for the release files. Cargo installs use the Visual C++ runtime on the machine.
