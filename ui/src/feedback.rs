use crate::motion::{Blend, CONTROL, PRESS, Tween};
use gpui::{
    AnyElement, App, Bounds, Div, Element, ElementId, FocusHandle, GlobalElementId,
    InspectorElementId, Interactivity, LayoutId, MouseButton, Pixels, Rgba, Stateful,
    StyleRefinement, Window, prelude::*,
};
use std::{cell::Cell, rc::Rc, time::Instant};

pub struct Feedback {
    id: ElementId,
    surface: Option<Stateful<Div>>,
    motion: bool,
    fill: Option<[Rgba; 3]>,
    fill_child: Option<Box<dyn FnOnce(Rgba) -> AnyElement>>,
    hover_border: Option<Rgba>,
    hover_ink: Option<Rgba>,
    focus_border: Option<Rgba>,
    tracked_focus: Option<FocusHandle>,
    focusable: bool,
    press: bool,
    disabled: bool,
}

impl Feedback {
    pub fn new(id: impl Into<ElementId>, surface: Div, motion: bool) -> Self {
        Self {
            id: id.into(),
            surface: Some(surface.id("surface")),
            motion,
            fill: None,
            fill_child: None,
            hover_border: None,
            hover_ink: None,
            focus_border: None,
            tracked_focus: None,
            focusable: false,
            press: false,
            disabled: false,
        }
    }

    pub fn fill(mut self, base: Rgba, hover: Rgba, pressed: Rgba) -> Self {
        self.fill = Some([base, hover, pressed]);
        self
    }

    /// Append a child that needs the current animated background color.
    pub fn child_with_fill(mut self, child: impl FnOnce(Rgba) -> AnyElement + 'static) -> Self {
        self.fill_child = Some(Box::new(child));
        self
    }

    pub fn hover_border(mut self, color: Rgba) -> Self {
        self.hover_border = Some(color);
        self
    }

    pub fn hover_ink(mut self, color: Rgba) -> Self {
        self.hover_ink = Some(color);
        self
    }

    pub fn control_focus(mut self, focus: Option<FocusHandle>, color: Option<Rgba>) -> Self {
        self.focusable = true;
        self.tracked_focus = focus;
        self.focus_border = color;
        self
    }

    pub fn observe_focus(mut self, focus: FocusHandle, color: Rgba) -> Self {
        self.tracked_focus = Some(focus);
        self.focus_border = Some(color);
        self
    }

    pub fn press_effect(mut self) -> Self {
        self.press = true;
        self
    }

    pub fn disabled(mut self) -> Self {
        self.disabled = true;
        self
    }
}

impl Styled for Feedback {
    fn style(&mut self) -> &mut StyleRefinement {
        self.surface.as_mut().unwrap().style()
    }
}

impl InteractiveElement for Feedback {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.surface.as_mut().unwrap().interactivity()
    }
}

impl StatefulInteractiveElement for Feedback {}

impl ParentElement for Feedback {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.surface.as_mut().unwrap().extend(elements);
    }
}

impl IntoElement for Feedback {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Visual {
    fill: Rgba,
    border: Rgba,
    ink: Rgba,
    opacity: f32,
}

impl Blend for Visual {
    fn blend(self, target: Self, t: f32) -> Self {
        Self {
            fill: Blend::blend(self.fill, target.fill, t),
            border: Blend::blend(self.border, target.border, t),
            ink: Blend::blend(self.ink, target.ink, t),
            opacity: Blend::blend(self.opacity, target.opacity, t),
        }
    }
}

#[derive(Default)]
struct Pointer {
    hover: Cell<bool>,
    held: Cell<bool>,
    key: Cell<bool>,
}

fn set_flag(flag: &Cell<bool>, value: bool, window: &mut Window) {
    if flag.replace(value) != value {
        window.refresh();
    }
}

#[derive(Default)]
struct State {
    pointer: Rc<Pointer>,
    focus: Option<FocusHandle>,
    visual: Option<Tween<Visual>>,
}

impl Element for Feedback {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let mut surface = self.surface.take().unwrap();
        let style = surface.style();
        let border = style.border_color.map(Rgba::from).unwrap_or_default();
        let ink = style
            .text
            .as_ref()
            .and_then(|text| text.color)
            .map(Rgba::from);
        let opacity = style.opacity.unwrap_or(1.);
        let (visual, pointer, focus) =
            window.with_element_state(id.unwrap(), |state: Option<State>, window| {
                let mut state = state.unwrap_or_default();
                let pointer = &state.pointer;
                let focus = self.tracked_focus.clone().or_else(|| {
                    self.focusable.then(|| {
                        state
                            .focus
                            .get_or_insert_with(|| cx.focus_handle().tab_index(0))
                            .clone()
                    })
                });
                let focused = focus
                    .as_ref()
                    .is_some_and(|handle| handle.is_focused(window));
                if !focused || !window.is_window_active() {
                    pointer.key.set(false);
                }
                if !window.is_window_active() {
                    pointer.held.set(false);
                }
                if self.disabled {
                    pointer.hover.set(false);
                    pointer.held.set(false);
                    pointer.key.set(false);
                }
                let hover = pointer.hover.get();
                let pressed = self.press && ((hover && pointer.held.get()) || pointer.key.get());
                let fill = self
                    .fill
                    .map(|colors| colors[if pressed { 2 } else { usize::from(hover) }]);
                let border = if focused && let Some(color) = self.focus_border {
                    color
                } else if hover {
                    self.hover_border.unwrap_or(border)
                } else {
                    border
                };
                let opacity = opacity
                    * if self.disabled {
                        0.48
                    } else if pressed {
                        0.88
                    } else {
                        1.
                    };
                let target = Visual {
                    fill: fill.unwrap_or_default(),
                    border,
                    ink: if hover { self.hover_ink.or(ink) } else { ink }.unwrap_or_default(),
                    opacity,
                };
                let visual = state
                    .visual
                    .get_or_insert_with(|| Tween::new(target, Instant::now()))
                    .render(
                        target,
                        self.motion,
                        if pressed { PRESS } else { CONTROL },
                        window,
                    );
                ((visual, pointer.clone(), focus), state)
            });
        surface = surface.border_color(visual.border).opacity(visual.opacity);
        if self.fill.is_some() {
            surface = surface.bg(visual.fill);
        }
        if let Some(child) = self.fill_child.take() {
            surface = surface.child(child(visual.fill));
        }
        if ink.is_some() {
            surface = surface.text_color(visual.ink);
        }
        if self.focusable
            && let Some(focus) = &focus
        {
            surface = surface.track_focus(focus);
        }
        if !self.disabled && (self.fill.is_some() || self.hover_border.is_some() || self.hover_ink.is_some() || self.press) {
            let hover = pointer.clone();
            surface =
                surface.on_hover(move |inside, window, _| set_flag(&hover.hover, *inside, window));
        }
        if self.press {
            let down = pointer.clone();
            let up = pointer.clone();
            let outside = pointer.clone();
            let key_down = pointer.clone();
            surface = surface
                .on_mouse_down(MouseButton::Left, move |_, window, _| {
                    set_flag(&down.hover, true, window);
                    set_flag(&down.held, true, window);
                })
                .on_mouse_up(MouseButton::Left, move |_, window, _| {
                    set_flag(&up.held, false, window)
                })
                .on_mouse_up_out(MouseButton::Left, move |_, window, _| {
                    set_flag(&outside.hover, false, window);
                    set_flag(&outside.held, false, window);
                })
                .on_key_down(move |event, window, _| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        set_flag(&key_down.key, true, window);
                    }
                })
                .on_key_up(move |event, window, _| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        set_flag(&pointer.key, false, window);
                    }
                });
        }
        let mut element = surface.into_any_element();
        (element.request_layout(window, cx), element)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        element: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        element.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        element: &mut AnyElement,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        element.paint(window, cx);
    }
}
