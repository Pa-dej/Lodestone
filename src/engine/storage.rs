use super::*;

fn home_dir() -> Result<PathBuf, String> {
    if let Some(path) = env::var_os("HOME") {
        return Ok(PathBuf::from(path));
    }

    if let Some(path) = env::var_os("USERPROFILE") {
        return Ok(PathBuf::from(path));
    }

    Err(String::from("Cannot resolve user home directory"))
}

#[cfg(test)]
pub(crate) fn app_data_dir() -> Result<PathBuf, String> {
    static PROFILE: OnceLock<PathBuf> = OnceLock::new();
    Ok(PROFILE
        .get_or_init(|| {
            let path = env::temp_dir().join(format!("lodestone-test-{}", Uuid::new_v4()));
            fs::create_dir_all(&path).unwrap();
            path
        })
        .clone())
}

#[cfg(not(test))]
fn app_data_dir() -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    {
        if let Some(path) = env::var_os("APPDATA") {
            return Ok(PathBuf::from(path).join("Lodestone"));
        }
        if let Some(path) = env::var_os("LOCALAPPDATA") {
            return Ok(PathBuf::from(path).join("Lodestone"));
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Some(path) = env::var_os("XDG_DATA_HOME") {
            return Ok(PathBuf::from(path).join("lodestone"));
        }
    }

    Ok(home_dir()?.join(".lodestone"))
}

pub(super) fn servers_root_dir() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("servers"))
}

fn servers_file_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("servers.json"))
}

pub(super) fn settings_file_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("settings.json"))
}

pub(super) async fn ensure_app_dirs() -> Result<(), String> {
    let app_dir = app_data_dir()?;
    let legacy_dir = home_dir()?.join(".lodestone");

    if app_dir != legacy_dir && !app_dir.exists() && legacy_dir.exists() {
        let _ = tokio_fs::rename(&legacy_dir, &app_dir).await;
    }

    let servers_dir = servers_root_dir()?;
    tokio_fs::create_dir_all(&app_dir)
        .await
        .map_err(|err| format!("Failed to create app data directory: {err}"))?;
    tokio_fs::create_dir_all(&servers_dir)
        .await
        .map_err(|err| format!("Failed to create servers directory: {err}"))?;
    Ok(())
}

async fn load_servers_from_disk() -> Result<Vec<ServerConfig>, String> {
    let file_path = servers_file_path()?;
    if !file_path.exists() {
        return Ok(Vec::new());
    }

    let bytes = tokio_fs::read(&file_path)
        .await
        .map_err(|err| format!("Failed to read servers.json: {err}"))?;

    parse_server_index(&bytes)
}

fn parse_server_index(bytes: &[u8]) -> Result<Vec<ServerConfig>, String> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(Vec::new());
    }
    serde_json::from_slice(bytes).map_err(|err| format!("Failed to parse servers.json: {err}"))
}

#[test]
fn empty_index_is_valid_but_truncated_json_is_not() {
    for bytes in [b"".as_slice(), b" \r\n", b"\xef\xbb\xbf", b"\xef\xbb\xbf[]"] {
        assert!(parse_server_index(bytes).unwrap().is_empty());
    }
    assert!(parse_server_index(b"[{").is_err());
}

pub(super) async fn load_servers_cached(state: &AppState) -> Result<Vec<ServerConfig>, String> {
    {
        let cache = state.servers_cache.read();
        if let Some(ref servers) = *cache {
            return Ok(servers.clone());
        }
    }

    let servers = load_servers_from_disk().await?;
    {
        let mut cache = state.servers_cache.write();
        if cache.is_none() {
            *cache = Some(servers.clone());
        }
    }

    Ok(servers)
}

pub(crate) async fn save_servers_to_disk(
    servers: &[ServerConfig],
    state: Option<&AppState>,
) -> Result<(), String> {
    ensure_app_dirs().await?;
    let file_path = servers_file_path()?;
    let body = serde_json::to_vec_pretty(servers)
        .map_err(|err| format!("Failed to serialize server list: {err}"))?;
    write_json(&file_path, body)
        .await
        .map_err(|err| format!("Failed to write servers.json: {err}"))?;

    if let Some(state) = state {
        *state.servers_cache.write() = Some(servers.to_vec());
    }

    Ok(())
}

pub(super) async fn load_settings_from_disk() -> Result<AppSettings, String> {
    let file_path = settings_file_path()?;
    if !file_path.exists() {
        return Ok(AppSettings::default());
    }

    let bytes = tokio_fs::read(&file_path)
        .await
        .map_err(|err| format!("Failed to read settings.json: {err}"))?;

    serde_json::from_slice::<AppSettings>(&bytes)
        .map_err(|err| format!("Failed to parse settings.json: {err}"))
}

pub(super) async fn save_settings_to_disk(settings: &AppSettings) -> Result<(), String> {
    ensure_app_dirs().await?;
    let file_path = settings_file_path()?;
    let body = serde_json::to_vec_pretty(settings)
        .map_err(|err| format!("Failed to serialize settings: {err}"))?;
    write_json(&file_path, body)
        .await
        .map_err(|err| format!("Failed to write settings.json: {err}"))
}

pub fn load_settings_from_disk_sync() -> AppSettings {
    let file_path = match settings_file_path() {
        Ok(path) => path,
        Err(_) => return AppSettings::default(),
    };

    if !file_path.exists() {
        return AppSettings::default();
    }

    let bytes = match fs::read(&file_path) {
        Ok(content) => content,
        Err(_) => return AppSettings::default(),
    };

    serde_json::from_slice::<AppSettings>(&bytes).unwrap_or_default()
}

pub fn should_minimize_to_tray_on_close() -> bool {
    load_settings_from_disk_sync().minimize_to_tray
}

pub(super) fn should_kill_server_processes_on_exit() -> bool {
    load_settings_from_disk_sync().kill_server_processes_on_exit
}

// Stage beside the destination so a failed write cannot truncate the last valid profile.
async fn write_json(path: &Path, body: Vec<u8>) -> std::io::Result<()> {
    let staged = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let result = async {
        tokio_fs::write(&staged, body).await?;
        tokio_fs::rename(&staged, path).await
    }
    .await;
    if result.is_err() {
        let _ = tokio_fs::remove_file(staged).await;
    }
    result
}
