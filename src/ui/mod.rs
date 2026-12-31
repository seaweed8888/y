#![allow(unsafe_op_in_unsafe_fn)]

mod theme;
mod views;

use std::{
    cell::RefCell,
    collections::HashMap,
    env,
    ffi::c_void,
    mem::{size_of, zeroed},
    os::windows::io::OwnedHandle,
    ptr::{null, null_mut},
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
    time::Instant,
};

use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*},
    UI::{
        Controls::*,
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        Input::KeyboardAndMouse::*,
        Shell::*,
        WindowsAndMessaging::*,
    },
};
use y::{
    pipe::{self, Notice, Reply, wide},
    protocol::Packet,
    sessions::{Model, folder},
};

use views::*;

const IPC: u32 = WM_APP + 1;
const TRAY: u32 = WM_APP + 2;
const RELAYOUT: u32 = WM_APP + 3;
const REPEAT_TIMER: usize = 1;
const TRAY_OPEN: i32 = 301;
const TRAY_PAUSE: i32 = 302;
const TRAY_QUIT: i32 = 303;

thread_local! { static APP: RefCell<Option<App>> = const { RefCell::new(None) }; }

struct App {
    _instance: OwnedHandle,
    host: HWND,
    icon: HICON,
    tray_restart: u32,
    dashboard: Option<View>,
    popup: Option<View>,
    model: Model,
    wire: Receiver<Notice>,
    replies: HashMap<u64, Arc<Reply>>,
    drafts: HashMap<u64, String>,
    workspace_choices: Vec<(Option<String>, String)>,
    workspace: Option<String>,
    session_rows: Vec<(u64, String)>,
    request_rows: Vec<(u64, String)>,
    session: Option<u64>,
    request: Option<u64>,
    rendered_request: Option<u64>,
    featured: Option<u64>,
    monitor: HMONITOR,
    quitting: bool,
}

pub fn run() -> std::io::Result<()> {
    let Some(instance) = pipe::single_instance()? else {
        let _ = pipe::exchange(&Packet {
            event: "Open".into(),
            ..Packet::default()
        });
        return Ok(());
    };
    let tray_only = env::args_os().any(|arg| arg == "--tray");
    let (sender, wire) = mpsc::channel();
    unsafe {
        theme::reload();
        let controls = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES,
        };
        InitCommonControlsEx(&controls);
        let class_name = wide("Y.Native.Window");
        let module = GetModuleHandleW(null());
        let icon = make_icon();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: module,
            lpszClassName: class_name.as_ptr(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: icon,
            ..zeroed()
        };
        if RegisterClassW(&class) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let host = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            wide("Y tray").as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            module,
            2usize as *const c_void,
        );
        if host.is_null() {
            return Err(std::io::Error::last_os_error());
        }

        let address = host as usize;
        pipe::listen(move |notice| {
            if sender.send(notice).is_ok() {
                PostMessageW(address as HWND, IPC, 0, 0);
            }
        })?;
        let app = App {
            _instance: instance,
            host,
            icon,
            tray_restart: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            dashboard: None,
            popup: None,
            model: Model::default(),
            wire,
            replies: HashMap::new(),
            drafts: HashMap::new(),
            workspace_choices: Vec::new(),
            workspace: None,
            session_rows: Vec::new(),
            request_rows: Vec::new(),
            session: None,
            request: None,
            rendered_request: None,
            featured: None,
            monitor: null_mut(),
            quitting: false,
        };
        APP.with(|slot| *slot.borrow_mut() = Some(app));
        with_app(|app| {
            app.tray_icon(NIM_ADD);
            if !tray_only {
                app.open(None);
            }
        });

        let mut msg: MSG = zeroed();
        loop {
            let result = GetMessageW(&mut msg, null_mut(), 0, 0);
            if result == 0 {
                break;
            }
            if result == -1 {
                return Err(std::io::Error::last_os_error());
            }
            let handled = with_app(|app| app.keyboard(&msg)).unwrap_or(false);
            if handled {
                continue;
            }
            let active = GetActiveWindow();
            let dialog = !active.is_null()
                && (GetWindowLongPtrW(active, GWLP_USERDATA) == 0
                    || GetWindowLongPtrW(active, GWLP_USERDATA) == 1);
            if !dialog || IsDialogMessageW(active, &mut msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        APP.with(|slot| {
            slot.borrow_mut().take();
        });
        DestroyWindow(host);
        if !icon.is_null() {
            DestroyIcon(icon);
        }
    }
    Ok(())
}

fn with_app<R>(work: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|app| {
        app.try_borrow_mut()
            .ok()
            .and_then(|mut app| app.as_mut().map(work))
    })
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_NCCREATE {
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            (*(l as *const CREATESTRUCTW)).lpCreateParams as isize,
        );
    }
    let kind = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    let popup = kind == 1;
    match message {
        WM_ERASEBKGND if kind != 2 => return 1,
        WM_PAINT if kind != 2 => {
            theme::paint(hwnd, popup);
            return 0;
        }
        WM_DRAWITEM if l != 0 => {
            return isize::from(theme::draw(hwnd, &*(l as *const DRAWITEMSTRUCT)));
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            return theme::control_color(popup, message, w as HDC, l as HWND);
        }
        WM_GETMINMAXINFO if kind == 0 => {
            let info = &mut *(l as *mut MINMAXINFO);
            info.ptMinTrackSize.x = theme::scale(hwnd, 710);
            info.ptMinTrackSize.y = theme::scale(hwnd, 544);
            return 0;
        }
        WM_DPICHANGED if kind != 2 => {
            if !popup {
                let rect = &*(l as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            PostMessageW(hwnd, RELAYOUT, 0, 0);
            return 0;
        }
        WM_SIZE | WM_ACTIVATE if kind != 2 => {
            PostMessageW(hwnd, RELAYOUT, 0, 0);
        }
        WM_CLOSE if kind != 2 => {
            with_app(|app| {
                if popup {
                    app.answer(true, "", None);
                } else {
                    ShowWindow(hwnd, SW_HIDE);
                    app.render();
                }
            });
            return 0;
        }
        WM_COMMAND => {
            if with_app(|app| app.command((w & 0xffff) as i32, (w >> 16) as u32)).unwrap_or(false) {
                return 0;
            }
        }
        IPC => {
            with_app(|app| app.incoming());
            return 0;
        }
        RELAYOUT => {
            with_app(|app| app.render());
            return 0;
        }
        TRAY => {
            with_app(|app| match l as u32 {
                WM_LBUTTONUP => app.open(None),
                WM_RBUTTONUP | WM_CONTEXTMENU => app.tray_menu(),
                _ => {}
            });
            return 0;
        }
        WM_TIMER if w == REPEAT_TIMER => {
            KillTimer(hwnd, REPEAT_TIMER);
            with_app(|app| {
                app.model.repeat_due(Instant::now(), |id| {
                    app.replies.get(&id).is_some_and(|reply| reply.alive())
                });
                app.render();
            });
            return 0;
        }
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE if kind == 2 => {
            theme::reload();
            with_app(|app| {
                if let Some(view) = &app.dashboard {
                    view.theme_changed();
                }
                if let Some(view) = &app.popup {
                    view.theme_changed();
                }
            });
        }
        WM_DISPLAYCHANGE if kind == 2 => {
            with_app(|app| {
                app.monitor = null_mut();
                app.render();
            });
        }
        _ => {
            with_app(|app| {
                if message != 0 && message == app.tray_restart {
                    app.tray_icon(NIM_ADD);
                }
            });
        }
    }
    DefWindowProcW(hwnd, message, w, l)
}

impl App {
    unsafe fn incoming(&mut self) {
        while let Ok(notice) = self.wire.try_recv() {
            match notice {
                Notice::Request(_, packet, response) if packet.event == "Open" => {
                    response.send(Packet::default());
                    self.open(None);
                }
                Notice::Request(_, packet, response) if packet.event == "EnableYAll" => {
                    if response.alive() {
                        let decision = if self.model.enable_y_all(Instant::now()) {
                            self.tray_icon(NIM_MODIFY);
                            "enabled"
                        } else {
                            "paused"
                        };
                        response.send(Packet::answer(decision, None));
                    }
                }
                Notice::Request(id, packet, response) => {
                    if response.alive() && self.model.receive(id, packet, Instant::now()) {
                        self.replies.insert(id, response);
                    } else {
                        response.send(Packet::default());
                    }
                }
                Notice::Gone(id) => {
                    self.replies.remove(&id);
                    self.model.resolve(id, "", None);
                }
                Notice::ListenerFailed(error) => {
                    self.model.set_paused(true);
                    self.tray_icon(NIM_MODIFY);
                    MessageBoxW(
                        self.host,
                        wide(error.to_string()).as_ptr(),
                        wide("Y could not receive agent requests").as_ptr(),
                        MB_OK | MB_ICONERROR,
                    );
                }
            }
        }
        self.render();
    }

    unsafe fn render(&mut self) {
        for (id, decision) in self.model.responses.drain(..) {
            self.drafts.remove(&id);
            if let Some(reply) = self.replies.remove(&id) {
                reply.send(decision);
            }
        }
        if self.quitting {
            return;
        }
        self.render_dashboard();
        self.render_popup();
        KillTimer(self.host, REPEAT_TIMER);
        if let Some(due) = self.model.next_repeat() {
            let delay = due
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(u32::MAX as u128 - 1) as u32
                + 1;
            SetTimer(self.host, REPEAT_TIMER, delay, None);
        }
    }

    unsafe fn open(&mut self, request: Option<u64>) {
        if self.dashboard.is_none() {
            self.dashboard = View::new(false, self.icon);
        }
        if let Some(item) = request.and_then(|id| self.model.request(id)) {
            self.workspace = None;
            self.session = Some(item.session);
            self.request = Some(item.id);
        }
        if let Some(view) = &self.dashboard {
            let window = view.window;
            ShowWindow(
                window,
                if IsIconic(window) != 0 {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            SetForegroundWindow(window);
            if let Some(popup) = &self.popup {
                ShowWindow(popup.window, SW_HIDE);
            }
            self.render();
        }
    }

    unsafe fn render_dashboard(&mut self) {
        let Some(view) = &mut self.dashboard else {
            return;
        };
        if IsWindowVisible(view.window) == 0 || IsIconic(view.window) != 0 {
            return;
        }
        view.update_fonts();

        let mut workspaces: Vec<_> = self
            .model
            .sessions
            .iter()
            .map(|item| item.workspace.clone())
            .collect();
        workspaces.sort_unstable_by_key(|path| path.to_lowercase());
        workspaces.dedup_by(|later, first| later.to_lowercase() == first.to_lowercase());
        let mut choices = vec![(None, String::from("All workspaces"))];
        choices.extend(workspaces.iter().map(|path| {
            let name = folder(path);
            let duplicate = workspaces
                .iter()
                .filter(|other| folder(other).eq_ignore_ascii_case(name))
                .take(2)
                .count()
                > 1;
            (
                Some(path.clone()),
                if duplicate {
                    path.clone()
                } else {
                    name.to_owned()
                },
            )
        }));
        let choice = choices
            .iter()
            .position(|(key, _)| *key == self.workspace)
            .unwrap_or(0);
        self.workspace = choices[choice].0.clone();
        if self.workspace_choices != choices {
            rows(
                view.widget(D_WORKSPACES),
                true,
                &choices
                    .iter()
                    .map(|(_, value)| value.clone())
                    .collect::<Vec<_>>(),
                Some(choice),
            );
            self.workspace_choices = choices;
        } else {
            SendMessageW(view.widget(D_WORKSPACES), CB_SETCURSEL, choice, 0);
        }

        let visible: Vec<_> = self
            .model
            .sessions
            .iter()
            .filter(|s| {
                self.workspace
                    .as_ref()
                    .is_none_or(|path| path.to_lowercase() == s.workspace.to_lowercase())
            })
            .map(|s| {
                let state = if s.repeat_since.is_some() {
                    "Repeat Y on"
                } else {
                    s.activity
                };
                (
                    s.key,
                    format!("{}\n{}  ·  {state}", s.name(), folder(&s.workspace)),
                )
            })
            .collect();
        let selection = selected(&visible, self.session);
        self.session = selection.map(|i| visible[i].0);
        if self.session_rows != visible {
            rows(
                view.widget(D_LIST),
                false,
                &visible
                    .iter()
                    .map(|(_, value)| value.clone())
                    .collect::<Vec<_>>(),
                selection,
            );
            self.session_rows = visible;
        } else {
            SendMessageW(
                view.widget(D_LIST),
                LB_SETCURSEL,
                selection.unwrap_or(usize::MAX),
                0,
            );
        }

        let queue: Vec<_> = self
            .model
            .pending
            .iter()
            .filter(|r| Some(r.session) == self.session)
            .map(|r| (r.id, r.title()))
            .collect();
        let choice = selected(&queue, self.request);
        self.request = choice.map(|i| queue[i].0);
        if self.request_rows != queue {
            rows(
                view.widget(D_REQUESTS),
                false,
                &queue
                    .iter()
                    .map(|(_, value)| value.clone())
                    .collect::<Vec<_>>(),
                choice,
            );
            self.request_rows = queue;
        } else {
            SendMessageW(
                view.widget(D_REQUESTS),
                LB_SETCURSEL,
                choice.unwrap_or(usize::MAX),
                0,
            );
        }
        let armed = self
            .model
            .sessions
            .iter()
            .filter(|s| s.repeat_since.is_some())
            .count();
        let mut suffix = String::new();
        if self.model.y_all_since.is_some() {
            suffix.push_str("  ·  Y all on");
        }
        if armed != 0 {
            suffix.push_str(&format!("  ·  Repeat Y on for {armed}"));
        }
        let summary = if self.model.paused {
            "Paused".to_owned()
        } else {
            format!(
                "{} waiting  ·  {} sessions{suffix}",
                self.model.pending.len(),
                self.model.sessions.iter().filter(|s| !s.ended).count()
            )
        };
        view.set(D_SUMMARY, &summary);
        view.set(
            D_PAUSE,
            if self.model.paused {
                "Resume Y"
            } else {
                "Pause Y"
            },
        );

        let session = self.session.and_then(|key| self.model.session(key));
        if let Some(session) = session {
            view.set(D_TITLE, &session.name());
            view.workspace_path(D_PATH, &session.workspace);
            let local = session.agent == "local";
            let on = self.model.repeat_since(session).is_some();
            view.set(D_REPEAT_LABEL, if local { "Y all" } else { "Repeat Y" });
            view.set(D_REPEAT, if on { "Turn off" } else { "Turn on" });
            view.enable(
                D_REPEAT,
                !self.model.paused && !session.ended && session.agent != "ask",
            );
            let status = if local {
                if on {
                    "On for local Y requests."
                } else {
                    "Turn on here or run y to-all."
                }
                .into()
            } else if on {
                format!(
                    "On for this session. Approved {} automatically.",
                    session.repeated
                )
            } else {
                "Automatically allow each permission request in this session.".into()
            };
            view.set(D_REPEAT_STATUS, &status);
        } else {
            view.set(D_TITLE, "Agent sessions");
            view.set(D_HINT, "Connect Codex or Claude Code to review prompts and reply from any app. Run this command in PowerShell.");
            view.set(D_SETUP, &setup_command());
        }

        view.set(D_COUNT, &format!("{} waiting", self.request_rows.len()));
        let request = self.request.and_then(|id| self.model.request(id));
        let reply = request.is_some_and(|r| !r.permission());
        if self.rendered_request != self.request {
            self.rendered_request = self.request;
            if let Some(request) = request {
                view.set(D_NOTE, &request.title());
                view.body(D_BODY, &request.details(), request.permission());
                view.set(
                    D_REPLY,
                    self.drafts.get(&request.id).map_or("", String::as_str),
                );
                view.set(D_DEFER, if reply { "Dismiss" } else { "Hand back" });
                view.set(D_YES, if reply { "Send reply" } else { "Allow" });
                if [D_YES, D_NO, D_DEFER]
                    .iter()
                    .any(|id| GetFocus() == view.widget(*id))
                {
                    SetFocus(view.widget(D_BODY));
                }
            }
        }
        view.enable(D_YES, !reply || !view.string(D_REPLY).trim().is_empty());
        view.dashboard_layout(
            session.is_some(),
            request.is_some(),
            self.request_rows.len() > 1,
            reply,
        );
        if session.is_some_and(|session| session.agent == "local") {
            view.show(D_REPEAT, false);
        }
    }

    unsafe fn render_popup(&mut self) {
        let dashboard_active = self
            .dashboard
            .as_ref()
            .is_some_and(|dash| GetForegroundWindow() == dash.window && IsIconic(dash.window) == 0);
        let want = self
            .featured
            .and_then(|id| self.model.request(id))
            .or_else(|| {
                self.model
                    .pending
                    .iter()
                    .find(|r| r.permission())
                    .or_else(|| self.model.pending.front())
            });
        let Some(request) = want.filter(|_| !dashboard_active) else {
            if let Some(view) = &self.popup {
                ShowWindow(view.window, SW_HIDE);
            }
            if want.is_none() {
                self.featured = None;
            }
            return;
        };
        if self.popup.is_none() {
            self.popup = View::new(true, self.icon);
        }
        let Some(view) = &mut self.popup else { return };
        let window = view.window;
        let hidden = IsWindowVisible(window) == 0;
        if hidden || self.monitor.is_null() {
            let mut cursor = POINT::default();
            GetCursorPos(&mut cursor);
            self.monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..zeroed()
        };
        if GetMonitorInfoW(self.monitor, &mut info) == 0 {
            return;
        }
        let area = info.rcWork;
        let mut dpi = 96;
        let mut other = 96;
        GetDpiForMonitor(self.monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut other);
        let px = |value| (value * dpi as i32 + 48) / 96;

        let session = self.model.session(request.session).unwrap();
        let reply = !request.permission();
        let repeat = request.permission() && self.model.repeat_since(session).is_some();
        let body = request.details();
        let lines = body
            .lines()
            .map(|line| line.chars().count().max(1).div_ceil(48))
            .sum::<usize>();
        if hidden {
            SetWindowPos(
                window,
                null_mut(),
                area.right - px(414),
                area.bottom - px(220),
                px(400),
                px(206),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        view.update_fonts();
        if self.featured != Some(request.id) {
            self.featured = Some(request.id);
            view.set(P_SOURCE, &session.name());
            view.workspace_path(P_SCOPE, &session.workspace);
            view.set(P_TITLE, &request.title());
            view.body(P_BODY, &body, request.permission());
            view.set(
                P_REPLY,
                self.drafts.get(&request.id).map_or("", String::as_str),
            );
            view.set(P_YES, if reply { "Send reply" } else { "Allow" });
            if GetForegroundWindow() == window
                && [P_YES, P_NO, P_CLOSE]
                    .iter()
                    .any(|id| GetFocus() == view.widget(*id))
            {
                SetFocus(view.widget(P_BODY));
            }
        } else if hidden && reply {
            view.set(
                P_REPLY,
                self.drafts.get(&request.id).map_or("", String::as_str),
            );
        }
        view.set(
            P_REPEAT,
            if session.agent == "local" {
                "Y all is on."
            } else {
                "Repeat Y is on for this session."
            },
        );
        view.set(
            P_QUEUE,
            &if self.model.pending.len() > 1 {
                format!("+{}", self.model.pending.len() - 1)
            } else {
                String::new()
            },
        );
        view.enable(P_YES, !reply || !view.string(P_REPLY).trim().is_empty());
        for id in [
            P_SOURCE, P_SCOPE, P_TITLE, P_QUEUE, P_BODY, P_OPEN, P_CLOSE, P_YES,
        ] {
            view.show(id, true);
        }
        let height = view.popup_layout(reply, repeat, lines);
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        let left = (area.right - px(414)).max(area.left);
        let top = (area.bottom - px(height + 14)).max(area.top);
        let width = px(400).min(area.right - area.left);
        let height = px(height).min(area.bottom - area.top);
        let mut old = RECT::default();
        GetWindowRect(window, &mut old);
        if (
            old.left,
            old.top,
            old.right - old.left,
            old.bottom - old.top,
        ) != (left, top, width, height)
        {
            SetWindowPos(window, null_mut(), left, top, width, height, flags);
        }
        if hidden {
            ShowWindow(window, SW_SHOWNOACTIVATE);
        }
    }

    unsafe fn command(&mut self, id: i32, notification: u32) -> bool {
        if matches!(id, D_REPLY | P_REPLY) {
            if notification != EN_CHANGE as u32 {
                return false;
            }
            let (view, request, yes) = if id == D_REPLY {
                (&self.dashboard, self.request, D_YES)
            } else {
                (&self.popup, self.featured, P_YES)
            };
            if let (Some(view), Some(id_request)) = (view, request) {
                let value = view.string(id);
                view.enable(yes, !value.trim().is_empty());
                self.drafts.insert(id_request, value);
            }
            return true;
        }
        let selection = match id {
            D_WORKSPACES => notification == CBN_SELCHANGE as u32,
            D_LIST | D_REQUESTS => notification == LBN_SELCHANGE as u32,
            _ => false,
        };
        if selection {
            let Some(view) = &self.dashboard else {
                return false;
            };
            let message = if id == D_WORKSPACES {
                CB_GETCURSEL
            } else {
                LB_GETCURSEL
            };
            let index = SendMessageW(view.widget(id), message, 0, 0) as usize;
            match id {
                D_WORKSPACES => {
                    self.workspace = self
                        .workspace_choices
                        .get(index)
                        .and_then(|(path, _)| path.clone())
                }
                D_LIST => self.session = self.session_rows.get(index).map(|(key, _)| *key),
                _ => self.request = self.request_rows.get(index).map(|(key, _)| *key),
            }
            self.render();
            return true;
        }
        if notification != BN_CLICKED as u32 {
            return false;
        }
        match id {
            D_PAUSE | TRAY_PAUSE => {
                self.model.set_paused(!self.model.paused);
                self.tray_icon(NIM_MODIFY);
            }
            TRAY_OPEN => self.open(None),
            TRAY_QUIT => {
                self.quitting = true;
                self.model.set_paused(true);
                self.render();
                self.tray_icon(NIM_DELETE);
                PostQuitMessage(0);
                return true;
            }
            D_REPEAT => {
                if let Some(key) = self.session {
                    let before = self.model.y_all_since;
                    self.model.toggle_repeat(key, Instant::now());
                    if self.model.y_all_since != before {
                        self.tray_icon(NIM_MODIFY);
                    }
                }
            }
            D_COPY => {
                if let Some(view) = &self.dashboard {
                    let success = clipboard(view.window, &setup_command());
                    view.set(D_HINT, if success { "Copied. Run the command in PowerShell, then trust the Y hooks in Codex using /hooks." }
                        else { "Clipboard busy. Select the command and press Ctrl+C to copy it." });
                }
                return true;
            }
            P_OPEN => self.open(self.featured),
            D_YES => self.answer(false, "affirm", None),
            P_YES => self.answer(true, "affirm", None),
            D_NO => self.answer(false, "deny", None),
            P_NO => self.answer(true, "deny", None),
            D_DEFER => self.answer(false, "", None),
            P_CLOSE => self.answer(true, "", None),
            _ => return false,
        }
        self.render();
        true
    }

    unsafe fn answer(&mut self, popup: bool, result: &str, expected: Option<u64>) {
        let (window, id) = if popup {
            (&self.popup, self.featured)
        } else {
            (&self.dashboard, self.request)
        };
        let Some(request) = id.and_then(|id| self.model.request(id)) else {
            return;
        };
        if expected.is_some_and(|id| id != request.id) {
            return;
        }
        if result == "affirm" {
            if request.permission() {
                self.model.resolve(request.id, "allow", None);
            } else if let Some(view) = window {
                let answer = view.string(if popup { P_REPLY } else { D_REPLY });
                let answer = answer.trim();
                if answer.is_empty() {
                    return;
                }
                self.model.resolve(request.id, "text", Some(answer.into()));
            }
        } else {
            self.model.resolve(request.id, result, None);
        }
        self.render();
    }

    unsafe fn keyboard(&mut self, msg: &MSG) -> bool {
        if msg.message != WM_KEYDOWN || msg.lParam & (1 << 30) != 0 {
            return false;
        }
        if msg.wParam == VK_RETURN as usize {
            let popup = self
                .popup
                .as_ref()
                .is_some_and(|view| view.widget(P_REPLY) == msg.hwnd);
            let dashboard = self
                .dashboard
                .as_ref()
                .is_some_and(|view| view.widget(D_REPLY) == msg.hwnd);
            if popup || dashboard {
                self.answer(popup, "affirm", None);
                return true;
            }
        }
        if msg.wParam == VK_ESCAPE as usize
            && self
                .popup
                .as_ref()
                .is_some_and(|popup| GetActiveWindow() == popup.window)
        {
            self.answer(true, "", None);
            return true;
        }
        false
    }

    unsafe fn tray_icon(&self, operation: u32) {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.host,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: self.icon,
            ..zeroed()
        };
        let tip = wide(if self.model.paused {
            "Y (paused)"
        } else if self.model.y_all_since.is_some() {
            "Y (Y all on)"
        } else {
            "Y"
        });
        data.szTip[..tip.len()].copy_from_slice(&tip);
        Shell_NotifyIconW(operation, &data);
    }

    unsafe fn tray_menu(&mut self) {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        for (id, name) in [
            (TRAY_OPEN, "Open Y"),
            (
                TRAY_PAUSE,
                if self.model.paused {
                    "Resume Y"
                } else {
                    "Pause Y"
                },
            ),
            (TRAY_QUIT, "Quit"),
        ] {
            if id == TRAY_QUIT {
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
            }
            AppendMenuW(menu, MF_STRING, id as usize, wide(name).as_ptr());
        }
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor);
        SetForegroundWindow(self.host);
        let picked = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            cursor.x,
            cursor.y,
            0,
            self.host,
            null(),
        );
        DestroyMenu(menu);
        PostMessageW(self.host, WM_NULL, 0, 0);
        if picked > 0 {
            self.command(picked, BN_CLICKED as u32);
        }
    }
}

fn selected(items: &[(u64, String)], key: Option<u64>) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    Some(
        items
            .iter()
            .position(|(item, _)| Some(*item) == key)
            .unwrap_or(0),
    )
}

fn setup_command() -> String {
    let Some(path) = env::current_exe().ok().and_then(|exe| {
        if exe.file_name()?.eq_ignore_ascii_case("y-desktop.exe") {
            return None;
        }
        exe.ancestors()
            .skip(1)
            .map(|folder| folder.join("setup.ps1"))
            .find(|candidate| candidate.is_file())
    }) else {
        return "y setup codex".into();
    };
    format!(
        "powershell.exe -NoProfile -ExecutionPolicy Bypass -File '{}'",
        path.to_string_lossy().replace('\'', "''")
    )
}

unsafe fn clipboard(window: HWND, text: &str) -> bool {
    if OpenClipboard(window) == 0 {
        return false;
    }
    let data = wide(text);
    let memory = GlobalAlloc(GMEM_MOVEABLE, data.len() * size_of::<u16>());
    let success = if memory.is_null() {
        false
    } else {
        let buffer = GlobalLock(memory).cast::<u16>();
        let mut transferred = false;
        if !buffer.is_null() {
            buffer.copy_from_nonoverlapping(data.as_ptr(), data.len());
            GlobalUnlock(memory);
            if EmptyClipboard() != 0 {
                transferred = !SetClipboardData(13, memory).is_null();
            }
        }
        if !transferred {
            GlobalFree(memory);
        }
        transferred
    };
    CloseClipboard();
    success
}

unsafe fn style_button(button: HWND, id: i32) {
    SetWindowSubclass(
        button,
        Some(button_proc),
        id as usize,
        usize::from(id >= P_SOURCE),
    );
}

unsafe extern "system" fn button_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    popup: usize,
) -> LRESULT {
    static PROPERTY: &[u16] = &[89, 46, 82, 101, 113, 117, 101, 115, 116, 0];
    let request = || {
        with_app(|app| {
            if popup == 1 {
                app.featured
            } else {
                app.request
            }
        })
        .flatten()
        .unwrap_or(0)
    };
    let guarded = matches!(id as i32, D_YES | D_NO | D_DEFER | P_YES | P_NO | P_CLOSE);
    match msg {
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut paint);
            let mut rect = RECT::default();
            GetClientRect(hwnd, &mut rect);
            let state = SendMessageW(hwnd, BM_GETSTATE, 0, 0) as u32;
            let item = DRAWITEMSTRUCT {
                CtlType: ODT_BUTTON,
                CtlID: id as u32,
                itemState: (if state & BST_PUSHED != 0 {
                    ODS_SELECTED
                } else {
                    0
                }) | (if state & BST_FOCUS != 0 { ODS_FOCUS } else { 0 })
                    | (if IsWindowEnabled(hwnd) == 0 {
                        ODS_DISABLED
                    } else {
                        0
                    }),
                hwndItem: hwnd,
                hDC: dc,
                rcItem: rect,
                ..zeroed()
            };
            theme::draw(GetParent(hwnd), &item);
            EndPaint(hwnd, &paint);
            return 0;
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if guarded => {
            SetPropW(hwnd, PROPERTY.as_ptr(), request() as HANDLE);
        }
        WM_LBUTTONUP if guarded => {
            let pressed = RemovePropW(hwnd, PROPERTY.as_ptr()) as u64;
            if pressed != request() {
                SendMessageW(hwnd, BM_SETSTATE, 0, 0);
                ReleaseCapture();
                return 0;
            }
        }
        WM_NCDESTROY => {
            RemovePropW(hwnd, PROPERTY.as_ptr());
            RemoveWindowSubclass(hwnd, Some(button_proc), id);
        }
        _ => {}
    }

    let result = DefSubclassProc(hwnd, msg, w, l);
    if matches!(
        msg,
        BM_SETSTATE | WM_SETFOCUS | WM_KILLFOCUS | WM_SETTEXT | WM_ENABLE
    ) {
        InvalidateRect(hwnd, null(), 0);
    }
    result
}

unsafe fn make_icon() -> HICON {
    const SIZE: usize = 32;
    let mut pixels = [[0xB8u8, 0x5F, 0, 255]; SIZE * SIZE];
    for y in 7..26 {
        for x in 0..SIZE {
            let (x, y) = (x as i32, y as i32);
            let on = if y < 16 {
                let side = 16 - y;
                (x - 15 + side).abs() < 2 || (x - 16 - side).abs() < 2
            } else {
                x == 15 || x == 16
            };
            if on {
                pixels[y as usize * SIZE + x as usize] = [255; 4];
            }
        }
    }
    CreateIcon(
        GetModuleHandleW(null()),
        SIZE as i32,
        SIZE as i32,
        1,
        32,
        [0u8; 128].as_ptr(),
        pixels.as_ptr().cast(),
    )
}
