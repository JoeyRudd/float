//! What is playing, from the same Windows service the lock screen uses.
//!
//! It runs on its own thread because these calls wait on the music app, which
//! may be slow. The thread sleeps until Windows reports a change.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, IStream};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;
use windows::core::Result;

use crate::art::{self, Art};

const TICKS: f64 = 1e7;

#[derive(Clone)]
pub struct Playing {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Seconds. Zero when the app doesn't say.
    pub length: f64,
    pub at: f64,
    /// When `at` was right.
    pub taken: Instant,
    pub art: Option<Arc<Art>>,
}

pub enum Ask {
    Toggle,
    Next,
    Previous,
    Seek(f64),
    /// Another app became the current one.
    NewSession,
    NewSong,
    NewState,
}

pub struct Media {
    ask: Sender<Ask>,
    latest: Arc<Mutex<Option<Playing>>>,
}

impl Media {
    /// `changed` is called on the media thread whenever `latest` has something new.
    pub fn start(changed: impl Fn() + Send + 'static) -> Self {
        let (ask, asked) = channel();
        let latest = Arc::new(Mutex::new(None));
        let (tx, out) = (ask.clone(), latest.clone());
        let _ = std::thread::Builder::new().name("media".into()).stack_size(256 << 10).spawn(
            move || {
                // Without the service there is simply never any music.
                let _ = watch(tx, asked, &out, &changed);
            },
        );
        Self { ask, latest }
    }

    pub fn ask(&self, what: Ask) {
        let _ = self.ask.send(what);
    }

    pub fn latest(&self) -> Option<Playing> {
        self.latest.lock().unwrap().clone()
    }
}

/// A session with our event handlers on it.
struct Watched {
    session: Session,
    song: i64,
    state: i64,
    time: i64,
}

impl Watched {
    fn new(session: Session, tx: &Sender<Ask>) -> Result<Self> {
        let (a, b, c) = (tx.clone(), tx.clone(), tx.clone());
        Ok(Self {
            song: session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                let _ = a.send(Ask::NewSong);
                Ok(())
            }))?,
            state: session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                let _ = b.send(Ask::NewState);
                Ok(())
            }))?,
            time: session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                let _ = c.send(Ask::NewState);
                Ok(())
            }))?,
            session,
        })
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.song);
        let _ = self.session.RemovePlaybackInfoChanged(self.state);
        let _ = self.session.RemoveTimelinePropertiesChanged(self.time);
    }
}

fn watch(
    tx: Sender<Ask>,
    asked: Receiver<Ask>,
    latest: &Mutex<Option<Playing>>,
    changed: &impl Fn(),
) -> Result<()> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let manager = Manager::RequestAsync()?.join()?;
    let on_switch = tx.clone();
    manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
        let _ = on_switch.send(Ask::NewSession);
        Ok(())
    }))?;
    let _ = tx.send(Ask::NewSession);

    let mut now: Option<Watched> = None;
    // Song details are kept between state changes, so art is only decoded once.
    let mut song: Option<(String, String, Option<Arc<Art>>)> = None;
    while let Ok(first) = asked.recv() {
        let (mut new_session, mut new_song) = (false, false);
        // Apps report changes in bursts. Take them all, then look once.
        for ask in std::iter::once(first).chain(asked.try_iter()) {
            let s = now.as_ref().map(|w| &w.session);
            match (ask, s) {
                (Ask::NewSession, _) => new_session = true,
                (Ask::NewSong, _) => new_song = true,
                (Ask::Toggle, Some(s)) => drop(s.TryTogglePlayPauseAsync()),
                (Ask::Next, Some(s)) => drop(s.TrySkipNextAsync()),
                (Ask::Previous, Some(s)) => drop(s.TrySkipPreviousAsync()),
                (Ask::Seek(to), Some(s)) => {
                    drop(s.TryChangePlaybackPositionAsync((to * TICKS) as i64));
                }
                _ => {}
            }
        }
        if new_session {
            now = manager.GetCurrentSession().ok().and_then(|s| Watched::new(s, &tx).ok());
            song = None;
        }
        let playing = now.as_ref().and_then(|w| {
            if new_song || song.is_none() {
                song = Some(read_song(&w.session, song.take()).ok()?);
            }
            read_state(&w.session, song.as_ref()?).ok()
        });
        *latest.lock().unwrap() = playing;
        changed();
    }
    Ok(())
}

type Song = (String, String, Option<Arc<Art>>);

fn read_song(s: &Session, before: Option<Song>) -> Result<Song> {
    let p = s.TryGetMediaPropertiesAsync()?.join()?;
    let mut title = p.Title()?.to_string_lossy();
    if title.trim().is_empty() {
        title = "Unknown title".into();
    }
    let art = p.Thumbnail().and_then(|t| {
        let stream = t.OpenReadAsync()?.join()?;
        let stream: IStream = unsafe { CreateStreamOverRandomAccessStream(&stream)? };
        art::decode(&stream)
    });
    let art = art.ok().map(Arc::new);
    // Same picture as before: keep the old one rather than hold two copies.
    let art = match (art, before.and_then(|b| b.2)) {
        (Some(new), Some(old)) if new == old => Some(old),
        (new, _) => new,
    };
    Ok((title, p.Artist()?.to_string_lossy(), art))
}

fn read_state(s: &Session, song: &Song) -> Result<Playing> {
    let status = s.GetPlaybackInfo()?.PlaybackStatus()?;
    // Apps pass through these two between songs.
    let playing = [Status::Playing, Status::Changing, Status::Opened].contains(&status);
    let t = s.GetTimelineProperties()?;
    let start = t.StartTime()?.duration;
    let length = ((t.EndTime()?.duration - start) as f64 / TICKS).max(0.0);
    let mut at = (t.Position()?.duration - start) as f64 / TICKS;
    // Apps report the position now and then, with the time it was right.
    let updated = t.LastUpdatedTime()?.universal_time;
    if status == Status::Playing && updated > 0 {
        let FILETIME { dwLowDateTime: low, dwHighDateTime: high } =
            unsafe { GetSystemTimeAsFileTime() };
        let age = ((high as i64) << 32 | low as i64) - updated;
        at += (age as f64 / TICKS).max(0.0);
    }
    Ok(Playing {
        title: song.0.clone(),
        artist: song.1.clone(),
        playing,
        length,
        at: at.clamp(0.0, length),
        taken: Instant::now(),
        art: song.2.clone(),
    })
}
