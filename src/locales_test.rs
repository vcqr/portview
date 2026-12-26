// Generated exhaustive locale key parity test (all original zh-CN/en-US keys).
#![cfg(test)]
use rust_i18n::t;

const ALL_ORIGINAL_KEYS: &[&str] = &[
    "about.appName",
    "about.author",
    "about.description",
    "about.descriptionText",
    "about.github",
    "about.githubLink",
    "about.okButton",
    "about.title",
    "about.version",
    "alerts.connectionStateChanged",
    "alerts.dialogTitle",
    "alerts.getConnectionsFailed",
    "alerts.getLineageFailed",
    "alerts.getProcessDetailsFailed",
    "alerts.noConnectionsForPid",
    "alerts.noExecutablePath",
    "alerts.openFolderFailed",
    "alerts.processKillFailed",
    "alerts.processKilled",
    "alerts.traceInvalidInput",
    "alerts.traceNotFound",
    "alerts.tracePortShared",
    "appTitle",
    "contextMenu.killProcess",
    "contextMenu.openContainingFolder",
    "contextMenu.processDetails",
    "en",
    "lineage.back",
    "lineage.children",
    "lineage.close",
    "lineage.copyChain",
    "lineage.empty",
    "lineage.loading",
    "lineage.locatedTag",
    "lineage.nodeHint",
    "lineage.parentExited",
    "lineage.refresh",
    "lineage.rootTag",
    "lineage.title",
    "menu.about",
    "menu.autoRefresh",
    "menu.darkTheme",
    "menu.language",
    "menu.lightTheme",
    "menu.localPortPlaceholder",
    "menu.protocol",
    "menu.protocolAll",
    "menu.protocolTCP",
    "menu.protocolUDP",
    "menu.refreshInterval",
    "menu.refreshStart",
    "menu.refreshStop",
    "menu.searchLocalPort",
    "menu.searchPlaceholder",
    "menu.searchProcess",
    "menu.state",
    "menu.stateAll",
    "menu.stateCloseWait",
    "menu.stateClosing",
    "menu.stateEstablished",
    "menu.stateFinWait1",
    "menu.stateFinWait2",
    "menu.stateLastAck",
    "menu.stateListen",
    "menu.stateSynRecv",
    "menu.stateSynSent",
    "menu.stateTimeWait",
    "menu.stateUnconn",
    "menu.theme",
    "menu.trace",
    "menu.traceButton",
    "menu.tracePlaceholder",
    "modal.commandLine",
    "modal.copied",
    "modal.copy",
    "modal.cpuUsage",
    "modal.executablePath",
    "modal.memoryUsage",
    "modal.name",
    "modal.openFolder",
    "modal.parentPid",
    "modal.pid",
    "modal.processDetails",
    "modal.processGone",
    "modal.refresh",
    "modal.startTime",
    "statusBar.closeWait",
    "statusBar.established",
    "statusBar.kernel",
    "statusBar.lastUpdate",
    "statusBar.listen",
    "statusBar.other",
    "statusBar.refreshInterval",
    "statusBar.sessionTotal",
    "statusBar.tcpConnections",
    "statusBar.totalConnections",
    "statusBar.udpConnections",
    "statusBar.wait",
    "table.emptyHint",
    "table.emptyTitle",
    "tableHeaders.localAddr",
    "tableHeaders.localPort",
    "tableHeaders.pid",
    "tableHeaders.processName",
    "tableHeaders.protocol",
    "tableHeaders.remoteAddr",
    "tableHeaders.remotePort",
    "tableHeaders.startTime",
    "tableHeaders.state",
    "zh",
];

#[test]
fn every_original_key_exists_in_zh_and_en() {
    let prev = rust_i18n::locale().to_string();
    for &key in ALL_ORIGINAL_KEYS {
        rust_i18n::set_locale("zh");
        let zh = t!(key).to_string();
        assert!(
            !zh.is_empty() && zh != key,
            "missing zh key {key} (got {zh})"
        );
        rust_i18n::set_locale("en");
        let en = t!(key).to_string();
        assert!(
            !en.is_empty() && en != key,
            "missing en key {key} (got {en})"
        );
    }

    rust_i18n::set_locale("zh");
    assert_eq!(t!("about.title").to_string(), "关于");
    assert_eq!(t!("about.okButton").to_string(), "确定");
    assert_eq!(t!("lineage.loading").to_string(), "正在追踪调用链...");
    assert_eq!(
        t!("modal.processGone").to_string(),
        "该进程已退出，以下为最后获取的信息"
    );

    rust_i18n::set_locale("en");
    assert_eq!(t!("about.title").to_string(), "About PortView");
    assert_eq!(t!("table.emptyTitle").to_string(), "No active connections");
    assert_eq!(t!("statusBar.sessionTotal").to_string(), "Total ");
    assert_eq!(t!("menu.refreshInterval").to_string(), "sec");
    assert_eq!(
        t!("statusBar.totalConnections").to_string(),
        "Total Connections"
    );
    assert_eq!(t!("statusBar.kernel").to_string(), "Kernel Connections");

    let shared = t!(
        "alerts.tracePortShared",
        port = "8080",
        count = "2",
        pid = "123"
    )
    .to_string();
    assert!(
        shared.contains("8080") && shared.contains("123"),
        "placeholder format failed: {shared}"
    );
    assert!(!shared.contains("%{"), "unexpanded placeholder: {shared}");

    rust_i18n::set_locale(if prev == "en" { "en" } else { "zh" });
}
