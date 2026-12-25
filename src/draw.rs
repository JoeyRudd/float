//! Draws what is inside each shape. Coordinates are the prototype's pixels.

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use crate::arrange::{Arrange, Control, Look};
use crate::art::Art;
use crate::layout::{
    Button, Content, Rect, VOLUME, beside, buttons, corner, frame, seek_bar, volume_bar,
};
use crate::model::{Model, clock, name_of};
use crate::path::{self, Cmd};
use crate::pieces::{Piece, Step};
use crate::settings::READINGS;
use crate::theme::Palette;

const PREV: &str = "M18 6v12l-9-6zM6 6h2v12H6z";
const PLAY: &str = "M8 5v14l11-7z";
const PAUSE: &str = "M7 5h3.500v14H7zM13.500 5H17v14h-3.500z";
const NEXT: &str = "M6 6v12l9-6zM16 6h2v12h-2z";
const SPEAKER: &str = "M4 9.500v5h3.500L12 18.500v-13L7.500 9.500z";
const WAVES: &str = "M15.500 9.500a3.500 3.500 0 0 1 0 5M18 7a7 7 0 0 1 0 10";
const PHONES: &str = "M4 18v-5a8 8 0 0 1 16 0v5M4 14h3v6H4zM17 14h3v6h-3z";
const BOX: &str = "M6 3h12v18H6zM12 7h.01M9 14a3 3 0 1 0 6 0a3 3 0 1 0-6 0";
const MIC: &str = "M9 6a3 3 0 0 1 6 0v5a3 3 0 0 1-6 0zM5.500 11.500a6.500 6.500 0 0 0 13 0M12 18v3";
const SLASH: &str = "M4 4l16 16";
const PAPER: &str = "M6 3h8l4 4v14H6zM14 3v4h4";
pub const TICK: &str = "M5 12.500l4.500 4.500L19 7.500";
pub const PLUS: &str = "M12 6v12M6 12h12";
#[cfg(test)]
pub const ICONS: [&str; 13] =
    [PREV, PLAY, PAUSE, NEXT, SPEAKER, WAVES, PHONES, BOX, MIC, SLASH, PAPER, TICK, PLUS];

static FONT: &[u8] = include_bytes!("../assets/fonts/HankenGrotesk.ttf");

pub fn color(rgb: u32) -> D2D1_COLOR_F {
    let c = |shift: u32| ((rgb >> shift) & 255) as f32 / 255.0;
    D2D1_COLOR_F { r: c(16), g: c(8), b: c(0), a: 1.0 }
}

pub struct Span<'a> {
    text: &'a str,
    size: f32,
    weight: i32,
    color: u32,
}

pub const fn span(text: &str, size: f32, weight: i32, color: u32) -> Span<'_> {
    Span { text, size, weight, color }
}

#[derive(Clone, Copy)]
pub enum At {
    Left(f32),
    Middle(f32),
    Right(f32),
}

/// Fonts. Kept for the life of the app, separate from anything on the GPU.
pub struct Fonts {
    dwrite: IDWriteFactory5,
    format: IDWriteTextFormat,
    typography: IDWriteTypography,
    // Owns the font bytes registration, so it has to outlive the format.
    _loader: IDWriteInMemoryFontFileLoader,
}

impl Fonts {
    pub fn new() -> Result<Self> {
        unsafe {
            let dwrite: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            let loader = dwrite.CreateInMemoryFontFileLoader()?;
            dwrite.RegisterFontFileLoader(&loader)?;
            let file = loader.CreateInMemoryFontFileReference(
                &dwrite,
                FONT.as_ptr().cast(),
                FONT.len() as u32,
                None,
            )?;
            let builder = dwrite.CreateFontSetBuilder()?;
            builder.AddFontFile(&file)?;
            let fonts = dwrite.CreateFontCollectionFromFontSet(&builder.CreateFontSet()?)?;
            let format = dwrite.CreateTextFormat(
                w!("Hanken Grotesk"),
                &fonts,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                14.0,
                w!("en-us"),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let typography = dwrite.CreateTypography()?;
            typography.AddFontFeature(DWRITE_FONT_FEATURE {
                nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                parameter: 1,
            })?;
            Ok(Self { dwrite, format, typography, _loader: loader })
        }
    }
}

pub struct Pointer {
    pub over: Option<Button>,
    pub down: bool,
}

pub struct Canvas<'a> {
    pub dc: &'a ID2D1DeviceContext,
    pub fonts: &'a Fonts,
    /// Maps prototype pixels onto the surface.
    pub base: Matrix3x2,
    pub look: &'static Palette,
}

impl Canvas<'_> {
    pub fn draw(&self, what: Content, m: &Model, now: f64, ptr: &Pointer) -> Result<()> {
        let (w, h) = what.size();
        let (w, h) = (w as f32, h as f32);
        let mid = h / 2.0;
        unsafe { self.dc.SetTransform(&self.base) };
        match what {
            Content::Piece(p, step) => {
                self.piece(p, step, m, now, ptr)?;
                self.picked(p, w, h, m)
            }
            Content::Pill(p, _) => {
                self.pill(p, m, now)?;
                self.picked(p, w, h, m)
            }
            Content::Hole(..) => {
                self.ring([0.0, 0.0, w, h, corner(h as f64) as f32], -2.0, 2.0, self.look.track)
            }
            Content::Bar(_) => self.arranging(m, false, now, ptr),
            Content::Panel(_) => self.arranging(m, true, now, ptr),
            Content::Volume => {
                let volume = m.levels.volume.unwrap_or(0);
                self.speaker(m, 12.0, 9.0)?;
                self.bar(
                    VOLUME.l as f32,
                    16.0,
                    VOLUME.w as f32,
                    volume as f32 / 100.0,
                    self.look.text,
                )?;
                let v = volume.to_string();
                self.text(&[span(&v, 14.0, 600, self.look.text)], At::Right(232.0), mid)
            }
            Content::Mic => {
                let label = match m.levels.mic_muted {
                    Some(true) => "Mic muted",
                    Some(false) => "Mic live",
                    None => "No mic",
                };
                let label = [span(label, 14.0, 600, self.look.text)];
                let x = (w - self.measure(&label)? - 26.0) / 2.0;
                self.mic(m, x, 9.0, 18.0)?;
                self.text(&label, At::Left(x + 26.0), mid)
            }
            Content::File => {
                let (a, b) = match &m.incoming {
                    Some(name) => ("Drop to keep here".into(), self.short(name, "", 13.0, 232.0)?),
                    None if m.held.len() > 1 => {
                        (name_of(&m.held) + " kept", "Drag them out when you need them".into())
                    }
                    None => (
                        self.short(&name_of(&m.held), " kept", 14.0, 232.0)?,
                        "Drag it out when you need it".into(),
                    ),
                };
                let middle = At::Middle(w / 2.0);
                self.text(&[span(&a, 14.0, 600, self.look.text)], middle, 27.0)?;
                self.text(&[span(&b, 13.0, 500, self.look.muted)], middle, 46.0)
            }
            Content::Done => {
                let done = [span("Time’s up", 14.0, 600, self.look.text)];
                self.text(&done, At::Middle(w / 2.0), mid)
            }
            Content::Output => self.output(m, 9.0, 9.0, 18.0),
        }
    }

    /// Marks the piece that the bar under the notch is about.
    fn picked(&self, p: Piece, w: f32, h: f32, m: &Model) -> Result<()> {
        if m.arrange.as_ref().and_then(|a| a.picked) != Some(p) {
            return Ok(());
        }
        self.ring([0.0, 0.0, w, h, corner(h as f64) as f32], -2.0, 2.0, self.look.chosen)
    }

    fn speaker(&self, m: &Model, x: f32, y: f32) -> Result<()> {
        self.icon(SPEAKER, x, y, 18.0, self.look.text, true)?;
        self.icon(SPEAKER, x, y, 18.0, self.look.text, false)?;
        if m.levels.volume.unwrap_or(0) > 0 {
            self.icon(WAVES, x, y, 18.0, self.look.text, false)?;
        }
        Ok(())
    }

    fn mic(&self, m: &Model, x: f32, y: f32, size: f32) -> Result<()> {
        let muted = m.levels.mic_muted == Some(true);
        let tint = if muted { self.look.red } else { self.look.text };
        self.icon(MIC, x, y, size, tint, false)?;
        if muted {
            self.icon(SLASH, x, y, size, tint, false)?;
        }
        Ok(())
    }

    fn output(&self, m: &Model, x: f32, y: f32, size: f32) -> Result<()> {
        let tint = if m.levels.can_switch { self.look.text } else { self.look.muted };
        self.icon(if m.levels.headphones { PHONES } else { BOX }, x, y, size, tint, false)
    }

    /// A piece of the closed notch.
    fn pill(&self, piece: Piece, m: &Model, now: f64) -> Result<()> {
        let what = Content::Pill(piece, m.settings.readings());
        let (w, mid) = (what.size().0 as f32, 18.0);
        let strong = |text: &str| {
            self.text(&[span(text, 14.0, 600, self.look.text)], At::Middle(w / 2.0), mid)
        };
        match piece {
            Piece::Music => {
                self.picture(what, m)?;
                let title = m.song.as_ref().map_or("Nothing playing", |s| &s.title);
                let x = beside(what, m.aspect()) as f32;
                self.fitted(&[span(title, 14.0, 600, self.look.text)], x, mid, 180.0 - x)
            }
            Piece::Clock => strong(&m.time),
            Piece::Timer => strong(&clock(m.timer_left(now).ceil())),
            Piece::Load => {
                let parts = readings(m);
                let mut widths = Vec::new();
                for (k, v) in &parts {
                    widths.push(self.measure(&self.pair(k, v, 14.0))?);
                }
                let gaps = 14.0 * (parts.len() - 1) as f32;
                let mut x = (w - widths.iter().sum::<f32>() - gaps) / 2.0;
                for (width, (k, v)) in widths.iter().zip(&parts) {
                    self.text(&self.pair(k, v, 14.0), At::Left(x), mid)?;
                    x += width + 14.0;
                }
                Ok(())
            }
            Piece::Volume => {
                self.speaker(m, 11.0, 9.0)?;
                let v = number(m.levels.volume.map(|v| v as u32));
                self.text(&[span(&v, 14.0, 600, self.look.text)], At::Middle(46.0), mid)
            }
            Piece::Mic => self.mic(m, 9.0, 9.0, 18.0),
            Piece::Output => self.output(m, 9.0, 9.0, 18.0),
            Piece::Files => self.icon(PAPER, 9.0, 9.0, 18.0, self.look.text, false),
        }
    }

    /// A piece of the open notch.
    fn piece(&self, p: Piece, step: Step, m: &Model, now: f64, ptr: &Pointer) -> Result<()> {
        let (w, h) = p.size(step);
        let (w, mid) = (w as f32, h as f32 / 2.0);
        // An icon, and in the wider size what it means.
        let labelled = |words: &str, icon: &dyn Fn(f32, f32, f32) -> Result<()>| {
            if step == Step::Small {
                return icon((w - 22.0) / 2.0, 15.0, 22.0);
            }
            let words = [span(words, 14.0, 600, self.look.text)];
            let room = self.measure(&words)?.min(80.0);
            let x = (w - room - 26.0) / 2.0;
            icon(x, 17.0, 18.0)?;
            self.fitted(&words, x + 26.0, mid, 80.5)
        };
        match (p, step) {
            (Piece::Music, _) => self.music(step, m, now, ptr),
            (Piece::Clock | Piece::Timer, Step::Small) => {
                let value = words(p, m, now).1;
                let size = if value.len() > 5 { 13.0 } else { 16.0 };
                self.text(&[span(&value, size, 600, self.look.text)], At::Middle(w / 2.0), mid)
            }
            (Piece::Clock | Piece::Timer, Step::Medium) => {
                let (label, value) = words(p, m, now);
                self.bubble(&label, &value)
            }
            (Piece::Clock | Piece::Timer, Step::Large) => {
                let (label, value) = words(p, m, now);
                self.text(&[span(&label, 13.0, 500, self.look.muted)], At::Left(16.0), 41.0)?;
                self.text(&[span(&value, 24.0, 600, self.look.text)], At::Left(16.0), 67.0)
            }
            (Piece::Load, Step::Small) => match readings(m).first() {
                Some((k, v)) => {
                    let x = At::Middle(w / 2.0);
                    self.text(&[span(k, 12.0, 500, self.look.muted)], x, 17.0)?;
                    self.text(&[span(v, 14.0, 600, self.look.text)], x, 34.0)
                }
                None => Ok(()),
            },
            (Piece::Load, Step::Medium) => match &readings(m)[..] {
                [(k, v)] => self.bubble(k, v),
                [a, b] => {
                    self.text(&self.pair(a.0, &a.1, 13.0), At::Left(16.0), mid)?;
                    self.text(&self.pair(b.0, &b.1, 13.0), At::Right(w - 16.0), mid)
                }
                all => {
                    // No room side by side, so each name goes above its number.
                    for (i, (k, v)) in all.iter().enumerate() {
                        let x = At::Middle(w / 2.0 + 37.0 * (i as f32 - 1.0));
                        self.text(&[span(k, 12.0, 500, self.look.muted)], x, 17.0)?;
                        self.text(&[span(v, 14.0, 600, self.look.text)], x, 34.0)?;
                    }
                    Ok(())
                }
            },
            (Piece::Load, Step::Large) => {
                let parts = readings(m);
                let top = mid - 13.0 * (parts.len() - 1) as f32;
                for (i, (k, v)) in parts.iter().enumerate() {
                    let y = top + 26.0 * i as f32;
                    self.text(&[span(k, 13.0, 500, self.look.muted)], At::Left(16.0), y)?;
                    self.text(&[span(v, 16.0, 600, self.look.text)], At::Right(w - 16.0), y)?;
                }
                Ok(())
            }
            (Piece::Volume, _) => {
                let (bar, volume) = (volume_bar(step), m.levels.volume.unwrap_or(0));
                self.speaker(m, 16.0, 17.0)?;
                let done = volume as f32 / 100.0;
                self.bar(bar.l as f32, 24.0, bar.w as f32, done, self.look.text)?;
                if step == Step::Small {
                    return Ok(());
                }
                let v = volume.to_string();
                self.text(&[span(&v, 16.0, 600, self.look.text)], At::Right(w - 16.0), mid)
            }
            (Piece::Mic, _) => {
                let words = match m.levels.mic_muted {
                    Some(true) => "Muted",
                    Some(false) => "Mic live",
                    None => "No mic",
                };
                labelled(words, &|x, y, size| self.mic(m, x, y, size))
            }
            (Piece::Output, _) => {
                let words = if m.levels.headphones { "Headphones" } else { "Speakers" };
                labelled(words, &|x, y, size| self.output(m, x, y, size))
            }
            (Piece::Files, _) => {
                let none = m.held.is_empty();
                let words = if none { "No files".into() } else { name_of(&m.held) };
                let tint = if none { self.look.muted } else { self.look.text };
                labelled(&words, &|x, y, size| self.icon(PAPER, x, y, size, tint, false))
            }
        }
    }

    /// The cover, either blended into the left end or all of it in a frame of its own.
    fn picture(&self, what: Content, m: &Model) -> Result<()> {
        let art = m.song.as_ref().and_then(|s| s.art.as_deref());
        let Some(aspect) = m.aspect() else { return self.cover(art, what.size().1 as f32) };
        let (l, tall) = frame(what);
        let top = (what.size().1 - tall) / 2.0;
        let top = if what == Content::Piece(Piece::Music, Step::Medium) { l } else { top };
        let (l, t, w, h) = (l as f32, top as f32, (tall * aspect) as f32, tall as f32);
        // One wider than there is room for is lower instead.
        let low = art.map_or(h, |a| h.min(w / a.aspect() as f32));
        let r = if h > 40.0 { 8.0 } else { 5.0 };
        self.inside([l, t + (h - low) / 2.0, w, low, r], || match art {
            Some(a) => self.image(a, [0.0, 0.0, a.width as f32, a.height as f32], w, low),
            None => self.cover(None, w.max(low)),
        })
    }

    fn music(&self, step: Step, m: &Model, now: f64, ptr: &Pointer) -> Result<()> {
        let what = Content::Piece(Piece::Music, step);
        let song = m.song.as_ref();
        self.picture(what, m)?;
        let whole = m.aspect().is_some();
        let x = beside(what, m.aspect()) as f32;
        let title = song.map_or("Nothing playing", |s| &s.title);
        let artist = song.map_or("Play something to see it here", |s| &s.artist);
        let all = buttons(step, whole);
        let (size, top, end) = match step {
            Step::Small => (14.0, 26.0, all[0].1.l as f32),
            Step::Medium => (16.0, 25.0, 258.0),
            Step::Large => (17.0, 23.0, all[0].1.l as f32 - 8.0),
        };
        self.fitted(&[span(title, size, 600, self.look.text)], x, top, end - x)?;
        if step != Step::Small {
            let artist = [span(artist, 13.0, 500, self.look.muted)];
            self.fitted(&artist, x, top + 20.0, end - x)?;
        }
        for (b, r) in all {
            self.button(b, r, m, ptr)?;
        }
        let Some(song) = song.filter(|s| s.length > 0.0 && step == Step::Large) else {
            return Ok(());
        };
        let (at, bar) = (song.position(now), seek_bar(song.length, m.aspect()));
        self.text(&[span(&clock(at), 13.0, 500, self.look.muted)], At::Left(x), 88.0)?;
        let done = (at / song.length) as f32;
        self.bar(bar.l as f32, 86.0, bar.w as f32, done, m.accent())?;
        self.text(&[span(&clock(song.length), 13.0, 500, self.look.muted)], At::Right(464.0), 88.0)
    }

    fn button(&self, b: Button, r: Rect, m: &Model, ptr: &Pointer) -> Result<()> {
        let tint = if m.song.is_some() { self.look.text } else { self.look.track };
        let (d, size) = match b {
            Button::Prev => (PREV, 20.0),
            Button::Next => (NEXT, 20.0),
            Button::Toggle if m.playing() => (PAUSE, 26.0),
            Button::Toggle => (PLAY, 26.0),
        };
        let (cx, cy) = r.middle();
        let (cx, cy) = (cx as f32, cy as f32);
        let mut shrink = 1.0;
        if m.song.is_some() && ptr.over == Some(b) {
            if ptr.down {
                shrink = 0.92;
            }
            let radius = 22.0 * shrink;
            let point = Vector2 { x: cx, y: cy };
            let circle = D2D1_ELLIPSE { point, radiusX: radius, radiusY: radius };
            unsafe { self.dc.FillEllipse(&circle, &self.brush(self.look.hover)?) };
        }
        let size = size * shrink;
        self.icon(d, cx - size / 2.0, cy - size / 2.0, size, tint, true)
    }

    /// The bar or the panel under a notch that is being arranged.
    fn arranging(&self, m: &Model, panel: bool, now: f64, ptr: &Pointer) -> Result<()> {
        let Some(a) = &m.arrange else { return Ok(()) };
        let s = &m.settings;
        let words = |text: &str, size, weight, ink, x, y| {
            self.text(&[span(text, size, weight, ink)], At::Left(x), y)
        };
        if panel {
            words("Arrange notch", 17.0, 600, self.look.text, 20.0, 30.0)?;
            self.fill(20.0, 246.0, 660.0, 1.0, 0.0, self.look.hover)?;
            words("Hide until I point at it", 14.0, 500, self.look.text, 20.0, 265.0)?;
            let note = "Touch the top middle of the screen with your mouse to bring it back";
            words(note, 12.0, 500, self.look.muted, 20.0, 283.0)?;
        } else if let Some(hint) = a.hint(s) {
            let middle = At::Middle(a.bench(s).bar.w as f32 / 2.0);
            return self.text(&[span(hint, 13.0, 500, self.look.text)], middle, 22.0);
        } else if let Some(p) = a.picked {
            words(p.label(), 14.0, 600, self.look.text, 16.0, 22.0)?;
        }
        let all = a.controls(s, panel);
        // What joins a few choices up goes behind all of them.
        let joined = |a: &Control, b: &Control| {
            let both = [a, b].iter().all(|c| matches!(c.look, Look::Choice(_)));
            both && a.at.l + a.at.w == b.at.l
        };
        for group in all.chunk_by(joined).filter(|g| g.len() > 1) {
            let (a, b) = (group[0].at, group[group.len() - 1].at);
            let [l, t, w, h, r] = [a.l, a.t, b.l + b.w - a.l, a.h, a.r].map(|v| v as f32);
            self.fill(l - 2.0, t - 2.0, w + 4.0, h + 4.0, r + 2.0, self.look.hover)?;
        }
        for c in all {
            self.control(a, &c, m, now, ptr)?;
        }
        Ok(())
    }

    fn control(&self, a: &Arrange, c: &Control, m: &Model, now: f64, ptr: &Pointer) -> Result<()> {
        let [l, t, w, h] = [c.at.l, c.at.t, c.at.w, c.at.h].map(|v| v as f32);
        let r = c.at.r as f32;
        let (look, over) = (self.look, a.over == Some(c.what));
        let mid = t + h / 2.0;
        let word = |x: f32, weight, ink| {
            self.text(&[span(c.label, 13.0, weight, ink)], At::Middle(x), mid)
        };
        match c.look {
            Look::Choice(on) => {
                if on {
                    self.fill(l, t, w, h, r, look.chosen)?;
                }
                let ink = if on { look.window } else { look.text };
                word(l + w / 2.0, if on { 600 } else { 500 }, ink)
            }
            Look::Pick(on) => {
                let (back, ink) =
                    if on { (look.chosen, look.window) } else { (look.hover, look.text) };
                self.fill(l, t, w, h, r, back)?;
                self.icon(if on { TICK } else { PLUS }, l + 7.0, mid - 7.0, 14.0, ink, false)?;
                word(l + w / 2.0 + 9.0, if on { 600 } else { 500 }, ink)
            }
            Look::Plain => {
                if over {
                    self.fill(l, t, w, h, r, look.hover)?;
                }
                word(l + w / 2.0, 500, look.text)
            }
            Look::Main => {
                self.fill(l, t, w, h, r, look.chosen)?;
                word(l + w / 2.0, 600, look.window)
            }
            Look::Switch(on) => {
                let (back, knob, at) = if on {
                    (look.chosen, look.window, 26.0)
                } else {
                    (look.track, look.muted, 10.0)
                };
                self.fill(l + 2.0, mid - 10.0, 36.0, 20.0, 10.0, back)?;
                self.fill(l + at - 4.0, mid - 6.0, 12.0, 12.0, 6.0, knob)
            }
            Look::Tile(free) => {
                let ink = if free { look.text } else { look.muted };
                let name = [span(c.label, 12.0, 500, ink)];
                self.text(&name, At::Middle(l + w / 2.0), t + h + 13.0)?;
                let line = if over { look.muted } else { look.track };
                if free {
                    self.tile(c, m, now, ptr)?;
                }
                self.ring([l, t, w, h, r], -1.0, 1.0, line)
            }
        }
    }

    /// A piece in the panel, as it looks in the notch.
    fn tile(&self, c: &Control, m: &Model, now: f64, ptr: &Pointer) -> Result<()> {
        let crate::arrange::Do::Shelf(piece) = c.what else { return Ok(()) };
        let [l, t, w, h, r] = [c.at.l, c.at.t, c.at.w, c.at.h, c.at.r].map(|v| v as f32);
        self.inside([l, t, w, h, r], || {
            let moved = Matrix3x2 { m11: 1.0, m12: 0.0, m21: 0.0, m22: 1.0, m31: l, m32: t };
            let here = Canvas { base: moved * self.base, ..*self };
            unsafe { here.dc.SetTransform(&here.base) };
            match piece {
                // Even its small size is too wide.
                Piece::Music => {
                    here.cover(m.song.as_ref().and_then(|s| s.art.as_deref()), 52.0)?;
                    let icon = if m.playing() { PAUSE } else { PLAY };
                    here.icon(icon, 60.0, 14.0, 24.0, self.look.text, true)?;
                    here.icon(NEXT, 96.0, 16.0, 20.0, self.look.text, true)
                }
                Piece::Volume => here.piece(piece, Step::Small, m, now, ptr),
                _ => here.piece(piece, Step::Medium, m, now, ptr),
            }
        })
    }

    /// A bubble with a quiet label on the left and a value on the right.
    fn bubble(&self, label: &str, value: &str) -> Result<()> {
        self.text(&[span(label, 13.0, 500, self.look.muted)], At::Left(16.0), 26.0)?;
        self.text(&[span(value, 16.0, 600, self.look.text)], At::Right(116.0), 26.0)
    }

    /// A quiet name and its number, such as "CPU 12".
    fn pair<'a>(&self, name: &'a str, value: &'a str, size: f32) -> [Span<'a>; 3] {
        let quiet = |text| span(text, size, 500, self.look.muted);
        [quiet(name), quiet(" "), span(value, 14.0, 600, self.look.text)]
    }

    /// `name` and `end`, with the middle of the name cut out until it fits in `room`.
    fn short(&self, name: &str, end: &str, size: f32, room: f32) -> Result<String> {
        let all: Vec<char> = name.chars().collect();
        let mut text = format!("{name}{end}");
        let mut keep = all.len().min(80);
        while self.measure(&[span(&text, size, 600, 0)])? > room && keep > 8 {
            keep -= 1;
            // Leave the end alone, since it says what kind of file it is.
            let front: String = all[..keep - 7].iter().collect();
            let back: String = all[all.len() - 7..].iter().collect();
            text = format!("{front}…{back}{end}");
        }
        Ok(text)
    }

    pub fn brush(&self, rgb: u32) -> Result<ID2D1SolidColorBrush> {
        unsafe { self.dc.CreateSolidColorBrush(&color(rgb), None) }
    }

    /// A 4 px progress bar.
    fn bar(&self, x: f32, y: f32, w: f32, done: f32, rgb: u32) -> Result<()> {
        for (w, rgb) in [(w, self.look.track), (w * done, rgb)] {
            let r = w.min(4.0) / 2.0;
            let rect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + 4.0 },
                radiusX: r,
                radiusY: 2.0,
            };
            unsafe { self.dc.FillRoundedRectangle(&rect, &self.brush(rgb)?) };
        }
        Ok(())
    }

    fn layout(&self, spans: &[Span]) -> Result<IDWriteTextLayout> {
        let text: Vec<u16> = spans.iter().flat_map(|s| s.text.encode_utf16()).collect();
        unsafe {
            let l = self.fonts.dwrite.CreateTextLayout(&text, &self.fonts.format, 1000.0, 100.0)?;
            let mut start = 0;
            for s in spans {
                let length = s.text.encode_utf16().count() as u32;
                let range = DWRITE_TEXT_RANGE { startPosition: start, length };
                l.SetFontSize(s.size, range)?;
                l.SetFontWeight(DWRITE_FONT_WEIGHT(s.weight), range)?;
                l.SetDrawingEffect(&self.brush(s.color)?, range)?;
                l.SetTypography(&self.fonts.typography, range)?;
                start += length;
            }
            Ok(l)
        }
    }

    pub fn measure(&self, spans: &[Span]) -> Result<f32> {
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { self.layout(spans)?.GetMetrics(&mut m)? };
        Ok(m.widthIncludingTrailingWhitespace)
    }

    pub fn text(&self, spans: &[Span], at: At, middle: f32) -> Result<()> {
        let l = self.layout(spans)?;
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { l.GetMetrics(&mut m)? };
        let x = match at {
            At::Left(x) => x,
            At::Middle(x) => x - m.width / 2.0,
            At::Right(x) => x - m.width,
        };
        let origin = Vector2 { x, y: middle - m.height / 2.0 };
        unsafe {
            self.dc.DrawTextLayout(
                origin,
                &l,
                &self.brush(self.look.text)?,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }

    /// Left-aligned text that ends in "…" when it is wider than `room`.
    pub fn fitted(&self, spans: &[Span], x: f32, middle: f32, room: f32) -> Result<()> {
        let l = self.layout(spans)?;
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            l.SetMaxWidth(room)?;
            let dots = self.fonts.dwrite.CreateEllipsisTrimmingSign(&l)?;
            let trim = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            };
            l.SetTrimming(&trim, &dots)?;
            l.GetMetrics(&mut m)?;
            let origin = Vector2 { x, y: middle - m.height / 2.0 };
            self.dc.DrawTextLayout(
                origin,
                &l,
                &self.brush(self.look.text)?,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
        Ok(())
    }

    /// Draw something designed on a `from`-sized square at `x, y`, `size` wide.
    fn placed(&self, x: f32, y: f32, k: f32, f: impl FnOnce() -> Result<()>) -> Result<()> {
        let m = Matrix3x2 { m11: k, m12: 0.0, m21: 0.0, m22: k, m31: x, m32: y };
        unsafe {
            self.dc.SetTransform(&(m * self.base));
            let done = f();
            self.dc.SetTransform(&self.base);
            done
        }
    }

    fn geometry(&self, d: &str) -> Result<ID2D1PathGeometry> {
        unsafe {
            let factory = self.dc.GetFactory()?;
            let shape = factory.CreatePathGeometry()?;
            let sink = shape.Open()?;
            let mut open = false;
            for cmd in path::parse(d) {
                match cmd {
                    Cmd::Move(x, y) => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        sink.BeginFigure(Vector2 { x, y }, D2D1_FIGURE_BEGIN_FILLED);
                        open = true;
                    }
                    Cmd::Line(x, y) => sink.AddLine(Vector2 { x, y }),
                    Cmd::Arc(r, large, clockwise, x, y) => sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: Vector2 { x, y },
                        size: D2D_SIZE_F { width: r, height: r },
                        rotationAngle: 0.0,
                        sweepDirection: if clockwise {
                            D2D1_SWEEP_DIRECTION_CLOCKWISE
                        } else {
                            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                        },
                        arcSize: if large { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                    }),
                    Cmd::Close => {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                }
            }
            if open {
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            sink.Close()?;
            Ok(shape)
        }
    }

    /// A 24-unit icon, filled or as a 1.8-unit rounded outline.
    pub fn icon(&self, d: &str, x: f32, y: f32, size: f32, rgb: u32, fill: bool) -> Result<()> {
        let shape = self.geometry(d)?;
        let brush = self.brush(rgb)?;
        self.placed(x, y, size / 24.0, || unsafe {
            if fill {
                self.dc.FillGeometry(&shape, &brush, None);
            } else {
                let round = self.dc.GetFactory()?.CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES {
                        startCap: D2D1_CAP_STYLE_ROUND,
                        endCap: D2D1_CAP_STYLE_ROUND,
                        dashCap: D2D1_CAP_STYLE_ROUND,
                        lineJoin: D2D1_LINE_JOIN_ROUND,
                        miterLimit: 10.0,
                        dashStyle: D2D1_DASH_STYLE_SOLID,
                        dashOffset: 0.0,
                    },
                    None,
                )?;
                self.dc.DrawGeometry(&shape, &brush, 1.8, &round.cast::<ID2D1StrokeStyle>()?);
            }
            Ok(())
        })
    }

    /// A rounded box, filled.
    pub fn fill(&self, l: f32, t: f32, w: f32, h: f32, r: f32, rgb: u32) -> Result<()> {
        unsafe { self.dc.FillRoundedRectangle(&rounded(l, t, w, h, r), &self.brush(rgb)?) };
        Ok(())
    }

    /// The outline of a rounded box, drawn `out` px outside it.
    pub fn ring(&self, b: [f32; 5], out: f32, thick: f32, rgb: u32) -> Result<()> {
        let (by, brush) = (out + thick / 2.0, self.brush(rgb)?);
        let [l, t, w, h, r] = b;
        let shape = rounded(l - by, t - by, w + 2.0 * by, h + 2.0 * by, r + by);
        unsafe { self.dc.DrawRoundedRectangle(&shape, &brush, thick, None) };
        Ok(())
    }

    /// Draw at `x, y` and only inside a rounded box of this size there.
    pub fn inside(&self, [x, y, w, h, r]: [f32; 5], f: impl FnOnce() -> Result<()>) -> Result<()> {
        self.placed(x, y, 1.0, || unsafe {
            let shape = self
                .dc
                .GetFactory()?
                .CreateRoundedRectangleGeometry(&rounded(0.0, 0.0, w, h, r))?;
            let layer = D2D1_LAYER_PARAMETERS1 {
                contentBounds: D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h },
                geometricMask: std::mem::ManuallyDrop::new(Some(shape.cast()?)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            self.dc.PushLayer(&layer, None);
            let done = f();
            self.dc.PopLayer();
            drop(std::mem::ManuallyDrop::into_inner(layer.geometricMask));
            done
        })
    }

    /// Part of a drawing as a thin square-ended line.
    pub fn outline(&self, d: &str, x: f32, y: f32, k: f32, thick: f32, rgb: u32) -> Result<()> {
        let (shape, brush) = (self.geometry(d)?, self.brush(rgb)?);
        self.placed(x, y, k, || {
            unsafe { self.dc.DrawGeometry(&shape, &brush, thick, None) };
            Ok(())
        })
    }

    /// The middle of the album art as a square at the left end, or a plain tile without any.
    pub fn cover(&self, art: Option<&Art>, size: f32) -> Result<()> {
        let Some(art) = art else {
            let to = D2D_RECT_F { left: 0.0, top: 0.0, right: size, bottom: size };
            unsafe { self.dc.FillRectangle(&to, &self.brush(self.look.hover)?) };
            return Ok(());
        };
        let (w, h) = (art.width as f32, art.height as f32);
        let side = w.min(h);
        self.image(art, [(w - side) / 2.0, (h - side) / 2.0, side, side], size, size)
    }

    /// Part of a picture, drawn from the top left corner at a size.
    fn image(&self, art: &Art, [x, y, from_w, from_h]: [f32; 4], w: f32, h: f32) -> Result<()> {
        let look = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let to = D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h };
        let from = D2D_RECT_F { left: x, top: y, right: x + from_w, bottom: y + from_h };
        unsafe {
            let size = D2D_SIZE_U { width: art.width, height: art.height };
            let pixels = Some(art.pixels.as_ptr().cast());
            let picture = self.dc.CreateBitmap(size, pixels, art.width * 4, &look)?;
            let smooth = D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC;
            self.dc.DrawBitmap(&picture, Some(&to), 1.0, smooth, Some(&from), None);
        }
        Ok(())
    }
}

fn rounded(l: f32, t: f32, w: f32, h: f32, r: f32) -> D2D1_ROUNDED_RECT {
    let rect = D2D_RECT_F { left: l, top: t, right: l + w, bottom: t + h };
    D2D1_ROUNDED_RECT { rect, radiusX: r, radiusY: r }
}

/// The readings the person picked, with their names.
fn readings(m: &Model) -> Vec<(&'static str, String)> {
    let all = READINGS.into_iter().zip([m.load.cpu, m.load.gpu, m.load.ram]);
    all.zip(m.settings.load).filter(|(_, on)| *on).map(|((k, v), _)| (k, number(v))).collect()
}

/// The label and value of the clock or the timer.
fn words(what: Piece, m: &Model, now: f64) -> (String, String) {
    if what == Piece::Clock {
        return (m.date.clone(), m.time.clone());
    }
    let label = match m.timer {
        None => "Start",
        Some(t) if t.running() => "Timer",
        Some(_) => "Paused",
    };
    (label.into(), clock(m.timer_left(now).ceil()))
}

/// A whole number, or a dash while there is none.
fn number(v: Option<u32>) -> String {
    v.map_or("–".into(), |v| v.to_string())
}
