use super::*;
use kit_ui::console::ProcessSession;
pub async fn start_server(events: OutputTx, state: &AppState, id: String) -> Result<(), String> {
    {
        let running = state.running.lock().await;
        if running.contains_key(&id) {
            return Err(String::from("Server is already running"));
        }
    }

    let server = load_servers_cached(&state)
        .await?
        .into_iter()
        .find(|item| item.id == id)
        .ok_or_else(|| String::from("Server not found"))?;

    ensure_server_port_available(server.port)?;
    let settings = load_settings_from_disk().await.unwrap_or_default();
    let java = java_exec(&settings);
    let limits = server_ram_limits();
    let ram_limit = settings.max_ram_mb.clamp(limits.min_mb, limits.max_mb);
    let ram_mb = server.ram_mb.clamp(limits.min_mb, ram_limit);
    let extra_flags = split_jvm_flags(&settings.extra_jvm_flags);
    let profile_flags = split_jvm_flags(&server.jvm_args);

    let mut args = vec![
        format!("-Xms{ram_mb}M"),
        format!("-Xmx{ram_mb}M"),
        "-Dfile.encoding=UTF-8".into(),
        "-Dsun.stdout.encoding=UTF-8".into(),
        "-Dsun.stderr.encoding=UTF-8".into(),
    ];
    args.extend(
        extra_flags
            .into_iter()
            .chain(profile_flags)
            .map(str::to_owned),
    );
    args.push("-jar".into());
    args.push(resolve_launch_jar_name(&server.path, &server.core));
    if core_uses_nogui(&server.core) {
        args.push("nogui".into());
    }
    let mut running = state.running.lock().await;
    if running.contains_key(&id) {
        return Err("Server is already running".into());
    }
    let (session, terminal) =
        tokio::task::spawn_blocking(move || ProcessSession::launch(server.path, java, args))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("Terminal: {e}"))?;
    events
        .try_send(Output::Terminal(id.clone(), Box::new(session)))
        .map_err(|_| "Console is unavailable")?;
    remember_server_pid(state, &id, terminal.pid);
    running.insert(
        id.clone(),
        RunningServer {
            terminal: terminal.clone(),
            core: server.core,
        },
    );
    drop(running);
    let model = state.clone();
    tokio::spawn(async move {
        terminal.wait().await;
        let mut running = model.running.lock().await;
        forget_server_pid(&model, &id);
        running.remove(&id);
    });
    Ok(())
}

pub async fn stop_server(state: &AppState, id: String) -> Result<(), String> {
    send_command(state, id, "stop".into()).await
}
pub async fn send_command(state: &AppState, id: String, command: String) -> Result<(), String> {
    let map = state.running.lock().await;
    let server = map.get(&id).ok_or("Server is not running")?;
    let text = map_proxy_command(&server.core, command.trim().trim_start_matches('/'));
    server.terminal.write_line(&text).map_err(|e| e.to_string())
}

pub async fn restart_server(events: OutputTx, state: &AppState, id: String) -> Result<(), String> {
    stop_server(state, id.clone()).await?;
    tokio::time::timeout(Duration::from_secs(90), async {
        while state.running.lock().await.contains_key(&id) {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    })
    .await
    .map_err(|_| "Server did not stop in 90 seconds")?;
    start_server(events, state, id).await
}
