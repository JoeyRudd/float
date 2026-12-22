//! What Float is showing and why. No Windows calls, so it can be tested alone.
//!
//! The timer and file drop are still placeholders. They arrive in step 3.

use std::sync::Arc;

use crate::art::{Art, PLAIN};
use crate::audio::Levels;
use crate::layout::View;
use crate::load::Load;

const TIMER_SECS: f64 = 300.0;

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

    pub fn accent(&self) -> u32 {
        self.art.as_ref().map_or(PLAIN, |a| a.accent)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Volume,
    Mic,
    File,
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
    pub dropped: bool,
    pub quiet: bool,
    /// When the running timer started.
    timer: Option<f64>,
}

impl Model {
    pub fn view(&self) -> View {
        match self.event {
            Some(Event::Volume) => View::Volume,
            Some(Event::Mic) => View::Mic,
            Some(Event::File) => View::File,
            None if self.open => View::Full,
            None if self.game => View::Hide,
            None if self.playing() => View::Play,
            None if self.timer.is_some() => View::Timer,
            None => View::Hide,
        }
    }

    pub fn playing(&self) -> bool {
        self.song.as_ref().is_some_and(|s| s.playing)
    }

    /// Length of the song on show, or zero.
    pub fn length(&self) -> f64 {
        self.song.as_ref().map_or(0.0, |s| s.length)
    }

    pub fn side_timer(&self) -> bool {
        self.timer.is_some()
    }

    /// Changes from other apps are only worth showing when the notch may show at all.
    pub fn may_flash(&self) -> bool {
        !self.game || self.open
    }

    /// True while something on screen changes once a second.
    pub fn ticks(&self) -> bool {
        match self.view() {
            View::Full => self.playing() && self.length() > 0.0,
            View::Play | View::Timer => self.timer.is_some(),
            _ => false,
        }
    }

    pub fn toggle_timer(&mut self, now: f64) {
        self.timer = if self.timer.is_some() { None } else { Some(now) };
    }

    /// The placeholder timer starts over when it reaches zero, as the prototype's does.
    pub fn timer_left(&self, now: f64) -> f64 {
        self.timer.map_or(0.0, |start| TIMER_SECS - (now - start).rem_euclid(TIMER_SECS))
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
        m.toggle_timer(0.0);
        m.song.as_mut().unwrap().playing = false;
        assert_eq!(m.view(), View::Timer);
        m.toggle_timer(0.0);
        assert_eq!(m.view(), View::Hide);
        assert_eq!(Model::default().view(), View::Hide);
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
        m.toggle_timer(0.0);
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
