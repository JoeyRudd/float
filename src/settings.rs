//! What the person has chosen, and the small text file it is kept in.
//!
//! The file has one `name = value` per line. Lines that make no sense are skipped, so
//! an old or hand-edited file can never stop Float from starting.

use std::path::{Path, PathBuf};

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
    /// What one of the two bubbles beside the open notch shows.
    Bubble {
        #[default] Clock "clock" "Clock",
        Load "load" "PC load",
        Timer "timer" "Timer",
        Mic "mic" "Mic",
        /// No bubble. The other one takes the room.
        Off "off" "Off",
    }
}
choices! {
    /// What shows while nothing is playing.
    Idle { #[default] Hide "hide" "Hide", Clock "clock" "Clock", Load "load" "PC load", }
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

/// The longest timer, in minutes.
pub const LONGEST: u32 = 180;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub theme: Theme,
    pub accent: Accent,
    pub size: Size,
    pub motion: Motion,
    /// Upper, then lower. Never the same, unless both are off.
    pub bubbles: [Bubble; 2],
    /// Which of `READINGS` PC load shows. At least one.
    pub load: [bool; 3],
    /// Which of `POPUPS` show when something outside Float changes them.
    pub popups: [bool; 2],
    pub idle: Idle,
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
            bubbles: [Bubble::Clock, Bubble::Load],
            load: [true; 3],
            popups: [true; 2],
            idle: Idle::default(),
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
    /// Put `what` in a bubble. If the other one has it already, they trade places.
    pub fn set_bubble(&mut self, slot: usize, what: Bubble) {
        if what != Bubble::Off && self.bubbles[1 - slot] == what {
            self.bubbles[1 - slot] = self.bubbles[slot];
        }
        self.bubbles[slot] = what;
    }

    /// Show a reading or leave it out. The last one stays, so PC load is never empty.
    pub fn toggle_reading(&mut self, i: usize) {
        self.load[i] = !self.load[i];
        if !self.load.contains(&true) {
            self.load[i] = true;
        }
    }

    pub fn to_text(&self) -> String {
        let yes = |b: bool| if b { "yes" } else { "no" };
        format!(
            "theme = {}\naccent = {}\nsize = {}\nanimation = {}\nupper bubble = {}\n\
             lower bubble = {}\npc load = {}\npop up = {}\nnothing playing = {}\nopen on = {}\nshow on = {}\ndim = {}\n\
             shift = {}\ngames = {}\nshortcut = {}\ntimer minutes = {}\n",
            self.theme.key(),
            self.accent.key(),
            self.size.key(),
            self.motion.key(),
            self.bubbles[0].key(),
            self.bubbles[1].key(),
            picked(READINGS, self.load),
            picked(POPUPS, self.popups),
            self.idle.key(),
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
        for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
            let v = v.trim();
            match k.trim() {
                "theme" => put(&mut s.theme, Theme::read(v)),
                "accent" => put(&mut s.accent, Accent::read(v)),
                "size" => put(&mut s.size, Size::read(v)),
                "animation" => put(&mut s.motion, Motion::read(v)),
                "upper bubble" => {
                    if let Some(b) = Bubble::read(v) {
                        s.set_bubble(0, b);
                    }
                }
                "lower bubble" => {
                    if let Some(b) = Bubble::read(v) {
                        s.set_bubble(1, b);
                    }
                }
                "pc load" => {
                    put(&mut s.load, read_picked(READINGS, v).filter(|on| on.contains(&true)))
                }
                "pop up" => put(&mut s.popups, read_picked(POPUPS, v)),
                "nothing playing" => put(&mut s.idle, Idle::read(v)),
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
            bubbles: [Bubble::Mic, Bubble::Timer],
            load: [true, false, true],
            popups: [false, true],
            idle: Idle::Load,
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
            bubbles: [Bubble::Off; 2],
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
        // Both bubbles the same.
        let s = Settings::from_text("upper bubble = mic\nlower bubble = mic");
        assert_ne!(s.bubbles[0], s.bubbles[1]);
        // Saved by a version that still had an FPS bubble.
        let s = Settings::from_text("upper bubble = fps\nlower bubble = clock\nfps counter = yes");
        assert_eq!(s.bubbles, [Bubble::Load, Bubble::Clock]);
    }

    #[test]
    fn bubbles_trade_places() {
        let mut s = Settings::default();
        s.set_bubble(1, Bubble::Clock);
        assert_eq!(s.bubbles, [Bubble::Load, Bubble::Clock]);
        s.set_bubble(1, Bubble::Mic);
        assert_eq!(s.bubbles, [Bubble::Load, Bubble::Mic]);
        // Turning one off leaves the other alone, also when that one is off.
        s.set_bubble(0, Bubble::Off);
        assert_eq!(s.bubbles, [Bubble::Off, Bubble::Mic]);
        s.set_bubble(1, Bubble::Off);
        assert_eq!(s.bubbles, [Bubble::Off; 2]);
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
