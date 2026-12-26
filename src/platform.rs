//! Native window lifecycle helpers matching Tauri's `window.hide()` and
//! `show() + unminimize() + set_focus()`.

use std::sync::Arc;

use gpui::{AnyWindowHandle, App, Window};
use raw_window_handle::RawWindowHandle;

fn raw_handle_of(window: &Window) -> Option<RawWindowHandle> {
    // Fully-qualified trait call: `Window` also has an inherent
    // `window_handle()` returning `AnyWindowHandle`.
    raw_window_handle::HasWindowHandle::window_handle(window)
        .ok()
        .map(|h| h.as_raw())
}

pub fn initial_linux_window_icon() -> Option<Arc<image::RgbaImage>> {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).ok()?;
    Some(Arc::new(img.into_rgba8()))
}

/// Equivalent to Tauri `window.hide()` (hide only the window, not the app).
pub fn hide_window(window: &mut Window) {
    #[cfg(target_os = "macos")]
    hide_macos(window);
    #[cfg(target_os = "windows")]
    hide_windows(window);
    #[cfg(target_os = "linux")]
    hide_linux(window, false);
}

/// Equivalent to original `show_main_window`: `show()`, `unminimize()`, `set_focus()`.
pub fn show_and_focus_window(window: &mut Window, cx: &mut App) {
    #[cfg(target_os = "macos")]
    show_macos(window);
    #[cfg(target_os = "windows")]
    show_windows(window);
    #[cfg(target_os = "linux")]
    show_linux(window);

    cx.activate(true);
    window.activate_window();
}

pub fn show_any_window(handle: AnyWindowHandle, cx: &mut App) {
    let _ = handle.update(cx, |_, window, app_cx| {
        show_and_focus_window(window, app_cx);
    });
}

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
fn ns_window_ptr(window: &Window) -> Option<*mut objc::runtime::Object> {
    match raw_handle_of(window)? {
        RawWindowHandle::AppKit(h) => {
            let ns_view = h.ns_view.as_ptr() as *mut objc::runtime::Object;
            if ns_view.is_null() {
                return None;
            }
            let ns_window: *mut objc::runtime::Object = unsafe { objc::msg_send![ns_view, window] };
            if ns_window.is_null() {
                None
            } else {
                Some(ns_window)
            }
        }
        _ => None,
    }
}

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
fn hide_macos(window: &mut Window) {
    use objc::runtime::{Class, Object};
    unsafe {
        let pool: *mut Object = objc::msg_send![Class::get("NSAutoreleasePool").unwrap(), new];
        if let Some(ns_window) = ns_window_ptr(window) {
            let _: () = objc::msg_send![ns_window, orderOut: std::ptr::null_mut::<Object>()];
        }
        let _: () = objc::msg_send![pool, drain];
    }
}

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
fn show_macos(window: &mut Window) {
    use objc::runtime::{Class, Object};
    unsafe {
        let pool: *mut Object = objc::msg_send![Class::get("NSAutoreleasePool").unwrap(), new];
        if let Some(app_cls) = Class::get("NSApplication") {
            let app: *mut Object = objc::msg_send![app_cls, sharedApplication];
            let _: () = objc::msg_send![app, unhide: std::ptr::null_mut::<Object>()];
        }
        if let Some(ns_window) = ns_window_ptr(window) {
            let nil = std::ptr::null_mut::<Object>();
            let _: () = objc::msg_send![ns_window, deminiaturize: nil];
            let _: () = objc::msg_send![ns_window, makeKeyAndOrderFront: nil];
        }
        let _: () = objc::msg_send![pool, drain];
    }
}

/// Set NSApplication icon from embedded PNG so `cargo run` has the PortView Dock icon.
#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
pub fn set_app_dock_icon() {
    use objc::runtime::{Class, Object};
    unsafe {
        let pool: *mut Object = objc::msg_send![Class::get("NSAutoreleasePool").unwrap(), new];
        let png = include_bytes!("../assets/icon.png");
        let data: *mut Object = objc::msg_send![
            Class::get("NSData").unwrap(),
            dataWithBytes: png.as_ptr() as *const std::ffi::c_void
            length: png.len()
        ];
        if !data.is_null() {
            let image: *mut Object = objc::msg_send![Class::get("NSImage").unwrap(), alloc];
            let image: *mut Object = objc::msg_send![image, initWithData: data];
            if !image.is_null() {
                let app: *mut Object =
                    objc::msg_send![Class::get("NSApplication").unwrap(), sharedApplication];
                let _: () = objc::msg_send![app, setApplicationIconImage: image];
            }
        }
        let _: () = objc::msg_send![pool, drain];
    }
}

#[cfg(not(target_os = "macos"))]
pub fn set_app_dock_icon() {}

#[cfg(target_os = "windows")]
fn hwnd_of(window: &Window) -> Option<winapi::shared::windef::HWND> {
    match raw_handle_of(window)? {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as winapi::shared::windef::HWND),
        _ => None,
    }
}

#[cfg(target_os = "windows")]
fn hide_windows(window: &mut Window) {
    use winapi::um::winuser::{SW_HIDE, ShowWindow};
    if let Some(hwnd) = hwnd_of(window) {
        unsafe { ShowWindow(hwnd, SW_HIDE) };
    }
}

#[cfg(target_os = "windows")]
fn show_windows(window: &mut Window) {
    use winapi::um::winuser::{SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow};
    if let Some(hwnd) = hwnd_of(window) {
        unsafe {
            ShowWindow(hwnd, SW_RESTORE);
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
        }
    }
}

/// Set small/large Win32 window icon from embedded icon resource ID 1.
#[cfg(target_os = "windows")]
pub fn set_win32_window_icon(window: &Window) {
    use winapi::um::libloaderapi::GetModuleHandleW;
    use winapi::um::winuser::{LoadIconW, SendMessageW, WM_SETICON};
    unsafe {
        let hmodule = GetModuleHandleW(std::ptr::null());
        if hmodule.is_null() {
            return;
        }
        // Resource ID 1 matches `packaging/windows/portview.rc` (`1 ICON ...`).
        let icon = LoadIconW(hmodule, 1 as *const u16);
        if icon.is_null() {
            return;
        }
        if let Some(hwnd) = hwnd_of(window) {
            SendMessageW(
                hwnd,
                WM_SETICON,
                1,
                icon as winapi::shared::minwindef::LPARAM,
            );
            SendMessageW(
                hwnd,
                WM_SETICON,
                0,
                icon as winapi::shared::minwindef::LPARAM,
            );
        }
    }
}

#[cfg(target_os = "linux")]
fn x11_window_id(window: &Window) -> Option<u32> {
    match raw_handle_of(window)? {
        RawWindowHandle::Xlib(h) => Some(h.window as u32),
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn hide_linux(window: &mut Window, _from_wayland_fallback: bool) {
    if let Some(xid) = x11_window_id(window) {
        use x11rb::connection::Connection as _;
        use x11rb::protocol::xproto::ConnectionExt as _;
        if let Ok((conn, _)) = x11rb::connect(None) {
            let _ = conn.unmap_window(xid);
            let _ = conn.flush();
            return;
        }
    }
    // Wayland cannot programmatically hide a toplevel without compositor support;
    // minimize is the closest native equivalent.
    window.minimize_window();
}

#[cfg(target_os = "linux")]
fn show_linux(window: &mut Window) {
    if let Some(xid) = x11_window_id(window) {
        use x11rb::connection::Connection as _;
        use x11rb::protocol::xproto::ConnectionExt as _;
        if let Ok((conn, _)) = x11rb::connect(None) {
            let _ = conn.map_window(xid);
            let _ = conn.flush();
        }
    }
}

#[cfg(target_os = "linux")]
pub fn set_linux_window_icon(window: &Window) {
    let _ = window;
}
