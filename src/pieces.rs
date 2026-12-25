//! The pieces a notch is made of, and how they pack together.
//!
//! The open notch is a grid two rows high and ten columns wide. Pieces fill it column by
//! column in the order they are listed, each going into the first gap it fits, so there
//! is never a position to save, only an order.

/// Columns the open notch has room for.
const COLUMNS: usize = 10;
const ROWS: usize = 2;
/// From one column to the next, one row to the next, and the space between pieces.
const COLUMN: f64 = 70.0;
const ROW: f64 = 60.0;
const GAP: f64 = 8.0;
/// Between the pills of the closed notch.
const PILL_GAP: f64 = 6.0;
/// As wide as either notch gets.
pub const WIDEST: f64 = COLUMNS as f64 * COLUMN - GAP;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    Music,
    Clock,
    Load,
    Timer,
    Volume,
    Mic,
    Output,
    Files,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Small,
    Medium,
    Large,
}

/// When a piece of the closed notch shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// While it has something to say, such as a song that is playing.
    Active,
    Always,
    /// While no other piece shows.
    Idle,
}

/// A piece of the open notch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub piece: Piece,
    pub step: Step,
}

/// A piece of the closed notch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resting {
    pub piece: Piece,
    pub when: When,
}

/// Left, top, width and height.
pub type Spot = [f64; 4];

impl Piece {
    pub const ALL: [Self; 8] = [
        Self::Music,
        Self::Clock,
        Self::Load,
        Self::Timer,
        Self::Volume,
        Self::Mic,
        Self::Output,
        Self::Files,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Music => "Music",
            Self::Clock => "Clock",
            Self::Load => "PC load",
            Self::Timer => "Timer",
            Self::Volume => "Volume",
            Self::Mic => "Mic",
            Self::Output => "Sound output",
            Self::Files => "Files",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Music => "music",
            Self::Clock => "clock",
            Self::Load => "load",
            Self::Timer => "timer",
            Self::Volume => "volume",
            Self::Mic => "mic",
            Self::Output => "output",
            Self::Files => "files",
        }
    }

    pub fn read(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == word)
    }

    /// The sizes it comes in, smallest first.
    pub fn steps(self) -> &'static [Step] {
        match self {
            Self::Music | Self::Clock | Self::Load | Self::Timer => {
                &[Step::Small, Step::Medium, Step::Large]
            }
            Self::Volume | Self::Mic | Self::Output | Self::Files => &[Step::Small, Step::Medium],
        }
    }

    /// Columns and rows.
    fn cells(self, step: Step) -> (usize, usize) {
        match (self, step) {
            (Self::Music, Step::Small) => (4, 1),
            (Self::Music, Step::Medium) => (4, 2),
            (Self::Music, Step::Large) => (7, 2),
            (Self::Volume, Step::Small) => (2, 1),
            (Self::Volume, _) => (4, 1),
            (_, Step::Small) => (1, 1),
            (_, Step::Medium) => (2, 1),
            (_, Step::Large) => (2, 2),
        }
    }

    pub fn size(self, step: Step) -> (f64, f64) {
        let (c, r) = self.cells(step);
        (c as f64 * COLUMN - GAP, r as f64 * ROW - GAP)
    }

    /// How wide its pill is. PC load grows with its readings.
    pub fn pill(self, readings: usize) -> f64 {
        match self {
            Self::Music => 216.0,
            Self::Clock | Self::Volume => 68.0,
            Self::Timer => 64.0,
            Self::Load => 10.0 + 62.0 * readings as f64,
            Self::Mic | Self::Output | Self::Files => 36.0,
        }
    }

    /// The two rules it can have, its usual one first.
    pub fn rules(self) -> [When; 2] {
        match self {
            Self::Music | Self::Timer | Self::Mic | Self::Files => [When::Active, When::Always],
            Self::Clock | Self::Load | Self::Volume | Self::Output => [When::Always, When::Idle],
        }
    }

    pub fn rule_label(self, when: When) -> &'static str {
        match (when, self) {
            (When::Always, _) => "Always",
            (When::Idle, _) => "When idle",
            (When::Active, Self::Music) => "While playing",
            (When::Active, Self::Timer) => "While running",
            (When::Active, Self::Mic) => "When muted",
            (When::Active, _) => "When holding one",
        }
    }
}

impl Step {
    fn key(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Small => "Small",
            Self::Medium => "Medium",
            Self::Large => "Large",
        }
    }

    fn below(self) -> Option<Self> {
        match self {
            Self::Small => None,
            Self::Medium => Some(Self::Small),
            Self::Large => Some(Self::Medium),
        }
    }
}

impl When {
    fn key(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Always => "always",
            Self::Idle => "idle",
        }
    }
}

pub const fn placed(piece: Piece, step: Step) -> Placed {
    Placed { piece, step }
}

pub const fn resting(piece: Piece, when: When) -> Resting {
    Resting { piece, when }
}

/// Where each piece of the open notch goes, measured from the middle of its top edge.
/// `None` when they don't all fit.
pub fn grid(list: &[Placed]) -> Option<Vec<Spot>> {
    let mut taken = [[false; ROWS]; COLUMNS];
    let mut spots = Vec::with_capacity(list.len());
    let mut used = 0;
    for p in list {
        let (w, h) = p.piece.cells(p.step);
        let free = |c: usize, r: usize| {
            taken[c..c + w].iter().all(|column| column[r..r + h].iter().all(|t| !t))
        };
        let (c, r) = (0..=COLUMNS - w)
            .flat_map(|c| (0..=ROWS - h).map(move |r| (c, r)))
            .find(|(c, r)| free(*c, *r))?;
        for column in &mut taken[c..c + w] {
            column[r..r + h].fill(true);
        }
        used = used.max(c + w);
        let (w, h) = p.piece.size(p.step);
        spots.push([c as f64 * COLUMN, r as f64 * ROW, w, h]);
    }
    let half = (used as f64 * COLUMN - GAP) / 2.0;
    spots.iter_mut().for_each(|s| s[0] -= half);
    Some(spots)
}

/// The same for the closed notch, which is one row of pills.
pub fn row(list: &[Piece], readings: usize) -> Option<Vec<Spot>> {
    let widths: Vec<f64> = list.iter().map(|p| p.pill(readings)).collect();
    let total = widths.iter().sum::<f64>() + PILL_GAP * list.len().saturating_sub(1) as f64;
    if total > WIDEST {
        return None;
    }
    let mut l = -total / 2.0;
    Some(
        widths
            .into_iter()
            .map(|w| {
                let spot = [l, 0.0, w, 36.0];
                l += w + PILL_GAP;
                spot
            })
            .collect(),
    )
}

/// Make everything fit by stepping the biggest pieces down. `keep` goes last.
pub fn squeeze(mut list: Vec<Placed>, keep: Piece) -> Option<Vec<Placed>> {
    let area = |p: &Placed| {
        let (w, h) = p.piece.cells(p.step);
        w * h
    };
    while grid(&list).is_none() {
        let biggest = |list: &[Placed], all: bool| {
            (0..list.len())
                .filter(|i| list[*i].step != Step::Small && (all || list[*i].piece != keep))
                .max_by_key(|i| (area(&list[*i]), usize::MAX - i))
        };
        let i = biggest(&list, false).or_else(|| biggest(&list, true))?;
        list[i].step = list[i].step.below()?;
    }
    Some(list)
}

fn words<T>(list: &[T], word: impl Fn(&T) -> String) -> String {
    if list.is_empty() {
        return "none".into();
    }
    list.iter().map(word).collect::<Vec<_>>().join(", ")
}

/// Such as "music large, clock medium".
pub fn write_open(list: &[Placed]) -> String {
    words(list, |p| format!("{} {}", p.piece.key(), p.step.key()))
}

/// Such as "music active, clock idle".
pub fn write_closed(list: &[Resting]) -> String {
    words(list, |p| format!("{} {}", p.piece.key(), p.when.key()))
}

/// Each piece and the word after it. `None` if any is unknown or there twice.
fn pairs(text: &str) -> Option<Vec<(Piece, &str)>> {
    let mut out: Vec<(Piece, &str)> = Vec::new();
    if text == "none" {
        return Some(out);
    }
    for part in text.split(',') {
        let (piece, word) = part.trim().split_once(' ')?;
        let piece = Piece::read(piece)?;
        if out.iter().any(|(p, _)| *p == piece) {
            return None;
        }
        out.push((piece, word.trim()));
    }
    Some(out)
}

/// The open notch always has something in it.
pub fn read_open(text: &str) -> Option<Vec<Placed>> {
    let list = pairs(text)?
        .into_iter()
        .map(|(piece, word)| {
            let step = piece.steps().iter().copied().find(|s| s.key() == word)?;
            Some(placed(piece, step))
        })
        .collect::<Option<Vec<_>>>()?;
    (!list.is_empty() && grid(&list).is_some()).then_some(list)
}

pub fn read_closed(text: &str) -> Option<Vec<Resting>> {
    let list = pairs(text)?
        .into_iter()
        .map(|(piece, word)| {
            let when = piece.rules().into_iter().find(|w| w.key() == word)?;
            Some(resting(piece, when))
        })
        .collect::<Option<Vec<_>>>()?;
    let pieces: Vec<Piece> = list.iter().map(|p| p.piece).collect();
    // With every reading on, so choosing more of them later can't break it.
    row(&pieces, 1).is_some().then_some(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Piece::*;
    use Step::*;

    #[test]
    fn todays_layout_is_two_bubbles_beside_the_music() {
        let spots = grid(&[placed(Music, Large), placed(Clock, Medium), placed(Load, Medium)]);
        let want =
            [[-311.0, 0.0, 482.0, 112.0], [179.0, 0.0, 132.0, 52.0], [179.0, 60.0, 132.0, 52.0]];
        assert_eq!(spots.unwrap(), want);
    }

    #[test]
    fn small_pieces_fill_gaps_left_by_earlier_ones() {
        let spots = grid(&[
            placed(Music, Small),
            placed(Clock, Large),
            placed(Mic, Small),
            placed(Timer, Medium),
        ])
        .unwrap();
        // Both of these go under the music.
        assert_eq!((spots[2][0], spots[2][1]), (spots[0][0], 60.0));
        assert_eq!((spots[3][0], spots[3][1]), (spots[0][0] + 70.0, 60.0));
    }

    #[test]
    fn pieces_never_overlap_and_stay_centred() {
        let all: Vec<Placed> = Piece::ALL.into_iter().map(|p| placed(p, p.steps()[1])).collect();
        let list = squeeze(all, Files).unwrap();
        let spots = grid(&list).unwrap();
        for (i, a) in spots.iter().enumerate() {
            for b in &spots[i + 1..] {
                let apart = a[0] + a[2] <= b[0]
                    || b[0] + b[2] <= a[0]
                    || a[1] + a[3] <= b[1]
                    || b[1] + b[3] <= a[1];
                assert!(apart, "{a:?} {b:?}");
            }
        }
        let l = spots.iter().map(|s| s[0]).fold(f64::MAX, f64::min);
        let r = spots.iter().map(|s| s[0] + s[2]).fold(f64::MIN, f64::max);
        assert_eq!(l + r, 0.0);
        assert!(r - l <= WIDEST);
    }

    #[test]
    fn the_biggest_piece_makes_room() {
        let list = vec![
            placed(Music, Large),
            placed(Clock, Medium),
            placed(Load, Medium),
            placed(Timer, Medium),
        ];
        let got = squeeze(list, Timer).unwrap();
        assert_eq!(got[0], placed(Music, Medium));
        assert!(got[1..].iter().all(|p| p.step == Medium));
    }

    #[test]
    fn every_piece_fits_at_once() {
        let all: Vec<Placed> =
            Piece::ALL.into_iter().map(|p| placed(p, *p.steps().last().unwrap())).collect();
        assert!(squeeze(all, Music).is_some());
        assert!(row(&Piece::ALL, 3).is_none());
    }

    #[test]
    fn lists_survive_being_written() {
        let open = vec![placed(Timer, Large), placed(Music, Small), placed(Mic, Small)];
        assert_eq!(read_open(&write_open(&open)), Some(open));
        let closed = vec![resting(Clock, When::Idle), resting(Music, When::Active)];
        assert_eq!(read_closed(&write_closed(&closed)), Some(closed));
        assert_eq!(read_closed("none"), Some(vec![]));
    }

    #[test]
    fn bad_lists_are_turned_down() {
        for text in
            ["none", "", "music", "music huge", "fps small", "mic large", "mic small, mic small"]
        {
            assert_eq!(read_open(text), None, "{text}");
        }
        assert_eq!(read_open("music large, clock large, load large"), None);
        assert_eq!(read_closed("music idle"), None);
    }
}
