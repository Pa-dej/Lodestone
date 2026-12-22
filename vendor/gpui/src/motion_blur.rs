use crate::{Pixels, Point, px};
use std::time::Instant;

/// Tracks two-dimensional motion to produce a fading trail behind a moving position.
#[derive(Default)]
pub struct MotionBlur {
    previous: Option<(Point<Pixels>, Instant)>,
    velocity: Point<f32>,
}

impl MotionBlur {
    /// Samples the current position in a consistent coordinate space and returns the trail offset.
    /// Strength is a multiplier from zero (disabled) to three.
    pub fn sample(
        &mut self,
        position: Point<Pixels>,
        strength: f32,
        now: Instant,
    ) -> Point<Pixels> {
        let strength = strength.clamp(0., 3.);
        if strength == 0. {
            *self = Self::default();
            return Point::default();
        }
        let Some((previous, time)) = self.previous.replace((position, now)) else {
            return Point::default();
        };
        let elapsed = now
            .saturating_duration_since(time)
            .as_secs_f32()
            .max(1. / 240.);
        let speed = (position - previous)
            .map(|delta| (f32::from(delta) / elapsed.min(1. / 30.)).clamp(-2100., 2100.));
        if speed.x * self.velocity.x + speed.y * self.velocity.y < 0. {
            self.velocity = Point::default();
        }
        self.velocity += (speed - self.velocity).map(|delta| delta * (1. - (-elapsed * 55.).exp()));
        let speed = self.velocity.x.hypot(self.velocity.y);
        let exposure = (speed * 0.016).min(16.);
        if exposure * strength < 0.35 {
            self.velocity = Point::default();
            return Point::default();
        }
        self.velocity
            .map(|value| px(value * (-exposure * strength / speed)))
    }
}
