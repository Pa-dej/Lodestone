use super::*;
use kit_ui::console::ProcessSession;
pub async fn start_server(events: OutputTx, state: &AppState, id: String) -> Result<(), String> {
    let next = launch(events.clone(), state, id.clone()).await?;
    let started = Instant::now();
    let mut delayed = false;
    loop {
        if next.exited.is_closed() {
            return Err("Server process exited before it was ready".into());
        }
        if ready(&next.core, &next.terminal.recent_output(160)) {
            return Ok(());
        }
        if !delayed && started.elapsed() >= Duration::from_secs(180) {
            delayed = true;
            let _ = events.try_send(Output::LaunchDelayed(id.clone()));
        }
        let interval = if delayed { 1500 } else { 250 };
        let _ = tokio::time::timeout(Duration::from_millis(interval), next.exited.recv()).await;
    }
}

async fn launch(events: OutputTx, state: &AppState, id: String) -> Result<RunningServer, String> {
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
    let (exit, exited) = async_channel::bounded(1);
    let process = RunningServer {
        terminal: terminal.clone(),
        core: server.core,
        exited,
    };
    running.insert(id.clone(), process.clone());
    drop(running);
    let model = state.clone();
    tokio::spawn(async move {
        terminal.wait().await;
        let mut running = model.running.lock().await;
        forget_server_pid(&model, &id);
        running.remove(&id);
        exit.close();
    });
    Ok(process)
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
    let previous = {
        let running = state.running.lock().await;
        let server = running.get(&id).ok_or("Server is not running")?;
        server
            .terminal
            .write_line(&map_proxy_command(&server.core, "stop"))
            .map_err(|e| e.to_string())?;
        server.exited.clone()
    };
    // Only the cleanup task for this process closes its channel, after removing the PID.
    let _ = tokio::time::timeout(Duration::from_secs(90), previous.recv())
        .await
        .map_err(|_| "Server did not stop in 90 seconds")?;
    events
        .try_send(Output::RestartStarting(id.clone()))
        .map_err(|_| "Console is unavailable")?;
    start_server(events, state, id).await
}

fn ready(core: &str, output: &str) -> bool {
    output.lines().rev().any(|line| {
        let msg = line
            .split_once("]: ")
            .or_else(|| line.split_once(" [INFO] "))
            .map_or(line, |(_, rest)| rest)
            .trim();
        let msg = msg.strip_prefix("[INFO] ").unwrap_or(msg);
        if let Some(time) = msg
            .strip_prefix("Done (")
            .and_then(|s| s.split_once("s)!"))
            .map(|s| s.0)
        {
            return time
                .replace(',', ".")
                .parse::<f64>()
                .is_ok_and(|n| n.is_finite() && n >= 0.);
        }
        matches!(core, "bungeecord" | "waterfall")
            && msg
                .strip_prefix("Listening on ")
                .and_then(|address| address.rsplit_once(':'))
                .is_some_and(|(_, port)| port.parse::<u16>().is_ok())
    })
}

#[test]
fn restart_readiness_is_specific_to_the_core() {
    assert!(ready(
        "purpur",
        "[19:50:02 INFO]: Done (8.235s)! For help, type \"help\""
    ));
    assert!(ready(
        "forge",
        "[Server thread/INFO] [minecraft/DedicatedServer]: Done (2,4s)!"
    ));
    assert!(ready("velocity", "[14:30:00 INFO]: Done (0.71s)!"));
    assert!(ready(
        "bungeecord",
        "12:01:02 [INFO] Listening on /0.0.0.0:25577"
    ));
    for line in [
        "[Server thread/INFO]: <Alex> Done (3s)!",
        "[INFO] Done (4ms)",
        "Done (1s) loading plugin",
        "Listening on /0.0.0.0:25565",
        "[INFO]: [Plugin]: Done (1s)!",
    ] {
        assert!(!ready("purpur", line), "{line}");
    }
}
