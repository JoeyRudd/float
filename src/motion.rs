//! CSS-style easing, sampled into the cubic segments DirectComposition plays.
//!
//! DirectComposition runs animations inside the Windows compositor, so the app
//! does no work per frame. It only accepts cubics in time, while a CSS
//! `cubic-bezier` is a curve in (time, value), so each curve is split into short
//! Hermite pieces that match its value and slope at every joint.

const PIECES: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

/// Shape movement, from the design: about 1% overshoot.
pub const MOVE: Curve = Curve::new(0.25, 1.18, 0.4, 1.0);
/// The CSS default, used by fades.
pub const EASE: Curve = Curve::new(0.25, 0.1, 0.25, 1.0);
pub const EASE_IN_OUT: Curve = Curve::new(0.42, 0.0, 0.58, 1.0);

fn bez(a: f64, b: f64, s: f64) -> f64 {
    let r = 1.0 - s;
    3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
}

fn dbez(a: f64, b: f64, s: f64) -> f64 {
    let r = 1.0 - s;
    3.0 * r * r * a + 6.0 * r * s * (b - a) + 3.0 * s * s * (1.0 - b)
}

impl Curve {
    pub const fn new(x1: f64, y1: f64, x2: f64, y2: f64) -> Self {
        Self { x1, y1, x2, y2 }
    }

    /// Progress at time `x`, both in 0..=1.
    pub fn value(&self, x: f64) -> f64 {
        if x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..40 {
            let mid = (lo + hi) / 2.0;
            if bez(self.x1, self.x2, mid) < x {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        bez(self.y1, self.y2, (lo + hi) / 2.0)
    }

    /// (time, value, slope) at the joints between pieces.
    fn joints(&self) -> impl Iterator<Item = (f64, f64, f64)> + '_ {
        (0..=PIECES).map(|i| {
            let s = i as f64 / PIECES as f64;
            let dx = dbez(self.x1, self.x2, s).max(1e-6);
            (bez(self.x1, self.x2, s), bez(self.y1, self.y2, s), dbez(self.y1, self.y2, s) / dx)
        })
    }
}

/// `value = c[0] + c[1]*t + c[2]*t^2 + c[3]*t^3`, with `t` in seconds after `begin`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub begin: f64,
    pub c: [f64; 4],
}

/// One value moving to a target. Times are in seconds on the caller's clock.
#[derive(Clone, Copy, Debug)]
pub struct Track {
    from: f64,
    pub to: f64,
    start: f64,
    delay: f64,
    dur: f64,
    curve: Curve,
}

impl Track {
    pub fn fixed(v: f64) -> Self {
        Self { from: v, to: v, start: 0.0, delay: 0.0, dur: 0.0, curve: EASE }
    }

    pub fn at(&self, now: f64) -> f64 {
        let t = now - self.start - self.delay;
        if self.dur <= 0.0 || t >= self.dur {
            return self.to;
        }
        self.from + (self.to - self.from) * self.curve.value(t / self.dur)
    }

    /// Head for `to` from wherever the value is right now.
    pub fn retarget(&mut self, to: f64, now: f64, delay: f64, dur: f64, curve: Curve) {
        *self = Self { from: self.at(now), to, start: now, delay, dur, curve };
    }

    /// The same movement, shifted by a constant.
    pub fn offset(&self, by: f64) -> Self {
        Self { from: self.from + by, to: self.to + by, ..*self }
    }

    pub fn is_still(&self) -> bool {
        self.dur <= 0.0 || self.from == self.to
    }

    pub fn end(&self) -> f64 {
        self.delay + self.dur
    }

    pub fn segments(&self) -> Vec<Segment> {
        let mut out = Vec::with_capacity(PIECES + 1);
        if self.delay > 0.0 {
            out.push(Segment { begin: 0.0, c: [self.from, 0.0, 0.0, 0.0] });
        }
        hermite(&self.curve, self.from, self.to, self.delay, self.dur, &mut out);
        out
    }
}

fn hermite(curve: &Curve, from: f64, to: f64, begin: f64, dur: f64, out: &mut Vec<Segment>) {
    let span = to - from;
    let mut prev: Option<(f64, f64, f64)> = None;
    for (x, y, m) in curve.joints() {
        let next = (x * dur, from + y * span, m * span / dur);
        if let Some((t0, v0, m0)) = prev {
            let (t1, v1, m1) = next;
            let h = t1 - t0;
            let d = (v1 - v0) / h;
            out.push(Segment {
                begin: begin + t0,
                c: [v0, m0, (3.0 * d - 2.0 * m0 - m1) / h, (m0 + m1 - 2.0 * d) / (h * h)],
            });
        }
        prev = Some(next);
    }
}

/// One full there-and-back cycle for a playing bar, starting `phase` seconds in.
/// Each half lasts `half` seconds. Repeat it every `2 * half` seconds.
pub fn bar_cycle(low: f64, high: f64, half: f64, phase: f64) -> Vec<Segment> {
    let mut cycle = Vec::new();
    hermite(&EASE_IN_OUT, low, high, 0.0, half, &mut cycle);
    hermite(&EASE_IN_OUT, high, low, half, half, &mut cycle);
    let period = 2.0 * half;
    let phase = phase.rem_euclid(period);
    // Cut the cycle at `phase` and move the front part to the back.
    let cut = cycle.iter().rposition(|s| s.begin <= phase).unwrap_or(0);
    let d = phase - cycle[cut].begin;
    let c = cycle[cut].c;
    let shifted = [
        c[0] + d * (c[1] + d * (c[2] + d * c[3])),
        c[1] + d * (2.0 * c[2] + 3.0 * c[3] * d),
        c[2] + 3.0 * c[3] * d,
        c[3],
    ];
    let mut out = vec![Segment { begin: 0.0, c: shifted }];
    out.extend(cycle[cut + 1..].iter().map(|s| Segment { begin: s.begin - phase, c: s.c }));
    out.extend(cycle[..cut].iter().map(|s| Segment { begin: s.begin + period - phase, c: s.c }));
    if d > 1e-9 {
        out.push(Segment { begin: period - d, c });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(segs: &[Segment], t: f64) -> f64 {
        let s = segs.iter().rev().find(|s| s.begin <= t + 1e-12).unwrap();
        let d = t - s.begin;
        s.c[0] + d * (s.c[1] + d * (s.c[2] + d * s.c[3]))
    }

    #[test]
    fn move_overshoots_by_about_one_percent() {
        let peak = (0..=1000).map(|i| MOVE.value(i as f64 / 1000.0)).fold(0.0, f64::max);
        assert!(peak > 1.004 && peak < 1.015, "peak {peak}");
    }

    #[test]
    fn segments_follow_the_css_curve() {
        for curve in [MOVE, EASE, EASE_IN_OUT] {
            let mut t = Track::fixed(216.0);
            t.retarget(472.0, 10.0, 0.08, 0.4, curve);
            let segs = t.segments();
            for i in 0..=480 {
                let at = i as f64 / 1000.0;
                let (a, b) = (play(&segs, at), t.at(10.0 + at));
                assert!((a - b).abs() < 0.25, "{curve:?} at {at}: {a} vs {b}");
            }
        }
    }

    #[test]
    fn interrupted_move_starts_from_current_value() {
        let mut t = Track::fixed(0.0);
        t.retarget(100.0, 0.0, 0.0, 0.4, MOVE);
        let mid = t.at(0.1);
        t.retarget(0.0, 0.1, 0.0, 0.4, MOVE);
        assert!((t.at(0.1) - mid).abs() < 1e-9);
        assert_eq!(t.at(1.0), 0.0);
    }

    #[test]
    fn zero_duration_jumps() {
        let mut t = Track::fixed(5.0);
        t.retarget(9.0, 1.0, 0.0, 0.0, MOVE);
        assert_eq!(t.at(1.0), 9.0);
        assert!(t.is_still());
    }

    #[test]
    fn bar_cycle_loops_without_a_jump() {
        for phase in [0.0, 0.1, 0.5, 0.8, 1.3] {
            let segs = bar_cycle(0.35, 1.0, 0.8, phase);
            assert!((play(&segs, 0.0) - play(&segs, 1.6 - 1e-9)).abs() < 1e-3, "phase {phase}");
            for w in segs.windows(2) {
                assert!(w[0].begin < w[1].begin);
                let end = play(&w[..1], w[1].begin);
                assert!((end - w[1].c[0]).abs() < 1e-6);
            }
        }
    }
}
