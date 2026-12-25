//! Shape geometry and hit areas, in the prototype's pixels at 100% scale.

use crate::pieces::{Piece, Placed, Spot, Step, grid, row};

pub const WIN_W: f64 = 700.0;
pub const WIN_H: f64 = 132.0;
const MIDDLE: f64 = WIN_W / 2.0;
/// Space above the notch.
const TOP: f64 = 8.0;
/// Strip along the top edge of the screen that brings a hidden notch back.
pub const EDGE: Rect = Rect { l: 250.0, t: 0.0, w: 200.0, h: 6.0, r: 0.0 };
/// The least that counts as over the notch for a file being dragged.
const CATCH: Rect = Rect { l: 170.0, t: 0.0, w: 360.0, h: 84.0, r: 0.0 };
/// One per piece in the order of `Piece::ALL`, then those only used while arranging.
/// The first one also shows messages such as a volume change.
pub const SHAPES: usize = 11;
pub const MAIN: usize = Piece::Music as usize;
/// Where the piece being dragged will land.
pub const HOLE: usize = 8;
/// What can be changed about the picked piece, and the pieces to choose from.
pub const BAR: usize = 9;
pub const PANEL: usize = 10;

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

    pub fn middle(&self) -> (f64, f64) {
        (self.l + self.w / 2.0, self.t + self.h / 2.0)
    }
}

/// Corners are rounder on pieces that take both rows.
pub fn corner(h: f64) -> f64 {
    match h {
        h if h > 60.0 => 24.0,
        h if h > 40.0 => 20.0,
        _ => 18.0,
    }
}

/// A spot measured from the middle of the top edge, in the window.
pub fn seat([x, y, w, h]: Spot, top: f64) -> Rect {
    Rect { l: MIDDLE + x, t: top + y, w, h, r: corner(h) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Hide,
    /// The closed notch.
    Rest,
    Full,
    Volume,
    Mic,
    File,
    /// The timer ran out.
    Done,
    /// The person is moving pieces around.
    Arrange,
}

/// What is drawn inside a shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    /// A piece of the open notch.
    Piece(Piece, Step),
    /// A piece of the closed notch, and how many readings PC load has.
    Pill(Piece, usize),
    Volume,
    Mic,
    File,
    Output,
    Done,
    Hole(u16, u16),
    /// How wide it is.
    Bar(u16),
    Panel(u16),
}

impl Content {
    pub fn size(self) -> (f64, f64) {
        match self {
            Content::Piece(p, step) => p.size(step),
            Content::Pill(p, readings) => (p.pill(readings), 36.0),
            Content::Volume => (248.0, 36.0),
            Content::Mic | Content::Done => (132.0, 36.0),
            Content::File => (264.0, 72.0),
            Content::Output => (36.0, 36.0),
            Content::Hole(w, h) => (w as f64, h as f64),
            Content::Bar(w) => (w as f64, 44.0),
            Content::Panel(h) => (WIN_W, h as f64),
        }
    }
}

/// Unused shapes wait here, out of sight.
const TUCKED: Rect = Rect { l: MIDDLE - 12.0, t: 14.0, w: 24.0, h: 24.0, r: 12.0 };
/// A hidden notch slides up to here.
const ABOVE: Rect = Rect { l: MIDDLE - 34.0, t: -44.0, w: 68.0, h: 36.0, r: 18.0 };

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
    /// Position along a volume bar, 0..=1.
    Volume(f64),
    Mic,
    Output,
    /// A piece that does something when clicked.
    Piece(Piece),
    /// The held file.
    File,
    /// The message that the timer ran out.
    Done,
}

const fn local(l: f64, t: f64, w: f64, h: f64) -> Rect {
    Rect { l, t, w, h, r: 0.0 }
}

/// The music buttons of each size, measured from the top left corner of the piece.
pub fn buttons(step: Step, whole: bool) -> Vec<(Button, Rect)> {
    let at = |b, l, t| (b, local(l, t, 44.0, 44.0));
    let three = |l: f64, t| {
        vec![at(Button::Prev, l, t), at(Button::Toggle, l + 44.0, t), at(Button::Next, l + 88.0, t)]
    };
    match step {
        Step::Small => vec![at(Button::Toggle, 178.0, 4.0), at(Button::Next, 220.0, 4.0)],
        // In the middle of the room beside the cover, or of the whole piece under it.
        Step::Medium => three(if whole { 70.0 } else { 126.0 }, 62.0),
        Step::Large => three(342.0, 10.0),
    }
}

/// Room for a whole picture: where it starts, and how tall it is.
pub fn frame(what: Content) -> (f64, f64) {
    match what {
        Content::Piece(_, Step::Large) => (10.0, 92.0),
        Content::Piece(_, Step::Medium) => (12.0, 44.0),
        Content::Piece(_, Step::Small) => (8.0, 36.0),
        _ => (8.0, 24.0),
    }
}

/// Where the words beside the cover start. `aspect` is the shape of a picture that is
/// shown whole, or `None` for one that blends in.
pub fn beside(what: Content, aspect: Option<f64>) -> f64 {
    let Some(aspect) = aspect else {
        return match what {
            Content::Piece(_, Step::Small) => 66.0,
            Content::Piece(..) => 132.0,
            _ => 46.0,
        };
    };
    let (l, h) = frame(what);
    l + h * aspect + if h > 40.0 { 14.0 } else { 10.0 }
}

/// Room for each time label, which grows with the length of the song.
pub fn time_width(length: f64) -> f64 {
    match length {
        l if l >= 3600.0 => 50.0,
        l if l >= 600.0 => 36.0,
        _ => 28.0,
    }
}

/// In the large music piece.
pub fn seek_bar(length: f64, aspect: Option<f64>) -> Rect {
    let l = beside(Content::Piece(Piece::Music, Step::Large), aspect);
    let side = time_width(length) + 10.0;
    local(l + side, 76.0, 464.0 - l - 2.0 * side, 24.0)
}

/// In the message about the volume.
pub const VOLUME: Rect = local(42.0, 0.0, 154.0, 36.0);

/// In the volume piece.
pub fn volume_bar(step: Step) -> Rect {
    local(44.0, 0.0, if step == Step::Small { 72.0 } else { 172.0 }, 52.0)
}

pub fn along(bar: Rect, x: f64) -> f64 {
    ((x - bar.l) / bar.w).clamp(0.0, 1.0)
}

/// Where everything is while the person moves pieces around.
#[derive(Clone, Debug, PartialEq)]
pub struct Bench {
    /// The notch being arranged is the closed one.
    pub closed: bool,
    /// Which piece is being dragged, and where it is.
    pub drag: Option<(Piece, Step, Rect)>,
    pub bar: Rect,
    pub panel: Rect,
}

/// Space above the notch while it is being arranged.
pub const BENCH_TOP: f64 = 24.0;

/// Everything that decides where things are.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub view: View,
    pub open: Vec<Placed>,
    /// The pieces the closed notch shows right now.
    pub rest: Vec<Piece>,
    /// How many readings PC load shows, 1 to 3.
    pub readings: usize,
    /// Length of the song in seconds, or zero.
    pub length: f64,
    /// Width over height of the cover, when all of it is shown.
    pub aspect: Option<f64>,
    pub bench: Option<Bench>,
}

impl Plan {
    /// A view as it is with the default settings while a song plays.
    pub fn new(view: View) -> Self {
        Self {
            view,
            open: crate::settings::Settings::default().open,
            rest: vec![Piece::Music],
            readings: 3,
            length: 0.0,
            aspect: None,
            bench: None,
        }
    }

    /// What is on screen: which shape, where it is and what is in it.
    fn used(&self) -> Vec<(usize, Rect, Content)> {
        let pill = |x: f64, c: Content| {
            let (w, h) = c.size();
            seat([x, 0.0, w, h], TOP)
        };
        let alone = |c: Content| {
            let (w, _) = c.size();
            let r = pill(-w / 2.0, c);
            vec![(MAIN, if c == Content::File { Rect { r: 24.0, ..r } } else { r }, c)]
        };
        match self.view {
            View::Hide => vec![],
            View::Rest => self.pills(TOP),
            View::Full => self.pieces(TOP),
            View::Volume => {
                // 248 for the volume, 6 between them, 36 for the output.
                let out = (Piece::Output as usize, pill(109.0, Content::Output), Content::Output);
                vec![(MAIN, pill(-145.0, Content::Volume), Content::Volume), out]
            }
            View::Mic => alone(Content::Mic),
            View::File => alone(Content::File),
            View::Done => alone(Content::Done),
            View::Arrange => self.benched(),
        }
    }

    fn pills(&self, top: f64) -> Vec<(usize, Rect, Content)> {
        let spots = row(&self.rest, self.readings).unwrap_or_default();
        let each = self.rest.iter().zip(spots);
        each.map(|(p, s)| (*p as usize, seat(s, top), Content::Pill(*p, self.readings))).collect()
    }

    fn pieces(&self, top: f64) -> Vec<(usize, Rect, Content)> {
        let spots = grid(&self.open).unwrap_or_default();
        let each = self.open.iter().zip(spots);
        each.map(|(p, s)| (p.piece as usize, seat(s, top), Content::Piece(p.piece, p.step)))
            .collect()
    }

    fn benched(&self) -> Vec<(usize, Rect, Content)> {
        let Some(b) = &self.bench else { return vec![] };
        let mut all = if b.closed { self.pills(BENCH_TOP) } else { self.pieces(BENCH_TOP) };
        if let Some((piece, step, at)) = b.drag {
            if let Some(i) = all.iter().position(|(i, ..)| *i == piece as usize) {
                let r = all.remove(i).1;
                all.push((HOLE, r, Content::Hole(r.w as u16, r.h as u16)));
            }
            let what = if b.closed {
                Content::Pill(piece, self.readings)
            } else {
                Content::Piece(piece, step)
            };
            all.push((piece as usize, at, what));
        }
        all.push((BAR, b.bar, Content::Bar(b.bar.w as u16)));
        all.push((PANEL, b.panel, Content::Panel(b.panel.h as u16)));
        all
    }

    pub fn shapes(&self) -> [Rect; SHAPES] {
        let mut out = [if self.view == View::Hide { ABOVE } else { TUCKED }; SHAPES];
        for (i, r, _) in self.used() {
            out[i] = r;
        }
        out
    }

    pub fn contents(&self) -> [Option<Content>; SHAPES] {
        let mut out = [None; SHAPES];
        for (i, _, c) in self.used() {
            out[i] = Some(c);
        }
        out
    }

    /// Where a file being dragged counts as over the notch. It covers every resting notch,
    /// so the notch can change shape under the pointer without letting go of it.
    pub fn catch(&self) -> Rect {
        let half = row(&self.rest, self.readings)
            .and_then(|s| s.first().map(|s| -s[0]))
            .unwrap_or(0.0)
            .max(CATCH.w / 2.0);
        Rect { l: MIDDLE - half, w: half * 2.0, ..CATCH }
    }

    /// From the edge of the screen down to the notch, as wide as it is.
    pub fn above(&self) -> Rect {
        let used = self.used();
        let l = used.iter().map(|(_, r, _)| r.l).fold(EDGE.l, f64::min);
        let r = used.iter().map(|(_, r, _)| r.l + r.w).fold(EDGE.l + EDGE.w, f64::max);
        Rect { l, t: 0.0, w: r - l, h: TOP + 12.0, r: 0.0 }
    }

    /// The bar someone is dragging along, in window coordinates.
    pub fn bar(&self, hit: Hit) -> Option<Rect> {
        self.used().into_iter().find_map(|(_, r, c)| {
            let bar = match (hit, c) {
                (Hit::Seek(_), Content::Piece(Piece::Music, Step::Large)) => {
                    seek_bar(self.length, self.aspect)
                }
                (Hit::Volume(_), Content::Volume) => VOLUME,
                (Hit::Volume(_), Content::Piece(Piece::Volume, step)) => volume_bar(step),
                _ => return None,
            };
            Some(Rect { l: r.l + bar.l, t: r.t + bar.t, ..bar })
        })
    }

    /// Which control is at a point in window coordinates.
    pub fn hit(&self, x: f64, y: f64) -> Option<Hit> {
        if self.view == View::Hide {
            return EDGE.contains(x, y).then_some(Hit::Open);
        }
        let (_, r, content) = self.used().into_iter().find(|(_, r, _)| r.contains(x, y))?;
        let (x, y) = (x - r.l, y - r.t);
        match content {
            Content::Piece(Piece::Music, step) => buttons(step, self.aspect.is_some())
                .into_iter()
                .find(|(_, r)| r.contains(x, y))
                .map(|(b, _)| Hit::Button(b))
                .or_else(|| {
                    let bar = seek_bar(self.length, self.aspect);
                    let on = step == Step::Large && self.length > 0.0 && bar.contains(x, y);
                    on.then(|| Hit::Seek(along(bar, x)))
                }),
            Content::Volume => VOLUME.contains(x, y).then(|| Hit::Volume(along(VOLUME, x))),
            Content::Piece(Piece::Volume, step) => {
                let bar = volume_bar(step);
                bar.contains(x, y).then(|| Hit::Volume(along(bar, x)))
            }
            Content::Piece(p @ (Piece::Timer | Piece::Mic | Piece::Output), _) => {
                Some(Hit::Piece(p))
            }
            Content::Piece(Piece::Files, _) | Content::File | Content::Pill(Piece::Files, _) => {
                Some(Hit::File)
            }
            Content::Piece(..) => None,
            Content::Mic => Some(Hit::Mic),
            Content::Output => Some(Hit::Output),
            Content::Done => Some(Hit::Done),
            Content::Pill(..) => Some(Hit::Open),
            Content::Hole(..) | Content::Bar(_) | Content::Panel(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pieces::placed;

    fn every() -> Vec<Plan> {
        let mut all = Vec::new();
        let rests = [
            vec![Piece::Music],
            vec![Piece::Music, Piece::Timer, Piece::Files],
            vec![Piece::Clock],
            vec![Piece::Load, Piece::Mic, Piece::Volume, Piece::Output],
        ];
        let opens = [
            Plan::new(View::Full).open,
            vec![placed(Piece::Music, Step::Medium), placed(Piece::Volume, Step::Medium)],
            vec![placed(Piece::Clock, Step::Large)],
        ];
        for view in [View::Rest, View::Full, View::Volume, View::Mic, View::File, View::Done] {
            for rest in &rests {
                for open in &opens {
                    for readings in 1..=3 {
                        let (rest, open) = (rest.clone(), open.clone());
                        all.push(Plan { rest, open, readings, length: 221.0, ..Plan::new(view) });
                    }
                }
            }
        }
        all
    }

    fn full(open: Vec<Placed>) -> Plan {
        Plan { open, length: 221.0, ..Plan::new(View::Full) }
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
    fn a_dragged_file_stays_over_any_resting_notch() {
        for p in every().into_iter().filter(|p| p.view != View::Full) {
            let area = p.catch();
            for (r, c) in p.shapes().iter().zip(p.contents()) {
                let inside = r.l >= area.l && r.l + r.w <= area.l + area.w;
                assert!(c.is_none() || inside && r.t + r.h <= area.h, "{p:?}");
            }
        }
    }

    #[test]
    fn gaps_hit_nothing() {
        let p = Plan::new(View::Full);
        // Between the music and the bubbles, and between the bubbles.
        assert_eq!(p.hit(525.0, 60.0), None);
        assert_eq!(p.hit(590.0, 64.0), None);
        let p = Plan { rest: vec![Piece::Music, Piece::Timer], ..Plan::new(View::Rest) };
        assert_eq!(p.hit(426.0, 26.0), None);
        assert_eq!(p.hit(350.0, 20.0), Some(Hit::Open));
        assert_eq!(Plan::new(View::Hide).hit(350.0, 2.0), Some(Hit::Open));
        assert_eq!(Plan::new(View::Hide).hit(350.0, 20.0), None);
    }

    #[test]
    fn controls_are_where_they_are_drawn() {
        let p = full(vec![placed(Piece::Music, Step::Large), placed(Piece::Timer, Step::Medium)]);
        let o = p.shapes()[MAIN];
        let h = |x, y| p.hit(o.l + x, o.t + y);
        assert_eq!(h(408.0, 32.0), Some(Hit::Button(Button::Toggle)));
        assert_eq!(h(298.0, 88.0), Some(Hit::Seek(0.5)));
        assert_eq!(h(50.0, 50.0), None);
        let t = p.shapes()[Piece::Timer as usize].middle();
        assert_eq!(p.hit(t.0, t.1), Some(Hit::Piece(Piece::Timer)));
        // No seeking when the length is unknown.
        let p = Plan { length: 0.0, ..p };
        assert_eq!(p.hit(o.l + 298.0, o.t + 88.0), None);
    }

    #[test]
    fn buttons_and_bars_stay_inside_their_piece() {
        for step in [Step::Small, Step::Medium, Step::Large] {
            let (w, h) = Piece::Music.size(step);
            for whole in [false, true] {
                for (_, r) in buttons(step, whole) {
                    assert!(r.l >= 0.0 && r.l + r.w <= w && r.t + r.h <= h, "{step:?}");
                }
            }
        }
        for aspect in [None, Some(0.6), Some(1.0), Some(16.0 / 9.0)] {
            for length in [100.0, 700.0, 4000.0] {
                let bar = seek_bar(length, aspect);
                assert!(bar.w > 120.0 && bar.l + bar.w < 464.0, "{aspect:?} {bar:?}");
            }
            for step in [Step::Small, Step::Medium, Step::Large] {
                let words = beside(Content::Piece(Piece::Music, step), aspect);
                let end = if step == Step::Medium { 256.0 } else { buttons(step, true)[0].1.l };
                assert!(end - words > 60.0, "{step:?} {aspect:?}");
            }
        }
        for step in [Step::Small, Step::Medium] {
            let bar = volume_bar(step);
            assert!(bar.l + bar.w < Piece::Volume.size(step).0);
        }
    }

    #[test]
    fn dragging_follows_the_piece_it_started_on() {
        let p = full(vec![placed(Piece::Clock, Step::Medium), placed(Piece::Volume, Step::Medium)]);
        let r = p.shapes()[Piece::Volume as usize];
        let bar = p.bar(Hit::Volume(0.0)).unwrap();
        assert_eq!(bar.l, r.l + 44.0);
        assert_eq!(p.bar(Hit::Seek(0.0)), None);
    }

    #[test]
    fn a_held_file_can_be_picked_up() {
        let p = Plan { rest: vec![Piece::Music, Piece::Files], ..Plan::new(View::Rest) };
        let (x, y) = p.shapes()[Piece::Files as usize].middle();
        assert_eq!(p.hit(x, y), Some(Hit::File));
        let p = full(vec![placed(Piece::Files, Step::Small)]);
        assert_eq!(p.hit(350.0, 30.0), Some(Hit::File));
    }

    #[test]
    fn a_dragged_piece_leaves_a_hole() {
        let at = Rect { l: 10.0, t: 200.0, w: 132.0, h: 52.0, r: 20.0 };
        let bench = Bench {
            closed: false,
            drag: Some((Piece::Clock, Step::Medium, at)),
            bar: Rect { l: 100.0, t: 152.0, w: 500.0, h: 44.0, r: 10.0 },
            panel: Rect { l: 0.0, t: 212.0, w: 700.0, h: 300.0, r: 12.0 },
        };
        let p = Plan { bench: Some(bench), ..Plan::new(View::Arrange) };
        assert_eq!(p.shapes()[Piece::Clock as usize], at);
        assert_eq!(p.contents()[HOLE], Some(Content::Hole(132, 52)));
        for (s, c) in p.shapes().iter().zip(p.contents()) {
            assert!(c.is_none_or(|c| c.size() == (s.w, s.h)));
        }
    }
}
