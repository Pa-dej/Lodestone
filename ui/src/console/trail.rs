use alacritty_terminal::vte::ansi::CursorShape;
use gpui::{Bounds, Hsla, PathBuilder, Pixels, Point, Window, fill, point, px, rgb};
use std::time::{Duration, Instant};

const DECAY: Duration = Duration::from_millis(340);
const REDRAW_GRACE: Duration = Duration::from_millis(120);

pub(super) struct CursorTrail {
    pub opacity: f32,
    last: Option<Bounds<Pixels>>,
    hidden_since: Option<Instant>,
    motion: Option<Motion>,
}

struct Motion {
    from: Point<Pixels>,
    start: Instant,
}

pub(super) struct TrailFrame {
    tail: Point<Pixels>,
    head: Point<Pixels>,
    half_width: Point<Pixels>,
    opacity: f32,
}

impl CursorTrail {
    pub fn new(opacity: f32) -> Self {
        Self {
            opacity,
            last: None,
            hidden_since: None,
            motion: None,
        }
    }

    pub fn clear(&mut self) {
        *self = Self::new(self.opacity);
    }

    fn sample(&self, target: Point<Pixels>, now: Instant) -> Option<(Point<Pixels>, f32)> {
        let motion = self.motion.as_ref()?;
        let remaining = 1. - now.duration_since(motion.start).as_secs_f32() / DECAY.as_secs_f32();
        (remaining > 0.).then(|| {
            (
                target + (motion.from - target) * remaining.powi(2),
                remaining,
            )
        })
    }

    pub fn update(
        &mut self,
        cell: Option<Bounds<Pixels>>,
        shape: CursorShape,
        now: Instant,
    ) -> Option<TrailFrame> {
        let Some(cell) = cell else {
            self.clear();
            return None;
        };
        // Clink briefly hides the cursor while repainting the command line.
        if shape == CursorShape::Hidden {
            self.hidden_since.get_or_insert(now);
            return None;
        }
        if self
            .hidden_since
            .take()
            .is_some_and(|t| now.duration_since(t) > REDRAW_GRACE)
        {
            self.clear();
        }
        let old = self.last.replace(cell)?;
        if old.size.height != cell.size.height {
            self.motion = None;
            return None;
        }
        if old.origin != cell.origin {
            let from = self
                .sample(old.center(), now)
                .filter(|(tail, _)| {
                    let previous = old.center() - *tail;
                    let next = cell.center() - old.center();
                    f32::from(previous.x) * f32::from(next.x)
                        + f32::from(previous.y) * f32::from(next.y)
                        > 0.
                })
                .map_or(old.center(), |(tail, _)| tail);
            self.motion = Some(Motion { from, start: now });
        }
        let head = cell.center();
        let Some((tail, remaining)) = self.sample(head, now) else {
            self.motion = None;
            return None;
        };
        let delta = head - tail;
        let length = px(f32::from(delta.x).hypot(f32::from(delta.y)));
        if length < px(0.25) {
            self.motion = None;
            return None;
        }
        let cursor = cursor_rect(cell, shape);
        let from = self.motion.as_ref()?.from;
        let origin = from + (cursor.center() - head);
        // Keep the entire end of the trail flush with the nearest cursor edge.
        let (edge, half_width) = if from.x == head.x {
            let y = if origin.y < cursor.center().y {
                cursor.top()
            } else {
                cursor.bottom()
            };
            (
                point(cursor.center().x, y),
                point(cursor.size.width * 0.5, px(0.)),
            )
        } else {
            let left = (origin.x - cursor.left()).abs();
            let right = (origin.x - cursor.right()).abs();
            let x = if left <= right {
                cursor.left()
            } else {
                cursor.right()
            };
            (
                point(x, cursor.center().y),
                point(px(0.), cursor.size.height * 0.5),
            )
        };
        Some(TrailFrame {
            tail: edge - delta,
            head: edge,
            half_width,
            opacity: self.opacity * remaining,
        })
    }
}

pub(super) fn cursor_rect(mut cell: Bounds<Pixels>, shape: CursorShape) -> Bounds<Pixels> {
    match shape {
        CursorShape::Beam => cell.size.width = px(2.),
        CursorShape::Underline => {
            cell.origin.y = cell.bottom() - px(2.);
            cell.size.height = px(2.);
        }
        _ => {}
    }
    cell
}

impl TrailFrame {
    pub fn paint(self, color: u32, window: &mut Window) {
        let normal = self.half_width;
        let tint = Hsla::from(rgb(color)).opacity(self.opacity);
        if self.tail.x == self.head.x || self.tail.y == self.head.y {
            let a = self.tail - normal;
            let b = self.head + normal;
            let rect = Bounds::from_corners(a.min(&b), a.max(&b));
            window.paint_quad(fill(rect, tint));
            return;
        }
        let mut path = PathBuilder::fill();
        path.move_to(self.tail - normal);
        path.line_to(self.head - normal);
        path.line_to(self.head + normal);
        path.line_to(self.tail + normal);
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, tint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CursorShape::*;
    use gpui::size;

    fn cell(x: i32, y: i32) -> Option<Bounds<Pixels>> {
        Some(Bounds::new(
            point(px(x as f32 * 9.), px(y as f32 * 20.)),
            size(px(9.), px(20.)),
        ))
    }

    #[test]
    fn clink_redraw_preserves_typing_history_and_backspace() {
        let mut trail = CursorTrail::new(0.65);
        let mut t = Instant::now();
        assert!(trail.update(cell(22, 8), Block, t).is_none());
        for x in [23, 24, 23, 85, 22, 21] {
            t += Duration::from_millis(1);
            assert!(trail.update(cell(0, 8), Hidden, t).is_none());
            t += Duration::from_millis(15);
            let frame = trail.update(cell(x, 8), Block, t).unwrap();
            assert_eq!(frame.opacity, 0.65);
            assert_eq!(frame.half_width.y.abs(), px(10.));
            assert_eq!(frame.head.y, frame.tail.y);
        }
        assert!(trail.update(cell(21, 8), Block, t + DECAY).is_none());
        assert!(trail.motion.is_none());
    }

    #[test]
    fn immediate_reversal_starts_from_last_visible_cell() {
        let mut trail = CursorTrail::new(0.58);
        let t = Instant::now();
        trail.update(cell(0, 0), Block, t);
        let right = trail.update(cell(1, 0), Block, t).unwrap();
        assert_eq!(right.head.x - right.tail.x, px(9.));
        let left = trail.update(cell(0, 0), Block, t).unwrap();
        assert_eq!(left.tail.x - left.head.x, px(9.));
        trail.opacity = 0.2;
        let faded = trail.update(cell(0, 0), Block, t + DECAY / 2).unwrap();
        assert!((faded.opacity - 0.1).abs() < 0.001);
    }

    #[test]
    fn prolonged_hide_or_scrollback_discards_anchor() {
        let mut trail = CursorTrail::new(0.5);
        let t = Instant::now();
        trail.update(cell(0, 0), Block, t);
        trail.update(cell(2, 0), Hidden, t);
        assert!(trail.update(cell(20, 0), Block, t + DECAY).is_none());
        trail.update(None, Block, t + DECAY);
        assert!(trail.update(cell(0, 0), Block, t + DECAY).is_none());
    }

    #[test]
    fn trail_joins_the_whole_nearest_side_during_long_moves_and_reversals() {
        for shape in [Block, Beam, Underline] {
            let mut trail = CursorTrail::new(1.);
            let mut t = Instant::now();
            trail.update(cell(0, 0), shape, t);
            for (x, y, left) in [
                (200, 0, true),
                (0, 32, false),
                (100, 0, true),
                (0, 0, false),
            ] {
                t += Duration::from_millis(45);
                let target = cell(x, y).unwrap();
                let cursor = cursor_rect(target, shape);
                for time in [t, t + Duration::from_millis(35)] {
                    let frame = trail.update(Some(target), shape, time).unwrap();
                    let edge = if left { cursor.left() } else { cursor.right() };
                    assert_eq!(frame.head - frame.half_width, point(edge, cursor.top()));
                    assert_eq!(frame.head + frame.half_width, point(edge, cursor.bottom()));
                    assert_eq!(frame.tail.x < edge, left);
                }
            }
        }
    }

    #[test]
    fn wide_block_joins_at_the_outer_edge_of_both_cells() {
        let mut trail = CursorTrail::new(1.);
        let t = Instant::now();
        trail.update(cell(8, 0), Block, t);
        let mut wide = cell(3, 0).unwrap();
        wide.size.width *= 2.;
        let frame = trail.update(Some(wide), Block, t).unwrap();
        assert_eq!(frame.head.x, wide.right());
    }

    #[test]
    fn vertical_trail_joins_top_or_bottom() {
        let mut trail = CursorTrail::new(1.);
        let t = Instant::now();
        trail.update(cell(3, 0), Block, t);
        let down = trail.update(cell(3, 2), Block, t).unwrap();
        assert_eq!(down.head.y, cell(3, 2).unwrap().top());
        let up = trail.update(cell(3, 0), Block, t).unwrap();
        assert_eq!(up.head.y, cell(3, 0).unwrap().bottom());
    }
}
