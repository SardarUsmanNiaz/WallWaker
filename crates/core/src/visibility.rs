//! Works out how much of a monitor's desktop can actually be seen.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }

    pub fn is_empty(&self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    pub fn area(&self) -> i64 {
        if self.is_empty() {
            return 0;
        }
        (self.right as i64 - self.left as i64) * (self.bottom as i64 - self.top as i64)
    }

    pub fn intersect(&self, o: &Rect) -> Rect {
        Rect::new(
            self.left.max(o.left),
            self.top.max(o.top),
            self.right.min(o.right),
            self.bottom.min(o.bottom),
        )
    }

    /// Pushes the parts of `self` outside `hole` onto `out`: at most four pieces.
    fn subtract_into(&self, hole: &Rect, out: &mut Vec<Rect>) {
        let cut = self.intersect(hole);
        if cut.is_empty() {
            out.push(*self);
            return;
        }
        for piece in [
            Rect::new(self.left, self.top, self.right, cut.top),
            Rect::new(self.left, cut.bottom, self.right, self.bottom),
            Rect::new(self.left, cut.top, cut.left, cut.bottom),
            Rect::new(cut.right, cut.top, self.right, cut.bottom),
        ] {
            if !piece.is_empty() {
                out.push(piece);
            }
        }
    }
}

/// Fraction of `monitor` not hidden by `windows`, 0.0..=1.0.
pub fn visible_fraction(monitor: &Rect, windows: &[Rect]) -> f32 {
    let total = monitor.area();
    if total == 0 {
        return 0.0;
    }
    let (mut left, mut next) = (vec![*monitor], Vec::new());
    for window in windows {
        if left.is_empty() {
            return 0.0;
        }
        next.clear();
        for piece in &left {
            piece.subtract_into(window, &mut next);
        }
        std::mem::swap(&mut left, &mut next);
    }
    (left.iter().map(Rect::area).sum::<i64>() as f64 / total as f64) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    const MON: Rect = Rect::new(0, 0, 1000, 1000);

    #[test]
    fn nothing_open() {
        assert_eq!(visible_fraction(&MON, &[]), 1.0);
    }

    #[test]
    fn maximised_window_spills_past_the_edges() {
        assert_eq!(visible_fraction(&MON, &[Rect::new(-8, -8, 1008, 1008)]), 0.0);
    }

    #[test]
    fn two_snapped_halves_hide_everything() {
        let halves = [Rect::new(0, 0, 500, 1000), Rect::new(500, 0, 1000, 1000)];
        assert_eq!(visible_fraction(&MON, &halves), 0.0);
    }

    #[test]
    fn overlap_is_not_counted_twice() {
        let w = [Rect::new(0, 0, 500, 500), Rect::new(250, 250, 750, 750)];
        assert!((visible_fraction(&MON, &w) - 0.5625).abs() < 1e-6);
    }

    #[test]
    fn windows_on_other_monitors_do_not_matter() {
        assert_eq!(visible_fraction(&MON, &[Rect::new(1000, 0, 2000, 1000)]), 1.0);
        let left = Rect::new(-1920, 0, 0, 1080);
        assert_eq!(visible_fraction(&left, &[Rect::new(-1920, 0, -960, 1080)]), 0.5);
    }

    #[test]
    fn matches_brute_force() {
        let mon = Rect::new(0, 0, 40, 30);
        let mut seed = 7u32;
        let mut rnd = |n: i32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((seed >> 16) as i32) % n
        };
        for _ in 0..200 {
            let windows: Vec<Rect> = (0..6)
                .map(|_| {
                    let (l, t) = (rnd(50) - 10, rnd(40) - 10);
                    Rect::new(l, t, l + rnd(25), t + rnd(25))
                })
                .collect();
            let open = (0..30)
                .flat_map(|y| (0..40).map(move |x| (x, y)))
                .filter(|(x, y)| {
                    !windows.iter().any(|w| w.left <= *x && *x < w.right && w.top <= *y && *y < w.bottom)
                })
                .count();
            let got = visible_fraction(&mon, &windows);
            assert!((got - open as f32 / 1200.0).abs() < 1e-5, "{windows:?}");
        }
    }
}
