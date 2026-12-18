use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

const SOCKS_PORT: u16 = 11081;
const HTTP_PORT: u16 = 18081;
const CORE_BINARY_NAME: &str = "psiphon-tunnel-core-x86_64";

// Official psiphon-tunnel-core binary (from Psiphon-Labs/psiphon-tunnel-core-binaries),
// embedded so the app works out of the box with no separate download.
// Users can override it via Settings → Import core.
static BUNDLED_CORE: &[u8] = include_bytes!("../resources/psiphon-tunnel-core-x86_64");

// Public/community Psiphon network config values (placeholder channel/sponsor IDs).
// The server list itself is hosted and signed by Psiphon; the core verifies it
// with this public key before use.
const REMOTE_SERVER_LIST_URL: &str =
    "https://s3.amazonaws.com//psiphon/web/mjr4-p23r-puwl/server_list_compressed";
const REMOTE_SERVER_LIST_PUBLIC_KEY: &str = "MIICIDANBgkqhkiG9w0BAQEFAAOCAg0AMIICCAKCAgEAt7Ls+/39r+T6zNW7GiVpJfzq/xvL9SBH5rIFnk0RXYEYavax3WS6HOD35eTAqn8AniOwiH+DOkvgSKF2caqk/y1dfq47Pdymtwzp9ikpB1C5OfAysXzBiwVJlCdajBKvBZDerV1cMvRzCKvKwRmvDmHgphQQ7WfXIGbRbmmk6opMBh3roE42KcotLFtqp0RRwLtcBRNtCdsrVsjiI1Lqz/lH+T61sGjSjQ3CHMuZYSQJZo/KrvzgQXpkaCTdbObxHqb6/+i1qaVOfEsvjoiyzTxJADvSytVtcTjijhPEV6XskJVHE1Zgl+7rATr/pDQkw6DPCNBS1+Y6fy7GstZALQXwEDN/qhQI9kWkHijT8ns+i1vGg00Mk/6J75arLhqcodWsdeG/M/moWgqQAnlZAGVtJI1OgeF5fsPpXu4kctOfuZlGjVZXQNW34aOzm8r8S0eVZitPlbhcPiR4gT/aSMz/wd8lZlzZYsje/Jr8u/YtlwjjreZrGRmG8KMOzukV3lLmMppXFMvl4bxv6YFEmIuTsOhbLTwFgh7KYNjodLj/LsqRVfwz31PgWQFTEPICV7GCvgVlPRxnofqKSjgTWI4mxDhBpVcATvaoBl1L/6WLbFvBsoAUBItWwctO2xalKxF5szhGm8lccoc5MZr8kfE0uxMgsxz4er68iCID+rsCAQM=";

#[derive(Default, Clone)]
struct SavedKdeProxy {
    proxy_type: Option<String>,
    http_proxy: Option<String>,
    https_proxy: Option<String>,
    socks_proxy: Option<String>,
}

#[derive(Default)]
struct Inner {
    child: Option<Child>,
    connecting: bool,
    connected: bool,
    region: Option<String>,
    system_proxy_requested: bool,
    saved_kde_proxy: Option<SavedKdeProxy>,
    saved_gnome_mode: Option<String>,
    kde_proxy_applied: bool,
    tun_active: bool,
    tun_packet_channel: bool,
    tun_connected_at: Option<std::time::Instant>,
    tun_channel_error_reported: bool,
}

pub struct AppState(Arc<Mutex<Inner>>);

#[derive(Serialize)]
struct Status {
    connected: bool,
    connecting: bool,
    region: Option<String>,
}

fn imported_core_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|dir| dir.join("imported-core").join(CORE_BINARY_NAME))
}

fn bundled_core_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|dir| dir.join("bundled-core").join(CORE_BINARY_NAME))
}

fn make_executable(path: &PathBuf) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
    }
}

/// Extract the embedded core binary to the app data dir (once, or when it changes).
fn ensure_bundled_core(app: &AppHandle) -> Option<PathBuf> {
    let path = bundled_core_path(app)?;
    let up_to_date = std::fs::metadata(&path)
        .map(|m| m.len() == BUNDLED_CORE.len() as u64)
        .unwrap_or(false);
    if !up_to_date {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok()?;
        }
        std::fs::write(&path, BUNDLED_CORE).ok()?;
        make_executable(&path);
    }
    Some(path)
}

fn find_core_binary(app: &AppHandle) -> Option<PathBuf> {
    // 1. User-imported core wins.
    if let Some(imported) = imported_core_path(app) {
        if imported.is_file() {
            return Some(imported);
        }
    }
    // 2. Bundled official core, extracted on first use.
    if let Some(bundled) = ensure_bundled_core(app) {
        if bundled.is_file() {
            return Some(bundled);
        }
    }

    let mut candidates: Vec<PathBuf> = Vec::new();

    // App data dir, e.g. ~/.local/share/ir.psiphon.linux/
    if let Ok(dir) = app.path().app_data_dir() {
        candidates.push(dir.join(CORE_BINARY_NAME));
    }
    // Where scripts/fetch-core.sh installs it: ~/.local/share/psiphon-linux/
    if let Ok(home) = app.path().home_dir() {
        candidates.push(
            home.join(".local/share/psiphon-linux")
                .join(CORE_BINARY_NAME),
        );
    }
    // System-wide install location (future packaging).
    candidates.push(PathBuf::from("/usr/lib/psiphon-linux").join(CORE_BINARY_NAME));

    for candidate in candidates {
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    // Fall back to PATH lookup.
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(CORE_BINARY_NAME);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn write_core_config(app: &AppHandle, region: &Option<String>, tun_mode: bool) -> Result<PathBuf, String> {
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("cannot resolve app data dir: {e}"))?;
    std::fs::create_dir_all(&data_dir)
        .map_err(|e| format!("cannot create {}: {e}", data_dir.display()))?;

    let mut config = serde_json::json!({
        "LocalHttpProxyPort": HTTP_PORT,
        "LocalSocksProxyPort": SOCKS_PORT,
        "PropagationChannelId": "FFFFFFFFFFFFFFFF",
        "SponsorId": "FFFFFFFFFFFFFFFF",
        "RemoteServerListDownloadFilename": "remote_server_list",
        "RemoteServerListSignaturePublicKey": REMOTE_SERVER_LIST_PUBLIC_KEY,
        "RemoteServerListUrl": REMOTE_SERVER_LIST_URL,
        "UseIndistinguishableTLS": true,
        "EmitBytesTransferred": true
    });
    if tun_mode {
        // Packet tunnel: diagnostic notices include the crucial
        // "DialPacketTunnelChannel: established channel" Info notice;
        // without it we cannot tell proxy-tunnel-up from packet-channel-up.
        config["EmitDiagnosticNotices"] = serde_json::json!(true);
        config["TunnelWholeDevice"] = serde_json::json!(1);
        config["PacketTunnelTransparentDNSIPv4Address"] = serde_json::json!("10.0.0.2");
    }
    if let Some(region) = region.as_deref().filter(|r| !r.is_empty()) {
        config["EgressRegion"] = serde_json::Value::String(region.to_string());
    }

    let config_path = data_dir.join("psiphon.config");
    let text = serde_json::to_string(&config).map_err(|e| e.to_string())?;
    std::fs::write(&config_path, text)
        .map_err(|e| format!("cannot write {}: {e}", config_path.display()))?;
    Ok(config_path)
}

/* ---------------- KDE system proxy (best effort) ---------------- */

fn kreadconfig(key: &str) -> Option<String> {
    let output = Command::new("kreadconfig6")
        .args([
            "--file",
            "kioslaverc",
            "--group",
            "Proxy Settings",
            "--key",
            key,
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

fn kwriteconfig(key: &str, value: Option<&str>) {
    let mut cmd = Command::new("kwriteconfig6");
    cmd.args([
        "--file",
        "kioslaverc",
        "--group",
        "Proxy Settings",
        "--key",
        key,
    ]);
    match value {
        Some(v) => {
            cmd.arg(v);
        }
        None => {
            cmd.arg("--delete");
        }
    }
    if let Err(e) = cmd.status() {
        eprintln!("[psiphon-linux] kwriteconfig6 {key} failed: {e}");
    }
}

fn notify_kde_proxy_changed() {
    // Best effort: ask kded to re-read its configuration (Plasma 6, then 5).
    for service in ["org.kde.kded6", "org.kde.kded5"] {
        let _ = Command::new("qdbus")
            .args([service, "/kded", "reparseConfiguration"])
            .status();
    }
}

fn gsettings_get(schema: &str, key: &str) -> Option<String> {
    let output = Command::new("gsettings").args(["get", schema, key]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let v = String::from_utf8_lossy(&output.stdout).trim().trim_matches('\'').to_string();
    if v.is_empty() { None } else { Some(v) }
}

fn gsettings_set(schema: &str, key: &str, value: &str) {
    let _ = Command::new("gsettings").args(["set", schema, key, value]).status();
}

fn apply_gnome_proxy(inner: &mut Inner) {
    inner.saved_gnome_mode = gsettings_get("org.gnome.system.proxy", "mode");
    gsettings_set("org.gnome.system.proxy", "mode", "manual");
    for proto in ["http", "https"] {
        let schema = format!("org.gnome.system.proxy.{proto}");
        gsettings_set(&schema, "host", "127.0.0.1");
        gsettings_set(&schema, "port", &HTTP_PORT.to_string());
    }
    gsettings_set("org.gnome.system.proxy.socks", "host", "127.0.0.1");
    gsettings_set("org.gnome.system.proxy.socks", "port", &SOCKS_PORT.to_string());
}

fn restore_gnome_proxy(inner: &mut Inner) {
    if let Some(mode) = inner.saved_gnome_mode.take() {
        gsettings_set("org.gnome.system.proxy", "mode", &mode);
    }
}

fn proxy_env_file() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| {
        PathBuf::from(home).join(".config/plasma-workspace/env/psiphon-proxy.sh")
    })
}

fn write_proxy_env_file() {
    if let Some(path) = proxy_env_file() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let content = format!(
            "# Written by Psiphon for Linux while connected; removed on disconnect.\n\
             export http_proxy=http://127.0.0.1:{HTTP_PORT}\n\
             export https_proxy=http://127.0.0.1:{HTTP_PORT}\n\
             export all_proxy=socks5h://127.0.0.1:{SOCKS_PORT}\n\
             export HTTP_PROXY=http://127.0.0.1:{HTTP_PORT}\n\
             export HTTPS_PROXY=http://127.0.0.1:{HTTP_PORT}\n\
             export ALL_PROXY=socks5h://127.0.0.1:{SOCKS_PORT}\n\
             export no_proxy=localhost,127.0.0.1\n"
        );
        let _ = std::fs::write(&path, content);
    }
}

fn remove_proxy_env_file() {
    if let Some(path) = proxy_env_file() {
        let _ = std::fs::remove_file(path);
    }
}

fn apply_kde_proxy(app: &AppHandle, inner: &mut Inner) {
    if inner.kde_proxy_applied {
        return;
    }
    inner.saved_kde_proxy = Some(SavedKdeProxy {
        proxy_type: kreadconfig("ProxyType"),
        http_proxy: kreadconfig("httpProxy"),
        https_proxy: kreadconfig("httpsProxy"),
        socks_proxy: kreadconfig("socksProxy"),
    });
    // ProxyType 1 = manually specified proxy configuration.
    // NOTE: KDE stores "scheme://host port" with a SPACE before the port,
    // not a colon (e.g. "http://127.0.0.1 18081"). The colon form is ignored.
    kwriteconfig("ProxyType", Some("1"));
    kwriteconfig("httpProxy", Some(&format!("http://127.0.0.1 {HTTP_PORT}")));
    kwriteconfig("httpsProxy", Some(&format!("http://127.0.0.1 {HTTP_PORT}")));
    kwriteconfig("socksProxy", Some(&format!("socks://127.0.0.1 {SOCKS_PORT}")));
    notify_kde_proxy_changed();
    apply_gnome_proxy(inner);
    write_proxy_env_file();
    inner.kde_proxy_applied = true;

    // Read back and confirm in the UI log.
    let message = format!(
        "System proxy applied: KDE httpProxy={:?} socksProxy={:?} ProxyType={:?}; GNOME mode=manual; session env file written. Firefox needs manual SOCKS5 127.0.0.1:{SOCKS_PORT}.",
        kreadconfig("httpProxy"),
        kreadconfig("socksProxy"),
        kreadconfig("ProxyType"),
    );
    let _ = app.emit(
        "core-notice",
        serde_json::json!({
            "noticeType": "SystemProxy",
            "data": { "message": message },
            "raw": message,
        }),
    );
}

fn restore_kde_proxy(inner: &mut Inner) {
    if !inner.kde_proxy_applied {
        return;
    }
    if let Some(saved) = inner.saved_kde_proxy.take() {
        kwriteconfig("ProxyType", saved.proxy_type.as_deref());
        kwriteconfig("httpProxy", saved.http_proxy.as_deref());
        kwriteconfig("httpsProxy", saved.https_proxy.as_deref());
        kwriteconfig("socksProxy", saved.socks_proxy.as_deref());
        notify_kde_proxy_changed();
    }
    restore_gnome_proxy(inner);
    remove_proxy_env_file();
    inner.kde_proxy_applied = false;
}


/* ---------------- TUN mode (test build, local only) ---------------- */

static TUN_HELPER: &str = include_str!("../tun-helper.sh");

fn tun_paths(app: &AppHandle) -> Option<(PathBuf, PathBuf)> {
    let dir = app.path().app_data_dir().ok()?;
    Some((dir.join("tun-helper.sh"), dir.join("tun-state")))
}

fn emit_tun_log(app: &AppHandle, line: &str) {
    let _ = app.emit(
        "core-notice",
        serde_json::json!({
            "noticeType": "TunLog",
            "data": { "message": line },
            "raw": line,
        }),
    );
}

/// Write helper script to app data dir and run it via pkexec.
/// Returns helper stdout (setup prints UPLINK=<iface>).
fn run_tun_helper(app: &AppHandle, args: &[&str]) -> Result<String, String> {
    let (helper, _state) = tun_paths(app).ok_or("cannot resolve app data dir")?;
    if let Some(parent) = helper.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&helper, TUN_HELPER).map_err(|e| e.to_string())?;
    make_executable(&helper);

    emit_tun_log(app, &format!("[TUN] pkexec {} {}", helper.display(), args.join(" ")));
    let output = Command::new("pkexec")
        .arg(&helper)
        .args(args)
        .output()
        .map_err(|e| format!("failed to run pkexec: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    for line in stdout.lines() {
        emit_tun_log(app, line);
    }
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    for line in stderr.lines().filter(|l| !l.trim().is_empty()) {
        emit_tun_log(app, &format!("ERROR [TUN] stderr: {line}"));
    }
    if output.status.success() {
        emit_tun_log(app, "[TUN] helper exit=0");
    } else {
        emit_tun_log(
            app,
            &format!(
                "ERROR [TUN] helper exit={}",
                output.status.code().unwrap_or(-1)
            ),
        );
    }
    if output.status.success() {
        Ok(stdout)
    } else {
        Err(format!(
            "TUN helper failed (exit {}). See [TUN] logs.",
            output.status.code().unwrap_or(-1)
        ))
    }
}

fn tun_setup(app: &AppHandle) -> Result<String, String> {
    let (_helper, state) = tun_paths(app).ok_or("cannot resolve app data dir")?;
    let uid = std::env::var("UID").unwrap_or_else(|_| {
        Command::new("id")
            .arg("-u")
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|_| "1000".to_string())
    });
    let out = run_tun_helper(app, &["setup", &uid, &state.display().to_string()])?;
    for line in out.lines() {
        if let Some(iface) = line.trim().strip_prefix("[TUN] UPLINK=") {
            return Ok(iface.trim().to_string());
        }
    }
    Err("TUN setup did not report uplink interface. See [TUN] logs.".to_string())
}

fn tun_teardown(app: &AppHandle) {
    if let Some((_helper, state)) = tun_paths(app) {
        if let Err(e) = run_tun_helper(app, &["teardown", &state.display().to_string()]) {
            emit_tun_log(app, &format!("[TUN] teardown error: {e}"));
        }
    }
}

#[tauri::command]
fn tun_state_exists(app: AppHandle) -> bool {
    tun_paths(&app).map(|(_h, s)| s.is_file()).unwrap_or(false)
}

#[tauri::command]
fn tun_cleanup(app: AppHandle) -> Result<(), String> {
    tun_teardown(&app);
    Ok(())
}

/* ---------------- Core process ---------------- */

fn stop_core(app: Option<&AppHandle>, inner: &mut Inner) {
    if let Some(mut child) = inner.child.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    restore_kde_proxy(inner);
    if inner.tun_active {
        inner.tun_active = false;
        if let Some(app) = app {
            tun_teardown(app);
        }
    }
    inner.connecting = false;
    inner.connected = false;
}

fn spawn_notice_reader(
    app: AppHandle,
    state: Arc<Mutex<Inner>>,
    stream: impl std::io::Read + Send + 'static,
    is_stderr: bool,
) {
    std::thread::spawn(move || {
        let reader = BufReader::new(stream);
        for line in reader.lines() {
            let line = match line {
                Ok(l) => l,
                Err(_) => break,
            };
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<serde_json::Value>(&line) {
                Ok(mut notice) => {
                    let notice_type = notice
                        .get("noticeType")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();

                    if line.contains("DialPacketTunnelChannel: established channel") {
                        if let Ok(mut inner) = state.lock() {
                            inner.tun_packet_channel = true;
                        }
                        emit_tun_log(&app, "[TUN] packet tunnel channel ESTABLISHED");
                    }
                    if notice_type == "Tunnels" {
                        let count = notice
                            .get("data")
                            .and_then(|d| d.get("count"))
                            .and_then(|c| c.as_i64())
                            .unwrap_or(0);
                        if let Ok(mut inner) = state.lock() {
                            if count >= 1 {
                                if !inner.connected {
                                    inner.tun_connected_at = Some(std::time::Instant::now());
                                }
                                inner.connected = true;
                                inner.connecting = false;
                                // Apply the KDE system proxy only once the
                                // tunnel is actually up.
                                if inner.system_proxy_requested {
                                    apply_kde_proxy(&app, &mut inner);
                                }
                            } else if inner.connected {
                                inner.connected = false;
                                inner.connecting = true;
                            }
                        }
                    }

                    if let Some(obj) = notice.as_object_mut() {
                        obj.insert(
                            "raw".to_string(),
                            serde_json::Value::String(line.clone()),
                        );
                    }
                    let _ = app.emit("core-notice", notice);
                }
                Err(_) => {
                    // Non-JSON output (warnings etc.): forward as a log notice.
                    let _ = app.emit(
                        "core-notice",
                        serde_json::json!({
                            "noticeType": if is_stderr { "CoreStderr" } else { "CoreStdout" },
                            "data": { "message": line },
                            "raw": line,
                        }),
                    );
                }
            }
        }
    });
}

/// Read total rx/tx bytes over non-loopback interfaces from /proc/<pid>/net/dev.
/// NOTE: this is the core process's network-namespace counters (i.e. host-wide
/// interface totals), so it approximates tunnel traffic rather than measuring
/// the core process alone. It is still far more reliable than relying on
/// BytesTransferred notices, which may not arrive.
fn read_net_dev(pid: u32) -> Option<(u64, u64)> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/net/dev")).ok()?;
    let mut rx_total: u64 = 0;
    let mut tx_total: u64 = 0;
    for line in text.lines().skip(2) {
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        if iface.trim() == "lo" {
            continue;
        }
        let fields: Vec<&str> = rest.split_whitespace().collect();
        if fields.len() < 16 {
            continue;
        }
        // /proc/net/dev columns: rx bytes is field 0, tx bytes is field 8.
        rx_total += fields[0].parse::<u64>().unwrap_or(0);
        tx_total += fields[8].parse::<u64>().unwrap_or(0);
    }
    Some((rx_total, tx_total))
}

fn spawn_traffic_sampler(app: AppHandle, state: Arc<Mutex<Inner>>, pid: u32) {
    std::thread::spawn(move || {
        let mut baseline: Option<(u64, u64)> = None;
        let mut previous: Option<(u64, u64)> = None;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
            // Stop when the core child is gone or replaced.
            {
                let inner = match state.lock() {
                    Ok(g) => g,
                    Err(_) => return,
                };
                match inner.child.as_ref() {
                    Some(child) if child.id() == pid => {}
                    _ => return,
                }
            }
            let Some((rx, tx)) = read_net_dev(pid) else {
                continue;
            };
            if baseline.is_none() {
                baseline = Some((rx, tx));
                previous = Some((rx, tx));
            }
            let (base_rx, base_tx) = baseline.unwrap();
            let (prev_rx, prev_tx) = previous.unwrap();
            previous = Some((rx, tx));
            let _ = app.emit(
                "traffic-stats",
                serde_json::json!({
                    "rxBytes": rx.saturating_sub(base_rx),
                    "txBytes": tx.saturating_sub(base_tx),
                    "rxSpeed": rx.saturating_sub(prev_rx),
                    "txSpeed": tx.saturating_sub(prev_tx),
                }),
            );
        }
    });
}


/// TUN diagnostics: verify core actually holds the TUN fd, link carrier,
/// policy routing, and that the packet tunnel channel gets established.
/// Emits [TUN] lines; failures start with ERROR (red in Logs panel).
fn spawn_tun_diagnostics(app: AppHandle, state: Arc<Mutex<Inner>>, core_pid: u32) {
    std::thread::spawn(move || {
        for delay_secs in [2u64, 8, 20] {
            std::thread::sleep(std::time::Duration::from_secs(if delay_secs == 2 { 2 } else if delay_secs == 8 { 6 } else { 12 }));
            // Stop if core gone / TUN off.
            let (active, connected, channel, connected_at, reported) = {
                match state.lock() {
                    Ok(inner) => (inner.tun_active, inner.connected, inner.tun_packet_channel, inner.tun_connected_at, inner.tun_channel_error_reported),
                    Err(_) => return,
                }
            };
            if !active {
                return;
            }
            // Does core hold /dev/net/tun open?
            let mut tun_fd = false;
            if let Ok(entries) = std::fs::read_dir(format!("/proc/{core_pid}/fd")) {
                for e in entries.flatten() {
                    if let Ok(target) = std::fs::read_link(e.path()) {
                        if target.to_string_lossy().contains("/dev/net/tun") {
                            tun_fd = true;
                        }
                    }
                }
            }
            let link = Command::new("ip").args(["-details", "link", "show", "psiphon0"]).output()
                .map(|o| String::from_utf8_lossy(&o.stdout).replace('\n', " | "))
                .unwrap_or_default();
            let route_get = Command::new("ip").args(["route", "get", "1.1.1.1"]).output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().replace('\n', " | "))
                .unwrap_or_default();
            let table = Command::new("ip").args(["route", "show", "table", "18081"]).output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().replace('\n', " | "))
                .unwrap_or_default();
            emit_tun_log(&app, &format!("[TUN] diag t+{delay_secs}s core_pid={core_pid} tun_fd_open={tun_fd} connected={connected} packet_channel={channel}"));
            emit_tun_log(&app, &format!("[TUN] diag link: {link}"));
            emit_tun_log(&app, &format!("[TUN] diag route get 1.1.1.1: {route_get}"));
            emit_tun_log(&app, &format!("[TUN] diag table 18081: {table}"));
            if !tun_fd {
                emit_tun_log(&app, "ERROR [TUN] core does NOT hold /dev/net/tun open; TUN link will stay linkdown and no packets flow");
            }
            if link.contains("linkdown") || link.contains("state DOWN") {
                emit_tun_log(&app, "ERROR [TUN] psiphon0 linkdown detected (no carrier / core not attached)");
            }
            if delay_secs == 20 && connected && !channel && !reported {
                if let Ok(mut inner) = state.lock() {
                    inner.tun_channel_error_reported = true;
                }
                let _ = connected_at;
                emit_tun_log(&app, "ERROR [TUN] tunnel is up but packet tunnel channel NOT established after 20s; server may not support packet tunnel. Disconnect and reconnect (different server/region), and send red ERROR lines + DialPacketTunnelChannel notices");
            }
        }
    });
}

#[tauri::command]
fn connect(
    app: AppHandle,
    state: State<'_, AppState>,
    region: Option<String>,
    system_proxy: bool,
    tun_mode: bool,
) -> Result<(), String> {
    {
        let inner = state.0.lock().map_err(|_| "state lock poisoned")?;
        if inner.child.is_some() {
            return Err("core is already running".to_string());
        }
    }

    let core = find_core_binary(&app).ok_or_else(|| {
        format!(
            "{CORE_BINARY_NAME} not found. Run scripts/fetch-core.sh first \
             (installs to ~/.local/share/psiphon-linux/)."
        )
    })?;
    let config_path = write_core_config(&app, &region, tun_mode)?;

    // Run the core with the app data dir as cwd so its datastore and the
    // downloaded remote server list live next to psiphon.config.
    let work_dir = config_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));

    // TUN mode: privileged setup first (pkexec), then core opens psiphon0.
    let tun_uplink = if tun_mode {
        emit_tun_log(&app, "[TUN] TUN mode requested; running privileged setup via pkexec...");
        match tun_setup(&app) {
            Ok(iface) => {
                emit_tun_log(&app, &format!("[TUN] setup ok, uplink={iface}; starting core with -tunDevice psiphon0"));
                Some(iface)
            }
            Err(e) => return Err(e),
        }
    } else {
        None
    };

    let mut cmd = Command::new(&core);
    cmd.arg("-config").arg(&config_path);
    if let Some(iface) = &tun_uplink {
        cmd.arg("-tunDevice")
            .arg("psiphon0")
            .arg("-tunBindInterface")
            .arg(iface)
            .arg("-tunDNSServers")
            .arg("8.8.8.8,8.8.4.4");
    }
    let mut child = cmd
        .current_dir(&work_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            if tun_mode {
                tun_teardown(&app);
            }
            format!("failed to start {}: {e}", core.display())
        })?;

    let core_pid = child.id();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    {
        let mut inner = state.0.lock().map_err(|_| "state lock poisoned")?;
        inner.child = Some(child);
        inner.connecting = true;
        inner.connected = false;
        inner.region = region;
        inner.system_proxy_requested = system_proxy && !tun_mode;
        inner.tun_active = tun_mode;
        inner.tun_packet_channel = false;
        inner.tun_connected_at = None;
        inner.tun_channel_error_reported = false;
    }

    // ConsoleClient writes JSON notices to stderr by default.
    if let Some(stderr) = stderr {
        spawn_notice_reader(app.clone(), Arc::clone(&state.0), stderr, true);
    }
    if let Some(stdout) = stdout {
        spawn_notice_reader(app.clone(), Arc::clone(&state.0), stdout, false);
    }
    spawn_traffic_sampler(app.clone(), Arc::clone(&state.0), core_pid);
    if tun_mode {
        spawn_tun_diagnostics(app.clone(), Arc::clone(&state.0), core_pid);
    }

    // Watcher: if the core exits on its own, clean up proxy + state.
    let watcher_state = Arc::clone(&state.0);
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let exited = {
            let mut inner = match watcher_state.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            match inner.child.as_mut() {
                Some(child) => match child.try_wait() {
                    Ok(Some(_status)) => {
                        inner.child = None;
                        restore_kde_proxy(&mut inner);
                        if inner.tun_active {
                            inner.tun_active = false;
                            tun_teardown(&app);
                        }
                        inner.connecting = false;
                        inner.connected = false;
                        true
                    }
                    Ok(None) => false,
                    Err(_) => false,
                },
                None => return, // disconnected by user; nothing to watch
            }
        };
        if exited {
            let _ = app.emit("core-exited", ());
            return;
        }
    });

    Ok(())
}

#[tauri::command]
fn disconnect(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let mut inner = state.0.lock().map_err(|_| "state lock poisoned")?;
    stop_core(Some(&app), &mut inner);
    Ok(())
}

#[tauri::command]
fn get_status(state: State<'_, AppState>) -> Result<Status, String> {
    let inner = state.0.lock().map_err(|_| "state lock poisoned")?;
    Ok(Status {
        connected: inner.connected,
        connecting: inner.connecting,
        region: inner.region.clone(),
    })
}

#[derive(Serialize)]
struct CoreInfo {
    source: String, // "imported" | "bundled"
    path: String,
}

#[tauri::command]
fn get_core_info(app: AppHandle) -> CoreInfo {
    if let Some(imported) = imported_core_path(&app) {
        if imported.is_file() {
            return CoreInfo {
                source: "imported".to_string(),
                path: imported.display().to_string(),
            };
        }
    }
    CoreInfo {
        source: "bundled".to_string(),
        path: bundled_core_path(&app)
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
    }
}

#[tauri::command]
fn import_core(app: AppHandle, path: String) -> Result<CoreInfo, String> {
    let source = PathBuf::from(&path);
    let bytes = std::fs::read(&source)
        .map_err(|e| format!("cannot read {}: {e}", source.display()))?;
    // Sanity check: must look like an ELF executable.
    if bytes.len() < 4 || &bytes[..4] != b"\x7fELF" {
        return Err("selected file is not a Linux executable (ELF)".to_string());
    }
    let dest = imported_core_path(&app).ok_or("cannot resolve app data dir")?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&dest, &bytes).map_err(|e| e.to_string())?;
    make_executable(&dest);
    Ok(get_core_info(app))
}

#[tauri::command]
fn reset_core(app: AppHandle) -> Result<CoreInfo, String> {
    if let Some(imported) = imported_core_path(&app) {
        if imported.is_file() {
            std::fs::remove_file(&imported).map_err(|e| e.to_string())?;
        }
    }
    Ok(get_core_info(app))
}

/* ---------------- App ---------------- */

fn toggle_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        if window.is_visible().unwrap_or(false) {
            let _ = window.hide();
        } else {
            let _ = window.show();
            let _ = window.set_focus();
        }
    }
}

pub fn run() {
    let state = AppState(Arc::new(Mutex::new(Inner::default())));
    let cleanup_state = Arc::clone(&state.0);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            connect,
            disconnect,
            get_status,
            get_core_info,
            import_core,
            reset_core,
            tun_state_exists,
            tun_cleanup
        ])
        .setup(|app| {
            let show = MenuItem::with_id(app, "show", "Show Psiphon", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;

            let mut tray = TrayIconBuilder::new()
                .tooltip("Psiphon")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => toggle_main_window(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_main_window(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window hides it to the tray; Quit exits for real.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building Psiphon for Linux")
        .run(move |_app, event| {
            if let tauri::RunEvent::Exit = event {
                if let Ok(mut inner) = cleanup_state.lock() {
                    stop_core(None, &mut inner);
                }
            }
        });
}
