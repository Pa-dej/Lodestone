use crate::app::{Action, LaunchPhase, Lodestone};
use kit_ui::{
    feedback::Feedback,
    gpui::{prelude::*, *},
    theme::{mix, Theme},
    widgets::{col, row},
};
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::{
        CombineRgn, CreateRoundRectRgn, DeleteObject, GetMonitorInfoW, MonitorFromPoint,
        SetWindowRgn, MONITORINFO, MONITOR_DEFAULTTONEAREST, RGN_OR,
    },
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON},
        WindowsAndMessaging::{
            GetCursorPos, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, WindowFromPoint,
            GWL_STYLE, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_SHOWWINDOW,
            WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_POPUP,
        },
    },
};

const PANEL: f32 = 212.;
const SUB: f32 = 166.;
const GAP: f32 = 8.;
const WIDTH: f32 = PANEL + GAP + SUB;
const ROW: f32 = 32.;
const PAD: f32 = 5.;
const LIST: f32 = PAD + ROW + 24.;
const RADIUS: f32 = 9.;
const LEAVE_DELAY: Duration = Duration::from_millis(160);

#[derive(Clone, Copy)]
struct Layout {
    x: i32,
    y: i32,
    scale: f32,
    height: f32,
    left: bool,
}

impl Layout {
    fn new(x: i32, y: i32, work: RECT, scale: f32, count: usize) -> Self {
        let height = LIST + ROW * count.max(1) as f32 + 9. + ROW + PAD;
        let width = (WIDTH * scale).round() as i32;
        let h = (height * scale).round() as i32;
        let left = work.right - x < ((SUB + GAP) * scale).ceil() as i32;
        let origin = if left {
            x - width
        } else {
            x - (PANEL * scale * 0.5).round() as i32
        };
        let top = if y - work.top >= h { y - h } else { y };
        Self {
            x: origin.clamp(work.left, (work.right - width).max(work.left)),
            y: top.clamp(work.top, (work.bottom - h).max(work.top)),
            scale,
            height,
            left,
        }
    }

    fn at_cursor(x: i32, y: i32, count: usize) -> Option<Self> {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut dx, mut dy) = (96, 96);
        unsafe {
            let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return None;
            }
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        }
        Some(Self::new(x, y, info.rcWork, dx as f32 / 96., count))
    }

    fn physical(self, n: f32) -> i32 {
        (n * self.scale).round() as i32
    }
    fn panel_x(self) -> f32 {
        if self.left {
            SUB + GAP
        } else {
            0.
        }
    }
    fn sub_x(self) -> f32 {
        if self.left {
            0.
        } else {
            PANEL + GAP
        }
    }

    // A single shaped window keeps the two menus in the same focus and mouse domain.
    fn shape(self, handle: isize, submenu: Option<(f32, f32)>) {
        let rect = |x, y, w, h| unsafe {
            let d = self.physical(RADIUS * 2.);
            CreateRoundRectRgn(
                self.physical(x),
                self.physical(y),
                self.physical(x + w) + 1,
                self.physical(y + h) + 1,
                d,
                d,
            )
        };
        unsafe {
            let region = rect(self.panel_x(), 0., PANEL, self.height);
            if region.is_null() {
                return;
            }
            if let Some((top, height)) = submenu {
                let extra = rect(self.sub_x(), top, SUB, height);
                if !extra.is_null() {
                    CombineRgn(region, region, extra, RGN_OR);
                    DeleteObject(extra);
                }
            }
            // Windows takes ownership only on success.
            if SetWindowRgn(handle as _, region, 1) == 0 {
                DeleteObject(region);
            }
        }
    }
}

struct Entry {
    id: String,
    name: String,
    core: String,
    live: bool,
    phase: Option<LaunchPhase>,
}
pub(super) struct Popup {
    main: WindowHandle<Lodestone>,
    owner: isize,
    layout: Layout,
    entries: Vec<Entry>,
    selected: Option<usize>,
    left_at: Option<Instant>,
    theme: Theme,
    ru: bool,
    busy: bool,
    _pointer_watch: Option<Task<()>>,
}

fn pressed() -> [bool; 3] {
    [VK_LBUTTON, VK_MBUTTON, VK_RBUTTON]
        .map(|button| unsafe { GetAsyncKeyState(button.into()) < 0 })
}

// The window region excludes the gap and all space around the submenu.
fn watch_pointer(w: &Window, cx: &Context<Popup>) -> Option<Task<()>> {
    if cfg!(test) {
        return None;
    }
    let hwnd = super::hwnd(w)?;
    let mut previous = pressed();
    Some(cx.spawn_in(w, async move |view, cx| loop {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(16))
            .await;
        let current = pressed();
        let down = current.iter().zip(previous).any(|(&now, was)| now && !was);
        previous = current;
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) } == 0 {
            continue;
        }
        if down && unsafe { WindowFromPoint(cursor) != hwnd as _ } {
            let _ = view.update_in(cx, |_, w, _| close(w));
            break;
        }
        if view
            .update_in(cx, |menu, w, cx| {
                let l = menu.layout;
                let x = (cursor.x - l.x) as f32 / l.scale;
                let y = (cursor.y - l.y) as f32 / l.scale;
                menu.track_hover(x, y, Instant::now(), w, cx);
            })
            .is_err()
        {
            break;
        }
    }))
}

fn close(window: &mut Window) {
    // GPUI queues shutdown, so hide both panels before the message loop stops.
    if let Some(hwnd) = super::hwnd(window) {
        unsafe {
            super::ShowWindow(hwnd as _, super::SW_HIDE);
        }
    }
    window.remove_window();
}

pub(super) fn dismiss(popup: WindowHandle<Popup>, cx: &mut App) {
    let _ = popup.update(cx, |_, w, _| close(w));
}

pub(super) fn open(
    main: WindowHandle<Lodestone>,
    owner: isize,
    x: i32,
    y: i32,
    cx: &mut App,
) -> Option<WindowHandle<Popup>> {
    let app = main.read(cx).ok()?;
    let entries: Vec<_> = app
        .settings
        .recent(&app.servers)
        .into_iter()
        .map(|s| Entry {
            id: s.id.clone(),
            name: s.name.clone(),
            core: s.core.to_ascii_lowercase(),
            live: app.tray_running(&s.id, s.running),
            phase: app.launches.get(&s.id).copied(),
        })
        .collect();
    let layout = Layout::at_cursor(x, y, entries.len())?;
    let (theme, ru, busy) = (app.theme(), app.settings.language == "ru", app.busy);
    let entity = main.entity(cx).ok()?;
    let options = WindowOptions {
        kind: WindowKind::PopUp,
        // WS_POPUP supplies the borderless frame. GPUI's custom titlebar adds resize insets.
        is_resizable: false,
        is_minimizable: false,
        is_movable: false,
        show: false,
        focus: false,
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(0.), px(0.)),
            size(px(WIDTH), px(layout.height)),
        ))),
        ..Default::default()
    };
    let popup = cx
        .open_window(options, move |w, cx| {
            cx.new(|cx| {
                let pointer_watch = watch_pointer(w, cx);
                cx.observe_in(&entity, w, |menu: &mut Popup, model, w, cx| {
                    let app = model.read(cx);
                    let mut changed = menu.busy != app.busy;
                    menu.busy = app.busy;
                    for entry in &mut menu.entries {
                        let live = app.tray_running(&entry.id, entry.live);
                        let phase = app.launches.get(&entry.id).copied();
                        changed |= live != entry.live || phase != entry.phase;
                        entry.phase = phase;
                        entry.live = live;
                    }
                    if changed {
                        menu.reshape(w);
                        cx.notify();
                    }
                })
                .detach();
                Popup {
                    main,
                    owner,
                    layout,
                    entries,
                    selected: None,
                    left_at: None,
                    theme,
                    ru,
                    busy,
                    _pointer_watch: pointer_watch,
                }
            })
        })
        .ok()?;
    let displayed = popup
        .update(cx, |_, w, _| {
            let Some(raw) = super::hwnd(w) else {
                return false;
            };
            unsafe {
                let hwnd = raw as _;
                SetWindowLongPtrW(
                    hwnd,
                    GWL_STYLE,
                    (WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS) as isize,
                );
                layout.shape(raw, None);
                if SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    layout.x,
                    layout.y,
                    layout.physical(WIDTH),
                    layout.physical(layout.height),
                    SWP_FRAMECHANGED
                        | if cfg!(test) {
                            SWP_NOACTIVATE
                        } else {
                            SWP_SHOWWINDOW
                        },
                ) == 0
                {
                    return false;
                }
                if !cfg!(test) {
                    SetForegroundWindow(hwnd);
                }
            }
            true
        })
        .unwrap_or(false);
    if !displayed {
        dismiss(popup, cx);
        return None;
    }
    Some(popup)
}

impl Popup {
    fn tr(&self, ru: &'static str, en: &'static str) -> &'static str {
        if self.ru {
            ru
        } else {
            en
        }
    }
    fn submenu(&self) -> Option<(f32, f32)> {
        let i = self.selected?;
        let h = PAD * 2.
            + ROW
                * if self.entries[i].phase == Some(LaunchPhase::Delayed)
                    || (self.entries[i].live && self.entries[i].phase.is_none())
                {
                    2.
                } else {
                    1.
                };
        Some(((LIST + ROW * i as f32 - PAD).min(self.layout.height - h), h))
    }
    fn reshape(&self, w: &Window) {
        if let Some(raw) = super::hwnd(w) {
            self.layout.shape(raw, self.submenu());
        }
    }
    fn select(&mut self, index: Option<usize>, w: &mut Window, cx: &mut Context<Self>) {
        self.left_at = None;
        if self.selected != index {
            self.selected = index;
            self.reshape(w);
            cx.notify();
        }
    }
    fn track_hover(
        &mut self,
        x: f32,
        y: f32,
        now: Instant,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(i), Some((top, height))) = (self.selected, self.submenu()) else {
            return;
        };
        let row_y = LIST + i as f32 * ROW;
        let on_row = (0.0..PANEL).contains(&(x - self.layout.panel_x()))
            && (row_y..row_y + ROW).contains(&y);
        let on_menu =
            (0.0..SUB).contains(&(x - self.layout.sub_x())) && (top..top + height).contains(&y);
        if on_row || on_menu {
            self.left_at = None;
        } else if now.duration_since(*self.left_at.get_or_insert(now)) >= LEAVE_DELAY {
            self.select(None, w, cx);
        }
    }
    fn panel(&self, x: f32, width: f32, height: f32) -> Div {
        col()
            .absolute()
            .left(px(x))
            .w(px(width))
            .h(px(height))
            .gap_0()
            .p(px(PAD - 1.))
            .rounded(px(RADIUS))
            .bg(rgb(self.theme.panel))
            .border_1()
            .border_color(rgb(self.theme.border))
    }
    fn item(
        &self,
        id: impl Into<ElementId>,
        icon: &'static str,
        label: &'static str,
        tint: u32,
    ) -> Feedback {
        let t = self.theme;
        Feedback::new(
            id,
            row()
                .w_full()
                .h(px(ROW))
                .flex_shrink_0()
                .rounded(px(7.))
                .px(px(8.))
                .gap(px(8.))
                .whitespace_nowrap()
                .text_color(rgb(t.ink))
                .child(
                    svg()
                        .path(icon)
                        .size(px(17.))
                        .flex_shrink_0()
                        .text_color(rgb(tint)),
                )
                .child(label),
            true,
        )
        .fill(
            rgb(t.panel),
            rgb(mix(t.panel, tint, 0.13)),
            rgb(mix(t.panel, tint, 0.21)),
        )
        .hover_ink(rgb(tint))
        .press_effect()
        .cursor_pointer()
    }
    fn command(
        &self,
        icon: &'static str,
        label: &'static str,
        action: Action,
        cx: &Context<Self>,
    ) -> Feedback {
        let tint = if icon == "stop" {
            self.theme.tone(kit_ui::theme::Tone::Danger).0
        } else {
            self.theme.accent
        };
        let item = self.item(icon, icon, label, tint);
        if self.busy {
            return item.disabled().cursor_not_allowed();
        }
        item.on_click(cx.listener(move |menu, _, _, cx| {
            let _ = menu
                .main
                .update(cx, |app, main, cx| app.act(action.clone(), main, cx));
        }))
    }
}

impl Render for Popup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let l = self.layout;
        let mut panel = self
            .panel(l.panel_x(), PANEL, l.height)
            .child(
                self.item(
                    "show",
                    "lodestone",
                    self.tr("Открыть Lodestone", "Open Lodestone"),
                    t.accent,
                )
                .on_click(cx.listener(|m, _, _, _| {
                    super::restore(m.owner);
                })),
            )
            .child(
                row()
                    .h(px(LIST - PAD - ROW))
                    .px(px(10.))
                    .text_color(rgb(t.muted))
                    .text_size(px(12.))
                    .child(self.tr("Недавние серверы", "Recent servers")),
            );
        if self.entries.is_empty() {
            panel = panel.child(
                row()
                    .px(px(10.))
                    .h(px(ROW))
                    .text_color(rgb(t.muted))
                    .child(self.tr("Запусков пока нет", "No launches yet")),
            );
        }
        for (i, entry) in self.entries.iter().enumerate() {
            let selected = self.selected == Some(i);
            let base = if selected { t.accent_soft } else { t.panel };
            let icon = svg()
                .path(entry.core.clone())
                .size(px(18.))
                .flex_shrink_0()
                .text_color(rgb(crate::cards::core_color(&entry.core)));
            panel = panel.child(
                Feedback::new(
                    ("recent", i),
                    row()
                        .rounded(px(7.))
                        .w_full()
                        .h(px(ROW))
                        .px(px(8.))
                        .gap(px(7.))
                        .flex_shrink_0()
                        .child(icon)
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .child(entry.name.clone()),
                        )
                        .when(entry.phase.is_some(), |el| {
                            el.child(
                                row()
                                    .text_color(t.color(kit_ui::theme::Tone::Warning))
                                    .child(crate::cards::launch_icon(14.)),
                            )
                        })
                        .when(entry.phase.is_none(), |el| {
                            el.child(div().size(px(6.)).rounded_full().bg(rgb(if entry.live {
                                t.accent
                            } else {
                                t.edge
                            })))
                        }),
                    true,
                )
                .fill(rgb(base), rgb(t.accent_soft), rgb(t.raised))
                .press_effect()
                .cursor_pointer()
                .on_mouse_move(cx.listener(move |m, _, w, cx| m.select(Some(i), w, cx)))
                .on_click(cx.listener(move |m, _, w, cx| m.select(Some(i), w, cx))),
            );
        }
        panel = panel
            .child(div().h(px(1.)).my(px(4.)).bg(rgb(t.border)))
            .child(
                self.item(
                    "quit",
                    "stop",
                    self.tr("Выйти", "Quit"),
                    t.tone(kit_ui::theme::Tone::Danger).0,
                )
                .on_click(|_, w, cx| {
                    close(w);
                    cx.quit();
                }),
            );
        let mut root = div()
            .relative()
            .size_full()
            .font_family("Inter Kit UI")
            .text_size(px(14.))
            .text_color(rgb(t.ink))
            .child(panel);
        if let (Some(i), Some((top, height))) = (self.selected, self.submenu()) {
            let entry = &self.entries[i];
            let id = entry.id.clone();
            let sub = self.panel(l.sub_x(), SUB, height).top(px(top));
            let sub = if let Some(phase) = entry.phase {
                sub.child(
                    row()
                        .h(px(ROW))
                        .px(px(8.))
                        .gap(px(8.))
                        .text_color(t.color(kit_ui::theme::Tone::Warning))
                        .child(crate::cards::launch_icon(15.))
                        .child(phase.label(self.ru)),
                )
                .when(phase == LaunchPhase::Delayed, |el| {
                    el.child(self.command(
                        "stop",
                        self.tr("Остановить", "Stop"),
                        Action::Stop(id),
                        cx,
                    ))
                })
            } else if entry.live {
                sub.child(self.command(
                    "stop",
                    self.tr("Остановить", "Stop"),
                    Action::Stop(id.clone()),
                    cx,
                ))
                .child(self.command(
                    "restart",
                    self.tr("Перезапустить", "Restart"),
                    Action::Restart(id),
                    cx,
                ))
            } else {
                sub.child(self.command(
                    "play",
                    self.tr("Запустить", "Start"),
                    Action::Start(id),
                    cx,
                ))
            };
            root = root.child(sub);
        }
        root
    }
}

#[cfg(test)]
pub(crate) fn test_menu(main: WindowHandle<Lodestone>, cx: &mut App) {
    main.update(cx, |app, _, _| {
        for key in ["0", "1", "2", "3", "4", "5", "deleted", "2"] {
            app.settings.record_launch(key);
        }
    })
    .unwrap();
    let handle = open(main, 0, 50, 50, cx).unwrap();
    let popup = handle.read(cx).unwrap();
    assert_eq!(
        popup
            .entries
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        ["2", "5", "4", "3", "1"]
    );
    let l = popup.layout;
    handle
        .update(cx, |_, w, _| {
            let mut rect = RECT::default();
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(
                    super::hwnd(w).unwrap() as _,
                    &mut rect,
                );
            }
            assert_eq!(rect.right, l.physical(WIDTH));
            assert_eq!(rect.bottom, l.physical(l.height));
        })
        .unwrap();
    let move_to = |x, y, cx: &mut App| {
        AnyWindowHandle::from(handle)
            .update(cx, |_, w, cx| {
                w.dispatch_event(
                    MouseMoveEvent {
                        position: point(px(x), px(y)),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                w.draw(cx).clear();
            })
            .unwrap();
    };
    move_to(l.panel_x() + 80., LIST + ROW * 2.5, cx);
    assert_eq!(handle.read(cx).unwrap().selected, Some(2));
    handle
        .update(cx, |_, w, _| {
            use windows_sys::Win32::Graphics::Gdi::{CreateRectRgn, GetWindowRgn, PtInRegion};
            let gap = if l.left { SUB } else { PANEL } + GAP / 2.;
            let y = l.physical(LIST + ROW * 2.5);
            unsafe {
                let region = CreateRectRgn(0, 0, 0, 0);
                let status = GetWindowRgn(super::hwnd(w).unwrap() as _, region);
                let hits = [l.panel_x() + 40., gap, l.sub_x() + 40.]
                    .map(|x| PtInRegion(region, l.physical(x), y) != 0);
                DeleteObject(region);
                assert_ne!(status, 0);
                assert_eq!(hits, [true, false, true]);
            }
        })
        .unwrap();
    move_to(l.sub_x() + 40., LIST + ROW * 2.5, cx);
    assert_eq!(handle.read(cx).unwrap().selected, Some(2));
    handle
        .update(cx, |p, _, cx| {
            p.entries[2].live = true;
            assert_eq!(p.submenu().unwrap().1, 2. * ROW + 2. * PAD);
            cx.notify();
        })
        .unwrap();
    move_to(l.sub_x() + 40., LIST + ROW * 3.5, cx);
    assert_eq!(handle.read(cx).unwrap().selected, Some(2));
    handle
        .update(cx, |menu, w, cx| {
            let now = Instant::now();
            let gap = if l.left { SUB } else { PANEL } + GAP / 2.;
            let y = LIST + ROW * 2.5;
            menu.track_hover(gap, y, now, w, cx);
            menu.track_hover(l.sub_x() + 40., y + ROW, now + LEAVE_DELAY / 2, w, cx);
            menu.track_hover(l.sub_x() + 40., y + ROW, now + LEAVE_DELAY, w, cx);
            assert_eq!(menu.selected, Some(2));
            menu.track_hover(-10., -10., now + LEAVE_DELAY, w, cx);
            assert_eq!(menu.selected, Some(2));
            menu.track_hover(-10., -10., now + LEAVE_DELAY * 2, w, cx);
            assert!(menu.submenu().is_none());
        })
        .unwrap();
    move_to(l.panel_x() + 70., 20., cx);
    assert!(handle.read(cx).unwrap().selected.is_none());
    move_to(l.panel_x() + 80., LIST + ROW * 2.5, cx);
    let position = point(px(l.sub_x() + 40.), px(LIST + ROW * 3.5));
    for event in [
        MouseDownEvent {
            position,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
        MouseUpEvent {
            position,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
    ] {
        AnyWindowHandle::from(handle)
            .update(cx, |_, w, cx| {
                w.dispatch_event(event, cx);
            })
            .unwrap();
    }
    assert_eq!(handle.read(cx).unwrap().selected, Some(2));
    assert!(!main.read(cx).unwrap().busy);
    assert_eq!(
        main.read(cx).unwrap().launches.get("4"),
        Some(&LaunchPhase::Stopping)
    );
    assert_eq!(
        handle.read(cx).unwrap().entries[2].phase,
        Some(LaunchPhase::Stopping)
    );
    main.update(cx, |app, w, cx| {
        app.launches.insert("4".into(), LaunchPhase::Restarting);
        app.act(Action::Restart("4".into()), w, cx);
        app.act(Action::Stop("4".into()), w, cx);
        assert!(!app.busy);
        assert_eq!(app.launches["4"], LaunchPhase::Restarting);
        cx.notify();
    })
    .unwrap();
    assert_eq!(
        handle.read(cx).unwrap().entries[2].phase,
        Some(LaunchPhase::Restarting)
    );
    assert_eq!(
        handle.read(cx).unwrap().submenu().unwrap().1,
        ROW + 2. * PAD
    );
    for phase in [LaunchPhase::Starting, LaunchPhase::Delayed] {
        main.update(cx, |app, w, cx| {
            app.launches.insert("4".into(), phase);
            app.act(Action::Start("4".into()), w, cx);
            assert_eq!(app.launches["4"], phase);
            cx.notify();
        })
        .unwrap();
        let menu = handle.read(cx).unwrap();
        assert_eq!(menu.entries[2].phase, Some(phase));
        assert_eq!(
            menu.submenu().unwrap().1,
            ROW * if phase == LaunchPhase::Delayed {
                2.
            } else {
                1.
            } + 2. * PAD
        );
        for window in [AnyWindowHandle::from(main), AnyWindowHandle::from(handle)] {
            window.update(cx, |_, w, cx| w.draw(cx).clear()).unwrap();
        }
    }
    dismiss(handle, cx);
    assert!(handle.read(cx).is_err());
    main.update(cx, |app, _, _| {
        app.launches.clear();
        app.settings.recent_servers.clear();
    })
    .unwrap();
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn menu_fits_negative_monitor_at_high_dpi() {
    let work = RECT {
        left: -1920,
        right: 0,
        top: -200,
        bottom: 840,
    };
    for (x, y, left) in [(-1900, -200, false), (-270, 880, false), (-5, 880, true)] {
        let l = Layout::new(x, y, work, 1.5, 5);
        assert_eq!(l.left, left);
        assert!(l.x >= work.left && l.y >= work.top);
        assert!(l.x + l.physical(WIDTH) <= work.right);
        assert_eq!(
            (l.panel_x() - l.sub_x()).abs(),
            GAP + if left { SUB } else { PANEL }
        );
        assert!(l.y + l.physical(l.height) <= work.bottom);
    }
}
