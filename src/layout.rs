//! Shape geometry and hit areas, in the prototype's pixels at 100% scale.

use crate::settings::Bubble;

/// The prototype draws on a 1280-wide desktop. The window covers x = 290..990 of it.
const ORIGIN: f64 = 290.0;
pub const WIN_W: f64 = 700.0;
pub const WIN_H: f64 = 132.0;
/// Strip along the top edge of the screen that brings a hidden notch back.
pub const EDGE: Rect = Rect { l: 250.0, t: 0.0, w: 200.0, h: 6.0, r: 0.0 };
/// Where a file being dragged counts as over the notch. It is wider than any resting
/// notch, so the notch can change shape under the pointer without letting go of it.
pub const CATCH: Rect = Rect { l: 170.0, t: 0.0, w: 360.0, h: 84.0, r: 0.0 };
/// Main shape, two extras, then the held file.
pub const SHAPES: usize = 4;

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
    /// Only a held file.
    Held,
    /// The timer ran out.
    Done,
}

/// Small shapes that join the resting notch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extras {
    pub timer: bool,
    /// A file is being held.
    pub file: bool,
}

/// What is drawn inside a shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    Clock,
    /// How many readings it shows.
    Load(usize),
    Timer,
    Play,
    Full,
    Volume,
    Mic,
    File,
    SideTimer,
    Output,
    Bubble(Bubble),
    /// The only bubble, as tall as the open notch.
    Tall(Bubble),
    /// A held file, beside the resting notch and beside the open one.
    Held,
    HeldOpen,
    Done,
}

impl Content {
    pub fn size(self) -> (f64, f64) {
        match self {
            Content::Clock => (68.0, 36.0),
            Content::Load(readings) => (load_width(readings), 36.0),
            Content::Timer => (72.0, 36.0),
            Content::Play => (216.0, 36.0),
            Content::Full => (472.0, 112.0),
            Content::Volume => (248.0, 36.0),
            Content::Mic | Content::Done => (132.0, 36.0),
            Content::File => (264.0, 72.0),
            Content::SideTimer => (64.0, 36.0),
            Content::Output | Content::Held => (36.0, 36.0),
            Content::Bubble(_) => (132.0, 52.0),
            Content::Tall(_) => (132.0, 112.0),
            Content::HeldOpen => (52.0, 52.0),
        }
    }
}

/// The resting PC load pill.
fn load_width(readings: usize) -> f64 {
    10.0 + 62.0 * readings as f64
}

/// Unused shapes wait behind the main one.
const TUCKED: Rect = g(628.0, 24.0, 24.0, 12.0, 14.0);

/// A centred row of pills, 6 px apart. A width of zero leaves that shape out.
fn row(widths: [f64; SHAPES]) -> [Rect; SHAPES] {
    let used = widths.iter().filter(|w| **w > 0.0);
    let total = used.clone().sum::<f64>() + 6.0 * (used.count() - 1) as f64;
    let mut l = 640.0 - total / 2.0;
    widths.map(|w| {
        if w == 0.0 {
            return TUCKED;
        }
        let r = g(l, w, 36.0, 18.0, 8.0);
        l += w + 6.0;
        r
    })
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
    Bubble(Bubble),
    /// The held file.
    File,
    /// The message that the timer ran out.
    Done,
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

/// Everything that decides where things are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub view: View,
    pub extras: Extras,
    pub bubbles: [Bubble; 2],
    /// How many readings PC load shows, 1 to 3.
    pub readings: usize,
    /// Length of the song in seconds, or zero.
    pub length: f64,
}

impl Plan {
    /// A view as it is with the default settings, and nothing beside it.
    pub fn new(view: View) -> Self {
        let bubbles = [Bubble::Clock, Bubble::Load];
        Self { view, extras: Extras::default(), bubbles, readings: 3, length: 0.0 }
    }

    /// Main shape first, then the extras. The held file is always last.
    pub fn shapes(&self) -> [Rect; SHAPES] {
        let file = if self.extras.file { 36.0 } else { 0.0 };
        match self.view {
            View::Hide => {
                let gone = Rect { t: -44.0, ..TUCKED };
                [g(606.0, 68.0, 36.0, 18.0, -44.0), gone, gone, gone]
            }
            View::Clock => row([68.0, 0.0, 0.0, file]),
            View::Load => row([load_width(self.readings), 0.0, 0.0, file]),
            View::Timer => row([72.0, 0.0, 0.0, file]),
            View::Play => row([216.0, if self.extras.timer { 64.0 } else { 0.0 }, 0.0, file]),
            View::Held => row([36.0, 0.0, 0.0, 0.0]),
            View::Volume => row([248.0, 36.0, 0.0, 0.0]),
            View::Mic | View::Done => row([132.0, 0.0, 0.0, 0.0]),
            View::File => [g(508.0, 264.0, 72.0, 24.0, 8.0), TUCKED, TUCKED, TUCKED],
            View::Full => self.open(),
        }
    }

    /// The open notch, its bubbles and the held file, centred as one group.
    fn open(&self) -> [Rect; SHAPES] {
        let [upper, lower] = self.bubbles.map(|b| b != Bubble::Off);
        let side = if upper || lower { 140.0 } else { 0.0 };
        let file = if self.extras.file { 60.0 } else { 0.0 };
        let l = 640.0 - (472.0 + side + file) / 2.0;
        let bubble = |on: bool, other: bool, t: f64| match (on, other) {
            (false, _) => TUCKED,
            (true, true) => g(l + 480.0, 132.0, 52.0, 20.0, t),
            (true, false) => g(l + 480.0, 132.0, 112.0, 24.0, 8.0),
        };
        [
            g(l, 472.0, 112.0, 24.0, 8.0),
            bubble(upper, lower, 8.0),
            bubble(lower, upper, 68.0),
            if self.extras.file { g(l + 480.0 + side, 52.0, 52.0, 20.0, 8.0) } else { TUCKED },
        ]
    }

    pub fn contents(&self) -> [Option<Content>; SHAPES] {
        use Content as C;
        let file = self.extras.file.then_some(C::Held);
        match self.view {
            // A hidden notch keeps the clock on it while it slides away.
            View::Hide => [Some(C::Clock), None, None, None],
            View::Clock => [Some(C::Clock), None, None, file],
            View::Load => [Some(C::Load(self.readings)), None, None, file],
            View::Timer => [Some(C::Timer), None, None, file],
            View::Play => [Some(C::Play), self.extras.timer.then_some(C::SideTimer), None, file],
            View::Held => [Some(C::Held), None, None, None],
            View::Full => {
                let [upper, lower] = match self.bubbles {
                    [Bubble::Off, Bubble::Off] => [None, None],
                    [one, Bubble::Off] => [Some(C::Tall(one)), None],
                    [Bubble::Off, one] => [None, Some(C::Tall(one))],
                    both => both.map(|b| Some(C::Bubble(b))),
                };
                [Some(C::Full), upper, lower, self.extras.file.then_some(C::HeldOpen)]
            }
            View::Volume => [Some(C::Volume), Some(C::Output), None, None],
            View::Mic => [Some(C::Mic), None, None, None],
            View::File => [Some(C::File), None, None, None],
            View::Done => [Some(C::Done), None, None, None],
        }
    }

    /// Which control is at a point in window coordinates.
    pub fn hit(&self, x: f64, y: f64) -> Option<Hit> {
        if self.view == View::Hide {
            return EDGE.contains(x, y).then_some(Hit::Open);
        }
        let mut at = self.shapes().into_iter().zip(self.contents());
        let (r, content) = at.find(|(r, c)| c.is_some() && r.contains(x, y))?;
        let (x, y) = (x - r.l, y - r.t);
        match content? {
            Content::Full => BUTTONS
                .iter()
                .find(|(_, r)| r.contains(x, y))
                .map(|(b, _)| Hit::Button(*b))
                .or_else(|| {
                    let bar = seek_bar(self.length);
                    (self.length > 0.0 && bar.contains(x, y)).then(|| Hit::Seek(along(bar, x)))
                }),
            Content::Volume => VOLUME.contains(x, y).then(|| Hit::Volume(along(VOLUME, x))),
            Content::Mic => Some(Hit::Mic),
            Content::Output => Some(Hit::Output),
            Content::Bubble(b) | Content::Tall(b) => {
                matches!(b, Bubble::Timer | Bubble::Mic).then_some(Hit::Bubble(b))
            }
            Content::SideTimer => None,
            Content::File | Content::Held | Content::HeldOpen => Some(Hit::File),
            Content::Done => Some(Hit::Done),
            Content::Clock | Content::Load(_) | Content::Timer | Content::Play => Some(Hit::Open),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [View; 11] = [
        View::Hide,
        View::Clock,
        View::Load,
        View::Timer,
        View::Play,
        View::Full,
        View::Volume,
        View::Mic,
        View::File,
        View::Held,
        View::Done,
    ];

    fn plan(view: View) -> Plan {
        Plan { bubbles: [Bubble::Clock, Bubble::Timer], length: 221.0, ..Plan::new(view) }
    }

    fn every() -> impl Iterator<Item = Plan> {
        let some = [(false, false), (true, false), (false, true), (true, true)];
        let bubbles = [
            [Bubble::Clock, Bubble::Timer],
            [Bubble::Clock, Bubble::Off],
            [Bubble::Off, Bubble::Timer],
            [Bubble::Off, Bubble::Off],
        ];
        ALL.into_iter().flat_map(move |v| {
            some.into_iter().flat_map(move |(timer, file)| {
                bubbles.into_iter().flat_map(move |bubbles| {
                    let extras = Extras { timer, file };
                    (1..=3).map(move |readings| Plan { extras, bubbles, readings, ..plan(v) })
                })
            })
        })
    }

    #[test]
    fn every_group_is_centred_and_fits() {
        for p in every() {
            let (s, c) = (p.shapes(), p.contents());
            let used = || s.iter().zip(&c).filter(|(_, c)| c.is_some()).map(|(s, _)| s);
            let l = used().map(|r| r.l).fold(f64::MAX, f64::min);
            let r = used().map(|r| r.l + r.w).fold(0.0, f64::max);
            assert_eq!((l + r) / 2.0, WIN_W / 2.0, "{p:?}");
            assert!(l >= 4.0, "{p:?}");
        }
    }

    #[test]
    fn content_fills_its_shape() {
        for p in every() {
            for (s, c) in p.shapes().iter().zip(p.contents()) {
                if let Some(c) = c {
                    assert_eq!((s.w, s.h), c.size(), "{p:?} {c:?}");
                }
            }
        }
    }

    #[test]
    fn shapes_match_the_prototype() {
        let at = |v, timer| {
            let extras = Extras { timer, file: false };
            Plan { extras, ..plan(v) }.shapes().map(|r| r.l + ORIGIN)
        };
        assert_eq!(at(View::Play, true)[..2], [497.0, 719.0]);
        assert_eq!(at(View::Play, false)[0], 532.0);
        assert_eq!(at(View::Volume, false)[..2], [495.0, 749.0]);
        assert_eq!(at(View::Mic, false)[0], 574.0);
        assert_eq!(at(View::Load, false)[0], 542.0);
        assert_eq!(at(View::Full, false)[..3], [334.0, 814.0, 814.0]);
    }

    #[test]
    fn a_dragged_file_stays_over_any_resting_notch() {
        for p in every().filter(|p| p.view != View::Full && p.view != View::Hide) {
            for (r, c) in p.shapes().iter().zip(p.contents()) {
                let inside = r.l >= CATCH.l && r.l + r.w <= CATCH.l + CATCH.w;
                assert!(c.is_none() || inside && r.t + r.h <= CATCH.h, "{p:?}");
            }
        }
    }

    #[test]
    fn gaps_hit_nothing() {
        // Between the open notch and its bubbles, and between the bubbles.
        assert_eq!(plan(View::Full).hit(520.0, 60.0), None);
        assert_eq!(plan(View::Full).hit(590.0, 64.0), None);
        // Between the playing pill and the timer.
        let p = Plan { extras: Extras { timer: true, file: false }, ..plan(View::Play) };
        assert_eq!(p.hit(426.0, 26.0), None);
    }

    #[test]
    fn controls_are_where_they_are_drawn() {
        let p = plan(View::Full);
        let o = p.shapes()[0];
        let h = |x, y| p.hit(o.l + x, o.t + y);
        assert_eq!(h(398.0, 32.0), Some(Hit::Button(Button::Toggle)));
        assert_eq!(h(293.0, 88.0), Some(Hit::Seek(0.5)));
        assert_eq!(h(50.0, 50.0), None);
        // The clock does nothing, the timer below it does.
        assert_eq!(p.hit(590.0, 30.0), None);
        assert_eq!(p.hit(590.0, 90.0), Some(Hit::Bubble(Bubble::Timer)));
        // No seeking when the length is unknown.
        assert_eq!(Plan { length: 0.0, ..p }.hit(o.l + 293.0, o.t + 88.0), None);
        assert_eq!(plan(View::Play).hit(350.0, 20.0), Some(Hit::Open));
        assert_eq!(plan(View::Hide).hit(350.0, 2.0), Some(Hit::Open));
        assert_eq!(plan(View::Hide).hit(350.0, 20.0), None);
    }

    #[test]
    fn a_bubble_on_its_own_takes_all_the_height() {
        for bubbles in [[Bubble::Mic, Bubble::Off], [Bubble::Off, Bubble::Mic]] {
            let p = Plan { bubbles, ..plan(View::Full) };
            assert_eq!(p.hit(590.0, 20.0), Some(Hit::Bubble(Bubble::Mic)));
            assert_eq!(p.hit(590.0, 100.0), Some(Hit::Bubble(Bubble::Mic)));
        }
        let none = Plan { bubbles: [Bubble::Off; 2], ..plan(View::Full) };
        assert_eq!(none.hit(590.0, 60.0), None);
    }

    #[test]
    fn a_held_file_can_be_picked_up() {
        let file = Extras { timer: false, file: true };
        for v in [View::Play, View::Clock, View::Full] {
            let p = Plan { extras: file, ..plan(v) };
            let r = p.shapes()[3];
            assert_eq!(p.hit(r.l + r.w / 2.0, r.t + r.h / 2.0), Some(Hit::File), "{v:?}");
        }
        assert_eq!(plan(View::Held).hit(350.0, 20.0), Some(Hit::File));
    }
}
