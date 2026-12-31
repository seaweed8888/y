# Y for Windows 11

Y brings Codex and Claude Code approvals and replies to the bottom-right corner of the screen. The notification-area icon opens a dashboard that groups sessions by working folder.

## Run

Open `out\Y.exe`. To build from source, install [Rust](https://rustup.rs/) with the Windows MSVC toolchain and the Visual Studio C++ build tools with the Windows SDK. Then run this in PowerShell:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\build.ps1 -Test
.\out\Y.exe
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\setup.ps1
```

Setup adds handlers to existing agent configuration folders and backs up files it changes. Use `-Agent Codex` or `-Agent Claude` to connect one agent. In Codex, open `/hooks` and trust the Y entries. Restart existing agent sessions after setup.

## Use

- **Popup.** Allow, deny, or hand a permission request back. When a turn finishes, type a reply to continue that session. New popups leave the active app focused.
- **Workspaces.** Open **Sessions** or click the Y notification-area icon. Filter by working folder and select a session.
- **Repeat Y.** Select a session and choose **Turn on**. Y allows each pending permission request for that session after a two-second grace period. You can arm several sessions independently. While armed, commands may run without further review.
- **Pause Y.** Use the dashboard or tray menu to hand queued requests back and turn every Repeat Y switch off. Closing the dashboard leaves Y running in the tray.
- **Ask.** Run `.\out\YHook.exe ask "Which deployment target?"` for a typed answer from the popup.

Approval and reply messages go to the originating agent hook. Plans and structured questions stay in the agent. Repeat Y and the session list reset on exit. Use `Y_NO_STOP=1` for scripted runs that should skip completion popups. Claude replies use the Claude Code 2.1.163+ protocol. Agents and Y must run under the same Windows account and desktop session.

Use `Y.exe --tray` for a quiet start. The Rust app creates the dashboard and popup on demand, waits on Win32 messages and local named pipes, and arms a timer only while a Repeat Y decision is pending. Run setup with `-Remove` before moving or deleting the checkout.

## Verify

`build.ps1 -Test` runs the Rust tests. Run `tests\windows-smoke.ps1` with an interactive Windows desktop to exercise the release binaries using synthetic agent requests.

Based on [Nudge](https://github.com/ZachDeLong/nudge) by Zach DeLong (MIT).
