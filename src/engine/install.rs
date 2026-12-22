use super::*;

pub(super) fn normalize_core(core: &str) -> String {
    core.trim().to_ascii_lowercase()
}

fn split_natural_chunks(value: &str) -> Vec<Cow<'_, str>> {
    let mut chunks: Vec<Cow<'_, str>> = Vec::new();
    let mut current = String::new();
    let mut current_is_digit: Option<bool> = None;

    for ch in value.trim().chars() {
        if !ch.is_ascii_alphanumeric() {
            if !current.is_empty() {
                chunks.push(Cow::Owned(current));
                current = String::new();
                current_is_digit = None;
            }
            continue;
        }

        let is_digit = ch.is_ascii_digit();
        if let Some(last_kind) = current_is_digit {
            if last_kind != is_digit {
                chunks.push(Cow::Owned(current));
                current = String::new();
            }
        }

        current.push(ch.to_ascii_lowercase());
        current_is_digit = Some(is_digit);
    }

    if !current.is_empty() {
        chunks.push(Cow::Owned(current));
    }

    chunks
}

fn compare_numeric_chunks(left: &str, right: &str) -> Ordering {
    let left_normalized = left.trim_start_matches('0');
    let right_normalized = right.trim_start_matches('0');
    let left_value = if left_normalized.is_empty() {
        "0"
    } else {
        left_normalized
    };
    let right_value = if right_normalized.is_empty() {
        "0"
    } else {
        right_normalized
    };

    left_value
        .len()
        .cmp(&right_value.len())
        .then_with(|| left_value.cmp(right_value))
}

fn is_prerelease_chunk(chunk: &str) -> bool {
    let value = chunk.to_ascii_lowercase();
    value.starts_with("pre")
        || value.starts_with("rc")
        || value.starts_with("snapshot")
        || value.starts_with("beta")
        || value.starts_with("alpha")
}

fn compare_minecraft_versions(left: &str, right: &str) -> Ordering {
    let left_chunks = split_natural_chunks(left);
    let right_chunks = split_natural_chunks(right);
    let max_len = left_chunks.len().max(right_chunks.len());

    for index in 0..max_len {
        match (left_chunks.get(index), right_chunks.get(index)) {
            (Some(left_chunk), Some(right_chunk)) => {
                let left_is_num = left_chunk.chars().all(|ch| ch.is_ascii_digit());
                let right_is_num = right_chunk.chars().all(|ch| ch.is_ascii_digit());

                let order = match (left_is_num, right_is_num) {
                    (true, true) => {
                        compare_numeric_chunks(left_chunk.as_ref(), right_chunk.as_ref())
                    }
                    (false, false) => left_chunk.cmp(right_chunk),
                    (true, false) => Ordering::Greater,
                    (false, true) => Ordering::Less,
                };

                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(left_chunk), None) => {
                return if is_prerelease_chunk(left_chunk.as_ref()) {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            (None, Some(right_chunk)) => {
                return if is_prerelease_chunk(right_chunk.as_ref()) {
                    Ordering::Greater
                } else {
                    Ordering::Less
                };
            }
            (None, None) => break,
        }
    }

    left.trim().cmp(right.trim())
}

fn sort_versions_desc(versions: &mut Vec<String>) {
    versions.sort_by(|left, right| compare_minecraft_versions(right, left));
    versions.dedup();
}

fn versions_cache() -> &'static SyncRwLock<HashMap<String, (Instant, Vec<String>)>> {
    static VERSIONS_CACHE: OnceLock<SyncRwLock<HashMap<String, (Instant, Vec<String>)>>> =
        OnceLock::new();
    VERSIONS_CACHE.get_or_init(|| SyncRwLock::new(HashMap::new()))
}

fn get_cached_versions(core: &str) -> Option<Vec<String>> {
    let cache = versions_cache().read();
    let (cached_at, versions) = cache.get(core)?;
    if cached_at.elapsed().as_secs() <= VERSION_CACHE_TTL_SECS {
        Some(versions.clone())
    } else {
        None
    }
}

fn put_cached_versions(core: &str, versions: &[String]) {
    let mut cache = versions_cache().write();
    cache.insert(core.to_string(), (Instant::now(), versions.to_vec()));
}

fn forge_supports_installer(mc_version: &str) -> bool {
    compare_minecraft_versions(mc_version, "1.11") != Ordering::Less
}

async fn download_to_path(
    client: &Client,
    url: &str,
    destination: &Path,
    events: &OutputTx,
    server_id: &str,
) -> Result<(), String> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|err| format!("Failed to start download from {url}: {err}"))?
        .error_for_status()
        .map_err(|err| format!("Download request failed for {url}: {err}"))?;

    let total_bytes = response.content_length().unwrap_or(0);
    let file_name = destination
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or("server.jar");

    let mut stream = response.bytes_stream();
    let file = tokio_fs::File::create(destination)
        .await
        .map_err(|err| format!("Failed to create file {}: {err}", destination.display()))?;

    let std_file = file.into_std().await;
    let mut buffered_file = BufWriter::with_capacity(64 * 1024, std_file);

    let mut downloaded_bytes: u64 = 0;
    let started_at = Instant::now();

    while let Some(chunk_result) = stream.next().await {
        let chunk = chunk_result.map_err(|err| format!("Download stream failure: {err}"))?;
        buffered_file
            .write_all(&chunk)
            .map_err(|err| format!("Failed writing {}: {err}", destination.display()))?;
        downloaded_bytes += chunk.len() as u64;

        let elapsed_secs = started_at.elapsed().as_secs_f64().max(0.001);
        let speed_mbps = downloaded_bytes as f64 / (1024.0 * 1024.0) / elapsed_secs;
        let percent = if total_bytes > 0 {
            ((downloaded_bytes as f64 / total_bytes as f64) * 100.0).min(100.0)
        } else {
            0.0
        };

        emit_download_progress(
            events,
            DownloadProgressPayload {
                server_id: server_id.to_string(),
                filename: file_name.to_string(),
                downloaded_bytes,
                total_bytes,
                percent,
                speed_mbps,
                done: false,
            },
        );
    }

    buffered_file
        .flush()
        .map_err(|err| format!("Failed to flush {}: {err}", destination.display()))?;

    Ok(())
}

async fn download_to_path_with_headers(
    client: &Client,
    url: &str,
    destination: &Path,
    events: &OutputTx,
    server_id: &str,
    referer: Option<&str>,
) -> Result<(), String> {
    let mut request = client.get(url);

    if let Some(ref_url) = referer {
        request = request.header("Referer", ref_url);
    }

    let response = request
        .send()
        .await
        .map_err(|err| format!("Failed to start download from {url}: {err}"))?
        .error_for_status()
        .map_err(|err| format!("Download request failed for {url}: {err}"))?;

    let total_bytes = response.content_length().unwrap_or(0);
    let file_name = destination
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or("server.jar");

    let mut stream = response.bytes_stream();
    let file = tokio_fs::File::create(destination)
        .await
        .map_err(|err| format!("Failed to create file {}: {err}", destination.display()))?;

    let std_file = file.into_std().await;
    let mut buffered_file = BufWriter::with_capacity(64 * 1024, std_file);

    let mut downloaded_bytes: u64 = 0;
    let started_at = Instant::now();

    while let Some(chunk_result) = stream.next().await {
        let chunk = chunk_result.map_err(|err| format!("Download stream failure: {err}"))?;
        buffered_file
            .write_all(&chunk)
            .map_err(|err| format!("Failed writing {}: {err}", destination.display()))?;
        downloaded_bytes += chunk.len() as u64;

        let elapsed_secs = started_at.elapsed().as_secs_f64().max(0.001);
        let speed_mbps = downloaded_bytes as f64 / (1024.0 * 1024.0) / elapsed_secs;
        let percent = if total_bytes > 0 {
            ((downloaded_bytes as f64 / total_bytes as f64) * 100.0).min(100.0)
        } else {
            0.0
        };

        emit_download_progress(
            events,
            DownloadProgressPayload {
                server_id: server_id.to_string(),
                filename: file_name.to_string(),
                downloaded_bytes,
                total_bytes,
                percent,
                speed_mbps,
                done: false,
            },
        );
    }

    buffered_file
        .flush()
        .map_err(|err| format!("Failed to flush {}: {err}", destination.display()))?;

    Ok(())
}

async fn fetch_json(client: &Client, url: &str) -> Result<Value, String> {
    client
        .get(url)
        .send()
        .await
        .map_err(|err| format!("Request failed for {url}: {err}"))?
        .error_for_status()
        .map_err(|err| format!("Request failed for {url}: {err}"))?
        .json::<Value>()
        .await
        .map_err(|err| format!("Invalid JSON returned by {url}: {err}"))
}

fn extract_last_numeric(values: &[Value], label: &str) -> Result<u32, String> {
    values
        .iter()
        .filter_map(Value::as_u64)
        .max()
        .map(|value| value as u32)
        .ok_or_else(|| format!("No {label} build available"))
}

async fn latest_paper_like_build(
    client: &Client,
    project: &str,
    version: &str,
) -> Result<u32, String> {
    let url = format!("https://api.papermc.io/v2/projects/{project}/versions/{version}");
    let json = fetch_json(client, &url).await?;
    let builds = json
        .get("builds")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("Unexpected build response from {project} API"))?;

    extract_last_numeric(builds, project)
}

async fn vanilla_server_jar_url(client: &Client, version: &str) -> Result<String, String> {
    let manifest = fetch_json(
        client,
        "https://launchermeta.mojang.com/mc/game/version_manifest.json",
    )
    .await?;

    let versions = manifest
        .get("versions")
        .and_then(Value::as_array)
        .ok_or_else(|| String::from("Invalid vanilla version manifest response"))?;

    let details_url = versions
        .iter()
        .find(|entry| entry.get("id").and_then(Value::as_str) == Some(version))
        .and_then(|entry| entry.get("url"))
        .and_then(Value::as_str)
        .map(String::from)
        .ok_or_else(|| format!("Vanilla version {version} was not found"))?;

    let details = fetch_json(client, &details_url).await?;
    details
        .get("downloads")
        .and_then(|downloads| downloads.get("server"))
        .and_then(|server| server.get("url"))
        .and_then(Value::as_str)
        .map(String::from)
        .ok_or_else(|| format!("No server.jar download is available for vanilla {version}"))
}

async fn latest_fabric_installer_version(client: &Client) -> Result<String, String> {
    let installers = fetch_json(client, "https://meta.fabricmc.net/v2/versions/installer").await?;
    installers
        .as_array()
        .and_then(|items| items.first())
        .and_then(|item| item.get("version"))
        .and_then(Value::as_str)
        .map(String::from)
        .ok_or_else(|| String::from("Failed to resolve Fabric installer version"))
}

async fn url_is_available(client: &Client, url: &str) -> Result<bool, String> {
    let response = client
        .head(url)
        .send()
        .await
        .map_err(|err| format!("Failed to check download URL {url}: {err}"))?;
    Ok(response.status().is_success())
}

async fn forge_installer_url(client: &Client, mc_version: &str) -> Result<String, String> {
    if !forge_supports_installer(mc_version) {
        return Err(format!(
            "Forge for Minecraft {mc_version} is not supported by this launcher. Choose Minecraft 1.11+."
        ));
    }

    let promos = fetch_json(
        client,
        "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json",
    )
    .await?;

    let promos_map = promos
        .get("promos")
        .and_then(Value::as_object)
        .ok_or_else(|| String::from("Invalid Forge promotions response"))?;

    let latest_key = format!("{mc_version}-latest");
    let recommended_key = format!("{mc_version}-recommended");

    let mut seen = HashSet::<String>::new();
    let mut candidates = Vec::<String>::new();
    for key in [&latest_key, &recommended_key] {
        if let Some(version) = promos_map.get(key).and_then(Value::as_str) {
            let normalized = version.trim();
            if !normalized.is_empty() && seen.insert(normalized.to_string()) {
                candidates.push(normalized.to_string());
            }
        }
    }

    if candidates.is_empty() {
        return Err(format!(
            "No Forge build metadata found for Minecraft {mc_version}"
        ));
    }

    for forge_version in candidates {
        let installer_url = format!(
            "https://maven.minecraftforge.net/net/minecraftforge/forge/{mc_version}-{forge_version}/forge-{mc_version}-{forge_version}-installer.jar"
        );
        if url_is_available(client, &installer_url).await? {
            return Ok(installer_url);
        }
    }

    Err(format!(
        "No downloadable Forge installer was found for Minecraft {mc_version}. Try a newer Forge version."
    ))
}

async fn run_java_command(
    settings: &AppSettings,
    cwd: &Path,
    args: &[String],
) -> Result<(), String> {
    let mut command = Command::new(java_exec(settings));
    command.current_dir(cwd).args(args);
    #[cfg(target_os = "windows")]
    {
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command
        .output()
        .await
        .map_err(|err| format!("Failed to execute Java: {err}"))?;

    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if stderr.is_empty() {
        Err(format!("Java command exited with status {}", output.status))
    } else {
        Err(format!("Java command failed: {stderr}"))
    }
}

fn choose_generated_server_jar(server_dir: &Path, core: &str) -> Result<PathBuf, String> {
    let entries = fs::read_dir(server_dir)
        .map_err(|err| format!("Failed to inspect {}: {err}", server_dir.display()))?;

    let mut best: Option<(i32, u64, PathBuf)> = None;

    for entry_result in entries {
        let entry =
            entry_result.map_err(|err| format!("Failed to read server directory: {err}"))?;
        let path = entry.path();
        let extension = path
            .extension()
            .and_then(OsStr::to_str)
            .map(|ext| ext.eq_ignore_ascii_case("jar"))
            .unwrap_or(false);
        if !extension {
            continue;
        }

        let name = path
            .file_name()
            .and_then(OsStr::to_str)
            .map(|value| value.to_ascii_lowercase())
            .unwrap_or_default();
        if name.contains("installer") {
            continue;
        }

        let mut score: i32 = 0;
        if name == "server.jar" {
            score += 400;
        }
        if name.contains("server") {
            score += 50;
        }
        if core == "fabric" && name.contains("fabric-server-launch") {
            score += 300;
        }
        if core == "fabric" && name.contains("launch") {
            score += 100;
        }
        if core == "quilt" && name.contains("quilt-server-launch") {
            score += 300;
        }
        if core == "quilt" && name.contains("quilt") {
            score += 200;
        }
        if core == "quilt" && name.contains("launch") {
            score += 100;
        }
        if core == "forge" && name.contains("shim") {
            score += 300;
        }
        if core == "forge" && name.contains("forge") {
            score += 200;
        }
        if core == "forge" && name.contains("universal") {
            score += 100;
        }

        let size = entry
            .metadata()
            .map_err(|err| format!("Failed to read metadata for {}: {err}", path.display()))?
            .len();

        match &best {
            Some((best_score, best_size, _)) => {
                if score > *best_score || (score == *best_score && size > *best_size) {
                    best = Some((score, size, path));
                }
            }
            None => {
                best = Some((score, size, path));
            }
        }
    }

    best.map(|(_, _, path)| path).ok_or_else(|| {
        format!(
            "Could not resolve a generated server JAR inside {}",
            server_dir.display()
        )
    })
}

async fn place_generated_server_jar(
    generated_jar: &Path,
    server_jar_path: &Path,
    core_name: &str,
) -> Result<(), String> {
    if generated_jar == server_jar_path {
        return Ok(());
    }

    if let (Ok(source_real), Ok(target_real)) = (
        fs::canonicalize(generated_jar),
        fs::canonicalize(server_jar_path),
    ) {
        if source_real == target_real {
            return Ok(());
        }
    }

    if server_jar_path.exists() {
        tokio_fs::remove_file(server_jar_path)
            .await
            .map_err(|err| {
                format!(
                    "Failed to replace existing server.jar at {}: {err}",
                    server_jar_path.display()
                )
            })?;
    }

    match tokio_fs::rename(generated_jar, server_jar_path).await {
        Ok(_) => Ok(()),
        Err(_) => tokio_fs::copy(generated_jar, server_jar_path)
            .await
            .map(|_| ())
            .map_err(|err| {
                format!(
                    "Failed to copy generated {core_name} JAR {} to {}: {err}",
                    generated_jar.display(),
                    server_jar_path.display()
                )
            }),
    }
}

pub(super) fn resolve_launch_jar_name(server_dir: &Path, core: &str) -> String {
    if core == "quilt" {
        let quilt_launcher = "quilt-server-launch.jar";
        if server_dir.join(quilt_launcher).exists() {
            return String::from(quilt_launcher);
        }
    }
    String::from("server.jar")
}

pub(super) async fn install_core_jar(
    client: &Client,
    events: &OutputTx,
    server_id: &str,
    core: &str,
    version: &str,
    server_dir: &Path,
    settings: &AppSettings,
) -> Result<(), String> {
    let server_jar_path = server_dir.join("server.jar");

    match core {
        "paper" => {
            let build = latest_paper_like_build(client, "paper", version).await?;
            let url = format!(
                "https://api.papermc.io/v2/projects/paper/versions/{version}/builds/{build}/downloads/paper-{version}-{build}.jar"
            );
            download_to_path(client, &url, &server_jar_path, events, server_id).await?;
        }
        "purpur" => {
            let url = format!("https://api.purpurmc.org/v2/purpur/{version}/latest/download");
            download_to_path(client, &url, &server_jar_path, events, server_id).await?;
        }
        "folia" => {
            let build = latest_paper_like_build(client, "folia", version).await?;
            let url = format!(
                "https://api.papermc.io/v2/projects/folia/versions/{version}/builds/{build}/downloads/folia-{version}-{build}.jar"
            );
            download_to_path(client, &url, &server_jar_path, events, server_id).await?;
        }
        "waterfall" => {
            let build = latest_paper_like_build(client, "waterfall", version).await?;
            let url = format!(
                "https://api.papermc.io/v2/projects/waterfall/versions/{version}/builds/{build}/downloads/waterfall-{version}-{build}.jar"
            );
            download_to_path(client, &url, &server_jar_path, events, server_id).await?;
        }
        "velocity" => {
            let build = latest_paper_like_build(client, "velocity", version).await?;
            let url = format!(
                "https://api.papermc.io/v2/projects/velocity/versions/{version}/builds/{build}/downloads/velocity-{version}-{build}.jar"
            );
            download_to_path(client, &url, &server_jar_path, events, server_id).await?;
        }
        "bungeecord" => {
            let url = String::from(
                "https://hub.spigotmc.org/jenkins/job/BungeeCord/lastSuccessfulBuild/artifact/bootstrap/target/BungeeCord.jar",
            );
            download_to_path_with_headers(
                client,
                &url,
                &server_jar_path,
                events,
                server_id,
                Some("https://hub.spigotmc.org/jenkins/job/BungeeCord/"),
            )
            .await?;
        }
        "vanilla" => {
            let url = vanilla_server_jar_url(client, version).await?;
            download_to_path(client, &url, &server_jar_path, events, server_id).await?;
        }
        "fabric" => {
            let installer_version = latest_fabric_installer_version(client).await?;
            let installer_url = format!(
                "https://maven.fabricmc.net/net/fabricmc/fabric-installer/{installer_version}/fabric-installer-{installer_version}.jar"
            );
            let installer_path = server_dir.join("fabric-installer.jar");
            download_to_path(client, &installer_url, &installer_path, events, server_id).await?;

            emit_download_progress(
                events,
                DownloadProgressPayload {
                    server_id: server_id.to_string(),
                    filename: String::from("fabric-installer"),
                    downloaded_bytes: 0,
                    total_bytes: 0,
                    percent: 95.0,
                    speed_mbps: 0.0,
                    done: false,
                },
            );

            let installer_file_name = installer_path
                .file_name()
                .and_then(OsStr::to_str)
                .map(String::from)
                .ok_or_else(|| String::from("Fabric installer path is invalid"))?;

            run_java_command(
                settings,
                server_dir,
                &[
                    String::from("-jar"),
                    installer_file_name,
                    String::from("server"),
                    String::from("-mcversion"),
                    String::from(version),
                    String::from("-downloadMinecraft"),
                ],
            )
            .await?;

            let generated_jar = choose_generated_server_jar(server_dir, "fabric")?;
            place_generated_server_jar(&generated_jar, &server_jar_path, "Fabric").await?;
        }
        "quilt" => {
            let installer_url =
                String::from("https://quiltmc.org/api/v1/download-latest-installer/java-universal");
            let installer_path = server_dir.join("quilt-installer.jar");
            download_to_path(client, &installer_url, &installer_path, events, server_id).await?;

            emit_download_progress(
                events,
                DownloadProgressPayload {
                    server_id: server_id.to_string(),
                    filename: String::from("quilt-installer"),
                    downloaded_bytes: 0,
                    total_bytes: 0,
                    percent: 95.0,
                    speed_mbps: 0.0,
                    done: false,
                },
            );

            let installer_file_name = installer_path
                .file_name()
                .and_then(OsStr::to_str)
                .map(String::from)
                .ok_or_else(|| String::from("Quilt installer path is invalid"))?;

            run_java_command(
                settings,
                server_dir,
                &[
                    String::from("-jar"),
                    installer_file_name,
                    String::from("install"),
                    String::from("server"),
                    String::from(version),
                    String::from("--download-server"),
                    String::from("--create-scripts"),
                    format!("--install-dir={}", server_dir.display()),
                ],
            )
            .await?;

            let launcher_path = server_dir.join("quilt-server-launch.jar");
            if !launcher_path.exists() {
                return Err(format!(
                    "Quilt installation did not create {}",
                    launcher_path.display()
                ));
            }
        }
        "forge" => {
            let installer_url = forge_installer_url(client, version).await?;
            let installer_path = server_dir.join("forge-installer.jar");
            download_to_path(client, &installer_url, &installer_path, events, server_id).await?;

            emit_download_progress(
                events,
                DownloadProgressPayload {
                    server_id: server_id.to_string(),
                    filename: String::from("forge-installer"),
                    downloaded_bytes: 0,
                    total_bytes: 0,
                    percent: 95.0,
                    speed_mbps: 0.0,
                    done: false,
                },
            );

            let installer_file_name = installer_path
                .file_name()
                .and_then(OsStr::to_str)
                .map(String::from)
                .ok_or_else(|| String::from("Forge installer path is invalid"))?;

            run_java_command(
                settings,
                server_dir,
                &[
                    String::from("-jar"),
                    installer_file_name,
                    String::from("--installServer"),
                ],
            )
            .await?;

            let generated_jar = choose_generated_server_jar(server_dir, "forge")?;
            place_generated_server_jar(&generated_jar, &server_jar_path, "Forge").await?;
        }
        _ => {
            return Err(format!("Unsupported core: {core}"));
        }
    }

    Ok(())
}

pub async fn fetch_versions(core: String) -> Result<Vec<String>, String> {
    let client = Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|err| format!("Failed to initialize HTTP client: {err}"))?;

    let core = normalize_core(&core);
    if let Some(cached) = get_cached_versions(&core) {
        return Ok(cached);
    }

    let mut versions = match core.as_str() {
        "paper" | "folia" | "waterfall" | "velocity" => {
            let url = format!("https://api.papermc.io/v2/projects/{core}");
            let json = fetch_json(&client, &url).await?;
            json.get("versions")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("Invalid {core} versions response"))?
                .iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect::<Vec<_>>()
        }
        "purpur" => {
            let json = fetch_json(&client, "https://api.purpurmc.org/v2/purpur").await?;
            json.get("versions")
                .and_then(Value::as_array)
                .ok_or_else(|| String::from("Invalid Purpur versions response"))?
                .iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect::<Vec<_>>()
        }
        "vanilla" => {
            let json = fetch_json(
                &client,
                "https://launchermeta.mojang.com/mc/game/version_manifest.json",
            )
            .await?;
            json.get("versions")
                .and_then(Value::as_array)
                .ok_or_else(|| String::from("Invalid vanilla versions response"))?
                .iter()
                .filter(|entry| {
                    entry
                        .get("type")
                        .and_then(Value::as_str)
                        .is_some_and(|kind| kind == "release" || kind == "snapshot")
                })
                .filter_map(|entry| entry.get("id").and_then(Value::as_str))
                .map(String::from)
                .collect::<Vec<_>>()
        }
        "fabric" => match fetch_json(&client, "https://meta.fabricmc.net/v2/versions/game").await {
            Ok(json) => json
                .as_array()
                .ok_or_else(|| String::from("Invalid Fabric versions response"))?
                .iter()
                .filter_map(|entry| entry.get("version").and_then(Value::as_str))
                .map(String::from)
                .collect::<Vec<_>>(),
            Err(_) => {
                let manifest = fetch_json(
                    &client,
                    "https://launchermeta.mojang.com/mc/game/version_manifest.json",
                )
                .await?;
                manifest
                    .get("versions")
                    .and_then(Value::as_array)
                    .ok_or_else(|| String::from("Invalid fallback Fabric versions response"))?
                    .iter()
                    .filter(|entry| {
                        entry
                            .get("type")
                            .and_then(Value::as_str)
                            .is_some_and(|kind| kind == "release" || kind == "snapshot")
                    })
                    .filter_map(|entry| entry.get("id").and_then(Value::as_str))
                    .map(String::from)
                    .collect::<Vec<_>>()
            }
        },
        "quilt" => {
            let json = fetch_json(&client, "https://meta.quiltmc.org/v3/versions/game").await?;
            json.as_array()
                .ok_or_else(|| String::from("Invalid Quilt versions response"))?
                .iter()
                .filter_map(|entry| entry.get("version").and_then(Value::as_str))
                .map(String::from)
                .collect::<Vec<_>>()
        }
        "forge" => {
            let json = fetch_json(
                &client,
                "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json",
            )
            .await?;
            let promos = json
                .get("promos")
                .and_then(Value::as_object)
                .ok_or_else(|| String::from("Invalid Forge versions response"))?;
            promos
                .keys()
                .filter_map(|key| key.rsplit_once('-').map(|(version, _)| version))
                .filter(|version| forge_supports_installer(version))
                .map(str::to_string)
                .collect::<Vec<_>>()
        }
        "bungeecord" => vec![String::from("latest")],
        _ => return Err(format!("Unsupported core: {core}")),
    };

    sort_versions_desc(&mut versions);
    if !versions.is_empty() {
        put_cached_versions(&core, &versions);
    }
    Ok(versions)
}
