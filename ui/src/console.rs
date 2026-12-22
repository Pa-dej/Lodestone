mod grid;
mod keys;
mod session;
pub use session::{ProcessControl, ProcessSession};
mod trail;

pub use grid::TERMINAL_FONTS;

use self::{
    grid::{Frame, GridGeometry, palette_color},
    keys::{Shortcut, button_code, key_bytes, mouse_bytes, shortcut},
    session::{Session, TerminalEvents},
};
use crate::{
    Escape, TabNext, TabPrevious,
    theme::Theme,
    widgets::{col, row},
};
use alacritty_terminal::{
    event::Event,
    grid::{Dimensions, Scroll},
    index::{Column, Point as TermPoint, Side},
    selection::{Selection, SelectionType},
    term::{TermMode, viewport_to_point},
    vte::ansi::Rgb,
};
use gpui::{
    AppContext, Bounds, ClipboardItem, Context, CursorStyle, ElementInputHandler,
    EntityInputHandler, FocusHandle, KeyDownEvent, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollWheelEvent, Task, UTF16Selection, Window,
    canvas, div, prelude::*, px, rgb,
};
use std::ops::Range;

pub const TAB_NAME: &str = if cfg!(windows) { "cmd.exe" } else { "shell" };

pub struct TitleChanged;
impl gpui::EventEmitter<TitleChanged> for Console {}

pub struct Console {
    pub title: gpui::SharedString,
    pub focus: FocusHandle,
    theme: Theme,
    trail: Option<trail::CursorTrail>,
    session: Option<Session>,
    cwd: Option<std::path::PathBuf>,
    geometry: Option<GridGeometry>,
    cursor: Option<Bounds<Pixels>>,
    event_task: Option<Task<()>>,
    blink_task: Option<Task<()>>,
    blink_off: bool,
    starting: bool,
    stopped: Option<String>,
    composition: String,
    selecting: bool,
    wheel_delta: f32,
}

impl Console {
    pub fn attach(
        process: ProcessSession,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ProcessSession {
            session,
            events,
            receiver,
        } = process;
        let mut console = Self::new(theme, window, cx);
        console.session = Some(session);
        console.event_task = Some(cx.spawn(async move |view, cx| {
            while let Ok(event) = receiver.recv().await {
                if matches!(event, Event::Wakeup) {
                    events.acknowledge_wakeup();
                }
                if !matches!(view.update(cx, |v, cx| v.handle_event(event, cx)), Ok(true)) {
                    break;
                }
            }
        }));
        console
    }

    pub fn in_directory(
        cwd: Option<std::path::PathBuf>,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self::new(theme, window, cx);
        view.cwd = cwd;
        view
    }

    pub fn new(theme: Theme, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle().tab_index(0);
        cx.on_focus_in(&focus, window, |terminal, _, cx| {
            terminal.report_focus(true);
            terminal.reset_blink(cx);
        })
        .detach();
        cx.on_focus_out(&focus, window, |terminal, _, _, cx| {
            terminal.clear_trail();
            terminal.report_focus(false);
            terminal.reset_blink(cx);
        })
        .detach();
        cx.observe_window_activation(window, |terminal, _, cx| {
            terminal.clear_trail();
            terminal.reset_blink(cx);
        })
        .detach();
        Self {
            title: TAB_NAME.into(),
            focus,
            theme,
            trail: None,
            session: None,
            cwd: None,
            geometry: None,
            cursor: None,
            event_task: None,
            blink_task: None,
            blink_off: false,
            starting: false,
            stopped: None,
            composition: String::new(),
            selecting: false,
            wheel_delta: 0.,
        }
    }

    pub fn set_appearance(&mut self, theme: Theme, opacity: f32, cx: &mut Context<Self>) {
        if self.theme != theme || self.trail.as_ref().map_or(0., |trail| trail.opacity) != opacity {
            if opacity == 0. {
                self.trail = None;
            } else {
                self.trail
                    .get_or_insert_with(|| trail::CursorTrail::new(opacity))
                    .opacity = opacity;
            }
            self.theme = theme;
            cx.notify();
        }
    }

    fn set_title(&mut self, title: &str, cx: &mut Context<Self>) {
        let title = title.trim();
        let title = if title.is_empty() || title.to_ascii_lowercase().ends_with(r"\cmd.exe") {
            TAB_NAME
        } else {
            title
        };
        if self.title.as_ref() != title {
            self.title = title.to_owned().into();
            cx.emit(TitleChanged);
        }
    }

    fn clear_trail(&mut self) {
        if let Some(trail) = &mut self.trail {
            trail.clear();
        }
    }

    fn reset_blink(&mut self, cx: &mut Context<Self>) {
        self.blink_task = None;
        self.blink_off = false;
        cx.notify();
    }

    fn schedule_blink(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if !enabled {
            self.blink_task = None;
            self.blink_off = false;
        } else if self.blink_task.is_none() {
            self.blink_task = Some(cx.spawn(async move |view, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(500))
                    .await;
                let _ = view.update(cx, |view, cx| {
                    view.blink_task = None;
                    view.blink_off = !view.blink_off;
                    cx.notify();
                });
            }));
        }
    }

    fn report_focus(&self, focused: bool) {
        if let Some(session) = &self.session
            && session.mode().contains(TermMode::FOCUS_IN_OUT)
        {
            session.send(if focused {
                &b"\x1b[I"[..]
            } else {
                &b"\x1b[O"[..]
            });
        }
    }

    fn layout(&mut self, geometry: GridGeometry, cx: &mut Context<Self>) {
        if self.geometry.is_some_and(|old| old.area != geometry.area) {
            self.clear_trail();
        }
        self.geometry = Some(geometry);
        if let Some(session) = &mut self.session {
            // The exit banner reduces the viewport even after the PTY has closed.
            session.resize(geometry.size);
        } else if self.stopped.is_none() && !self.starting {
            self.start(cx);
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let Some(geometry) = self.geometry else {
            return;
        };
        self.clear_trail();
        self.set_title(TAB_NAME, cx);
        self.starting = true;
        self.stopped = None;
        self.session = None;
        self.wheel_delta = 0.;
        let (events, receiver) = TerminalEvents::channel();
        let proxy = events.clone();
        let cwd = self.cwd.clone();
        let launch = cx.background_spawn(async move { Session::open(geometry.size, proxy, cwd) });
        self.event_task = Some(cx.spawn(async move |view, cx| {
            let result = launch.await;
            let installed = view.update(cx, |view, cx| {
                view.starting = false;
                match result {
                    Ok(mut session) => {
                        if let Some(geometry) = view.geometry {
                            session.resize(geometry.size);
                        }
                        view.session = Some(session);
                    }
                    Err(error) => {
                        view.stopped = Some(format!("Не удалось открыть терминал ({error})"));
                    }
                }
                cx.notify();
                view.session.is_some()
            });
            if !matches!(installed, Ok(true)) {
                return;
            }
            while let Ok(event) = receiver.recv().await {
                if matches!(event, Event::Wakeup) {
                    events.acknowledge_wakeup();
                }
                let keep_listening = view.update(cx, |view, cx| view.handle_event(event, cx));
                if !matches!(keep_listening, Ok(true)) {
                    break;
                }
            }
        }));
    }

    fn handle_event(&mut self, event: Event, cx: &mut Context<Self>) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        match event {
            Event::Wakeup => cx.notify(),
            Event::Title(title) => self.set_title(&title, cx),
            Event::ResetTitle => self.set_title(TAB_NAME, cx),
            Event::CursorBlinkingChange => self.reset_blink(cx),
            Event::PtyWrite(text) => session.send(text.into_bytes()),
            Event::ColorRequest(index, reply) => {
                let color = palette_color(index, session.terminal.lock().colors(), self.theme);
                let [_, r, g, b] = color.to_be_bytes();
                session.send(reply(Rgb { r, g, b }).into_bytes());
            }
            Event::TextAreaSizeRequest(reply) => {
                if let Some(geometry) = self.geometry {
                    session.send(reply(geometry.size).into_bytes());
                }
            }
            Event::ChildExit(status) => {
                self.stopped = Some(match status.code() {
                    Some(0) => "Сеанс завершён".into(),
                    Some(code) => format!("Сеанс завершён с кодом {code}"),
                    None => "Сеанс завершён".into(),
                });
                cx.notify();
            }
            Event::Exit => {
                self.stopped.get_or_insert_with(|| "Сеанс завершён".into());
                cx.notify();
                return false;
            }
            _ => {}
        }
        true
    }

    fn type_bytes(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if self.stopped.is_none()
            && !bytes.is_empty()
            && let Some(session) = &self.session
        {
            if !session.type_text(bytes) {
                self.stopped = Some("Соединение с терминалом завершено".into());
            }
            self.reset_blink(cx);
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(windows)]
        let normalized = {
            let mut key = event.keystroke.clone();
            keys::normalize_ctrl(&mut key);
            key
        };
        #[cfg(windows)]
        let key = &normalized;
        #[cfg(not(windows))]
        let key = &event.keystroke;
        let modifiers = key.modifiers;
        if let Some(session) = &self.session {
            let mode = session.mode();
            if let Some(action) = shortcut(key, mode) {
                match action {
                    Shortcut::Copy | Shortcut::CopyOrInterrupt => {
                        let selected = {
                            let mut term = session.terminal.lock();
                            let text = term.selection_to_string().filter(|text| !text.is_empty());
                            term.selection = None;
                            text
                        };
                        self.selecting = false;
                        if let Some(text) = selected {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            cx.notify();
                        } else if action == Shortcut::CopyOrInterrupt {
                            self.type_bytes(vec![0x03], cx);
                        }
                    }
                    Shortcut::Paste => {
                        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                            self.type_bytes(paste_text(&text, mode), cx);
                        }
                    }
                    Shortcut::SelectAll => {
                        let mut term = session.terminal.lock();
                        let mut selection = Selection::new(
                            SelectionType::Simple,
                            TermPoint::new(term.topmost_line(), Column(0)),
                            Side::Left,
                        );
                        selection.update(
                            TermPoint::new(term.bottommost_line(), term.last_column()),
                            Side::Right,
                        );
                        term.selection = Some(selection);
                        cx.notify();
                    }
                }
                cx.stop_propagation();
                return;
            }
            if modifiers.shift && !mode.contains(TermMode::ALT_SCREEN) {
                let scroll = match key.key.as_str() {
                    "pageup" => Some(Scroll::PageUp),
                    "pagedown" => Some(Scroll::PageDown),
                    _ => None,
                };
                if let Some(scroll) = scroll {
                    session.terminal.lock().scroll_display(scroll);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
            }
            if let Some(bytes) = key_bytes(key, mode) {
                self.type_bytes(bytes, cx);
                cx.stop_propagation();
            }
        }
        if self.stopped.is_some() && key.key == "enter" {
            self.start(cx);
            window.focus(&self.focus);
            cx.stop_propagation();
        }
    }

    fn report_mouse(
        &self,
        code: u8,
        position: Point<Pixels>,
        release: bool,
        modifiers: Modifiers,
    ) -> bool {
        let (Some(geometry), Some(session)) = (self.geometry, &self.session) else {
            return false;
        };
        let mode = session.mode();
        if self.stopped.is_some() || !mode.intersects(TermMode::MOUSE_MODE) || modifiers.shift {
            return false;
        }
        let (point, _) = geometry.hit(position);
        if let Some(bytes) = mouse_bytes(mode, code, point.column.0, point.line, release, modifiers)
        {
            session.send(bytes);
        }
        true
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        if button_code(event.button)
            .is_some_and(|code| self.report_mouse(code, event.position, false, event.modifiers))
            || event.button != MouseButton::Left
        {
            return;
        }
        let (Some(geometry), Some(session)) = (self.geometry, &self.session) else {
            return;
        };
        let (point, side) = geometry.hit(event.position);
        let mut term = session.terminal.lock();
        let point = viewport_to_point(term.grid().display_offset(), point);
        let kind = match event.click_count {
            1 => SelectionType::Simple,
            2 => SelectionType::Semantic,
            _ => SelectionType::Lines,
        };
        term.selection = Some(Selection::new(kind, point, side));
        self.selecting = true;
        cx.notify();
    }

    fn mouse_move(&self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let (Some(geometry), Some(session)) = (self.geometry, &self.session) else {
            return;
        };
        if self.selecting {
            let (point, side) = geometry.hit(event.position);
            let mut term = session.terminal.lock();
            let point = viewport_to_point(term.grid().display_offset(), point);
            if let Some(selection) = &mut term.selection {
                selection.update(point, side);
                cx.notify();
            }
        } else {
            let mode = session.mode();
            let button = event.pressed_button.and_then(button_code);
            if mode.contains(TermMode::MOUSE_MOTION)
                || (button.is_some() && mode.contains(TermMode::MOUSE_DRAG))
            {
                self.report_mouse(
                    32 + button.unwrap_or(3),
                    event.position,
                    false,
                    event.modifiers,
                );
            }
        }
    }

    fn mouse_up(&mut self, event: &MouseUpEvent) {
        if self.selecting && event.button == MouseButton::Left {
            self.selecting = false;
        } else if let Some(code) = button_code(event.button) {
            self.report_mouse(code, event.position, true, event.modifiers);
        }
    }

    fn scroll(&mut self, event: &ScrollWheelEvent, cx: &mut Context<Self>) {
        let Some(session) = &self.session else { return };
        let line_height = px(20.);
        self.wheel_delta += event.delta.pixel_delta(line_height).y / line_height;
        let lines = self.wheel_delta.trunc() as i32;
        self.wheel_delta -= lines as f32;
        if lines != 0 {
            let mode = session.mode();
            if self.stopped.is_none()
                && !event.modifiers.shift
                && mode.intersects(TermMode::MOUSE_MODE)
            {
                for _ in 0..lines.unsigned_abs().min(64) {
                    self.report_mouse(
                        if lines > 0 { 64 } else { 65 },
                        event.position,
                        false,
                        event.modifiers,
                    );
                }
            } else if self.stopped.is_none()
                && !event.modifiers.shift
                && mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL)
            {
                let arrow = if lines > 0 { b'\x41' } else { b'\x42' };
                session.send([0x1b, b'O', arrow].repeat(lines.unsigned_abs().min(64) as usize));
            } else {
                session.terminal.lock().scroll_display(Scroll::Delta(lines));
                cx.notify();
            }
        }
        cx.stop_propagation();
    }
}

fn paste_text(text: &str, mode: TermMode) -> Vec<u8> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let clean: String = text
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        .collect();
    if mode.contains(TermMode::BRACKETED_PASTE) {
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        clean.replace('\n', "\r").into_bytes()
    }
}

impl Render for Console {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let focus = self.focus.clone();
        let view = cx.entity();
        let paint_view = view.clone();
        let mut screen = div()
            .id("terminal-screen")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .track_focus(&focus)
            .tab_index(0)
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::on_key))
            .on_action(
                cx.listener(|terminal, _: &TabNext, _, cx| terminal.type_bytes(vec![b'\t'], cx)),
            )
            .on_action(cx.listener(|terminal, _: &TabPrevious, _, cx| {
                terminal.type_bytes(b"\x1b[Z".to_vec(), cx)
            }))
            .on_action(
                cx.listener(|terminal, _: &Escape, _, cx| terminal.type_bytes(vec![0x1b], cx)),
            )
            .on_scroll_wheel(cx.listener(|terminal, event, _, cx| terminal.scroll(event, cx)))
            .on_mouse_move(cx.listener(|terminal, event, _, cx| terminal.mouse_move(event, cx)))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let geometry = GridGeometry::new(bounds, window);
                        if bounds.is_empty() {
                            return (geometry, None);
                        }
                        let focused = focus.is_focused(window) && window.is_window_active();
                        let frame = view.update(cx, |view, cx| {
                            view.layout(geometry, cx);
                            let frame = view.session.as_ref().map(|session| {
                                Frame::read(
                                    session,
                                    geometry,
                                    theme,
                                    focused && view.stopped.is_none(),
                                    view.blink_off,
                                    view.trail.as_mut(),
                                )
                            });
                            view.schedule_blink(
                                frame.as_ref().is_some_and(|frame| frame.blinking),
                                cx,
                            );
                            view.cursor = frame.as_ref().and_then(Frame::cursor_bounds);
                            frame
                        });
                        (geometry, frame)
                    },
                    move |bounds, (geometry, frame), window, cx| {
                        let terminal = paint_view.read(cx);
                        let focus = terminal.focus.clone();
                        let composition = terminal.composition.clone();
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, paint_view),
                            cx,
                        );
                        if let Some(frame) = frame {
                            frame.paint(geometry, &composition, window, cx);
                        }
                    },
                )
                .size_full(),
            );
        for button in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
            screen = screen
                .on_mouse_down(button, cx.listener(Self::mouse_down))
                .on_mouse_up(
                    button,
                    cx.listener(|terminal, event, _, _| terminal.mouse_up(event)),
                )
                .on_mouse_up_out(
                    button,
                    cx.listener(|terminal, event, _, _| terminal.mouse_up(event)),
                );
        }
        col()
            .size_full()
            .gap_0()
            .when_some(self.stopped.clone(), |el, status| {
                el.child(
                    row()
                        .bg(rgb(theme.panel))
                        .p_2()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(theme.muted))
                                .child(status),
                        )
                        .child(
                            div()
                                .id("restart-terminal")
                                .tab_index(0)
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .cursor_pointer()
                                .text_size(px(12.))
                                .hover(|style| style.bg(rgb(theme.raised)))
                                .on_click(cx.listener(|terminal, _, window, cx| {
                                    terminal.start(cx);
                                    window.focus(&terminal.focus);
                                }))
                                .child("Новый сеанс"),
                        ),
                )
            })
            .child(screen)
    }
}

impl EntityInputHandler for Console {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.composition.is_empty()).then(|| 0..self.composition.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.composition.clear();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composition.clear();
        self.type_bytes(text.as_bytes().to_vec(), cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composition = text.into();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        fallback: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(self.cursor.unwrap_or(fallback))
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}
