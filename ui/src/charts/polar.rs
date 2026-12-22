use super::{
    CHANNELS, ChartColors, ChartData, ChartRaster, DEVICES, HoverMotion, MONTHS, REGIONS,
    VISITOR_GOAL, chart_hitbox, hover_index, label, paint_color, text_line, tooltip,
};
use crate::theme::Theme;
use gpui::{
    App, Bounds, Div, Hitbox, Pixels, Point, Window, canvas, div, fill, point, prelude::*, px, rgb,
    size,
};
use resvg::tiny_skia::{
    BlendMode, FillRule, LineCap, LineJoin, PathBuilder, Pixmap, Point as RasterPoint, Stroke,
    Transform,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const SIDE: f32 = 176.;
const CENTER: f32 = SIDE / 2.;
const PIE_RADIUS: f32 = 76.;
const PIE_INNER: f32 = 49.;
const SECTOR_GAP: f32 = 2.;
const RADAR_RADIUS: f32 = 70.;
const RINGS_START: f32 = -FRAC_PI_2;
const RINGS_SWEEP: f32 = TAU * 0.82;

pub enum Polar {
    Pie(ChartRaster),
    Donut(ChartRaster),
    Radar {
        outline: ChartRaster,
        background: ChartRaster,
    },
    Rings(ChartRaster),
    LabeledRings(ChartRaster),
    Gauge(ChartRaster),
    WideGauge(ChartRaster),
    StackedGauge(ChartRaster),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pie,
    Donut,
    Radar,
    Rings,
    LabeledRings,
    Gauge,
    WideGauge,
    StackedGauge,
}

impl Polar {
    pub fn render(
        self,
        colors: ChartColors,
        theme: Theme,
        motion: HoverMotion,
        data: ChartData,
    ) -> Div {
        let (kind, cache, radar_background) = match self {
            Self::Pie(cache) => (Kind::Pie, cache, None),
            Self::Donut(cache) => (Kind::Donut, cache, None),
            Self::Radar {
                outline,
                background,
            } => (Kind::Radar, outline, Some(background)),
            Self::Rings(cache) => (Kind::Rings, cache, None),
            Self::LabeledRings(cache) => (Kind::LabeledRings, cache, None),
            Self::Gauge(cache) => (Kind::Gauge, cache, None),
            Self::WideGauge(cache) => (Kind::WideGauge, cache, None),
            Self::StackedGauge(cache) => (Kind::StackedGauge, cache, None),
        };
        div().child(
            canvas(chart_hitbox, move |bounds, hitbox, window, cx| {
                if let Some(hitbox) = hitbox {
                    let center = bounds.center()
                        + point(
                            px(if kind == Kind::LabeledRings { 32. } else { 0. }),
                            px(0.),
                        );
                    let graphic = Bounds::new(
                        center - point(px(CENTER), px(CENTER)),
                        size(px(SIDE), px(SIDE)),
                    );
                    if let Some(background) = radar_background {
                        background.paint(
                            graphic,
                            colors,
                            theme,
                            data,
                            window,
                            |pixmap, transform| {
                                draw_radar_background(
                                    pixmap,
                                    transform,
                                    colors[0],
                                    theme,
                                    data.desktop,
                                );
                            },
                        );
                    }
                    if kind.band_count() == 0 {
                        cache.paint(graphic, colors, theme, data, window, |pixmap, transform| {
                            kind.draw(pixmap, transform, colors, data);
                        });
                    }
                    window.with_global_id(("polar-chart", kind as usize).into(), |_, window| {
                        kind.paint_details(
                            bounds, center, hitbox, colors, theme, motion, data, window, cx,
                        );
                    });
                }
            })
            .h(px(192.))
            .w_full(),
        )
    }
}

impl Kind {
    fn draw(self, pixmap: &mut Pixmap, transform: Transform, colors: ChartColors, data: ChartData) {
        match self {
            Self::Pie | Self::Donut => draw_sectors(
                pixmap,
                transform,
                self == Self::Donut,
                colors,
                data.channels,
            ),
            Self::Radar => draw_radar_outline(pixmap, transform, colors[0], data.desktop),
            _ => unreachable!("bands are drawn directly"),
        }
    }

    fn band_count(self) -> usize {
        match self {
            Self::Rings | Self::LabeledRings => REGIONS.len(),
            Self::StackedGauge => 2,
            Self::Gauge | Self::WideGauge => 1,
            _ => 0,
        }
    }

    // Hit testing uses the resting geometry so animation cannot move the target away.
    fn band(self, i: usize, data: ChartData) -> (Arc, Option<Arc>, usize) {
        let center = RasterPoint::from_xy(CENTER, CENTER);
        match self {
            Self::Rings | Self::LabeledRings => {
                let track = Arc {
                    center,
                    radius: ring_radius(i),
                    width: 9.,
                    start: RINGS_START,
                    sweep: RINGS_SWEEP,
                };
                (track.portion(0., data.regions[i] / 100.), Some(track), i)
            }
            Self::Gauge | Self::WideGauge => {
                let (radius, width, start, sweep, value) = self.gauge(data);
                let track = Arc {
                    center,
                    radius,
                    width,
                    start,
                    sweep,
                };
                (
                    track.portion(0., value),
                    Some(track),
                    usize::from(self == Self::Gauge),
                )
            }
            Self::StackedGauge => {
                let arc = Arc {
                    center: RasterPoint::from_xy(CENTER, CENTER + 26.),
                    radius: 70.,
                    width: 21.,
                    start: PI,
                    sweep: PI,
                };
                let split = stacked_fraction(data.device_visitors);
                let band = if i == 0 {
                    arc.portion(0., split - 0.054)
                } else {
                    arc.portion(split + 0.054, 1.)
                };
                (band, None, i)
            }
            _ => unreachable!("only radial bars have bands"),
        }
    }

    fn animated_band(self, mut arc: Arc, i: usize, emphasis: &[f32; 4]) -> Arc {
        match self {
            Self::Rings | Self::LabeledRings => {
                // Both sides of a gap move by the same amount, even mid-transition.
                let outer = i.checked_sub(1).map_or(0., |j| emphasis[j]);
                let inner = emphasis.get(i + 1).copied().unwrap_or(0.);
                let grow_out = 1.5 * (emphasis[i] - outer);
                let grow_in = 1.5 * (emphasis[i] - inner);
                arc.radius += (grow_out - grow_in) / 2.;
                arc.width += grow_out + grow_in;
            }
            Self::StackedGauge => {
                // The cap radii have a constant sum, keeping the split open.
                arc.width += 3.5 * (emphasis[i] - emphasis[1 - i]);
            }
            Self::Gauge | Self::WideGauge => arc.width += 2.5 * emphasis[i],
            _ => {}
        }
        arc
    }

    fn paint_details(
        self,
        bounds: Bounds<Pixels>,
        center: Point<Pixels>,
        hitbox: Hitbox,
        colors: ChartColors,
        theme: Theme,
        motion: HoverMotion,
        data: ChartData,
        window: &mut Window,
        cx: &mut App,
    ) {
        let active = hover_index(hitbox, window, move |position| {
            self.pick(center, position, data)
        });
        let hover = motion.hover(active, window);
        let mut emphasis = [0.; 4];
        for (i, t) in emphasis.iter_mut().enumerate().take(self.band_count()) {
            *t = motion.emphasis(i, active == Some(i), false, window);
        }
        for i in 0..self.band_count() {
            let (band, track, color) = self.band(i, data);
            if let Some(track) = track {
                self.animated_band(track, i, &emphasis)
                    .paint(center, theme.raised, window);
            }
            let accent = crate::theme::mix(colors[color], theme.ink, 0.18 * emphasis[i]);
            self.animated_band(band, i, &emphasis)
                .paint(center, accent, window);
        }
        match self {
            Self::Radar => {
                for (index, name) in MONTHS.into_iter().enumerate() {
                    let (x, y) = radial_offset(88., axis_angle(index));
                    label(
                        name,
                        center + point(px(x), px(y - 7.)),
                        theme.muted,
                        window,
                        cx,
                    );
                }
            }
            Self::LabeledRings => {
                for (index, (name, _)) in REGIONS.into_iter().enumerate() {
                    let y = center.y - px(ring_radius(index));
                    let guide = Bounds::new(point(center.x - px(24.), y), size(px(15.), px(1.)));
                    window.paint_quad(fill(guide, rgb(colors[index])));
                    let line = text_line(name, theme.muted, 11., window);
                    let _ = line.paint(
                        point(center.x - px(31.) - line.width, y - px(7.)),
                        px(15.),
                        window,
                        cx,
                    );
                }
            }
            Self::Donut => center_text(
                center,
                &group_number(data.channels.iter().sum()),
                "посещений",
                theme,
                window,
                cx,
            ),
            Self::Gauge => center_text(
                center,
                &format!("{:.0}%", data.tasks),
                "выполнено",
                theme,
                window,
                cx,
            ),
            Self::WideGauge => center_text(
                center,
                &group_number(data.goal_visitors),
                "посещений",
                theme,
                window,
                cx,
            ),
            Self::StackedGauge => center_text(
                center + point(px(0.), px(22.)),
                &group_number(data.device_visitors.iter().sum()),
                "посещений",
                theme,
                window,
                cx,
            ),
            Self::Pie | Self::Rings => {}
        }

        if matches!(self, Self::Pie | Self::Donut) {
            for i in 0..data.channels.len() {
                let t = motion.emphasis(i, active == Some(i), false, window);
                if t > 0. {
                    self.highlight_sector(center, i, data, colors, t, window);
                }
            }
        }
        let Some(index) = hover.index else {
            return;
        };
        let (name, detail, color, anchor) = match self {
            Self::Pie | Self::Donut => {
                let (name, value) = (CHANNELS[index].0, data.channels[index]);
                let start: f32 = data.channels[..index].iter().sum();
                let total: f32 = data.channels.iter().sum();
                let angle = -FRAC_PI_2 + TAU * (start + value / 2.) / total;
                let (x, y) = radial_offset(68., angle);
                (
                    name,
                    format!("{} · {:.0}%", group_number(value), value * 100. / total),
                    colors[index],
                    center + point(px(x), px(y)),
                )
            }
            Self::Radar => {
                let value = data.desktop[index];
                let (x, y) = radial_offset(RADAR_RADIUS * value / 320., axis_angle(index));
                let anchor = center + point(px(x), px(y));
                hover.marker(
                    0,
                    bounds,
                    anchor - bounds.origin,
                    |offset| bounds.origin + offset,
                    colors[0],
                    theme,
                    window,
                );
                (
                    MONTHS[index],
                    format!("Посещения · {value:.0}"),
                    colors[0],
                    anchor,
                )
            }
            Self::Rings | Self::LabeledRings => {
                let (name, value) = (REGIONS[index].0, data.regions[index]);
                let (x, y) =
                    radial_offset(ring_radius(index), RINGS_START + RINGS_SWEEP * value / 100.);
                (
                    name,
                    format!("Выполнено · {value:.0}%"),
                    colors[index],
                    center + point(px(x), px(y)),
                )
            }
            Self::StackedGauge => {
                let split = stacked_fraction(data.device_visitors);
                let (x, y) = radial_offset(
                    70.,
                    PI + PI
                        * if index == 0 {
                            split / 2.
                        } else {
                            (1. + split) / 2.
                        },
                );
                (
                    DEVICES[index],
                    format!("Посещения · {}", group_number(data.device_visitors[index])),
                    colors[index],
                    center + point(px(x), px(y + 26.)),
                )
            }
            Self::Gauge | Self::WideGauge => {
                let (radius, _, start, sweep, value) = self.gauge(data);
                let (x, y) = radial_offset(radius, start + sweep * value);
                let (title, detail, color) = if self == Self::Gauge {
                    (
                        "Задачи",
                        format!("Выполнено · {:.0}%", data.tasks),
                        colors[1],
                    )
                } else {
                    (
                        "Посещения",
                        format!(
                            "{} из {}",
                            group_number(data.goal_visitors),
                            group_number(VISITOR_GOAL)
                        ),
                        colors[0],
                    )
                };
                (title, detail, color, center + point(px(x), px(y)))
            }
        };
        tooltip(
            bounds,
            anchor,
            name,
            &[(detail, color)],
            theme,
            hover,
            window,
            cx,
        );
    }

    fn gauge(self, data: ChartData) -> (f32, f32, f32, f32, f32) {
        if self == Self::Gauge {
            (65., 11., 0.75 * PI, 1.5 * PI, data.tasks / 100.)
        } else {
            (
                63.,
                22.,
                0.86 * PI,
                1.28 * PI,
                data.goal_visitors / VISITOR_GOAL,
            )
        }
    }

    fn highlight_sector(
        self,
        center: Point<Pixels>,
        i: usize,
        data: ChartData,
        colors: ChartColors,
        t: f32,
        window: &mut Window,
    ) {
        let total = data.channels.iter().sum::<f32>();
        if total <= 0. {
            return;
        }
        let start = RINGS_START + TAU * data.channels[..i].iter().sum::<f32>() / total;
        let sweep = TAU * data.channels[i] / total;
        if !sweep.is_finite() || sweep <= 0. {
            return;
        }
        let radius = PIE_RADIUS + 3.;
        let color = colors[i];
        let mut path = gpui::PathBuilder::stroke(px(3.5 * t));
        let steps = (sweep * 18.).ceil().clamp(2., 120.) as usize;
        for step in 0..=steps {
            let angle = start + sweep * step as f32 / steps as f32;
            let (x, y) = radial_offset(radius + t, angle);
            let p = center + point(px(x), px(y));
            if step == 0 {
                path.move_to(p);
            } else {
                path.line_to(p);
            }
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, super::tint(color, t));
        }
    }

    fn pick(
        self,
        center: Point<Pixels>,
        position: Point<Pixels>,
        data: ChartData,
    ) -> Option<usize> {
        let delta = position - center;
        let x = f32::from(delta.x);
        let y = f32::from(delta.y);
        let radius = x.hypot(y);
        let angle = y.atan2(x);
        let turn = (angle - RINGS_START).rem_euclid(TAU);
        match self {
            Self::Pie | Self::Donut => {
                let minimum = if self == Self::Donut { PIE_INNER } else { 2. };
                if !(minimum..=PIE_RADIUS).contains(&radius) {
                    return None;
                }
                let value = turn / TAU * data.channels.iter().sum::<f32>();
                let mut end = 0.;
                data.channels.iter().position(|count| {
                    end += count;
                    value < end
                })
            }
            Self::Radar => (10.0..=RADAR_RADIUS + 8.)
                .contains(&radius)
                .then(|| (turn / TAU * MONTHS.len() as f32).round() as usize % MONTHS.len()),
            _ => (0..self.band_count()).find(|&i| {
                let (band, track, _) = self.band(i, data);
                let target = if matches!(self, Self::Gauge | Self::WideGauge) {
                    track.unwrap_or(band)
                } else {
                    band
                };
                target.contains(x, y)
            }),
        }
    }
}

fn center_text(
    center: Point<Pixels>,
    value: &str,
    caption: &str,
    theme: Theme,
    window: &mut Window,
    cx: &mut App,
) {
    let mut font = window.text_style().font();
    font.weight = gpui::FontWeight::SEMIBOLD;
    let run = gpui::TextRun {
        len: value.len(),
        font,
        color: rgb(theme.ink).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(value.to_owned().into(), px(28.), &[run], None);
    let _ = line.paint(
        point(center.x - line.width / 2., center.y - px(25.)),
        px(32.),
        window,
        cx,
    );
    label(
        caption,
        center + point(px(0.), px(7.)),
        theme.muted,
        window,
        cx,
    );
}

fn group_number(value: f32) -> String {
    let value = value.round() as u32;
    if value < 1000 {
        value.to_string()
    } else {
        format!("{}\u{00a0}{:03}", value / 1000, value % 1000)
    }
}

fn stacked_fraction(values: [f32; 2]) -> f32 {
    values[0] / (values[0] + values[1])
}

fn ring_radius(index: usize) -> f32 {
    74. - index as f32 * 14.
}

fn axis_angle(index: usize) -> f32 {
    -FRAC_PI_2 + TAU * index as f32 / MONTHS.len() as f32
}

fn radial_offset(radius: f32, angle: f32) -> (f32, f32) {
    (radius * angle.cos(), radius * angle.sin())
}

fn draw_sectors(
    pixmap: &mut Pixmap,
    transform: Transform,
    donut: bool,
    colors: ChartColors,
    values: [f32; 4],
) {
    let total: f32 = values.iter().sum();
    let center = RasterPoint::from_xy(CENTER, CENTER);
    let mut boundaries = [0.; CHANNELS.len()];
    let mut angle = -FRAC_PI_2;
    for (index, (value, color)) in values.into_iter().zip(colors).enumerate() {
        boundaries[index] = angle;
        let end = angle + TAU * value / total;
        let mut sector = PathBuilder::new();
        append_arc(&mut sector, center, PIE_RADIUS, angle, end, true);
        if donut {
            append_arc(&mut sector, center, PIE_INNER, end, angle, false);
        } else {
            sector.line_to(center.x, center.y);
        }
        sector.close();
        if let Some(path) = sector.finish() {
            pixmap.fill_path(
                &path,
                &paint_color(color),
                FillRule::Winding,
                transform,
                None,
            );
        }
        angle = end;
    }

    // Cut pixel-width dividers from a single footprint, including at the inner edge of the ring.
    let mut dividers = PathBuilder::new();
    let inside = if donut { PIE_INNER - 1. } else { 0. };
    for angle in boundaries {
        let (from_x, from_y) = radial_offset(inside, angle);
        let (to_x, to_y) = radial_offset(PIE_RADIUS + 1., angle);
        dividers.move_to(CENTER + from_x, CENTER + from_y);
        dividers.line_to(CENTER + to_x, CENTER + to_y);
    }
    if let Some(path) = dividers.finish() {
        let erase = resvg::tiny_skia::Paint {
            blend_mode: BlendMode::Clear,
            ..Default::default()
        };
        let stroke = Stroke {
            width: SECTOR_GAP,
            line_cap: LineCap::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &erase, &stroke, transform, None);
    }
}

fn radar_points(values: [f32; 6]) -> [RasterPoint; 6] {
    std::array::from_fn(|index| {
        let (x, y) = radial_offset(RADAR_RADIUS * values[index], axis_angle(index));
        RasterPoint::from_xy(CENTER + x, CENTER + y)
    })
}

fn radar_polygon(points: [RasterPoint; 6]) -> resvg::tiny_skia::Path {
    let mut path = PathBuilder::new();
    path.move_to(points[0].x, points[0].y);
    for p in &points[1..] {
        path.line_to(p.x, p.y);
    }
    path.close();
    path.finish().expect("radar polygon contains six vertices")
}

fn draw_radar_background(
    pixmap: &mut Pixmap,
    transform: Transform,
    color: u32,
    theme: Theme,
    visits: [f32; 6],
) {
    let grid = paint_color(theme.border);
    let grid_stroke = Stroke {
        width: 1.,
        ..Stroke::default()
    };
    for level in 1..=4 {
        pixmap.stroke_path(
            &radar_polygon(radar_points([level as f32 / 4.; 6])),
            &grid,
            &grid_stroke,
            transform,
            None,
        );
    }
    for p in radar_points([1.; 6]) {
        let mut ray = PathBuilder::new();
        ray.move_to(CENTER, CENTER);
        ray.line_to(p.x, p.y);
        if let Some(ray) = ray.finish() {
            pixmap.stroke_path(&ray, &grid, &grid_stroke, transform, None);
        }
    }
    let surface = radar_polygon(radar_points(visits.map(|value| value / 320.)));
    let mut shaded = paint_color(color);
    shaded.set_color_rgba8((color >> 16) as u8, (color >> 8) as u8, color as u8, 68);
    pixmap.fill_path(&surface, &shaded, FillRule::Winding, transform, None);
}

fn draw_radar_outline(pixmap: &mut Pixmap, transform: Transform, color: u32, visits: [f32; 6]) {
    let markers = radar_points(visits.map(|value| value / 320.));
    let surface = radar_polygon(markers);
    let stroke = Stroke {
        width: 1.7,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    let paint = paint_color(color);
    pixmap.stroke_path(&surface, &paint, &stroke, transform, None);
    for p in markers {
        if let Some(dot) = PathBuilder::from_circle(p.x, p.y, 3.4) {
            pixmap.fill_path(&dot, &paint, FillRule::Winding, transform, None);
        }
    }
}

#[derive(Clone, Copy)]
struct Arc {
    center: RasterPoint,
    radius: f32,
    width: f32,
    start: f32,
    sweep: f32,
}

impl Arc {
    fn contains(self, x: f32, y: f32) -> bool {
        let x = x - (self.center.x - CENTER);
        let y = y - (self.center.y - CENTER);
        let half = self.width / 2.;
        if (x.hypot(y) - self.radius).abs() > half {
            return false;
        }
        if (y.atan2(x) - self.start).rem_euclid(TAU) <= self.sweep {
            return true;
        }
        [self.start, self.start + self.sweep]
            .into_iter()
            .any(|angle| {
                let (cx, cy) = radial_offset(self.radius, angle);
                (x - cx).hypot(y - cy) <= half
            })
    }

    fn paint(self, center: Point<Pixels>, color: u32, window: &mut Window) {
        if !self.sweep.is_finite() || self.sweep <= 0. {
            return;
        }
        let origin = center + point(px(self.center.x - CENTER), px(self.center.y - CENTER));
        #[cfg(windows)]
        window.paint_rounded_arc(
            origin,
            px(self.radius),
            px(self.width),
            self.start,
            self.sweep,
            rgb(color),
        );
        #[cfg(not(windows))]
        self.paint_path(origin, color, window);
    }

    #[cfg(not(windows))]
    fn paint_path(self, origin: Point<Pixels>, color: u32, window: &mut Window) {
        let at = |radius, angle| {
            let (x, y) = radial_offset(radius, angle);
            origin + point(px(x), px(y))
        };
        let radii = |r| point(px(r), px(r));
        let half = self.width / 2.;
        let outer = self.radius + half;
        let inner = self.radius - half;
        let end = self.start + self.sweep;
        let large = self.sweep > PI;
        let mut path = gpui::PathBuilder::fill();
        path.move_to(at(outer, self.start));
        path.arc_to(radii(outer), px(0.), large, true, at(outer, end));
        path.arc_to(radii(half), px(0.), false, true, at(inner, end));
        path.arc_to(radii(inner), px(0.), large, false, at(inner, self.start));
        path.arc_to(radii(half), px(0.), false, true, at(outer, self.start));
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, rgb(color));
        }
    }

    fn portion(self, from: f32, to: f32) -> Self {
        Self {
            start: self.start + self.sweep * from,
            sweep: self.sweep * (to - from),
            ..self
        }
    }
}

fn append_arc(
    path: &mut PathBuilder,
    center: RasterPoint,
    radius: f32,
    start: f32,
    end: f32,
    move_to: bool,
) {
    let (x, y) = radial_offset(radius, start);
    if move_to {
        path.move_to(center.x + x, center.y + y);
    } else {
        path.line_to(center.x + x, center.y + y);
    }
    let segments = ((end - start).abs() / 0.05).ceil() as u32;
    for index in 1..=segments {
        let angle = start + (end - start) * index as f32 / segments as f32;
        let (x, y) = radial_offset(radius, angle);
        path.line_to(center.x + x, center.y + y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighboring_rings_share_each_moving_gap() {
        let data = ChartData::default();
        for kind in [Kind::Rings, Kind::LabeledRings] {
            for active in 0..4 {
                for step in 0..=10 {
                    let mut emphasis = [0.; 4];
                    emphasis[active] = step as f32 / 10.;
                    emphasis[(active + 1) % 4] = 1. - emphasis[active];
                    let bands: [Arc; 4] = std::array::from_fn(|i| {
                        kind.animated_band(kind.band(i, data).0, i, &emphasis)
                    });
                    for pair in bands.windows(2) {
                        let gap =
                            pair[0].radius - pair[1].radius - (pair[0].width + pair[1].width) / 2.;
                        assert!((gap - 5.).abs() < 0.0001);
                    }
                    if step == 10 {
                        assert!(bands[active].width > 9.);
                        for (i, band) in bands.iter().enumerate() {
                            if i.abs_diff(active) == 1 {
                                assert!(band.width < 9.);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn stacked_hover_keeps_the_split_and_cap_clearance() {
        let data = ChartData::default();
        let kind = Kind::StackedGauge;
        let left = kind.band(0, data).0;
        let right = kind.band(1, data).0;
        for step in 0..=10 {
            let t = step as f32 / 10.;
            let emphasis = [t, 1. - t, 0., 0.];
            let a = kind.animated_band(left, 0, &emphasis);
            let b = kind.animated_band(right, 1, &emphasis);
            assert_eq!((a.sweep, b.start), (left.sweep, right.start));
            let separation = 2. * a.radius * ((b.start - a.start - a.sweep) / 2.).sin();
            assert!(separation - (a.width + b.width) / 2. > 2.);
            assert_eq!(a.width + b.width, 42.);
            assert_eq!(a.width > b.width, t > 0.5);
        }
    }

    #[test]
    fn radial_hover_includes_round_caps_and_skips_gaps() {
        let data = ChartData::default();
        let center = point(px(100.), px(100.));
        for kind in [Kind::Rings, Kind::LabeledRings] {
            for i in 0..kind.band_count() {
                let y = -ring_radius(i);
                assert_eq!(
                    kind.pick(center, center + point(px(-3.), px(y)), data),
                    Some(i)
                );
                assert_eq!(
                    kind.pick(center, center + point(px(0.), px(y + 7.)), data),
                    None
                );
            }
        }
        let kind = Kind::StackedGauge;
        let at = |fraction| {
            let (x, y) = radial_offset(70., PI + PI * fraction);
            center + point(px(x), px(y + 26.))
        };
        let split = stacked_fraction(data.device_visitors);
        assert_eq!(kind.pick(center, at(split), data), None);
        assert_eq!(kind.pick(center, at(split - 0.02), data), Some(0));
        assert_eq!(kind.pick(center, at(split + 0.02), data), Some(1));
    }

    #[test]
    fn gauge_hover_respects_the_track_and_its_gap() {
        let data = ChartData::default();
        let center = point(px(80.), px(90.));
        for kind in [Kind::Gauge, Kind::WideGauge] {
            let (radius, ..) = kind.gauge(data);
            assert_eq!(
                kind.pick(center, center - point(px(0.), px(radius)), data),
                Some(0)
            );
            assert_eq!(
                kind.pick(center, center + point(px(0.), px(radius)), data),
                None
            );
            assert_eq!(kind.pick(center, center, data), None);
        }
    }

    #[test]
    fn sector_separator_keeps_its_width_from_the_inside_to_the_rim() {
        for (donut, distances) in [(false, [12, 40, 70]), (true, [52, 60, 70])] {
            let mut image = Pixmap::new(SIDE as u32, SIDE as u32).unwrap();
            draw_sectors(
                &mut image,
                Transform::identity(),
                donut,
                [0x5571bc, 0x4a815b, 0xbd893d, 0xa75c65, 0],
                ChartData::default().channels,
            );
            for distance in distances {
                let x = CENTER as u32;
                let y = CENTER as u32 - distance;
                let alpha = |x| image.pixel(x, y).unwrap().alpha();
                assert_eq!([alpha(x - 1), alpha(x)], [0, 0]);
                assert_eq!([alpha(x - 2), alpha(x + 1)], [255, 255]);
            }
        }
    }
}
