//! System tray integration ported from `src-tauri/src/lib.rs`.
//!
//! Tray menu labels are intentionally hard-coded in Chinese and never change
//! with UI locale (exact original behavior).

use std::cell::RefCell;
use std::sync::atomic::Ordering;
use std::time::Duration;

use tray_icon::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tray_icon::{TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::app::PortViewApp;
use crate::platform;
use crate::settings::{self, CLOSE_TO_QUIT, SHOW_NET};
use crate::single_instance;

thread_local! {
    static TRAY: RefCell<Option<TrayHandles>> = const { RefCell::new(None) };
}

struct TrayHandles {
    _tray: TrayIcon,
    show_net_item: CheckMenuItem,
    close_quit_item: CheckMenuItem,
    #[allow(dead_code)]
    autostart_item: CheckMenuItem,
}

/// Whether closing the window should exit the app (false = hide to tray).
pub fn close_to_quit() -> bool {
    CLOSE_TO_QUIT.load(Ordering::Relaxed)
}

fn load_icon() -> Option<tray_icon::Icon> {
    let png = include_bytes!("../assets/icon.png");
    let img = image::load_from_memory(png).ok()?.into_rgba8();
    let resized = image::imageops::resize(&img, 32, 32, image::imageops::FilterType::Lanczos3);
    #[cfg(target_os = "macos")]
    let scale = 2.0;
    #[cfg(not(target_os = "macos"))]
    let scale = 1.0;
    tray_icon::Icon::from_rgba_with_scale(resized.into_raw(), 32, 32, scale).ok()
}

/// Build the tray icon and menu. Synchronizes atomic flags with initial
/// settings (fixes restart mismatch where checkbox was right but behavior wrong).
pub fn init(show_net_checked: bool, close_quit_checked: bool) {
    CLOSE_TO_QUIT.store(close_quit_checked, Ordering::Relaxed);
    SHOW_NET.store(show_net_checked, Ordering::Relaxed);

    let show_item = MenuItem::with_id("show", "显示 PortView", true, None);
    let show_net_item =
        CheckMenuItem::with_id("show_net", "显示网络流量", true, show_net_checked, None);
    let close_quit_item = CheckMenuItem::with_id(
        "close_quit",
        "关闭窗口即退出",
        true,
        close_quit_checked,
        None,
    );

    let autostart_checked = autostart_is_enabled().unwrap_or(false);
    let autostart_item =
        CheckMenuItem::with_id("autostart", "开机自启", true, autostart_checked, None);
    let quit_item = MenuItem::with_id("quit", "退出", true, None);

    let menu = Menu::new();
    let _ = menu.append_items(&[
        &show_item,
        &show_net_item,
        &close_quit_item,
        &autostart_item,
        &PredefinedMenuItem::separator(),
        &quit_item,
    ]);

    let mut builder = TrayIconBuilder::new()
        .with_id("portview-tray")
        .with_tooltip("PortView")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false);

    if let Some(icon) = load_icon() {
        builder = builder.with_icon(icon);
    }

    match builder.build() {
        Ok(tray) => {
            TRAY.with(|cell| {
                *cell.borrow_mut() = Some(TrayHandles {
                    _tray: tray,
                    show_net_item,
                    close_quit_item,
                    autostart_item,
                });
            });
        }
        Err(err) => eprintln!("Failed to create tray icon: {}", err),
    }
}

pub fn set_show_net_checked(enabled: bool) {
    SHOW_NET.store(enabled, Ordering::Relaxed);
    TRAY.with(|cell| {
        if let Some(tray) = cell.borrow().as_ref() {
            tray.show_net_item.set_checked(enabled);
        }
    });
}

pub fn set_close_to_quit_checked(enabled: bool) {
    CLOSE_TO_QUIT.store(enabled, Ordering::Relaxed);
    TRAY.with(|cell| {
        if let Some(tray) = cell.borrow().as_ref() {
            tray.close_quit_item.set_checked(enabled);
        }
    });
}

fn auto_launcher() -> Result<auto_launch::AutoLaunch, auto_launch::Error> {
    let exe = std::env::current_exe()?;
    let launcher = auto_launch::AutoLaunchBuilder::new()
        .set_app_name("portview")
        .set_app_path(&exe.to_string_lossy())
        .set_macos_launch_mode(auto_launch::MacOSLaunchMode::LaunchAgent)
        .set_args(&[] as &[&str])
        .build()?;
    Ok(launcher)
}

fn autostart_is_enabled() -> Result<bool, Box<dyn std::error::Error>> {
    let launcher = auto_launcher()?;
    Ok(launcher.is_enabled()?)
}

/// Original `toggle_autostart`: toggles based on system `is_enabled`, ignores
/// enable/disable errors (`let _ =`), and leaves the menu item's own toggle.
fn toggle_autostart() {
    if let Ok(launcher) = auto_launcher() {
        if launcher.is_enabled().unwrap_or(false) {
            let _ = launcher.disable();
        } else {
            let _ = launcher.enable();
        }
    }
}

/// Poll tray menu/tray-icon channels and single-instance activation requests on
/// GPUI's main executor so all GPUI state mutations happen on the main thread.
pub fn spawn_event_loop(
    app: gpui::Entity<PortViewApp>,
    window: gpui::AnyWindowHandle,
    cx: &mut gpui::App,
) {
    cx.spawn(async move |cx| {
        loop {
            while let Ok(event) = tray_icon::menu::MenuEvent::receiver().try_recv() {
                match event.id().as_ref() {
                    "show" => show_window(&window, cx),
                    "show_net" => {
                        // Original negates the internal atomic and writes settings.
                        let enabled = !SHOW_NET.load(Ordering::Relaxed);
                        settings::update_setting(Some(enabled), None);
                        set_show_net_checked(enabled);
                        app.update(cx, |app, app_cx| {
                            app.set_show_net_traffic_from_tray(enabled, app_cx);
                            app_cx.notify();
                        });
                    }
                    "close_quit" => {
                        let enabled = !CLOSE_TO_QUIT.load(Ordering::Relaxed);
                        settings::update_setting(None, Some(enabled));
                        set_close_to_quit_checked(enabled);
                    }
                    "autostart" => toggle_autostart(),
                    "quit" => {
                        // Like Tauri `app.exit(0)`, bypass CloseRequested interception.
                        std::process::exit(0);
                    }
                    _ => {}
                }
            }

            while let Ok(event) = TrayIconEvent::receiver().try_recv() {
                if matches!(
                    event,
                    TrayIconEvent::Click {
                        button: tray_icon::MouseButton::Left,
                        button_state: tray_icon::MouseButtonState::Up,
                        ..
                    } | TrayIconEvent::DoubleClick { .. }
                ) {
                    show_window(&window, cx);
                }
            }

            if single_instance::poll_activation_request() {
                show_window(&window, cx);
            }

            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
        }
    })
    .detach();
}

fn show_window(window: &gpui::AnyWindowHandle, cx: &mut gpui::AsyncApp) {
    let handle = *window;
    cx.update(|app_cx| {
        platform::show_any_window(handle, app_cx);
    });
}
