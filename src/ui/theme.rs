#![allow(unsafe_op_in_unsafe_fn)]

use std::{
    cell::RefCell,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::DwmSetWindowAttribute, Gdi::*},
    System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        Controls::*,
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::*,
    },
};

use super::views::*;
use y::pipe::wide;

thread_local! { static THEME: RefCell<Option<Theme>> = const { RefCell::new(None) }; }

#[derive(Clone, Copy)]
enum Role {
    Canvas,
    Pane,
    Card,
    Inset,
    Line,
    Text,
    Muted,
    Accent,
    AccentText,
    Selection,
    Focus,
}

struct Theme {
    colors: [COLORREF; 11],
    brushes: [HBRUSH; 11],
    dark: bool,
}

impl Drop for Theme {
    fn drop(&mut self) {
        for brush in self.brushes {
            unsafe {
                DeleteObject(brush);
            }
        }
    }
}

fn color(rgb: u32) -> COLORREF {
    (rgb & 0xff) << 16 | (rgb & 0xff00) | (rgb >> 16)
}

pub unsafe fn reload() {
    let mut high = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..zeroed()
    };
    SystemParametersInfoW(
        SPI_GETHIGHCONTRAST,
        high.cbSize,
        (&mut high as *mut HIGHCONTRASTW).cast(),
        0,
    );
    let contrast = high.dwFlags & HCF_HIGHCONTRASTON != 0;
    let mut light = 1u32;
    let mut bytes = 4;
    let path = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let value = wide("AppsUseLightTheme");
    RegGetValueW(
        HKEY_CURRENT_USER,
        path.as_ptr(),
        value.as_ptr(),
        RRF_RT_REG_DWORD,
        null_mut(),
        (&mut light as *mut u32).cast(),
        &mut bytes,
    );
    let dark = !contrast && light == 0;
    let colors = if contrast {
        [
            COLOR_WINDOW,
            COLOR_WINDOW,
            COLOR_WINDOW,
            COLOR_WINDOW,
            COLOR_WINDOWTEXT,
            COLOR_WINDOWTEXT,
            COLOR_WINDOWTEXT,
            COLOR_HIGHLIGHT,
            COLOR_HIGHLIGHTTEXT,
            COLOR_WINDOW,
            COLOR_WINDOWTEXT,
        ]
        .map(|index| GetSysColor(index))
    } else if dark {
        [
            0x20242B, 0x262B34, 0x2E3440, 0x212630, 0x454D5A, 0xF0F3F9, 0xBCC7DA, 0x8DCAF8,
            0x12263A, 0x304966, 0xD1E7FF,
        ]
        .map(color)
    } else {
        [
            0xEEF2F7, 0xF7F9FC, 0xFFFFFF, 0xF0F3F8, 0xD6DEE8, 0x192435, 0x505E73, 0x005FB8,
            0xFFFFFF, 0xDCEBFC, 0x004886,
        ]
        .map(color)
    };
    let brushes = colors.map(|value| CreateSolidBrush(value));
    THEME.with(|theme| {
        *theme.borrow_mut() = Some(Theme {
            colors,
            brushes,
            dark,
        })
    });
}

fn get<R>(f: impl FnOnce(&Theme) -> R) -> R {
    THEME.with(|theme| f(theme.borrow().as_ref().expect("theme initialized")))
}

pub unsafe fn window_chrome(hwnd: HWND, popup: bool) {
    let dark = get(|theme| i32::from(theme.dark));
    let corners = if popup { 3i32 } else { 2i32 };
    DwmSetWindowAttribute(hwnd, 20, (&dark as *const i32).cast(), 4);
    DwmSetWindowAttribute(hwnd, 33, (&corners as *const i32).cast(), 4);
}

pub unsafe fn native_control(hwnd: HWND) {
    let theme = if get(|theme| theme.dark) {
        "DarkMode_Explorer"
    } else {
        "Explorer"
    };
    SetWindowTheme(hwnd, wide(theme).as_ptr(), null());
}

pub unsafe fn scale(hwnd: HWND, value: i32) -> i32 {
    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
    (value * dpi + if value >= 0 { 48 } else { -48 }) / 96
}

unsafe fn fill(dc: HDC, left: i32, top: i32, right: i32, bottom: i32, role: Role) {
    let rect = RECT {
        left,
        top,
        right,
        bottom,
    };
    FillRect(dc, &rect, get(|theme| theme.brushes[role as usize]));
}

pub unsafe fn paint(hwnd: HWND, popup: bool) {
    let mut paint = PAINTSTRUCT::default();
    let mut rect = RECT::default();
    let dc = BeginPaint(hwnd, &mut paint);
    GetClientRect(hwnd, &mut rect);
    if popup {
        let footer = rect.bottom - scale(hwnd, 53);
        fill(dc, 0, 0, rect.right, footer, Role::Card);
        fill(dc, 0, footer, rect.right, rect.bottom, Role::Pane);
        fill(dc, 0, footer, rect.right, footer + 1, Role::Line);
        mark(dc, scale(hwnd, 16), scale(hwnd, 14), scale(hwnd, 30));
    } else {
        let rail = scale(hwnd, RAIL);
        let header = scale(hwnd, HEADER);
        fill(dc, 0, 0, rect.right, rect.bottom, Role::Canvas);
        fill(dc, rail, header, rect.right, rect.bottom, Role::Pane);
        fill(dc, rail, header, rail + 1, rect.bottom, Role::Line);
        fill(dc, 0, header, rect.right, header + 1, Role::Line);
        let card = RECT {
            left: rail + scale(hwnd, 24),
            top: header + scale(hwnd, 84),
            right: rect.right - scale(hwnd, 24),
            bottom: header + scale(hwnd, 153),
        };
        if IsWindowVisible(GetDlgItem(hwnd, D_REPEAT)) != 0 {
            shape(dc, card, scale(hwnd, 8), Role::Card, Role::Line);
        }
        mark(dc, scale(hwnd, 24), scale(hwnd, 19), scale(hwnd, 36));
    }
    EndPaint(hwnd, &paint);
}

unsafe fn mark(dc: HDC, x: i32, y: i32, size: i32) {
    let rect = RECT {
        left: x,
        top: y,
        right: x + size,
        bottom: y + size,
    };
    shape(dc, rect, size / 4, Role::Selection, Role::Selection);
    let pen = CreatePen(
        PS_SOLID,
        (size / 13).max(1),
        get(|theme| theme.colors[Role::Focus as usize]),
    );
    let old = SelectObject(dc, pen);
    let points = [
        POINT {
            x: x + size / 4,
            y: y + size / 4,
        },
        POINT {
            x: x + size / 2,
            y: y + size / 2,
        },
        POINT {
            x: x + size * 3 / 4,
            y: y + size / 4,
        },
        POINT {
            x: x + size / 2,
            y: y + size / 2,
        },
        POINT {
            x: x + size / 2,
            y: y + size * 3 / 4,
        },
    ];
    Polyline(dc, points.as_ptr(), points.len() as i32);
    SelectObject(dc, old);
    DeleteObject(pen);
}

unsafe fn shape(dc: HDC, rect: RECT, radius: i32, interior: Role, stroke: Role) {
    let old_brush = SelectObject(dc, get(|theme| theme.brushes[interior as usize]));
    let pen = CreatePen(PS_SOLID, 1, get(|theme| theme.colors[stroke as usize]));
    let old_pen = SelectObject(dc, pen);
    RoundRect(
        dc,
        rect.left,
        rect.top,
        rect.right,
        rect.bottom,
        radius * 2,
        radius * 2,
    );
    SelectObject(dc, old_pen);
    SelectObject(dc, old_brush);
    DeleteObject(pen);
}

pub unsafe fn control_color(popup: bool, message: u32, dc: HDC, control: HWND) -> LRESULT {
    let id = GetDlgCtrlID(control);
    let background = match id {
        D_SETUP | D_BODY | P_BODY => Role::Inset,
        D_REPLY | P_REPLY | D_WORKSPACES => Role::Card,
        D_LIST | D_RAIL | D_SUMMARY | D_MARK => Role::Canvas,
        D_REPEAT_LABEL | D_REPEAT_STATUS => Role::Card,
        _ if popup => Role::Card,
        _ if message == WM_CTLCOLORLISTBOX => Role::Card,
        _ => Role::Pane,
    };
    let foreground = match id {
        D_SUMMARY | D_PATH | D_REPEAT_STATUS | D_COUNT | D_NOTE | D_HINT | D_NO_REQUEST
        | P_SCOPE | P_QUEUE | P_REPEAT => Role::Muted,
        _ => Role::Text,
    };
    get(|theme| {
        SetTextColor(dc, theme.colors[foreground as usize]);
        SetBkColor(dc, theme.colors[background as usize]);
        if message == WM_CTLCOLORSTATIC {
            SetBkMode(dc, TRANSPARENT as i32);
        }
        theme.brushes[background as usize] as LRESULT
    })
}

pub unsafe fn draw(parent: HWND, item: &DRAWITEMSTRUCT) -> bool {
    if item.CtlType == ODT_LISTBOX {
        let inset = scale(parent, 10);
        let selected = item.itemState as u32 & ODS_SELECTED != 0;
        let back = if selected {
            Role::Selection
        } else if item.CtlID as i32 == D_LIST {
            Role::Canvas
        } else {
            Role::Pane
        };
        let rect = item.rcItem;
        FillRect(item.hDC, &rect, get(|theme| theme.brushes[back as usize]));
        if item.itemID != u32::MAX {
            let value = list_text(item.hwndItem, item.itemID as usize);
            let mut parts = value.splitn(2, '\n');
            let head = parts.next().unwrap_or("");
            let sub = parts.next();
            let first = RECT {
                left: rect.left + inset,
                right: rect.right - inset,
                top: rect.top + if sub.is_some() { scale(parent, 5) } else { 0 },
                bottom: if sub.is_some() {
                    rect.top + scale(parent, 23)
                } else {
                    rect.bottom
                },
            };
            label(item, head, first, Role::Text, DT_LEFT | DT_VCENTER);
            if let Some(sub) = sub {
                label(
                    item,
                    sub,
                    RECT {
                        top: first.bottom,
                        bottom: rect.bottom - scale(parent, 4),
                        ..first
                    },
                    Role::Muted,
                    DT_LEFT | DT_VCENTER,
                );
            }
        }
        if item.itemState as u32 & ODS_FOCUS != 0 {
            DrawFocusRect(item.hDC, &rect);
        }
        return true;
    }
    if item.CtlType != ODT_BUTTON {
        return false;
    }
    let id = item.CtlID as i32;
    let primary = matches!(id, D_YES | P_YES);
    let quiet = matches!(id, P_OPEN | P_CLOSE);
    let pressed = item.itemState as u32 & ODS_SELECTED != 0;
    let disabled = item.itemState as u32 & ODS_DISABLED != 0;
    let underlay = if id == P_CLOSE {
        Role::Card
    } else if id == D_PAUSE {
        Role::Canvas
    } else {
        Role::Pane
    };
    FillRect(
        item.hDC,
        &item.rcItem,
        get(|theme| theme.brushes[underlay as usize]),
    );
    let (background, line, foreground) = if disabled {
        (Role::Inset, Role::Line, Role::Muted)
    } else if primary {
        (
            if pressed { Role::Focus } else { Role::Accent },
            Role::Accent,
            Role::AccentText,
        )
    } else if quiet && !pressed {
        (underlay, underlay, Role::Text)
    } else {
        (
            if pressed { Role::Selection } else { Role::Card },
            Role::Line,
            Role::Text,
        )
    };
    shape(item.hDC, item.rcItem, scale(parent, 5), background, line);
    if id == P_CLOSE {
        let rect = item.rcItem;
        let x = (rect.left + rect.right) / 2;
        let y = (rect.top + rect.bottom) / 2;
        let side = scale(parent, 4);
        let pen = CreatePen(
            PS_SOLID,
            scale(parent, 1).max(1),
            get(|theme| theme.colors[Role::Muted as usize]),
        );
        let old = SelectObject(item.hDC, pen);
        MoveToEx(item.hDC, x - side, y - side, null_mut());
        LineTo(item.hDC, x + side + 1, y + side + 1);
        MoveToEx(item.hDC, x + side, y - side, null_mut());
        LineTo(item.hDC, x - side - 1, y + side + 1);
        SelectObject(item.hDC, old);
        DeleteObject(pen);
    } else {
        label(
            item,
            &text(item.hwndItem),
            item.rcItem,
            foreground,
            DT_CENTER | DT_VCENTER,
        );
    }
    if item.itemState as u32 & ODS_FOCUS != 0 {
        let mut rect = item.rcItem;
        InflateRect(&mut rect, -3, -3);
        DrawFocusRect(item.hDC, &rect);
    }
    true
}

unsafe fn label(item: &DRAWITEMSTRUCT, text: &str, mut rect: RECT, role: Role, format: u32) {
    let font = SendMessageW(item.hwndItem, WM_GETFONT, 0, 0) as HFONT;
    let old = if font.is_null() {
        null_mut()
    } else {
        SelectObject(item.hDC, font)
    };
    SetTextColor(item.hDC, get(|theme| theme.colors[role as usize]));
    SetBkMode(item.hDC, TRANSPARENT as i32);
    DrawTextW(
        item.hDC,
        wide(text).as_ptr(),
        -1,
        &mut rect,
        format | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
    );
    if !old.is_null() {
        SelectObject(item.hDC, old);
    }
}
