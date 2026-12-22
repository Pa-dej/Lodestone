use crate::{app, engine};
use app::{Action, Page};
use engine::*;
use kit_ui::{
    console,
    gpui::{
        px, size, AnyWindowHandle, AppContext, Application, Bounds, WindowBounds, WindowOptions,
    },
    input,
};
use std::borrow::Cow;
use std::time::Duration;

fn fixture() -> ServerConfig {
    ServerConfig {
        id: "demo".into(),
        name: "Сервер • Survival".into(),
        core: "vanilla".into(),
        version: "1.21.1".into(),
        port: 25568,
        ram_mb: 512,
        jvm_args: String::new(),
        path: engine::app_data_dir().unwrap().join("demo"),
        running: false,
        online_players: None,
        max_players: None,
    }
}

#[test]
fn icons_render_visible_pixels() {
    use kit_ui::gpui::AssetSource;
    for name in app::CORES.into_iter().chain([
        "lodestone",
        "database",
        "gear",
        "stop",
        "plus-large",
        "play",
        "terminal",
        "restart",
        "users",
        "trash",
        "folderopen",
        "edit",
    ]) {
        let bytes = crate::assets::Icons
            .load(&name.to_lowercase())
            .unwrap()
            .unwrap();
        let tree = resvg::usvg::Tree::from_data(&bytes, &Default::default()).unwrap();
        let mut bitmap = resvg::tiny_skia::Pixmap::new(28, 28).unwrap();
        let scale = 28. / tree.size().width();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(scale, scale),
            &mut bitmap.as_mut(),
        );
        assert!(
            bitmap.pixels().iter().any(|p| p.alpha() > 64),
            "{name} is transparent"
        );
        if name == "plus-large" {
            for side in [13, 16] {
                let mut image = resvg::tiny_skia::Pixmap::new(side, side).unwrap();
                let factor = side as f32 / tree.size().width();
                resvg::render(
                    &tree,
                    resvg::tiny_skia::Transform::from_scale(factor, factor),
                    &mut image.as_mut(),
                );
                for axis in [0, 1] {
                    let mut sum = 0.;
                    let mut mass = 0.;
                    for (index, pixel) in image.pixels().iter().enumerate() {
                        let coord = if axis == 0 {
                            index as u32 % side
                        } else {
                            index as u32 / side
                        };
                        sum += (coord as f32 + 0.5) * pixel.alpha() as f32;
                        mass += pixel.alpha() as f32;
                    }
                    assert!((sum / mass - side as f32 / 2.).abs() < 0.1);
                }
            }
        }
    }
}

#[test]
fn missing_settings_use_defaults() {
    let old: AppSettings =
        serde_json::from_str(r#"{"minimize_to_tray":true,"autostart_servers":false}"#).unwrap();
    assert!(old.minimize_to_tray);
    assert!(old.kitty_trail);
    assert_eq!(old.cursor_opacity(), 1.0);
    assert!(old.order.is_empty());
    assert_eq!(old.language, "ru");
}
#[test]
#[ignore = "requires a Windows graphics session"]
fn hidden_views() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let handle = runtime.handle().clone();
    use kit_ui::gpui::{AssetSource, SharedString};
    use std::sync::{Arc, Mutex};
    #[derive(Clone, Default)]
    struct ObservedIcons(Arc<Mutex<Vec<String>>>);
    impl AssetSource for ObservedIcons {
        fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
            self.0.lock().unwrap().push(path.into());
            crate::assets::Icons.load(path)
        }
        fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
            crate::assets::Icons.list(path)
        }
    }
    let icons = ObservedIcons::default();
    let result = Arc::new(Mutex::new(None::<String>));
    let output = result.clone();
    Application::new()
        .with_assets(icons.clone())
        .run(move |cx| {
            let mut fonts = kit_ui::INTER_FONTS.map(Cow::Borrowed).to_vec();
            fonts.extend(console::TERMINAL_FONTS.map(Cow::Borrowed));
            cx.text_system().add_fonts(fonts).unwrap();
            input::bind_keys(cx);
            let wnd = cx
                .open_window(
                    WindowOptions {
                        focus: false,
                        show: false,
                        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                            None,
                            size(px(1000. + crate::views::SIDEBAR_WIDTH), px(680.)),
                            cx,
                        ))),
                        ..Default::default()
                    },
                    move |w, cx| {
                        cx.new(|cx| app::Lodestone::new(Default::default(), handle, w, cx))
                    },
                )
                .unwrap();
            use kit_ui::gpui::{
                point, InputEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
                ScrollDelta, ScrollWheelEvent,
            };
            wnd.update(cx, |app, _, cx| {
                app.servers = (0..14)
                    .map(|i| ServerConfig {
                        id: i.to_string(),
                        ..fixture()
                    })
                    .collect();
                cx.notify();
            })
            .unwrap();
            #[cfg(windows)]
            crate::tray::test_menu(wnd, cx);
            let window = AnyWindowHandle::from(wnd);
            window.update(cx, |_, w, cx| w.draw(cx).clear()).unwrap();
            for icon in [
                "lodestone",
                "database",
                "gear",
                "vanilla",
                "play",
                "terminal",
                "folderopen",
                "edit",
                "trash",
            ] {
                assert!(
                    icons.0.lock().unwrap().iter().any(|key| key == icon),
                    "GPUI skipped {icon}"
                );
            }
            let bounds = wnd.read(cx).unwrap().scroll.handle.bounds();
            assert!(bounds.size.width > px(500.));
            let start = bounds.origin + point(px(80.), px(90.));
            let end = start + point(px(0.), px(252.));
            let send = |input, cx: &mut kit_ui::gpui::App| {
                window
                    .update(cx, |_, w, cx| {
                        w.dispatch_event(input, cx);
                        w.draw(cx).clear();
                    })
                    .unwrap()
            };
            let edit = bounds.origin + point(px(246.), px(36.));
            send(
                MouseDownEvent {
                    position: edit,
                    click_count: 1,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            send(
                MouseMoveEvent {
                    position: end,
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            send(
                MouseUpEvent {
                    position: end,
                    click_count: 1,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            assert_eq!(wnd.read(cx).unwrap().servers[0].id, "0");
            send(
                MouseDownEvent {
                    position: start,
                    click_count: 1,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            send(
                MouseMoveEvent {
                    position: end,
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            send(
                MouseUpEvent {
                    position: end,
                    click_count: 1,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            let app = wnd.read(cx).unwrap();
            assert_ne!(app.servers[0].id, "0");
            assert_eq!(app.settings.order[0], app.servers[0].id);
            assert!(app.scroll.max_offset() > px(0.));
            send(
                ScrollWheelEvent {
                    position: start,
                    delta: ScrollDelta::Lines(point(0., -3.)),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            std::thread::sleep(Duration::from_millis(35));
            window.update(cx, |_, w, cx| w.draw(cx).clear()).unwrap();
            assert!(wnd.read(cx).unwrap().scroll.handle.offset().y < px(0.));
            let id = "demo".to_string();
            wnd.update(cx, |app, w, cx| {
                app.servers = vec![fixture()];
                app.select_terminal("shell-first", w, cx);
                app.select_terminal("shell-second", w, cx);
            })
            .unwrap();
            std::thread::sleep(kit_ui::motion::STATE_CHANGE);
            window.update(cx, |_, w, cx| w.draw(cx).clear()).unwrap();
            window.update(cx, |_, w, cx| w.draw(cx).clear()).unwrap();
            let click_nav = |y, cx: &mut kit_ui::gpui::App| {
                let position = point(px(crate::views::SIDEBAR_WIDTH / 2.), px(y));
                send(
                    MouseDownEvent {
                        position,
                        click_count: 1,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                send(
                    MouseUpEvent {
                        position,
                        click_count: 1,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            };
            click_nav(630., cx);
            assert!(matches!(wnd.read(cx).unwrap().page, Page::Settings));
            click_nav(118., cx);
            assert!(matches!(wnd.read(cx).unwrap().page, Page::Home));
            click_nav(192., cx);
            assert!(
                matches!(&wnd.read(cx).unwrap().page, Page::Console(key) if key == "shell-second")
            );
            window.update(cx, |_, w, cx| w.draw(cx).clear()).unwrap();
            let bounds = wnd.read(cx).unwrap().tabs.bounds();
            let middle_click = |x, cx: &mut kit_ui::gpui::App| {
                let position = bounds.origin + point(px(x), px(16.));
                send(
                    MouseDownEvent {
                        button: MouseButton::Middle,
                        position,
                        click_count: 1,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                send(
                    MouseUpEvent {
                        button: MouseButton::Middle,
                        position,
                        click_count: 1,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            };
            middle_click(220., cx);
            assert!(!wnd.read(cx).unwrap().terminals.contains_key("shell-second"));
            assert_eq!(
                wnd.read(cx).unwrap().tabs.last.as_deref(),
                Some("shell-first")
            );
            middle_click(70., cx);
            assert!(wnd.read(cx).unwrap().tabs.last.is_none());
            wnd.update(cx, |app, w, cx| app.act(Action::Go(Page::Home), w, cx))
                .unwrap();
            for target in [
                Page::Settings,
                Page::Home,
                Page::Console(id.clone()),
                Page::Settings,
                Page::Console(id.clone()),
                Page::Home,
            ] {
                wnd.update(cx, |app, w, cx| {
                    app.servers = vec![fixture()];
                    app.click_action(
                        Action::Go(target),
                        &kit_ui::gpui::ClickEvent::Mouse(Default::default()),
                        w,
                        cx,
                    );
                    assert_eq!(app.animate_page, kit_ui::motion::system_enabled());
                })
                .unwrap();
                window.update(cx, |_, w, cx| w.draw(cx).clear()).unwrap();
            }
            assert!(icons
                .0
                .lock()
                .unwrap()
                .iter()
                .any(|name| name == "plus-large"));
            for page in [
                Page::Home,
                Page::Create,
                Page::Edit(id.clone()),
                Page::Console(id.clone()),
                Page::Settings,
                Page::Properties(id.clone()),
                Page::Delete(id.clone()),
            ] {
                wnd.update(cx, |app, w, cx| {
                    app.servers = vec![fixture()];
                    if page == Page::Create {
                        app.page = page;
                    } else {
                        app.act(Action::Go(page), w, cx)
                    }
                })
                .unwrap();
                AnyWindowHandle::from(wnd)
                    .update(cx, |_, w, cx| w.draw(cx).clear())
                    .unwrap();
            }
            #[cfg(windows)]
            {
                let cwd = engine::app_data_dir().unwrap();
                let text = (1..=80)
                    .map(|n| format!("LOG-{n:03}\r\n"))
                    .collect::<String>();
                std::fs::write(cwd.join("scroll.txt"), text).unwrap();
                let (process, control) = console::ProcessSession::launch(
                    cwd,
                    "findstr.exe".into(),
                    vec!["LOG".into(), "scroll.txt".into()],
                )
                .unwrap();
                let theme = wnd.read(cx).unwrap().theme();
                let terminal = cx
                    .open_window(
                        WindowOptions {
                            focus: false,
                            show: false,
                            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                None,
                                size(px(640.), px(320.)),
                                cx,
                            ))),
                            ..Default::default()
                        },
                        move |w, cx| cx.new(|cx| console::Console::attach(process, theme, w, cx)),
                    )
                    .unwrap();
                let timer = cx.background_executor().timer(Duration::from_millis(750));
                cx.spawn(async move |cx| {
                    timer.await;
                    cx.update(|cx| {
                        AnyWindowHandle::from(terminal)
                            .update(cx, |_, w, cx| w.draw(cx).clear())
                            .unwrap();
                        *output.lock().unwrap() = Some(control.screen());
                        cx.quit();
                    })
                    .unwrap();
                })
                .detach();
            }
            #[cfg(not(windows))]
            cx.quit();
        });
    #[cfg(windows)]
    {
        let screen = result
            .lock()
            .unwrap()
            .take()
            .expect("missing terminal output");
        assert!(screen.contains("LOG-080"), "{screen:?}");
        assert!(
            screen.lines().count() <= 13,
            "status bar did not shrink the 15-row grid: {screen:?}"
        );
    }
}

#[tokio::test]
#[ignore = "requires JDK 17+ on PATH"]
async fn java_lifecycle() {
    let model = AppState::default();
    let s = fixture();
    std::fs::create_dir_all(&s.path).unwrap();
    std::fs::write(
        s.path.join("Fixture.java"),
        r#"class Fixture {
 public static void main(String[] args) throws Exception {
 var input = new java.io.BufferedReader(new java.io.InputStreamReader(System.in));
 var ancestor=ProcessHandle.current().parent();
 // Oracle's javapath launcher can sit between cmd.exe and the JVM.
 for(int i=0;i<3 && ancestor.isPresent();++i) {
     var name=new java.io.File(ancestor.get().info().command().orElse("")).getName().toLowerCase();
     System.out.println("PARENT "+name);
     if(!name.equals("java.exe")) break;
     ancestor=ancestor.get().parent();
 }
 if(new java.io.File("early-exit").exists())return;
 Thread.sleep(400);
 System.out.println("[Server thread/INFO]: Done (0.400s)! For help, type help");
 System.out.println("READY");
 for(String s; (s=input.readLine())!=null;){
 if(s.equals("stop"))return;
 System.out.println("echo "+s);
 }
 }
}"#,
    )
    .unwrap();
    for (exe, args) in [
        ("javac", vec!["Fixture.java"]),
        ("jar", vec!["cfe", "server.jar", "Fixture", "Fixture.class"]),
    ] {
        let mut cmd = tokio::process::Command::new(exe);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        assert!(cmd
            .current_dir(&s.path)
            .args(args)
            .status()
            .await
            .unwrap()
            .success());
    }
    engine::save_servers_to_disk(&[s.clone()], Some(&model))
        .await
        .unwrap();
    let entries = vec![ServerPropertyEntry {
        key: "motd".into(),
        value: "Привет = hello".into(),
    }];
    save_server_properties(&model, s.id.clone(), entries)
        .await
        .unwrap();
    assert_eq!(
        get_server_properties(&model, s.id.clone()).await.unwrap()[0].value,
        "Привет = hello"
    );
    let (tx, rx) = async_channel::unbounded();
    let wait = |needle: &'static str| {
        let model = model.clone();
        let id = s.id.clone();
        async move {
            tokio::time::timeout(Duration::from_secs(12), async {
                loop {
                    let text = engine::screen_for_test(&model, &id)
                        .await
                        .expect("session exited");
                    if text.contains(needle) {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(30)).await;
                }
            })
            .await
            .unwrap()
        }
    };
    let startup = tokio::spawn({
        let tx = tx.clone();
        let model = model.clone();
        let id = s.id.clone();
        async move { start_server(tx, &model, id).await }
    });
    let _session = rx.recv().await.unwrap();
    assert!(matches!(&_session, Output::Terminal(id, _) if id==&s.id));
    assert!(!startup.is_finished());
    tokio::time::timeout(Duration::from_secs(12), startup)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    wait("READY").await;
    #[cfg(windows)]
    {
        let screen = engine::screen_for_test(&model, &s.id).await.unwrap();
        assert!(
            screen.contains("PARENT cmd.exe"),
            "Terminal output: {screen}"
        );
    }
    send_command(&model, s.id.clone(), "/list".into())
        .await
        .unwrap();
    wait("echo list").await;
    let restart = tokio::spawn({
        let tx = tx.clone();
        let model = model.clone();
        let id = s.id.clone();
        async move { restart_server(tx, &model, id).await }
    });
    assert!(matches!(rx.recv().await.unwrap(), Output::RestartStarting(id) if id==s.id));
    let _session = rx.recv().await.unwrap();
    assert!(matches!(&_session, Output::Terminal(id, _) if id==&s.id));
    assert!(!restart.is_finished());
    tokio::time::timeout(Duration::from_secs(12), restart)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    wait("READY").await;
    let marker = s.path.join("early-exit");
    std::fs::write(&marker, "").unwrap();
    let failure = tokio::time::timeout(
        Duration::from_secs(12),
        restart_server(tx.clone(), &model, s.id.clone()),
    )
    .await
    .unwrap();
    std::fs::remove_file(marker).unwrap();
    assert!(failure.unwrap_err().contains("exited before"));
    assert!(!model.is_running(&s.id));
    tokio::time::timeout(
        Duration::from_secs(12),
        start_server(tx, &model, s.id.clone()),
    )
    .await
    .unwrap()
    .unwrap();
    wait("READY").await;
    stop_server(&model, s.id.clone()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while list_servers(&model).await.unwrap()[0].running {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    delete_server(&model, s.id).await.unwrap();
    assert!(list_servers(&model).await.unwrap().is_empty());
}

#[tokio::test]
async fn profile_roundtrip() {
    let mut settings = AppSettings {
        language: "en".into(),
        order: vec!["demo".into()],
        light: true,
        ..Default::default()
    };
    settings.record_launch("demo");
    save_settings(settings.clone()).await.unwrap();
    settings.minimize_to_tray = true;
    settings.trail_opacity = 37;
    settings.kitty_trail = false;
    save_settings(settings).await.unwrap();
    let mut saved = preferences();
    assert!(saved.light && saved.minimize_to_tray);
    assert!(!saved.kitty_trail);
    assert_eq!(saved.cursor_opacity(), 0.);
    saved.kitty_trail = true;
    assert_eq!(saved.cursor_opacity(), 0.37);
    assert_eq!(saved.order, ["demo"]);
    assert_eq!(saved.recent_servers, ["demo"]);
    assert_eq!(saved.language, "en");
}
