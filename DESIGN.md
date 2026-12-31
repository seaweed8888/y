---
name: Y
description: Windows 11 surfaces for reviewing agent requests.
colors:
  canvas-light: "#EEF2F7"
  canvas-dark: "#20242B"
  pane-light: "#F7F9FC"
  pane-dark: "#262B34"
  card-light: "#FFFFFF"
  card-dark: "#2E3440"
  inset-light: "#F0F3F8"
  inset-dark: "#212630"
  line-light: "#D6DEE8"
  line-dark: "#454D5A"
  text-light: "#192435"
  text-dark: "#F0F3F9"
  muted-light: "#505E73"
  muted-dark: "#BCC7DA"
  accent-light: "#005FB8"
  accent-dark: "#8DCAF8"
  accent-text-light: "#FFFFFF"
  accent-text-dark: "#12263A"
  brand-tile-light: "#DCEBFC"
  brand-tile-dark: "#304966"
  brand-ink-light: "#00549F"
  brand-ink-dark: "#C0E0FF"
  focus-light: "#004886"
  focus-dark: "#D1E7FF"
typography:
  heading:
    fontFamily: "Segoe UI Variable Text, Segoe UI"
    fontSize: "26px"
    fontWeight: 600
  request-title:
    fontFamily: "Segoe UI Variable Text, Segoe UI"
    fontSize: "19px"
    fontWeight: 600
  body:
    fontFamily: "Segoe UI Variable Text, Segoe UI"
    fontSize: "14px"
    fontWeight: 400
  secondary:
    fontFamily: "Segoe UI Variable Text, Segoe UI"
    fontSize: "13px"
    fontWeight: 400
  code:
    fontFamily: "Consolas"
    fontSize: "14px"
    fontWeight: 400
rounded:
  control: "5px"
  card: "8px"
spacing:
  action-gap: "8px"
  popup-gutter: "16px"
  dashboard-gutter: "24px"
components:
  button-primary:
    backgroundColor: "{colors.accent-light}"
    textColor: "{colors.accent-text-light}"
    rounded: "{rounded.control}"
    padding: "6px 13px"
  button-secondary:
    backgroundColor: "{colors.card-light}"
    textColor: "{colors.text-light}"
    rounded: "{rounded.control}"
    padding: "6px 13px"
  workspace-selector:
    backgroundColor: "{colors.card-light}"
    textColor: "{colors.text-light}"
  session-row:
    backgroundColor: "{colors.brand-tile-light}"
    textColor: "{colors.text-light}"
    padding: "5px 10px 4px"
---

# Design system for Y

## Overview

Y uses Windows 11 Fluent typography and geometry. The popup and dashboard put the originating session and workspace before the request and its actions.

## Colors

The canvas, pane, card, and inset brushes define the surface order. Blue marks primary actions, session selection, and focus. Win32 theme brushes follow Windows app mode, with system brushes in High Contrast.

## Typography

Use Segoe UI Variable Text for the interface and Consolas for commands and permission payloads. Keep workspaces and status readable below the session title.

## Layout

The dashboard starts with a 938 × 616 DIP client area, limited by the display work area. The workspace rail is 258 DIPs wide. Pause stays in the header. The 400-DIP popup appears without activation in the bottom-right work area of the display where the pointer was when it opened. Long request details scroll in a native read-only field. The tray process creates each window when it first needs it.

## Shapes

Custom button corners are 5 DIPs. The workspace picker and list follow native Win32 geometry. The dashboard icon tile and Repeat Y card use 8 DIPs. DWM supplies outer window corners where supported.

## Components

- Allow and Send reply use the primary button. Deny uses the outlined button. Sessions and Close use quiet buttons.
- The Repeat Y card shows the automatic approval state and count for the selected agent session. For a direct request, the card shows the state of Y all (`$y-to-all`). The popup identifies the active mode, and the tray tooltip shows when Y all is on.
- The workspace filter uses full paths when folder names match. Session rows show the agent, session identifier, folder, and status.
- The popup keeps the current request while it waits for an answer. The header shows session identity and workspace path. Hover reveals the full path when the label is trimmed.

Design references: [Typography in Windows](https://learn.microsoft.com/windows/apps/design/signature-experiences/typography) and [Windows 11 rounded corners](https://learn.microsoft.com/windows/apps/desktop/modernize/ui/apply-rounded-corners).
