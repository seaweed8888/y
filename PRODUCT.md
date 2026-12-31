# Product

<!-- impeccable:product-schema 1 -->

## Platform

Windows 11 desktop

## Users

People running Codex or Claude Code across several working folders while another app is in front.

## Product Purpose

Y brings agent approvals and turn-completion replies to the Windows notification area. The workspace dashboard groups concurrent agent sessions by their working folders.

## Capabilities and Constraints

- Show the originating agent, folder, and request before the user decides.
- Route each decision or reply to the hook that raised it.
- Repeat Y answers successive permission requests for explicitly selected sessions.
- Pause hands pending requests back to their agents and switches Repeat Y off.
- Agent hooks and the desktop app communicate locally.

## Stack

Rust with native Win32 windows and controls. The desktop app waits on window messages and local named pipes, and creates the dashboard and popup only when needed. The hook executable uses Rust's Windows CRT linkage without a separate runtime installation.
