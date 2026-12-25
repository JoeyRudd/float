//! What Float is showing and why. No Windows calls, so it can be tested alone.

use std::path::PathBuf;
use std::sync::Arc;

use crate::arrange::Arrange;
use crate::art::{Art, WIDEST};
use crate::audio::Levels;
use crate::layout::{Plan, View};
use crate::load::Load;
use crate::pieces::{Piece, Step, When};
use crate::settings::{Cover, LONGEST, Settings, Theme};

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
    pub settings: Settings,
    /// The pointer is at a notch that hides until then.
    pub near: bool,
    /// Only while the person is moving pieces around.
    pub arrange: Option<Arrange>,
}

impl Model {
    pub fn view(&self) -> View {
        if self.arrange.is_some() {
            return View::Arrange;
        }
        match self.event {
            Some(Event::Volume) => View::Volume,
            Some(Event::Mic) => View::Mic,
            Some(Event::File) => View::File,
            Some(Event::Done) => View::Done,
            None if self.open => View::Full,
            None if self.game || self.rest().is_empty() => View::Hide,
            None if self.settings.hide && !self.near => View::Hide,
            None => View::Rest,
        }
    }

    /// Whether the notch is out of sight while it is closed.
    pub fn tucked(&self) -> bool {
        self.settings.hide || self.rest().is_empty()
    }

    /// Whether a piece has something to say right now.
    fn active(&self, piece: Piece) -> bool {
        match piece {
            Piece::Music => self.playing(),
            Piece::Timer => self.timer.is_some(),
            Piece::Files => !self.held.is_empty(),
            Piece::Mic => self.levels.mic_muted == Some(true),
            Piece::Clock | Piece::Load | Piece::Volume | Piece::Output => true,
        }
    }

    /// The pieces of the closed notch that show right now.
    fn rest(&self) -> Vec<Piece> {
        let list = &self.settings.closed;
        let busy = |p: Piece, when| match when {
            When::Always => true,
            When::Active => self.active(p),
            When::Idle => false,
        };
        let idle = !list.iter().any(|p| busy(p.piece, p.when));
        let shows = |when| when == When::Idle && idle;
        list.iter().filter(|p| busy(p.piece, p.when) || shows(p.when)).map(|p| p.piece).collect()
    }

    pub fn plan(&self) -> Plan {
        let s = &self.settings;
        let (open, rest) = match &self.arrange {
            Some(_) => (s.open.clone(), s.closed.iter().map(|p| p.piece).collect()),
            None => (s.open_holding(!self.held.is_empty()), self.rest()),
        };
        Plan {
            view: self.view(),
            open,
            rest,
            readings: s.readings(),
            length: self.length(),
            aspect: self.aspect(),
            bench: self.arrange.as_ref().map(|a| a.bench(s)),
        }
    }

    /// Width over height of the cover when all of it is shown. `None` when it blends in.
    pub fn aspect(&self) -> Option<f64> {
        let art = self.song.as_ref().and_then(|s| s.art.as_ref());
        (self.settings.cover == Cover::Whole).then(|| art.map_or(1.0, |a| a.aspect()).min(WIDEST))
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

    /// Whether a piece is on screen.
    pub fn shows(&self, piece: Piece) -> bool {
        match self.view() {
            View::Full => self.settings.open.iter().any(|p| p.piece == piece),
            View::Rest => self.rest().contains(&piece),
            // The panel has every piece.
            View::Arrange => true,
            _ => false,
        }
    }

    pub fn shows_time(&self) -> bool {
        self.shows(Piece::Clock)
    }

    pub fn shows_load(&self) -> bool {
        self.shows(Piece::Load)
    }

    /// True while something on screen changes once a second.
    pub fn ticks(&self) -> bool {
        let counting = self.timer.is_some_and(|t| t.running()) && self.shows(Piece::Timer);
        let large = |p: &crate::pieces::Placed| p.piece == Piece::Music && p.step == Step::Large;
        let seeking = self.view() == View::Full
            && self.playing()
            && self.length() > 0.0
            && self.settings.open.iter().any(large);
        counting || seeking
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
    use crate::pieces::resting;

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
        assert_eq!(m.rest(), [Piece::Music]);
        m.start_timer(0.0);
        assert_eq!(m.rest(), [Piece::Music, Piece::Timer]);
        m.song.as_mut().unwrap().playing = false;
        assert_eq!(m.rest(), [Piece::Timer]);
        m.timer = None;
        assert_eq!(m.view(), View::Hide);
        m.hold(vec!["C:/brief.pdf".into()]);
        assert_eq!((m.view(), m.rest()), (View::Rest, vec![Piece::Files]));
        assert_eq!(Model::default().view(), View::Hide);
    }

    #[test]
    fn idle_pieces_wait_for_the_others() {
        let mut m = playing();
        m.settings.closed.push(resting(Piece::Clock, When::Idle));
        assert_eq!(m.rest(), [Piece::Music]);
        m.song = None;
        assert_eq!(m.rest(), [Piece::Clock]);
        m.settings.closed.push(resting(Piece::Load, When::Always));
        assert_eq!(m.rest(), [Piece::Load]);
    }

    #[test]
    fn a_notch_told_to_hide_still_opens_and_gives_news() {
        let mut m = playing();
        m.settings.hide = true;
        assert_eq!(m.view(), View::Hide);
        assert!(!m.ticks());
        m.event = Some(Event::Volume);
        assert_eq!(m.view(), View::Volume);
        m.event = None;
        m.near = true;
        assert_eq!(m.view(), View::Rest);
        m.open = true;
        assert_eq!(m.view(), View::Full);
    }

    #[test]
    fn a_whole_cover_has_a_shape_and_a_blended_one_does_not() {
        let mut m = playing();
        assert_eq!(m.aspect(), None);
        m.settings.cover = Cover::Whole;
        assert_eq!(m.aspect(), Some(1.0));
        let art = |width| Art { width, height: 100, pixels: vec![], accent: None };
        m.song.as_mut().unwrap().art = Some(Arc::new(art(150)));
        assert_eq!(m.aspect(), Some(1.5));
        m.song.as_mut().unwrap().art = Some(Arc::new(art(400)));
        assert_eq!(m.aspect(), Some(WIDEST));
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
    fn readings_are_only_needed_while_on_screen() {
        let mut m = playing();
        assert!(!m.shows_time() && !m.shows_load());
        m.open = true;
        assert!(m.shows_time() && m.shows_load());
        m.settings.open.truncate(1);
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
