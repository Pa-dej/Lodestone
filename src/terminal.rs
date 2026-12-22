use crate::app::{Lodestone, Page};
use kit_ui::{
    console::{Console, ProcessSession, TitleChanged},
    feedback::Feedback,
    gpui::{prelude::*, *},
    motion::{self, SmoothScroll, Tween, STATE_CHANGE},
    theme::{mix, Theme},
    widgets::*,
};

use std::{cell::Cell, rc::Rc, time::Instant};

const TAB_SIZE: f32 = 32.;
const TAB_GAP: f32 = 4.;
const MAX_TAB_WIDTH: f32 = 148.;

struct Slot {
    key: String,
    progress: Tween<f32>,
    closing: Option<(bool, SharedString)>,
}
pub struct Tabs {
    slots: Vec<Slot>,
    pub last: Option<String>,
    scroll: SmoothScroll,
    viewport: Rc<Cell<Pixels>>,
    reveal: bool,
    hovered: Option<String>,
    motion: bool,
}
impl Default for Tabs {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            last: None,
            scroll: SmoothScroll::new(Axis::Horizontal),
            viewport: Rc::default(),
            reveal: false,
            hovered: None,
            motion: motion::system_enabled(),
        }
    }
}
fn tab_width(available: f32, count: f32) -> f32 {
    ((available + TAB_GAP) / count.max(1.) - TAB_GAP).clamp(TAB_SIZE, MAX_TAB_WIDTH)
}
impl Tabs {
    #[cfg(test)]
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.scroll.handle.bounds()
    }
    fn open(&mut self, key: &str) {
        let now = Instant::now();
        if let Some(slot) = self.slots.iter_mut().find(|s| s.key == key) {
            if slot.closing.take().is_some() {
                slot.progress.retarget(1., self.motion, STATE_CHANGE, now);
            }
            return;
        }
        let mut progress = Tween::new(0., now);
        progress.retarget(1., self.motion, STATE_CHANGE, now);
        self.slots.push(Slot {
            key: key.into(),
            progress,
            closing: None,
        });
    }
    fn live(&self) -> impl Iterator<Item = &String> {
        self.slots
            .iter()
            .filter(|s| s.closing.is_none())
            .map(|s| &s.key)
    }
    pub fn retain(&mut self, terminals: &std::collections::HashMap<String, Entity<Console>>) {
        self.slots
            .retain(|s| s.closing.is_some() || terminals.contains_key(&s.key));
        if self
            .last
            .as_ref()
            .is_some_and(|key| !terminals.contains_key(key))
        {
            let next = self.live().next().cloned();
            self.last = next;
        }
    }
    fn close(&mut self, key: &str, title: SharedString) -> Option<String> {
        let index = self
            .slots
            .iter()
            .position(|slot| slot.key == key && slot.closing.is_none())?;
        let active = self.last.as_deref() == Some(key);
        let slot = &mut self.slots[index];
        slot.closing = Some((active, title));
        slot.progress
            .retarget(0., self.motion, STATE_CHANGE, Instant::now());
        self.hovered = None;
        if !active {
            return None;
        }
        self.last = self.slots[index + 1..]
            .iter()
            .chain(self.slots[..index].iter().rev())
            .find(|s| s.closing.is_none())
            .map(|s| s.key.clone());
        self.reveal = true;
        self.last.clone()
    }
    pub fn advance(&mut self, window: &Window) {
        let now = Instant::now();
        self.slots
            .retain(|s| s.closing.is_none() || s.progress.sample(now).1);
        let animating = self.slots.iter().any(|s| s.progress.sample(now).1);
        if animating {
            window.request_animation_frame();
        }
        self.scroll.advance(self.motion, window);
        if self.reveal && self.viewport.get() > px(0.) {
            let (width, slots) = self.layout(now);
            let extent = slots.last().map_or(0., |(_, end)| *end);
            if let Some((i, _)) = self
                .slots
                .iter()
                .enumerate()
                .find(|(_, s)| Some(&s.key) == self.last.as_ref())
            {
                let (start, end) = slots[i];
                self.scroll.reveal(
                    px(start),
                    px(end.min(start + width)),
                    self.viewport.get(),
                    px(extent),
                );
            }
            self.reveal = animating;
        }
    }
    // Keep closing slots in place until their width and the adjacent gap reach zero.
    fn layout(&self, now: Instant) -> (f32, Vec<(f32, f32)>) {
        let viewport = f32::from(self.viewport.get());
        let weights: Vec<_> = self
            .slots
            .iter()
            .map(|s| s.progress.sample(now).0)
            .collect();
        let width = tab_width(
            if viewport > 0. { viewport } else { 460. },
            weights.iter().sum(),
        );
        let mut following = 0f32;
        let mut lengths = Vec::with_capacity(weights.len());
        for &weight in weights.iter().rev() {
            lengths.push(width * weight + TAB_GAP * weight.min(following));
            following = following.max(weight);
        }
        let mut x = 0.;
        let slots = lengths
            .into_iter()
            .rev()
            .map(|length| {
                let start = x;
                x += length;
                (start, x)
            })
            .collect();
        (width, slots)
    }
}
impl Lodestone {
    fn register_terminal(&mut self, id: String, console: Entity<Console>, cx: &mut Context<Self>) {
        cx.subscribe(&console, |_, _, _: &TitleChanged, cx| cx.notify())
            .detach();
        let t = self.theme();
        console.update(cx, |term, cx| {
            term.set_appearance(t, self.settings.cursor_opacity(), cx)
        });
        self.terminals.insert(id, console);
    }
    pub fn attach_terminal(
        &mut self,
        id: String,
        process: ProcessSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = self.theme();
        let console = cx.new(|cx| Console::attach(process, theme, window, cx));
        self.register_terminal(id.clone(), console, cx);
        self.tabs.open(&id);
        if let Page::Console(active) = &self.page {
            if active.is_empty() || active == &id {
                self.select_terminal(&id, window, cx)
            }
        }
        cx.notify();
    }
    pub fn select_terminal(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(&self.page, Page::Console(current) if current != id) {
            self.animate_page = false;
        }
        if id.is_empty() {
            return;
        }
        if !self.terminals.contains_key(id) {
            let theme = self.theme();
            let cwd = self
                .servers
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.path.clone());
            let console = cx.new(|cx| Console::in_directory(cwd, theme, window, cx));
            self.register_terminal(id.into(), console, cx);
        }
        self.tabs.open(id);
        self.tabs.last = Some(id.into());
        self.tabs.reveal = true;
        window.focus(&self.terminals[id].read(cx).focus);
        self.page = Page::Console(id.into());
        cx.notify();
    }
    fn close_terminal(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(console) = self.terminals.get(id) else {
            return;
        };
        let title = self.tab_title(id, console, cx);
        let active = self.tabs.last.as_deref() == Some(id);
        let next = self.tabs.close(id, title);
        // A live server must keep its PTY even when its tab is hidden.
        if id.starts_with("shell-") || !self.server_session_live(id) {
            self.terminals.remove(id);
        }
        if active {
            if let Some(next) = next {
                self.select_terminal(&next, w, cx)
            } else {
                self.page = Page::Console(String::new());
            }
        }
        cx.notify();
    }
    fn tab_title(&self, key: &str, console: &Entity<Console>, cx: &App) -> SharedString {
        self.servers
            .iter()
            .find(|s| s.id == key)
            .map(|s| SharedString::from(s.name.clone()))
            .unwrap_or_else(|| console.read(cx).title.clone())
    }
    fn tab_keys(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = self.tabs.last.clone() else {
            return;
        };
        let focus = w.focused(cx);
        match event.keystroke.key.as_str() {
            "delete" => self.close_terminal(&active, w, cx),
            "left" | "right" => {
                let keys: Vec<_> = self.tabs.live().cloned().collect();
                let Some(i) = keys.iter().position(|k| k == &active) else {
                    return;
                };
                let step = if event.keystroke.key == "left" {
                    keys.len() - 1
                } else {
                    1
                };
                self.select_terminal(&keys[(i + step) % keys.len()], w, cx);
                if let Some(focus) = focus {
                    w.focus(&focus);
                }
            }
            "enter" => self.select_terminal(&active, w, cx),
            _ => return,
        }
        cx.stop_propagation();
    }
    pub fn update_terminals(&self, cx: &mut Context<Self>) {
        let theme = self.theme();
        for terminal in self.terminals.values() {
            terminal.update(cx, |v, cx| {
                v.set_appearance(theme, self.settings.cursor_opacity(), cx)
            });
        }
        cx.notify()
    }
    pub fn console_view(&self, id: &str, theme: Theme, cx: &Context<Self>) -> Div {
        let now = Instant::now();
        let (width, slots) = self.tabs.layout(now);
        let compact = width < 68.;
        let viewport = self.tabs.viewport.clone();
        let left = -f32::from(self.tabs.scroll.handle.offset().x);
        let right = left + f32::from(viewport.get()).max(width);
        let mut list = row()
            .id("console-tabs")
            .relative()
            .gap_0()
            .min_w_0()
            .flex_1()
            .h(px(TAB_SIZE))
            .overflow_x_scroll()
            .track_scroll(&self.tabs.scroll.handle)
            .on_scroll_wheel(cx.listener(|app, event: &ScrollWheelEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(TAB_SIZE));
                let distance = if delta.x != px(0.) { delta.x } else { delta.y };
                if app.tabs.scroll.max_offset() > px(0.) && distance != px(0.) {
                    app.tabs.reveal = false;
                    let duration =
                        (app.tabs.motion && !event.delta.precise()).then_some(motion::SCROLL);
                    if app.tabs.scroll.move_by(distance, duration) {
                        cx.notify();
                    }
                    cx.stop_propagation();
                }
            }));
        let extent = slots.last().map_or(0., |(_, end)| *end);
        let spacer = |length| div().w(px(length)).flex_shrink_0();
        let mut placed = 0.;
        for (slot, (start, end)) in self.tabs.slots.iter().zip(slots) {
            if end < left - width || start > right + width {
                continue;
            }
            if start > placed {
                list = list.child(spacer(start - placed));
            }
            placed = end;
            let progress = slot.progress.sample(now).0;
            let key = &slot.key;
            let active = key == id;
            let slot_box = div()
                .w(px(end - start))
                .h(px(TAB_SIZE))
                .flex_shrink_0()
                .overflow_hidden()
                .opacity(progress.sqrt());
            if let Some((was_active, title)) = &slot.closing {
                let bg = rgb(if *was_active {
                    theme.accent_soft
                } else {
                    theme.panel
                });
                let ghost = tab_surface(theme, px(width), *was_active)
                    .bg(bg)
                    .when(compact, |el| el.justify_center().child(close_mark()))
                    .when(!compact, |el| {
                        el.pr_1()
                            .child(
                                row()
                                    .w(px(25.))
                                    .h_full()
                                    .justify_center()
                                    .text_color(rgb(theme.muted))
                                    .child(close_mark()),
                            )
                            .child(terminal_icon())
                            .child(fading_title(title.clone(), bg))
                    });
                list = list.child(slot_box.child(ghost));
                continue;
            }
            let Some(console) = self.terminals.get(key) else {
                continue;
            };
            let entity = console.entity_id();
            let (target, close_id, middle_id, hover_id) =
                (key.clone(), key.clone(), key.clone(), key.clone());
            let show_close = !compact || self.tabs.hovered.as_ref() == Some(key);
            let close = row()
                .id(("close-console", entity))
                .w(px(if compact { 20. } else { 25. }))
                .h_full()
                .flex_shrink_0()
                .justify_center()
                .cursor_pointer()
                .text_color(rgb(theme.muted))
                .when(compact, |el| {
                    el.on_hover(cx.listener(move |app, over: &bool, _, cx| {
                        if *over {
                            app.tabs.hovered = Some(hover_id.clone());
                        } else if app.tabs.hovered.as_ref() == Some(&hover_id) {
                            app.tabs.hovered = None;
                        }
                        cx.notify();
                    }))
                })
                .child(self.close_badge(if show_close {
                    close_mark()
                } else {
                    div()
                        .size(px(13.))
                        .text_color(rgb(if active { theme.accent } else { theme.ink }))
                        .child(terminal_icon())
                }))
                .on_click(cx.listener(move |app, _, w, cx| {
                    cx.stop_propagation();
                    app.close_terminal(&close_id, w, cx);
                }));
            let tab = Feedback::new(
                ("console-tab", entity),
                tab_surface(theme, px(width), active)
                    .when(compact, |el| el.justify_center())
                    .child(close)
                    .when(!compact, |el| el.pr_1().child(terminal_icon())),
                self.tabs.motion,
            )
            .tab_index(0)
            .cursor_pointer();
            let title = (!compact).then(|| self.tab_title(key, console, cx));
            let tab = style_tab(tab, theme, active, title)
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |app, _, w, cx| {
                        cx.stop_propagation();
                        app.close_terminal(&middle_id, w, cx)
                    }),
                )
                .on_click(cx.listener(move |app, _, w, cx| app.select_terminal(&target, w, cx)));
            list = list.child(slot_box.child(tab));
        }
        if extent > placed {
            list = list.child(spacer(extent - placed));
        }
        let list = list.child(
            canvas(
                move |bounds, w, _| {
                    if (viewport.replace(bounds.size.width) - bounds.size.width).abs() > px(0.25) {
                        w.request_animation_frame();
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        );
        let add = Feedback::new(
            "add-console",
            row()
                .size(px(TAB_SIZE))
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .rounded_md()
                .border_1()
                .border_color(rgb(theme.border))
                .text_color(rgb(theme.ink)),
            true,
        )
        .fill(rgb(theme.panel), rgb(theme.accent_soft), rgb(theme.raised))
        .hover_ink(rgb(theme.accent))
        .hover_border(rgb(theme.accent))
        .press_effect()
        .cursor_pointer()
        .child(svg().path("plus-large").size(px(13.)).flex_shrink_0())
        .on_click(cx.listener(|app, _, w, cx| {
            app.select_terminal(&format!("shell-{}", uuid::Uuid::new_v4()), w, cx)
        }));
        col()
            .size_full()
            .min_h_0()
            .min_w_0()
            .gap_0()
            .rounded(px(9.))
            .overflow_hidden()
            .bg(rgb(theme.panel))
            .border_1()
            .border_color(rgb(theme.border))
            .child(
                row()
                    .gap(px(TAB_GAP))
                    .p_2()
                    .flex_shrink_0()
                    .rounded_t(px(8.))
                    .bg(rgb(theme.raised))
                    .on_key_down(cx.listener(Self::tab_keys))
                    .child(list)
                    .child(add),
            )
            .when_some(self.terminals.get(id), |el, console| {
                el.child(motion::entrance(
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .overflow_hidden()
                        .child(console.clone()),
                    ("terminal-content", console.entity_id()),
                    self.tabs.motion && !self.animate_page,
                    STATE_CHANGE,
                    |pane, t| pane.opacity(t).relative().top(px(3. * (1. - t))),
                ))
            })
            .when(self.tabs.live().next().is_none(), |el| {
                el.child(div().p_4().child(note(
                    self.tr("Откройте сеанс кнопкой +", "Open a session with +"),
                    theme,
                )))
            })
    }

    fn close_badge(&self, icon: Div) -> Feedback {
        let tint = Hsla::from(rgb(self.theme().ink));
        Feedback::new(
            "close-badge",
            row()
                .size(px(20.))
                .text_color(rgb(self.theme().muted))
                .flex_shrink_0()
                .justify_center()
                .rounded_full()
                .child(icon),
            true,
        )
        .fill(
            Rgba::default(),
            tint.opacity(0.10).into(),
            tint.opacity(0.16).into(),
        )
        .hover_ink(rgb(self.theme().ink))
        .press_effect()
    }
}
fn terminal_icon() -> Svg {
    svg().path("terminal").size(px(13.)).flex_shrink_0()
}

fn close_mark() -> Div {
    div().size(px(12.)).flex_shrink_0().child(
        canvas(
            |_, _, _| (),
            |bounds, (), window, _| {
                let center = bounds.center();
                let mut path = PathBuilder::stroke(px(1.7));
                for x in [-3.5, 3.5] {
                    let offset = point(px(x), px(3.5));
                    path.move_to(center - offset);
                    path.line_to(center + offset);
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, window.text_style().color);
                }
            },
        )
        .size_full(),
    )
}

fn style_tab(tab: Feedback, theme: Theme, active: bool, title: Option<SharedString>) -> Feedback {
    let base = if active {
        theme.accent_soft
    } else {
        theme.panel
    };
    tab.fill(
        rgb(base),
        rgb(mix(base, theme.accent, 0.10)),
        rgb(mix(base, theme.accent, 0.18)),
    )
    .when_some(title, |tab, title| {
        tab.child_with_fill(move |bg| fading_title(title, bg).into_any_element())
    })
}

fn fading_title(title: SharedString, background: Rgba) -> Div {
    div().flex_1().min_w_0().h_full().overflow_hidden().child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let run = window.text_style().to_run(title.len());
                let line = window
                    .text_system()
                    .shape_line(title, px(13.), &[run], None);
                let _ = line.paint(bounds.origin, bounds.size.height, window, cx);
                if line.width > bounds.size.width {
                    let width = px(32.).min(bounds.size.width);
                    let tint = Hsla::from(background);
                    window.paint_quad(fill(
                        Bounds::new(
                            point(bounds.right() - width, bounds.top()),
                            size(width, bounds.size.height),
                        ),
                        linear_gradient(
                            90.,
                            linear_color_stop(tint.opacity(0.), 0.),
                            linear_color_stop(tint, 1.),
                        ),
                    ));
                }
            },
        )
        .size_full(),
    )
}

fn tab_surface(theme: Theme, width: Pixels, active: bool) -> Div {
    row()
        .relative()
        .gap(px(TAB_GAP))
        .h(px(TAB_SIZE))
        .w(width)
        .flex_shrink_0()
        .rounded_md()
        .border_1()
        .border_color(rgb(if active {
            theme.accent_soft
        } else {
            theme.border
        }))
        .text_color(rgb(if active { theme.accent } else { theme.ink }))
        .text_size(px(13.))
        .overflow_hidden()
}

#[cfg(test)]
mod tests {
    use super::{tab_width, Instant, Tabs, STATE_CHANGE};

    #[test]
    fn adjacent_closures_and_reopen_preserve_order() {
        let mut tabs = Tabs::default();
        tabs.motion = true;
        for id in ["a", "b", "c", "d"] {
            tabs.open(id);
        }
        tabs.last = Some("b".into());
        assert_eq!(tabs.close("b", "B".into()).as_deref(), Some("c"));
        assert_eq!(tabs.close("c", "C".into()).as_deref(), Some("d"));
        tabs.open("b");
        assert_eq!(tabs.live().cloned().collect::<Vec<_>>(), ["a", "b", "d"]);
        assert_eq!(tabs.close("d", "D".into()).as_deref(), Some("b"));
        assert_eq!(tabs.close("a", "A".into()), None);
        assert_eq!(tabs.last.as_deref(), Some("b"));
        assert_eq!(tabs.close("b", "B".into()), None);
        assert!(tabs.last.is_none());
    }

    #[test]
    fn tabs_expand_and_compact_before_overflow() {
        let mut tabs = Tabs::default();
        tabs.motion = true;
        tabs.open("a");
        let now = Instant::now();
        let (_, mid) = tabs.layout(now + STATE_CHANGE / 2);
        let (_, end) = tabs.layout(now + STATE_CHANGE);
        assert!(mid[0].1 > 0. && mid[0].1 < end[0].1);
        assert_eq!(tab_width(460., 3.), 148.);
        assert_eq!(tab_width(460., 8.), 54.);
        assert_eq!(tab_width(460., 18.), 32.);
    }
}
