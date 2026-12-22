use crate::{
    feedback::Feedback,
    input::Input,
    motion::{self, STATE_CHANGE},
    theme::{Theme, Tone, mix},
};
use gpui::{
    App, Bounds, Div, Entity, MouseButton, SharedString, canvas, div, point, prelude::*, px,
    relative, rgb, size,
};

pub trait LayoutStyle: Styled + Sized {
    fn items_stretch(mut self) -> Self {
        self.style().align_items = Some(gpui::AlignItems::Stretch);
        self
    }

    fn self_start(mut self) -> Self {
        self.style().align_self = Some(gpui::AlignItems::FlexStart);
        self
    }
}

impl<T: Styled> LayoutStyle for T {}

#[derive(Clone, Copy)]
pub enum Button {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

#[inline]
pub fn row() -> Div {
    div().flex().flex_row().items_center().gap_2()
}
#[inline]
pub fn col() -> Div {
    div().flex().flex_col().gap_3()
}

#[inline]
pub fn card(theme: Theme) -> Div {
    col()
        .rounded(px(12.))
        .border_1()
        .border_color(rgb(theme.border))
        .bg(rgb(theme.panel))
        .p_4()
}

pub fn heading(text: impl Into<SharedString>, theme: Theme) -> Div {
    div()
        .text_size(px(16.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(rgb(theme.ink))
        .child(text.into())
}

pub fn note(text: impl Into<SharedString>, theme: Theme) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(theme.muted))
        .child(text.into())
}

#[inline]
pub fn line(theme: Theme) -> Div {
    div()
        .h(px(1.))
        .w_full()
        .bg(rgb(theme.border))
        .flex_shrink_0()
}

pub fn badge(label: impl Into<SharedString>, tone: Option<Tone>, theme: Theme) -> Div {
    let (ink, background) = tone.map_or((theme.accent, theme.accent_soft), |tone| theme.tone(tone));
    div()
        .rounded_full()
        .px_2p5()
        .py_1()
        .bg(rgb(background))
        .text_color(rgb(ink))
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(label.into())
}

pub fn progress(value: f32, theme: Theme) -> Div {
    div()
        .w_full()
        .h(px(8.))
        .rounded_full()
        .bg(rgb(theme.inset))
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(value / 100.))
                .rounded_full()
                .bg(rgb(theme.primary)),
        )
}

/// A styled button surface. Attach a GPUI click listener or call disabled().
pub fn button(
    id: impl Into<gpui::ElementId>,
    body: Div,
    role: Button,
    theme: Theme,
    motion: bool,
) -> Feedback {
    let (foreground, background, border, hover) = match role {
        Button::Primary => (
            theme.on_primary,
            Some(theme.primary),
            None,
            mix(theme.primary, theme.on_primary, 0.13),
        ),
        Button::Secondary => (
            theme.ink,
            Some(theme.panel),
            Some(theme.border),
            theme.raised,
        ),
        Button::Ghost => (theme.ink, None, None, theme.raised),
        Button::Danger => (
            theme.tone(Tone::Danger).0,
            Some(theme.panel),
            Some(theme.border),
            theme.tone(Tone::Danger).1,
        ),
    };
    Feedback::new(
        id,
        row()
            .h(px(35.))
            .px_3()
            .justify_center()
            .rounded_md()
            .border_1()
            .border_color(border.map_or_else(gpui::transparent_black, |c| rgb(c).into()))
            .text_color(rgb(foreground))
            .text_size(px(13.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child(body),
        motion,
    )
    .fill(
        background.map(rgb).unwrap_or_default(),
        rgb(hover),
        rgb(mix(hover, foreground, 0.1)),
    )
}

pub fn field(
    label: &'static str,
    frame: Feedback,
    error: Option<&'static str>,
    theme: Theme,
) -> Div {
    col()
        .gap_1p5()
        .min_w_0()
        .child(
            div()
                .text_size(px(13.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(theme.text))
                .child(label),
        )
        .child(frame)
        .when_some(error, |el, description| {
            el.child(
                div()
                    .text_size(px(12.))
                    .text_color(theme.color(Tone::Danger))
                    .child(description),
            )
        })
}

pub fn input_frame(
    id: impl Into<gpui::ElementId>,
    input: &Entity<Input>,
    prefix: Option<Div>,
    invalid: bool,
    theme: Theme,
    motion: bool,
    cx: &App,
) -> Feedback {
    let focus = input.read(cx).focus.clone();
    let frame = row()
        .gap_0()
        .min_w_0()
        .border_1()
        .rounded_md()
        .bg(rgb(theme.panel))
        .border_color(if invalid {
            theme.color(Tone::Danger)
        } else {
            rgb(theme.edge).into()
        })
        .when_some(prefix, |el, icon| el.pl_3().child(icon))
        .child(div().flex_1().min_w_0().child(input.clone()));
    Feedback::new(id, frame, motion)
        .when(!invalid, |el| {
            el.observe_focus(focus.clone(), rgb(theme.text))
                .hover_border(rgb(theme.muted))
        })
        .on_mouse_down(MouseButton::Left, move |_, window, _| {
            window.focus(&focus);
            window.prevent_default();
        })
}

pub enum Choice {
    Checkbox(Div),
    Radio,
    Switch,
}

/// Wrap the row in a uniquely identified interactive element.
pub fn choice(
    label: &'static str,
    selected: bool,
    kind: Choice,
    theme: Theme,
    motion: bool,
) -> Div {
    let glyph = motion::tween_element(
        "choice-state",
        f32::from(selected),
        motion,
        STATE_CHANGE,
        move |t| {
            let border = rgb(mix(theme.edge, theme.primary, t));
            let glyph = match kind {
                Choice::Switch => row()
                    .w(px(36.))
                    .h(px(20.))
                    .rounded_full()
                    .px_1()
                    .bg(rgb(mix(theme.inset, theme.primary, t)))
                    .child(
                        div()
                            .ml(px(14. * t))
                            .size(px(12.))
                            .rounded_full()
                            .bg(rgb(mix(theme.panel, theme.on_primary, t))),
                    ),
                Choice::Radio => row()
                    .size(px(18.))
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(theme.panel))
                    .child(div().size(px(8. * t)).rounded_full().bg(rgb(theme.primary))),
                Choice::Checkbox(check) => row()
                    .size(px(18.))
                    .justify_center()
                    .rounded(px(4.))
                    .bg(rgb(mix(theme.panel, theme.primary, t)))
                    .text_color(rgb(theme.on_primary))
                    .child(check.opacity(t)),
            };
            glyph
                .flex_shrink_0()
                .border_1()
                .border_color(border)
                .into_any_element()
        },
    );
    row()
        .h(px(32.))
        .w_full()
        .px_1()
        .gap_2()
        .border_1()
        .border_color(gpui::transparent_black())
        .rounded_md()
        .child(glyph)
        .child(div().min_w_0().truncate().child(label))
}

/// Place inside a relative container. The ratio ranges from 0 to 1.
pub fn slider_track(ratio: f32, theme: Theme, motion: bool) -> impl IntoElement {
    motion::tween_element("slider-value", ratio, motion, STATE_CHANGE, move |value| {
        canvas(
            |_, _, _| (),
            move |area, (), window, _| {
                let rail = Bounds::new(
                    point(area.left() + px(8.), area.center().y - px(4.)),
                    size((area.size.width - px(16.)).max(px(1.)), px(8.)),
                );
                let filled =
                    Bounds::new(rail.origin, size(rail.size.width * value, rail.size.height));
                let center = point(filled.right(), area.center().y);
                let capsule = |bounds, radius, color| {
                    gpui::quad(
                        bounds,
                        gpui::Corners::all(px(radius)),
                        rgb(color),
                        0.,
                        gpui::transparent_black(),
                        gpui::BorderStyle::default(),
                    )
                };
                let disc = |radius: f32, color| {
                    let origin = center - point(px(radius), px(radius));
                    capsule(
                        Bounds::new(origin, size(px(radius * 2.), px(radius * 2.))),
                        radius,
                        color,
                    )
                };
                window.paint_quad(capsule(rail, 4., theme.inset));
                if value > 0. {
                    window.paint_quad(capsule(filled, 4., theme.primary));
                }
                window.paint_quad(disc(8., theme.primary));
                window.paint_quad(disc(4., theme.on_primary));
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    })
}
