//! Moving the pieces of the notch around. No Windows calls, so it can be tested alone.
//!
//! The notch being arranged sits at the top, a bar with what can be changed about the
//! picked piece is under it, and a panel with every piece is under that.

use crate::layout::{BENCH_TOP, Bench, Rect, WIN_W, corner, seat};
use crate::pieces::{
    Piece, Placed, Resting, Step, WIDEST, When, grid, placed, resting, row, squeeze,
};
use crate::settings::{Cover, READINGS, Settings};

/// How far to pull before it counts as a drag, not a click.
const PULL: f64 = 4.0;
const BAR_T: f64 = 152.0;
const PANEL_T: f64 = 212.0;
const PANEL_H: f64 = 304.0;
/// From the top of the screen to a little under the panel.
pub const HEIGHT: f64 = PANEL_T + PANEL_H + 16.0;
/// Everything is this much bigger while arranging, so it is easier to grab.
pub const ZOOM: f64 = 1.2;
const PAST: usize = 50;

const FULL: &str = "The notch is full. Take a piece out first.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Closed(bool),
    Undo,
    Reset,
    Done,
    Step(Step),
    When(When),
    Cover(Cover),
    /// One of `READINGS`.
    Reading(usize),
    TakeOut,
    Hide,
    /// A piece in the notch, and one in the panel.
    Piece(Piece),
    Shelf(Piece),
}

/// How a control looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// One of a few joined buttons. True for the chosen one.
    Choice(bool),
    /// Goes on and off by itself.
    Pick(bool),
    Plain,
    /// The button that finishes.
    Main,
    Switch(bool),
    /// A piece in the panel. False once it is in the notch.
    Tile(bool),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub at: Rect,
    pub what: Do,
    pub label: &'static str,
    pub look: Look,
}

/// What undo puts back.
#[derive(Clone, Debug, PartialEq)]
struct Before {
    open: Vec<Placed>,
    closed: Vec<Resting>,
    load: [bool; 3],
    cover: Cover,
    hide: bool,
}

impl Before {
    fn of(s: &Settings) -> Self {
        Self {
            open: s.open.clone(),
            closed: s.closed.clone(),
            load: s.load,
            cover: s.cover,
            hide: s.hide,
        }
    }

    fn put_back(self, s: &mut Settings) {
        s.open = self.open;
        s.closed = self.closed;
        s.load = self.load;
        s.cover = self.cover;
        s.hide = self.hide;
    }
}

#[derive(Clone, Debug)]
struct Drag {
    piece: Piece,
    step: Step,
    when: When,
    /// Where on the piece it is held, from its top left corner.
    grab: (f64, f64),
    at: Rect,
    /// Over the notch, and whether it could go in.
    near: bool,
    full: bool,
    /// The settings when it started. Every move starts again from these.
    before: Before,
}

/// What a pointer move changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Moved {
    Nothing,
    /// Only where the dragged piece is.
    Slid(Piece, Rect),
    Changed,
}

#[derive(Clone, Debug, Default)]
pub struct Arrange {
    /// The closed notch is being arranged, not the open one.
    pub closed: bool,
    pub picked: Option<Piece>,
    pub over: Option<Do>,
    down: Option<(Do, f64, f64)>,
    drag: Option<Drag>,
    note: Option<&'static str>,
    past: Vec<Before>,
}

/// About how wide a label is. Labels are centred, so it doesn't have to be exact.
fn wide(label: &str) -> f64 {
    label.chars().count() as f64 * 7.0
}

impl Arrange {
    fn has(&self, s: &Settings, piece: Piece) -> bool {
        self.pieces(s).contains(&piece)
    }

    fn pieces(&self, s: &Settings) -> Vec<Piece> {
        if self.closed {
            s.closed.iter().map(|p| p.piece).collect()
        } else {
            s.open.iter().map(|p| p.piece).collect()
        }
    }

    /// Where each piece in the notch is.
    fn seats(&self, s: &Settings) -> Vec<(Piece, Rect)> {
        let pieces = self.pieces(s);
        let spots = if self.closed { row(&pieces, s.readings()) } else { grid(&s.open) };
        let spots = spots.unwrap_or_default().into_iter().map(|p| seat(p, BENCH_TOP));
        pieces.into_iter().zip(spots).collect()
    }

    /// The words in the bar when there is nothing to change, or `None`.
    pub fn hint(&self, s: &Settings) -> Option<&'static str> {
        if let Some(d) = &self.drag {
            return Some(match (d.full, d.near) {
                (true, _) => FULL,
                (_, true) => "Let go to place it.",
                _ if self.keeps(d.piece, &d.before) => "The open notch needs one piece.",
                _ => "Let go to put it away.",
            });
        }
        if self.note.is_some() {
            return self.note;
        }
        match self.picked {
            Some(_) => None,
            None if self.pieces(s).is_empty() => Some("Nothing here yet. Drag a piece in."),
            None => Some("Click a piece to change it, or drag it to move it."),
        }
    }

    /// The last piece of the open notch can't be taken out.
    fn keeps(&self, piece: Piece, before: &Before) -> bool {
        !self.closed && before.open.len() == 1 && before.open[0].piece == piece
    }

    /// The bar's controls from left to right, and how wide the bar is.
    fn bar_controls(&self, s: &Settings) -> (Vec<Control>, f64) {
        let mut out: Vec<Control> = Vec::new();
        let (Some(piece), None) = (self.picked, self.hint(s)) else {
            let words = self.hint(s).unwrap_or_default();
            return (out, wide(words) + 40.0);
        };
        let mut x = 16.0 + wide(piece.label()) + 14.0;
        let mut add = |what, label: &'static str, look, gap: f64| {
            let pad = if matches!(look, Look::Pick(_)) { 38.0 } else { 20.0 };
            let w = wide(label) + pad;
            out.push(Control { at: Rect { l: x, t: 6.0, w, h: 32.0, r: 5.0 }, what, label, look });
            x += w + gap;
        };
        if piece == Piece::Load {
            for (i, name) in READINGS.iter().enumerate() {
                add(Do::Reading(i), name, Look::Pick(s.load[i]), if i == 2 { 10.0 } else { 4.0 });
            }
        }
        if piece == Piece::Music {
            for (i, c) in Cover::ALL.iter().enumerate() {
                let gap = if i == 1 { 10.0 } else { 0.0 };
                add(Do::Cover(*c), c.label(), Look::Choice(*c == s.cover), gap);
            }
        }
        if self.closed {
            let now = s.closed.iter().find(|p| p.piece == piece).map(|p| p.when);
            for (i, w) in piece.rules().into_iter().enumerate() {
                let gap = if i == 1 { 6.0 } else { 0.0 };
                add(Do::When(w), piece.rule_label(w), Look::Choice(Some(w) == now), gap);
            }
        } else {
            let now = s.open.iter().find(|p| p.piece == piece).map(|p| p.step);
            let steps = piece.steps();
            for (i, step) in steps.iter().enumerate() {
                let gap = if i + 1 == steps.len() { 6.0 } else { 0.0 };
                add(Do::Step(*step), step.label(), Look::Choice(Some(*step) == now), gap);
            }
        }
        add(Do::TakeOut, "Take out", Look::Plain, 0.0);
        (out, x + 6.0)
    }

    fn bar(&self, s: &Settings) -> Rect {
        let w = self.bar_controls(s).1.ceil();
        Rect { l: (WIN_W - w) / 2.0, t: BAR_T, w, h: 44.0, r: 10.0 }
    }

    const PANEL: Rect = Rect { l: 0.0, t: PANEL_T, w: WIN_W, h: PANEL_H, r: 12.0 };

    fn panel_controls(&self, s: &Settings) -> Vec<Control> {
        let button = |l, w, what, label, look| Control {
            at: Rect { l, t: 14.0, w, h: 32.0, r: 5.0 },
            what,
            label,
            look,
        };
        let mut out = vec![
            button(148.0, 60.0, Do::Closed(false), "Open", Look::Choice(!self.closed)),
            button(208.0, 66.0, Do::Closed(true), "Closed", Look::Choice(self.closed)),
            button(502.0, 54.0, Do::Undo, "Undo", Look::Plain),
            button(556.0, 56.0, Do::Reset, "Reset", Look::Plain),
            button(620.0, 64.0, Do::Done, "Done", Look::Main),
        ];
        for (i, piece) in Piece::ALL.into_iter().enumerate() {
            let (column, line) = ((i % 4) as f64, (i / 4) as f64);
            let at = Rect {
                l: 32.0 + 168.0 * column,
                t: 66.0 + 88.0 * line,
                w: 132.0,
                h: 52.0,
                r: 20.0,
            };
            let free = !self.has(s, piece) && self.drag.as_ref().is_none_or(|d| d.piece != piece);
            let look = Look::Tile(free);
            out.push(Control { at, what: Do::Shelf(piece), label: piece.label(), look });
        }
        let at = Rect { l: 644.0, t: 256.0, w: 40.0, h: 36.0, r: 5.0 };
        out.push(Control { at, what: Do::Hide, label: "", look: Look::Switch(s.hide) });
        out
    }

    /// Everything that can be clicked in the bar or the panel, measured from its corner.
    pub fn controls(&self, s: &Settings, panel: bool) -> Vec<Control> {
        if panel { self.panel_controls(s) } else { self.bar_controls(s).0 }
    }

    pub fn bench(&self, s: &Settings) -> Bench {
        Bench {
            closed: self.closed,
            drag: self.drag.as_ref().map(|d| (d.piece, d.step, d.at)),
            bar: self.bar(s),
            panel: Self::PANEL,
        }
    }

    pub fn held(&self) -> Option<Piece> {
        self.drag.as_ref().map(|d| d.piece)
    }

    pub fn hit(&self, s: &Settings, x: f64, y: f64) -> Option<Do> {
        if let Some((p, _)) = self.seats(s).into_iter().find(|(_, r)| r.contains(x, y)) {
            return Some(Do::Piece(p));
        }
        [(self.bar(s), false), (Self::PANEL, true)].into_iter().find_map(|(area, panel)| {
            let inside = area.contains(x, y).then(|| self.controls(s, panel))?;
            let c = inside.into_iter().find(|c| c.at.contains(x - area.l, y - area.t))?;
            (c.look != Look::Tile(false)).then_some(c.what)
        })
    }

    /// Whether a click at a point is outside everything, on the darkened desktop.
    pub fn outside(&self, s: &Settings, x: f64, y: f64) -> bool {
        // The whole stage counts as inside, so a near miss doesn't end it.
        y > PANEL_T - 16.0 && !Self::PANEL.contains(x, y)
            || (x < -20.0 || x > WIN_W + 20.0) && self.hit(s, x, y).is_none()
    }

    pub fn down(&mut self, s: &Settings, x: f64, y: f64) {
        self.down = self.hit(s, x, y).map(|d| (d, x, y));
    }

    pub fn hover(&mut self, s: &Settings, x: f64, y: f64) -> Moved {
        let over = self.hit(s, x, y);
        if over == self.over {
            Moved::Nothing
        } else {
            self.over = over;
            Moved::Changed
        }
    }

    pub fn moved(&mut self, s: &mut Settings, x: f64, y: f64) -> Moved {
        let mut started = false;
        if self.drag.is_none() {
            let Some((what, x0, y0)) = self.down else { return self.hover(s, x, y) };
            let (Do::Piece(piece) | Do::Shelf(piece)) = what else { return Moved::Nothing };
            if (x - x0).hypot(y - y0) < PULL {
                return Moved::Nothing;
            }
            self.lift(s, what, piece, x0, y0);
            started = true;
        }
        let Some(mut d) = self.drag.take() else { return Moved::Nothing };
        d.at.l = x - d.grab.0;
        d.at.t = y - d.grab.1;
        let (cx, cy) = d.at.middle();
        let reach = if self.closed { 100.0 } else { 176.0 };
        let near = cy > -40.0 && cy < reach && (cx - WIN_W / 2.0).abs() < WIDEST / 2.0 + 60.0;
        let was = (self.pieces(s), s.open.clone(), d.near, d.full);
        let seat_now = self.pieces(s).iter().position(|p| *p == d.piece);
        d.near = near;
        d.full = near && !self.settle_in(s, &d, seat_now);
        if !near || d.full {
            s.open.clone_from(&d.before.open);
            s.closed.clone_from(&d.before.closed);
            if self.closed {
                s.closed.retain(|p| p.piece != d.piece);
            } else {
                s.open.retain(|p| p.piece != d.piece);
            }
        }
        let same = was == (self.pieces(s), s.open.clone(), d.near, d.full);
        let slid = Moved::Slid(d.piece, d.at);
        self.drag = Some(d);
        if same && !started { slid } else { Moved::Changed }
    }

    fn lift(&mut self, s: &Settings, what: Do, piece: Piece, x: f64, y: f64) {
        let old = s.open.iter().find(|p| p.piece == piece).map(|p| p.step);
        // Music starts out in its middle size, like the rest.
        let step = old.unwrap_or(Step::Medium);
        let when = s.closed.iter().find(|p| p.piece == piece).map(|p| p.when);
        let (w, h) = if self.closed { (piece.pill(s.readings()), 36.0) } else { piece.size(step) };
        // Hold it at the same place, also when it is another size in the panel.
        let from = match what {
            Do::Piece(_) => self.seats(s).into_iter().find(|(p, _)| *p == piece).map(|(_, r)| r),
            _ => self.panel_controls(s).into_iter().find(|c| c.what == what).map(|c| Rect {
                l: c.at.l + Self::PANEL.l,
                t: c.at.t + Self::PANEL.t,
                ..c.at
            }),
        };
        let part = |v: f64, start: f64, size: f64| ((v - start) / size).clamp(0.0, 1.0);
        let grab =
            from.map_or((w / 2.0, h / 2.0), |r| (part(x, r.l, r.w) * w, part(y, r.t, r.h) * h));
        self.picked = None;
        self.note = None;
        self.drag = Some(Drag {
            piece,
            step,
            when: when.unwrap_or(piece.rules()[0]),
            grab,
            at: Rect { l: 0.0, t: 0.0, w, h, r: corner(h) },
            near: false,
            full: false,
            before: Before::of(s),
        });
    }

    /// Put the dragged piece in the nearest place it can go. False when there is none.
    fn settle_in(&self, s: &mut Settings, d: &Drag, now: Option<usize>) -> bool {
        let (cx, cy) = d.at.middle();
        let far = |i: usize, r: Rect| {
            let (x, y) = r.middle();
            // Stay put when two places are about as near, so it doesn't flicker.
            (x - cx).hypot(y - cy) - if now == Some(i) { 8.0 } else { 0.0 }
        };
        if self.closed {
            let base: Vec<Resting> =
                d.before.closed.iter().copied().filter(|p| p.piece != d.piece).collect();
            let best = (0..=base.len())
                .filter_map(|i| {
                    let mut list = base.clone();
                    list.insert(i, resting(d.piece, d.when));
                    let pieces: Vec<Piece> = list.iter().map(|p| p.piece).collect();
                    let spot = row(&pieces, s.readings())?[i];
                    Some((far(i, seat(spot, BENCH_TOP)), list))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            return best.map(|(_, list)| s.closed = list).is_some();
        }
        let base: Vec<Placed> =
            d.before.open.iter().copied().filter(|p| p.piece != d.piece).collect();
        let best = (0..=base.len())
            .filter_map(|i| {
                let mut list = base.clone();
                list.insert(i, placed(d.piece, d.step));
                let list = squeeze(list, d.piece)?;
                let spot = grid(&list)?[i];
                Some((far(i, seat(spot, BENCH_TOP)), list))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        best.map(|(_, list)| s.open = list).is_some()
    }

    /// Let go. Returns what was clicked, unless it was a drag.
    pub fn up(&mut self, s: &mut Settings, x: f64, y: f64) -> Option<Do> {
        let down = self.down.take();
        let Some(d) = self.drag.take() else {
            return down.map(|(d, ..)| d).filter(|d| self.hit(s, x, y) == Some(*d));
        };
        if d.full || !d.near && self.keeps(d.piece, &d.before) {
            d.before.put_back(s);
            self.note = Some(if d.full { FULL } else { "The open notch needs one piece." });
            return None;
        }
        self.picked = d.near.then_some(d.piece);
        self.remember(s, d.before);
        None
    }

    /// The pointer was taken away in the middle of a drag.
    pub fn cancel(&mut self, s: &mut Settings) {
        self.down = None;
        if let Some(d) = self.drag.take() {
            d.before.put_back(s);
        }
    }

    fn remember(&mut self, s: &Settings, before: Before) {
        if before != Before::of(s) {
            self.past.push(before);
            if self.past.len() > PAST {
                self.past.remove(0);
            }
        }
    }

    /// Everything but `Done`, which is for whoever opened this.
    pub fn act(&mut self, s: &mut Settings, what: Do) {
        let before = Before::of(s);
        self.note = None;
        match what {
            Do::Closed(on) => (self.closed, self.picked) = (on, None),
            Do::Undo => {
                if let Some(b) = self.past.pop() {
                    b.put_back(s);
                }
                self.picked = self.picked.filter(|p| self.has(s, *p));
                return;
            }
            Do::Reset => {
                Before::of(&Settings::default()).put_back(s);
                self.picked = None;
            }
            Do::Piece(p) => self.picked = if self.picked == Some(p) { None } else { Some(p) },
            Do::Shelf(p) => self.add(s, p),
            Do::Step(step) => {
                let mut list = s.open.clone();
                let Some(piece) = self.picked else { return };
                if let Some(p) = list.iter_mut().find(|p| p.piece == piece) {
                    p.step = step;
                }
                match squeeze(list, piece) {
                    Some(l) if l.iter().any(|p| *p == placed(piece, step)) => s.open = l,
                    _ => self.note = Some(FULL),
                }
            }
            Do::When(when) => {
                if let Some(p) = s.closed.iter_mut().find(|p| Some(p.piece) == self.picked) {
                    p.when = when;
                }
            }
            Do::Cover(c) => s.cover = c,
            Do::Reading(i) => {
                if !s.toggle_reading(i) {
                    let last = s.load[i] && s.readings() == 1;
                    self.note = Some(if last { "PC load needs one reading." } else { FULL });
                }
            }
            Do::TakeOut => self.take_out(s),
            Do::Hide => s.hide = !s.hide,
            Do::Done => {}
        }
        self.remember(s, before);
    }

    fn add(&mut self, s: &mut Settings, piece: Piece) {
        if self.closed {
            s.closed.push(resting(piece, piece.rules()[0]));
            if !s.closed_fits() {
                s.closed.pop();
                self.note = Some(FULL);
                return;
            }
        } else {
            let mut list = s.open.clone();
            list.push(placed(piece, Step::Medium));
            let Some(list) = squeeze(list, piece) else {
                self.note = Some(FULL);
                return;
            };
            s.open = list;
        }
        self.picked = Some(piece);
    }

    fn take_out(&mut self, s: &mut Settings) {
        let Some(piece) = self.picked else { return };
        if self.closed {
            s.closed.retain(|p| p.piece != piece);
        } else if s.open.len() == 1 {
            self.note = Some("The open notch needs one piece.");
            return;
        } else {
            s.open.retain(|p| p.piece != piece);
        }
        self.picked = None;
    }

    /// The arrow keys: move the picked piece one place along.
    pub fn nudge(&mut self, s: &mut Settings, back: bool) {
        let pieces = self.pieces(s);
        let Some(i) = self.picked.and_then(|p| pieces.iter().position(|q| *q == p)) else {
            return self.next(s, back);
        };
        let to = if back { i.checked_sub(1) } else { Some(i + 1).filter(|t| *t < pieces.len()) };
        let Some(to) = to else { return };
        let before = Before::of(s);
        if self.closed {
            s.closed.swap(i, to);
        } else {
            s.open.swap(i, to);
            // In another order the same pieces may need more room.
            match squeeze(s.open.clone(), pieces[i]) {
                Some(l) => s.open = l,
                None => s.open.clone_from(&before.open),
            }
        }
        self.remember(s, before);
    }

    /// Tab: pick the next piece, or the first.
    pub fn next(&mut self, s: &Settings, back: bool) {
        let pieces = self.pieces(s);
        let n = pieces.len();
        if n == 0 {
            return;
        }
        let now = self.picked.and_then(|p| pieces.iter().position(|q| *q == p));
        let i = match (now, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        self.note = None;
        self.picked = Some(pieces[i]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn centre(a: &Arrange, s: &Settings, what: Do) -> (f64, f64) {
        if let Do::Piece(p) = what {
            return a.seats(s).into_iter().find(|(q, _)| *q == p).unwrap().1.middle();
        }
        for (area, panel) in [(a.bar(s), false), (Arrange::PANEL, true)] {
            if let Some(c) = a.controls(s, panel).into_iter().find(|c| c.what == what) {
                let (x, y) = c.at.middle();
                return (x + area.l, y + area.t);
            }
        }
        panic!("{what:?} is not on screen");
    }

    fn click(a: &mut Arrange, s: &mut Settings, what: Do) {
        let (x, y) = centre(a, s, what);
        a.down(s, x, y);
        let got = a.up(s, x, y);
        assert_eq!(got, Some(what));
        a.act(s, what);
    }

    fn drag(a: &mut Arrange, s: &mut Settings, what: Do, to: (f64, f64)) {
        let (x, y) = centre(a, s, what);
        a.down(s, x, y);
        for i in 1..=20 {
            let t = i as f64 / 20.0;
            a.moved(s, x + (to.0 - x) * t, y + (to.1 - y) * t);
        }
        assert_eq!(a.up(s, to.0, to.1), None);
    }

    fn order(s: &Settings) -> Vec<Piece> {
        s.open.iter().map(|p| p.piece).collect()
    }

    #[test]
    fn dragging_a_piece_in_makes_room_and_undo_takes_it_back() {
        let (mut a, mut s) = (Arrange::default(), Settings::default());
        drag(&mut a, &mut s, Do::Shelf(Piece::Timer), (60.0, 50.0));
        assert_eq!(order(&s)[0], Piece::Timer);
        assert_eq!(s.open.len(), 4);
        assert!(s.open.contains(&placed(Piece::Music, Step::Medium)));
        assert_eq!(a.picked, Some(Piece::Timer));
        a.act(&mut s, Do::Undo);
        assert_eq!(s, Settings::default());
        assert_eq!(a.picked, None);
    }

    #[test]
    fn dragging_moves_and_removes() {
        let (mut a, mut s) = (Arrange::default(), Settings::default());
        drag(&mut a, &mut s, Do::Piece(Piece::Load), (60.0, 50.0));
        assert_eq!(order(&s)[0], Piece::Load);
        // Music keeps its size, since moving things needs no more room.
        assert!(s.open.contains(&placed(Piece::Music, Step::Large)));
        drag(&mut a, &mut s, Do::Piece(Piece::Load), (350.0, 400.0));
        assert_eq!(order(&s), [Piece::Music, Piece::Clock]);
    }

    #[test]
    fn dragging_over_and_away_again_changes_nothing() {
        let (mut a, mut s) = (Arrange::default(), Settings::default());
        let (x, y) = centre(&a, &s, Do::Shelf(Piece::Mic));
        a.down(&s, x, y);
        a.moved(&mut s, 350.0, 60.0);
        assert_eq!(s.open.len(), 4);
        a.moved(&mut s, 350.0, 400.0);
        a.up(&mut s, 350.0, 400.0);
        assert_eq!(s, Settings::default());
        assert!(a.past.is_empty());
    }

    #[test]
    fn a_small_move_is_still_a_click() {
        let (mut a, mut s) = (Arrange::default(), Settings::default());
        let (x, y) = centre(&a, &s, Do::Piece(Piece::Clock));
        a.down(&s, x, y);
        assert_eq!(a.moved(&mut s, x + 2.0, y), Moved::Nothing);
        assert_eq!(a.up(&mut s, x + 2.0, y), Some(Do::Piece(Piece::Clock)));
    }

    #[test]
    fn a_steady_drag_only_slides() {
        let (mut a, mut s) = (Arrange::default(), Settings::default());
        let (x, y) = centre(&a, &s, Do::Piece(Piece::Clock));
        a.down(&s, x, y);
        assert_eq!(a.moved(&mut s, x + 5.0, y), Moved::Changed);
        assert!(matches!(a.moved(&mut s, x + 6.0, y), Moved::Slid(Piece::Clock, _)));
        a.cancel(&mut s);
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn the_bar_changes_the_picked_piece() {
        let (mut a, mut s) = (Arrange::default(), Settings::default());
        click(&mut a, &mut s, Do::Piece(Piece::Music));
        click(&mut a, &mut s, Do::Cover(Cover::Whole));
        click(&mut a, &mut s, Do::Step(Step::Small));
        assert_eq!((s.cover, s.open[0]), (Cover::Whole, placed(Piece::Music, Step::Small)));
        click(&mut a, &mut s, Do::TakeOut);
        assert_eq!(order(&s), [Piece::Clock, Piece::Load]);
        click(&mut a, &mut s, Do::Piece(Piece::Load));
        click(&mut a, &mut s, Do::Reading(2));
        assert_eq!(s.load, [true, true, false]);
        click(&mut a, &mut s, Do::Reset);
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn the_last_open_piece_stays() {
        let mut s =
            Settings { open: vec![placed(Piece::Clock, Step::Large)], ..Settings::default() };
        let mut a = Arrange::default();
        drag(&mut a, &mut s, Do::Piece(Piece::Clock), (350.0, 400.0));
        assert_eq!(order(&s), [Piece::Clock]);
        a.act(&mut s, Do::Piece(Piece::Clock));
        a.act(&mut s, Do::TakeOut);
        assert_eq!(order(&s), [Piece::Clock]);
    }

    #[test]
    fn the_closed_notch_is_arranged_the_same_way() {
        let (mut a, mut s) = (Arrange::default(), Settings::default());
        click(&mut a, &mut s, Do::Closed(true));
        drag(&mut a, &mut s, Do::Shelf(Piece::Clock), (120.0, 42.0));
        assert_eq!(s.closed[0], resting(Piece::Clock, When::Always));
        click(&mut a, &mut s, Do::When(When::Idle));
        assert_eq!(s.closed[0], resting(Piece::Clock, When::Idle));
        for p in [Piece::Load, Piece::Volume, Piece::Mic, Piece::Output] {
            a.act(&mut s, Do::Shelf(p));
        }
        assert!(s.closed_fits());
        assert_eq!(a.hint(&s), Some(FULL));
        for _ in 0..8 {
            a.picked = s.closed.first().map(|p| p.piece);
            a.act(&mut s, Do::TakeOut);
        }
        assert!(s.closed.is_empty());
    }

    #[test]
    fn keys_pick_and_move() {
        let (mut a, mut s) = (Arrange::default(), Settings::default());
        a.next(&s, false);
        a.next(&s, false);
        assert_eq!(a.picked, Some(Piece::Clock));
        a.nudge(&mut s, true);
        assert_eq!(order(&s), [Piece::Clock, Piece::Music, Piece::Load]);
        a.nudge(&mut s, true);
        assert_eq!(order(&s), [Piece::Clock, Piece::Music, Piece::Load]);
    }

    #[test]
    fn controls_fit_and_dont_overlap() {
        for closed in [false, true] {
            for piece in Piece::ALL {
                let (mut a, mut s) =
                    (Arrange { closed, ..Default::default() }, Settings::default());
                if !a.has(&s, piece) {
                    a.act(&mut s, Do::Shelf(piece));
                }
                a.picked = Some(piece);
                for (area, panel) in [(a.bar(&s), false), (Arrange::PANEL, true)] {
                    assert!(area.w <= WIN_W, "{piece:?} {}", area.w);
                    let all = a.controls(&s, panel);
                    for (i, c) in all.iter().enumerate() {
                        assert!(c.at.l + c.at.w <= area.w && c.at.t + c.at.h <= area.h);
                        for d in &all[i + 1..] {
                            let apart = c.at.l + c.at.w <= d.at.l || c.at.t + c.at.h <= d.at.t;
                            assert!(apart, "{c:?} {d:?}");
                        }
                    }
                }
            }
        }
    }
}
