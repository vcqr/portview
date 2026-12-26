//! PortView backend ported from `portview/src-tauri/src/lib.rs` (sysinfo 0.40 +
//! netstat2 0.11), with Tauri commands turned into plain synchronous functions
//! (called on GPUI's background executor by the UI layer) and icon payloads
//! represented as native `ProcessIcon` handles instead of base64 strings.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

use netstat2::{AddressFamilyFlags, ProtocolFlags, ProtocolSocketInfo, TcpState, get_sockets_info};
use sysinfo::{Networks, Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind, Users};

use crate::icon::{self, ProcessIcon};

#[derive(Debug, Clone)]
pub struct TcpConnection {
    pub protocol: String,
    pub local_addr: String,
    pub local_port: u16,
    pub remote_addr: String,
    pub remote_port: u16,
    pub state: String,
    pub pid: Option<u32>,
    pub process_name: Option<String>,
    pub exe_path: Option<String>,
    pub start_time: Option<u64>,
}

#[derive(Clone)]
pub struct ConnectionsSnapshot {
    pub connections: Vec<TcpConnection>,
    pub icons: HashMap<String, ProcessIcon>,
    // Part of the original snapshot payload; UI updates rate via get_net_rate.
    #[allow(dead_code)]
    pub net_rate: NetRate,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NetRate {
    pub down_bps: u64,
    pub up_bps: u64,
    pub total_down: u64,
    pub total_up: u64,
}

#[derive(Debug, Clone)]
pub struct ProcessDetails {
    pub pid: u32,
    pub name: String,
    pub command_line: String,
    pub executable_path: String,
    pub memory_usage: u64,
    pub cpu_usage: f32,
    pub parent_pid: Option<u32>,
    pub start_time: u64,
}

#[derive(Debug, Clone)]
pub struct LineageNode {
    pub pid: u32,
    pub ppid: Option<u32>,
    pub name: String,
    pub command_line: String,
    pub exe_path: Option<String>,
    // Original LineageNode field (carried for schema parity).
    #[allow(dead_code)]
    pub start_time: Option<u64>,
    pub user: Option<String>,
    pub icon: Option<ProcessIcon>,
    pub parent_exited: bool,
    pub is_target: bool,
}

#[derive(Debug, Clone)]
pub struct ProcessLineage {
    pub nodes: Vec<LineageNode>,
    pub children: Vec<LineageNode>,
}

#[derive(Debug, Clone)]
#[allow(dead_code)] // Full original PortBinding schema; trace consumes state/pid.
pub struct PortBinding {
    pub protocol: String,
    pub local_addr: String,
    pub state: String,
    pub pid: Option<u32>,
    pub process_name: Option<String>,
}

pub fn tcp_state_to_string(state: TcpState) -> &'static str {
    match state {
        TcpState::Established => "ESTABLISHED",
        TcpState::SynSent => "SYN_SENT",
        TcpState::SynReceived => "SYN_RECV",
        TcpState::FinWait1 => "FIN_WAIT1",
        TcpState::FinWait2 => "FIN_WAIT2",
        TcpState::TimeWait => "TIME_WAIT",
        TcpState::Closed => "CLOSED",
        TcpState::CloseWait => "CLOSE_WAIT",
        TcpState::LastAck => "LAST_ACK",
        TcpState::Listen => "LISTEN",
        TcpState::Closing => "CLOSING",
        TcpState::DeleteTcb => "DELETE_TCB",
        TcpState::Unknown => "UNKNOWN",
    }
}

fn lock_unpoison<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

// Reuse a single System: CPU usage needs two refreshes of the same instance,
// and rebuilding the full process table per call is expensive.
static SYSTEM: LazyLock<Mutex<System>> =
    LazyLock::new(|| Mutex::new(System::new().expect("failed to initialize sysinfo System")));

// ==================== 系统网络吞吐 ====================

struct NetRateState {
    networks: Option<Networks>,
    last_refresh: Option<Instant>,
    down_bps: u64,
    up_bps: u64,
    total_down: u64,
    total_up: u64,
}

static NET_RATE: LazyLock<Mutex<NetRateState>> = LazyLock::new(|| {
    Mutex::new(NetRateState {
        networks: Networks::new().ok(),
        last_refresh: None,
        down_bps: 0,
        up_bps: 0,
        total_down: 0,
        total_up: 0,
    })
});

pub fn update_net_rate() -> NetRate {
    let mut net = lock_unpoison(&NET_RATE);
    let Some(networks) = net.networks.as_mut() else {
        return NetRate::default();
    };

    networks.refresh(true);

    let mut down_delta = 0u64;
    let mut up_delta = 0u64;
    for (name, data) in networks.iter() {
        let lower = name.to_string_lossy().to_lowercase();
        if lower == "lo"
            || lower.starts_with("lo0")
            || lower.contains("loopback")
            || lower.starts_with("vethernet")
            || lower.starts_with("veth")
            || lower.starts_with("docker")
            || lower.starts_with("br-")
            || lower.contains("virtual")
            || lower.contains("vmware")
            || lower.starts_with("tap-")
            || lower.starts_with("wan miniport")
        {
            continue;
        }
        down_delta += data.received();
        up_delta += data.transmitted();
    }

    net.total_down += down_delta;
    net.total_up += up_delta;

    let (down_bps, up_bps) = match net.last_refresh {
        Some(last) => {
            let secs = last.elapsed().as_secs_f64();
            if secs < 0.05 {
                (net.down_bps, net.up_bps)
            } else {
                (
                    (down_delta as f64 / secs) as u64,
                    (up_delta as f64 / secs) as u64,
                )
            }
        }
        None => (0, 0),
    };

    net.down_bps = down_bps;
    net.up_bps = up_bps;
    net.last_refresh = Some(Instant::now());
    NetRate {
        down_bps,
        up_bps,
        total_down: net.total_down,
        total_up: net.total_up,
    }
}

pub fn get_net_rate() -> NetRate {
    update_net_rate()
}

// ==================== 网络连接 ====================

#[allow(clippy::too_many_arguments)] // Signature mirrors original backend build_connection.
fn build_connection(
    protocol: &str,
    local_addr: String,
    local_port: u16,
    remote_addr: String,
    remote_port: u16,
    state: &str,
    pid: Option<u32>,
    process_map: &HashMap<Pid, &sysinfo::Process>,
) -> TcpConnection {
    let process_info = pid.and_then(|p| process_map.get(&Pid::from_u32(p)));

    let process_name = match process_info {
        Some(process) => Some(process.name().to_string_lossy().into_owned()),
        None if pid.is_some() => Some("[KERNEL]".to_string()),
        None => None,
    };

    let exe_path = process_info
        .and_then(|process| process.exe())
        .map(|path| path.to_string_lossy().to_string());

    let start_time = match process_info {
        Some(process) => Some(process.start_time()),
        None if pid.is_some() => Some(0),
        None => None,
    };

    TcpConnection {
        protocol: protocol.to_string(),
        local_addr,
        local_port,
        remote_addr,
        remote_port,
        state: state.to_string(),
        pid,
        process_name,
        exe_path,
        start_time,
    }
}

pub fn get_connections() -> Result<ConnectionsSnapshot, String> {
    let af_flags = AddressFamilyFlags::IPV4 | AddressFamilyFlags::IPV6;
    let proto_flags = ProtocolFlags::TCP | ProtocolFlags::UDP;

    let sockets_info = get_sockets_info(af_flags, proto_flags).map_err(|e| e.to_string())?;

    let mut system = lock_unpoison(&SYSTEM);
    system.refresh_processes(ProcessesToUpdate::All, true);

    let process_map: HashMap<Pid, &sysinfo::Process> = system
        .processes()
        .iter()
        .map(|(pid, process)| (*pid, process))
        .collect();

    let mut connections = Vec::with_capacity(sockets_info.len());
    for si in sockets_info {
        let pid = si.associated_pids.first().copied();
        match si.protocol_socket_info {
            ProtocolSocketInfo::Tcp(tcp_si) => connections.push(build_connection(
                "TCP",
                tcp_si.local_addr.to_string(),
                tcp_si.local_port,
                tcp_si.remote_addr.to_string(),
                tcp_si.remote_port,
                tcp_state_to_string(tcp_si.state),
                pid,
                &process_map,
            )),
            ProtocolSocketInfo::Udp(udp_si) => connections.push(build_connection(
                "UDP",
                udp_si.local_addr.to_string(),
                udp_si.local_port,
                "*".to_string(),
                0,
                "UNCONN",
                pid,
                &process_map,
            )),
        }
    }
    drop(system);

    let mut icons: HashMap<String, ProcessIcon> = HashMap::new();
    let exe_paths: HashSet<&str> = connections
        .iter()
        .filter_map(|conn| conn.exe_path.as_deref())
        .collect();
    for exe_path in exe_paths {
        if let Some(icon) = icon::get_process_icon(exe_path) {
            icons.insert(exe_path.to_string(), icon);
        }
    }

    let net_rate = update_net_rate();
    Ok(ConnectionsSnapshot {
        connections,
        icons,
        net_rate,
    })
}

// ==================== 进程详情与命令行 ====================

fn process_command_line(process: &sysinfo::Process) -> String {
    process
        .cmd()
        .iter()
        .map(|arg| {
            let arg = arg.to_string_lossy();
            if arg.contains(' ') || arg.contains('\t') {
                format!("\"{}\"", arg.replace('"', "\\\""))
            } else {
                arg.into_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
fn build_command_line_from_strs<'a, I: Iterator<Item = &'a str>>(iter: I) -> String {
    iter.map(|arg| {
        if arg.contains(' ') || arg.contains('\t') {
            format!("\"{}\"", arg.replace('"', "\\\""))
        } else {
            arg.to_string()
        }
    })
    .collect::<Vec<_>>()
    .join(" ")
}

fn build_process_details(pid: u32, process: &sysinfo::Process) -> ProcessDetails {
    ProcessDetails {
        pid,
        name: process.name().to_string_lossy().into_owned(),
        command_line: process_command_line(process),
        executable_path: process
            .exe()
            .map(|path| path.to_string_lossy().to_string())
            .unwrap_or_default(),
        memory_usage: process.memory(),
        cpu_usage: process.cpu_usage(),
        parent_pid: process.parent().map(|p| p.as_u32()),
        start_time: process.start_time(),
    }
}

pub fn get_process_details(pid: u32) -> Result<ProcessDetails, String> {
    let refresh_kind = ProcessRefreshKind::nothing()
        .with_memory()
        .with_cpu()
        .with_cmd(UpdateKind::OnlyIfNotSet)
        .with_exe(UpdateKind::OnlyIfNotSet);

    let mut system = lock_unpoison(&SYSTEM);
    let pid_typed = Pid::from_u32(pid);
    if system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid_typed]),
        false,
        refresh_kind,
    ) == 0
        && system.process(pid_typed).is_none()
    {
        return Err(format!("Process with PID {} not found", pid));
    }

    match system.process(pid_typed) {
        Some(process) => Ok(build_process_details(pid, process)),
        None => Err(format!("Process with PID {} not found", pid)),
    }
}

// ==================== 进程调用链 ====================

fn build_lineage_node(
    pid: u32,
    process: &sysinfo::Process,
    parent_exited: bool,
    is_target: bool,
    users: Option<&Users>,
) -> LineageNode {
    let user = users.and_then(|users| {
        process
            .user_id()
            .and_then(|uid| users.get_user_by_id(uid))
            .map(|u| u.name().to_string())
    });

    LineageNode {
        pid,
        ppid: process.parent().map(|p| p.as_u32()),
        name: process.name().to_string_lossy().into_owned(),
        command_line: process_command_line(process),
        exe_path: process.exe().map(|path| path.to_string_lossy().to_string()),
        start_time: Some(process.start_time()),
        user,
        icon: None,
        parent_exited,
        is_target,
    }
}

pub fn get_process_lineage(pid: u32) -> Result<ProcessLineage, String> {
    let refresh_kind = ProcessRefreshKind::nothing()
        .with_memory()
        .with_cmd(UpdateKind::OnlyIfNotSet)
        .with_exe(UpdateKind::OnlyIfNotSet);

    let mut system = lock_unpoison(&SYSTEM);
    let users = Users::new_with_refreshed_list().ok();

    let mut chain_rev: Vec<LineageNode> = Vec::new();
    let mut seen: HashSet<u32> = HashSet::new();
    let mut current = pid;
    let mut child_start_time: Option<u64> = None;

    loop {
        if current == 0 || !seen.insert(current) {
            break;
        }
        let pid_typed = Pid::from_u32(current);
        if system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid_typed]),
            false,
            refresh_kind,
        ) == 0
            && system.process(pid_typed).is_none()
        {
            if let Some(last) = chain_rev.last_mut() {
                last.parent_exited = true;
            }
            break;
        }
        let Some(process) = system.process(pid_typed) else {
            break;
        };

        let start_time = process.start_time();
        if let Some(child_start) = child_start_time
            && start_time > child_start
        {
            if let Some(last) = chain_rev.last_mut() {
                last.parent_exited = true;
            }
            break;
        }

        child_start_time = Some(start_time);
        chain_rev.push(build_lineage_node(
            current,
            process,
            false,
            current == pid,
            users.as_ref(),
        ));

        match process.parent() {
            Some(p) => current = p.as_u32(),
            None => break,
        }
    }
    let mut nodes: Vec<LineageNode> = chain_rev;
    nodes.reverse();

    let target_pid = Pid::from_u32(pid);
    let mut children: Vec<LineageNode> = system
        .processes()
        .iter()
        .filter(|(_, process)| process.parent() == Some(target_pid))
        .map(|(child_pid, process)| {
            build_lineage_node(child_pid.as_u32(), process, false, false, users.as_ref())
        })
        .collect();
    children.sort_by_key(|node| node.pid);
    children.truncate(50);

    drop(system);
    for node in nodes.iter_mut().chain(children.iter_mut()) {
        if let Some(exe_path) = node.exe_path.as_deref() {
            node.icon = icon::get_process_icon(exe_path);
        }
    }

    Ok(ProcessLineage { nodes, children })
}

// ==================== 端口绑定查询 ====================

pub fn get_port_bindings(port: u16) -> Result<Vec<PortBinding>, String> {
    let af_flags = AddressFamilyFlags::IPV4 | AddressFamilyFlags::IPV6;
    let proto_flags = ProtocolFlags::TCP | ProtocolFlags::UDP;
    let sockets_info = get_sockets_info(af_flags, proto_flags).map_err(|e| e.to_string())?;

    let mut system = lock_unpoison(&SYSTEM);
    system.refresh_processes(ProcessesToUpdate::All, true);

    let mut bindings = Vec::new();
    for si in sockets_info {
        let (protocol, local_addr, local_port, state) = match si.protocol_socket_info {
            ProtocolSocketInfo::Tcp(tcp_si) => (
                "TCP",
                tcp_si.local_addr.to_string(),
                tcp_si.local_port,
                tcp_state_to_string(tcp_si.state).to_string(),
            ),
            ProtocolSocketInfo::Udp(udp_si) => (
                "UDP",
                udp_si.local_addr.to_string(),
                udp_si.local_port,
                "UNCONN".to_string(),
            ),
        };
        if local_port != port {
            continue;
        }
        let pid = si.associated_pids.first().copied();
        let process_name = pid
            .and_then(|p| system.process(Pid::from_u32(p)))
            .map(|process| process.name().to_string_lossy().into_owned());
        bindings.push(PortBinding {
            protocol: protocol.to_string(),
            local_addr,
            state,
            pid,
            process_name,
        });
    }
    Ok(bindings)
}

// ==================== 进程终止与目录打开 ====================

pub fn kill_process(pid: u32) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::process::Command;

        let output = Command::new("kill")
            .arg("-TERM")
            .arg(pid.to_string())
            .output()
            .map_err(|e| format!("Failed to execute kill command: {}", e))?;

        if !output.status.success() {
            let output = Command::new("kill")
                .arg("-KILL")
                .arg(pid.to_string())
                .output()
                .map_err(|e| format!("Failed to execute kill command: {}", e))?;

            if !output.status.success() {
                return Err(format!("Failed to kill process with PID {}", pid));
            }
        }

        Ok(())
    }

    #[cfg(windows)]
    {
        use winapi::um::handleapi::CloseHandle;
        use winapi::um::processthreadsapi::{OpenProcess, TerminateProcess};
        use winapi::um::winnt::PROCESS_TERMINATE;

        unsafe {
            let handle = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if handle.is_null() {
                return Err(format!("Failed to open process with PID {}", pid));
            }

            let result = TerminateProcess(handle, 1);
            CloseHandle(handle);

            if result != 0 {
                Ok(())
            } else {
                Err(format!("Failed to kill process with PID {}", pid))
            }
        }
    }

    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        Err("Unsupported platform".to_string())
    }
}

pub fn open_folder(path: &str) -> Result<(), String> {
    use std::process::Command;

    let path_obj = Path::new(path);
    let dir = if path_obj.is_file() {
        path_obj.parent().unwrap_or(path_obj)
    } else {
        path_obj
    };

    let dir_str = dir.to_string_lossy().to_string();

    #[cfg(target_os = "windows")]
    {
        Command::new("explorer")
            .arg(&dir_str)
            .spawn()
            .map_err(|e| format!("Failed to open explorer: {}", e))?;
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(&dir_str)
            .spawn()
            .map_err(|e| format!("Failed to open finder: {}", e))?;
    }

    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open")
            .arg(&dir_str)
            .spawn()
            .map_err(|e| format!("Failed to open file manager: {}", e))?;
    }

    Ok(())
}

// Arc import convenience for callers that share node icon handles.
#[allow(dead_code)]
type SharedIcon = Arc<ProcessIcon>;

#[cfg(test)]
mod tests {
    use super::*;
    use netstat2::TcpState;

    #[test]
    fn all_13_tcp_states_map_exactly() {
        let cases = [
            (TcpState::Established, "ESTABLISHED"),
            (TcpState::SynSent, "SYN_SENT"),
            (TcpState::SynReceived, "SYN_RECV"),
            (TcpState::FinWait1, "FIN_WAIT1"),
            (TcpState::FinWait2, "FIN_WAIT2"),
            (TcpState::TimeWait, "TIME_WAIT"),
            (TcpState::Closed, "CLOSED"),
            (TcpState::CloseWait, "CLOSE_WAIT"),
            (TcpState::LastAck, "LAST_ACK"),
            (TcpState::Listen, "LISTEN"),
            (TcpState::Closing, "CLOSING"),
            (TcpState::DeleteTcb, "DELETE_TCB"),
            (TcpState::Unknown, "UNKNOWN"),
        ];
        for (state, expected) in cases {
            assert_eq!(tcp_state_to_string(state), expected);
        }
    }

    #[test]
    fn command_line_quotes_args_with_whitespace() {
        let args = ["prog", "hello world", "plain", "tab\there", "say \"hi\""];
        assert_eq!(
            build_command_line_from_strs(args.into_iter()),
            "prog \"hello world\" plain \"tab\there\" \"say \\\"hi\\\"\""
        );
        assert_eq!(build_command_line_from_strs([""].into_iter()), "");
    }

    #[test]
    fn nonexistent_extreme_pid_fails_safely() {
        let res = get_process_details(2_147_483_647);
        assert!(res.is_err());
        let killed = kill_process(2_147_483_647);
        // Windows: OpenProcess fails first ("open"); Unix: kill() fails
        // directly ("kill") — both match the original verbatim.
        let expected = if cfg!(target_os = "windows") {
            "Failed to open process with PID 2147483647"
        } else {
            "Failed to kill process with PID 2147483647"
        };
        assert_eq!(killed.unwrap_err(), expected);
    }

    #[test]
    fn live_own_listener_is_enumerated_in_bindings_connections_and_lineage() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let my_pid = std::process::id();

        let bindings = get_port_bindings(port).expect("get_port_bindings");
        assert!(bindings.iter().all(|b| !b.local_addr.is_empty()));
        assert!(
            bindings
                .iter()
                .any(|b| b.pid == Some(my_pid) && b.state == "LISTEN"),
            "expected own LISTEN binding for port {}, got {:?}",
            port,
            bindings
        );

        let snapshot = get_connections().expect("get_connections");
        assert!(
            snapshot
                .connections
                .iter()
                .any(|c| c.local_port == port && c.pid == Some(my_pid))
        );
        // UDP rows always carry '*' remote and UNCONN state.
        for c in snapshot.connections.iter().filter(|c| c.protocol == "UDP") {
            assert_eq!(c.remote_addr, "*");
            assert_eq!(c.remote_port, 0);
            assert_eq!(c.state, "UNCONN");
        }

        let details = get_process_details(my_pid).expect("get_process_details(self)");
        assert_eq!(details.pid, my_pid);
        assert!(!details.name.is_empty());
        assert!(details.memory_usage > 0);

        let lineage = get_process_lineage(my_pid).expect("get_process_lineage(self)");
        assert!(!lineage.nodes.is_empty());
        assert_eq!(lineage.nodes.last().map(|n| n.pid), Some(my_pid));
        assert!(lineage.nodes.last().unwrap().is_target);
        let mut prev_pid = None;
        for child in &lineage.children {
            assert_eq!(child.ppid, Some(my_pid));
            if let Some(pp) = prev_pid {
                assert!(pp <= child.pid);
            }
            prev_pid = Some(child.pid);
        }
        assert!(lineage.children.len() <= 50);
        drop(listener);
    }
}
