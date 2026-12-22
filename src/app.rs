use crate::engine::*;
use kit_ui::{
    console::Console,
    gpui::{prelude::*, *},
    input::{Input, InputChanged},
    theme::{mix, Palette, Theme},
};
use std::{collections::HashMap, time::Duration};
use tokio::runtime::Handle;

pub const CORES: [&str; 10] = [
    "Paper",
    "Purpur",
    "Vanilla",
    "Fabric",
    "Quilt",
    "Forge",
    "Folia",
    "Velocity",
    "Waterfall",
    "BungeeCord",
];

#[derive(Clone, PartialEq, Eq)]
pub enum Page {
    Home,
    Settings,
    Console(String),
    Create,
    Edit(String),
    Properties(String),
    Delete(String),
}

impl Page {
    pub fn section(&self) -> usize {
        match self {
            Self::Console(_) => 1,
            Self::Settings => 2,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LaunchPhase {
    Stopping,
    Starting,
    Restarting,
    Delayed,
}

impl LaunchPhase {
    pub fn label(self, ru: bool) -> &'static str {
        match (self, ru) {
            (Self::Stopping, true) => "Остановка…",
            (Self::Starting | Self::Restarting, true) => "Запуск…",
            (Self::Delayed, true) => "Ожидание…",
            (Self::Stopping, false) => "Stopping…",
            (Self::Starting | Self::Restarting, false) => "Starting…",
            (Self::Delayed, false) => "Waiting…",
        }
    }
}

#[derive(Clone)]
pub enum Action {
    Go(Page),
    Start(String),
    Stop(String),
    Restart(String),
    Folder(String),
    Remove(String),
    Core(&'static str),
    Version(String),
    Submit,

    Toggle(&'static str),
    Cycle(&'static str),
    Dismiss,
}
enum Message {
    Servers(Result<Vec<ServerConfig>, String>),
    Versions(String, Result<Vec<String>, String>),

    Edit(String, Result<String, String>),
    Properties(String, Result<Vec<ServerPropertyEntry>, String>),
    Complete(Result<(), String>, bool),
    Error(String),
}
type Tx = async_channel::Sender<Message>;
pub struct Lodestone {
    state: AppState,
    runtime: Handle,
    tx: Tx,
    output: OutputTx,
    save: async_channel::Sender<AppSettings>,
    pub settings: AppSettings,
    pub servers: Vec<ServerConfig>,
    pub launches: HashMap<String, LaunchPhase>,
    autostart_pending: bool,
    pub page: Page,
    pub animate_page: bool,
    pub error: Option<String>,
    last_index_error: Option<String>,
    pub terminals: HashMap<String, Entity<Console>>,
    pub tabs: crate::terminal::Tabs,
    pub dragging_opacity: bool,
    pub scroll: kit_ui::motion::SmoothScroll,
    pub grid: crate::cards::Grid,
    pub fields: HashMap<&'static str, Entity<Input>>,
    pub properties: Vec<(String, Entity<Input>)>,
    pub core: String,
    pub versions: Vec<String>,
    pub options: ServerPropertiesConfig,
    pub busy: bool,
    pub loading: bool,
    pub download: Option<DownloadProgressPayload>,
    pub limits: RamLimits,
    #[cfg(windows)]
    pub tray: Option<tray_icon::TrayIcon>,
}
impl Lodestone {
    pub fn new(
        state: AppState,
        runtime: Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = preferences();
        let (tx, rx) = async_channel::unbounded();
        let (output, lines) = async_channel::unbounded();
        let (save, changes) = async_channel::unbounded();
        let events = tx.clone();
        runtime.spawn(async move {
            while let Ok(settings) = changes.recv().await {
                if let Err(e) = save_settings(settings).await {
                    let _ = events.send(Message::Error(e)).await;
                }
            }
        });
        let events = tx.clone();
        let model = state.clone();
        runtime.spawn(async move {
            loop {
                let result = list_servers(&model).await;
                if events.send(Message::Servers(result)).await.is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        });
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(message) = rx.recv().await {
                if view
                    .update_in(cx, |this, window, cx| this.receive(message, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |view, cx| {
            while let Ok(output) = lines.recv().await {
                if view
                    .update_in(cx, |this, window, cx| match output {
                        Output::RestartStarting(id) => {
                            this.launches.insert(id, LaunchPhase::Restarting);
                            cx.notify();
                        }
                        Output::LaunchDelayed(id) => {
                            this.launches.insert(id, LaunchPhase::Delayed);
                            cx.notify();
                        }
                        Output::LaunchFinished(id, result) => {
                            this.launches.remove(&id);
                            if let Some(s) = this.servers.iter_mut().find(|s| s.id == id) {
                                s.running = this.state.running_status(&id).unwrap_or(s.running);
                            }
                            if let Err(error) = result {
                                let name = this
                                    .servers
                                    .iter()
                                    .find(|s| s.id == id)
                                    .map_or(&id, |s| &s.name);
                                this.error = Some(format!("{name}: {error}"));
                            }
                            cx.notify();
                        }
                        Output::Download(d) => {
                            this.download = Some(d);
                            cx.notify();
                        }
                        Output::Terminal(id, process) => {
                            this.settings.record_launch(&id);
                            this.persist();
                            this.attach_terminal(id, *process, window, cx)
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let mut fields = HashMap::new();
        for (key, hint) in [
            ("name", "Minecraft"),
            ("version", "1.21.1"),
            ("port", "25565"),
            ("ram", "2048"),
            ("jvm", "-XX:+UseG1GC"),
            ("motd", "A Minecraft Server"),
            ("distance", "10"),
            ("filter", "…"),
        ] {
            let input = Input::new(cx, hint, false);
            cx.subscribe(&input, |_, _, _: &InputChanged, cx| cx.notify())
                .detach();
            fields.insert(key, input);
        }
        #[cfg(windows)]
        let tray = if cfg!(test) {
            None
        } else {
            crate::tray::install(window, cx)
        };
        Self {
            state,
            runtime,
            tx,
            output,
            save,
            autostart_pending: settings.autostart_servers,
            settings,
            servers: vec![],
            launches: HashMap::new(),
            page: Page::Home,
            animate_page: false,
            error: None,
            last_index_error: None,
            terminals: HashMap::new(),
            tabs: Default::default(),
            dragging_opacity: false,
            scroll: Default::default(),
            grid: Default::default(),
            fields,
            properties: vec![],
            core: "Paper".into(),
            versions: vec![],
            options: Default::default(),
            busy: false,
            loading: false,
            download: None,
            limits: server_ram_limits(),
            #[cfg(windows)]
            tray,
        }
    }
    pub fn tr(&self, ru: &'static str, en: &'static str) -> &'static str {
        if self.settings.language == "ru" {
            ru
        } else {
            en
        }
    }
    pub fn theme(&self) -> Theme {
        let mut t = Theme::new(&Palette::default(), !self.settings.light);
        t.accent = 0x5a9e6a;
        t.primary = t.accent;
        t.ring = t.accent;
        t.on_primary = 0x0c2113;
        t.accent_soft = mix(t.panel, t.accent, 0.19);
        t
    }
    fn receive(&mut self, msg: Message, window: &mut Window, cx: &mut Context<Self>) {
        match msg {
            Message::Servers(Ok(mut servers)) => {
                if let Some(previous) = self.last_index_error.take() {
                    if self.error.as_ref() == Some(&previous) {
                        self.error = None;
                    }
                }
                sort_servers(&mut servers, &self.settings.order);
                for s in &mut servers {
                    s.running = self.state.running_status(&s.id).unwrap_or(s.running);
                }
                self.terminals.retain(|id, _| {
                    id.starts_with("shell-") || servers.iter().any(|s| s.id == *id)
                });
                self.tabs.retain(&self.terminals);
                self.servers = servers;
                if std::mem::take(&mut self.autostart_pending) {
                    let ids: Vec<_> = self
                        .servers
                        .iter()
                        .filter(|s| !s.running)
                        .map(|s| s.id.clone())
                        .collect();
                    for id in ids {
                        self.begin_launch(id, false);
                    }
                }
            }
            Message::Servers(Err(e)) => {
                if self.last_index_error.as_ref() == Some(&e) {
                    return;
                }
                self.last_index_error = Some(e.clone());
                self.error = Some(e);
            }
            Message::Error(e) => self.error = Some(e),
            Message::Versions(core, result) if self.page == Page::Create && core == self.core => {
                self.loading = false;
                match result {
                    Ok(list) => {
                        if self.value("version", cx).is_empty() {
                            if let Some(v) = list.first() {
                                self.set("version", v, cx)
                            }
                        }
                        self.versions = list
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            Message::Edit(id, result) if self.page == Page::Edit(id.clone()) => {
                self.loading = false;
                match result {
                    Ok(m) => self.set("motd", &m, cx),
                    Err(e) => self.error = Some(e),
                }
            }
            Message::Properties(id, result) if self.page == Page::Properties(id.clone()) => {
                self.loading = false;
                match result {
                    Ok(list) => {
                        self.properties = list
                            .into_iter()
                            .map(|entry| {
                                let input = Input::new(cx, "", entry.key.contains("password"));
                                input.update(cx, |i, cx| i.set(entry.value, cx));
                                (entry.key, input)
                            })
                            .collect()
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            Message::Complete(result, home) => {
                self.busy = false;
                self.download = None;
                match result {
                    Err(e) => self.error = Some(e),
                    Ok(()) if home => self.go(Page::Home, window, cx),
                    _ => {}
                }
            }
            _ => return,
        }
        cx.notify()
    }
    pub fn value(&self, key: &str, cx: &App) -> String {
        self.fields[key].read(cx).value().trim().to_owned()
    }
    fn set(&self, key: &str, value: &str, cx: &mut Context<Self>) {
        self.fields[key].update(cx, |i, cx| i.set(value, cx));
    }
    fn job(&self, task: impl std::future::Future<Output = Message> + Send + 'static) {
        let tx = self.tx.clone();
        self.runtime.spawn(async move {
            let _ = tx.send(task.await).await;
        });
    }
    fn run(
        &mut self,
        home: bool,
        task: impl std::future::Future<Output = Result<(), String>> + Send + 'static,
    ) {
        self.busy = true;
        let model = self.state.clone();
        let tx = self.tx.clone();
        self.job(async move {
            let result = task.await;
            let _ = tx.send(Message::Servers(list_servers(&model).await)).await;
            Message::Complete(result, home)
        });
    }
    fn versions(&mut self, core: &str, cx: &mut Context<Self>) {
        self.core = core.into();
        self.loading = true;
        self.versions.clear();
        self.set("version", "", cx);
        let key = self.core.clone();
        self.job(async move { Message::Versions(key.clone(), fetch_versions(key).await) });
    }
    fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.animate_page = false;
        if self.page != page {
            self.scroll.reset();
        }
        self.loading = false;
        self.error = None;
        self.properties.clear();
        let state = self.state.clone();
        match &page {
            Page::Create => {
                self.options = Default::default();
                let port = (25565..=65535u16)
                    .find(|p| !self.servers.iter().any(|s| s.port == *p))
                    .unwrap_or(25565);
                for (key, value) in [
                    ("name", ""),
                    ("port", &port.to_string()),
                    ("ram", &self.limits.max_mb.min(2048).to_string()),
                    ("jvm", ""),
                    ("motd", &self.options.motd),
                    ("distance", "10"),
                ] {
                    self.set(key, value, cx)
                }
                self.versions("Paper", cx);
            }
            Page::Edit(id) => {
                if let Some(s) = self.servers.iter().find(|s| &s.id == id) {
                    self.core = s.core.clone();
                    self.set("name", &s.name, cx);
                    self.set("port", &s.port.to_string(), cx);
                    self.set("ram", &s.ram_mb.to_string(), cx);
                    self.set("jvm", &s.jvm_args, cx);
                    self.set("motd", "", cx);
                    self.loading = true;
                    let id = id.clone();
                    self.job(async move {
                        Message::Edit(id.clone(), get_server_motd(&state, id).await)
                    });
                }
            }
            Page::Properties(id) => {
                self.set("filter", "", cx);
                self.loading = true;
                let id = id.clone();
                self.job(async move {
                    Message::Properties(id.clone(), get_server_properties(&state, id).await)
                });
            }
            Page::Console(id) => self.select_terminal(id, window, cx),
            _ => {}
        }
        self.page = page;
        cx.notify()
    }
    pub fn persist(&self) {
        let _ = self.save.try_send(self.settings.clone());
    }
    pub fn server_session_live(&self, id: &str) -> bool {
        self.state.is_running(id)
    }
    #[cfg(windows)]
    pub fn tray_running(&self, id: &str, fallback: bool) -> bool {
        self.state.running_status(id).unwrap_or(fallback)
    }
    pub fn click_action(
        &mut self,
        action: Action,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let transition =
            matches!(&action, Action::Go(next) if self.page.section() != next.section());
        self.act(action, window, cx);
        if transition && !self.busy {
            self.animate_page = !event.is_keyboard() && kit_ui::motion::system_enabled();
        }
    }
    fn begin_launch(&mut self, id: String, restart: bool) {
        let state = self.state.clone();
        let events = self.output.clone();
        self.launches.insert(
            id.clone(),
            if restart {
                LaunchPhase::Stopping
            } else {
                LaunchPhase::Starting
            },
        );
        self.runtime.spawn(async move {
            let result = if restart {
                restart_server(events.clone(), &state, id.clone()).await
            } else {
                start_server(events.clone(), &state, id.clone()).await
            };
            let _ = events.try_send(Output::LaunchFinished(id, result));
        });
    }
    pub fn act(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(&action, Action::Stop(id) if self.launches.get(id).is_some_and(|p| *p != LaunchPhase::Delayed))
        {
            return;
        }
        if matches!(&action, Action::Start(id) | Action::Restart(id)
            | Action::Remove(id) | Action::Go(Page::Edit(id) | Page::Delete(id))
            if self.launches.contains_key(id))
        {
            return;
        }
        if self.busy && !matches!(action, Action::Dismiss) {
            return;
        }
        self.error = None;
        let state = self.state.clone();
        match action {
            Action::Go(p) => self.go(p, window, cx),
            Action::Core(core) => self.versions(core, cx),
            Action::Version(v) => self.set("version", &v, cx),
            Action::Start(id) => self.begin_launch(id, false),
            Action::Restart(id) => self.begin_launch(id, true),
            Action::Stop(id) => self.run(false, async move { stop_server(&state, id).await }),
            Action::Folder(id) => {
                self.run(false, async move { open_server_folder(&state, id).await })
            }
            Action::Remove(id) => self.run(true, async move { delete_server(&state, id).await }),
            Action::Dismiss => {}
            Action::Toggle(key) => {
                match key {
                    "online" => self.options.online_mode ^= true,
                    "pvp" => self.options.pvp ^= true,
                    "language" => self.settings.language = self.tr("en", "ru").into(),
                    "light" | "kitty_trail" => {
                        if key == "light" {
                            self.settings.light ^= true;
                        } else {
                            self.settings.kitty_trail ^= true;
                        }
                        self.update_terminals(cx);
                    }
                    "auto" => self.settings.autostart_servers ^= true,
                    "tray" => self.settings.minimize_to_tray ^= true,
                    "kill" => self.settings.kill_server_processes_on_exit ^= true,
                    _ => {}
                }
                if self.page == Page::Settings {
                    self.persist()
                }
            }
            Action::Cycle(key) => {
                let (value, list) = if key == "mode" {
                    (
                        &mut self.options.gamemode,
                        ["survival", "creative", "adventure", "spectator"],
                    )
                } else {
                    (
                        &mut self.options.difficulty,
                        ["peaceful", "easy", "normal", "hard"],
                    )
                };
                *value = list[(list.iter().position(|v| v == value).unwrap_or(0) + 1) % list.len()]
                    .into();
            }
            Action::Submit => {
                if let Err(e) = self.submit(cx) {
                    self.error = Some(e)
                }
            }
        }
        cx.notify()
    }
    fn submit(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let state = self.state.clone();
        if let Page::Properties(id) = self.page.clone() {
            let entries = self
                .properties
                .iter()
                .map(|(key, input)| ServerPropertyEntry {
                    key: key.clone(),
                    value: input.read(cx).value().into(),
                })
                .collect();
            self.run(true, async move {
                save_server_properties(&state, id, entries).await
            });
            return Ok(());
        }
        let name = self.value("name", cx);
        let port = self
            .value("port", cx)
            .parse::<u16>()
            .ok()
            .filter(|p| *p > 0)
            .ok_or(self.tr("Порт должен быть от 1 до 65535", "Port must be 1 to 65535"))?;
        let ram_mb = self
            .value("ram", cx)
            .parse::<u32>()
            .map_err(|_| self.tr("Укажите объём памяти", "Enter memory in MB"))?;
        let jvm_args = self.value("jvm", cx);
        let motd = self.value("motd", cx);
        match self.page.clone() {
            Page::Edit(id) => self.run(true, async move {
                update_server_profile(
                    &state,
                    UpdateServerProfileConfig {
                        id,
                        name,
                        port,
                        ram_mb,
                        jvm_args,
                        motd: Some(motd),
                    },
                )
                .await
                .map(|_| ())
            }),
            Page::Create => {
                if self.servers.iter().any(|s| s.port == port) {
                    return Err(self
                        .tr("Порт уже используется", "Port is already in use")
                        .into());
                }
                let mut properties = self.options.clone();
                properties.motd = motd;
                properties.view_distance = self
                    .value("distance", cx)
                    .parse::<u8>()
                    .ok()
                    .filter(|v| (2..=32).contains(v))
                    .ok_or(self.tr(
                        "Дальность обзора от 2 до 32",
                        "View distance must be 2 to 32",
                    ))?;
                let events = self.output.clone();
                let version = self.value("version", cx);
                if version.is_empty()
                    || !version
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || "._+-".contains(ch))
                {
                    return Err(self
                        .tr("Укажите версию сервера", "Enter a server version")
                        .into());
                }
                let config = NewServerConfig {
                    name,
                    version,
                    core: self.core.to_lowercase(),
                    port,
                    ram_mb,
                    jvm_args,
                    properties,
                };
                self.run(true, async move {
                    create_server(events, &state, config).await.map(|_| ())
                });
            }
            _ => {}
        }
        Ok(())
    }
}
fn sort_servers(servers: &mut [ServerConfig], order: &[String]) {
    servers.sort_by_key(|s| {
        order
            .iter()
            .position(|id| id == &s.id)
            .unwrap_or(usize::MAX)
    });
}
