use super::*;

fn normalized_enum(value: &str, allowed: &[&str], fallback: &str) -> String {
    let normalized = value.trim().to_ascii_lowercase();
    if allowed.contains(&normalized.as_str()) {
        normalized
    } else {
        String::from(fallback)
    }
}

fn sanitized_property_value(value: &str) -> String {
    value.replace(['\r', '\n'], " ").trim().to_string()
}

fn sanitized_property_key(key: &str) -> String {
    key.replace(['\r', '\n', '='], "").trim().to_string()
}

pub(super) fn sanitized_jvm_args(args: &str) -> String {
    args.replace(['\r', '\n'], " ").trim().to_string()
}

fn sanitize_directory_name(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

pub(super) fn generate_server_directory_name(name: &str, core: &str, version: &str) -> String {
    let safe_name = sanitize_directory_name(name);
    let safe_core = sanitize_directory_name(core);
    let safe_version = sanitize_directory_name(version);

    format!("{}-{}-{}", safe_name, safe_core, safe_version)
}

pub(super) fn parse_server_properties(content: &str) -> Vec<ServerPropertyEntry> {
    let mut entries = Vec::new();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            continue;
        }

        if let Some((key, value)) = line.split_once('=') {
            let normalized_key = sanitized_property_key(key);
            if normalized_key.is_empty() {
                continue;
            }

            entries.push(ServerPropertyEntry {
                key: normalized_key,
                value: value.trim().to_string(),
            });
        }
    }

    entries
}

fn stringify_server_properties(entries: &[ServerPropertyEntry]) -> String {
    let mut body = String::new();
    for entry in entries {
        body.push_str(&entry.key);
        body.push('=');
        body.push_str(&entry.value);
        body.push('\n');
    }
    body
}

pub(super) async fn upsert_server_property(
    server_path: &Path,
    key: &str,
    value: &str,
) -> Result<(), String> {
    let normalized_key = sanitized_property_key(key);
    if normalized_key.is_empty() {
        return Ok(());
    }

    let normalized_value = sanitized_property_value(value);
    let properties_path = server_path.join("server.properties");
    let mut entries = if properties_path.exists() {
        let content = tokio_fs::read_to_string(&properties_path)
            .await
            .map_err(|err| {
                format!(
                    "Failed to read server properties {}: {err}",
                    properties_path.display()
                )
            })?;
        parse_server_properties(&content)
    } else {
        Vec::new()
    };

    if let Some(existing) = entries
        .iter_mut()
        .find(|entry| entry.key.eq_ignore_ascii_case(&normalized_key))
    {
        existing.key = normalized_key.clone();
        existing.value = normalized_value;
    } else {
        entries.push(ServerPropertyEntry {
            key: normalized_key,
            value: normalized_value,
        });
    }

    entries.sort_by(|a, b| a.key.cmp(&b.key));
    let body = stringify_server_properties(&entries);
    tokio_fs::write(&properties_path, body)
        .await
        .map_err(|err| {
            format!(
                "Failed to write server properties {}: {err}",
                properties_path.display()
            )
        })?;

    Ok(())
}

pub fn is_proxy_core(core: &str) -> bool {
    matches!(core, "velocity" | "waterfall" | "bungeecord")
}

pub(super) fn core_uses_nogui(core: &str) -> bool {
    !is_proxy_core(core)
}

pub(super) fn map_proxy_command(core: &str, command: &str) -> String {
    let normalized = command.trim();
    if normalized.is_empty() {
        return String::new();
    }

    if core.eq_ignore_ascii_case("velocity") && normalized.eq_ignore_ascii_case("stop") {
        return String::from("shutdown");
    }

    if (core.eq_ignore_ascii_case("bungeecord") || core.eq_ignore_ascii_case("waterfall"))
        && normalized.eq_ignore_ascii_case("stop")
    {
        return String::from("end");
    }

    String::from(normalized)
}

fn escape_toml_string(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', " ")
        .replace('\r', " ")
}

fn escape_yaml_single_quoted(value: &str) -> String {
    value
        .replace('\'', "''")
        .replace('\n', " ")
        .replace('\r', " ")
}

fn default_rcon_port(server_port: u16) -> u16 {
    let with_offset = server_port as u32 + 10_000;
    if with_offset <= u16::MAX as u32 {
        return with_offset as u16;
    }

    if server_port > 1_000 {
        return server_port - 1_000;
    }

    25_575
}

async fn write_proxy_bootstrap_files(
    server_dir: &Path,
    core: &str,
    port: u16,
    motd: &str,
) -> Result<(), String> {
    if core == "velocity" {
        let escaped_motd = escape_toml_string(motd);
        let body = format!(
            "config-version = \"2.7\"\n\
             bind = \"0.0.0.0:{port}\"\n\
             motd = \"{escaped_motd}\"\n\
             show-max-players = 500\n\
             online-mode = true\n\
             force-key-authentication = true\n\
             player-info-forwarding-mode = \"NONE\"\n\
             forwarding-secret-file = \"forwarding.secret\"\n\
             announce-forge = false\n\
             kick-existing-players = false\n\
             ping-passthrough = \"DISABLED\"\n\
             enable-player-address-logging = true\n\
             [servers]\n\
             lobby = \"127.0.0.1:25566\"\n\
             try = [\"lobby\"]\n\
             [forced-hosts]\n\
             [advanced]\n\
             compression-threshold = 256\n\
             compression-level = -1\n\
             login-ratelimit = 3000\n\
             connection-timeout = 5000\n\
             read-timeout = 30000\n\
             haproxy-protocol = false\n\
             tcp-fast-open = false\n\
             bungee-plugin-message-channel = true\n\
             show-ping-requests = false\n\
             failover-on-unexpected-server-disconnect = true\n\
             announce-proxy-commands = true\n\
             log-command-executions = false\n\
             log-player-connections = true\n\
             accepts-transfers = false\n"
        );
        let config_path = server_dir.join("velocity.toml");
        tokio_fs::write(&config_path, body)
            .await
            .map_err(|err| format!("Failed to write {}: {err}", config_path.display()))?;
        return Ok(());
    }

    if core == "bungeecord" {
        let escaped_motd = escape_yaml_single_quoted(motd);
        let body = format!(
            "listeners:\n\
             - host: 0.0.0.0:{port}\n\
               motd: '{escaped_motd}'\n\
               tab_list: GLOBAL_PING\n\
               query_enabled: false\n\
               proxy_protocol: false\n\
               ping_passthrough: false\n\
               priorities:\n\
                 - lobby\n\
               bind_local_address: true\n\
               max_players: 100\n\
               tab_size: 60\n\
               force_default_server: false\n\
             remote_ping_cache: -1\n\
             network_compression_threshold: 256\n\
             permissions:\n\
               default:\n\
                 - bungeecord.command.server\n\
                 - bungeecord.command.list\n\
               admin:\n\
                 - bungeecord.command.alert\n\
                 - bungeecord.command.end\n\
             log_pings: true\n\
             connection_throttle_limit: 3\n\
             prevent_proxy_connections: false\n\
             timeout: 30000\n\
             player_limit: -1\n\
             ip_forward: true\n\
             groups:\n\
               md_5:\n\
                 - admin\n\
             remote_ping_timeout: 5000\n\
             connection_throttle: 4000\n\
             log_commands: false\n\
             online_mode: true\n\
             forge_support: true\n\
             disabled_commands:\n\
               - disabledcommandhere\n"
        );
        let config_path = server_dir.join("config.yml");
        tokio_fs::write(&config_path, body)
            .await
            .map_err(|err| format!("Failed to write {}: {err}", config_path.display()))?;
        return Ok(());
    }

    if core == "waterfall" {
        let escaped_motd = escape_yaml_single_quoted(motd);
        let body = format!(
            "listeners:\n\
             - query_port: {port}\n\
               host: 0.0.0.0:{port}\n\
               motd: '{escaped_motd}'\n\
               tab_list: GLOBAL_PING\n\
               query_enabled: false\n\
               proxy_protocol: false\n\
               ping_passthrough: false\n\
               priorities:\n\
                 - lobby\n\
               bind_local_address: true\n\
               max_players: 100\n\
               tab_size: 60\n\
               force_default_server: false\n\
             remote_ping_cache: -1\n\
             network_compression_threshold: 256\n\
             permissions:\n\
               default:\n\
                 - bungeecord.command.server\n\
                 - bungeecord.command.list\n\
               admin:\n\
                 - bungeecord.command.alert\n\
                 - bungeecord.command.end\n\
             log_pings: true\n\
             connection_throttle_limit: 3\n\
             prevent_proxy_connections: false\n\
             timeout: 30000\n\
             player_limit: -1\n\
             ip_forward: true\n\
             groups:\n\
               md_5:\n\
                 - admin\n\
             remote_ping_timeout: 5000\n\
             connection_throttle: 4000\n\
             log_commands: false\n\
             online_mode: true\n\
             forge_support: true\n\
             disabled_commands:\n\
               - disabledcommandhere\n"
        );
        let config_path = server_dir.join("config.yml");
        tokio_fs::write(&config_path, body)
            .await
            .map_err(|err| format!("Failed to write {}: {err}", config_path.display()))?;
    }

    Ok(())
}

fn replace_or_append_prefixed_line(content: &str, prefix: &str, replacement: &str) -> String {
    let mut replaced = false;
    let mut out = Vec::<String>::new();
    for line in content.lines() {
        if !replaced && line.trim_start().starts_with(prefix) {
            let leading_len = line.len() - line.trim_start().len();
            let leading = &line[..leading_len];
            out.push(format!("{leading}{replacement}"));
            replaced = true;
        } else {
            out.push(line.to_string());
        }
    }

    if !replaced {
        out.push(replacement.to_string());
    }

    let mut joined = out.join("\n");
    if !joined.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

fn extract_velocity_motd(content: &str) -> Option<String> {
    for line in content.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("motd") {
            continue;
        }
        let Some((_, value)) = trimmed.split_once('=') else {
            continue;
        };
        let cleaned = value.trim().trim_matches('"').trim_matches('\'').trim();
        if !cleaned.is_empty() {
            return Some(cleaned.to_string());
        }
    }
    None
}

fn extract_bungee_like_motd(content: &str) -> Option<String> {
    for line in content.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("motd:") {
            continue;
        }
        let value = trimmed.trim_start_matches("motd:").trim();
        let cleaned = value.trim_matches('"').trim_matches('\'').trim();
        if !cleaned.is_empty() {
            return Some(cleaned.to_string());
        }
    }
    None
}

pub(super) async fn sync_proxy_runtime_config(
    server_dir: &Path,
    core: &str,
    port: u16,
    motd_override: Option<&str>,
) -> Result<(), String> {
    let default_motd = "A Lodestone Minecraft Server";

    if core == "velocity" {
        let path = server_dir.join("velocity.toml");
        let existing = if path.exists() {
            tokio_fs::read_to_string(&path)
                .await
                .map_err(|err| format!("Failed to read {}: {err}", path.display()))?
        } else {
            String::new()
        };

        let final_motd = sanitized_property_value(
            motd_override.unwrap_or(
                extract_velocity_motd(&existing)
                    .as_deref()
                    .unwrap_or(default_motd),
            ),
        );

        if existing.trim().is_empty() {
            return write_proxy_bootstrap_files(server_dir, core, port, &final_motd).await;
        }

        let with_bind = replace_or_append_prefixed_line(
            &existing,
            "bind",
            &format!("bind = \"0.0.0.0:{port}\""),
        );
        let with_motd = replace_or_append_prefixed_line(
            &with_bind,
            "motd",
            &format!("motd = \"{}\"", escape_toml_string(&final_motd)),
        );

        tokio_fs::write(&path, with_motd)
            .await
            .map_err(|err| format!("Failed to write {}: {err}", path.display()))?;
        return Ok(());
    }

    if core == "bungeecord" {
        let path = server_dir.join("config.yml");
        let existing = if path.exists() {
            tokio_fs::read_to_string(&path)
                .await
                .map_err(|err| format!("Failed to read {}: {err}", path.display()))?
        } else {
            String::new()
        };

        let final_motd = sanitized_property_value(
            motd_override.unwrap_or(
                extract_bungee_like_motd(&existing)
                    .as_deref()
                    .unwrap_or(default_motd),
            ),
        );

        if existing.trim().is_empty() {
            return write_proxy_bootstrap_files(server_dir, core, port, &final_motd).await;
        }

        let with_host =
            replace_or_append_prefixed_line(&existing, "host:", &format!("host: 0.0.0.0:{port}"));
        let with_motd = replace_or_append_prefixed_line(
            &with_host,
            "motd:",
            &format!("motd: '{}'", escape_yaml_single_quoted(&final_motd)),
        );

        tokio_fs::write(&path, with_motd)
            .await
            .map_err(|err| format!("Failed to write {}: {err}", path.display()))?;
        return Ok(());
    }

    if core == "waterfall" {
        let path = server_dir.join("config.yml");
        let existing = if path.exists() {
            tokio_fs::read_to_string(&path)
                .await
                .map_err(|err| format!("Failed to read {}: {err}", path.display()))?
        } else {
            String::new()
        };

        let final_motd = sanitized_property_value(
            motd_override.unwrap_or(
                extract_bungee_like_motd(&existing)
                    .as_deref()
                    .unwrap_or(default_motd),
            ),
        );

        if existing.trim().is_empty() {
            return write_proxy_bootstrap_files(server_dir, core, port, &final_motd).await;
        }

        let with_query_port = replace_or_append_prefixed_line(
            &existing,
            "query_port:",
            &format!("query_port: {port}"),
        );
        let with_host = replace_or_append_prefixed_line(
            &with_query_port,
            "host:",
            &format!("host: 0.0.0.0:{port}"),
        );
        let with_motd = replace_or_append_prefixed_line(
            &with_host,
            "motd:",
            &format!("motd: '{}'", escape_yaml_single_quoted(&final_motd)),
        );

        tokio_fs::write(&path, with_motd)
            .await
            .map_err(|err| format!("Failed to write {}: {err}", path.display()))?;
    }

    Ok(())
}

async fn load_server_motd(server: &ServerConfig) -> String {
    if is_proxy_core(&server.core) {
        if server.core == "velocity" {
            let path = server.path.join("velocity.toml");
            if let Ok(content) = tokio_fs::read_to_string(&path).await {
                if let Some(value) = extract_velocity_motd(&content) {
                    return value;
                }
            }
        } else if server.core == "waterfall" || server.core == "bungeecord" {
            let path = server.path.join("config.yml");
            if let Ok(content) = tokio_fs::read_to_string(&path).await {
                if let Some(value) = extract_bungee_like_motd(&content) {
                    return value;
                }
            }
        }

        return String::from("A Lodestone Minecraft Server");
    }

    let path = server.path.join("server.properties");
    if let Ok(content) = tokio_fs::read_to_string(&path).await {
        for entry in parse_server_properties(&content) {
            if entry.key.eq_ignore_ascii_case("motd") {
                return entry.value;
            }
        }
    }

    String::from("A Lodestone Minecraft Server")
}

pub(super) async fn write_start_scripts(
    server_dir: &Path,
    settings: &AppSettings,
    ram_mb: u32,
    core: &str,
    server_jvm_args: &str,
) -> Result<(), String> {
    let java = java_exec(settings);
    let global_args = settings.extra_jvm_flags.trim();
    let server_args = sanitized_jvm_args(server_jvm_args);

    let mut merged_args = String::new();
    if !global_args.is_empty() {
        merged_args.push_str(global_args);
    }
    if !server_args.is_empty() {
        if !merged_args.is_empty() {
            merged_args.push(' ');
        }
        merged_args.push_str(&server_args);
    }

    let extra_segment = if merged_args.is_empty() {
        String::new()
    } else {
        format!("{merged_args} ")
    };
    let launch_jar = resolve_launch_jar_name(server_dir, core);

    let nogui_segment = if core_uses_nogui(core) { " nogui" } else { "" };

    #[cfg(target_os = "windows")]
    {
        let bat_body = format!(
            "@echo off\r\n\"{java}\" -Xms{ram_mb}M -Xmx{ram_mb}M {extra_segment}-jar {launch_jar}{nogui_segment}\r\npause\r\n"
        );
        let bat_path = server_dir.join("start.bat");
        tokio_fs::write(&bat_path, bat_body)
            .await
            .map_err(|err| format!("Failed to write {}: {err}", bat_path.display()))?;
    }

    #[cfg(not(target_os = "windows"))]
    {
        let sh_body = format!(
            "#!/usr/bin/env sh\n\"{java}\" -Xms{ram_mb}M -Xmx{ram_mb}M {extra_segment}-jar {launch_jar}{nogui_segment}\n"
        );
        let sh_path = server_dir.join("start.sh");
        tokio_fs::write(&sh_path, sh_body)
            .await
            .map_err(|err| format!("Failed to write {}: {err}", sh_path.display()))?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = fs::Permissions::from_mode(0o755);
            fs::set_permissions(&sh_path, perms).map_err(|err| {
                format!(
                    "Failed to set executable permissions on {}: {err}",
                    sh_path.display()
                )
            })?;
        }
    }

    Ok(())
}

pub(super) async fn write_bootstrap_files(
    server_id: &str,
    server_dir: &Path,
    settings: &AppSettings,
    ram_mb: u32,
    core: &str,
    port: u16,
    properties: &ServerPropertiesConfig,
    jvm_args: &str,
) -> Result<(), String> {
    let eula_path = server_dir.join("eula.txt");
    tokio_fs::write(&eula_path, "eula=true\n")
        .await
        .map_err(|err| format!("Failed to write {}: {err}", eula_path.display()))?;

    let motd = sanitized_property_value(&properties.motd);

    if is_proxy_core(core) {
        write_proxy_bootstrap_files(server_dir, core, port, &motd).await?;
    } else {
        let props_path = server_dir.join("server.properties");
        let gamemode = normalized_enum(
            &properties.gamemode,
            &["survival", "creative", "adventure", "spectator"],
            "survival",
        );
        let difficulty = normalized_enum(
            &properties.difficulty,
            &["peaceful", "easy", "normal", "hard"],
            "normal",
        );
        let view_distance = properties.view_distance.clamp(3, 32);
        let rcon_port = default_rcon_port(port);
        let rcon_suffix_len = server_id.len().min(12);
        let rcon_password = format!("lodestone-{}", &server_id[..rcon_suffix_len]);

        let props_body = format!(
            "server-port={port}\n\
             motd={motd}\n\
             gamemode={gamemode}\n\
             difficulty={difficulty}\n\
             online-mode={}\n\
             pvp={}\n\
             view-distance={view_distance}\n\
             enable-rcon=true\n\
             rcon.port={rcon_port}\n\
             rcon.password={rcon_password}\n\
             broadcast-rcon-to-ops=false\n",
            properties.online_mode, properties.pvp,
        );
        tokio_fs::write(&props_path, props_body)
            .await
            .map_err(|err| format!("Failed to write {}: {err}", props_path.display()))?;
    }

    write_start_scripts(server_dir, settings, ram_mb, core, jvm_args).await?;

    Ok(())
}

pub async fn get_server_motd(state: &AppState, id: String) -> Result<String, String> {
    let server = load_servers_cached(&state)
        .await?
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| String::from("Server not found"))?;

    Ok(load_server_motd(&server).await)
}

pub async fn get_server_properties(
    state: &AppState,
    id: String,
) -> Result<Vec<ServerPropertyEntry>, String> {
    let server = load_servers_cached(&state)
        .await?
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| String::from("Server not found"))?;

    if is_proxy_core(&server.core) {
        return Err(String::from(
            "server.properties editing is not supported for proxy cores",
        ));
    }

    let properties_path = server.path.join("server.properties");
    if !properties_path.exists() {
        return Ok(Vec::new());
    }

    let content = tokio_fs::read_to_string(&properties_path)
        .await
        .map_err(|err| {
            format!(
                "Failed to read server properties {}: {err}",
                properties_path.display()
            )
        })?;

    Ok(parse_server_properties(&content))
}

pub async fn save_server_properties(
    state: &AppState,
    id: String,
    entries: Vec<ServerPropertyEntry>,
) -> Result<(), String> {
    let server = load_servers_cached(&state)
        .await?
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| String::from("Server not found"))?;

    if is_proxy_core(&server.core) {
        return Err(String::from(
            "server.properties editing is not supported for proxy cores",
        ));
    }

    let mut normalized = Vec::<ServerPropertyEntry>::new();
    for entry in entries {
        let key = sanitized_property_key(&entry.key);
        if key.is_empty() {
            continue;
        }
        let value = sanitized_property_value(&entry.value);
        if let Some(existing) = normalized
            .iter_mut()
            .find(|item| item.key.eq_ignore_ascii_case(&key))
        {
            existing.key = key.clone();
            existing.value = value;
        } else {
            normalized.push(ServerPropertyEntry { key, value });
        }
    }

    normalized.sort_by(|a, b| a.key.cmp(&b.key));

    let properties_path = server.path.join("server.properties");
    let body = stringify_server_properties(&normalized);
    tokio_fs::write(&properties_path, body)
        .await
        .map_err(|err| {
            format!(
                "Failed to write server properties {}: {err}",
                properties_path.display()
            )
        })?;

    if let Some(server_port) = normalized.iter().find(|entry| entry.key == "server-port") {
        if let Ok(parsed_port) = server_port.value.parse::<u16>() {
            let mut servers = load_servers_cached(&state).await?;
            if let Some(server_entry) = servers.iter_mut().find(|item| item.id == id) {
                server_entry.port = parsed_port;
                save_servers_to_disk(&servers, Some(&state)).await?;
            }
        }
    }

    Ok(())
}
