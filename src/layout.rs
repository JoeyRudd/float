//! Shape geometry and hit areas, in the prototype's pixels at 100% scale.

/// The prototype draws on a 1280-wide desktop. The window covers x = 320..960 of it.
const ORIGIN: f64 = 320.0;
pub const WIN_W: f64 = 640.0;
pub const WIN_H: f64 = 132.0;
/// Strip along the top edge of the screen that brings a hidden notch back.
pub const EDGE: Rect = Rect { l: 220.0, t: 0.0, w: 200.0, h: 6.0, r: 0.0 };

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub l: f64,
    pub t: f64,
    pub w: f64,
    pub h: f64,
    /// Corner radius.
    pub r: f64,
}

impl Rect {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.l && y >= self.t && x < self.l + self.w && y < self.t + self.h
    }
}

const fn g(l: f64, w: f64, h: f64, r: f64, t: f64) -> Rect {
    Rect { l: l - ORIGIN, t, w, h, r }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Hide,
    Clock,
    Load,
    Timer,
    Play,
    Full,
    Volume,
    Mic,
    File,
}

/// What is drawn inside a shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    Clock,
    Load,
    Timer,
    Play,
    Full,
    Volume,
    Mic,
    File,
    SideTimer,
    Output,
    BubbleClock,
    BubbleLoad,
}

impl Content {
    pub fn size(self) -> (f64, f64) {
        match self {
            Content::Clock => (68.0, 36.0),
            Content::Load => (196.0, 36.0),
            Content::Timer => (72.0, 36.0),
            Content::Play => (216.0, 36.0),
            Content::Full => (472.0, 112.0),
            Content::Volume => (248.0, 36.0),
            Content::Mic => (132.0, 36.0),
            Content::File => (264.0, 72.0),
            Content::SideTimer => (64.0, 36.0),
            Content::Output => (36.0, 36.0),
            Content::BubbleClock | Content::BubbleLoad => (132.0, 52.0),
        }
    }
}

/// Main shape first, then the two extras. Unused extras wait behind the main shape.
pub fn shapes(view: View, side_timer: bool) -> [Rect; 3] {
    let tucked = g(628.0, 24.0, 24.0, 12.0, 14.0);
    let gone = Rect { t: -44.0, ..tucked };
    let pill = |l, w| g(l, w, 36.0, 18.0, 8.0);
    match view {
        View::Hide => [g(606.0, 68.0, 36.0, 18.0, -44.0), gone, gone],
        View::Clock => [pill(606.0, 68.0), tucked, tucked],
        View::Load => [pill(542.0, 196.0), tucked, tucked],
        View::Timer => [pill(604.0, 72.0), tucked, tucked],
        View::Play if side_timer => [pill(497.0, 216.0), pill(719.0, 64.0), tucked],
        View::Play => [pill(532.0, 216.0), tucked, tucked],
        View::Full => [
            g(334.0, 472.0, 112.0, 24.0, 8.0),
            g(814.0, 132.0, 52.0, 20.0, 8.0),
            g(814.0, 132.0, 52.0, 20.0, 68.0),
        ],
        View::Volume => [pill(495.0, 248.0), pill(749.0, 36.0), tucked],
        View::Mic => [pill(574.0, 132.0), tucked, tucked],
        View::File => [g(508.0, 264.0, 72.0, 24.0, 8.0), tucked, tucked],
    }
}

pub fn contents(view: View, side_timer: bool) -> [Option<Content>; 3] {
    use Content as C;
    match view {
        // A hidden notch keeps the clock on it while it slides away.
        View::Hide | View::Clock => [Some(C::Clock), None, None],
        View::Load => [Some(C::Load), None, None],
        View::Timer => [Some(C::Timer), None, None],
        View::Play => [Some(C::Play), side_timer.then_some(C::SideTimer), None],
        View::Full => [Some(C::Full), Some(C::BubbleClock), Some(C::BubbleLoad)],
        View::Volume => [Some(C::Volume), Some(C::Output), None],
        View::Mic => [Some(C::Mic), None, None],
        View::File => [Some(C::File), None, None],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Prev,
    Toggle,
    Next,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Open,
    Button(Button),
    /// Position along the seek bar, 0..=1.
    Seek(f64),
    /// Position along the volume bar, 0..=1.
    Volume(f64),
    Mic,
    Output,
}

const fn local(l: f64, t: f64, w: f64, h: f64) -> Rect {
    Rect { l, t, w, h, r: 0.0 }
}
/// Rectangles inside the open notch, measured from its top left corner.
pub const BUTTONS: [(Button, Rect); 3] = [
    (Button::Prev, local(332.0, 10.0, 44.0, 44.0)),
    (Button::Toggle, local(376.0, 10.0, 44.0, 44.0)),
    (Button::Next, local(420.0, 10.0, 44.0, 44.0)),
];
/// Room for each time label, which grows with the length of the song.
pub fn time_width(length: f64) -> f64 {
    match length {
        l if l >= 3600.0 => 50.0,
        l if l >= 600.0 => 36.0,
        _ => 28.0,
    }
}

pub fn seek_bar(length: f64) -> Rect {
    let side = time_width(length) + 10.0;
    local(132.0 + side, 76.0, 322.0 - 2.0 * side, 24.0)
}
pub const VOLUME: Rect = local(42.0, 0.0, 154.0, 36.0);

pub fn along(bar: Rect, x: f64) -> f64 {
    ((x - bar.l) / bar.w).clamp(0.0, 1.0)
}

/// Which control is at a point in window coordinates.
pub fn hit(view: View, side_timer: bool, length: f64, x: f64, y: f64) -> Option<Hit> {
    let s = shapes(view, side_timer);
    if view == View::Hide {
        return EDGE.contains(x, y).then_some(Hit::Open);
    }
    if s[0].contains(x, y) {
        let (x, y) = (x - s[0].l, y - s[0].t);
        return match view {
            View::Full => BUTTONS
                .iter()
                .find(|(_, r)| r.contains(x, y))
                .map(|(b, _)| Hit::Button(*b))
                .or_else(|| {
                    let bar = seek_bar(length);
                    (length > 0.0 && bar.contains(x, y)).then(|| Hit::Seek(along(bar, x)))
                }),
            View::Volume => VOLUME.contains(x, y).then(|| Hit::Volume(along(VOLUME, x))),
            View::Mic => Some(Hit::Mic),
            View::File => None,
            _ => Some(Hit::Open),
        };
    }
    (view == View::Volume && s[1].contains(x, y)).then_some(Hit::Output)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [View; 9] = [
        View::Hide,
        View::Clock,
        View::Load,
        View::Timer,
        View::Play,
        View::Full,
        View::Volume,
        View::Mic,
        View::File,
    ];

    #[test]
    fn every_group_is_centred() {
        for v in ALL {
            for timer in [false, true] {
                let (s, c) = (shapes(v, timer), contents(v, timer));
                let used = || s.iter().zip(&c).filter(|(_, c)| c.is_some()).map(|(s, _)| s);
                let l = used().map(|r| r.l).fold(f64::MAX, f64::min);
                let r = used().map(|r| r.l + r.w).fold(0.0, f64::max);
                assert_eq!((l + r) / 2.0, WIN_W / 2.0, "{v:?} timer {timer}");
            }
        }
    }

    #[test]
    fn content_fills_its_shape() {
        for v in ALL {
            for timer in [false, true] {
                for (s, c) in shapes(v, timer).iter().zip(contents(v, timer)) {
                    if let Some(c) = c {
                        assert_eq!((s.w, s.h), c.size(), "{v:?} {c:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn gaps_hit_nothing() {
        // Between the open notch and its bubbles, and between the bubbles.
        assert_eq!(hit(View::Full, false, 221.0, 490.0, 60.0), None);
        assert_eq!(hit(View::Full, false, 221.0, 560.0, 64.0), None);
        // Between the playing pill and the timer.
        assert_eq!(hit(View::Play, true, 221.0, 396.0, 26.0), None);
    }

    #[test]
    fn controls_are_where_they_are_drawn() {
        let o = shapes(View::Full, false)[0];
        let h = |x, y| hit(View::Full, false, 221.0, o.l + x, o.t + y);
        assert_eq!(h(398.0, 32.0), Some(Hit::Button(Button::Toggle)));
        assert_eq!(h(293.0, 88.0), Some(Hit::Seek(0.5)));
        assert_eq!(h(50.0, 50.0), None);
        // No seeking when the length is unknown.
        assert_eq!(hit(View::Full, false, 0.0, o.l + 293.0, o.t + 88.0), None);
        assert_eq!(hit(View::Play, false, 221.0, 320.0, 20.0), Some(Hit::Open));
        assert_eq!(hit(View::Hide, false, 221.0, 320.0, 2.0), Some(Hit::Open));
        assert_eq!(hit(View::Hide, false, 221.0, 320.0, 20.0), None);
    }
}
