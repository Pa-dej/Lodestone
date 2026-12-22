use gpui::{
    Along, Animation, AnimationExt, AnyElement, App, Axis, Bounds, Element, ElementId,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels, Point, Rgba, ScrollHandle,
    Window,
};
use std::time::{Duration, Instant};

pub const PAGE_ENTER: Duration = Duration::from_millis(180);
pub const DIALOG_ENTER: Duration = Duration::from_millis(170);
pub const MENU_ENTER: Duration = Duration::from_millis(120);
pub const ACCORDION: Duration = Duration::from_millis(200);
pub const REORDER: Duration = Duration::from_millis(230);
pub const SCROLL: Duration = Duration::from_millis(150);
pub const CONTROL: Duration = Duration::from_millis(135);
pub const PRESS: Duration = Duration::from_millis(90);
pub const STATE_CHANGE: Duration = Duration::from_millis(170);
pub const PROGRESS_DURATION: Duration = Duration::from_millis(240);
const TOAST_ENTER: Duration = Duration::from_millis(160);
pub const TOAST_FADE_AT: Duration = Duration::from_millis(3150);
pub const TOAST_LIFETIME: Duration = Duration::from_millis(3300);

#[cfg(windows)]
pub fn system_enabled() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };

    let mut enabled: i32 = 1;
    // SPI_GETCLIENTAREAANIMATION writes a Win32 BOOL to this pointer.
    let result = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        )
    };
    result == 0 || enabled != 0
}

#[cfg(not(windows))]
pub fn system_enabled() -> bool {
    true
}

pub fn ease_out(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

pub trait Blend: Copy + PartialEq {
    fn blend(self, target: Self, t: f32) -> Self;
}

impl Blend for f32 {
    fn blend(self, target: Self, t: f32) -> Self {
        self + (target - self) * t
    }
}

impl Blend for Pixels {
    fn blend(self, target: Self, t: f32) -> Self {
        self + (target - self) * t
    }
}

impl Blend for Point<Pixels> {
    fn blend(self, target: Self, t: f32) -> Self {
        self + (target - self) * t
    }
}

impl Blend for Rgba {
    fn blend(self, target: Self, t: f32) -> Self {
        let alpha = Blend::blend(self.a, target.a, t);
        if alpha == 0. {
            return Self::default();
        }
        let channel = |from, to| Blend::blend(from * self.a, to * target.a, t) / alpha;
        Self {
            r: channel(self.r, target.r),
            g: channel(self.g, target.g),
            b: channel(self.b, target.b),
            a: alpha,
        }
    }
}

pub struct Tween<T> {
    from: T,
    target: T,
    start: Instant,
    duration: Duration,
    easing: fn(f32) -> f32,
}

impl<T: Blend> Tween<T> {
    pub fn new(value: T, now: Instant) -> Self {
        Self {
            from: value,
            target: value,
            start: now,
            duration: Duration::ZERO,
            easing: ease_out,
        }
    }

    pub fn target(&self) -> T {
        self.target
    }

    pub fn sample(&self, now: Instant) -> (T, bool) {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed >= self.duration || self.from == self.target {
            return (self.target, false);
        }
        let t = (self.easing)(elapsed.as_secs_f32() / self.duration.as_secs_f32());
        (self.from.blend(self.target, t), true)
    }

    pub fn retarget(
        &mut self,
        target: T,
        enabled: bool,
        duration: Duration,
        now: Instant,
    ) -> (T, bool) {
        if !enabled {
            self.from = target;
            self.target = target;
            self.duration = Duration::ZERO;
        } else if target != self.target {
            *self = Self {
                from: self.sample(now).0,
                target,
                start: now,
                duration,
                easing: self.easing,
            };
        }
        self.sample(now)
    }

    pub fn render(&mut self, target: T, enabled: bool, duration: Duration, window: &Window) -> T {
        let (value, running) = self.retarget(target, enabled, duration, Instant::now());
        if running {
            window.request_animation_frame();
        }
        value
    }
}

pub struct SmoothScroll {
    pub handle: ScrollHandle,
    axis: Axis,
    transition: Option<Tween<Pixels>>,
}

impl Default for SmoothScroll {
    fn default() -> Self {
        Self::new(Axis::Vertical)
    }
}

impl SmoothScroll {
    pub fn new(axis: Axis) -> Self {
        Self {
            handle: ScrollHandle::new(),
            axis,
            transition: None,
        }
    }

    pub fn reset(&mut self) {
        self.transition = None;
        self.handle.set_offset(Point::default());
    }

    pub fn reveal(&mut self, start: Pixels, end: Pixels, viewport: Pixels, extent: Pixels) {
        self.transition = None;
        let offset = self.handle.offset().apply_along(self.axis, |offset| {
            let distance = -offset;
            let target = if start < distance {
                start
            } else if end > distance + viewport {
                end - viewport
            } else {
                distance
            };
            -target.clamp(Pixels::ZERO, (extent - viewport).max(Pixels::ZERO))
        });
        self.handle.set_offset(offset);
    }

    pub fn max_offset(&self) -> Pixels {
        self.handle.max_offset().along(self.axis)
    }

    fn set_offset(&self, value: Pixels) {
        self.handle.set_offset(
            self.handle
                .offset()
                .apply_along(self.axis, |_| value.clamp(-self.max_offset(), Pixels::ZERO)),
        );
    }

    pub fn move_by(&mut self, distance: Pixels, duration: Option<Duration>) -> bool {
        if distance == Pixels::ZERO {
            return false;
        }
        let current = self.handle.offset().along(self.axis);
        let min = -self.max_offset();
        let Some(duration) = duration else {
            self.transition = None;
            let target = (current + distance).clamp(min, Pixels::ZERO);
            if target == current {
                return false;
            }
            self.set_offset(target);
            return true;
        };
        let previous_target = self.transition.as_ref().map_or(current, Tween::target);
        let remaining = previous_target - current;
        let same_direction = (distance > Pixels::ZERO && remaining > Pixels::ZERO)
            || (distance < Pixels::ZERO && remaining < Pixels::ZERO);
        let base = if same_direction {
            previous_target
        } else {
            current
        };
        let target = (base + distance).clamp(min, Pixels::ZERO);
        if target == previous_target {
            return false;
        }
        if target == current {
            self.transition = None;
            return false;
        }
        let now = Instant::now();
        // On reversal the old tween may have advanced past the last painted offset.
        if !same_direction {
            self.transition = Some(Tween::new(current, now));
        }
        self.transition
            .get_or_insert_with(|| Tween::new(current, now))
            .retarget(target, true, duration, now);
        true
    }

    pub fn advance(&mut self, enabled: bool, window: &Window) {
        if let Some(tween) = &self.transition {
            let (value, running) = if enabled {
                tween.sample(Instant::now())
            } else {
                (tween.target(), false)
            };
            self.set_offset(value);
            if running {
                window.request_animation_frame();
            } else {
                self.transition = None;
            }
        }
    }
}

pub fn tween_element<T: Blend + 'static>(
    id: impl Into<ElementId>,
    target: T,
    enabled: bool,
    duration: Duration,
    child: impl FnOnce(T) -> AnyElement + 'static,
) -> impl IntoElement {
    tween_with_offset(id, target, enabled, duration, ease_out, move |t| {
        (child(t), Point::default())
    })
}

pub fn tween_with_offset<T: Blend + 'static>(
    id: impl Into<ElementId>,
    target: T,
    enabled: bool,
    duration: Duration,
    easing: fn(f32) -> f32,
    child: impl FnOnce(T) -> (AnyElement, Point<Pixels>) + 'static,
) -> impl IntoElement {
    TweenElement {
        id: id.into(),
        target,
        enabled,
        duration,
        easing,
        child: Some(child),
    }
}

struct TweenElement<T, F> {
    id: ElementId,
    target: T,
    enabled: bool,
    duration: Duration,
    easing: fn(f32) -> f32,
    child: Option<F>,
}

impl<T: Blend + 'static, F: FnOnce(T) -> (AnyElement, Point<Pixels>) + 'static> IntoElement
    for TweenElement<T, F>
{
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl<T: Blend + 'static, F: FnOnce(T) -> (AnyElement, Point<Pixels>) + 'static> Element
    for TweenElement<T, F>
{
    type RequestLayoutState = (AnyElement, Point<Pixels>);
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
    ) -> (LayoutId, Self::RequestLayoutState) {
        let value = window.with_element_state(id.unwrap(), |state: Option<Tween<T>>, window| {
            let mut tween = state.unwrap_or_else(|| Tween {
                easing: self.easing,
                ..Tween::new(self.target, Instant::now())
            });
            (
                tween.render(self.target, self.enabled, self.duration, window),
                tween,
            )
        });
        let (mut child, offset) = self.child.take().unwrap()(value);
        (child.request_layout(window, cx), (child, offset))
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (child, offset): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_element_offset(*offset, |window| child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (child, _): &mut Self::RequestLayoutState,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        child.paint(window, cx);
    }
}

pub fn entrance<E: IntoElement + 'static>(
    element: E,
    id: impl Into<ElementId>,
    enabled: bool,
    duration: Duration,
    animate: impl Fn(E, f32) -> E + 'static,
) -> AnyElement {
    if enabled {
        element
            .with_animation(id, Animation::new(duration).with_easing(ease_out), animate)
            .into_any_element()
    } else {
        element.into_any_element()
    }
}

pub fn toast_opacity(window: &Window, elapsed: Duration, enabled: bool) -> f32 {
    if !enabled {
        return 1.;
    }
    if elapsed < TOAST_ENTER {
        window.request_animation_frame();
        return ease_out(elapsed.as_secs_f32() / TOAST_ENTER.as_secs_f32());
    }
    if elapsed >= TOAST_LIFETIME {
        return 0.;
    }
    if elapsed >= TOAST_FADE_AT {
        window.request_animation_frame();
        let fade = (elapsed - TOAST_FADE_AT).as_secs_f32()
            / (TOAST_LIFETIME - TOAST_FADE_AT).as_secs_f32();
        return 1. - fade * fade;
    }
    1.
}

#[derive(Clone, Copy)]
pub struct ProgressMotion {
    from: f32,
    to: f32,
    start: Instant,
}

impl ProgressMotion {
    pub fn to(previous: Option<Self>, current: f32, target: f32, now: Instant) -> Self {
        let from = previous.map_or(current, |motion| motion.sample(now).0);
        Self {
            from,
            to: target,
            start: now,
        }
    }

    fn sample(self, now: Instant) -> (f32, bool) {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed >= PROGRESS_DURATION {
            return (self.to, false);
        }
        let t = ease_out(elapsed.as_secs_f32() / PROGRESS_DURATION.as_secs_f32());
        (self.from + (self.to - self.from) * t, true)
    }

    pub fn presented(self, window: &Window) -> f32 {
        let (value, running) = self.sample(Instant::now());
        if running {
            window.request_animation_frame();
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    #[test]
    fn reversing_before_the_first_scroll_frame_cancels_pending_motion() {
        let mut scroll = SmoothScroll::default();
        let now = Instant::now();
        let mut tween = Tween::new(Pixels::ZERO, now);
        tween.retarget(px(-60.), true, SCROLL, now);
        scroll.transition = Some(tween);

        assert!(!scroll.move_by(Pixels::ZERO, None));
        assert!(scroll.transition.is_some());
        assert!(!scroll.move_by(px(20.), Some(SCROLL)));
        assert!(scroll.transition.is_none());
        assert_eq!(scroll.handle.offset().y, Pixels::ZERO);
    }

    #[test]
    fn control_reverses_from_its_visible_value_and_honors_reduced_motion() {
        let start = Instant::now();
        let mut tween = Tween::new(0., start);
        assert_eq!(tween.retarget(1., true, CONTROL, start), (0., true));
        let reversal = start + CONTROL / 2;
        let visible = tween.sample(reversal).0;
        assert!(visible > 0. && visible < 1.);
        assert_eq!(tween.retarget(0., true, CONTROL, reversal), (visible, true));
        assert_eq!(tween.retarget(1., false, CONTROL, reversal), (1., false));
    }

    #[test]
    fn retargeting_progress_continues_from_the_displayed_value() {
        let start = Instant::now();
        let first = ProgressMotion::to(None, 35., 50., start);
        let next_click = start + Duration::from_millis(75);
        let (displayed, running) = first.sample(next_click);
        assert!(running && (35. ..50.).contains(&displayed));
        let second = ProgressMotion::to(Some(first), 50., 65., next_click);
        assert_eq!(second.sample(next_click), (displayed, true));
        assert_eq!(second.sample(next_click + PROGRESS_DURATION), (65., false));
    }
}
