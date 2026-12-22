#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod assets;
mod cards;
mod engine;
mod terminal;
#[cfg(windows)]
mod tray;
mod views;

use kit_ui::{console, gpui::*, input, Escape, TabNext, TabPrevious};
use std::borrow::Cow;

fn main() {
    let runtime = tokio::runtime::Runtime::new().expect("Tokio runtime");
    let handle = runtime.handle().clone();
    let state = engine::AppState::default();
    let shared = state.clone();
    Application::new()
        .with_assets(assets::Icons)
        .run(move |cx| {
            let mut fonts = kit_ui::INTER_FONTS.map(Cow::Borrowed).to_vec();
            fonts.extend(console::TERMINAL_FONTS.map(Cow::Borrowed));
            cx.text_system().add_fonts(fonts).expect("Bundled fonts");
            input::bind_keys(cx);
            cx.bind_keys([
                KeyBinding::new("tab", TabNext, None),
                KeyBinding::new("shift-tab", TabPrevious, None),
                KeyBinding::new("escape", Escape, None),
            ]);
            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1180.), px(780.)),
                    cx,
                ))),
                window_min_size: Some(size(px(840.), px(590.))),
                ..Default::default()
            };
            cx.open_window(options, move |window, cx| {
                window.set_window_title("Lodestone");
                #[cfg(windows)]
                tray::set_window_icon(window);
                cx.new(|cx| app::Lodestone::new(shared, handle, window, cx))
            })
            .expect("Lodestone window");
            cx.activate(true);
        });
    engine::kill_tracked_server_processes_if_needed(&state);
}
#[cfg(test)]
mod tests;
