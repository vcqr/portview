//! PortViewApp — async task orchestration, toolbar, status bar and root render.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AppContext as _, Bounds, ClipboardItem, Context, Div, Entity, FocusHandle, Focusable as _,
    FontWeight, Hsla, InteractiveElement, IntoElement, KeyBinding, MouseButton, MouseMoveEvent,
    ParentElement, Render, ScrollEvent, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Task, UniformListScrollHandle, Window,
    deferred, div, point, px,
};
use gpui_kit::component::{
    ActiveTheme as _,
    input::{InputEvent, InputState},
};
use rust_i18n::t;

use crate::backend;
use crate::format::{format_bytes, format_locale_time, format_speed};
use crate::settings;
use crate::state::{
    AppState, DropdownKind, RowConnection, SortColumn, ToastKind, process_id_for_action,
};
use crate::table::ColResizeDrag;
use crate::theme::{Palette, apply_component_theme, radius_sm, white};
use crate::ui_common::{
    ICON_MOON, ICON_REFRESH_CW, ICON_SUN, ICON_WAYPOINTS, control_input, icon, text_tooltip,
};

static SEED_COUNTER: AtomicU64 = AtomicU64::new(0x9E3779B97F4A7C15);

fn initial_seed() -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    nanos
        ^ SEED_COUNTER.fetch_add(0x9E3779B97F4A7C15, Ordering::Relaxed)
        ^ (std::process::id() as u64)
}

enum OpenFolderOutcome {
    Opened,
    EmptyPath,
}

gpui::actions!(portview, [OpenDropdownFromTrigger, LineageActivate]);

/// Register keyboard bindings aligned with original capture/bubble behavior.
/// GPUI routes arrows/Enter/Esc through KeyBinding -> Action on desktop OSes.
pub fn bind_app_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        KeyBinding::new(
            "down",
            OpenDropdownFromTrigger,
            Some("PortViewDropdownTrigger"),
        ),
        KeyBinding::new(
            "enter",
            OpenDropdownFromTrigger,
            Some("PortViewDropdownTrigger"),
        ),
        KeyBinding::new(
            "space",
            OpenDropdownFromTrigger,
            Some("PortViewDropdownTrigger"),
        ),
        KeyBinding::new("enter", LineageActivate, Some("PortViewLineageNode")),
    ]);
}

pub struct PortViewApp {
    pub(crate) state: AppState,

    pub(crate) search_input: Entity<InputState>,
    pub(crate) port_input: Entity<InputState>,
    pub(crate) trace_input: Entity<InputState>,

    pub(crate) dropdown_focus: [FocusHandle; 3],
    pub(crate) dropdown_trigger_bounds: [Rc<RefCell<Bounds<gpui::Pixels>>>; 3],
    pub(crate) dropdown_scroll: [ScrollHandle; 3],

    pub(crate) table_x_scroll: ScrollHandle,
    pub(crate) table_list_scroll: UniformListScrollHandle,
    pub(crate) drawer_scroll: ScrollHandle,
    pub(crate) cmd_scroll: ScrollHandle,
    pub(crate) path_scroll: ScrollHandle,

    pub(crate) col_resize: Option<ColResizeDrag>,
    pub(crate) drawer_resizing: bool,
    pub(crate) shimmer_phase: f32,
    pub(crate) shimmer_task: Option<Task<()>>,

    pub(crate) auto_refresh_task: Option<Task<()>>,
    pub(crate) net_rate_task: Option<Task<()>>,
    pub(crate) search_debounce_task: Option<Task<()>>,
    pub(crate) details_poll_task: Option<Task<()>>,
    pub(crate) copied_reset_task: Option<Task<()>>,
    pub(crate) scroll_anim_task: Option<Task<()>>,

    pub(crate) _subscriptions: Vec<Subscription>,
}

impl PortViewApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // 1. Locale: `localStorage.getItem('locale') || 'zh'` (default zh, no system probe).
        let initial_locale = settings::initial_locale_raw();
        rust_i18n::set_locale(&initial_locale);
        if settings::local_storage_get("locale").as_deref() == Some("zh")
            || settings::local_storage_get("locale").as_deref() == Some("en")
        {
            let saved = settings::local_storage_get("locale").unwrap_or_else(|| "zh".into());
            rust_i18n::set_locale(&saved);
        }

        // 2. Theme: localStorage["theme"] or system appearance, then immediate persist.
        let is_dark = match settings::local_storage_get("theme") {
            Some(saved) if !saved.is_empty() => saved == "dark",
            _ => cx.theme().mode.is_dark(),
        };
        apply_component_theme(is_dark, cx);
        settings::local_storage_set("theme", if is_dark { "dark" } else { "light" });

        // 3. Inputs (clean_on_escape=false so Esc closes drawer like browser).
        let search_input = cx.new(|cx| {
            let mut s =
                InputState::new(window, cx).placeholder(t!("menu.searchPlaceholder").to_string());
            s.set_clean_on_escape(false);
            s.set_context_menu_enabled(false);
            s
        });
        let port_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx)
                .placeholder(t!("menu.localPortPlaceholder").to_string());
            s.set_clean_on_escape(false);
            s.set_context_menu_enabled(false);
            s
        });
        let trace_input = cx.new(|cx| {
            let mut s =
                InputState::new(window, cx).placeholder(t!("menu.tracePlaceholder").to_string());
            s.set_clean_on_escape(false);
            s.set_context_menu_enabled(false);
            s
        });

        let dropdown_focus = std::array::from_fn(|_| cx.focus_handle());

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe_in(
            &search_input,
            window,
            |this, _, ev: &InputEvent, _window, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.state.search_process_name = this.search_input.read(cx).value().to_string();
                    this.apply_local_filters_now(cx);
                    this.schedule_search_refetch(cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &port_input,
            window,
            |this, _, ev: &InputEvent, _window, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.state.search_local_port = this.port_input.read(cx).value().to_string();
                    this.apply_local_filters_now(cx);
                    this.schedule_search_refetch(cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &trace_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.submit_trace(window, cx);
                }
            },
        ));
        subscriptions.push(cx.observe_window_bounds(window, |this, _window, cx| {
            if this.state.close_dropdown() {
                cx.notify();
            }
        }));

        let mut drawer_width = settings::initial_drawer_width();
        let vw: f64 = window.viewport_size().width.into();
        let max_drawer_w = (vw * settings::DRAWER_MAX_RATIO).max(settings::DRAWER_MIN_WIDTH);
        if drawer_width > max_drawer_w {
            drawer_width = max_drawer_w;
            settings::local_storage_set("drawerWidth", &drawer_width.to_string());
        }

        // Equivalent to DropdownSelect document-level capture keydown listener:
        // runs before keymap/action handlers. When dropdown is open, Esc only
        // closes the dropdown and stops propagation to drawer handling.
        let weak_for_keys = cx.entity().downgrade();
        subscriptions.push(cx.intercept_keystrokes(move |event, window, cx| {
            let key = event.keystroke.key.as_str();
            if !matches!(key, "escape" | "down" | "up" | "enter") {
                return;
            }
            let is_dropdown_open = weak_for_keys
                .read_with(cx, |this, _| this.state.open_dropdown.is_some())
                .unwrap_or(false);
            let is_drawer_open = weak_for_keys
                .read_with(cx, |this, _| this.state.show_process_details)
                .unwrap_or(false);
            let should_handle = match key {
                "escape" => is_dropdown_open || is_drawer_open,
                "down" | "up" | "enter" => is_dropdown_open,
                _ => false,
            };
            if !should_handle {
                return;
            }
            window.prevent_default();
            cx.stop_propagation();
            let key_owned = key.to_string();
            let _ = weak_for_keys.update(cx, |this, cx| match key_owned.as_str() {
                "down" | "up" => {
                    if this.state.open_dropdown.is_some() {
                        this.step_dropdown_active(key_owned == "down", window, cx);
                    }
                }
                "enter" => {
                    if this.state.open_dropdown.is_some() {
                        this.confirm_dropdown_active(window, cx);
                    }
                }
                "escape" => {
                    if this.state.close_dropdown() {
                        cx.notify();
                    } else if this.state.show_process_details {
                        this.close_process_drawer(window, cx);
                    }
                }
                _ => {}
            });
        }));

        let mut app = Self {
            state: AppState::new(is_dark, drawer_width, initial_seed()),
            search_input,
            port_input,
            trace_input,
            dropdown_focus,
            dropdown_trigger_bounds: std::array::from_fn(|_| {
                Rc::new(RefCell::new(Bounds::default()))
            }),
            dropdown_scroll: std::array::from_fn(|_| ScrollHandle::new()),
            table_x_scroll: ScrollHandle::new(),
            table_list_scroll: UniformListScrollHandle::new(),
            drawer_scroll: ScrollHandle::new(),
            cmd_scroll: ScrollHandle::new(),
            path_scroll: ScrollHandle::new(),
            col_resize: None,
            drawer_resizing: false,
            shimmer_phase: 0.0,
            shimmer_task: None,
            auto_refresh_task: None,
            net_rate_task: None,
            search_debounce_task: None,
            details_poll_task: None,
            copied_reset_task: None,
            scroll_anim_task: None,
            _subscriptions: subscriptions,
        };

        // 4. Mount startup sequence (App.vue onMounted).
        app.load_connections(window, cx);
        app.set_show_net_traffic(true, cx);
        let settings_now = settings::load_settings();
        app.set_show_net_traffic(settings_now.show_net, cx);

        app
    }

    // ==================== 筛选与搜索防抖 ====================

    pub(crate) fn apply_local_filters_now(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    pub(crate) fn set_protocol_filter(
        &mut self,
        protocol: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.filter_protocol = protocol;
        self.apply_local_filters_now(cx);
        self.load_connections(window, cx);
    }

    fn schedule_search_refetch(&mut self, cx: &mut Context<Self>) {
        self.search_debounce_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(settings_dur_debounce())
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.load_connections(window, cx);
            });
        }));
    }

    // ==================== 连接加载与差分 ====================

    pub(crate) fn load_connections(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(task) = self.begin_load_task(cx) {
            task.detach();
        } else {
            let _ = window;
        }
    }

    /// Checks `is_loading` and starts the request atomically. The returned Task
    /// MUST be awaited or `.detach()`ed by the caller (never dropped).
    fn begin_load_task(&mut self, cx: &mut Context<Self>) -> Option<Task<()>> {
        if !self.state.begin_load() {
            return None;
        }
        self.shimmer_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
                let keep = this
                    .update(cx, |this, cx| {
                        let still_loading_skeleton =
                            this.state.is_loading && this.state.displayed_connections().is_empty();
                        if still_loading_skeleton {
                            this.shimmer_phase = (this.shimmer_phase + 0.04) % 1.4;
                            cx.notify();
                        }
                        still_loading_skeleton
                    })
                    .unwrap_or(false);
                if !keep {
                    return;
                }
            }
        }));
        cx.notify();

        Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async { backend::get_connections() })
                .await;

            let _ = this.update_in(cx, |this, _window, cx| match result {
                Ok(snapshot) => {
                    let applied =
                        this.state
                            .apply_snapshot(snapshot, Instant::now(), format_locale_time());
                    if !applied.changed_logs.is_empty() {
                        println!(
                            "{}:",
                            t!(
                                "alerts.connectionStateChanged",
                                count = applied.changed_logs.len().to_string()
                            )
                        );
                        for item in &applied.changed_logs {
                            println!(
                                "  {} {}:{} -> {}:{} [{} -> {}]",
                                item.protocol,
                                item.local_addr,
                                item.local_port,
                                item.remote_addr,
                                item.remote_port,
                                item.old_state,
                                item.new_state
                            );
                        }
                    }
                    if applied.should_schedule_purge_timer {
                        this.schedule_deleted_purge_timer(cx);
                    }
                    cx.notify();
                }
                Err(err) => {
                    eprintln!("Failed to get connections: {}", err);
                    if this.state.finish_load_failure() {
                        this.state.show_message_box(
                            t!("alerts.dialogTitle").to_string(),
                            t!("alerts.getConnectionsFailed", error = err).to_string(),
                        );
                    }
                    cx.notify();
                }
            });
        }))
    }

    /// Original non-deduped `setTimeout(purgeExpiredDeletedConnections, 5100)`:
    /// each call schedules an independent timer that is never cancelled by
    /// later loads, and removes only individually expired entries.
    fn schedule_deleted_purge_timer(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(crate::state::DELETED_PURGE_TIMER_DELAY)
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.state.purge_expired_deleted(Instant::now()) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ==================== 网速轮询（独立 1s，由托盘开关控制） ====================

    pub(crate) fn set_show_net_traffic(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.state.show_net_traffic = enabled;
        if enabled {
            self.refresh_net_rate_once(cx);
            if self.net_rate_task.is_none() {
                self.net_rate_task = Some(cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_secs(1)).await;
                        let rate = cx
                            .background_executor()
                            .spawn(async { backend::get_net_rate() })
                            .await;
                        let ok = this
                            .update(cx, |this, cx| {
                                this.state.net_rate = rate;
                                cx.notify();
                            })
                            .is_ok();
                        if !ok {
                            return;
                        }
                    }
                }));
            }
        } else {
            self.net_rate_task = None;
        }
        cx.notify();
    }

    pub(crate) fn set_show_net_traffic_from_tray(&mut self, enabled: bool, cx: &mut Context<Self>) {
        // Persistence is handled by tray toggle (settings.json); frontend just
        // updates display flag and net rate polling like `show-net-changed`.
        self.set_show_net_traffic(enabled, cx);
    }

    fn refresh_net_rate_once(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let rate = cx
                .background_executor()
                .spawn(async { backend::get_net_rate() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.state.net_rate = rate;
                cx.notify();
            });
        })
        .detach();
    }

    // ==================== 自动刷新（固定周期 setInterval + isLoading 跳过） ====================

    pub(crate) fn toggle_auto_refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_auto_refresh(!self.state.auto_refresh, window, cx);
    }

    fn set_auto_refresh(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.state.auto_refresh = enabled;
        if enabled {
            self.restart_auto_refresh_timer(window, cx);
        } else {
            self.auto_refresh_task = None;
        }
        cx.notify();
    }

    fn restart_auto_refresh_timer(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.auto_refresh_task = None;
        let period = Duration::from_secs(self.state.selected_refresh_interval.max(1));
        self.auto_refresh_task = Some(cx.spawn(async move |this, cx| {
            let mut next = Instant::now() + period;
            loop {
                let now = Instant::now();
                if next > now {
                    cx.background_executor().timer(next - now).await;
                }
                let ok = this
                    .update_in(cx, |this, window, cx| {
                        this.load_connections(window, cx);
                    })
                    .is_ok();
                if !ok {
                    return;
                }
                next += period;
                if Instant::now() > next {
                    next = Instant::now() + period;
                }
            }
        }));
    }

    pub(crate) fn change_refresh_interval(
        &mut self,
        secs: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.selected_refresh_interval = secs;
        if self.state.auto_refresh {
            self.restart_auto_refresh_timer(window, cx);
        }
        cx.notify();
    }

    // ==================== Toast（保留原非清理旧 timer 的行为） ====================

    pub(crate) fn notify_toast(
        &mut self,
        message: String,
        kind: ToastKind,
        cx: &mut Context<Self>,
    ) {
        self.state.show_notification(message, kind);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(crate::state::TOAST_DURATION)
                .await;
            let _ = this.update(cx, |this, cx| {
                this.state.dismiss_notification();
                cx.notify();
            });
        })
        .detach();
    }

    // ==================== 右键菜单与进程操作 ====================

    pub(crate) fn context_menu_show_details(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = self.state.selected_connection.clone();
        self.state.hide_context_menu();
        if let Some(row) = selected {
            self.open_process_details_for_row(&row, window, cx);
        }
    }

    pub(crate) fn context_menu_open_folder(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = self.state.selected_connection.clone();
        self.state.hide_context_menu();
        cx.notify();
        let Some(row) = selected else { return };
        let Some(pid) = process_id_for_action(&row.conn) else {
            return;
        };
        let fallback_name = row
            .conn
            .process_name
            .clone()
            .unwrap_or_else(|| "Unknown".to_string());

        cx.spawn(async move |this, cx| {
            let outcome: Result<OpenFolderOutcome, String> = cx
                .background_executor()
                .spawn(async move {
                    let details = backend::get_process_details(pid)?;
                    if details.executable_path.trim().is_empty() {
                        return Ok(OpenFolderOutcome::EmptyPath);
                    }
                    backend::open_folder(&details.executable_path)?;
                    Ok(OpenFolderOutcome::Opened)
                })
                .await;

            let _ = this.update_in(cx, |this, _window, cx| match outcome {
                Ok(OpenFolderOutcome::Opened) => {}
                Ok(OpenFolderOutcome::EmptyPath) => {
                    this.notify_toast(
                        t!("alerts.noExecutablePath", name = fallback_name).to_string(),
                        ToastKind::Info,
                        cx,
                    );
                }
                Err(err) => {
                    eprintln!("Failed to open folder: {}", err);
                    this.notify_toast(
                        t!("alerts.openFolderFailed", error = err).to_string(),
                        ToastKind::Error,
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    pub(crate) fn context_menu_kill_process(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = self.state.selected_connection.clone();
        self.state.hide_context_menu();
        if let Some(row) = selected {
            self.kill_row_process(&row, window, cx);
        }
    }

    fn kill_row_process(
        &mut self,
        row: &RowConnection,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pid) = process_id_for_action(&row.conn) else {
            return;
        };
        let fallback_name = row
            .conn
            .process_name
            .clone()
            .unwrap_or_else(|| "Unknown".to_string());

        cx.spawn(async move |this, cx| {
            let killed = cx
                .background_executor()
                .spawn(async move { backend::kill_process(pid) })
                .await;

            match killed {
                Ok(()) => {
                    // Original `await loadConnections()` then success toast:
                    // if loadConnections is busy (isLoading) it returns
                    // immediately; otherwise wait for the reload to complete.
                    let load_task = this
                        .update(cx, |this, cx| this.begin_load_task(cx))
                        .ok()
                        .flatten();
                    if let Some(task) = load_task {
                        task.await;
                    }
                    let _ = this.update(cx, |this, cx| {
                        this.notify_toast(
                            t!(
                                "alerts.processKilled",
                                name = fallback_name.clone(),
                                pid = pid.to_string()
                            )
                            .to_string(),
                            ToastKind::Success,
                            cx,
                        );
                    });
                }
                Err(err) => {
                    eprintln!("Failed to kill process: {}", err);
                    let _ = this.update(cx, |this, cx| {
                        this.notify_toast(
                            t!("alerts.processKillFailed", error = err).to_string(),
                            ToastKind::Error,
                            cx,
                        );
                    });
                }
            }
        })
        .detach();
    }

    // ==================== 详情抽屉与调用链 ====================

    pub(crate) fn open_process_details_for_row(
        &mut self,
        row: &RowConnection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if process_id_for_action(&row.conn).is_none() {
            return;
        }
        self.state.selected_connection = Some(row.clone());
        self.state.lineage_nav_history.clear();
        if let Some(pid) = row.conn.pid.filter(|p| *p != 0) {
            self.load_process_view(pid, window, cx);
        }
    }

    fn load_process_view(&mut self, pid: u32, _window: &mut Window, cx: &mut Context<Self>) {
        self.details_poll_task = None;
        let view_gen = self.state.begin_load_process_view(pid);
        self.drawer_scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();

        // Original sequence: await non-silent initial details; only on success
        // start 1s polling and kick off lineage trace.
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { backend::get_process_details(pid) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match res {
                Ok(details) => {
                    if this.state.apply_details_success(details, view_gen) {
                        this.start_details_poll_loop(pid, view_gen, cx);
                        this.load_process_lineage_task(pid, cx);
                    }
                    cx.notify();
                }
                Err(err) => {
                    if view_gen == this.state.details_view_gen && this.state.show_process_details {
                        eprintln!("Failed to get process details: {}", err);
                        let content = t!("alerts.getProcessDetailsFailed", error = err).to_string();
                        this.close_process_drawer(window, cx);
                        this.state
                            .show_message_box(t!("alerts.dialogTitle").to_string(), content);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn start_details_poll_loop(&mut self, pid: u32, view_gen: u64, cx: &mut Context<Self>) {
        self.details_poll_task = None;
        self.details_poll_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let res = cx
                    .background_executor()
                    .spawn(async move { backend::get_process_details(pid) })
                    .await;
                let stop = this
                    .update(cx, |this, cx| match res {
                        Ok(d) => {
                            let applied = this.state.apply_details_success(d, view_gen);
                            cx.notify();
                            !applied
                        }
                        Err(_) => {
                            let matched = this.state.apply_details_silent_failure(view_gen);
                            cx.notify();
                            // Silent failure sets process_gone=true and stops timer.
                            matched || !this.state.show_process_details
                        }
                    })
                    .unwrap_or(true);
                if stop {
                    return;
                }
            }
        }));
    }

    pub(crate) fn close_process_drawer(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.details_poll_task = None;
        self.state.set_process_details_visible(false);
        cx.notify();
    }

    pub(crate) fn refresh_process_details_manual(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pid) = self.state.selected_pid else {
            return;
        };
        if self.state.process_refreshing {
            return;
        }
        self.state.process_refreshing = true;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { backend::get_process_details(pid) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.state.process_refreshing = false;
                if this.state.show_process_details && this.state.selected_pid == Some(pid) {
                    match res {
                        Ok(d) => {
                            this.state.set_process_details(Some(d));
                            this.state.process_gone = false;
                        }
                        Err(_) => {
                            // Manual refresh uses silent=true -> stops timer & banner.
                            this.state.process_gone = true;
                            this.details_poll_task = None;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_process_lineage_task(&mut self, pid: u32, cx: &mut Context<Self>) {
        self.state.lineage_loading = true;
        self.state.lineage_gen = self.state.lineage_gen.wrapping_add(1);
        let lineage_gen = self.state.lineage_gen;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { backend::get_process_lineage(pid) })
                .await;
            let _ = this.update_in(cx, |this, _window, cx| match res {
                Ok(lineage) => {
                    this.state.apply_lineage_result(lineage, lineage_gen);
                    cx.notify();
                }
                Err(err) => {
                    if this.state.apply_lineage_failure(lineage_gen) {
                        eprintln!("Failed to get lineage: {}", err);
                        this.notify_toast(
                            t!("alerts.getLineageFailed", error = err).to_string(),
                            ToastKind::Error,
                            cx,
                        );
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn retrace_process_lineage(&mut self, cx: &mut Context<Self>) {
        let Some(pid) = self.state.selected_pid else {
            return;
        };
        if self.state.lineage_loading {
            return;
        }
        self.load_process_lineage_task(pid, cx);
    }

    pub(crate) fn highlight_pid_in_table(
        &mut self,
        pid: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.state.toggle_highlight_pid(pid) {
            Some(target_pid) => {
                let found = self.scroll_table_to_pid(target_pid, window, cx);
                if !found {
                    self.notify_toast(
                        t!("alerts.noConnectionsForPid").to_string(),
                        ToastKind::Info,
                        cx,
                    );
                }
                cx.notify();
            }
            None => cx.notify(),
        }
    }

    pub(crate) fn inspect_process_from_drawer(
        &mut self,
        pid: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.inspect_process_transition(pid) {
            self.load_process_view(pid, window, cx);
        }
    }

    pub(crate) fn go_back_in_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(prev) = self.state.pop_nav_history() {
            self.load_process_view(prev, window, cx);
        }
    }

    pub(crate) fn copy_drawer_text(
        &mut self,
        text: String,
        key: &'static str,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.state.copied_key = Some(key);
        // Single shared 1500ms timer that cancels the previous timer.
        self.copied_reset_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(crate::state::COPIED_DURATION)
                .await;
            let _ = this.update(cx, |this, cx| {
                this.state.copied_key = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(crate) fn open_drawer_executable_folder(&mut self) {
        if let Some(d) = self.state.process_details.as_ref()
            && !d.executable_path.is_empty()
            && let Err(err) = backend::open_folder(&d.executable_path)
        {
            // Original drawer button only logs to console, no toast.
            eprintln!("Failed to open folder: {}", err);
        }
    }

    // ==================== 菜单栏追踪（Trace） ====================

    pub(crate) fn submit_trace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.trace_input.read(cx).value().to_string();
        let Some(trimmed) = AppState::trigger_trace_submit(&raw) else {
            return; // Empty input: do nothing and keep original text.
        };
        // Non-empty: clear input immediately before async result.
        self.trace_input.update(cx, |state, cx| {
            state.set_value(SharedString::from(""), window, cx)
        });
        self.trace_target(trimmed, window, cx);
    }

    fn trace_target(&mut self, trimmed: String, _window: &mut Window, cx: &mut Context<Self>) {
        if self.state.trace_in_progress {
            return;
        }
        if !AppState::is_valid_trace_digits(&trimmed) {
            self.notify_toast(
                t!("alerts.traceInvalidInput").to_string(),
                ToastKind::Error,
                cx,
            );
            return;
        }
        self.state.trace_in_progress = true;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let (port_opt, pid_opt, _) = AppState::trace_numeric_parts(&trimmed);
            let bindings: Vec<backend::PortBinding> = match port_opt {
                Some(port) => {
                    cx.background_executor()
                        .spawn(async move { backend::get_port_bindings(port).unwrap_or_default() })
                        .await
                }
                None => Vec::new(),
            };

            if let Some(target) = AppState::choose_port_trace_target(&bindings) {
                let port_num_text = port_opt.unwrap_or(0).to_string();
                let shared_count = target.distinct_pid_count;
                let target_pid = target.pid;
                let _ = this.update_in(cx, |this, window, cx| {
                    if shared_count > 1 {
                        this.notify_toast(
                            t!(
                                "alerts.tracePortShared",
                                port = port_num_text.clone(),
                                count = shared_count.to_string(),
                                pid = target_pid.to_string()
                            )
                            .to_string(),
                            ToastKind::Info,
                            cx,
                        );
                    }
                    this.state.lineage_nav_history.clear();
                    this.state.selected_connection = None;
                    this.load_process_view(target_pid, window, cx);
                    this.state.trace_in_progress = false;
                    cx.notify();
                });
                return;
            }

            match pid_opt {
                Some(pid) => {
                    let precheck = cx
                        .background_executor()
                        .spawn(async move { backend::get_process_details(pid) })
                        .await;
                    let input_text = trimmed.clone();
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.state.trace_in_progress = false;
                        match precheck {
                            Ok(_) => {
                                this.state.lineage_nav_history.clear();
                                this.state.selected_connection = None;
                                this.load_process_view(pid, window, cx);
                            }
                            Err(_) => {
                                this.notify_toast(
                                    t!("alerts.traceNotFound", input = input_text).to_string(),
                                    ToastKind::Error,
                                    cx,
                                );
                            }
                        }
                        cx.notify();
                    });
                }
                None => {
                    let input_text = trimmed.clone();
                    let _ = this.update(cx, |this, cx| {
                        this.state.trace_in_progress = false;
                        this.notify_toast(
                            t!("alerts.traceNotFound", input = input_text).to_string(),
                            ToastKind::Error,
                            cx,
                        );
                    });
                }
            }
        })
        .detach();
    }

    // ==================== 语言与主题 ====================

    pub(crate) fn change_language(
        &mut self,
        code: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        rust_i18n::set_locale(code);
        settings::local_storage_set("locale", code);

        self.search_input.update(cx, |s, cx| {
            s.set_placeholder(t!("menu.searchPlaceholder").to_string(), window, cx);
        });
        self.port_input.update(cx, |s, cx| {
            s.set_placeholder(t!("menu.localPortPlaceholder").to_string(), window, cx);
        });
        self.trace_input.update(cx, |s, cx| {
            s.set_placeholder(t!("menu.tracePlaceholder").to_string(), window, cx);
        });

        cx.refresh_windows();
        cx.notify();
    }

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        let new_dark = !self.state.is_dark_mode;
        self.state.is_dark_mode = new_dark;
        apply_component_theme(new_dark, cx);
        settings::local_storage_set("theme", if new_dark { "dark" } else { "light" });
        cx.refresh_windows();
        cx.notify();
    }

    // ==================== 根拖拽与浮层事件 ====================

    pub(crate) fn handle_root_mouse_move(
        &mut self,
        ev: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mouse_x: f32 = ev.position.x.into();
        if let Some(drag) = self.col_resize.as_mut() {
            let delta = mouse_x - drag.start_x;
            if delta.abs() > 1.5 {
                drag.moved = true;
            }
            if drag.moved {
                let col_ix = drag.col_ix;
                let new_w = drag.start_width + delta;
                self.state.set_column_width(col_ix, new_w);
                cx.notify();
            }
        } else if self.drawer_resizing {
            let vw: f32 = window.viewport_size().width.into();
            let width = settings::clamp_drawer_drag_width((vw - mouse_x) as f64, vw as f64);
            self.state.drawer_width = width;
            settings::local_storage_set("drawerWidth", &width.to_string());
            cx.notify();
        }
    }

    pub(crate) fn end_root_drags(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.col_resize.take() {
            // Original `th @mousedown` resize start doesn't stop click bubbling:
            // a click on the handle without dragging triggers header sort too.
            if !drag.moved
                && let Some(col) = SortColumn::from_index(drag.col_ix)
            {
                self.state.toggle_sort(col);
            }
            cx.notify();
        }
        if self.drawer_resizing {
            self.drawer_resizing = false;
            cx.notify();
        }
    }

    // ==================== 工具栏与状态栏 ====================

    fn render_toolbar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let palette = Palette::new(self.state.is_dark_mode);

        let search_focused = self.search_input.focus_handle(cx).is_focused(window);
        let port_focused = self.port_input.focus_handle(cx).is_focused(window);
        let trace_focused = self.trace_input.focus_handle(cx).is_focused(window);

        // ---- Cluster 1: protocol + state ----
        let mut segmented = div()
            .flex()
            .h(px(28.))
            .border_1()
            .border_color(palette.border_strong)
            .rounded(radius_sm())
            .overflow_hidden();
        let protos: [(&'static str, &str); 3] = [
            ("all", "menu.protocolAll"),
            ("TCP", "menu.protocolTCP"),
            ("UDP", "menu.protocolUDP"),
        ];
        for (ix, (val, key)) in protos.iter().enumerate() {
            let proto_val: &'static str = val;
            let label_key: &'static str = key;
            let active = self.state.filter_protocol == proto_val;
            let mut btn = div()
                .id(("proto-btn", ix))
                .h_full()
                .px(px(9.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .cursor_pointer()
                .whitespace_nowrap()
                .bg(if active {
                    palette.accent
                } else {
                    palette.bg_panel
                })
                .text_color(if active { white() } else { palette.text_2 })
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                });
            if ix > 0 {
                btn = btn.border_l_1().border_color(palette.border);
            }
            if !active {
                btn = btn.hover(move |s| s.bg(palette.bg_hover).text_color(palette.text_1));
            }
            btn = btn.child(t!(label_key).to_string()).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.set_protocol_filter(proto_val, window, cx);
                }),
            );
            segmented = segmented.child(btn);
        }

        let c1 = cluster(true, &palette)
            .child(
                group()
                    .child(toolbar_label(t!("menu.protocol").to_string(), &palette))
                    .child(segmented),
            )
            .child(
                group()
                    .child(toolbar_label(t!("menu.state").to_string(), &palette))
                    .child(self.render_dropdown_trigger(DropdownKind::State, 96.0, window, cx)),
            );

        // ---- Cluster 2: process name + local port ----
        let c2 = cluster(false, &palette)
            .child(
                group()
                    .child(toolbar_label(
                        t!("menu.searchProcess").to_string(),
                        &palette,
                    ))
                    .child(control_input(
                        &self.search_input,
                        108.0,
                        &palette,
                        false,
                        search_focused,
                    )),
            )
            .child(
                group()
                    .child(toolbar_label(
                        t!("menu.searchLocalPort").to_string(),
                        &palette,
                    ))
                    .child(control_input(
                        &self.port_input,
                        90.0,
                        &palette,
                        false,
                        port_focused,
                    )),
            );

        // ---- Cluster 3: trace ----
        let trace_btn = control_button(
            "trace-submit",
            Some(icon(ICON_WAYPOINTS, 13., palette.text_1)),
            t!("menu.traceButton").to_string(),
            BtnTone::Normal,
            &palette,
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| this.submit_trace(window, cx)),
        );
        let c3 = cluster(false, &palette).child(
            group()
                .child(toolbar_label(t!("menu.trace").to_string(), &palette))
                .child(control_input(
                    &self.trace_input,
                    84.0,
                    &palette,
                    true,
                    trace_focused,
                ))
                .child(trace_btn),
        );

        // ---- Cluster 4: auto refresh ----
        let auto_on = self.state.auto_refresh;
        let refresh_icon = if auto_on {
            icon(ICON_REFRESH_CW, 13., palette.success).with_timed_transformation(
                gpui::TimedTransformation::rotation(
                    Duration::from_millis(1200),
                    gpui::Transformation::default(),
                ),
            )
        } else {
            icon(ICON_REFRESH_CW, 13., palette.text_1)
        };
        let refresh_btn = control_button(
            "refresh-toggle-btn",
            Some(refresh_icon),
            t!(if auto_on {
                "menu.refreshStop"
            } else {
                "menu.refreshStart"
            })
            .to_string(),
            if auto_on {
                BtnTone::AutoRefreshActive
            } else {
                BtnTone::Normal
            },
            &palette,
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| this.toggle_auto_refresh(window, cx)),
        );
        let c4 = cluster(false, &palette).child(
            group()
                .child(toolbar_label(t!("menu.autoRefresh").to_string(), &palette))
                .child(refresh_btn)
                .child(self.render_dropdown_trigger(DropdownKind::Interval, 68.0, window, cx)),
        );

        // ---- Cluster 5: language + theme + about ----
        let theme_icon_path = if self.state.is_dark_mode {
            ICON_SUN
        } else {
            ICON_MOON
        };
        let theme_title = t!(if self.state.is_dark_mode {
            "menu.lightTheme"
        } else {
            "menu.darkTheme"
        })
        .to_string();
        let theme_btn = div()
            .id("theme-toggle-btn")
            .w(px(28.))
            .h(px(28.))
            .flex_shrink_0()
            .border_1()
            .border_color(palette.border_strong)
            .rounded(radius_sm())
            .bg(palette.bg_panel)
            .text_color(palette.text_2)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |s| {
                s.border_color(palette.accent)
                    .bg(palette.accent_weak)
                    .text_color(palette.accent)
            })
            .tooltip(text_tooltip(theme_title))
            .child(icon(theme_icon_path, 15., palette.text_2))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.toggle_theme(cx)),
            );

        let about_btn = control_button(
            "about-btn",
            None,
            t!("menu.about").to_string(),
            BtnTone::Normal,
            &palette,
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.state.show_about = true;
                this.state.hide_context_menu();
                cx.notify();
            }),
        );

        let c5 = cluster(false, &palette)
            .child(
                group()
                    .child(toolbar_label(t!("menu.language").to_string(), &palette))
                    .child(self.render_dropdown_trigger(DropdownKind::Lang, 84.0, window, cx)),
            )
            .child(group().child(theme_btn).child(about_btn));

        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_y(px(6.))
            .px(px(8.))
            .py(px(7.))
            .bg(palette.bg_panel)
            .border_b_1()
            .border_color(palette.border)
            .flex_shrink_0()
            .child(c1)
            .child(c2)
            .child(c3)
            .child(c4)
            .child(c5)
    }

    fn render_status_bar(&self, palette: &Palette) -> Div {
        let s = &self.state.stats;
        let mut bar = div()
            .w_full()
            .flex()
            .items_center()
            .flex_nowrap()
            .overflow_hidden()
            .px(px(12.))
            .py(px(4.))
            .min_h(px(26.))
            .text_size(px(12.))
            .bg(palette.bg_panel)
            .border_t_1()
            .border_color(palette.border)
            .text_color(palette.text_2)
            .flex_shrink_0();

        bar = bar
            .child(stat_item(
                t!("statusBar.totalConnections").to_string(),
                s.total.to_string(),
                palette.text_1,
                false,
                palette,
            ))
            .child(stat_item(
                t!("statusBar.tcpConnections").to_string(),
                s.tcp.to_string(),
                palette.chart_blue,
                true,
                palette,
            ))
            .child(stat_item(
                t!("statusBar.udpConnections").to_string(),
                s.udp.to_string(),
                palette.chart_orange,
                true,
                palette,
            ))
            .child(stat_item(
                t!("statusBar.established").to_string(),
                s.established.to_string(),
                palette.chart_green,
                true,
                palette,
            ))
            .child(stat_item(
                t!("statusBar.listen").to_string(),
                s.listen.to_string(),
                palette.chart_cyan,
                true,
                palette,
            ))
            .child(stat_item(
                t!("statusBar.wait").to_string(),
                s.time_wait.to_string(),
                palette.chart_yellow,
                true,
                palette,
            ))
            .child(stat_item(
                t!("statusBar.closeWait").to_string(),
                s.close_wait.to_string(),
                palette.chart_rose,
                true,
                palette,
            ))
            .child(stat_item(
                t!("statusBar.other").to_string(),
                s.other.to_string(),
                palette.chart_violet,
                true,
                palette,
            ))
            .child(stat_item(
                t!("statusBar.kernel").to_string(),
                s.kernel.to_string(),
                palette.danger,
                true,
                palette,
            ));

        // Flex spacer (spacer is NOT `.status-item`, so next item has no left border).
        bar = bar.child(div().flex_1().min_w(px(12.)));

        if self.state.show_net_traffic {
            bar = bar
                .child(net_stat_item(
                    "↓",
                    format_speed(self.state.net_rate.down_bps),
                    self.state.net_rate.total_down,
                    palette.chart_green,
                    false,
                    palette,
                ))
                .child(net_stat_item(
                    "↑",
                    format_speed(self.state.net_rate.up_bps),
                    self.state.net_rate.total_up,
                    palette.chart_blue,
                    true,
                    palette,
                ));
        }

        bar = bar.child(stat_item(
            t!("statusBar.lastUpdate").to_string(),
            self.state.last_update.clone(),
            palette.text_1,
            true,
            palette,
        ));

        // Rendered ONLY when auto refresh is enabled (v-if on refreshInterval).
        if self.state.auto_refresh {
            bar = bar.child(stat_item(
                t!("statusBar.refreshInterval").to_string(),
                format!(
                    "{}{}",
                    self.state.selected_refresh_interval,
                    t!("menu.refreshInterval")
                ),
                palette.text_1,
                true,
                palette,
            ));
        }

        bar
    }
}

fn settings_dur_debounce() -> Duration {
    crate::state::SEARCH_DEBOUNCE_DELAY
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtnTone {
    Normal,
    AutoRefreshActive,
}

fn cluster(first: bool, palette: &Palette) -> Div {
    let mut d = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .pl(px(if first { 4.0 } else { 8.0 }))
        .pr(px(8.))
        .flex_shrink_0()
        .whitespace_nowrap();
    if !first {
        d = d.border_l_1().border_color(palette.border);
    }
    d
}

fn group() -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .flex_shrink_0()
        .whitespace_nowrap()
}

fn toolbar_label(text: String, palette: &Palette) -> Div {
    div()
        .text_size(px(12.))
        .text_color(palette.text_3)
        .whitespace_nowrap()
        .child(text)
}

fn control_button(
    id: &'static str,
    icon_el: Option<gpui::Svg>,
    label: String,
    tone: BtnTone,
    palette: &Palette,
) -> gpui::Stateful<Div> {
    let active = tone == BtnTone::AutoRefreshActive;
    let mut d = div()
        .id(id)
        .h(px(28.))
        .px(px(8.))
        .rounded(radius_sm())
        .flex()
        .items_center()
        .justify_center()
        .gap(px(5.))
        .cursor_pointer()
        .whitespace_nowrap()
        .text_size(px(12.))
        .border_1()
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .bg(if active {
            palette.success_weak
        } else {
            palette.bg_panel
        })
        .border_color(if active {
            palette.success
        } else {
            palette.border_strong
        })
        .text_color(if active {
            palette.success
        } else {
            palette.text_1
        });

    if !active {
        d = d.hover(move |s| s.border_color(palette.accent));
    }

    if let Some(ic) = icon_el {
        d = d.child(ic);
    }
    d.child(label)
}

fn stat_item(
    label: String,
    value: String,
    value_color: Hsla,
    with_left_divider: bool,
    palette: &Palette,
) -> Div {
    let mut item = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .whitespace_nowrap()
        .flex_shrink_0();
    if with_left_divider {
        item = item
            .ml(px(12.))
            .pl(px(12.))
            .border_l_1()
            .border_color(palette.border);
    }
    item.child(
        div()
            .font_weight(FontWeight::NORMAL)
            .text_color(palette.text_3)
            .child(label),
    )
    .child(
        div()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(value_color)
            .child(value),
    )
}

fn net_stat_item(
    arrow: &'static str,
    speed_text: String,
    total_bytes: u64,
    color: Hsla,
    with_left_divider: bool,
    palette: &Palette,
) -> Div {
    let mut item = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .whitespace_nowrap()
        .flex_shrink_0();
    if with_left_divider {
        item = item
            .ml(px(12.))
            .pl(px(12.))
            .border_l_1()
            .border_color(palette.border);
    }
    item.child(
        div()
            .font_weight(FontWeight::NORMAL)
            .text_color(color)
            .child(arrow),
    )
    .child(
        div()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color)
            .child(speed_text),
    )
    .child(div().text_color(palette.text_2).child(format!(
        "{}{}",
        t!("statusBar.sessionTotal"),
        format_bytes(total_bytes)
    )))
}

impl Render for PortViewApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::new(self.state.is_dark_mode);

        let toolbar = self.render_toolbar(window, cx);
        let table = self.render_table_area(window, cx);
        let drawer = self.render_drawer(window, cx);
        let status_bar = self.render_status_bar(&palette);

        let mut main_row = div()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .flex()
            .child(table);
        if let Some(drawer) = drawer {
            main_row = main_row.child(drawer);
        }

        let mut root = div()
            .id("pv-app-root")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(palette.bg_app)
            .text_color(palette.text_1)
            .font_family(palette.sans_font())
            .flex()
            .flex_col()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    // Document `click` -> hideContextMenu + dropdown outside click.
                    let changed_menu = this.state.context_menu.show;
                    if changed_menu {
                        this.state.hide_context_menu();
                    }
                    let changed_dd = this.state.close_dropdown();
                    if changed_menu || changed_dd {
                        cx.notify();
                    }
                }),
            )
            .on_scroll(cx.listener(|this, _ev: &ScrollEvent, _window, cx| {
                // Any ancestor scroll outside the dropdown panel closes it.
                if this.state.close_dropdown() {
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                this.handle_root_mouse_move(ev, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    this.end_root_drags(cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    this.end_root_drags(cx);
                }),
            );

        if self.col_resize.is_some() || self.drawer_resizing {
            root = root.cursor_col_resize();
        }

        root = root.child(toolbar).child(main_row).child(status_bar);

        // Paint-order layering matching original z-indexes:
        // ContextMenu(1000) < DropdownPanel(9990) < About/Toast/MessageBox(10000).
        if let Some(ctx_menu) = self.render_context_menu(window, cx) {
            root = root.child(deferred(ctx_menu));
        }
        if let Some(panel) = self.render_dropdown_panel(window, cx) {
            root = root.child(deferred(panel));
        }
        if let Some(about) = self.render_about_dialog(window, cx) {
            root = root.child(deferred(about));
        }
        if let Some(toast) = self.render_toast(window, cx) {
            root = root.child(deferred(toast));
        }
        if let Some(msgbox) = self.render_message_box(window, cx) {
            root = root.child(deferred(msgbox));
        }

        root
    }
}
