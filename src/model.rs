//! What Float is showing and why. No Windows calls, so it can be tested alone.

use std::path::PathBuf;
use std::sync::Arc;

use crate::art::Art;
use crate::audio::Levels;
use crate::layout::{Extras, Plan, View};
use crate::load::Load;
use crate::settings::{Bubble, Idle, LONGEST, Settings, Theme};

#[derive(Clone)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Seconds. Zero when the music app doesn't say.
    pub length: f64,
    /// Position, and when it was right.
    pub at: (f64, f64),
    pub art: Option<Arc<Art>>,
}

impl Song {
    pub fn position(&self, now: f64) -> f64 {
        let (at, since) = self.at;
        let at = if self.playing { at + now - since } else { at };
        at.clamp(0.0, self.length)
    }
}

/// A countdown that can be paused. Times are seconds on the caller's clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Countdown {
    /// Time left at `since`, or for good while paused.
    left: f64,
    since: Option<f64>,
}

impl Countdown {
    pub fn start(secs: f64, now: f64) -> Self {
        Self { left: secs, since: Some(now) }
    }

    pub fn left(&self, now: f64) -> f64 {
        (self.left - self.since.map_or(0.0, |s| now - s)).max(0.0)
    }

    pub fn running(&self) -> bool {
        self.since.is_some()
    }

    pub fn pause_or_resume(&mut self, now: f64) {
        self.left = self.left(now);
        self.since = if self.running() { None } else { Some(now) };
    }

    /// The next whole minute up or down. `None` once there is nothing left.
    pub fn nudged(&self, up: bool, now: f64) -> Option<Self> {
        let left = nudge(self.left(now), up);
        (left > 0.0).then_some(Self { left, since: self.since.map(|_| now) })
    }
}

fn nudge(secs: f64, up: bool) -> f64 {
    let minutes = secs / 60.0;
    let to = if up { (minutes + 0.01).floor() + 1.0 } else { (minutes - 0.01).ceil() - 1.0 };
    to.clamp(0.0, LONGEST as f64) * 60.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Volume,
    Mic,
    File,
    /// The timer ran out.
    Done,
}

/// Times are seconds on the caller's clock.
#[derive(Default)]
pub struct Model {
    pub open: bool,
    pub game: bool,
    pub event: Option<Event>,
    pub song: Option<Song>,
    pub levels: Levels,
    pub load: Load,
    /// Such as "14:32" and "Tue 22".
    pub time: String,
    pub date: String,
    /// Name of a file being dragged over the notch.
    pub incoming: Option<String>,
    /// Files kept for later. Only where they are, not copies.
    pub held: Vec<PathBuf>,
    pub quiet: bool,
    pub timer: Option<Countdown>,
    /// Frames per second of the game in front.
    pub fps: Option<u32>,
    pub settings: Settings,
}

impl Model {
    pub fn view(&self) -> View {
        match self.event {
            Some(Event::Volume) => View::Volume,
            Some(Event::Mic) => View::Mic,
            Some(Event::File) => View::File,
            Some(Event::Done) => View::Done,
            None if self.open => View::Full,
            None if self.game => View::Hide,
            None if self.playing() => View::Play,
            None if self.timer.is_some() => View::Timer,
            None => match self.settings.idle {
                Idle::Clock => View::Clock,
                Idle::Load => View::Load,
                Idle::Hide if !self.held.is_empty() => View::Held,
                Idle::Hide => View::Hide,
            },
        }
    }

    pub fn plan(&self) -> Plan {
        Plan {
            view: self.view(),
            extras: Extras { timer: self.timer.is_some(), file: !self.held.is_empty() },
            bubbles: self.settings.bubbles,
            length: self.length(),
        }
    }

    pub fn playing(&self) -> bool {
        self.song.as_ref().is_some_and(|s| s.playing)
    }

    /// Length of the song on show, or zero.
    pub fn length(&self) -> f64 {
        self.song.as_ref().map_or(0.0, |s| s.length)
    }

    /// The colour of the progress bar and the playing bars.
    pub fn accent(&self) -> u32 {
        let theme = self.settings.theme;
        let art = || self.song.as_ref()?.art.as_ref()?.accent;
        let from_art =
            || art().map(|[dark, light]| if theme == Theme::Light { light } else { dark });
        self.settings.accent.colour(theme).or_else(from_art).unwrap_or(theme.palette().text)
    }

    /// Changes from other apps are only worth showing when the notch may show at all.
    pub fn may_flash(&self) -> bool {
        !self.game || self.open
    }

    fn shows(&self, bubble: Bubble) -> bool {
        self.view() == View::Full && self.settings.bubbles.contains(&bubble)
    }

    pub fn shows_time(&self) -> bool {
        self.view() == View::Clock || self.shows(Bubble::Clock)
    }

    pub fn shows_load(&self) -> bool {
        self.view() == View::Load || self.shows(Bubble::Load)
    }

    /// Frames are only counted in a game, and only while the number shows somewhere.
    pub fn wants_fps(&self) -> bool {
        self.game && (self.settings.fps || self.shows(Bubble::Fps))
    }

    /// True while something on screen changes once a second.
    pub fn ticks(&self) -> bool {
        let counting = self.timer.is_some_and(|t| t.running());
        match self.view() {
            View::Full => {
                self.playing() && self.length() > 0.0 || counting && self.shows(Bubble::Timer)
            }
            View::Play | View::Timer => counting,
            _ => false,
        }
    }

    pub fn start_timer(&mut self, now: f64) {
        self.timer = Some(Countdown::start(self.settings.minutes as f64 * 60.0, now));
    }

    /// Tapping the timer bubble: start, pause or carry on.
    pub fn tap_timer(&mut self, now: f64) {
        match &mut self.timer {
            Some(t) => t.pause_or_resume(now),
            None => self.start_timer(now),
        }
    }

    /// Scrolling over the timer bubble. Without a timer it sets how long the next one is.
    pub fn nudge_timer(&mut self, up: bool, now: f64) {
        match self.timer {
            Some(t) => self.timer = t.nudged(up, now),
            None => {
                let to = nudge(self.settings.minutes as f64 * 60.0, up) / 60.0;
                self.settings.minutes = to.max(1.0) as u32;
            }
        }
    }

    /// What the timer reads: time left, or the length the next one will have.
    pub fn timer_left(&self, now: f64) -> f64 {
        self.timer.map_or(self.settings.minutes as f64 * 60.0, |t| t.left(now))
    }

    /// Keep more files, once each.
    pub fn hold(&mut self, files: Vec<PathBuf>) {
        for f in files {
            if !self.held.contains(&f) {
                self.held.push(f);
            }
        }
    }
}

/// "brief.pdf", or "3 files".
pub fn name_of(files: &[PathBuf]) -> String {
    match files {
        // The root of a drive has no file name.
        [one] => one.file_name().unwrap_or(one.as_os_str()).to_string_lossy().into_owned(),
        _ => format!("{} files", files.len()),
    }
}

/// 1:05, or 1:02:03 for anything an hour or longer.
pub fn clock(secs: f64) -> String {
    let s = secs as u32;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> Song {
        Song {
            title: "Low Season".into(),
            artist: "Tidewater".into(),
            playing: true,
            length: 221.0,
            at: (84.0, 0.0),
            art: None,
        }
    }

    fn playing() -> Model {
        Model { song: Some(song()), ..Model::default() }
    }

    #[test]
    fn resting_view_follows_what_is_running() {
        let mut m = playing();
        assert_eq!(m.view(), View::Play);
        m.start_timer(0.0);
        m.song.as_mut().unwrap().playing = false;
        assert_eq!(m.view(), View::Timer);
        m.timer = None;
        assert_eq!(m.view(), View::Hide);
        m.hold(vec!["C:/brief.pdf".into()]);
        assert_eq!(m.view(), View::Held);
        m.settings.idle = Idle::Clock;
        assert_eq!(m.view(), View::Clock);
        assert!(m.plan().extras.file);
        assert_eq!(Model::default().view(), View::Hide);
    }

    #[test]
    fn timer_counts_pauses_and_ends() {
        let mut m = Model::default();
        assert_eq!(m.timer_left(0.0), 300.0);
        m.tap_timer(10.0);
        assert_eq!(m.timer_left(70.0), 240.0);
        m.tap_timer(70.0);
        assert!(!m.ticks());
        assert_eq!(m.timer_left(500.0), 240.0);
        m.tap_timer(500.0);
        assert!(m.ticks());
        assert_eq!(m.timer_left(501.0), 239.0);
        assert_eq!(m.timer_left(9999.0), 0.0);
    }

    #[test]
    fn scrolling_sets_whole_minutes() {
        let mut m = Model::default();
        m.nudge_timer(true, 0.0);
        assert_eq!(m.settings.minutes, 6);
        for _ in 0..20 {
            m.nudge_timer(false, 0.0);
        }
        assert_eq!(m.settings.minutes, 1);
        m.start_timer(0.0);
        m.nudge_timer(true, 18.0);
        assert_eq!(m.timer_left(18.0), 60.0);
        m.nudge_timer(true, 18.0);
        assert_eq!(m.timer_left(18.0), 120.0);
        m.nudge_timer(false, 28.0);
        assert_eq!(m.timer_left(28.0), 60.0);
        m.nudge_timer(false, 30.0);
        assert_eq!(m.timer, None);
    }

    #[test]
    fn each_file_is_kept_once() {
        let mut m = Model::default();
        m.hold(vec!["C:/a/brief.pdf".into()]);
        assert_eq!(name_of(&m.held), "brief.pdf");
        m.hold(vec!["C:/a/brief.pdf".into(), "C:/a/b.txt".into()]);
        assert_eq!(name_of(&m.held), "2 files");
    }

    #[test]
    fn frames_are_only_counted_when_asked_for() {
        let mut m = Model { game: true, ..playing() };
        assert!(!m.wants_fps());
        m.settings.fps = true;
        assert!(m.wants_fps());
        m.game = false;
        assert!(!m.wants_fps());
        m.settings.fps = false;
        m.settings.bubbles = [Bubble::Clock, Bubble::Fps];
        m.game = true;
        assert!(!m.wants_fps());
        m.open = true;
        assert!(m.wants_fps());
    }

    #[test]
    fn readings_are_only_needed_while_on_screen() {
        let mut m = playing();
        assert!(!m.shows_time() && !m.shows_load());
        m.open = true;
        assert!(m.shows_time() && m.shows_load());
        m.settings.bubbles = [Bubble::Mic, Bubble::Timer];
        assert!(!m.shows_time() && !m.shows_load());
    }

    #[test]
    fn nothing_shows_in_a_game_until_opened() {
        let mut m = Model { game: true, ..playing() };
        assert_eq!(m.view(), View::Hide);
        assert!(!m.may_flash());
        m.open = true;
        assert_eq!(m.view(), View::Full);
        assert!(m.may_flash());
    }

    #[test]
    fn events_cover_the_open_notch_then_give_way() {
        let mut m = Model { open: true, event: Some(Event::Volume), ..playing() };
        assert_eq!(m.view(), View::Volume);
        m.event = None;
        assert_eq!(m.view(), View::Full);
    }

    #[test]
    fn hidden_notch_never_ticks() {
        let mut m = Model { game: true, ..playing() };
        m.start_timer(0.0);
        assert!(!m.ticks());
    }

    #[test]
    fn position_runs_while_playing_and_stops_at_the_end() {
        let mut s = song();
        assert_eq!(s.position(10.0), 94.0);
        assert_eq!(s.position(9999.0), 221.0);
        s.playing = false;
        assert_eq!(s.position(10.0), 84.0);
    }

    #[test]
    fn long_times_show_hours() {
        assert_eq!(clock(252.9), "4:12");
        assert_eq!(clock(3723.0), "1:02:03");
    }
}
