use crate::{
    feedback::Feedback,
    input::{Input, InputChanged},
    motion::{Blend, STATE_CHANGE, Tween},
    theme::{Theme, Tone, from_hsv, hsv},
    widgets::{col, note, row},
};
use gpui::{
    Bounds, Context, Corners, CursorStyle, DispatchPhase, Div, Entity, FocusHandle, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Rgba, Window, canvas,
    div, fill, linear_color_stop, linear_gradient, point, prelude::*, px, quad, rgb, rgba, size,
};
use std::{cell::Cell, rc::Rc, time::Instant};

#[derive(Clone, Copy, PartialEq)]
struct Color {
    hue: f32,
    saturation: f32,
    value: f32,
    alpha: f32,
}

impl Color {
    fn with_rgba(mut self, rgba: u32) -> Self {
        let (hue, saturation, value) = hsv(rgba >> 8);
        // Keep the previous hue for grays and the previous saturation for black.
        if saturation > 0. {
            self.hue = hue.rem_euclid(360.);
        }
        if value > 0. {
            self.saturation = saturation;
        }
        self.value = value;
        self.alpha = (rgba & 0xff) as f32 / 255.;
        self
    }

    fn rgba(self) -> u32 {
        (from_hsv(self.hue, self.saturation, self.value) << 8) | (self.alpha * 255.).round() as u32
    }
}

impl Blend for Color {
    fn blend(self, target: Self, t: f32) -> Self {
        Self {
            hue: self.hue.blend(target.hue, t),
            saturation: self.saturation.blend(target.saturation, t),
            value: self.value.blend(target.value, t),
            alpha: self.alpha.blend(target.alpha, t),
        }
    }
}

fn parse_hex(text: &str) -> Option<u32> {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    if !matches!(digits.len(), 3 | 4 | 6 | 8) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut rgba = u32::from_str_radix(digits, 16).ok()?;
    if digits.len() <= 4 {
        rgba = (0..digits.len()).rev().fold(0, |expanded, index| {
            (expanded << 8) | (((rgba >> (index * 4)) & 0xf) * 17)
        });
    }
    if matches!(digits.len(), 3 | 6) {
        rgba = (rgba << 8) | 0xff;
    }
    Some(rgba)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Plane,
    Hue,
    Alpha,
}

impl Control {
    fn index(self) -> usize {
        self as usize
    }

    fn track_bounds(self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let margin = px(8.);
        let (y, height) = match self {
            Self::Plane => (bounds.top() + margin, bounds.size.height - margin * 2.),
            _ => (bounds.center().y - px(6.), px(12.)),
        };
        Bounds::new(
            point(bounds.left() + margin, y),
            size((bounds.size.width - margin * 2.).max(px(1.)), height),
        )
    }

    fn at(self, bounds: Bounds<Pixels>, position: Point<Pixels>, mut color: Color) -> Color {
        let track = self.track_bounds(bounds);
        let x = ((position.x - track.left()) / track.size.width).clamp(0., 1.);
        match self {
            Self::Plane => {
                color.saturation = x;
                color.value = 1. - ((position.y - track.top()) / track.size.height).clamp(0., 1.);
            }
            Self::Hue => color.hue = x * 360.,
            Self::Alpha => color.alpha = x,
        }
        color
    }

    fn marker_center(self, bounds: Bounds<Pixels>, color: Color) -> Point<Pixels> {
        let track = self.track_bounds(bounds);
        let (x, y) = match self {
            Self::Plane => (color.saturation, 1. - color.value),
            Self::Hue => (color.hue / 360., 0.5),
            Self::Alpha => (color.alpha, 0.5),
        };
        point(
            track.left() + track.size.width * x,
            track.top() + track.size.height * y,
        )
    }

    fn with_key(self, key: &str, coarse: bool, mut color: Color) -> Option<Color> {
        let step = if coarse { 0.1 } else { 0.01 };
        let degrees = if coarse { 10. } else { 1. };
        match (self, key) {
            (Self::Plane, "left") => color.saturation -= step,
            (Self::Plane, "right") => color.saturation += step,
            (Self::Plane, "down") => color.value -= step,
            (Self::Plane, "up") => color.value += step,
            (Self::Hue, "left" | "down") => color.hue -= degrees,
            (Self::Hue, "right" | "up") => color.hue += degrees,
            (Self::Hue, "home") => color.hue = 0.,
            (Self::Hue, "end") => color.hue = 360.,
            (Self::Alpha, "left" | "down") => color.alpha -= step,
            (Self::Alpha, "right" | "up") => color.alpha += step,
            (Self::Alpha, "home") => color.alpha = 0.,
            (Self::Alpha, "end") => color.alpha = 1.,
            _ => return None,
        }
        color.hue = color.hue.clamp(0., 360.);
        color.saturation = color.saturation.clamp(0., 1.);
        color.value = color.value.clamp(0., 1.);
        color.alpha = color.alpha.clamp(0., 1.);
        Some(color)
    }
}

struct Gesture {
    control: Control,
    origin: Point<Pixels>,
    tracking: bool,
}

impl Gesture {
    fn track(&mut self, position: Point<Pixels>) -> bool {
        let movement = position - self.origin;
        self.tracking |= movement.x.abs().max(movement.y.abs()) >= px(2.);
        self.tracking
    }
}

pub struct ColorPicker {
    color: Color,
    displayed: Tween<Color>,
    input: Entity<Input>,
    focus: [FocusHandle; 3],
    dragging: Option<Gesture>,
    theme: Theme,
    motion: bool,
    blur_strength: f32,
    keyboard_focus: bool,
    compact: bool,
}

impl ColorPicker {
    pub fn cancel_drag(&mut self) {
        self.dragging = None;
    }

    /// Keyboard traversal order for containers with their own focus management.
    pub fn focus_handles<'a>(&'a self, cx: &'a gpui::App) -> [&'a FocusHandle; 4] {
        let [plane, hue, alpha] = &self.focus;
        [plane, hue, alpha, &self.input.read(cx).focus]
    }

    pub fn new(theme: Theme, compact: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let color = Color {
            hue: 0.,
            saturation: 0.,
            value: 1.,
            alpha: 1.,
        }
        .with_rgba((theme.primary << 8) | 0xff);
        let input = Input::new(cx, "#RRGGBB", false);
        let picker = Self {
            color,
            displayed: Tween::new(color, Instant::now()),
            input,
            focus: std::array::from_fn(|_| cx.focus_handle().tab_index(0)),
            dragging: None,
            theme,
            motion: false,
            blur_strength: 0.,
            keyboard_focus: false,
            compact,
        };
        picker.sync_hex(cx);
        cx.subscribe(&picker.input, |picker, input, _: &InputChanged, cx| {
            if let Some(rgba) = parse_hex(input.read(cx).value())
                && rgba != picker.rgba()
            {
                picker.color = picker.color.with_rgba(rgba);
            }
            cx.notify();
        })
        .detach();
        cx.observe_window_activation(window, |picker, window, _| {
            if !window.is_window_active() {
                picker.dragging = None;
            }
        })
        .detach();
        picker
    }

    pub fn set_appearance(
        &mut self,
        theme: Theme,
        motion: bool,
        keyboard_focus: bool,
        blur_strength: f32,
    ) {
        self.theme = theme;
        self.motion = motion;
        self.blur_strength = blur_strength;
        self.keyboard_focus = keyboard_focus;
    }

    pub fn rgba(&self) -> u32 {
        self.color.rgba()
    }

    pub fn hex(&self) -> String {
        let rgba = self.rgba();
        if (rgba & 0xff) == 0xff {
            format!("#{:06X}", rgba >> 8)
        } else {
            format!("#{rgba:08X}")
        }
    }

    pub fn set_color(&mut self, rgba: u32, cx: &mut Context<Self>) {
        if rgba != self.rgba() {
            self.color = self.color.with_rgba(rgba);
        }
        self.sync_hex(cx);
        cx.notify();
    }

    fn sync_hex(&self, cx: &mut Context<Self>) {
        let hex = self.hex();
        self.input.update(cx, |input, cx| input.set(hex, cx));
    }

    fn select(&mut self, color: Color, tracking: bool, cx: &mut Context<Self>) {
        if tracking {
            self.displayed
                .retarget(color, false, STATE_CHANGE, Instant::now());
        } else if self.color == color {
            return;
        }
        self.color = color;
        if self.input.read(cx).value() != self.hex() {
            self.sync_hex(cx);
        }
        cx.notify();
    }

    fn control(&self, control: Control, color: Color, cx: &Context<Self>) -> impl IntoElement {
        let bounds = Rc::new(Cell::new(None));
        let on_measure = bounds.clone();
        let focus = self.focus[control.index()].clone();
        let theme = self.theme;
        let blur_strength = self.blur_strength;
        let drag = cx.listener(move |picker, event: &MouseMoveEvent, _, cx| {
            let Some(drag) = picker
                .dragging
                .as_mut()
                .filter(|drag| drag.control == control)
            else {
                return;
            };
            if event.pressed_button != Some(MouseButton::Left) {
                picker.dragging = None;
            } else if drag.track(event.position)
                && let Some(bounds) = on_measure.get()
            {
                picker.select(control.at(bounds, event.position, picker.color), true, cx);
            }
        });
        let on_move = bounds.clone();
        let release = cx.listener(move |picker, event: &MouseUpEvent, _, cx| {
            if event.button == MouseButton::Left
                && picker
                    .dragging
                    .as_ref()
                    .is_some_and(|drag| drag.control == control)
                && let Some(mut drag) = picker.dragging.take()
                && drag.track(event.position)
                && let Some(bounds) = on_move.get()
            {
                picker.select(control.at(bounds, event.position, picker.color), true, cx);
            }
        });
        let on_layout = bounds.clone();
        let height = match (self.compact, control) {
            (true, Control::Plane) => 112.,
            (true, _) => 24.,
            (false, Control::Plane) => 226.,
            (false, _) => 32.,
        };
        div()
            .id(("color-control", control.index()))
            .relative()
            .h(px(height))
            .w_full()
            .rounded_lg()
            .border_1()
            .border_color(gpui::transparent_black())
            .track_focus(&focus)
            .tab_index(0)
            .when(self.keyboard_focus, |el| {
                el.focus(|style| style.border_color(rgb(theme.ring)))
            })
            .cursor(if control == Control::Plane {
                CursorStyle::Crosshair
            } else {
                CursorStyle::PointingHand
            })
            .child(
                canvas(
                    move |area, window, _| {
                        on_layout.set(Some(area));
                        let center = control.marker_center(area, color);
                        let trail = window.sample_motion_blur(
                            "marker-trail",
                            center - area.origin,
                            blur_strength,
                        );
                        (center, trail)
                    },
                    move |area, (center, trail), window, _| {
                        paint_control(control, area, color, theme, center, trail, window);
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture {
                                drag(event, window, cx);
                            }
                        });
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture {
                                release(event, window, cx);
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |picker, event: &MouseDownEvent, window, cx| {
                    if let Some(bounds) = bounds.get() {
                        window.focus(&focus);
                        picker.dragging = Some(Gesture {
                            control,
                            origin: event.position,
                            tracking: false,
                        });
                        picker.select(control.at(bounds, event.position, picker.color), false, cx);
                    }
                }),
            )
            .on_key_down(cx.listener(move |picker, event: &KeyDownEvent, _, cx| {
                if let Some(color) = control.with_key(
                    &event.keystroke.key,
                    event.keystroke.modifiers.shift,
                    picker.color,
                ) {
                    picker.select(color, false, cx);
                    cx.stop_propagation();
                }
            }))
    }

    fn hex_field(&self, cx: &Context<Self>) -> Div {
        let theme = self.theme;
        let valid = parse_hex(self.input.read(cx).value()).is_some();
        let focus = self.input.read(cx).focus.clone();
        let frame = div()
            .border_1()
            .rounded_md()
            .bg(rgb(theme.panel))
            .border_color(if valid {
                rgb(theme.edge).into()
            } else {
                theme.color(Tone::Danger)
            })
            .child(self.input.clone());
        col()
            .gap_1()
            .child(note("HEX", theme))
            .child(
                Feedback::new("picker-hex", frame, self.motion)
                    .when(valid, |el| {
                        el.observe_focus(focus, rgb(theme.text))
                            .hover_border(rgb(theme.muted))
                    })
                    .on_key_down(cx.listener(|picker, event: &KeyDownEvent, _, cx| {
                        if event.keystroke.key == "enter" {
                            if let Some(rgba) = parse_hex(picker.input.read(cx).value()) {
                                picker.set_color(rgba, cx);
                            }
                            cx.stop_propagation();
                        }
                    })),
            )
            .when(!self.compact || !valid, |el| {
                el.child(
                    note(
                        if valid {
                            "#RRGGBB или #RRGGBBAA"
                        } else {
                            "Введите 3, 4, 6 или 8 цифр HEX"
                        },
                        theme,
                    )
                    .when(!valid, |el| el.text_color(theme.color(Tone::Danger))),
                )
            })
    }
}

impl Render for ColorPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let color = self
            .displayed
            .render(self.color, self.motion, STATE_CHANGE, window);
        col()
            .gap(px(if self.compact { 6. } else { 16. }))
            .when(self.compact, |el| el.line_height(px(16.)))
            .child(
                col()
                    .gap_1()
                    .child(note("Насыщенность и яркость", theme))
                    .child(self.control(Control::Plane, color, cx)),
            )
            .child(
                col()
                    .gap_1()
                    .child(
                        row()
                            .justify_between()
                            .child(note("Тон", theme))
                            .child(note(format!("{:.0}°", self.color.hue), theme)),
                    )
                    .child(self.control(Control::Hue, color, cx)),
            )
            .child(
                col()
                    .gap_1()
                    .child(
                        row()
                            .justify_between()
                            .child(note("Непрозрачность", theme))
                            .child(note(format!("{:.0}%", self.color.alpha * 100.), theme)),
                    )
                    .child(self.control(Control::Alpha, color, cx)),
            )
            .child(self.hex_field(cx))
    }
}

fn paint_control(
    control: Control,
    bounds: Bounds<Pixels>,
    color: Color,
    theme: Theme,
    center: Point<Pixels>,
    trail: Point<Pixels>,
    window: &mut Window,
) {
    let track = control.track_bounds(bounds);
    let radius = px(6.);
    let hue = rgb(from_hsv(color.hue, 1., 1.));
    let picked = color.rgba();
    let opaque = rgb(picked >> 8);
    let white = gpui::white();
    let black = gpui::black();
    let gradient = |angle, from, to| {
        linear_gradient(
            angle,
            linear_color_stop(from, 0.),
            linear_color_stop(to, 1.),
        )
    };
    match control {
        Control::Plane => {
            window.paint_quad(fill(track, gradient(90., white, hue.into())).corner_radii(radius));
            window.paint_quad(
                fill(track, gradient(180., black.alpha(0.), black)).corner_radii(radius),
            );
        }
        Control::Hue => {
            let stops = [
                0xff0000, 0xffff00, 0x00ff00, 0x00ffff, 0x0000ff, 0xff00ff, 0xff0000,
            ];
            let segment_width = track.size.width / 6.;
            for (index, pair) in stops.windows(2).enumerate() {
                let left = track.left() + segment_width * index as f32;
                let segment = Bounds::new(
                    point(left, track.top()),
                    size(segment_width, track.size.height),
                );
                let left_radius = if index == 0 { radius } else { px(0.) };
                let right_radius = if index == 5 { radius } else { px(0.) };
                window.paint_quad(
                    fill(
                        segment,
                        gradient(90., rgb(pair[0]).into(), rgb(pair[1]).into()),
                    )
                    .corner_radii(Corners {
                        top_left: left_radius,
                        bottom_left: left_radius,
                        top_right: right_radius,
                        bottom_right: right_radius,
                    }),
                );
            }
        }
        Control::Alpha => {
            paint_checkerboard(track, px(6.), Pixels::ZERO, Rgba::default(), theme, window);
            let opaque = gpui::Hsla::from(opaque);
            window.paint_quad(fill(track, gradient(90., opaque.alpha(0.), opaque)));
        }
    }
    let thumb = Bounds::new(center - point(px(7.), px(7.)), size(px(14.), px(14.)));
    let selected = match control {
        Control::Hue => hue,
        _ => opaque,
    };
    let paint_thumb = |window: &mut Window| {
        window.paint_quad(fill(thumb.dilate(px(1.)), black.opacity(0.75)).corner_radii(px(8.)));
        window.paint_quad(quad(
            thumb,
            px(7.),
            selected,
            px(2.),
            white,
            Default::default(),
        ));
    };
    window.paint_motion_blur(bounds, trail, paint_thumb);
    if trail != Point::default() {
        paint_thumb(window);
    }
}

fn paint_checkerboard(
    bounds: Bounds<Pixels>,
    tile: Pixels,
    radius: Pixels,
    tint: Rgba,
    theme: Theme,
    window: &mut Window,
) {
    let (base, alternate) = if theme.dark {
        (0x464550, 0x5b5a65)
    } else {
        (0xf8f3ec, 0xdfd7cc)
    };
    let colors = [alternate, base].map(|color| Rgba::blend(&rgb(color), tint));
    let columns = ((bounds.size.width / tile).floor() as usize).max(1);
    let rows = ((bounds.size.height / tile).floor() as usize).max(1);
    let cell = size(
        bounds.size.width / columns as f32,
        bounds.size.height / rows as f32,
    );
    let radius = radius.min(cell.width.min(cell.height) / 2.);
    for y in 0..rows {
        for x in 0..columns {
            let top = y == 0;
            let bottom = y + 1 == rows;
            let left = x == 0;
            let right = x + 1 == columns;
            let corner = |at_edge| radius * f32::from(at_edge);
            let origin = bounds.origin + point(cell.width * x as f32, cell.height * y as f32);
            window.paint_quad(
                fill(Bounds::new(origin, cell), colors[(x + y) % 2]).corner_radii(Corners {
                    top_left: corner(top && left),
                    top_right: corner(top && right),
                    bottom_left: corner(bottom && left),
                    bottom_right: corner(bottom && right),
                }),
            );
        }
    }
}

pub fn color_sample(
    color: u32,
    radius: Pixels,
    tile: Pixels,
    theme: Theme,
) -> impl IntoElement + Styled {
    canvas(
        |_, _, _| (),
        move |area, (), window, _| {
            let color = rgba(color);
            if color.a == 1. {
                window.paint_quad(fill(area, color).corner_radii(radius));
            } else {
                paint_checkerboard(area, tile, radius, color, theme, window);
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_accepts_css_rgb_and_rgba_and_rejects_invalid_input() {
        assert_eq!(parse_hex("#a2f"), Some(0xaa22ffff));
        assert_eq!(parse_hex(" #a2f8 "), Some(0xaa22ff88));
        assert_eq!(parse_hex("12abef"), Some(0x12abefff));
        assert_eq!(parse_hex("#12ABEF00"), Some(0x12abef00));
        for text in [
            "", "#12", "#12345", "#1234567", "#+12345", "#12x456", "##fff",
        ] {
            assert_eq!(parse_hex(text), None, "{text}");
        }
    }

    #[test]
    fn rgba_round_trips_and_black_keeps_hue_and_saturation() {
        let first = Color {
            hue: 0.,
            saturation: 0.,
            value: 1.,
            alpha: 1.,
        };
        for rgba in [0x21af6800, 0x9935dc7f, 0xdc359980, 0xfffffffe, 0x404040ff] {
            assert_eq!(first.with_rgba(rgba).rgba(), rgba);
        }
        let blue = first.with_rgba(0x0000ffff);
        let black = blue.with_rgba(0x000000ff);
        assert_eq!((black.hue, black.saturation, black.value), (240., 1., 0.));
    }

    #[test]
    fn drag_coordinates_map_to_track_and_clamp_outside_it() {
        let bounds = Bounds::new(point(px(20.), px(40.)), size(px(116.), px(116.)));
        let initial = Color {
            hue: 120.,
            saturation: 0.2,
            value: 0.2,
            alpha: 1.,
        };
        let center = Control::Plane.at(bounds, bounds.center(), initial);
        assert_eq!((center.saturation, center.value), (0.5, 0.5));
        let outside = Control::Plane.at(bounds, point(px(140.), px(0.)), initial);
        assert_eq!((outside.saturation, outside.value), (1., 1.));
        assert_eq!(Control::Hue.at(bounds, bounds.center(), initial).hue, 180.);
        assert_eq!(
            Control::Alpha.at(bounds, bounds.center(), initial).alpha,
            0.5
        );
    }

    #[test]
    fn pointer_jitter_keeps_click_animation_until_drag_begins() {
        let origin = point(px(25.), px(40.));
        let mut gesture = Gesture {
            control: Control::Plane,
            origin,
            tracking: false,
        };
        assert!(!gesture.track(point(px(26.), px(39.))));
        assert!(gesture.track(point(px(25.), px(42.))));
        assert!(gesture.track(origin));
    }
}
