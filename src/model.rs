//! What Float is showing and why. No Windows calls, so it can be tested alone.
//!
//! Everything here is placeholder content for build step 1. Real music, volume,
//! mic and PC readings arrive in step 2.

use crate::layout::{Button, View};

pub const TRACK_SECS: f64 = 221.0;
const TIMER_SECS: f64 = 300.0;

pub struct Song {
    pub title: &'static str,
    pub artist: &'static str,
    pub accent: u32,
}

pub const SONGS: [Song; 3] = [
    Song { title: "Low Season", artist: "Tidewater", accent: 0xe0734a },
    Song { title: "Second Floor", artist: "The Annex", accent: 0xd8c15a },
    Song { title: "Cold Start", artist: "Perrin", accent: 0x8fbcae },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Volume,
    Mic,
    File,
}

/// Times are seconds on the caller's clock.
pub struct Model {
    pub open: bool,
    pub game: bool,
    pub event: Option<Event>,
    pub music: bool,
    pub song: usize,
    pub volume: i32,
    pub muted: bool,
    pub headphones: bool,
    pub dropped: bool,
    pub quiet: bool,
    /// Song position, and when it was last brought up to date.
    pos: (f64, f64),
    /// When the running timer started.
    timer: Option<f64>,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            open: false,
            game: false,
            event: None,
            music: true,
            song: 0,
            volume: 64,
            muted: false,
            headphones: true,
            dropped: false,
            quiet: false,
            pos: (84.0, 0.0),
            timer: None,
        }
    }
}

impl Model {
    pub fn view(&self) -> View {
        match self.event {
            Some(Event::Volume) => View::Volume,
            Some(Event::Mic) => View::Mic,
            Some(Event::File) => View::File,
            None if self.open => View::Full,
            None if self.game => View::Hide,
            None if self.music => View::Play,
            None if self.timer.is_some() => View::Timer,
            None => View::Hide,
        }
    }

    pub fn side_timer(&self) -> bool {
        self.timer.is_some()
    }

    /// True while something on screen changes once a second.
    pub fn ticks(&self) -> bool {
        match self.view() {
            View::Full => self.music,
            View::Play | View::Timer => self.timer.is_some(),
            _ => false,
        }
    }

    pub fn position(&self, now: f64) -> f64 {
        let (at, since) = self.pos;
        if self.music { (at + now - since).rem_euclid(TRACK_SECS) } else { at }
    }

    pub fn seek(&mut self, at: f64, now: f64) {
        self.pos = (at.clamp(0.0, TRACK_SECS), now);
    }

    pub fn set_music(&mut self, on: bool, now: f64) {
        self.pos = (self.position(now), now);
        self.music = on;
    }

    pub fn press(&mut self, b: Button, now: f64) {
        match b {
            Button::Toggle => self.set_music(!self.music, now),
            Button::Next => self.skip(1, now),
            Button::Prev => self.skip(SONGS.len() - 1, now),
        }
    }

    fn skip(&mut self, by: usize, now: f64) {
        self.song = (self.song + by) % SONGS.len();
        self.pos = (0.0, now);
    }

    pub fn toggle_timer(&mut self, now: f64) {
        self.timer = if self.timer.is_some() { None } else { Some(now) };
    }

    /// The placeholder timer starts over when it reaches zero, as the prototype's does.
    pub fn timer_left(&self, now: f64) -> f64 {
        self.timer.map_or(0.0, |start| TIMER_SECS - (now - start).rem_euclid(TIMER_SECS))
    }

    pub fn add_volume(&mut self, by: i32) {
        self.volume = (self.volume + by).clamp(0, 100);
    }
}

pub fn clock(secs: f64) -> String {
    let s = secs as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resting_view_follows_what_is_running() {
        let mut m = Model::default();
        assert_eq!(m.view(), View::Play);
        m.toggle_timer(0.0);
        m.set_music(false, 0.0);
        assert_eq!(m.view(), View::Timer);
        m.toggle_timer(0.0);
        assert_eq!(m.view(), View::Hide);
    }

    #[test]
    fn nothing_shows_in_a_game_until_opened() {
        let mut m = Model { game: true, ..Model::default() };
        assert_eq!(m.view(), View::Hide);
        m.open = true;
        assert_eq!(m.view(), View::Full);
    }

    #[test]
    fn events_cover_the_open_notch_then_give_way() {
        let mut m = Model { open: true, event: Some(Event::Volume), ..Model::default() };
        assert_eq!(m.view(), View::Volume);
        m.event = None;
        assert_eq!(m.view(), View::Full);
    }

    #[test]
    fn hidden_notch_never_ticks() {
        let mut m = Model { game: true, ..Model::default() };
        m.toggle_timer(0.0);
        assert!(!m.ticks());
    }

    #[test]
    fn pausing_holds_the_position() {
        let mut m = Model::default();
        m.seek(10.0, 0.0);
        m.set_music(false, 5.0);
        assert_eq!(m.position(60.0), 15.0);
        m.set_music(true, 60.0);
        assert_eq!(m.position(61.0), 16.0);
    }

    #[test]
    fn songs_wrap_both_ways() {
        let mut m = Model::default();
        m.press(Button::Prev, 0.0);
        assert_eq!(m.song, 2);
        m.press(Button::Next, 0.0);
        assert_eq!(m.song, 0);
    }

    #[test]
    fn volume_stays_in_range() {
        let mut m = Model::default();
        m.add_volume(500);
        assert_eq!(m.volume, 100);
        m.add_volume(-500);
        assert_eq!(m.volume, 0);
        assert_eq!(clock(252.9), "4:12");
    }
}
