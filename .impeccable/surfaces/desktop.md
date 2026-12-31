# Windows desktop

Mode: Operate

## Direction contract

**Thesis**  
Show which session owns each request before the user acts.

**Own-world**  
Windows 11 Fluent typography, solid system-theme surfaces, and blue primary actions. See [DESIGN.md](../../DESIGN.md) for the visual tokens and layout.

**Story**  
Review a request above the taskbar, or open Sessions to switch workspaces and see pending requests. Y all (`$y-to-all`) automatically chooses **Allow** on direct Y requests after one second. Repeat Y does the same for a selected agent session. Pause is available from both the dashboard and notification area.

**First viewport**  
The dashboard pairs a workspace and session rail with a detail pane. The popup presents the session and workspace, then the request and its actions. Arrival leaves the active app focused.

**Form**  
seed: none (pinned). Native Windows 11 controls and a bottom-right popup.

**Finish**  
Verify bottom-right placement, workspace attribution, queued requests, and replies using the Windows smoke test. Check the rendered surfaces against the design tokens when changing the layout.
