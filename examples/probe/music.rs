//! A stand-in music app. It reports songs to Windows the way Spotify does and
//! reacts to the media controls, but never makes a sound.

use std::sync::{Arc, Mutex};

use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Manager;
use windows::Media::Playback::MediaPlayer;
use windows::Media::*;
use windows::Storage::Streams::*;
use windows::core::{HSTRING, Result};

/// Title, artist, cover colour, length in seconds.
pub const SONGS: [(&str, &str, u32, i64); 2] = [
    ("Low Season", "Tidewater", 0xe0734a, 221),
    ("A Title That Goes On For Much Longer Than The Notch", "The Annex", 0xd8c15a, 4210),
];

#[derive(Default)]
pub struct State {
    pub song: usize,
    pub paused: bool,
    pub sought: Option<f64>,
}

pub struct Music {
    _player: MediaPlayer,
    controls: SystemMediaTransportControls,
    pub state: Arc<Mutex<State>>,
}

fn seconds(s: i64) -> TimeSpan {
    TimeSpan { duration: s * 10_000_000 }
}

/// A one-colour .bmp with a grey stripe.
fn cover(rgb: u32) -> Result<RandomAccessStreamReference> {
    const N: u32 = 64;
    let mut bmp = b"BM".to_vec();
    for v in [54 + N * N * 4, 0, 54, 40, N, N, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        bmp.extend(v.to_le_bytes());
    }
    for i in 0..N * N {
        let grey = (N * 24..N * 40).contains(&i);
        bmp.extend((if grey { 0xff303030 } else { 0xff000000 | rgb }).to_le_bytes());
    }
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(&bmp)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    RandomAccessStreamReference::CreateFromStream(&stream)
}

fn report(c: &SystemMediaTransportControls, s: &State) -> Result<()> {
    let (title, artist, colour, length) = SONGS[s.song];
    let show = c.DisplayUpdater()?;
    show.SetType(MediaPlaybackType::Music)?;
    let about = show.MusicProperties()?;
    about.SetTitle(&HSTRING::from(title))?;
    about.SetArtist(&HSTRING::from(artist))?;
    show.SetThumbnail(&cover(colour)?)?;
    show.Update()?;
    let time = SystemMediaTransportControlsTimelineProperties::new()?;
    time.SetEndTime(seconds(length))?;
    time.SetMaxSeekTime(seconds(length))?;
    time.SetPosition(seconds(s.sought.map_or(84, |s| s as i64)))?;
    c.UpdateTimelineProperties(&time)?;
    c.SetPlaybackStatus(if s.paused {
        MediaPlaybackStatus::Paused
    } else {
        MediaPlaybackStatus::Playing
    })
}

impl Music {
    pub fn start() -> Result<Self> {
        let player = MediaPlayer::new()?;
        player.CommandManager()?.SetIsEnabled(false)?;
        let controls = player.SystemMediaTransportControls()?;
        controls.SetIsEnabled(true)?;
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        controls.SetIsNextEnabled(true)?;
        controls.SetIsPreviousEnabled(true)?;
        let state = Arc::new(Mutex::new(State::default()));
        let (c, s) = (controls.clone(), state.clone());
        controls.ButtonPressed(&TypedEventHandler::<
            SystemMediaTransportControls,
            SystemMediaTransportControlsButtonPressedEventArgs,
        >::new(move |_, e| {
            let mut s = s.lock().unwrap();
            type B = SystemMediaTransportControlsButton;
            match e.as_ref().unwrap().Button()? {
                B::Play => s.paused = false,
                B::Pause => s.paused = true,
                B::Next | B::Previous => {
                    s.song = 1 - s.song;
                    s.sought = None;
                }
                _ => {}
            }
            report(&c, &s)
        }))?;
        let (c, s) = (controls.clone(), state.clone());
        controls.PlaybackPositionChangeRequested(&TypedEventHandler::<
            SystemMediaTransportControls,
            PlaybackPositionChangeRequestedEventArgs,
        >::new(move |_, e| {
            let mut s = s.lock().unwrap();
            let to = e.as_ref().unwrap().RequestedPlaybackPosition()?;
            s.sought = Some(to.duration as f64 / 1e7);
            report(&c, &s)
        }))?;
        report(&controls, &state.lock().unwrap())?;
        Ok(Self { _player: player, controls, state })
    }

    pub fn pause(&self, paused: bool) {
        let mut s = self.state.lock().unwrap();
        s.paused = paused;
        report(&self.controls, &s).unwrap();
    }
}

/// True when Windows treats the stand-in as the current player. If someone's real
/// music is current instead, the probe must not press its buttons.
pub fn is_current() -> bool {
    let title = || -> Result<String> {
        let session = Manager::RequestAsync()?.join()?.GetCurrentSession()?;
        Ok(session.TryGetMediaPropertiesAsync()?.join()?.Title()?.to_string_lossy())
    };
    title().is_ok_and(|t| SONGS.iter().any(|s| s.0 == t))
}
