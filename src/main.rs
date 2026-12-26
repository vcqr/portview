//! PortView — network connection monitor, native Rust GPUI port.
//! Faithfully replicates PortView 0.0.7 (Tauri 2 + Vue 3 original).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

extern crate gpui_kit as gpui;
#[cfg(target_os = "macos")]
#[macro_use]
extern crate objc;

mod app;
mod backend;
mod drawer;
mod dropdown;
mod format;
mod icon;
#[cfg(test)]
mod locales_test;
mod overlays;
mod platform;
mod settings;
mod single_instance;
mod state;
mod table;
mod theme;
mod tray;
mod ui_common;

use std::sync::atomic::Ordering;

use gpui_kit::{
    AppContext as _, TitlebarOptions, WindowBounds, WindowOptions, application, init, open_window,
    px, size,
};

rust_i18n::i18n!("locales", fallback = "zh");

fn main() {
    // 1. Single-instance guard: second launch asks the first instance to show its
    // window and exits immediately without creating any UI.
    if !single_instance::acquire_or_activate() {
        std::process::exit(0);
    }

    // 2. Preload original-format settings and sync atomic flags.
    let initial_settings = settings::load_settings();
    settings::SHOW_NET.store(initial_settings.show_net, Ordering::Relaxed);
    settings::CLOSE_TO_QUIT.store(initial_settings.close_to_quit, Ordering::Relaxed);
    let _ = settings::settings_dir();

    application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            init(cx);
            app::bind_app_keys(cx);
            platform::set_app_dock_icon();

            let bounds = gpui::Bounds::centered(None, size(px(1280.), px(768.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("PortView".into()),
                    ..Default::default()
                }),
                // Original tauri.conf.json: visible=false, then frontend shows
                // once theme is applied to avoid white flash.
                show: false,
                focus: true,
                is_resizable: true,
                is_minimizable: true,
                window_min_size: None, // Original has no minWidth/minHeight.
                icon: platform::initial_linux_window_icon(),
                ..Default::default()
            };

            let open_task = open_window(options, cx, |window, cx| {
                window.on_window_should_close(cx, |window, _cx| {
                    if tray::close_to_quit() {
                        // CloseRequested with close_to_quit=true closes and exits.
                        std::process::exit(0);
                    }
                    // Default: prevent close and hide window to tray.
                    platform::hide_window(window);
                    false
                });
                #[cfg(target_os = "windows")]
                platform::set_win32_window_icon(window);
                cx.new(|cx| app::PortViewApp::new(window, cx))
            });

            // open_window returns an async Task (dropping cancels it!). Await it,
            // then create tray and reveal the themed window.
            cx.spawn(async move |cx| {
                match open_task.await {
                    Ok((window_handle, app_entity)) => {
                        cx.update(|app_cx| {
                            tray::init(initial_settings.show_net, initial_settings.close_to_quit);
                            tray::spawn_event_loop(app_entity, window_handle, app_cx);
                            // Show + unminimize + focus after theme is ready.
                            platform::show_any_window(window_handle, app_cx);
                        });
                    }
                    Err(err) => {
                        eprintln!("Failed to open PortView window: {}", err);
                        cx.update(|app_cx| app_cx.quit());
                    }
                }
            })
            .detach();
        });
}
