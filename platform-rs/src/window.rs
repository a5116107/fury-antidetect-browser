// SPDX-License-Identifier: AGPL-3.0-or-later
//! Narrow native window requests belonging to a still-owned child.
//! No titles, command execution, CDP, or desktop-policy bypasses.
use std::process::Child;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activation {
    Activated,
    AwaitingActivation,
    NoWindow,
    Unsupported,
}

/// Private native-adapter ticket. Never accept it from a webview or expose it
/// in a public result; only the owning Agent may resolve this from a Child.
#[derive(Clone, Copy)]
pub struct NativeTarget {
    pub window: u64,
    pub pid: u32,
    pub created: u64,
}

#[cfg(windows)]
pub fn native_target(child: &Child) -> Option<NativeTarget> {
    win::target(child)
}
#[cfg(not(windows))]
pub fn native_target(_: &Child) -> Option<NativeTarget> {
    None
}

#[cfg(windows)]
pub fn activate_target(target: NativeTarget) -> Activation {
    win::activate_target(target)
}
#[cfg(not(windows))]
pub fn activate_target(_: NativeTarget) -> Activation {
    Activation::Unsupported
}

pub fn activate(child: &Child) -> Activation {
    #[cfg(windows)]
    {
        win::activate(child)
    }
    #[cfg(target_os = "linux")]
    {
        x11::activate(child)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = child;
        Activation::Unsupported
    }
}

/// Ask only the owned Linux browser windows to close. No signal fallback:
/// Firefox's default SIGHUP exits without flushing recently written storage.
#[cfg(target_os = "linux")]
pub fn request_close(child: &Child) -> bool {
    x11::request_close(child)
}

#[cfg(windows)]
mod win {
    use super::*;
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM},
        UI::WindowsAndMessaging::{
            EnumWindows, GetForegroundWindow, GetWindow, GetWindowThreadProcessId, IsIconic,
            IsWindow, IsWindowVisible, SetForegroundWindow, ShowWindow, GW_OWNER, SW_RESTORE,
        },
    };
    struct Search {
        pids: Vec<u32>,
        windows: Vec<HWND>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> i32 {
        let search = unsafe { &mut *(param as *mut Search) };
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        if search.pids.contains(&pid)
            && unsafe { IsWindowVisible(hwnd) } != 0
            && unsafe { GetWindow(hwnd, GW_OWNER) }.is_null()
        {
            search.windows.push(hwnd);
        }
        1
    }
    pub fn target(child: &Child) -> Option<NativeTarget> {
        let processes = crate::process::win::browser_processes(child);
        let mut search = Search {
            pids: processes
                .iter()
                .filter(|p| p.alive())
                .map(|p| p.pid)
                .collect(),
            windows: Vec::new(),
        };
        unsafe {
            EnumWindows(Some(visit), &mut search as *mut Search as isize);
        }
        // EnumWindows is top-to-bottom Z order, so this naturally follows the
        // most recently activated surviving browser window without stale HWNDs.
        let hwnd = search.windows.first().copied()?;
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        let process = processes.iter().find(|p| p.pid == pid && p.alive())?;
        Some(NativeTarget {
            window: hwnd as usize as u64,
            pid,
            created: process.created()?,
        })
    }
    pub fn activate(child: &Child) -> Activation {
        target(child)
            .map(activate_target)
            .unwrap_or(Activation::NoWindow)
    }
    pub fn activate_target(target: NativeTarget) -> Activation {
        use windows_sys::Win32::{
            Foundation::CloseHandle,
            System::Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            },
        };
        let hwnd = target.window as usize as HWND;
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                target.pid,
            )
        };
        if handle.is_null() {
            return Activation::NoWindow;
        }
        struct Handle(windows_sys::Win32::Foundation::HANDLE);
        impl Drop for Handle {
            fn drop(&mut self) {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
        let _held = Handle(handle);
        let valid = || {
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(hwnd, &mut pid);
            }
            (unsafe { IsWindow(hwnd) }) != 0
                && pid == target.pid
                && unsafe { windows_sys::Win32::System::Threading::WaitForSingleObject(handle, 0) }
                    == 258
                && crate::process::win::created(handle) == Some(target.created)
        };
        if !valid() {
            return Activation::NoWindow;
        }
        if unsafe { GetForegroundWindow() } == hwnd {
            return Activation::Activated;
        }
        unsafe {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
        }
        for _ in 0..10 {
            if !valid() {
                return Activation::NoWindow;
            }
            if unsafe { GetForegroundWindow() } == hwnd {
                return Activation::Activated;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        Activation::AwaitingActivation
    }
}

#[cfg(target_os = "linux")]
mod x11 {
    use super::*;
    use std::{
        ffi::CString,
        os::raw::{c_int, c_long, c_uchar, c_ulong},
        ptr,
    };
    use x11_dl::xlib;
    // Xlib's error handler is process-wide. Only the agent invokes requests;
    // serialize its short connections and restore the prior handler on exit.
    static DISPLAY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    unsafe extern "C" fn ignore_raced_window(
        _: *mut xlib::Display,
        _: *mut xlib::XErrorEvent,
    ) -> c_int {
        0
    }
    struct Display<'a> {
        api: &'a xlib::Xlib,
        raw: *mut xlib::Display,
    }
    impl Drop for Display<'_> {
        fn drop(&mut self) {
            unsafe {
                (self.api.XCloseDisplay)(self.raw);
            }
        }
    }
    fn process_identity(pid: u32) -> Option<(u32, u64, std::path::PathBuf)> {
        let root = std::path::PathBuf::from(format!("/proc/{pid}"));
        let stat = std::fs::read_to_string(root.join("stat")).ok()?;
        let fields: Vec<_> = stat
            .get(stat.rfind(')')? + 2..)?
            .split_whitespace()
            .collect();
        Some((
            fields.get(1)?.parse().ok()?,
            fields.get(19)?.parse().ok()?,
            std::fs::read_link(root.join("exe")).ok()?,
        ))
    }
    unsafe fn property(
        api: &xlib::Xlib,
        display: *mut xlib::Display,
        window: c_ulong,
        atom: c_ulong,
        kind: c_ulong,
    ) -> Vec<c_ulong> {
        let mut actual = 0;
        let mut format = 0;
        let mut count = 0;
        let mut after = 0;
        let mut data: *mut c_uchar = ptr::null_mut();
        let status = unsafe {
            (api.XGetWindowProperty)(
                display,
                window,
                atom,
                0,
                16384,
                0,
                kind,
                &mut actual,
                &mut format,
                &mut count,
                &mut after,
                &mut data,
            )
        };
        let out =
            if status == 0 && actual == kind && format == 32 && count <= 16384 && !data.is_null() {
                unsafe { std::slice::from_raw_parts(data.cast::<c_ulong>(), count as usize) }
                    .to_vec()
            } else {
                Vec::new()
            };
        if !data.is_null() {
            unsafe {
                (api.XFree)(data.cast());
            }
        }
        out
    }
    fn with_display<T>(action: impl FnOnce(&xlib::Xlib, *mut xlib::Display) -> T) -> Option<T> {
        if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
            || std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland")
        {
            return None;
        }
        let _guard = DISPLAY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(api) = xlib::Xlib::open() else {
            return None;
        };
        let raw = unsafe { (api.XOpenDisplay)(ptr::null()) };
        if raw.is_null() {
            return None;
        }
        let display = Display { api: &api, raw };
        let prior = unsafe { (api.XSetErrorHandler)(Some(ignore_raced_window)) };
        let result = action(&api, raw);
        unsafe {
            (api.XSync)(raw, 0);
            (api.XSetErrorHandler)(prior);
        }
        drop(display);
        Some(result)
    }

    unsafe fn belongs(api: &xlib::Xlib, raw: *mut xlib::Display, window: c_ulong,
        child: &Child, identity: &(u32, u64, std::path::PathBuf)) -> bool {
        let atom = unsafe { (api.XInternAtom)(raw, c"_NET_WM_PID".as_ptr(), 0) };
        let pid = unsafe { property(api, raw, window, atom, xlib::XA_CARDINAL) }
            .first().copied().and_then(|pid| u32::try_from(pid).ok());
        pid.is_some_and(|pid| process_identity(pid).is_some_and(|seen| {
            (pid == child.id() && &seen == identity)
                || (seen.0 == child.id() && seen.1 >= identity.1 && seen.2 == identity.2)
        }))
    }

    pub fn request_close(child: &Child) -> bool {
        with_display(|api, raw| unsafe {
            let Some(identity) = process_identity(child.id()) else { return false; };
            let root = (api.XDefaultRootWindow)(raw);
            let atom = |s: &str| (api.XInternAtom)(raw, CString::new(s).unwrap().as_ptr(), 0);
            let protocols = atom("WM_PROTOCOLS");
            let delete = atom("WM_DELETE_WINDOW");
            let mut posted = false;
            for window in property(api, raw, root, atom("_NET_CLIENT_LIST_STACKING"), xlib::XA_WINDOW) {
                if !belongs(api, raw, window, child, &identity)
                    || !property(api, raw, window, protocols, xlib::XA_ATOM).contains(&delete) { continue; }
                let mut event: xlib::XEvent = std::mem::zeroed();
                event.client_message = xlib::XClientMessageEvent {
                    type_: xlib::ClientMessage, serial: 0, send_event: 1, display: raw,
                    window, message_type: protocols, format: 32, data: xlib::ClientMessageData::new(),
                };
                event.client_message.data.set_long(0, delete as c_long);
                event.client_message.data.set_long(1, xlib::CurrentTime as c_long);
                posted = (api.XSendEvent)(raw, window, 0, xlib::NoEventMask, &mut event) != 0 || posted;
            }
            (api.XFlush)(raw);
            posted
        }).unwrap_or(false)
    }

    pub fn activate(child: &Child) -> Activation {
        with_display(|api, raw| unsafe {
            let root = (api.XDefaultRootWindow)(raw);
            let atom = |s: &str| (api.XInternAtom)(raw, CString::new(s).unwrap().as_ptr(), 0);
            let active = atom("_NET_ACTIVE_WINDOW");
            if !property(api, raw, root, atom("_NET_SUPPORTED"), xlib::XA_ATOM).contains(&active) {
                return Activation::Unsupported;
            }
            let clients = property(
                api,
                raw,
                root,
                atom("_NET_CLIENT_LIST_STACKING"),
                xlib::XA_WINDOW,
            );
            if clients.is_empty() {
                return Activation::NoWindow;
            }
            let Some(identity) = process_identity(child.id()) else {
                return Activation::NoWindow;
            };
            let belongs = |window| belongs(api, raw, window, child, &identity);
            let Some(window) = clients.into_iter().rev().find(|window| belongs(*window)) else {
                return Activation::NoWindow;
            };
            let foreground = || {
                property(api, raw, root, active, xlib::XA_WINDOW)
                    .first()
                    .copied()
            };
            if foreground() == Some(window) {
                return Activation::Activated;
            }
            let mut event: xlib::XEvent = std::mem::zeroed();
            event.client_message = xlib::XClientMessageEvent {
                type_: xlib::ClientMessage,
                serial: 0,
                send_event: 1,
                display: raw,
                window,
                message_type: active,
                format: 32,
                data: xlib::ClientMessageData::new(),
            };
            event.client_message.data.set_long(0, 1); // application, not a pager
            let user_time = property(
                api,
                raw,
                window,
                atom("_NET_WM_USER_TIME"),
                xlib::XA_CARDINAL,
            )
            .first()
            .copied()
            .unwrap_or(0);
            event.client_message.data.set_long(1, user_time as c_long);
            event.client_message.data.set_long(
                2,
                foreground().filter(|w| belongs(*w)).unwrap_or(0) as c_long,
            );
            (api.XSendEvent)(
                raw,
                root,
                0,
                xlib::SubstructureRedirectMask | xlib::SubstructureNotifyMask,
                &mut event,
            );
            (api.XFlush)(raw);
            for _ in 0..10 {
                if !belongs(window) {
                    return Activation::NoWindow;
                }
                if foreground() == Some(window) {
                    return Activation::Activated;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Activation::AwaitingActivation
        }).unwrap_or(Activation::Unsupported)
    }

    #[test]
    fn absent_display_and_wayland_without_token_never_claim_activation() {
        let keys = ["DISPLAY", "WAYLAND_DISPLAY", "XDG_SESSION_TYPE"];
        let original: Vec<_> = keys.iter().map(std::env::var_os).collect();
        struct Restore(Vec<(&'static str, Option<std::ffi::OsString>)>);
        impl Drop for Restore {
            fn drop(&mut self) {
                for (key, value) in &self.0 {
                    if let Some(value) = value {
                        std::env::set_var(key, value);
                    } else {
                        std::env::remove_var(key);
                    }
                }
            }
        }
        let _restore = Restore(keys.into_iter().zip(original).collect());
        let mut child = std::process::Command::new("sleep")
            .arg("10")
            .spawn()
            .unwrap();
        std::env::set_var("XDG_SESSION_TYPE", "wayland");
        assert_eq!(activate(&child), Activation::Unsupported);
        assert!(!request_close(&child));
        std::env::set_var("XDG_SESSION_TYPE", "x11");
        std::env::remove_var("WAYLAND_DISPLAY");
        std::env::set_var("DISPLAY", "fury-fixture-absent-display:9999");
        assert_eq!(activate(&child), Activation::Unsupported);
        assert!(!request_close(&child));
        assert!(child.try_wait().unwrap().is_none(), "No display must not send a destructive signal");
        child.kill().unwrap();
        child.wait().unwrap();
    }
}
