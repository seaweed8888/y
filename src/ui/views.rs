#![allow(unsafe_op_in_unsafe_fn)]

use std::{
    mem::zeroed,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{
        LibraryLoader::GetModuleHandleW,
        SystemServices::{SS_ENDELLIPSIS, SS_LEFT, SS_NOPREFIX, SS_NOTIFY, SS_RIGHT},
    },
    UI::{
        Controls::{
            EM_SETCUEBANNER, EM_SETLIMITTEXT, EM_SETMARGINS, TOOLTIPS_CLASSW, TTF_IDISHWND,
            TTF_SUBCLASS, TTM_ADDTOOLW, TTM_SETMAXTIPWIDTH, TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP,
            TTS_NOPREFIX, TTTOOLINFOW,
        },
        HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
        WindowsAndMessaging::*,
    },
};
use y::pipe::wide;

use super::theme::{native_control, scale, window_chrome};

pub const RAIL: i32 = 258;
pub const HEADER: i32 = 72;

pub const D_MARK: i32 = 101;
pub const D_SUMMARY: i32 = 102;
pub const D_PAUSE: i32 = 103;
pub const D_RAIL: i32 = 104;
pub const D_WORKSPACES: i32 = 105;
pub const D_LIST: i32 = 106;
pub const D_TITLE: i32 = 107;
pub const D_PATH: i32 = 108;
pub const D_REPEAT: i32 = 109;
pub const D_REPEAT_LABEL: i32 = 110;
pub const D_REPEAT_STATUS: i32 = 111;
pub const D_REQUEST_LABEL: i32 = 112;
pub const D_COUNT: i32 = 113;
pub const D_REQUESTS: i32 = 114;
pub const D_NOTE: i32 = 115;
pub const D_BODY: i32 = 116;
pub const D_REPLY: i32 = 117;
pub const D_DEFER: i32 = 118;
pub const D_NO: i32 = 119;
pub const D_YES: i32 = 120;
pub const D_SETUP: i32 = 121;
pub const D_COPY: i32 = 122;
pub const D_HINT: i32 = 123;
pub const D_NO_REQUEST: i32 = 124;
pub const P_SOURCE: i32 = 201;
pub const P_SCOPE: i32 = 202;
pub const P_TITLE: i32 = 203;
pub const P_BODY: i32 = 204;
pub const P_REPLY: i32 = 205;
pub const P_REPEAT: i32 = 206;
pub const P_OPEN: i32 = 207;
pub const P_CLOSE: i32 = 208;
pub const P_NO: i32 = 209;
pub const P_YES: i32 = 210;
pub const P_QUEUE: i32 = 211;

const BUTTON: u32 = WS_TABSTOP | BS_PUSHBUTTON as u32;
const LABEL: u32 = SS_LEFT | SS_NOPREFIX | SS_ENDELLIPSIS;
const MULTILINE_LABEL: u32 = SS_LEFT | SS_NOPREFIX;
const BOX: u32 = WS_TABSTOP
    | WS_BORDER
    | ES_MULTILINE as u32
    | ES_AUTOVSCROLL as u32
    | ES_READONLY as u32
    | WS_VSCROLL;
const ENTRY: u32 = WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32;
const LIST: u32 = WS_TABSTOP
    | WS_VSCROLL
    | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS) as u32;

pub struct View {
    pub window: HWND,
    popup: bool,
    fonts: [HFONT; 5],
    dpi: u32,
    tooltip: HWND,
    path: Vec<u16>,
}

impl Drop for View {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(self.window) != 0 {
                DestroyWindow(self.window);
            }
            for font in self.fonts {
                if !font.is_null() {
                    DeleteObject(font);
                }
            }
        }
    }
}

impl View {
    pub unsafe fn new(popup: bool, icon: HICON) -> Option<Self> {
        let (style, ex) = if popup {
            (
                WS_POPUP | WS_CLIPCHILDREN,
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_CONTROLPARENT,
            )
        } else {
            (WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, WS_EX_CONTROLPARENT)
        };
        let class = wide("Y.Native.Window");
        let title = wide(if popup { "Y request" } else { "Y" });
        let window = CreateWindowExW(
            ex,
            class.as_ptr(),
            title.as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            380,
            250,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            popup.then_some(1usize as *const _).unwrap_or(null()),
        );
        if window.is_null() {
            return None;
        }
        window_chrome(window, popup);
        if !icon.is_null() {
            SendMessageW(window, WM_SETICON, ICON_BIG as usize, icon as LPARAM);
            SendMessageW(window, WM_SETICON, ICON_SMALL as usize, icon as LPARAM);
        }
        let mut view = Self {
            window,
            popup,
            fonts: [null_mut(); 5],
            dpi: 0,
            tooltip: null_mut(),
            path: Vec::new(),
        };
        let fields: &[(i32, &str, &str, u32)] = if popup {
            &[
                (P_SOURCE, "Static", "", LABEL),
                (P_SCOPE, "Static", "", LABEL | SS_NOTIFY),
                (P_TITLE, "Static", "", LABEL),
                (P_QUEUE, "Static", "", LABEL),
                (P_BODY, "Edit", "", BOX),
                (P_REPLY, "Edit", "", ENTRY),
                (P_REPEAT, "Static", "", LABEL),
                (P_OPEN, "Button", "Sessions", BUTTON),
                (P_CLOSE, "Button", "Hand back to agent", BUTTON),
                (P_NO, "Button", "Deny", BUTTON),
                (P_YES, "Button", "Allow", BUTTON),
            ]
        } else {
            &[
                (D_MARK, "Static", "Y", LABEL),
                (D_SUMMARY, "Static", "", LABEL),
                (D_PAUSE, "Button", "Pause Y", BUTTON),
                (D_RAIL, "Static", "Workspaces", LABEL),
                (
                    D_WORKSPACES,
                    "ComboBox",
                    "",
                    WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
                ),
                (D_LIST, "ListBox", "", LIST),
                (D_TITLE, "Static", "Agent sessions", LABEL),
                (D_PATH, "Static", "", LABEL | SS_NOTIFY),
                (D_REPEAT_LABEL, "Static", "Repeat Y", LABEL),
                (D_REPEAT_STATUS, "Static", "", MULTILINE_LABEL),
                (D_REPEAT, "Button", "Turn on", BUTTON),
                (D_REQUEST_LABEL, "Static", "Requests", LABEL),
                (D_COUNT, "Static", "", LABEL | SS_RIGHT),
                (D_REQUESTS, "ListBox", "", LIST),
                (D_NOTE, "Static", "", LABEL),
                (D_BODY, "Edit", "", BOX),
                (D_REPLY, "Edit", "", ENTRY),
                (D_DEFER, "Button", "Hand back", BUTTON),
                (D_NO, "Button", "Deny", BUTTON),
                (D_YES, "Button", "Allow", BUTTON),
                (D_SETUP, "Edit", "", BOX & !WS_VSCROLL),
                (D_COPY, "Button", "Copy setup command", BUTTON),
                (D_HINT, "Static", "", MULTILINE_LABEL),
                (
                    D_NO_REQUEST,
                    "Static",
                    "This session has no requests waiting.",
                    LABEL,
                ),
            ]
        };
        for &(id, class, value, style) in fields {
            let child = CreateWindowExW(
                0,
                wide(class).as_ptr(),
                wide(value).as_ptr(),
                WS_CHILD | style,
                0,
                0,
                1,
                1,
                window,
                id as HMENU,
                GetModuleHandleW(null()),
                null(),
            );
            if child.is_null() {
                return None;
            }
            if class == "Button" {
                super::style_button(child, id);
            }
            if matches!(
                id,
                D_WORKSPACES | D_BODY | D_REPLY | D_SETUP | P_BODY | P_REPLY
            ) {
                native_control(child);
            }
            if matches!(id, D_BODY | D_REPLY | P_BODY | P_REPLY | D_SETUP) {
                SendMessageW(child, EM_SETMARGINS, 3, (8 << 16) | 8);
            }
            if matches!(id, D_REPLY | P_REPLY) {
                SendMessageW(child, EM_SETLIMITTEXT, 4000, 0);
                SendMessageW(
                    child,
                    EM_SETCUEBANNER,
                    1,
                    wide("Reply to agent").as_ptr() as LPARAM,
                );
            }
        }
        view.update_fonts();
        if !popup {
            let mut work: RECT = zeroed();
            SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0);
            let dpi = GetDpiForWindow(window);
            let mut rc = RECT {
                left: 0,
                top: 0,
                right: scale(window, 938),
                bottom: scale(window, 616),
            };
            AdjustWindowRectExForDpi(&mut rc, style, 0, ex, dpi);
            let width = (rc.right - rc.left).min(work.right - work.left);
            let height = (rc.bottom - rc.top).min(work.bottom - work.top);
            SetWindowPos(
                window,
                null_mut(),
                work.left + (work.right - work.left - width) / 2,
                work.top + (work.bottom - work.top - height) / 2,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        Some(view)
    }

    pub unsafe fn widget(&self, id: i32) -> HWND {
        GetDlgItem(self.window, id)
    }

    pub unsafe fn enable(&self, id: i32, enabled: bool) {
        let widget = self.widget(id);
        windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(widget, i32::from(enabled));
    }

    pub unsafe fn show(&self, id: i32, visible: bool) {
        let widget = self.widget(id);
        let shown = GetWindowLongPtrW(widget, GWL_STYLE) as u32 & WS_VISIBLE != 0;
        if shown != visible {
            ShowWindow(widget, if visible { SW_SHOWNA } else { SW_HIDE });
        }
    }

    pub unsafe fn set(&self, id: i32, value: &str) {
        let widget = self.widget(id);
        if text(widget) != value {
            SetWindowTextW(widget, wide(value).as_ptr());
        }
    }

    pub unsafe fn string(&self, id: i32) -> String {
        text(self.widget(id))
    }

    pub unsafe fn workspace_path(&mut self, id: i32, path: &str) {
        let mut encoded = wide(path);
        if self.path == encoded {
            return;
        }
        self.set(id, path);
        let first = self.tooltip.is_null();
        if first {
            self.tooltip = CreateWindowExW(
                WS_EX_TOPMOST,
                TOOLTIPS_CLASSW,
                null(),
                WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                self.window,
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if self.tooltip.is_null() {
                return;
            }
            SendMessageW(
                self.tooltip,
                TTM_SETMAXTIPWIDTH,
                0,
                scale(self.window, 540) as LPARAM,
            );
        }
        let tool = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_IDISHWND | TTF_SUBCLASS,
            hwnd: self.window,
            uId: self.widget(id) as usize,
            lpszText: encoded.as_mut_ptr(),
            ..zeroed()
        };
        SendMessageW(
            self.tooltip,
            if first {
                TTM_ADDTOOLW
            } else {
                TTM_UPDATETIPTEXTW
            },
            0,
            (&tool as *const TTTOOLINFOW) as LPARAM,
        );
        self.path = encoded;
    }

    pub unsafe fn geometry(&self, id: i32, x: i32, y: i32, width: i32, height: i32) {
        let px = |value| scale(self.window, value);
        self.place_px(id, px(x), px(y), px(width), px(height));
    }

    unsafe fn place_px(&self, id: i32, x: i32, y: i32, width: i32, height: i32) {
        SetWindowPos(
            self.widget(id),
            null_mut(),
            x,
            y,
            width.max(0),
            height.max(0),
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }

    pub unsafe fn update_fonts(&mut self) {
        let dpi = GetDpiForWindow(self.window).max(96);
        if dpi == self.dpi {
            return;
        }
        self.dpi = dpi;
        let ui = wide("Segoe UI Variable Text");
        let code = wide("Consolas");
        let old = self.fonts;

        self.fonts = [
            (14, 400, &ui),
            (13, 400, &ui),
            (26, 600, &ui),
            (19, 600, &ui),
            (14, 400, &code),
        ]
        .map(|(size, weight, family)| {
            CreateFontW(
                -scale(self.window, size),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                DEFAULT_PITCH as u32,
                family.as_ptr(),
            )
        });
        let range = if self.popup {
            P_SOURCE..=P_QUEUE
        } else {
            D_MARK..=D_NO_REQUEST
        };
        for id in range {
            let index = match id {
                D_SUMMARY | D_PATH | D_REPEAT_STATUS | D_COUNT | D_NOTE | D_HINT | D_NO_REQUEST
                | P_SCOPE | P_REPEAT | P_QUEUE => 1,
                D_MARK | D_TITLE => 2,
                P_TITLE => 3,
                D_SETUP => 4,
                _ => 0,
            };
            SendMessageW(self.widget(id), WM_SETFONT, self.fonts[index] as WPARAM, 1);
        }
        if !self.popup {
            SendMessageW(
                self.widget(D_LIST),
                LB_SETITEMHEIGHT,
                0,
                scale(self.window, 44) as LPARAM,
            );
            SendMessageW(
                self.widget(D_REQUESTS),
                LB_SETITEMHEIGHT,
                0,
                scale(self.window, 26) as LPARAM,
            );
            SendMessageW(
                self.widget(D_WORKSPACES),
                CB_SETITEMHEIGHT,
                usize::MAX,
                scale(self.window, 26) as LPARAM,
            );
        }
        for font in old {
            if !font.is_null() {
                DeleteObject(font);
            }
        }
    }

    pub unsafe fn body(&self, id: i32, value: &str, code: bool) {
        let widget = self.widget(id);
        SendMessageW(
            widget,
            WM_SETFONT,
            self.fonts[if code { 4 } else { 0 }] as WPARAM,
            1,
        );
        let normalized = value.replace("\r\n", "\n").replace('\n', "\r\n");
        SetWindowTextW(widget, wide(normalized).as_ptr());
    }

    pub unsafe fn theme_changed(&self) {
        window_chrome(self.window, self.popup);
        let ids: &[i32] = if self.popup {
            &[P_BODY, P_REPLY]
        } else {
            &[D_WORKSPACES, D_BODY, D_REPLY, D_SETUP]
        };
        for &id in ids {
            native_control(self.widget(id));
        }
        RedrawWindow(
            self.window,
            null(),
            null_mut(),
            RDW_INVALIDATE | RDW_ALLCHILDREN,
        );
    }

    pub unsafe fn dashboard_layout(
        &self,
        has_session: bool,
        has_request: bool,
        multiple: bool,
        reply: bool,
    ) {
        let window = self.window;
        let mut rect = RECT::default();
        GetClientRect(window, &mut rect);
        let dpi = GetDpiForWindow(window).max(96) as i32;
        let width = rect.right * 96 / dpi;
        let height = rect.bottom * 96 / dpi;
        let right = RAIL + 24;
        let span = width - right - 24;
        self.geometry(D_MARK, 70, 12, width - 225, 32);
        self.geometry(D_SUMMARY, 70, 43, width - 225, 20);
        self.geometry(D_PAUSE, width - 133, 22, 109, 32);
        self.geometry(D_RAIL, 20, HEADER + 20, RAIL - 40, 20);
        self.geometry(D_WORKSPACES, 20, HEADER + 47, RAIL - 40, 258);
        self.geometry(D_LIST, 15, HEADER + 88, RAIL - 30, height - HEADER - 103);
        self.geometry(D_TITLE, right, HEADER + 19, span, 34);
        self.geometry(D_PATH, right, HEADER + 55, span, 20);
        self.geometry(D_REPEAT_LABEL, right + 13, HEADER + 94, span - 122, 21);
        self.geometry(D_REPEAT_STATUS, right + 13, HEADER + 116, span - 122, 33);
        self.geometry(D_REPEAT, width - 120, HEADER + 100, 82, 33);
        self.geometry(D_REQUEST_LABEL, right, HEADER + 171, span - 105, 20);
        self.geometry(D_COUNT, width - 120, HEADER + 171, 96, 20);
        self.geometry(D_REQUESTS, right, HEADER + 197, span, 58);
        self.geometry(D_NO_REQUEST, right, HEADER + 201, span, 20);
        let note_top = HEADER + if multiple { 263 } else { 198 };
        self.geometry(D_NOTE, right, note_top, span, 22);
        let body_top = note_top + 25;
        let bottom = height - if reply { 102 } else { 64 };
        self.geometry(
            D_BODY,
            right,
            body_top,
            span,
            (bottom - body_top).clamp(35, 200),
        );
        self.geometry(D_REPLY, right, height - 96, span, 31);
        self.geometry(D_YES, width - 114, height - 51, 90, 32);
        self.geometry(D_NO, width - 199, height - 51, 77, 32);
        self.geometry(
            D_DEFER,
            width - if reply { 215 } else { 300 },
            height - 51,
            92,
            32,
        );
        self.geometry(
            D_HINT,
            right,
            HEADER + 70,
            span.min(405),
            if has_session { 0 } else { 50 },
        );
        self.geometry(D_SETUP, right, HEADER + 129, span.min(435), 65);
        self.geometry(D_COPY, right, HEADER + 206, 174, 32);
        for id in [
            D_MARK,
            D_SUMMARY,
            D_PAUSE,
            D_RAIL,
            D_WORKSPACES,
            D_LIST,
            D_TITLE,
        ] {
            self.show(id, true);
        }
        for id in [
            D_PATH,
            D_REPEAT,
            D_REPEAT_LABEL,
            D_REPEAT_STATUS,
            D_REQUEST_LABEL,
            D_COUNT,
        ] {
            self.show(id, has_session);
        }
        for id in [D_BODY, D_NOTE, D_YES, D_DEFER] {
            self.show(id, has_request);
        }
        self.show(D_NO, has_request && !reply);
        self.show(D_REPLY, has_request && reply);
        self.show(D_REQUESTS, multiple);
        self.show(D_NO_REQUEST, has_session && !has_request);
        for id in [D_SETUP, D_COPY, D_HINT] {
            self.show(id, !has_session);
        }
        InvalidateRect(window, null(), 0);
    }

    pub unsafe fn popup_layout(&self, reply: bool, repeat: bool, lines: usize) -> i32 {
        let body = (lines as i32 * 19 + 15).clamp(35, 115);
        self.geometry(P_CLOSE, 357, 12, 30, 28);
        self.geometry(P_QUEUE, 320, 16, 35, 22);
        self.geometry(P_SOURCE, 55, 12, 261, 21);
        self.geometry(P_SCOPE, 55, 32, 324, 22);
        self.geometry(P_TITLE, 16, 62, 368, 26);
        self.geometry(P_BODY, 16, 98, 368, body);
        self.geometry(P_REPLY, 16, 107 + body, 368, 32);
        self.geometry(P_REPEAT, 16, 108 + body, 368, 19);
        let footer = 114
            + body
            + if reply {
                39
            } else if repeat {
                24
            } else {
                0
            };
        self.geometry(P_OPEN, 12, footer + 10, 80, 32);
        self.geometry(P_YES, 283, footer + 10, 101, 32);
        self.geometry(P_NO, 198, footer + 10, 77, 32);
        self.show(P_NO, !reply);
        self.show(P_REPLY, reply);
        self.show(P_REPEAT, repeat);
        footer + 53
    }
}

pub unsafe fn text(widget: HWND) -> String {
    let length = GetWindowTextLengthW(widget).max(0);
    let mut storage = vec![0; length as usize + 1];
    let count = GetWindowTextW(widget, storage.as_mut_ptr(), length + 1).max(0);
    String::from_utf16_lossy(&storage[..count as usize])
}

pub unsafe fn list_text(widget: HWND, index: usize) -> String {
    let length = SendMessageW(widget, LB_GETTEXTLEN, index, 0);
    if length < 0 {
        return String::new();
    }
    let mut storage = vec![0u16; length as usize + 1];
    let used = SendMessageW(widget, LB_GETTEXT, index, storage.as_mut_ptr() as LPARAM);
    String::from_utf16_lossy(&storage[..used.max(0) as usize])
}

pub unsafe fn rows(widget: HWND, combo: bool, values: &[String], selection: Option<usize>) {
    let (reset, add, select) = if combo {
        (CB_RESETCONTENT, CB_ADDSTRING, CB_SETCURSEL)
    } else {
        (LB_RESETCONTENT, LB_ADDSTRING, LB_SETCURSEL)
    };
    SendMessageW(widget, WM_SETREDRAW, 0, 0);
    SendMessageW(widget, reset, 0, 0);
    for value in values {
        SendMessageW(widget, add, 0, wide(value).as_ptr() as LPARAM);
    }
    SendMessageW(widget, select, selection.unwrap_or(usize::MAX), 0);
    SendMessageW(widget, WM_SETREDRAW, 1, 0);
    InvalidateRect(widget, null(), 1);
}
