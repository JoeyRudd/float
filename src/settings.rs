//! What the person has chosen, and the small text file it is kept in.
//!
//! The file has one `name = value` per line. Lines that make no sense are skipped, so
//! an old or hand-edited file can never stop Float from starting.

use std::path::{Path, PathBuf};

use crate::pieces::{
    Piece, Placed, Resting, Step, When, placed, read_closed, read_open, resting, row, squeeze,
    write_closed, write_open,
};

/// A fixed set of choices, each with the word used in the file and the label on screen.
macro_rules! choices {
    ($(#[$about:meta])* $name:ident { $($(#[$on:meta])* $v:ident $key:literal $label:literal,)+ }) => {
        $(#[$about])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum $name { $($(#[$on])* $v,)+ }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$v),+];

            pub fn label(self) -> &'static str {
                match self { $(Self::$v => $label),+ }
            }

            fn key(self) -> &'static str {
                match self { $(Self::$v => $key),+ }
            }

            fn read(word: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|v| v.key() == word)
            }
        }
    };
}

choices! { Theme { #[default] Black "black" "Black", Dark "dark" "Dark grey", Light "light" "Light", } }
choices! { Accent {
    #[default] Art "art" "From album art",
    Sand "sand" "Sand",
    Moss "moss" "Moss",
    Sky "sky" "Sky",
} }
choices! { Size { Small "small" "Small", #[default] Medium "medium" "Medium", Large "large" "Large", } }
choices! { Motion { #[default] Smooth "smooth" "Smooth", Fast "fast" "Fast", Off "off" "Off", } }
choices! {
    /// How the picture that comes with a song is shown.
    Cover {
        /// Cropped to a square that runs into the edge of the notch.
        #[default] Blend "blend" "Blend in",
        /// All of it, whatever its shape.
        Whole "whole" "Show all",
    }
}
choices! {
    /// Which monitor the notch is on.
    ShowOn { #[default] Main "main" "Main monitor", InUse "in use" "Monitor in use", }
}
choices! { OpenOn { #[default] Hover "hover" "Hovering", Click "click" "Clicking", } }

/// The readings PC load can show, in the order of `Settings::load`.
pub const READINGS: [&str; 3] = ["CPU", "GPU", "RAM"];
/// The changes that can pop up, in the order of `Settings::popups`.
pub const POPUPS: [&str; 2] = ["Volume", "Mic"];

/// The chosen names as they go in the file, such as "cpu ram", or "none".
fn picked<const N: usize>(names: [&str; N], on: [bool; N]) -> String {
    let words: Vec<String> =
        names.iter().zip(on).filter(|(_, on)| *on).map(|(n, _)| n.to_lowercase()).collect();
    if words.is_empty() { "none".into() } else { words.join(" ") }
}

fn read_picked<const N: usize>(names: [&str; N], text: &str) -> Option<[bool; N]> {
    let mut on = [false; N];
    if text != "none" {
        for word in text.split_whitespace() {
            on[names.iter().position(|n| n.eq_ignore_ascii_case(word))?] = true;
        }
        if !on.contains(&true) {
            return None;
        }
    }
    Some(on)
}

impl Size {
    pub fn zoom(self) -> f64 {
        match self {
            Size::Small => 0.88,
            Size::Medium => 1.0,
            Size::Large => 1.15,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// The key left of 1, whatever the keyboard layout calls it.
    Backquote,
    /// A to Z or 0 to 9.
    Char(u8),
    /// F1 to F24.
    F(u8),
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
}

const NAMED: [(Key, &str); 6] = [
    (Key::Backquote, "`"),
    (Key::Insert, "Insert"),
    (Key::Home, "Home"),
    (Key::End, "End"),
    (Key::PageUp, "PageUp"),
    (Key::PageDown, "PageDown"),
];

impl Key {
    fn name(self) -> String {
        match self {
            Key::Char(c) => (c as char).to_string(),
            Key::F(n) => format!("F{n}"),
            _ => NAMED.iter().find(|(k, _)| *k == self).map_or("", |(_, n)| n).into(),
        }
    }

    fn read(name: &str) -> Option<Self> {
        if let Some((k, _)) = NAMED.iter().find(|(_, n)| *n == name) {
            return Some(*k);
        }
        match name.as_bytes() {
            [c] if c.is_ascii_uppercase() || c.is_ascii_digit() => Some(Key::Char(*c)),
            [b'F', ..] => name[1..].parse().ok().filter(|n| (1..=24).contains(n)).map(Key::F),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: Key,
}

impl Default for Shortcut {
    fn default() -> Self {
        Self { ctrl: false, alt: true, shift: false, key: Key::Backquote }
    }
}

pub const BAD_KEY: &str = "That key can’t be used. Try a letter, number or F key.";

impl Shortcut {
    /// Such as "Ctrl + Alt + F9".
    pub fn name(&self) -> String {
        let mods = [(self.ctrl, "Ctrl + "), (self.alt, "Alt + "), (self.shift, "Shift + ")];
        let mut out: String = mods.iter().filter(|(on, _)| *on).map(|(_, n)| *n).collect();
        out.push_str(&self.key.name());
        out
    }

    /// Why this can't be the shortcut, if it can't.
    pub fn problem(&self) -> Option<&'static str> {
        let only = (self.ctrl, self.alt, self.shift);
        if self.key == Key::F(4) && only == (false, true, false) {
            Some("Alt + F4 closes games. Pick another.")
        } else if !self.ctrl && !self.alt && !matches!(self.key, Key::F(_)) {
            Some("Add Ctrl or Alt so it doesn’t clash with game controls.")
        } else {
            None
        }
    }

    fn read(text: &str) -> Option<Self> {
        let mut parts: Vec<&str> = text.split(" + ").collect();
        let key = Key::read(parts.pop()?)?;
        let mut s = Self { ctrl: false, alt: false, shift: false, key };
        for p in parts {
            match p {
                "Ctrl" => s.ctrl = true,
                "Alt" => s.alt = true,
                "Shift" => s.shift = true,
                _ => return None,
            }
        }
        s.problem().is_none().then_some(s)
    }
}

/// The open notch as it was when it had two bubbles beside the music.
fn open_with(upper: Option<Piece>, lower: Option<Piece>) -> Vec<Placed> {
    let mut list = vec![placed(Piece::Music, Step::Large)];
    let bubbles: Vec<Piece> =
        upper.into_iter().chain(lower.filter(|l| upper != Some(*l))).collect();
    for b in &bubbles {
        // One on its own took all the height.
        let alone = bubbles.len() == 1;
        let step = if alone { *b.steps().last().unwrap() } else { Step::Medium };
        list.push(placed(*b, step));
    }
    list
}

/// The closed notch, and what shows on it while nothing else does.
fn closed_with(idle: Option<Piece>) -> Vec<Resting> {
    let usual = [Piece::Music, Piece::Timer, Piece::Files].map(|p| resting(p, When::Active));
    usual.into_iter().chain(idle.map(|p| resting(p, When::Idle))).collect()
}

/// The longest timer, in minutes.
pub const LONGEST: u32 = 180;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub theme: Theme,
    pub accent: Accent,
    pub size: Size,
    pub motion: Motion,
    /// The open notch, in the order its pieces are packed. Never empty.
    pub open: Vec<Placed>,
    /// The closed notch, from left to right.
    pub closed: Vec<Resting>,
    pub cover: Cover,
    /// Keep the closed notch out of sight until the pointer touches the edge above it.
    pub hide: bool,
    /// Which of `READINGS` PC load shows. At least one.
    pub load: [bool; 3],
    /// Which of `POPUPS` show when something outside Float changes them.
    pub popups: [bool; 2],
    pub open_on: OpenOn,
    pub show_on: ShowOn,
    pub dim: bool,
    pub shift: bool,
    pub games: bool,
    pub shortcut: Shortcut,
    /// Minutes the next timer runs for.
    pub minutes: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            accent: Accent::default(),
            size: Size::default(),
            motion: Motion::default(),
            open: open_with(Some(Piece::Clock), Some(Piece::Load)),
            closed: closed_with(None),
            cover: Cover::default(),
            hide: false,
            load: [true; 3],
            popups: [true; 2],
            open_on: OpenOn::default(),
            show_on: ShowOn::default(),
            dim: true,
            shift: true,
            games: true,
            shortcut: Shortcut::default(),
            minutes: 5,
        }
    }
}

impl Settings {
    /// Show a reading or leave it out. The last one stays, so PC load is never empty.
    /// Returns false when nothing changed, also when the closed notch has no room for it.
    pub fn toggle_reading(&mut self, i: usize) -> bool {
        self.load[i] = !self.load[i];
        let ok = self.load.contains(&true) && self.closed_fits();
        if !ok {
            self.load[i] = !self.load[i];
        }
        ok
    }

    pub fn readings(&self) -> usize {
        self.load.iter().filter(|on| **on).count()
    }

    pub fn closed_fits(&self) -> bool {
        let pieces: Vec<Piece> = self.closed.iter().map(|p| p.piece).collect();
        row(&pieces, self.readings()).is_some()
    }

    /// The open notch, with room made for held files so they can always be reached.
    pub fn open_holding(&self, files: bool) -> Vec<Placed> {
        let mut list = self.open.clone();
        if files && !list.iter().any(|p| p.piece == Piece::Files) {
            list.push(placed(Piece::Files, Step::Small));
            return squeeze(list, Piece::Files).unwrap_or_else(|| self.open.clone());
        }
        list
    }

    pub fn to_text(&self) -> String {
        let yes = |b: bool| if b { "yes" } else { "no" };
        format!(
            "theme = {}\naccent = {}\nsize = {}\nanimation = {}\nopen notch = {}\n\
             closed notch = {}\ncover = {}\nhide = {}\npc load = {}\npop up = {}\nopen on = {}\nshow on = {}\ndim = {}\n\
             shift = {}\ngames = {}\nshortcut = {}\ntimer minutes = {}\n",
            self.theme.key(),
            self.accent.key(),
            self.size.key(),
            self.motion.key(),
            write_open(&self.open),
            write_closed(&self.closed),
            self.cover.key(),
            yes(self.hide),
            picked(READINGS, self.load),
            picked(POPUPS, self.popups),
            self.open_on.key(),
            self.show_on.key(),
            yes(self.dim),
            yes(self.shift),
            yes(self.games),
            self.shortcut.name(),
            self.minutes,
        )
    }

    pub fn from_text(text: &str) -> Self {
        fn put<T>(to: &mut T, from: Option<T>) {
            if let Some(v) = from {
                *to = v;
            }
        }
        let yes = |v: &str| match v {
            "yes" => Some(true),
            "no" => Some(false),
            _ => None,
        };
        let mut s = Self::default();
        // From before pieces could be arranged: two bubbles, and one thing to show when idle.
        let (mut old, mut bubbles) = (false, [Some(Piece::Clock), Some(Piece::Load)]);
        let (mut open, mut closed) = (None, None);
        for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
            let v = v.trim();
            match k.trim() {
                "theme" => put(&mut s.theme, Theme::read(v)),
                "accent" => put(&mut s.accent, Accent::read(v)),
                "size" => put(&mut s.size, Size::read(v)),
                "animation" => put(&mut s.motion, Motion::read(v)),
                "open notch" => open = read_open(v),
                "closed notch" => closed = read_closed(v),
                "cover" => put(&mut s.cover, Cover::read(v)),
                "hide" => put(&mut s.hide, yes(v)),
                "upper bubble" | "lower bubble" => {
                    let slot = (k.trim() == "lower bubble") as usize;
                    if v == "off" || Piece::read(v).is_some() {
                        (old, bubbles[slot]) = (true, Piece::read(v));
                    }
                }
                "pc load" => {
                    put(&mut s.load, read_picked(READINGS, v).filter(|on| on.contains(&true)))
                }
                "pop up" => put(&mut s.popups, read_picked(POPUPS, v)),
                "nothing playing" => s.closed = closed_with(Piece::read(v)),
                "open on" => put(&mut s.open_on, OpenOn::read(v)),
                "show on" => put(&mut s.show_on, ShowOn::read(v)),
                "dim" => put(&mut s.dim, yes(v)),
                "shift" => put(&mut s.shift, yes(v)),
                "games" => put(&mut s.games, yes(v)),
                "shortcut" => put(&mut s.shortcut, Shortcut::read(v)),
                "timer minutes" => {
                    put(&mut s.minutes, v.parse().ok().filter(|m| (1..=LONGEST).contains(m)))
                }
                _ => {}
            }
        }
        if old {
            s.open = open_with(bubbles[0], bubbles[1]);
        }
        put(&mut s.open, open);
        put(&mut s.closed, closed);
        if !s.closed_fits() {
            s.closed = closed_with(None);
        }
        s
    }

    pub fn load() -> Self {
        let text = file().and_then(|f| std::fs::read_to_string(f).ok());
        text.map_or_else(Self::default, |t| Self::from_text(&t))
    }

    pub fn save(&self) -> std::io::Result<()> {
        let file = file().ok_or(std::io::ErrorKind::NotFound)?;
        write(&file, &self.to_text())
    }
}

/// Written beside the old file and then swapped in, so a crash can't leave half a file.
fn write(file: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let new = file.with_extension("new");
    std::fs::write(&new, text)?;
    std::fs::rename(&new, file)
}

/// `FLOAT_SETTINGS` lets the probe use its own file and leave the real one alone.
fn file() -> Option<PathBuf> {
    if let Some(f) = std::env::var_os("FLOAT_SETTINGS") {
        return Some(f.into());
    }
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Float").join("settings.txt"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unusual() -> Settings {
        Settings {
            theme: Theme::Light,
            accent: Accent::Moss,
            size: Size::Large,
            motion: Motion::Off,
            open: vec![placed(Piece::Mic, Step::Small), placed(Piece::Timer, Step::Large)],
            closed: vec![resting(Piece::Load, When::Idle), resting(Piece::Music, When::Always)],
            cover: Cover::Whole,
            hide: true,
            load: [true, false, true],
            popups: [false, true],
            open_on: OpenOn::Click,
            show_on: ShowOn::InUse,
            dim: false,
            shift: false,
            games: false,
            shortcut: Shortcut { ctrl: true, alt: false, shift: true, key: Key::F(9) },
            minutes: 25,
        }
    }

    #[test]
    fn everything_survives_being_saved() {
        let bare = Settings {
            open: vec![placed(Piece::Clock, Step::Small)],
            closed: vec![],
            load: [false, false, true],
            popups: [false; 2],
            ..Settings::default()
        };
        for s in [Settings::default(), unusual(), bare] {
            assert_eq!(Settings::from_text(&s.to_text()), s);
        }
    }

    #[test]
    fn saving_replaces_the_old_file() {
        let folder = std::env::temp_dir().join(format!("float-test-{}", std::process::id()));
        let file = folder.join("inner").join("settings.txt");
        write(&file, "one").unwrap();
        write(&file, "two").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn nonsense_falls_back_to_the_defaults() {
        let text = "theme = pink\nsize\n= =\ntimer minutes = 0\nshortcut = Alt + F4\ndim = maybe\n\
                    pc load = none\npop up = fps";
        assert_eq!(Settings::from_text(text), Settings::default());
        let s =
            Settings::from_text("open notch = music large, music small\nclosed notch = fps idle");
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn settings_from_before_arranging_still_work() {
        let same = "upper bubble = clock\nlower bubble = load\nnothing playing = hide";
        assert_eq!(Settings::from_text(same), Settings::default());
        let s =
            Settings::from_text("upper bubble = off\nlower bubble = mic\nnothing playing = clock");
        assert_eq!(s.open, [placed(Piece::Music, Step::Large), placed(Piece::Mic, Step::Medium)]);
        assert_eq!(s.closed.last(), Some(&resting(Piece::Clock, When::Idle)));
        let s = Settings::from_text("upper bubble = timer\nlower bubble = off");
        assert_eq!(s.open[1], placed(Piece::Timer, Step::Large));
        // Saved by a version that still had an FPS bubble.
        let s = Settings::from_text("upper bubble = fps\nlower bubble = timer");
        assert_eq!(s.open[1].piece, Piece::Clock);
    }

    #[test]
    fn held_files_always_get_a_place() {
        let s = Settings::default();
        assert_eq!(s.open_holding(false), s.open);
        assert_eq!(s.open_holding(true).last(), Some(&placed(Piece::Files, Step::Small)));
        assert_eq!(s.open_holding(true)[..3], s.open[..]);
    }

    #[test]
    fn one_reading_always_stays() {
        let mut s = Settings::default();
        s.toggle_reading(0);
        s.toggle_reading(1);
        assert_eq!(s.load, [false, false, true]);
        s.toggle_reading(2);
        assert_eq!(s.load, [false, false, true]);
        s.toggle_reading(0);
        assert_eq!(s.load, [true, false, true]);
    }

    #[test]
    fn shortcuts_follow_the_prototype_rules() {
        let plain = Shortcut { ctrl: false, alt: false, shift: false, key: Key::Char(b'K') };
        assert!(plain.problem().is_some());
        assert!(Shortcut { shift: true, ..plain }.problem().is_some());
        assert!(Shortcut { ctrl: true, ..plain }.problem().is_none());
        assert!(Shortcut { key: Key::F(4), ..plain }.problem().is_none());
        assert!(Shortcut { alt: true, key: Key::F(4), ..plain }.problem().is_some());
        assert!(Shortcut { alt: true, shift: true, key: Key::F(4), ..plain }.problem().is_none());
        assert_eq!(Shortcut::default().name(), "Alt + `");
    }
}
