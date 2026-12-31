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
- Enable Repeat Y per session. An armed session's permission requests are allowed after a two-second grace period.
- Pause hands queued requests back to their agents and turns off all Repeat Y switches.
- Keep agent communication local to the current Windows account and desktop session. The session list and Repeat Y settings reset on exit.

## Stack

Rust with native Win32 windows and controls. Y creates the dashboard and popup on demand and waits on Win32 messages and local named pipes. The MSVC builds link the C runtime statically.
