use super::{
    BROWSERS, ChartColors, ChartData, ChartRaster, DEVICES, HoverMotion, MONTHS, chart_hitbox,
    hover_index, label, maximum, paint_color, tooltip,
};
use crate::theme::{Theme, mix};
use gpui::{
    App, BorderStyle, Bounds, Div, Hitbox, Pixels, Point, Window, canvas, div, fill, point,
    prelude::*, px, quad, rgb, size,
};
use resvg::tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, PathBuilder, Pixmap,
    Point as RasterPoint, SpreadMode, Stroke, Transform,
};

const BOUNDARIES: [&str; 7] = ["0", "5", "10", "15", "20", "25", "30"];

pub enum Cartesian {
    Area {
        outline: ChartRaster,
        fill: ChartRaster,
    },
    Line(ChartRaster, Option<CardSeries>),
    Columns(Option<CardSeries>),
    Histogram,
}

#[derive(Clone, Copy)]
pub struct CardSeries {
    pub id: &'static str,
    pub labels: &'static [&'static str],
    pub values: &'static [f32],
    pub ceiling: f32,
    pub unit: &'static str,
}

#[derive(Clone, Copy)]
struct Plot {
    bounds: Bounds<Pixels>,
    slots: usize,
    maximum: f32,
}

impl Plot {
    fn new(bounds: Bounds<Pixels>, slots: usize, maximum: f32, histogram: bool) -> Self {
        let left = if histogram { 30. } else { 7. };
        Self {
            bounds: Bounds::new(
                bounds.origin + point(px(left), px(10.)),
                size(
                    bounds.size.width - px(left + 7.),
                    bounds.size.height - px(39.),
                ),
            ),
            slots,
            maximum,
        }
    }

    fn step(self) -> Pixels {
        self.bounds.size.width / self.slots as f32
    }

    fn x(self, slot: f32) -> Pixels {
        self.bounds.left() + self.step() * slot
    }

    fn y(self, value: f32) -> Pixels {
        self.bounds.bottom() - self.bounds.size.height * (value / self.maximum)
    }

    fn pick(self, position: Point<Pixels>) -> Option<usize> {
        self.bounds
            .contains(&position)
            .then(|| ((position.x - self.bounds.left()) / self.step()).floor() as usize)
            .filter(|&index| index < self.slots)
    }

    fn points(self, values: &[f32]) -> Vec<RasterPoint> {
        values
            .iter()
            .enumerate()
            .map(|(i, &value)| {
                RasterPoint::from_xy(
                    (self.step() * (i as f32 + 0.5)).into(),
                    (self.y(value) - self.bounds.top()).into(),
                )
            })
            .collect()
    }

    fn curve_point(self, values: &[f32], index: f32) -> Point<Pixels> {
        let left = (index as usize).min(values.len() - 2);
        let t = index - left as f32;
        let [y0, y1, y2, y3] = curve_segment(|i| self.y(values[i]).into(), values.len(), left);
        let u = 1. - t;
        let y = u.powi(3) * y0 + 3. * u * t * (u * y1 + t * y2) + t.powi(3) * y3;
        point(self.x(index + 0.5), px(y))
    }
}

impl Cartesian {
    fn card_series(&self) -> Option<CardSeries> {
        match self {
            Self::Line(_, series) | Self::Columns(series) => *series,
            _ => None,
        }
    }

    pub fn render(
        self,
        colors: ChartColors,
        theme: Theme,
        motion: HoverMotion,
        data: ChartData,
    ) -> Div {
        let card_series = self.card_series();
        let id = card_series.map_or_else(
            || match self {
                Self::Area { .. } => "chart-area",
                Self::Line(..) => "chart-line",
                Self::Columns(_) => "chart-columns",
                Self::Histogram => "chart-histogram",
            },
            |series| series.id,
        );
        div().child(
            canvas(chart_hitbox, move |bounds, hitbox, window, cx| {
                if let Some(hitbox) = hitbox {
                    window.with_global_id(id.into(), |_, window| {
                        self.paint(bounds, hitbox, colors, theme, motion, data, window, cx);
                    });
                }
            })
            .w_full()
            .h(px(if card_series.is_some() { 110. } else { 192. })),
        )
    }

    fn paint(
        &self,
        bounds: Bounds<Pixels>,
        hitbox: Hitbox,
        colors: ChartColors,
        theme: Theme,
        motion: HoverMotion,
        data: ChartData,
        window: &mut Window,
        cx: &mut App,
    ) {
        let histogram = matches!(self, Self::Histogram);
        let card_series = self.card_series();
        let (slots, ceiling) = card_series.map_or_else(
            || match self {
                Self::Area { .. } => (MONTHS.len(), 520.),
                Self::Line(..) => (MONTHS.len(), 340.),
                Self::Columns(_) => (BROWSERS.len(), 320.),
                Self::Histogram => (data.histogram.len(), 32.),
            },
            |series| (series.values.len(), series.ceiling),
        );
        let plot = Plot::new(bounds, slots, ceiling, histogram);
        let active = hover_index(hitbox, window, move |position| plot.pick(position));
        let hover = motion.hover(active, window);

        let grid = mix(theme.panel, theme.border, 0.7);
        let divisions = if card_series.is_some() { 2 } else { 4 };
        for index in 0..=divisions {
            let y =
                plot.bounds.bottom() - plot.bounds.size.height * (index as f32 / divisions as f32);
            let rule = fill(
                Bounds::new(
                    point(plot.bounds.left(), y),
                    size(plot.bounds.size.width, px(1.)),
                ),
                rgb(grid),
            );
            if card_series.is_some() || !matches!(self, Self::Line(..)) {
                window.paint_unblurred_quad(rule);
            } else {
                window.paint_quad(rule);
            }
            if histogram {
                label(
                    &(index * 8).to_string(),
                    point(plot.bounds.left() - px(16.), y - px(8.)),
                    theme.muted,
                    window,
                    cx,
                );
            }
        }
        let label_y = plot.bounds.bottom() + px(9.);
        match self {
            Self::Area { outline: cache, .. } | Self::Line(cache, _) => {
                let stacked = matches!(self, Self::Area { .. });
                let desktop = if stacked {
                    data.device_totals()
                } else {
                    data.desktop
                };
                let (labels, series, unit) = card_series
                    .map_or((&MONTHS[..], &desktop[..], DEVICES[0]), |series| {
                        (series.labels, series.values, series.unit)
                    });
                let bottom = stacked.then_some(data.mobile);
                if let Self::Area { fill, .. } = self {
                    fill.paint(
                        plot.bounds,
                        colors,
                        theme,
                        data,
                        window,
                        |pixmap, transform| {
                            draw_area_fill(pixmap, transform, plot, colors, series, data.mobile);
                        },
                    );
                }
                cache.paint(
                    plot.bounds,
                    colors,
                    theme,
                    data,
                    window,
                    |pixmap, transform| {
                        draw_trend(pixmap, transform, plot, colors, series, bottom);
                    },
                );
                for (index, &text) in labels.iter().enumerate() {
                    label(
                        text,
                        point(plot.x(index as f32 + 0.5), label_y),
                        theme.muted,
                        window,
                        cx,
                    );
                }
                if let Some(i) = hover.index {
                    let mut values = vec![(
                        format!(
                            "{unit} · {:.0}",
                            if stacked { data.desktop[i] } else { series[i] }
                        ),
                        colors[0],
                    )];
                    if stacked {
                        hover.marker(
                            1,
                            bounds,
                            i as f32,
                            |index| plot.curve_point(&data.mobile, index),
                            colors[1],
                            theme,
                            window,
                        );
                        values.push((format!("{} · {:.0}", DEVICES[1], data.mobile[i]), colors[1]));
                    }
                    let anchor = plot.curve_point(series, i as f32);
                    hover.marker(
                        0,
                        bounds,
                        i as f32,
                        |index| plot.curve_point(series, index),
                        colors[0],
                        theme,
                        window,
                    );
                    tooltip(bounds, anchor, labels[i], &values, theme, hover, window, cx);
                }
            }
            Self::Columns(_) => {
                let browsers = BROWSERS.map(|(name, _)| name);
                let (labels, values, unit) = card_series.map_or(
                    (&browsers[..], &data.browsers[..], "Посещения"),
                    |series| (series.labels, series.values, series.unit),
                );
                let default_bar = if card_series.is_some() {
                    values.len() - 1
                } else {
                    maximum(data.browsers).0
                };
                let active_bar = active.unwrap_or(default_bar);
                let color_at = |index| {
                    if card_series.is_some() {
                        colors[0]
                    } else {
                        colors[index]
                    }
                };
                let width = (plot.step() * 0.67).min(px(59.));
                for (index, (&name, &value)) in labels.iter().zip(values).enumerate() {
                    let x = plot.x(index as f32 + 0.5);
                    let y = plot.y(value);
                    let color = color_at(index);
                    let t =
                        motion.emphasis(index, index == active_bar, index == default_bar, window);
                    let bar = Bounds::new(
                        point(x - width / 2., y),
                        size(width, plot.bounds.bottom() - y),
                    );
                    window.paint_quad(quad(
                        bar,
                        px(if card_series.is_some() { 4. } else { 7. }),
                        rgb(mix(color, theme.panel, 0.32 * t)),
                        px(1.5 * t),
                        rgb(color),
                        if t > 0. {
                            BorderStyle::Dashed
                        } else {
                            BorderStyle::default()
                        },
                    ));
                    label(name, point(x, label_y), theme.muted, window, cx);
                }
                if let Some(i) = hover.index {
                    let value = values[i];
                    tooltip(
                        bounds,
                        point(plot.x(i as f32 + 0.5), plot.y(value)),
                        labels[i],
                        &[(format!("{unit} · {value:.0}"), color_at(i))],
                        theme,
                        hover,
                        window,
                        cx,
                    );
                }
            }
            Self::Histogram => {
                for (index, text) in BOUNDARIES.into_iter().enumerate() {
                    label(
                        text,
                        point(plot.x(index as f32), label_y),
                        theme.muted,
                        window,
                        cx,
                    );
                }
                for (index, value) in data.histogram.into_iter().enumerate() {
                    let y = plot.y(value);
                    let bar = Bounds::new(
                        point(plot.x(index as f32), y),
                        size(plot.step() - px(1.), plot.bounds.bottom() - y),
                    );
                    let t = motion.emphasis(index, active == Some(index), false, window);
                    let color = mix(colors[1], theme.panel, 0.15 * (1. - t));
                    window.paint_quad(quad(
                        bar,
                        px(2.),
                        rgb(color),
                        px(0.),
                        gpui::transparent_black(),
                        BorderStyle::default(),
                    ));
                }
                if let Some(i) = hover.index {
                    let range = format!("{}–{} мин", BOUNDARIES[i], BOUNDARIES[i + 1]);
                    tooltip(
                        bounds,
                        point(plot.x(i as f32 + 0.5), plot.y(data.histogram[i])),
                        &range,
                        &[(format!("Сессии · {:.0}", data.histogram[i]), colors[1])],
                        theme,
                        hover,
                        window,
                        cx,
                    );
                }
            }
        }
    }
}

fn draw_trend(
    pixmap: &mut Pixmap,
    transform: Transform,
    plot: Plot,
    colors: ChartColors,
    series: &[f32],
    lower_series: Option<[f32; 6]>,
) {
    let values = plot.points(series);
    if let Some(lower_series) = lower_series {
        let mobile = plot.points(&lower_series);
        stroke_curve(pixmap, &mobile, colors[1], transform);
        stroke_curve(pixmap, &values, colors[0], transform);
    } else {
        stroke_curve(pixmap, &values, colors[0], transform);
        for point in values {
            if let Some(dot) = PathBuilder::from_circle(point.x, point.y, 3.) {
                pixmap.fill_path(
                    &dot,
                    &paint_color(colors[0]),
                    FillRule::Winding,
                    transform,
                    None,
                );
            }
        }
    }
}

fn draw_area_fill(
    pixmap: &mut Pixmap,
    transform: Transform,
    plot: Plot,
    colors: ChartColors,
    series: &[f32],
    lower_series: [f32; 6],
) {
    let top = plot.points(series);
    let lower = plot.points(&lower_series);
    let bottom = f32::from(plot.bounds.size.height);
    let baseline = [
        RasterPoint::from_xy(lower[0].x, bottom),
        RasterPoint::from_xy(lower[lower.len() - 1].x, bottom),
    ];
    for (path, color) in [
        (band_path(&lower, &baseline), colors[1]),
        (band_path(&top, &lower), colors[0]),
    ] {
        let mut paint = paint_color(color);
        let shade =
            |alpha| Color::from_rgba8((color >> 16) as u8, (color >> 8) as u8, color as u8, alpha);
        paint.shader = LinearGradient::new(
            RasterPoint::from_xy(0., 0.),
            RasterPoint::from_xy(0., bottom),
            vec![
                GradientStop::new(0.05, shade(126)),
                GradientStop::new(0.96, shade(20)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .expect("positive plot height");
        if let Some(path) = path {
            pixmap.fill_path(&path, &paint, FillRule::Winding, transform, None);
        }
    }
}

fn stroke_curve(pixmap: &mut Pixmap, points: &[RasterPoint], color: u32, transform: Transform) {
    let mut path = PathBuilder::new();
    path.move_to(points[0].x, points[0].y);
    append_curve(&mut path, points);
    if let Some(path) = path.finish() {
        let stroke = Stroke {
            width: 2.,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint_color(color), &stroke, transform, None);
    }
}

fn band_path(top: &[RasterPoint], bottom: &[RasterPoint]) -> Option<resvg::tiny_skia::Path> {
    let mut path = PathBuilder::new();
    path.move_to(top[0].x, top[0].y);
    append_curve(&mut path, top);
    let bottom: Vec<_> = bottom.iter().rev().copied().collect();
    path.line_to(bottom[0].x, bottom[0].y);
    append_curve(&mut path, &bottom);
    path.close();
    path.finish()
}

// The points are evenly spaced. A monotone cubic keeps every curve inside its data range.
fn append_curve(path: &mut PathBuilder, points: &[RasterPoint]) {
    for (index, pair) in points.windows(2).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        let dx = (b.x - a.x) / 3.;
        let [_, y1, y2, y3] = curve_segment(|i| points[i].y, points.len(), index);
        path.cubic_to(a.x + dx, y1, b.x - dx, y2, b.x, y3);
    }
}

pub fn curve_segment(y: impl Fn(usize) -> f32, len: usize, left: usize) -> [f32; 4] {
    let slope = |index: usize| y(index + 1) - y(index);
    let tangent = |index: usize| match index {
        0 => slope(0),
        last if last + 1 == len => slope(last - 1),
        _ => {
            let (before, after) = (slope(index - 1), slope(index));
            if before * after > 0. {
                2. * before * after / (before + after)
            } else {
                0.
            }
        }
    };
    let (a, b) = (y(left), y(left + 1));
    [a, a + tangent(left) / 3., b - tangent(left + 1) / 3., b]
}
