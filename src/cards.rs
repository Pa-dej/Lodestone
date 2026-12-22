use crate::{
    app::{Action as Act, LaunchPhase, Lodestone, Page},
    engine::ServerConfig,
};
use kit_ui::{
    feedback::Feedback,
    gpui::{prelude::*, *},
    motion::Tween,
    theme::{mix, Theme},
    widgets::{col, row},
};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

const HEIGHT: f32 = 240.;
const GAP: f32 = 12.;
#[derive(Clone, Copy)]
struct Layout {
    columns: usize,
    width: f32,
}
impl Layout {
    fn new(available: f32) -> Self {
        let columns = (((available + GAP) / (240. + GAP)).floor() as usize).max(1);
        Self {
            columns,
            width: (available + GAP) / columns as f32 - GAP,
        }
    }
    fn origin(self, index: usize) -> Point<Pixels> {
        point(
            px((index % self.columns) as f32 * (self.width + GAP)),
            px((index / self.columns) as f32 * (HEIGHT + GAP)),
        )
    }
    fn nearest(self, at: Point<Pixels>, count: usize) -> usize {
        (0..=count)
            .min_by_key(|i| {
                let delta = self.origin(*i) - at;
                (f32::from(delta.x).hypot(f32::from(delta.y)) * 100.) as u32
            })
            .unwrap_or(0)
    }
}
fn insertion(from: usize, slot: usize) -> usize {
    slot - usize::from(slot > from)
}
fn preview(index: usize, from: usize, to: usize) -> usize {
    if index == from {
        to
    } else if from < index && index <= to {
        index - 1
    } else if to <= index && index < from {
        index + 1
    } else {
        index
    }
}
struct Drag {
    id: String,
    from: usize,
    mouse: Point<Pixels>,
    origin: Point<Pixels>,
    at: Point<Pixels>,
    to: usize,
    scroll: Pixels,
    layout: Layout,
}
#[derive(Default)]
pub struct Grid {
    drag: Option<Drag>,
    hovered: Option<String>,
    positions: HashMap<String, Tween<Point<Pixels>>>,
    hover: HashMap<String, Tween<f32>>,
}
#[derive(Clone, Copy)]
struct Colors {
    panel: u32,
    raised: u32,
    edge: u32,
    ink: u32,
    muted: u32,
    green: u32,
    red: u32,
    tint: u32,
}
impl Colors {
    fn new(t: Theme) -> Self {
        if t.dark {
            Self {
                panel: 0x221e1a,
                raised: 0x2e2922,
                edge: 0x3d3630,
                ink: 0xf0ebe3,
                muted: 0x8a8178,
                green: 0x5a9e6a,
                red: 0xc46060,
                tint: 0x0e2014,
            }
        } else {
            Self {
                panel: 0xede9e2,
                raised: 0xe0dcd4,
                edge: 0xccc7be,
                ink: 0x1a1713,
                muted: 0x6b6560,
                green: 0x5a9e6a,
                red: 0xb14a4a,
                tint: 0xe0ede2,
            }
        }
    }
}
pub(crate) fn core_color(core: &str) -> u32 {
    match core {
        "paper" => 0xd48f98,
        "folia" => 0x5a9e6a,
        "velocity" => 0x5abf9a,
        "forge" => 0x7e8fd4,
        "fabric" => 0xe59557,
        "quilt" => 0x4ca89a,
        "purpur" => 0x9a7ec4,
        "waterfall" => 0x62a5d8,
        "bungeecord" => 0xffcf99,
        _ => 0x6a9ec4,
    }
}
fn icon(path: impl Into<SharedString>, width: f32) -> Svg {
    svg().path(path).size(px(width)).flex_shrink_0()
}

pub(crate) fn launch_icon(side: f32) -> AnyElement {
    let icon = icon("restart", side);
    if !kit_ui::motion::system_enabled() {
        return icon.into_any_element();
    }
    icon.with_animation(
        "launch-spin",
        Animation::new(Duration::from_millis(1100)).repeat(),
        |icon, t| {
            icon.with_transformation(Transformation::rotate(radians(std::f32::consts::TAU * t)))
        },
    )
    .into_any_element()
}
impl Lodestone {
    fn drag_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.grid.drag.as_mut() else {
            return;
        };
        if !event.dragging() {
            self.finish_drag(cx);
            return;
        }
        d.at = d.origin + (event.position - d.mouse);
        d.at.y += d.scroll - self.scroll.handle.offset().y;
        d.to = insertion(d.from, d.layout.nearest(d.at, self.servers.len()));
        cx.notify();
    }
    fn finish_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(d) = self.grid.drag.take() {
            if d.to != d.from
                && d.to < self.servers.len()
                && self.servers.get(d.from).is_some_and(|s| s.id == d.id)
            {
                let moved = self.servers.remove(d.from);
                self.servers.insert(d.to, moved);
                self.settings.order = self.servers.iter().map(|s| s.id.clone()).collect();
                self.persist();
            }
            cx.notify()
        }
    }
    pub fn home(&mut self, t: Theme, window: &Window, cx: &Context<Self>) -> Div {
        let colors = Colors::new(t);
        let layout = Layout::new(
            f32::from(window.viewport_size().width) - crate::views::SIDEBAR_WIDTH - 48.,
        );
        let n = self.servers.len();
        let mut grid = div()
            .relative()
            .w_full()
            .h(px((n / layout.columns + 1) as f32 * (HEIGHT + GAP) - GAP))
            .flex_shrink_0();
        let mut top = None;
        for (index, s) in self.servers.iter().enumerate() {
            let id = s.id.clone();
            let drag = self.grid.drag.as_ref();
            let active = drag.is_some_and(|d| d.id == id);
            let target = drag.map_or(layout.origin(index), |d| {
                if active {
                    d.at
                } else {
                    layout.origin(preview(index, d.from, d.to))
                }
            });
            let at = self
                .grid
                .positions
                .entry(id.clone())
                .or_insert_with(|| Tween::new(target, Instant::now()))
                .render(target, !active, Duration::from_millis(200), window);
            let hover = self
                .grid
                .hover
                .entry(id.clone())
                .or_insert_with(|| Tween::new(0., Instant::now()))
                .render(
                    f32::from(self.grid.hovered.as_ref() == Some(&id)),
                    true,
                    Duration::from_millis(420),
                    window,
                );
            let hover_id = id.clone();
            let card = self
                .server_tile(s, colors, layout.width, hover, cx)
                .absolute()
                .left(at.x)
                .top(at.y)
                .w(px(layout.width))
                .h(px(HEIGHT))
                .when(active, |el| el.shadow_xl().cursor_grabbing())
                .when(!active, |el| el.cursor_grab())
                .id(SharedString::from(id.clone()))
                .on_hover(cx.listener(move |app, on: &bool, _, cx| {
                    if *on {
                        app.grid.hovered = Some(hover_id.clone());
                    } else if app.grid.hovered.as_ref() == Some(&hover_id) {
                        app.grid.hovered = None;
                    }
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, e: &MouseDownEvent, _, cx| {
                        if app.busy {
                            return;
                        }
                        app.grid.drag = Some(Drag {
                            id: id.clone(),
                            from: index,
                            mouse: e.position,
                            origin: at,
                            at,
                            to: index,
                            scroll: app.scroll.handle.offset().y,
                            layout,
                        });
                        cx.notify();
                    }),
                );
            if active {
                top = Some(card)
            } else {
                grid = grid.child(card)
            }
        }
        let add = layout.origin(n);
        grid = grid.child(
            Feedback::new(
                "new-server-tile",
                col()
                    .absolute()
                    .top(add.y)
                    .left(add.x)
                    .w(px(layout.width))
                    .h(px(HEIGHT))
                    .rounded(px(12.))
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(colors.edge))
                    .items_center()
                    .justify_center()
                    .gap(px(10.))
                    .text_color(rgb(colors.muted)),
                true,
            )
            .fill(rgb(t.surface), rgb(colors.tint), rgb(colors.raised))
            .hover_border(rgb(colors.green))
            .hover_ink(rgb(colors.green))
            .press_effect()
            .cursor_pointer()
            .child(
                row()
                    .size(px(36.))
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(colors.muted))
                    .child(icon("plus-large", 16.)),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .child(self.tr("Добавить сервер", "Add server")),
            )
            .on_click(cx.listener(|app, _, w, cx| app.act(Act::Go(Page::Create), w, cx))),
        );
        if let Some(card) = top {
            grid = grid.child(card)
        }
        col()
            .size_full()
            .gap_4()
            .child(
                row()
                    .justify_between()
                    .child(self.title(self.tr("Серверы", "Servers"), t))
                    .child(
                        div()
                            .text_color(rgb(t.muted))
                            .text_size(px(13.))
                            .child(format!(
                                "{}  {} / {}",
                                self.tr("Запущено", "Running"),
                                self.servers
                                    .iter()
                                    .filter(|s| s.running && !self.launches.contains_key(&s.id))
                                    .count(),
                                n
                            )),
                    ),
            )
            .child(
                col()
                    .id("servers")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll.handle)
                    .on_scroll_wheel(cx.listener(Self::wheel))
                    .child(grid),
            )
            .on_mouse_move(cx.listener(Self::drag_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| app.finish_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| app.finish_drag(cx)),
            )
    }
    fn server_tile(
        &self,
        s: &ServerConfig,
        c: Colors,
        width: f32,
        hover: f32,
        cx: &Context<Self>,
    ) -> Div {
        let color = core_color(&s.core);
        let id = s.id.clone();
        let phase = self.launches.get(&id).copied();
        let live = s.running || phase.is_some();
        let compact = width < 284.;
        let tool = |name: &'static str, action: Act, blocked: bool| {
            let tint = if name == "trash" { c.red } else { c.green };
            Feedback::new(
                name,
                row()
                    .size(px(if compact { 24. } else { 28. }))
                    .flex_shrink_0()
                    .justify_center()
                    .rounded_md()
                    .text_color(rgb(c.muted))
                    .border_1()
                    .border_color(transparent_black())
                    .child(icon(name, 14.)),
                true,
            )
            .fill(
                Rgba::default(),
                rgb(mix(c.panel, tint, 0.15)),
                rgb(mix(c.panel, tint, 0.25)),
            )
            .hover_ink(rgb(tint))
            .hover_border(rgb(tint))
            .press_effect()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(blocked, |el| el.disabled().cursor_not_allowed())
            .when(!blocked, |el| {
                el.cursor_pointer()
                    .on_click(cx.listener(move |app, _, w, cx| app.act(action.clone(), w, cx)))
            })
        };
        let action = |name: &'static str, label: &'static str, act: Act| {
            let (bg, fg, edge) = match name {
                "play" => (c.green, 0x1a1713, c.green),
                "stop" => (c.panel, c.red, c.red),
                _ => (c.raised, c.ink, c.edge),
            };
            Feedback::new(
                name,
                row()
                    .h(px(30.))
                    .flex_grow()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .px(px(if compact || live { 8. } else { 12. }))
                    .rounded(px(8.))
                    .gap(px(6.))
                    .border_1()
                    .border_color(rgb(edge))
                    .bg(rgb(bg))
                    .text_color(rgb(fg))
                    .text_size(px(12.)),
                true,
            )
            .fill(rgb(bg), rgb(mix(bg, fg, 0.12)), rgb(mix(bg, fg, 0.20)))
            .hover_border(rgb(mix(edge, fg, 0.35)))
            .press_effect()
            .cursor_pointer()
            .whitespace_nowrap()
            .child(
                row()
                    .size(px(14.))
                    .justify_center()
                    .flex_shrink_0()
                    .child(icon(name, 14.)),
            )
            .child(
                div()
                    .line_height(px(16.))
                    .relative()
                    .top(px(1.))
                    .child(label),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(
                cx.listener(move |app, event, w, cx| app.click_action(act.clone(), event, w, cx)),
            )
        };
        let dot = if phase.is_some() {
            self.theme().tone(kit_ui::theme::Tone::Warning).0
        } else if live {
            c.green
        } else {
            c.muted
        };
        let starting = matches!(phase, Some(LaunchPhase::Starting | LaunchPhase::Delayed));
        let status = match phase {
            Some(p) if starting => p.label(self.settings.language == "ru"),
            Some(_) => self.tr("Рестарт", "Restarting"),
            None if live => self.tr("Запущен", "Running"),
            None => self.tr("Остановлен", "Stopped"),
        };
        let head = row()
            .justify_between()
            .gap_1()
            .child(
                row()
                    .size(px(32.))
                    .flex_shrink_0()
                    .justify_center()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(if live { color } else { c.edge }))
                    .bg(rgb(if live { c.tint } else { c.raised }))
                    .text_color(rgb(color))
                    .child(icon(s.core.clone(), 18.)),
            )
            .child(
                row()
                    .gap(px(if compact { 2. } else { 5. }))
                    .child(
                        row()
                            .gap(px(5.))
                            .rounded_full()
                            .px(px(7.))
                            .py(px(3.))
                            .text_size(px(10.))
                            .whitespace_nowrap()
                            .border_1()
                            .border_color(rgb(if live {
                                mix(c.panel, dot, 0.35)
                            } else {
                                c.edge
                            }))
                            .text_color(rgb(dot))
                            .bg(rgb(if live {
                                mix(c.panel, dot, 0.12)
                            } else {
                                c.raised
                            }))
                            .when(starting, |el| el.child(launch_icon(11.)))
                            .when(!starting, |el| {
                                el.child(div().rounded_full().size(px(6.)).bg(rgb(dot)))
                            })
                            .child(status),
                    )
                    .child(tool("folderopen", Act::Folder(id.clone()), false))
                    .child(tool(
                        "edit",
                        Act::Go(Page::Edit(id.clone())),
                        phase.is_some(),
                    ))
                    .child(tool("trash", Act::Go(Page::Delete(id.clone())), live)),
            );
        let buttons = row()
            .mt_auto()
            .w_full()
            .justify_center()
            .gap(px(if live { 5. } else { 8. }))
            .flex_wrap()
            .when_some(
                phase.filter(|p| matches!(p, LaunchPhase::Stopping | LaunchPhase::Restarting)),
                |el, phase| {
                    el.child(
                        row()
                            .h(px(30.))
                            .flex_grow()
                            .justify_center()
                            .gap(px(7.))
                            .rounded(px(8.))
                            .bg(rgb(mix(c.panel, dot, 0.12)))
                            .text_color(rgb(dot))
                            .text_size(px(12.))
                            .child(launch_icon(14.))
                            .child(phase.label(self.settings.language == "ru")),
                    )
                },
            )
            .when(
                live && matches!(phase, None | Some(LaunchPhase::Delayed)),
                |el| {
                    el.child(action(
                        "stop",
                        self.tr("Стоп", "Stop"),
                        Act::Stop(id.clone()),
                    ))
                },
            )
            .when(live && phase.is_none(), |el| {
                el.child(action(
                    "restart",
                    self.tr("Рестарт", "Restart"),
                    Act::Restart(id.clone()),
                ))
            })
            .when(!live, |el| {
                el.child(action(
                    "play",
                    self.tr("Запуск", "Start"),
                    Act::Start(id.clone()),
                ))
            })
            .child(action(
                "terminal",
                self.tr("Консоль", "Console"),
                Act::Go(Page::Console(id)),
            ));
        let count = s.online_players.unwrap_or(0);
        col()
            .relative()
            .rounded(px(12.))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(if live {
                dot
            } else {
                mix(c.edge, c.muted, hover * 0.55)
            }))
            .bg(rgb(mix(c.panel, color, 0.012)))
            .font_family("Cascadia Mono")
            .text_color(rgb(c.ink))
            .p(px(if compact { 14. } else { 20. }))
            .gap(px(12.))
            .child(
                div()
                    .absolute()
                    .right(px(-58. + hover * 10.))
                    .bottom(px(-54. + hover * 8.))
                    .text_color(rgb(color))
                    .opacity(0.13 + 0.03 * hover)
                    .child(
                        icon(s.core.clone(), 230.).with_transformation(
                            Transformation::rotate(radians((-14f32 + 4. * hover).to_radians()))
                                .with_scaling(size(1. + 0.04 * hover, 1. + 0.04 * hover)),
                        ),
                    ),
            )
            .child(head)
            .child(
                div()
                    .text_size(px(18.))
                    .line_height(px(22.))
                    .truncate()
                    .child(s.name.clone()),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .line_height(px(14.))
                    .text_color(rgb(c.muted))
                    .truncate()
                    .child(format!("{} · {} · :{}", s.core, s.version, s.port)),
            )
            .when(live && phase.is_none() && count > 0, |el| {
                el.child(
                    row()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(rgb(c.tint))
                        .border_1()
                        .border_color(rgb(c.green))
                        .text_size(px(11.))
                        .text_color(rgb(c.green))
                        .child(icon("users", 12.))
                        .child(format!(
                            "{count}/{} {}",
                            s.max_players.unwrap_or(20),
                            self.tr("игроков", "players")
                        )),
                )
            })
            .child(buttons)
    }
}

#[cfg(test)]
mod tests {
    use super::{insertion, preview, Layout};
    #[test]
    fn preview_matches_insert_before_slot() {
        for from in 0..5 {
            for slot in 0..=5 {
                let mut ids = vec![0, 1, 2, 3, 4];
                let moved = ids.remove(from);
                let to = insertion(from, slot);
                ids.insert(to, moved);
                for index in 0..5 {
                    assert_eq!(ids[preview(index, from, to)], index)
                }
            }
        }
        let l = Layout::new(1000.);
        assert_eq!(l.columns, 4);
        assert_eq!(l.nearest(l.origin(5), 5), 5);
    }
}
