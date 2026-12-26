//! Pure application state machine ported from `src/App.vue` (and the pure parts
//! of `LineageChain.vue` / `DropdownSelect.vue` / `ContextMenu.vue`).
//!
//! This module has no GPUI window or async-runtime dependency: timers, async
//! tasks and notifications are driven by `app.rs`, which passes `Instant` values
//! in so expiry rules can be unit-tested deterministically.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use indexmap::IndexMap;

use crate::backend::{
    ConnectionsSnapshot, LineageNode, NetRate, PortBinding, ProcessDetails, ProcessLineage,
    TcpConnection,
};
use crate::format::{format_locale_time, locale_compare};
use crate::icon::ProcessIcon;

pub const DELETED_CONNECTION_TTL: Duration = Duration::from_millis(5000);
pub const DELETED_PURGE_TIMER_DELAY: Duration = Duration::from_millis(5100);
pub const SEARCH_DEBOUNCE_DELAY: Duration = Duration::from_millis(300);
pub const LINEAGE_NAV_HISTORY_MAX: usize = 20;
pub const TOAST_DURATION: Duration = Duration::from_millis(3000);
pub const COPIED_DURATION: Duration = Duration::from_millis(1500);

pub const DEFAULT_COLUMN_WIDTHS: [f32; 9] = [200., 100., 80., 150., 100., 150., 100., 120., 180.];
pub const MIN_COLUMN_WIDTH: f32 = 50.;

pub const STATE_FILTER_VALUES: [&str; 12] = [
    "all",
    "LISTEN",
    "ESTABLISHED",
    "TIME_WAIT",
    "CLOSE_WAIT",
    "SYN_SENT",
    "SYN_RECV",
    "FIN_WAIT1",
    "FIN_WAIT2",
    "LAST_ACK",
    "CLOSING",
    "UNCONN",
];

pub const STATE_FILTER_LABEL_KEYS: [&str; 12] = [
    "menu.stateAll",
    "menu.stateListen",
    "menu.stateEstablished",
    "menu.stateTimeWait",
    "menu.stateCloseWait",
    "menu.stateSynSent",
    "menu.stateSynRecv",
    "menu.stateFinWait1",
    "menu.stateFinWait2",
    "menu.stateLastAck",
    "menu.stateClosing",
    "menu.stateUnconn",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortColumn {
    ProcessName,
    Pid,
    Protocol,
    LocalAddr,
    LocalPort,
    RemoteAddr,
    RemotePort,
    State,
    StartTime,
}

impl SortColumn {
    pub const ALL: [SortColumn; 9] = [
        SortColumn::ProcessName,
        SortColumn::Pid,
        SortColumn::Protocol,
        SortColumn::LocalAddr,
        SortColumn::LocalPort,
        SortColumn::RemoteAddr,
        SortColumn::RemotePort,
        SortColumn::State,
        SortColumn::StartTime,
    ];

    pub fn label_key(self) -> &'static str {
        match self {
            SortColumn::ProcessName => "tableHeaders.processName",
            SortColumn::Pid => "tableHeaders.pid",
            SortColumn::Protocol => "tableHeaders.protocol",
            SortColumn::LocalAddr => "tableHeaders.localAddr",
            SortColumn::LocalPort => "tableHeaders.localPort",
            SortColumn::RemoteAddr => "tableHeaders.remoteAddr",
            SortColumn::RemotePort => "tableHeaders.remotePort",
            SortColumn::State => "tableHeaders.state",
            SortColumn::StartTime => "tableHeaders.startTime",
        }
    }

    pub fn from_index(ix: usize) -> Option<Self> {
        Self::ALL.get(ix).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    Asc,
    Desc,
}

#[derive(Debug, Clone)]
pub struct RowConnection {
    pub conn: TcpConnection,
    pub id: String,
    pub icon: Option<ProcessIcon>,
    pub is_new: bool,
    pub has_changed: bool,
    pub is_deleted: bool,
}

impl RowConnection {
    pub fn clean(conn: TcpConnection, id: String, icon: Option<ProcessIcon>) -> Self {
        Self {
            conn,
            id,
            icon,
            is_new: false,
            has_changed: false,
            is_deleted: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DeletedEntry {
    pub row: RowConnection,
    pub deleted_at: Instant,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub total: usize,
    pub tcp: usize,
    pub udp: usize,
    pub established: usize,
    pub listen: usize,
    pub time_wait: usize,
    pub close_wait: usize,
    pub other: usize,
    pub kernel: usize,
}

impl Stats {
    pub fn from_conns<'a, I: Iterator<Item = &'a TcpConnection>>(iter: I) -> Self {
        let mut s = Stats::default();
        for c in iter {
            s.total += 1;
            if c.protocol == "TCP" {
                s.tcp += 1;
            } else if c.protocol == "UDP" {
                s.udp += 1;
            }
            match c.state.as_str() {
                "ESTABLISHED" => s.established += 1,
                "LISTEN" => s.listen += 1,
                "TIME_WAIT" => s.time_wait += 1,
                "CLOSE_WAIT" => s.close_wait += 1,
                _ => s.other += 1,
            }
            if c.process_name
                .as_deref()
                .is_some_and(|n| n.contains("[KERNEL]"))
            {
                s.kernel += 1;
            }
        }
        s
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Success,
    Error,
    Info,
}

#[derive(Debug, Clone)]
pub struct NotificationState {
    pub visible: bool,
    pub message: String,
    pub kind: ToastKind,
}

impl Default for NotificationState {
    fn default() -> Self {
        Self {
            visible: false,
            message: String::new(),
            kind: ToastKind::Info,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct MessageBoxState {
    pub visible: bool,
    pub title: String,
    pub content: String,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ContextMenuState {
    pub show: bool,
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropdownKind {
    State,
    Interval,
    Lang,
}

impl DropdownKind {
    pub fn index(self) -> usize {
        match self {
            DropdownKind::State => 0,
            DropdownKind::Interval => 1,
            DropdownKind::Lang => 2,
        }
    }
}

pub struct ChangedLogItem {
    pub protocol: String,
    pub local_addr: String,
    pub local_port: u16,
    pub remote_addr: String,
    pub remote_port: u16,
    pub old_state: String,
    pub new_state: String,
}

pub struct LoadApplied {
    pub changed_logs: Vec<ChangedLogItem>,
    /// Whether `deletedConnections.size > 0` so App.vue schedules its non-deduped
    /// 5100ms `setTimeout(purgeExpiredDeletedConnections, ...)`.
    pub should_schedule_purge_timer: bool,
}

pub struct AppState {
    pub raw_connections: Vec<RowConnection>,
    pub last_view: Vec<RowConnection>,
    pub deleted_connections: IndexMap<String, DeletedEntry>,
    pub sort_seeds: HashMap<String, f64>,
    rng_state: u64,

    pub is_loading: bool,
    pub is_first_load: bool,
    pub consecutive_load_failures: usize,

    pub filter_protocol: &'static str,
    pub filter_state: String,
    pub search_process_name: String,
    pub search_local_port: String,

    prev_filter_protocol: String,
    prev_filter_state: String,
    prev_search_process_name: String,
    prev_search_local_port: String,

    pub sort_column: Option<SortColumn>,
    pub sort_direction: SortDirection,
    pub custom_column_widths: [Option<f32>; 9],

    pub auto_refresh: bool,
    pub selected_refresh_interval: u64,
    pub net_rate: NetRate,
    pub show_net_traffic: bool,
    pub stats: Stats,
    pub last_update: String,

    pub clicked_connection_id: Option<String>,
    pub selected_connection: Option<RowConnection>,
    pub context_menu: ContextMenuState,

    pub notification: NotificationState,
    pub message_box: MessageBoxState,
    pub show_about: bool,
    pub is_dark_mode: bool,

    pub show_process_details: bool,
    pub process_details: Option<ProcessDetails>,
    pub selected_pid: Option<u32>,
    pub process_gone: bool,
    pub process_refreshing: bool,
    pub process_lineage: Option<ProcessLineage>,
    pub lineage_loading: bool,
    pub lineage_nav_history: Vec<u32>,
    pub lineage_highlight_pid: Option<u32>,
    pub drawer_width: f64,
    pub show_children: bool,
    pub copied_key: Option<&'static str>,

    pub details_view_gen: u64,
    pub lineage_gen: u64,

    pub trace_in_progress: bool,
    pub open_dropdown: Option<DropdownKind>,
    pub dropdown_active: [usize; 3],
}

impl AppState {
    pub fn new(is_dark_mode: bool, drawer_width: f64, seed: u64) -> Self {
        Self {
            raw_connections: Vec::new(),
            last_view: Vec::new(),
            deleted_connections: IndexMap::new(),
            sort_seeds: HashMap::new(),
            rng_state: seed,
            is_loading: false,
            is_first_load: true,
            consecutive_load_failures: 0,
            filter_protocol: "all",
            filter_state: "all".to_string(),
            search_process_name: String::new(),
            search_local_port: String::new(),
            prev_filter_protocol: "all".to_string(),
            prev_filter_state: "all".to_string(),
            prev_search_process_name: String::new(),
            prev_search_local_port: String::new(),
            sort_column: None,
            sort_direction: SortDirection::Asc,
            custom_column_widths: [None; 9],
            auto_refresh: false,
            selected_refresh_interval: 1,
            net_rate: NetRate::default(),
            show_net_traffic: true,
            stats: Stats::default(),
            last_update: format_locale_time(),
            clicked_connection_id: None,
            selected_connection: None,
            context_menu: ContextMenuState::default(),
            notification: NotificationState::default(),
            message_box: MessageBoxState::default(),
            show_about: false,
            is_dark_mode,
            show_process_details: false,
            process_details: None,
            selected_pid: None,
            process_gone: false,
            process_refreshing: false,
            process_lineage: None,
            lineage_loading: false,
            lineage_nav_history: Vec::new(),
            lineage_highlight_pid: None,
            drawer_width,
            show_children: true,
            copied_key: None,
            details_view_gen: 0,
            lineage_gen: 0,
            trace_in_progress: false,
            open_dropdown: None,
            dropdown_active: [0; 3],
        }
    }

    fn next_random(&mut self) -> f64 {
        self.rng_state = self.rng_state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^= z >> 31;
        ((z >> 11) as f64) / ((1u64 << 53) as f64)
    }

    // ---------- 筛选与排序 ----------

    pub fn make_base_conn_id(conn: &TcpConnection) -> String {
        let pid = match conn.pid {
            Some(p) if p != 0 => p.to_string(),
            _ => "null".to_string(),
        };
        format!(
            "{}-{}-{}-{}-{}-{}",
            conn.protocol,
            conn.local_addr,
            conn.local_port,
            conn.remote_addr,
            conn.remote_port,
            pid
        )
    }

    fn passes_filter(&self, conn: &TcpConnection) -> bool {
        let name_term = self.search_process_name.trim().to_lowercase();
        let port_term = self.search_local_port.trim();
        if self.filter_protocol != "all" && conn.protocol != self.filter_protocol {
            return false;
        }
        if self.filter_state != "all" && conn.state != self.filter_state {
            return false;
        }
        if !name_term.is_empty()
            && !conn
                .process_name
                .as_deref()
                .is_some_and(|name| name.to_lowercase().contains(&name_term))
        {
            return false;
        }
        if !port_term.is_empty() && !conn.local_port.to_string().starts_with(port_term) {
            return false;
        }
        true
    }

    fn filter_indices(&self, list: &[RowConnection]) -> Vec<usize> {
        list.iter()
            .enumerate()
            .filter(|(_, row)| self.passes_filter(&row.conn))
            .map(|(ix, _)| ix)
            .collect()
    }

    pub fn filter_list(&self, list: &[RowConnection]) -> Vec<RowConnection> {
        list.iter()
            .filter(|row| self.passes_filter(&row.conn))
            .cloned()
            .collect()
    }

    pub fn displayed_connections(&self) -> Vec<RowConnection> {
        let filtered = self.filter_list(&self.raw_connections);
        let current_ids: HashSet<&str> = filtered.iter().map(|r| r.id.as_str()).collect();

        // Re-apply the current filter to deleted staging rows and exclude ids
        // already shown among live rows (App.vue:448-457).
        let deleted_source: Vec<RowConnection> = self
            .deleted_connections
            .values()
            .map(|e| e.row.clone())
            .collect();
        let deleted_filtered: Vec<RowConnection> = self
            .filter_list(&deleted_source)
            .into_iter()
            .filter(|r| !current_ids.contains(r.id.as_str()))
            .collect();

        let mut out = filtered;
        out.extend(deleted_filtered);
        if self.sort_column.is_some() {
            out.sort_by(|a, b| self.compare_rows(a, b));
        }
        out
    }

    pub fn toggle_sort(&mut self, column: SortColumn) {
        if self.sort_column == Some(column) {
            self.sort_direction = match self.sort_direction {
                SortDirection::Asc => SortDirection::Desc,
                SortDirection::Desc => SortDirection::Asc,
            };
        } else {
            self.sort_column = Some(column);
            self.sort_direction = SortDirection::Asc;
        }
    }

    fn compare_rows(&self, a: &RowConnection, b: &RowConnection) -> Ordering {
        let ca = &a.conn;
        let cb = &b.conn;
        let primary = match self.sort_column {
            None => Ordering::Equal,
            Some(SortColumn::Pid) => ca.pid.unwrap_or(0).cmp(&cb.pid.unwrap_or(0)),
            Some(SortColumn::LocalPort) => ca.local_port.cmp(&cb.local_port),
            Some(SortColumn::RemotePort) => ca.remote_port.cmp(&cb.remote_port),
            Some(SortColumn::StartTime) => {
                ca.start_time.unwrap_or(0).cmp(&cb.start_time.unwrap_or(0))
            }
            Some(SortColumn::ProcessName) => locale_compare(
                ca.process_name.as_deref().unwrap_or(""),
                cb.process_name.as_deref().unwrap_or(""),
            ),
            Some(SortColumn::Protocol) => locale_compare(&ca.protocol, &cb.protocol),
            Some(SortColumn::LocalAddr) => locale_compare(&ca.local_addr, &cb.local_addr),
            Some(SortColumn::RemoteAddr) => locale_compare(&ca.remote_addr, &cb.remote_addr),
            Some(SortColumn::State) => locale_compare(&ca.state, &cb.state),
        };
        let mut result = if primary == Ordering::Equal {
            let sa = self.sort_seeds.get(&a.id).copied().unwrap_or(0.0);
            let sb = self.sort_seeds.get(&b.id).copied().unwrap_or(0.0);
            sa.partial_cmp(&sb).unwrap_or(Ordering::Equal)
        } else {
            primary
        };
        if self.sort_direction == SortDirection::Desc {
            result = result.reverse();
        }
        result
    }

    pub fn column_width(&self, ix: usize) -> f32 {
        self.custom_column_widths
            .get(ix)
            .and_then(|w| *w)
            .unwrap_or_else(|| DEFAULT_COLUMN_WIDTHS.get(ix).copied().unwrap_or(120.))
    }

    pub fn set_column_width(&mut self, ix: usize, width: f32) {
        if let Some(slot) = self.custom_column_widths.get_mut(ix) {
            *slot = Some(width.max(MIN_COLUMN_WIDTH));
        }
    }

    // ---------- 加载与差分 ----------

    /// App.vue `loadConnections()` entry guard. Returns false (skip without
    /// queueing) when a request is already in flight.
    pub fn begin_load(&mut self) -> bool {
        if self.is_loading {
            return false;
        }
        self.is_loading = true;
        true
    }

    /// Returns `true` only when the caller should show the error MessageBox
    /// (the first consecutive failure). Always clears `is_loading`.
    pub fn finish_load_failure(&mut self) -> bool {
        self.is_loading = false;
        self.consecutive_load_failures += 1;
        self.consecutive_load_failures == 1
    }

    pub fn apply_snapshot(
        &mut self,
        snapshot: ConnectionsSnapshot,
        now: Instant,
        now_time_str: String,
    ) -> LoadApplied {
        let filter_changed = self.prev_filter_protocol != self.filter_protocol
            || self.prev_filter_state != self.filter_state
            || self.prev_search_process_name != self.search_process_name
            || self.prev_search_local_port != self.search_local_port;
        self.prev_filter_protocol = self.filter_protocol.to_string();
        self.prev_filter_state = self.filter_state.clone();
        self.prev_search_process_name = self.search_process_name.clone();
        self.prev_search_local_port = self.search_local_port.clone();

        let mut list: Vec<RowConnection> = Vec::with_capacity(snapshot.connections.len());
        let mut id_count: HashMap<String, usize> = HashMap::new();
        for conn in snapshot.connections {
            let base = Self::make_base_conn_id(&conn);
            let n = id_count.entry(base.clone()).or_insert(0);
            *n += 1;
            let id = if *n == 1 {
                base
            } else {
                format!("{}#{}", base, n)
            };
            if !self.sort_seeds.contains_key(&id) {
                let seed = self.next_random();
                self.sort_seeds.insert(id.clone(), seed);
            }
            let icon = conn
                .exe_path
                .as_deref()
                .and_then(|p| snapshot.icons.get(p))
                .cloned();
            list.push(RowConnection::clean(conn, id, icon));
        }
        let seen_ids: HashSet<String> = list.iter().map(|r| r.id.clone()).collect();
        self.sort_seeds.retain(|id, _| seen_ids.contains(id));

        // In Vue `filterConnections(list)` returns an array of references to the
        // same `conn` objects, so mutating `filteredResult` flags mutates the
        // objects stored in `rawConnections` too. Mutate `list` by index to
        // preserve that exact object-identity behavior.
        let filtered_indices = self.filter_indices(&list);
        let current_ids: HashSet<String> = filtered_indices
            .iter()
            .map(|&ix| list[ix].id.clone())
            .collect();

        let can_diff = !self.is_first_load && !filter_changed;
        let previous_by_id: HashMap<&str, &RowConnection> = if can_diff {
            self.last_view.iter().map(|r| (r.id.as_str(), r)).collect()
        } else {
            HashMap::new()
        };

        let mut should_schedule_purge_timer = false;
        let mut changed_logs = Vec::new();

        if can_diff {
            for &ix in &filtered_indices {
                let row = &mut list[ix];
                match previous_by_id.get(row.id.as_str()) {
                    Some(prev) => {
                        row.has_changed = prev.conn.state != row.conn.state;
                        row.is_new = false;
                    }
                    None => {
                        row.is_new = true;
                        row.has_changed = false;
                    }
                }
                row.is_deleted = false;
            }

            for prev_conn in &self.last_view {
                if !current_ids.contains(prev_conn.id.as_str()) {
                    let mut deleted_row = prev_conn.clone();
                    deleted_row.is_deleted = true;
                    deleted_row.is_new = false;
                    deleted_row.has_changed = false;
                    self.deleted_connections.insert(
                        prev_conn.id.clone(),
                        DeletedEntry {
                            row: deleted_row,
                            deleted_at: now,
                        },
                    );
                }
            }
            if !self.deleted_connections.is_empty() {
                should_schedule_purge_timer = true;
            }
        } else {
            self.deleted_connections.clear();
        }

        // Clean staging: ids that reappeared or exceeded TTL (strictly > 5000ms).
        self.deleted_connections.retain(|id, entry| {
            if current_ids.contains(id.as_str()) {
                return false;
            }
            match now.checked_duration_since(entry.deleted_at) {
                Some(elapsed) => elapsed <= DELETED_CONNECTION_TTL,
                None => true,
            }
        });

        for &ix in &filtered_indices {
            let row = &list[ix];
            if row.has_changed {
                let old_state = previous_by_id
                    .get(row.id.as_str())
                    .map(|p| p.conn.state.clone())
                    .unwrap_or_default();
                changed_logs.push(ChangedLogItem {
                    protocol: row.conn.protocol.clone(),
                    local_addr: row.conn.local_addr.clone(),
                    local_port: row.conn.local_port,
                    remote_addr: row.conn.remote_addr.clone(),
                    remote_port: row.conn.remote_port,
                    old_state,
                    new_state: row.conn.state.clone(),
                });
            }
        }

        // Stats are computed from the unfiltered raw snapshot.
        self.stats = Stats::from_conns(list.iter().map(|r| &r.conn));
        self.last_update = now_time_str;
        self.is_first_load = false;
        self.consecutive_load_failures = 0;
        self.last_view = filtered_indices
            .iter()
            .map(|&ix| list[ix].clone())
            .collect();
        self.raw_connections = list;
        self.is_loading = false;

        LoadApplied {
            changed_logs,
            should_schedule_purge_timer,
        }
    }

    /// Timer-driven expiry used by the 5100ms fallback timeout. Returns true if
    /// the staging map changed.
    pub fn purge_expired_deleted(&mut self, now: Instant) -> bool {
        let before = self.deleted_connections.len();
        self.deleted_connections.retain(|_, entry| {
            now.checked_duration_since(entry.deleted_at)
                .map(|elapsed| elapsed <= DELETED_CONNECTION_TTL)
                .unwrap_or(true)
        });
        self.deleted_connections.len() != before
    }

    pub fn first_row_index_for_pid(&self, displayed: &[RowConnection], pid: u32) -> Option<usize> {
        displayed.iter().position(|r| r.conn.pid == Some(pid))
    }

    // ---------- 右键菜单、选中、Toast、MessageBox ----------

    pub fn open_context_menu(
        &mut self,
        row: &RowConnection,
        client_x: f32,
        client_y: f32,
        inner_width: f32,
        inner_height: f32,
    ) {
        self.selected_connection = Some(row.clone());
        self.context_menu.show = true;
        // Faithful to App.vue's 150x60 hard-coded estimate and 5px margin.
        let mut pos_x = client_x;
        let mut pos_y = client_y;
        if pos_x + 150.0 > inner_width {
            pos_x = inner_width - 150.0 - 5.0;
        }
        if pos_y + 60.0 > inner_height {
            pos_y = inner_height - 60.0 - 5.0;
        }
        self.context_menu.x = pos_x;
        self.context_menu.y = pos_y;
    }

    pub fn hide_context_menu(&mut self) {
        self.context_menu.show = false;
    }

    pub fn context_menu_shows_open_folder(&self) -> bool {
        self.selected_connection
            .as_ref()
            .and_then(|r| r.conn.pid)
            .is_some_and(|p| p != 0)
    }

    pub fn show_notification(&mut self, message: String, kind: ToastKind) {
        self.notification.message = message;
        self.notification.kind = kind;
        self.notification.visible = true;
    }

    pub fn dismiss_notification(&mut self) {
        self.notification.visible = false;
    }

    pub fn show_message_box(&mut self, title: String, content: String) {
        self.message_box.title = title;
        self.message_box.content = content;
        self.message_box.visible = true;
    }

    pub fn close_message_box(&mut self) {
        self.message_box.visible = false;
    }

    // ---------- 进程详情抽屉与调用链 ----------

    /// Setter equivalent to `processDetails` ref assignment; triggers the
    /// `watch(() => props.processDetails?.pid)` reset of `showChildren`.
    pub fn set_process_details(&mut self, details: Option<ProcessDetails>) {
        let old_pid = self.process_details.as_ref().map(|d| d.pid);
        let new_pid = details.as_ref().map(|d| d.pid);
        if old_pid != new_pid {
            self.show_children = true;
        }
        self.process_details = details;
    }

    pub fn set_process_details_visible(&mut self, visible: bool) {
        self.show_process_details = visible;
        if !visible {
            self.details_view_gen = self.details_view_gen.wrapping_add(1);
            self.set_process_details(None);
            self.process_lineage = None;
            self.lineage_highlight_pid = None;
            self.lineage_nav_history.clear();
        }
    }

    /// Starts switching the drawer to `pid`. Navigation history is NOT touched
    /// (callers clear it when starting a new root from table / trace).
    pub fn begin_load_process_view(&mut self, pid: u32) -> u64 {
        self.selected_pid = Some(pid);
        self.lineage_highlight_pid = None;
        self.process_gone = false;
        self.set_process_details(None);
        self.process_lineage = None;
        self.show_process_details = true;
        self.details_view_gen = self.details_view_gen.wrapping_add(1);
        self.details_view_gen
    }

    #[cfg(test)]
    pub fn show_process_details_from_conn(&mut self, row: &RowConnection) -> Option<u32> {
        let pid = row.conn.pid.filter(|p| *p != 0)?;
        self.selected_connection = Some(row.clone());
        self.lineage_nav_history.clear();
        self.begin_load_process_view(pid);
        Some(pid)
    }

    pub fn apply_details_success(&mut self, details: ProcessDetails, generation: u64) -> bool {
        if generation != self.details_view_gen || !self.show_process_details {
            return false;
        }
        if self.selected_pid != Some(details.pid) {
            return false;
        }
        self.set_process_details(Some(details));
        self.process_gone = false;
        true
    }

    pub fn apply_details_silent_failure(&mut self, generation: u64) -> bool {
        if generation != self.details_view_gen || !self.show_process_details {
            return false;
        }
        self.process_gone = true;
        // Caller stops the 1s polling timer; process_details intentionally kept.
        true
    }

    pub fn apply_lineage_result(&mut self, result: ProcessLineage, generation: u64) -> bool {
        if generation != self.lineage_gen {
            return false;
        }
        self.process_lineage = Some(result);
        self.lineage_loading = false;
        true
    }

    pub fn apply_lineage_failure(&mut self, generation: u64) -> bool {
        if generation != self.lineage_gen {
            return false;
        }
        // Keep previous processLineage untouched (App.vue loadProcessLineage).
        self.lineage_loading = false;
        true
    }

    pub fn chain_text(&self) -> String {
        match &self.process_lineage {
            Some(lineage) if !lineage.nodes.is_empty() => lineage
                .nodes
                .iter()
                .map(|n| format!("{} ({})", n.name, n.pid))
                .collect::<Vec<_>>()
                .join(" → "),
            _ => String::new(),
        }
    }

    pub fn can_go_back(&self) -> bool {
        !self.lineage_nav_history.is_empty()
    }

    /// Double-click inspect transition. Returns true if caller should run
    /// `begin_load_process_view(pid)` (history already updated appropriately).
    pub fn inspect_process_transition(&mut self, pid: u32) -> bool {
        if !self.show_process_details {
            self.lineage_nav_history.clear();
            return true;
        }
        if self.selected_pid == Some(pid) {
            return false;
        }
        if let Some(current) = self.selected_pid {
            self.lineage_nav_history.push(current);
            if self.lineage_nav_history.len() > LINEAGE_NAV_HISTORY_MAX {
                self.lineage_nav_history.remove(0);
            }
        }
        true
    }

    /// Returns Some(prev_pid) to pass to `begin_load_process_view`, or None.
    pub fn pop_nav_history(&mut self) -> Option<u32> {
        self.lineage_nav_history.pop()
    }

    /// Toggle highlight on a lineage/child node. When it returns `Some(pid)`
    /// the caller should scroll the table to that PID on the next frame.
    pub fn toggle_highlight_pid(&mut self, pid: u32) -> Option<u32> {
        if self.lineage_highlight_pid == Some(pid) {
            self.lineage_highlight_pid = None;
            None
        } else {
            self.lineage_highlight_pid = Some(pid);
            Some(pid)
        }
    }

    pub fn target_icon(&self) -> Option<ProcessIcon> {
        let details_pid = self.process_details.as_ref().map(|d| d.pid);
        let node_icon = self.process_lineage.as_ref().and_then(|lineage| {
            lineage
                .nodes
                .iter()
                .find(|n| Some(n.pid) == details_pid)
                .and_then(|n| n.icon.clone())
        });
        node_icon.or_else(|| {
            self.selected_connection
                .as_ref()
                .and_then(|r| r.icon.clone())
        })
    }

    pub fn lineage_section_kind(&self) -> LineageSectionKind {
        if self
            .process_lineage
            .as_ref()
            .is_some_and(|l| !l.nodes.is_empty())
        {
            LineageSectionKind::Chain
        } else if self.lineage_loading {
            LineageSectionKind::Loading
        } else {
            LineageSectionKind::Empty
        }
    }

    pub fn trigger_trace_submit(raw_input: &str) -> Option<String> {
        let trimmed = raw_input.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    pub fn is_valid_trace_digits(trimmed: &str) -> bool {
        !trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_digit())
    }

    pub fn trace_numeric_parts(trimmed: &str) -> (Option<u16>, Option<u32>, String) {
        let num_port = trimmed.parse::<u64>().ok();
        let port = num_port.and_then(|n| u16::try_from(n).ok());
        let pid = trimmed.parse::<u32>().ok();
        // JS `num` string interpolation removes leading zeros.
        let numeric_text = match num_port {
            Some(n) => n.to_string(),
            None => {
                let stripped = trimmed.trim_start_matches('0');
                if stripped.is_empty() {
                    "0".to_string()
                } else {
                    stripped.to_string()
                }
            }
        };
        (port, pid, numeric_text)
    }

    pub fn choose_port_trace_target(bindings: &[PortBinding]) -> Option<TracePortTarget> {
        let with_pid: Vec<&PortBinding> = bindings
            .iter()
            .filter(|b| b.pid.is_some_and(|p| p != 0))
            .collect();
        let target = with_pid
            .iter()
            .find(|b| b.state == "LISTEN")
            .copied()
            .or_else(|| with_pid.first().copied());
        target.and_then(|b| {
            b.pid.map(|pid| {
                let distinct: HashSet<u32> = with_pid.iter().filter_map(|x| x.pid).collect();
                TracePortTarget {
                    pid,
                    distinct_pid_count: distinct.len(),
                }
            })
        })
    }

    // ---------- 下拉选择 ----------

    pub fn toggle_dropdown(&mut self, kind: DropdownKind, current_option_index: usize) {
        if self.open_dropdown == Some(kind) {
            self.open_dropdown = None;
        } else {
            self.open_dropdown = Some(kind);
            self.dropdown_active[kind.index()] = current_option_index;
        }
    }

    pub fn close_dropdown(&mut self) -> bool {
        if self.open_dropdown.is_some() {
            self.open_dropdown = None;
            true
        } else {
            false
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineageSectionKind {
    Chain,
    Loading,
    Empty,
}

pub struct TracePortTarget {
    pub pid: u32,
    pub distinct_pid_count: usize,
}

pub fn is_lineage_root_tag(node: &LineageNode, index: usize) -> bool {
    index == 0 && (node.pid == 1 || node.ppid == Some(0) || node.ppid.is_none())
}

pub fn is_lineage_root_dot(node: &LineageNode) -> bool {
    node.pid == 1 || node.ppid == Some(0) || node.ppid.is_none()
}

pub fn is_kernel_process_name(name: Option<&str>) -> bool {
    name.is_some_and(|n| n.contains("[KERNEL]"))
}

pub fn cell_display_texts(conn: &TcpConnection) -> [String; 9] {
    [
        conn.process_name.clone().unwrap_or_else(|| "-".to_string()),
        conn.pid
            .filter(|p| *p != 0)
            .map(|p| p.to_string())
            .unwrap_or_else(|| "-".to_string()),
        conn.protocol.clone(),
        conn.local_addr.clone(),
        conn.local_port.to_string(),
        conn.remote_addr.clone(),
        conn.remote_port.to_string(),
        conn.state.clone(),
        crate::format::format_date(conn.start_time),
    ]
}

pub fn process_id_for_action(conn: &TcpConnection) -> Option<u32> {
    conn.pid.filter(|p| *p != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn(
        pid: Option<u32>,
        name: Option<&str>,
        protocol: &str,
        state: &str,
        lp: u16,
    ) -> TcpConnection {
        TcpConnection {
            protocol: protocol.to_string(),
            local_addr: "127.0.0.1".to_string(),
            local_port: lp,
            remote_addr: "*".to_string(),
            remote_port: 0,
            state: state.to_string(),
            pid,
            process_name: name.map(|s| s.to_string()),
            exe_path: None,
            start_time: Some(1_700_000_000),
        }
    }

    fn snapshot(list: Vec<TcpConnection>) -> ConnectionsSnapshot {
        ConnectionsSnapshot {
            connections: list,
            icons: HashMap::new(),
            net_rate: NetRate::default(),
        }
    }

    fn t0() -> Instant {
        Instant::now()
    }

    fn state() -> AppState {
        AppState::new(false, 400.0, 42)
    }

    #[test]
    fn conn_id_matches_js_template_and_duplicate_suffixes() {
        let mut s = state();
        let list = vec![
            conn(Some(0), None, "UDP", "UNCONN", 5353),
            conn(None, None, "UDP", "UNCONN", 5353),
            conn(Some(10), None, "TCP", "LISTEN", 80),
            conn(Some(10), None, "TCP", "LISTEN", 80),
            conn(Some(10), None, "TCP", "LISTEN", 80),
        ];
        s.apply_snapshot(snapshot(list), t0(), "12:00:00".into());
        let ids: Vec<&str> = s.raw_connections.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids[0], "UDP-127.0.0.1-5353-*-0-null");
        assert_eq!(ids[1], "UDP-127.0.0.1-5353-*-0-null#2");
        assert_eq!(ids[2], "TCP-127.0.0.1-80-*-0-10");
        assert_eq!(ids[3], "TCP-127.0.0.1-80-*-0-10#2");
        assert_eq!(ids[4], "TCP-127.0.0.1-80-*-0-10#3");
        assert_eq!(ids[2].matches('-').count(), 5);
    }

    #[test]
    fn filter_rules_exact() {
        let mut s = state();
        s.raw_connections = vec![
            RowConnection::clean(
                conn(Some(1), Some("Chrome Helper"), "TCP", "LISTEN", 80),
                "a".into(),
                None,
            ),
            RowConnection::clean(
                conn(Some(2), Some("chrome"), "TCP", "ESTABLISHED", 8080),
                "b".into(),
                None,
            ),
            RowConnection::clean(conn(None, None, "UDP", "UNCONN", 53), "c".into(), None),
        ];
        s.filter_protocol = "TCP";
        assert_eq!(s.displayed_connections().len(), 2);
        s.filter_protocol = "UDP";
        s.filter_state = "LISTEN".to_string();
        assert!(s.displayed_connections().is_empty());
        s.filter_protocol = "all";
        s.filter_state = "all".to_string();
        s.search_process_name = "  CHROME  ".to_string();
        assert_eq!(s.displayed_connections().len(), 2);
        s.search_process_name.clear();
        s.search_local_port = "80".to_string();
        let ports: Vec<u16> = s
            .displayed_connections()
            .iter()
            .map(|r| r.conn.local_port)
            .collect();
        assert_eq!(ports, vec![80, 8080]);
        s.search_local_port = "abc".to_string();
        assert!(s.displayed_connections().is_empty());
    }

    #[test]
    fn sort_two_states_seed_tiebreak_and_desc_reverses_seed_order() {
        let mut s = state();
        // Equal strings reach the seed tie-break (localeCompare is variant-sensitive).
        let a = RowConnection::clean(
            conn(Some(1), Some("same"), "TCP", "LISTEN", 80),
            "id-a".into(),
            None,
        );
        let b = RowConnection::clean(
            conn(Some(1), Some("same"), "TCP", "LISTEN", 81),
            "id-b".into(),
            None,
        );
        s.raw_connections = vec![a, b];
        s.sort_seeds.insert("id-a".into(), 0.8);
        s.sort_seeds.insert("id-b".into(), 0.2);

        s.toggle_sort(SortColumn::ProcessName);
        assert_eq!(s.sort_column, Some(SortColumn::ProcessName));
        assert_eq!(s.sort_direction, SortDirection::Asc);
        // Equal names -> seeds 0.2 < 0.8 put id-b first in asc.
        assert_eq!(s.displayed_connections()[0].id, "id-b");
        // localeCompare("b", "B") != 0 (lowercase before uppercase), so case ties
        // do NOT reach the random seed branch.
        assert_eq!(locale_compare("b", "B"), std::cmp::Ordering::Less);

        s.toggle_sort(SortColumn::ProcessName);
        assert_eq!(s.sort_direction, SortDirection::Desc);
        assert_eq!(s.displayed_connections()[0].id, "id-a");

        s.toggle_sort(SortColumn::Pid);
        assert_eq!(s.sort_direction, SortDirection::Asc);
        assert_eq!(s.sort_column, Some(SortColumn::Pid));

        // pid ties -> seeds still break ties, and null/0 both equal 0.
        s.toggle_sort(SortColumn::ProcessName);
        s.sort_column = None;
        assert!(s.sort_column.is_none());
    }

    #[test]
    fn diff_flags_one_cycle_and_deleted_staging_true_ttl() {
        let mut s = state();
        let base = t0();
        s.apply_snapshot(
            snapshot(vec![
                conn(Some(1), Some("a"), "TCP", "LISTEN", 100),
                conn(Some(2), Some("b"), "TCP", "ESTABLISHED", 200),
            ]),
            base,
            "t".into(),
        );
        assert!(
            s.raw_connections
                .iter()
                .all(|r| !r.is_new && !r.has_changed)
        );

        // Remove a, change b's state, add c.
        s.apply_snapshot(
            snapshot(vec![
                conn(Some(2), Some("b"), "TCP", "TIME_WAIT", 200),
                conn(Some(3), Some("c"), "UDP", "UNCONN", 300),
            ]),
            base + Duration::from_secs(1),
            "t".into(),
        );
        let displayed = s.displayed_connections();
        assert_eq!(displayed.len(), 3);
        let a_del = displayed.iter().find(|r| r.conn.pid == Some(1)).unwrap();
        assert!(a_del.is_deleted && !a_del.is_new && !a_del.has_changed);
        let b_row = displayed.iter().find(|r| r.conn.pid == Some(2)).unwrap();
        assert!(b_row.has_changed && !b_row.is_new);
        let c_row = displayed.iter().find(|r| r.conn.pid == Some(3)).unwrap();
        assert!(c_row.is_new && !c_row.has_changed);

        // After 3 more seconds (across multiple refreshes!), a is STILL shown
        // because its deleted_at was not refreshed by later loads.
        for sec in [2, 3, 4] {
            s.apply_snapshot(
                snapshot(vec![
                    conn(Some(2), Some("b"), "TCP", "TIME_WAIT", 200),
                    conn(Some(3), Some("c"), "UDP", "UNCONN", 300),
                ]),
                base + Duration::from_secs(sec),
                "t".into(),
            );
            let d = s.displayed_connections();
            assert!(d.iter().any(|r| r.conn.pid == Some(1) && r.is_deleted));
            // b and c flags cleared on the very next refresh.
            assert!(
                d.iter()
                    .filter(|r| r.conn.pid != Some(1))
                    .all(|r| !r.has_changed && !r.is_new)
            );
        }

        // deleted_at = base + 1s. At base + 6s elapsed is exactly 5000ms
        // (JS checks `Date.now() - deletedAt > 5000`, strict >), so still shown;
        // at 6001ms it is purged even though later refreshes ran.
        s.apply_snapshot(
            snapshot(vec![conn(Some(2), Some("b"), "TCP", "TIME_WAIT", 200)]),
            base + Duration::from_millis(6000),
            "t".into(),
        );
        assert!(
            s.displayed_connections()
                .iter()
                .any(|r| r.conn.pid == Some(1))
        );
        s.apply_snapshot(
            snapshot(vec![conn(Some(2), Some("b"), "TCP", "TIME_WAIT", 200)]),
            base + Duration::from_millis(6001),
            "t".into(),
        );
        assert!(
            !s.displayed_connections()
                .iter()
                .any(|r| r.conn.pid == Some(1))
        );
    }

    #[test]
    fn deleted_reappears_and_5100_timer_and_filter_change() {
        let mut s = state();
        let base = t0();
        s.apply_snapshot(
            snapshot(vec![conn(Some(1), Some("a"), "TCP", "LISTEN", 100)]),
            base,
            "t".into(),
        );
        s.apply_snapshot(snapshot(vec![]), base + Duration::from_secs(1), "t".into());
        assert_eq!(s.deleted_connections.len(), 1);

        // Reappears before TTL -> removed from staging immediately.
        s.apply_snapshot(
            snapshot(vec![conn(Some(1), Some("a"), "TCP", "LISTEN", 100)]),
            base + Duration::from_secs(2),
            "t".into(),
        );
        assert!(s.deleted_connections.is_empty());

        // Disappears again at t=3s, then 5100ms fallback timer purges it even
        // with auto refresh off (no further snapshots applied).
        s.apply_snapshot(snapshot(vec![]), base + Duration::from_secs(3), "t".into());
        // deleted_at = base + 3s: at t=8s elapsed == 5000ms (strictly > 5000 fails),
        // at t=8s+1ms elapsed == 5001ms > 5000ms so the 5100ms timer purges it.
        assert!(!s.purge_expired_deleted(base + Duration::from_millis(8000)));
        assert!(s.purge_expired_deleted(base + Duration::from_millis(8100)));

        // Filter change (even only whitespace difference in raw search string!)
        // clears diff flags and the whole deleted staging map.
        s.apply_snapshot(
            snapshot(vec![conn(Some(1), Some("a"), "TCP", "LISTEN", 100)]),
            base + Duration::from_secs(10),
            "t".into(),
        );
        s.apply_snapshot(snapshot(vec![]), base + Duration::from_secs(11), "t".into());
        assert_eq!(s.deleted_connections.len(), 1);
        s.search_process_name = " ".to_string(); // trims to same empty term
        let applied =
            s.apply_snapshot(snapshot(vec![]), base + Duration::from_secs(12), "t".into());
        assert!(s.deleted_connections.is_empty());
        assert!(!applied.should_schedule_purge_timer);
    }

    #[test]
    fn loading_guard_and_failure_suppression() {
        let mut s = state();
        assert!(s.begin_load());
        assert!(!s.begin_load());
        assert!(s.finish_load_failure()); // 1st consecutive failure -> show MessageBox
        assert!(s.begin_load());
        assert!(!s.finish_load_failure()); // 2nd consecutive -> suppressed
        assert!(s.begin_load());
        assert!(!s.finish_load_failure()); // 3rd consecutive -> suppressed
        assert!(s.begin_load());
        s.apply_snapshot(snapshot(vec![]), t0(), "t".into());
        assert_eq!(s.consecutive_load_failures, 0);
        assert!(s.begin_load());
        assert!(s.finish_load_failure()); // failure after success -> show again
    }

    #[test]
    fn stats_other_includes_unconn() {
        let s = Stats::from_conns(
            [
                conn(Some(1), Some("a"), "UDP", "UNCONN", 1),
                conn(Some(2), Some("[KERNEL]"), "TCP", "LISTEN", 2),
                conn(None, None, "TCP", "SYN_SENT", 3),
                conn(Some(4), Some("k"), "TCP", "ESTABLISHED", 4),
            ]
            .iter(),
        );
        assert_eq!(s.total, 4);
        assert_eq!(s.other, 2); // UNCONN + SYN_SENT
        assert_eq!(s.kernel, 1);
        assert_eq!(s.udp, 1);
        assert_eq!(s.tcp, 3);
    }

    #[test]
    fn lineage_navigation_history_and_close_semantics() {
        let mut s = state();
        let base_row = RowConnection::clean(
            conn(Some(100), Some("proc"), "TCP", "ESTABLISHED", 1),
            "r1".into(),
            None,
        );
        assert_eq!(s.show_process_details_from_conn(&base_row), Some(100));
        assert!(s.lineage_nav_history.is_empty());
        assert!(s.show_process_details);

        // Simulate many hops to test 20-item cap.
        for pid in 200..230 {
            assert!(s.inspect_process_transition(pid));
            let view_gen = s.begin_load_process_view(pid);
            s.apply_details_success(
                ProcessDetails {
                    pid,
                    name: format!("p{pid}"),
                    command_line: "cmd".into(),
                    executable_path: "/bin/p".into(),
                    memory_usage: 1,
                    cpu_usage: 0.0,
                    parent_pid: Some(1),
                    start_time: 10,
                },
                view_gen,
            );
        }
        assert_eq!(s.lineage_nav_history.len(), LINEAGE_NAV_HISTORY_MAX);
        // Pushed sequence is 100, 200..229 (30 entries); keeping last 20 leaves 200..220? Check:
        // entries pushed: initial 100 once, then current selected before each hop:
        // hop 200 pushes 100 -> [100]; hop 201 pushes 200 -> [100,200]; ... hop 229 pushes 228.
        // Total pushes = 30: [100, 200..228] -> last 20 = [209..=228].
        assert_eq!(s.lineage_nav_history.first(), Some(&209));
        assert_eq!(s.lineage_nav_history.last(), Some(&228));

        // Inspect same pid ignored.
        let cur = s.selected_pid.unwrap();
        assert!(!s.inspect_process_transition(cur));
        assert_eq!(s.lineage_nav_history.len(), LINEAGE_NAV_HISTORY_MAX);

        // Back pops and loads without pushing back.
        let prev = s.pop_nav_history().unwrap();
        s.begin_load_process_view(prev);
        assert_eq!(s.selected_pid, Some(prev));
        assert_eq!(s.lineage_nav_history.len(), LINEAGE_NAV_HISTORY_MAX - 1);

        // copied_key survives close; process data & history cleared.
        s.copied_key = Some("cmd");
        s.lineage_highlight_pid = Some(prev);
        s.set_process_details_visible(false);
        assert!(!s.show_process_details);
        assert!(s.process_details.is_none());
        assert!(s.process_lineage.is_none());
        assert!(s.lineage_nav_history.is_empty());
        assert!(s.lineage_highlight_pid.is_none());
        assert!(s.show_children);
        assert_eq!(s.copied_key, Some("cmd"));
    }

    fn node(pid: u32, ppid: Option<u32>, is_target: bool, parent_exited: bool) -> LineageNode {
        LineageNode {
            pid,
            ppid,
            name: format!("n{pid}"),
            command_line: String::new(),
            exe_path: None,
            start_time: None,
            user: None,
            icon: None,
            parent_exited,
            is_target,
        }
    }

    #[test]
    fn lineage_chain_text_roots_section_states_and_highlight_toggle() {
        let mut s = state();
        s.process_lineage = Some(ProcessLineage {
            nodes: vec![node(1, Some(0), false, false), node(5, Some(1), true, true)],
            children: vec![],
        });
        assert_eq!(s.chain_text(), "n1 (1) → n5 (5)");
        assert!(is_lineage_root_tag(
            &s.process_lineage.as_ref().unwrap().nodes[0],
            0
        ));
        assert!(!is_lineage_root_tag(
            &s.process_lineage.as_ref().unwrap().nodes[1],
            1
        ));
        assert!(s.process_lineage.as_ref().unwrap().nodes[1].parent_exited);
        assert_eq!(s.lineage_section_kind(), LineageSectionKind::Chain);

        // Re-tracing while old nodes exist keeps Chain (spinner only).
        s.lineage_loading = true;
        assert_eq!(s.lineage_section_kind(), LineageSectionKind::Chain);
        // Failure keeps old lineage and clears loading.
        assert!(s.apply_lineage_failure(s.lineage_gen));
        assert!(!s.lineage_loading);
        assert!(s.process_lineage.is_some());

        assert_eq!(s.toggle_highlight_pid(5), Some(5));
        assert_eq!(s.toggle_highlight_pid(5), None);

        s.process_lineage = None;
        s.lineage_loading = true;
        assert_eq!(s.lineage_section_kind(), LineageSectionKind::Loading);
        s.lineage_loading = false;
        assert_eq!(s.lineage_section_kind(), LineageSectionKind::Empty);
    }

    #[test]
    fn trace_validation_selection_and_number_edges() {
        assert!(AppState::is_valid_trace_digits("0"));
        assert!(AppState::is_valid_trace_digits("0080"));
        assert!(!AppState::is_valid_trace_digits(""));
        assert!(!AppState::is_valid_trace_digits("-1"));
        assert!(!AppState::is_valid_trace_digits("1.5"));
        assert!(!AppState::is_valid_trace_digits("١٢٣")); // JS \d only ASCII
        assert_eq!(
            AppState::trigger_trace_submit("  8080  "),
            Some("8080".to_string())
        );
        assert_eq!(AppState::trigger_trace_submit("   "), None);

        let (port, pid, num_text) = AppState::trace_numeric_parts("080");
        assert_eq!(port, Some(80));
        assert_eq!(pid, Some(80));
        assert_eq!(num_text, "80");

        let (big_port, pid_ok, _) = AppState::trace_numeric_parts("65536");
        assert_eq!(big_port, None); // u16 invoke would fail -> no port bindings
        assert_eq!(pid_ok, Some(65536)); // falls back to PID lookup!

        let (_, over_pid, _) = AppState::trace_numeric_parts("4294967296");
        assert_eq!(over_pid, None);

        let bindings = vec![
            PortBinding {
                protocol: "TCP".into(),
                local_addr: "0.0.0.0".into(),
                state: "ESTABLISHED".into(),
                pid: Some(10),
                process_name: None,
            },
            PortBinding {
                protocol: "TCP".into(),
                local_addr: "0.0.0.0".into(),
                state: "LISTEN".into(),
                pid: Some(20),
                process_name: None,
            },
            PortBinding {
                protocol: "TCP".into(),
                local_addr: "0.0.0.0".into(),
                state: "LISTEN".into(),
                pid: Some(20),
                process_name: None,
            },
            PortBinding {
                protocol: "TCP".into(),
                local_addr: "0.0.0.0".into(),
                state: "LISTEN".into(),
                pid: Some(0), // falsy pid 0 excluded
                process_name: None,
            },
        ];
        let choice = AppState::choose_port_trace_target(&bindings).unwrap();
        assert_eq!(choice.pid, 20); // LISTEN preferred over earlier ESTABLISHED
        assert_eq!(choice.distinct_pid_count, 2);
    }

    #[test]
    fn context_menu_cells_and_dropdown_rules() {
        let mut s = state();
        let row = RowConnection::clean(
            conn(Some(0), Some("k"), "TCP", "LISTEN", 0),
            "id".into(),
            None,
        );
        s.open_context_menu(&row, 1270.0, 760.0, 1280.0, 768.0);
        assert_eq!(s.context_menu.x, 1280.0 - 150.0 - 5.0);
        assert_eq!(s.context_menu.y, 768.0 - 60.0 - 5.0);
        assert!(!s.context_menu_shows_open_folder()); // pid 0 falsy -> hidden
        assert_eq!(s.selected_connection.as_ref().unwrap().id, "id");
        assert!(s.clicked_connection_id.is_none()); // right click does not select row

        let texts = cell_display_texts(&row.conn);
        assert_eq!(texts[1], "-"); // pid 0 -> "-"
        assert_eq!(texts[4], "0");
        assert_eq!(texts[5], "*");
        assert_eq!(texts[6], "0");

        s.toggle_dropdown(DropdownKind::State, 3);
        assert_eq!(s.open_dropdown, Some(DropdownKind::State));
        assert_eq!(s.dropdown_active[0], 3);
        s.toggle_dropdown(DropdownKind::State, 1);
        assert_eq!(s.open_dropdown, None);
        assert!(!s.close_dropdown());
    }
}
