pub mod cartesian;
mod data;
pub mod polar;

pub use cartesian::curve_segment;
pub use data::{ChartData, VISITOR_GOAL};

use crate::{
    feedback::Feedback,
    motion::{Blend, CONTROL, Tween},
    theme::{Theme, mix, readable},
    widgets::{LayoutStyle, card, col, heading, note, row},
};
use gpui::{
    AnyElement, App, AvailableSpace, BorderStyle, Bounds, Div, Element, ElementId, GlobalElementId,
    Hitbox, HitboxBehavior, InspectorElementId, IsZero, LayoutId, MotionBlur, MouseMoveEvent,
    Pixels, Point, RenderImage, SharedString, Size, Style, TextRun, Window, div, point, prelude::*,
    px, quad, relative, rgb, size,
};
use resvg::tiny_skia::{Paint, Pixmap, Transform};
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Instant};

pub type ChartColors = [u32; 5];
const MONTHS: [&str; 6] = ["Янв", "Фев", "Мар", "Апр", "Май", "Июн"];
pub const PERIOD: &str = "Январь — июнь 2024";
const DEVICES: [&str; 2] = ["Компьютеры", "Мобильные"];
const DESKTOP: [u32; 6] = [186, 305, 237, 73, 209, 214];
const MOBILE: [u32; 6] = [80, 200, 120, 190, 130, 140];
pub const BROWSERS: [(&str, u32); 5] = [
    ("Chrome", 187),
    ("Safari", 200),
    ("Firefox", 275),
    ("Edge", 173),
    ("Другие", 90),
];
pub const CHANNELS: [(&str, u32); 4] = [
    ("Поиск", 504),
    ("Напрямую", 312),
    ("Рекомендации", 240),
    ("Рассылки", 144),
];
pub const REGIONS: [(&str, u32); 4] = [("Центр", 86), ("Север", 68), ("Юг", 55), ("Урал", 41)];
#[derive(Clone, Copy)]
pub enum RasterId {
    Line,
    Area,
    AreaFill,
    Pie,
    Donut,
    Radar,
    RadarBackground,
    Rings,
    LabeledRings,
    Gauge,
    WideGauge,
    StackedGauge,
    CardVisits,
}

#[derive(Default)]
pub struct ChartRasters([Rc<RefCell<Option<CachedChart>>>; RasterId::CardVisits as usize + 1]);

impl ChartRasters {
    pub fn get(&self, id: RasterId) -> ChartRaster {
        ChartRaster {
            cached: self.0[id as usize].clone(),
            unblurred: matches!(id, RasterId::AreaFill | RasterId::RadarBackground),
        }
    }
}

pub struct ChartRaster {
    cached: Rc<RefCell<Option<CachedChart>>>,
    unblurred: bool,
}

struct CachedChart {
    logical_size: Size<Pixels>,
    scale: f32,
    colors: [u32; 7],
    data: ChartData,
    image: Arc<RenderImage>,
}

impl ChartRaster {
    fn paint(
        &self,
        bounds: Bounds<Pixels>,
        colors: ChartColors,
        theme: Theme,
        data: ChartData,
        window: &mut Window,
        draw: impl FnOnce(&mut Pixmap, Transform),
    ) {
        if !is_visible(bounds, window) {
            return;
        }

        let color_key = [
            colors[0],
            colors[1],
            colors[2],
            colors[3],
            colors[4],
            theme.raised,
            theme.border,
        ];
        let scale = window.scale_factor();
        let mut cached = self.cached.borrow_mut();
        // Reuse the sprite when scrolling, including when Motion Blur paints its trail.
        if !cached.as_ref().is_some_and(|chart| {
            chart.logical_size == bounds.size
                && chart.scale == scale
                && chart.colors == color_key
                && chart.data == data
        }) {
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);
            let Some(mut pixmap) = Pixmap::new(
                (width * scale).ceil() as u32,
                (height * scale).ceil() as u32,
            ) else {
                return;
            };
            let transform = Transform::from_scale(
                pixmap.width() as f32 / width,
                pixmap.height() as f32 / height,
            );
            draw(&mut pixmap, transform);
            let (width, height) = (pixmap.width(), pixmap.height());
            let mut pixels = pixmap.take();
            // GPUI consumes straight BGRA. Convert the raster's premultiplied RGBA in place.
            for pixel in pixels.chunks_exact_mut(4) {
                let alpha = u32::from(pixel[3]);
                if alpha == 0 {
                    continue;
                }
                if alpha < 255 {
                    for channel in &mut pixel[..3] {
                        *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha) as u8;
                    }
                }
                pixel.swap(0, 2);
            }
            let buffer = image::RgbaImage::from_raw(width, height, pixels)
                .expect("one BGRA pixel per source pixel");
            let image = Arc::new(RenderImage::new([image::Frame::new(buffer)]));
            if let Some(previous) = cached.replace(CachedChart {
                logical_size: bounds.size,
                scale,
                colors: color_key,
                data,
                image,
            }) {
                let _ = window.drop_image(previous.image);
            }
        }

        if let Some(chart) = cached.as_ref() {
            let image = chart.image.clone();
            if self.unblurred {
                let _ = window.paint_unblurred_image(bounds, Default::default(), image, 0, false);
            } else {
                let _ = window.paint_image(bounds, Default::default(), image, 0, false);
            }
        }
    }
}

pub struct ChartCard {
    pub title: &'static str,
    pub subtitle: &'static str,
    pub plot: ChartPlot,
    pub footer: ChartFooter,
}

pub enum ChartPlot {
    XY(cartesian::Cartesian),
    Radial(polar::Polar),
    Horizontal,
    Stacked,
}

pub enum ChartFooter {
    Trend {
        caption: String,
        icon: Option<Div>,
        devices: bool,
    },
    Summary(SharedString, &'static str),
    Devices,
    Regions,
    Shares,
}

impl ChartCard {
    fn height(&self) -> Pixels {
        px(
            if matches!(self.footer, ChartFooter::Trend { devices: true, .. }) {
                384.
            } else {
                358.
            },
        )
    }

    fn render(
        self,
        colors: ChartColors,
        theme: Theme,
        motion: HoverMotion,
        data: ChartData,
    ) -> Div {
        let plot = match self.plot {
            ChartPlot::XY(plot) => plot.render(colors, theme, motion, data),
            ChartPlot::Radial(plot) => plot.render(colors, theme, motion, data),
            ChartPlot::Horizontal => horizontal_bars(data.regions, colors[0], theme, motion),
            ChartPlot::Stacked => stacked_bars(data.desktop_shares, colors, theme, motion),
        };
        let devices_legend = || legend(DEVICES.into_iter().zip(colors), theme);
        let footer = match self.footer {
            ChartFooter::Trend {
                caption,
                icon,
                devices,
            } => {
                let summary = col()
                    .gap_0()
                    .child(
                        row()
                            .gap_2()
                            .child(heading(caption, theme).text_size(px(13.)))
                            .when_some(icon, |row, icon| row.child(icon)),
                    )
                    .child(note(PERIOD, theme).text_size(px(12.)));
                if devices {
                    col()
                        .gap_1()
                        .child(devices_legend().min_h(px(20.)))
                        .child(summary)
                } else {
                    summary
                }
            }
            ChartFooter::Summary(primary, detail) => footer(primary, detail, theme),
            ChartFooter::Devices => devices_legend(),
            ChartFooter::Regions => legend(
                REGIONS
                    .into_iter()
                    .zip(colors)
                    .map(|((label, _), color)| (label, color)),
                theme,
            ),
            ChartFooter::Shares => share_legend(data.channels, colors, theme),
        };
        chart_card(self.title, self.subtitle, plot, footer, theme)
    }
}

pub fn chart_colors(theme: Theme) -> ChartColors {
    let [success, warning, danger, info] = theme.tones.map(|(color, _)| color);
    let primary = mix(theme.primary, theme.accent, 0.25);
    let primary = mix(primary, readable(primary, theme.panel), 0.55);
    [
        primary,
        mix(success, primary, 0.16),
        mix(warning, primary, 0.08),
        mix(danger, primary, 0.18),
        mix(info, danger, 0.28),
    ]
}

pub fn chart_group<const N: usize>(
    title: &'static str,
    cards: [ChartCard; N],
    wide: bool,
    colors: ChartColors,
    theme: Theme,
    motion: HoverMotion,
    data: ChartData,
) -> Div {
    let group = col()
        .gap_3()
        .child(heading(title, theme).text_size(px(19.)));
    let mut cards = cards.into_iter();
    group.children(std::iter::from_fn(move || {
        let left = cards.next()?;
        let right = if wide { cards.next() } else { None };
        let height = right
            .as_ref()
            .map_or(left.height(), |right| left.height().max(right.height()));
        Some(ChartRow {
            height,
            cards: Some((left, right)),
            colors,
            theme,
            motion,
            data,
        })
    }))
}

// Reserve the row's height for scroll layout. Only lay out and paint its cards when visible.
struct ChartRow {
    height: Pixels,
    cards: Option<(ChartCard, Option<ChartCard>)>,
    colors: ChartColors,
    theme: Theme,
    motion: HoverMotion,
    data: ChartData,
}

impl IntoElement for ChartRow {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for ChartRow {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            size: size(relative(1.).into(), self.height.into()),
            flex_shrink: 0.,
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        if !is_visible(bounds, window) {
            return None;
        }
        let (left, right) = self.cards.take()?;
        let left = left.render(self.colors, self.theme, self.motion, self.data);
        let content = if let Some(right) = right {
            row()
                .gap_4()
                .items_stretch()
                .child(left.flex_1().min_w_0())
                .child(
                    right
                        .render(self.colors, self.theme, self.motion, self.data)
                        .flex_1()
                        .min_w_0(),
                )
        } else {
            left
        };
        let mut content = content.size_full().into_any_element();
        content.prepaint_as_root(
            bounds.origin,
            bounds.size.map(AvailableSpace::Definite),
            window,
            cx,
        );
        Some(content)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        content: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(content) = content {
            content.paint(window, cx);
        }
    }
}

fn chart_card(
    title: &'static str,
    subtitle: &'static str,
    plot: Div,
    footer: Div,
    theme: Theme,
) -> Div {
    card(theme)
        .p_5()
        .gap_3()
        .child(
            col()
                .gap_0()
                .child(
                    heading(title, theme)
                        .text_size(px(17.))
                        .line_height(px(24.)),
                )
                .child(note(subtitle, theme).text_size(px(12.))),
        )
        .child(plot)
        .child(
            col()
                .gap_2()
                .pt_3()
                .border_t_1()
                .border_color(rgb(theme.border))
                .child(footer),
        )
}

fn footer(primary: SharedString, detail: &'static str, theme: Theme) -> Div {
    col()
        .gap_0()
        .child(heading(primary, theme).text_size(px(13.)))
        .child(note(detail, theme).text_size(px(12.)))
}

fn legend(items: impl IntoIterator<Item = (&'static str, u32)>, theme: Theme) -> Div {
    row()
        .flex_wrap()
        .gap_x_4()
        .gap_y_1()
        .min_h(px(38.))
        .children(
            items
                .into_iter()
                .map(|(label, color)| legend_item(label, color, theme)),
        )
}

fn legend_item(label: &'static str, color: u32, theme: Theme) -> Div {
    row()
        .gap_2()
        .child(div().size(px(8.)).rounded(px(2.)).bg(rgb(color)))
        .child(note(label, theme).text_size(px(12.)))
}

fn share_legend(values: [f32; 4], colors: ChartColors, theme: Theme) -> Div {
    let total: f32 = values.iter().sum();
    col().gap_0().children([0, 2].into_iter().map(|start| {
        row().gap_5().children((start..start + 2).map(|index| {
            let label = CHANNELS[index].0;
            row()
                .flex_1()
                .justify_between()
                .child(legend_item(label, colors[index], theme))
                .child(
                    heading(format!("{:.0}%", values[index] * 100. / total), theme)
                        .text_size(px(12.)),
                )
        }))
    }))
}

fn bar_segment(
    id: &'static str,
    bar: Div,
    color: u32,
    theme: Theme,
    motion: HoverMotion,
) -> Feedback {
    let highlight = rgb(mix(color, theme.ink, 0.24));
    Feedback::new(id, bar, motion.enabled).fill(rgb(color), highlight, highlight)
}

fn horizontal_bars(values: [f32; 4], color: u32, theme: Theme, motion: HoverMotion) -> Div {
    col()
        .h(px(192.))
        .justify_center()
        .gap_4()
        .children(REGIONS.into_iter().zip(values).map(|((label, _), value)| {
            row()
                .gap_3()
                .child(
                    note(label, theme)
                        .text_size(px(12.))
                        .w(px(46.))
                        .flex_shrink_0(),
                )
                .child(
                    div()
                        .h(px(12.))
                        .flex_1()
                        .rounded_full()
                        .bg(rgb(theme.raised))
                        .child(bar_segment(
                            label,
                            div().h_full().w(relative(value / 100.)).rounded_full(),
                            color,
                            theme,
                            motion,
                        )),
                )
                .child(
                    heading(format!("{value:.0}%"), theme)
                        .text_size(px(12.))
                        .w(px(34.))
                        .text_right(),
                )
        }))
}

fn stacked_bars(values: [f32; 3], colors: ChartColors, theme: Theme, motion: HoverMotion) -> Div {
    col().h(px(192.)).justify_center().gap_4().children(
        ["Поиск", "Напрямую", "Рассылки"]
            .into_iter()
            .zip(values)
            .map(|(label, desktop)| {
                row()
                    .gap_3()
                    .child(
                        note(label, theme)
                            .text_size(px(12.))
                            .w(px(66.))
                            .flex_shrink_0(),
                    )
                    .child(
                        row()
                            .id(label)
                            .gap_0()
                            .h(px(14.))
                            .flex_1()
                            .min_w_0()
                            .child(bar_segment(
                                "desktop",
                                div().h_full().w(relative(desktop / 100.)).rounded_l_full(),
                                colors[0],
                                theme,
                                motion,
                            ))
                            .child(bar_segment(
                                "mobile",
                                div().h_full().flex_1().rounded_r_full(),
                                colors[1],
                                theme,
                                motion,
                            )),
                    )
                    .child(
                        note(
                            format!("{desktop:.0} / {:.0}", 100. - desktop.round()),
                            theme,
                        )
                        .w(px(48.))
                        .text_right()
                        .text_size(px(12.)),
                    )
            }),
    )
}

fn is_visible(bounds: Bounds<Pixels>, window: &Window) -> bool {
    !window.content_mask().bounds.intersect(&bounds).is_empty()
}

fn chart_hitbox(bounds: Bounds<Pixels>, window: &mut Window, _: &mut App) -> Option<Hitbox> {
    is_visible(bounds, window).then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal))
}

fn hover_index(
    hitbox: Hitbox,
    window: &mut Window,
    pick: impl Fn(Point<Pixels>) -> Option<usize> + 'static,
) -> Option<usize> {
    let active = if hitbox.is_hovered(window) {
        pick(window.mouse_position())
    } else {
        None
    };
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, _| {
        if phase.bubble() {
            let next = if hitbox.is_hovered(window) {
                pick(event.position)
            } else {
                None
            };
            if next != active {
                window.refresh();
            }
        }
    });
    active
}

fn paint_color(color: u32) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8((color >> 16) as u8, (color >> 8) as u8, color as u8, 255);
    paint
}

fn text_line(text: &str, color: u32, font_size: f32, window: &Window) -> gpui::ShapedLine {
    tinted_line(text, color, font_size, 1., window)
}

fn tint(color: u32, alpha: f32) -> gpui::Rgba {
    gpui::Rgba {
        a: alpha,
        ..rgb(color)
    }
}

fn tinted_line(
    text: &str,
    color: u32,
    font_size: f32,
    alpha: f32,
    window: &Window,
) -> gpui::ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: window.text_style().font(),
        color: tint(color, alpha).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(text.to_owned().into(), px(font_size), &[run], None)
}

fn label(text: &str, anchor: Point<Pixels>, color: u32, window: &mut Window, cx: &mut App) {
    let line = text_line(text, color, 11., window);
    let origin = point(anchor.x - line.width / 2., anchor.y);
    let _ = line.paint(origin, px(15.), window, cx);
}

#[derive(Clone, Copy)]
pub struct HoverMotion {
    pub enabled: bool,
    pub blur: f32,
}

struct HoverTrack<T> {
    position: Tween<T>,
    blur: MotionBlur,
}

struct HoverState {
    last: Option<usize>,
    fade: Tween<f32>,
}

impl HoverState {
    fn sample(&mut self, active: Option<usize>, enabled: bool, now: Instant) -> (f32, bool) {
        let (alpha, running) =
            self.fade
                .retarget(f32::from(active.is_some()), enabled, CONTROL, now);
        self.last = active.or(self.last.filter(|_| alpha > 0.));
        (alpha, running)
    }
}

#[derive(Clone, Copy)]
struct Hover {
    motion: HoverMotion,
    index: Option<usize>,
    alpha: f32,
}

impl HoverMotion {
    fn hover(self, active: Option<usize>, window: &mut Window) -> Hover {
        let now = Instant::now();
        window.with_global_id("chart-hover".into(), |id, window| {
            window.with_element_state(id, |state: Option<HoverState>, window| {
                let mut state = state.unwrap_or_else(|| HoverState {
                    last: None,
                    fade: Tween::new(0., now),
                });
                let (alpha, running) = state.sample(active, self.enabled, now);
                if running {
                    window.request_animation_frame();
                }
                (
                    Hover {
                        motion: self,
                        index: state.last,
                        alpha,
                    },
                    state,
                )
            })
        })
    }

    fn emphasis(self, index: usize, selected: bool, initial: bool, window: &mut Window) -> f32 {
        window.with_global_id(("chart-emphasis", index).into(), |id, window| {
            window.with_element_state(id, |state: Option<Tween<f32>>, window| {
                let mut tween =
                    state.unwrap_or_else(|| Tween::new(f32::from(initial), Instant::now()));
                let strength = tween.render(f32::from(selected), self.enabled, CONTROL, window);
                (strength, tween)
            })
        })
    }

    fn track<T: Blend + 'static>(
        self,
        id: impl Into<ElementId>,
        origin: Point<Pixels>,
        target: T,
        project: impl FnOnce(T) -> Point<Pixels>,
        window: &mut Window,
    ) -> (Point<Pixels>, Point<Pixels>) {
        if !self.enabled {
            return (project(target), Point::default());
        }
        let now = Instant::now();
        window.with_global_id(id.into(), |id, window| {
            window.with_element_state(id, |track: Option<HoverTrack<T>>, window| {
                let mut track = track.unwrap_or_else(|| HoverTrack {
                    position: Tween::new(target, now),
                    blur: MotionBlur::default(),
                });
                let (progress, moving) = track.position.retarget(target, true, CONTROL, now);
                let position = project(progress);
                let trail = track.blur.sample(position - origin, self.blur, now);
                if moving || !trail.is_zero() {
                    window.request_animation_frame();
                }
                ((position, trail), track)
            })
        })
    }
}

impl Hover {
    fn marker<T: Blend + 'static>(
        self,
        index: usize,
        bounds: Bounds<Pixels>,
        target: T,
        project: impl FnOnce(T) -> Point<Pixels>,
        color: u32,
        theme: Theme,
        window: &mut Window,
    ) {
        let (center, trail) = self.motion.track(
            ("chart-marker", index),
            bounds.origin,
            target,
            project,
            window,
        );
        let halo = px(6. + 5. * self.alpha);
        window.paint_quad(quad(
            Bounds::new(center - point(halo, halo), size(halo * 2., halo * 2.)),
            halo,
            tint(color, 0.2 * self.alpha),
            px(0.),
            gpui::transparent_black(),
            BorderStyle::default(),
        ));
        window.paint_motion_blur(bounds, trail, |window| {
            window.paint_quad(quad(
                Bounds::new(center - point(px(5.), px(5.)), size(px(10.), px(10.))),
                px(5.),
                tint(color, self.alpha),
                px(2.),
                tint(theme.panel, self.alpha),
                BorderStyle::default(),
            ));
        });
    }
}

fn tooltip(
    bounds: Bounds<Pixels>,
    anchor: Point<Pixels>,
    title: &str,
    rows: &[(String, u32)],
    theme: Theme,
    hover: Hover,
    window: &mut Window,
    cx: &mut App,
) {
    let alpha = hover.alpha;
    let title = tinted_line(title, theme.ink, 12., alpha, window);
    let lines: Vec<_> = rows
        .iter()
        .map(|(text, color)| (tinted_line(text, theme.text, 11., alpha, window), *color))
        .collect();
    let width = lines
        .iter()
        .map(|(line, _)| line.width + px(14.))
        .fold(title.width, Pixels::max)
        + px(20.);
    let height = px(25. + rows.len() as f32 * 16.);
    let mask = window.content_mask().bounds.intersect(&bounds);
    if mask.size.width < width || mask.size.height < height {
        return;
    }
    let clamp = |position: Point<Pixels>| {
        point(
            position.x.clamp(mask.left(), mask.right() - width),
            position.y.clamp(mask.top(), mask.bottom() - height),
        )
    };
    let target = clamp(anchor + point(px(10.), -height - px(8.)));
    let (origin, trail) = hover.motion.track(
        "chart-tooltip",
        bounds.origin,
        target - bounds.origin,
        |offset| bounds.origin + offset,
        window,
    );
    let Point { x, y } = clamp(origin + point(px(0.), px(5. * (1. - alpha))));
    let box_bounds = Bounds::new(point(x, y), size(width, height));
    window.paint_motion_blur(bounds, trail, |window| {
        window.paint_quad(quad(
            box_bounds,
            px(8.),
            tint(theme.panel, alpha),
            px(1.),
            tint(theme.edge, alpha),
            BorderStyle::default(),
        ));
    });
    let _ = title.paint(point(x + px(10.), y + px(5.)), px(16.), window, cx);
    for (index, (line, color)) in lines.into_iter().enumerate() {
        let top = y + px(22. + index as f32 * 16.);
        window.paint_quad(quad(
            Bounds::new(point(x + px(10.), top + px(5.)), size(px(7.), px(7.))),
            px(2.),
            tint(color, alpha),
            px(0.),
            gpui::transparent_black(),
            BorderStyle::default(),
        ));
        let _ = line.paint(point(x + px(24.), top), px(15.), window, cx);
    }
}

pub fn maximum<const N: usize>(values: [f32; N]) -> (usize, f32) {
    values
        .into_iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_reverses_without_flashing_and_releases_the_last_index() {
        let now = Instant::now();
        let mut state = HoverState {
            last: None,
            fade: Tween::new(0., now),
        };
        assert_eq!(state.sample(Some(1), true, now), (0., true));
        let mid = now + CONTROL / 2;
        let alpha = state.sample(None, true, mid).0;
        assert!(alpha > 0. && alpha < 1.);
        assert_eq!(state.last, Some(1));
        assert_eq!(state.sample(Some(2), true, mid).0, alpha);
        assert_eq!(state.last, Some(2));
        assert_eq!(state.sample(None, true, mid + CONTROL), (1., true));
        assert_eq!(state.sample(None, true, mid + CONTROL * 2), (0., false));
        assert_eq!(state.last, None);
        assert_eq!(state.sample(Some(0), false, mid + CONTROL * 3), (1., false));
        assert_eq!(state.sample(None, false, mid + CONTROL * 3), (0., false));
        assert_eq!(state.last, None);
    }
}
