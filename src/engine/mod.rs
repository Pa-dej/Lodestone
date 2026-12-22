mod storage;
pub(crate) use storage::*;
mod install;
pub(crate) use install::*;
mod properties;
pub(crate) use properties::*;
mod process;
use futures_util::StreamExt;
use parking_lot::RwLock as SyncRwLock;
pub(crate) use process::*;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    borrow::Cow,
    cmp::Ordering,
    collections::{HashMap, HashSet},
    env,
    ffi::OsStr,
    fs,
    io::{BufWriter, ErrorKind, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::Command as StdCommand,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

pub enum Output {
    RestartStarting(String),
    LaunchDelayed(String),
    LaunchFinished(String, Result<(), String>),
    Terminal(String, Box<kit_ui::console::ProcessSession>),
    Download(DownloadProgressPayload),
}
pub type OutputTx = async_channel::Sender<Output>;
use tokio::{fs as tokio_fs, process::Command, sync::Mutex as AsyncMutex};
use uuid::Uuid;

const VERSION_CACHE_TTL_SECS: u64 = 300;
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    pub id: String,
    pub name: String,
    pub core: String,
    pub version: String,
    pub port: u16,
    pub ram_mb: u32,
    #[serde(default)]
    pub jvm_args: String,
    pub path: PathBuf,
    pub running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub online_players: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_players: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewServerConfig {
    pub name: String,
    pub core: String,
    pub version: String,
    pub port: u16,
    pub ram_mb: u32,
    #[serde(default)]
    pub jvm_args: String,
    #[serde(default)]
    pub properties: ServerPropertiesConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateServerProfileConfig {
    pub id: String,
    pub name: String,
    pub port: u16,
    pub ram_mb: u32,
    #[serde(default)]
    pub jvm_args: String,
    #[serde(default)]
    pub motd: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerPropertiesConfig {
    pub motd: String,
    pub gamemode: String,
    pub difficulty: String,
    pub online_mode: bool,
    pub pvp: bool,
    pub view_distance: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerPropertyEntry {
    pub key: String,
    pub value: String,
}

impl Default for ServerPropertiesConfig {
    fn default() -> Self {
        Self {
            motd: String::from("A Lodestone Minecraft Server"),
            gamemode: String::from("survival"),
            difficulty: String::from("normal"),
            online_mode: true,
            pvp: true,
            view_distance: 10,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    #[serde(default = "default_java_path")]
    pub java_path: String,
    #[serde(default = "default_max_ram_mb")]
    pub max_ram_mb: u32,
    #[serde(default)]
    pub extra_jvm_flags: String,
    pub language: String,
    pub light: bool,
    #[serde(default = "default_true")]
    pub kitty_trail: bool,
    pub trail_opacity: u8,
    pub order: Vec<String>,
    pub recent_servers: Vec<String>,
    pub minimize_to_tray: bool,
    pub autostart_servers: bool,
    #[serde(default = "default_true")]
    pub kill_server_processes_on_exit: bool,
}

impl AppSettings {
    pub fn record_launch(&mut self, id: &str) {
        self.recent_servers.retain(|key| key != id);
        self.recent_servers.insert(0, id.to_owned());
    }

    pub fn recent<'a>(&self, servers: &'a [ServerConfig]) -> Vec<&'a ServerConfig> {
        self.recent_servers
            .iter()
            .filter_map(|key| servers.iter().find(|s| &s.id == key))
            .take(5)
            .collect()
    }

    pub fn cursor_opacity(&self) -> f32 {
        if self.kitty_trail {
            self.trail_opacity.min(100) as f32 / 100.
        } else {
            0.
        }
    }
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            java_path: default_java_path(),
            max_ram_mb: default_max_ram_mb(),
            extra_jvm_flags: String::new(),
            minimize_to_tray: false,
            language: "ru".into(),
            light: false,
            kitty_trail: true,
            trail_opacity: 100,
            order: vec![],
            recent_servers: vec![],
            autostart_servers: false,
            kill_server_processes_on_exit: true,
        }
    }
}

fn default_java_path() -> String {
    String::from("java")
}

fn default_max_ram_mb() -> u32 {
    16_384
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
pub struct RamLimits {
    pub min_mb: u32,
    pub max_mb: u32,
    pub total_mb: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct DownloadProgressPayload {
    pub server_id: String,
    pub filename: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: f64,
    pub speed_mbps: f64,
    pub done: bool,
}

#[derive(Clone)]
struct RunningServer {
    terminal: kit_ui::console::ProcessControl,
    exited: async_channel::Receiver<()>,
    core: String,
}

#[derive(Clone, Default)]
pub struct AppState {
    running: Arc<AsyncMutex<HashMap<String, RunningServer>>>,
    servers_cache: Arc<SyncRwLock<Option<Vec<ServerConfig>>>>,
    tracked_server_pids: Arc<SyncRwLock<HashMap<String, u32>>>,
}

const MIN_SERVER_RAM_MB: u32 = 512;
const MAX_SERVER_RAM_MB: u32 = 262_144;

#[cfg(target_os = "windows")]
#[repr(C)]
struct MemoryStatusEx {
    dw_length: u32,
    dw_memory_load: u32,
    ull_total_phys: u64,
    ull_avail_phys: u64,
    ull_total_page_file: u64,
    ull_avail_page_file: u64,
    ull_total_virtual: u64,
    ull_avail_virtual: u64,
    ull_avail_extended_virtual: u64,
}

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
}

fn remember_server_pid(state: &AppState, server_id: &str, pid: u32) {
    if pid == 0 || pid == std::process::id() {
        return;
    }

    let mut tracked = state.tracked_server_pids.write();
    tracked.insert(server_id.to_string(), pid);
}

fn forget_server_pid(state: &AppState, server_id: &str) {
    let mut tracked = state.tracked_server_pids.write();
    tracked.remove(server_id);
}

fn tracked_server_pids_snapshot(state: &AppState) -> Vec<(String, u32)> {
    let tracked = state.tracked_server_pids.read();
    tracked
        .iter()
        .map(|(server_id, pid)| (server_id.clone(), *pid))
        .collect()
}

#[cfg(target_os = "windows")]
fn terminate_process_by_pid(pid: u32) -> Result<(), String> {
    if pid == 0 || pid == std::process::id() {
        return Ok(());
    }

    let pid_value = pid.to_string();
    let status = StdCommand::new("taskkill")
        .args(["/PID", pid_value.as_str(), "/T", "/F"])
        .status()
        .map_err(|err| format!("Failed to execute taskkill for PID {pid}: {err}"))?;

    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "taskkill failed for PID {pid} with status {status}"
        ))
    }
}

#[cfg(unix)]
fn terminate_process_by_pid(pid: u32) -> Result<(), String> {
    if pid == 0 || pid == std::process::id() {
        return Ok(());
    }

    let result = unsafe { libc::kill(pid as i32, libc::SIGTERM) };
    if result == 0 {
        return Ok(());
    }

    let err = std::io::Error::last_os_error();
    if err.kind() == ErrorKind::NotFound {
        Ok(())
    } else {
        Err(format!("Failed to terminate PID {pid}: {err}"))
    }
}

#[cfg(not(any(unix, target_os = "windows")))]
fn terminate_process_by_pid(pid: u32) -> Result<(), String> {
    let _ = pid;
    Err(String::from(
        "Killing processes by PID is not supported on this platform",
    ))
}

pub fn kill_tracked_server_processes_if_needed(state: &AppState) {
    if !should_kill_server_processes_on_exit() {
        return;
    }

    let tracked = tracked_server_pids_snapshot(state);
    for (server_id, pid) in tracked {
        if let Err(err) = terminate_process_by_pid(pid) {
            eprintln!(
                "[lodestone] failed to terminate tracked server process {server_id} (pid {pid}): {err}"
            );
        }
    }

    state.tracked_server_pids.write().clear();
}

#[cfg(target_os = "windows")]
fn total_physical_memory_bytes() -> Option<u64> {
    let mut status = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };

    let ok = unsafe { GlobalMemoryStatusEx(&mut status as *mut MemoryStatusEx) };
    if ok == 0 {
        None
    } else {
        Some(status.ull_total_phys)
    }
}

#[cfg(unix)]
fn total_physical_memory_bytes() -> Option<u64> {
    let pages = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) };
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGE_SIZE) };

    if pages <= 0 || page_size <= 0 {
        return None;
    }

    Some((pages as u64).saturating_mul(page_size as u64))
}

#[cfg(not(any(unix, target_os = "windows")))]
fn total_physical_memory_bytes() -> Option<u64> {
    None
}

pub fn server_ram_limits() -> RamLimits {
    let total_mb = total_physical_memory_bytes()
        .map(|bytes| bytes / (1024 * 1024))
        .unwrap_or(0)
        .min(u32::MAX as u64) as u32;

    let detected_max = if total_mb > 0 {
        let reserve_mb = if total_mb >= 8_192 { 1_024 } else { 512 };
        total_mb.saturating_sub(reserve_mb)
    } else {
        default_max_ram_mb()
    };

    let max_mb = detected_max.clamp(MIN_SERVER_RAM_MB, MAX_SERVER_RAM_MB);
    RamLimits {
        min_mb: MIN_SERVER_RAM_MB,
        max_mb,
        total_mb,
    }
}

fn validate_server_ram_mb(requested_mb: u32) -> Result<u32, String> {
    let limits = server_ram_limits();
    if requested_mb < limits.min_mb || requested_mb > limits.max_mb {
        return Err(format!(
            "RAM must be between {} and {} MB for this device",
            limits.min_mb, limits.max_mb
        ));
    }

    Ok(requested_mb.clamp(limits.min_mb, limits.max_mb))
}

fn java_exec(settings: &AppSettings) -> String {
    let trimmed = settings.java_path.trim();
    if trimmed.is_empty() {
        String::from("java")
    } else {
        String::from(trimmed)
    }
}

fn split_jvm_flags(raw: &str) -> Vec<&str> {
    raw.split_whitespace().collect()
}

fn server_name_or_default(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        String::from("server")
    } else {
        String::from(trimmed)
    }
}

fn emit_download_progress(events: &OutputTx, payload: DownloadProgressPayload) {
    let _ = events.try_send(Output::Download(payload));
}

fn extract_port_from_endpoint(endpoint: &str) -> Option<u16> {
    endpoint
        .rsplit_once(':')
        .and_then(|(_, port)| port.parse::<u16>().ok())
}

#[cfg(target_os = "windows")]
fn find_windows_port_owner_pid(port: u16) -> Option<u32> {
    let output = StdCommand::new("netstat")
        .args(["-ano", "-p", "tcp"])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    for line in stdout.lines() {
        let columns: Vec<&str> = line.split_whitespace().collect();
        if columns.len() < 4 {
            continue;
        }
        if !columns[0].eq_ignore_ascii_case("TCP") {
            continue;
        }
        if extract_port_from_endpoint(columns[1]) != Some(port) {
            continue;
        }
        if let Some(pid_col) = columns.last() {
            if let Ok(pid) = pid_col.parse::<u32>() {
                if pid != std::process::id() {
                    return Some(pid);
                }
            }
        }
    }

    None
}

#[cfg(target_os = "windows")]
fn find_windows_process_name(pid: u32) -> Option<String> {
    let filter = format!("PID eq {pid}");
    let output = StdCommand::new("tasklist")
        .args(["/FI", &filter, "/FO", "CSV", "/NH"])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    for line in stdout.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('"') {
            continue;
        }

        let columns: Vec<&str> = trimmed.trim_matches('"').split("\",\"").collect();
        if columns.len() < 2 {
            continue;
        }

        if columns[1].trim() == pid.to_string() {
            return Some(columns[0].trim().to_string());
        }
    }

    None
}

fn format_port_conflict_error(port: u16) -> String {
    #[cfg(target_os = "windows")]
    {
        if let Some(pid) = find_windows_port_owner_pid(port) {
            if let Some(process_name) = find_windows_process_name(pid) {
                return format!("Порт {port} уже занят процессом {process_name} (PID {pid}).");
            }

            return format!("Порт {port} уже занят процессом PID {pid}.");
        }
    }

    format!("Порт {port} уже используется.")
}

fn ensure_server_port_available(port: u16) -> Result<(), String> {
    match TcpListener::bind(("0.0.0.0", port)) {
        Ok(listener) => {
            drop(listener);
            Ok(())
        }
        Err(err) if err.kind() == ErrorKind::AddrInUse => Err(format_port_conflict_error(port)),
        Err(err) => Err(format!("Failed to check server port {port}: {err}")),
    }
}

impl AppState {
    pub fn is_running(&self, id: &str) -> bool {
        self.running_status(id).unwrap_or(true)
    }
    pub fn running_status(&self, id: &str) -> Option<bool> {
        self.running.try_lock().ok().map(|map| map.contains_key(id))
    }
}

fn running_ids(map: &HashMap<String, RunningServer>) -> HashSet<String> {
    map.keys().map(String::from).collect()
}

pub async fn list_servers(state: &AppState) -> Result<Vec<ServerConfig>, String> {
    let mut servers: Vec<ServerConfig> = load_servers_cached(state).await?;

    let running_ids = {
        let running = state.running.lock().await;
        running_ids(&running)
    };

    for server in &mut servers {
        server.running = running_ids.contains(&server.id);

        if server.running {
            if let Ok((online_players, max_players)) =
                get_server_stats_internal(state, &server.id).await
            {
                server.online_players = online_players;
                server.max_players = max_players;
            }
        } else {
            server.online_players = None;
            server.max_players = None;
        }
    }
    Ok(servers)
}

async fn get_server_stats_internal(
    state: &AppState,
    id: &str,
) -> Result<(Option<u32>, Option<u32>), String> {
    let running = {
        let running_map = state.running.lock().await;
        running_map.get(id).cloned()
    };

    let Some(server) = running else {
        return Ok((None, None));
    };

    let max_players = get_max_players_from_properties(state, id)
        .await
        .unwrap_or(20);

    match get_online_players_count(&server, id) {
        Ok(online_count) => Ok((Some(online_count), Some(max_players))),
        Err(_) => Ok((None, None)),
    }
}

fn get_online_players_count(server: &RunningServer, _server_id: &str) -> Result<u32, String> {
    let screen = server.terminal.screen();
    for line in screen.lines().rev().take(30) {
        if let Some(count) = parse_player_count_from_line(line) {
            return Ok(count);
        }
    }

    Ok(0)
}

fn parse_player_count_from_line(line: &str) -> Option<u32> {
    if line.contains("players online") && (line.contains("there are") || line.contains("There are"))
    {
        let mut found_are = false;
        for word in line.split_whitespace() {
            if found_are {
                if let Ok(count) = word.parse::<u32>() {
                    return Some(count);
                }
            }
            if word.eq_ignore_ascii_case("are") {
                found_are = true;
            }
        }
    }

    if line.contains("online players") || line.contains("Online players") {
        if let Some(start) = line.find('(') {
            if let Some(end) = line.find(')') {
                if start < end {
                    let count_str = &line[start + 1..end];
                    if let Ok(count) = count_str.parse::<u32>() {
                        return Some(count);
                    }
                }
            }
        }
    }

    None
}

async fn get_max_players_from_properties(state: &AppState, server_id: &str) -> Result<u32, String> {
    let servers = load_servers_cached(state).await?;
    let server = servers
        .iter()
        .find(|s| s.id == server_id)
        .ok_or("Server not found")?;

    let properties_path = server.path.join("server.properties");

    if !properties_path.exists() {
        return Ok(20);
    }

    let content = tokio_fs::read_to_string(&properties_path)
        .await
        .map_err(|e| format!("Failed to read server.properties: {}", e))?;

    for line in content.lines() {
        if line.starts_with("max-players=") {
            if let Some(value_str) = line.split('=').nth(1) {
                if let Ok(value) = value_str.trim().parse::<u32>() {
                    return Ok(value);
                }
            }
        }
    }

    Ok(20)
}

pub async fn create_server(
    events: OutputTx,
    state: &AppState,
    config: NewServerConfig,
) -> Result<ServerConfig, String> {
    ensure_app_dirs().await?;

    let core = normalize_core(&config.core);
    let supported = [
        "paper",
        "purpur",
        "fabric",
        "quilt",
        "forge",
        "folia",
        "velocity",
        "waterfall",
        "bungeecord",
        "vanilla",
    ];
    if !supported.contains(&core.as_str()) {
        return Err(format!("Unsupported core: {}", config.core));
    }

    let version = config.version.trim();
    if version.is_empty() {
        return Err(String::from("Server version is required"));
    }

    ensure_server_port_available(config.port)?;
    let normalized_ram = validate_server_ram_mb(config.ram_mb)?;

    let id = Uuid::new_v4().to_string();
    let server_name = server_name_or_default(&config.name);
    let dir_name = generate_server_directory_name(&server_name, &core, version);
    let server_dir = servers_root_dir()?.join(&dir_name);

    let server_dir = if server_dir.exists() {
        let mut counter = 1;
        loop {
            let dir_with_suffix = servers_root_dir()?.join(format!("{}-{}", dir_name, counter));
            if !dir_with_suffix.exists() {
                break dir_with_suffix;
            }
            counter += 1;
            if counter > 100 {
                return Err(String::from("Failed to find available directory name"));
            }
        }
    } else {
        server_dir
    };

    tokio_fs::create_dir_all(&server_dir).await.map_err(|err| {
        format!(
            "Failed to create server directory {}: {err}",
            server_dir.display()
        )
    })?;

    let settings = load_settings_from_disk().await.unwrap_or_default();
    let client = Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|err| format!("Failed to initialize HTTP client: {err}"))?;

    install_core_jar(
        &client,
        &events,
        &id,
        &core,
        version,
        &server_dir,
        &settings,
    )
    .await?;

    write_bootstrap_files(
        &id,
        &server_dir,
        &settings,
        normalized_ram,
        &core,
        config.port,
        &config.properties,
        &config.jvm_args,
    )
    .await?;

    let server = ServerConfig {
        id: String::from(&id),
        name: server_name,
        core,
        version: String::from(version),
        port: config.port,
        ram_mb: normalized_ram,
        jvm_args: sanitized_jvm_args(&config.jvm_args),
        path: server_dir,
        running: false,
        online_players: None,
        max_players: None,
    };

    let mut servers = load_servers_cached(state).await?;
    servers.push(server.clone());
    save_servers_to_disk(&servers, Some(state)).await?;

    emit_download_progress(
        &events,
        DownloadProgressPayload {
            server_id: id.clone(),
            filename: String::from("server.jar"),
            downloaded_bytes: 1,
            total_bytes: 1,
            percent: 100.0,
            speed_mbps: 0.0,
            done: true,
        },
    );

    Ok(server)
}

pub async fn delete_server(state: &AppState, id: String) -> Result<(), String> {
    {
        let running = state.running.lock().await;
        if running.contains_key(&id) {
            return Err(String::from("Stop the server before deleting it"));
        }
    }

    let mut servers = load_servers_cached(state).await?;
    let index = servers
        .iter()
        .position(|item| item.id == id)
        .ok_or_else(|| String::from("Server not found"))?;

    let server = servers.remove(index);
    if server.path.exists() {
        tokio_fs::remove_dir_all(&server.path)
            .await
            .map_err(|err| format!("Failed to remove {}: {err}", server.path.display()))?;
    }
    save_servers_to_disk(&servers, Some(state)).await
}

pub async fn update_server_profile(
    state: &AppState,
    config: UpdateServerProfileConfig,
) -> Result<ServerConfig, String> {
    if config.port == 0 {
        return Err(String::from("Port must be between 1 and 65535"));
    }

    let mut servers = load_servers_cached(state).await?;
    let index = servers
        .iter()
        .position(|item| item.id == config.id)
        .ok_or_else(|| String::from("Server not found"))?;

    let running_now = {
        let running = state.running.lock().await;
        running.contains_key(&config.id)
    };

    let normalized_name = server_name_or_default(&config.name);
    let normalized_ram = validate_server_ram_mb(config.ram_mb)?;
    let current_port = servers[index].port;

    if config.port != current_port {
        ensure_server_port_available(config.port)?;
    }

    if running_now && normalized_name != servers[index].name {
        return Err(String::from(
            "Stop the server before renaming it to update folder path safely",
        ));
    }

    if normalized_name != servers[index].name {
        let current_path = servers[index].path.clone();
        let parent_dir = current_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| servers_root_dir().unwrap_or_else(|_| current_path.clone()));

        let mut next_path = parent_dir.join(generate_server_directory_name(
            &normalized_name,
            &servers[index].core,
            &servers[index].version,
        ));

        if next_path != current_path {
            let mut suffix = 1u32;
            while next_path.exists() {
                next_path = parent_dir.join(format!(
                    "{}-{}",
                    generate_server_directory_name(
                        &normalized_name,
                        &servers[index].core,
                        &servers[index].version
                    ),
                    suffix
                ));
                suffix = suffix.saturating_add(1);
                if suffix > 10_000 {
                    return Err(String::from("Failed to find available target folder name"));
                }
            }

            tokio_fs::rename(&current_path, &next_path)
                .await
                .map_err(|err| {
                    format!(
                        "Failed to rename server directory {} -> {}: {err}",
                        current_path.display(),
                        next_path.display()
                    )
                })?;
            servers[index].path = next_path;
        }
    }

    servers[index].name = normalized_name;
    servers[index].port = config.port;
    servers[index].ram_mb = normalized_ram;
    servers[index].jvm_args = sanitized_jvm_args(&config.jvm_args);
    servers[index].running = running_now;

    let updated = servers[index].clone();

    if is_proxy_core(&updated.core) {
        sync_proxy_runtime_config(
            &updated.path,
            &updated.core,
            updated.port,
            config.motd.as_deref(),
        )
        .await?;
    } else {
        upsert_server_property(&updated.path, "server-port", &updated.port.to_string()).await?;
    }
    let settings = load_settings_from_disk().await.unwrap_or_default();
    write_start_scripts(
        &updated.path,
        &settings,
        updated.ram_mb,
        &updated.core,
        &updated.jvm_args,
    )
    .await?;
    save_servers_to_disk(&servers, Some(state)).await?;

    Ok(updated)
}

pub async fn open_server_folder(state: &AppState, id: String) -> Result<(), String> {
    let server = load_servers_cached(state)
        .await?
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| String::from("Server not found"))?;

    if !server.path.exists() {
        return Err(format!(
            "Server folder does not exist: {}",
            server.path.display()
        ));
    }

    #[cfg(target_os = "windows")]
    let mut command = {
        let mut cmd = StdCommand::new("explorer");
        cmd.arg(&server.path);
        cmd
    };

    #[cfg(target_os = "macos")]
    let mut command = {
        let mut cmd = StdCommand::new("open");
        cmd.arg(&server.path);
        cmd
    };

    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut cmd = StdCommand::new("xdg-open");
        cmd.arg(&server.path);
        cmd
    };

    command.spawn().map_err(|err| {
        format!(
            "Failed to open server folder {}: {err}",
            server.path.display()
        )
    })?;

    Ok(())
}

#[cfg(windows)]
mod legacy;
pub fn preferences() -> AppSettings {
    #[allow(unused_mut)]
    let mut settings = load_settings_from_disk_sync();
    #[cfg(all(windows, not(test)))]
    if settings_file_path()
        .ok()
        .and_then(|path| fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_none_or(|json| json.get("language").is_none())
    {
        legacy::import(&mut settings);
    }
    settings
}
pub async fn save_settings(settings: AppSettings) -> Result<(), String> {
    save_settings_to_disk(&settings).await
}

#[cfg(test)]
pub async fn screen_for_test(model: &AppState, id: &str) -> Option<String> {
    model
        .running
        .lock()
        .await
        .get(id)
        .map(|s| s.terminal.screen())
}
