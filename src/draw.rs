//! Draws what is inside each shape. Coordinates are the prototype's pixels.

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use crate::art::{Art, SIDE};
use crate::layout::{BUTTONS, Button, Content, VOLUME, seek_bar};
use crate::model::{Model, clock, name_of};
use crate::path::{self, Cmd};
use crate::settings::{Bubble, READINGS};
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
        let song = m.song.as_ref();
        let title = song.map_or("Nothing playing", |s| &s.title);
        let (w, h) = what.size();
        let (w, mid) = (w as f32, h as f32 / 2.0);
        unsafe { self.dc.SetTransform(&self.base) };
        match what {
            Content::Clock => {
                self.text(&[span(&m.time, 14.0, 600, self.look.text)], At::Middle(w / 2.0), mid)
            }
            Content::Load(_) => {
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
            Content::Timer | Content::SideTimer => {
                let left = clock(m.timer_left(now).ceil());
                self.text(&[span(&left, 14.0, 600, self.look.text)], At::Middle(w / 2.0), mid)
            }
            Content::Play => {
                self.cover(song.and_then(|s| s.art.as_deref()), 36.0)?;
                self.fitted(&[span(title, 14.0, 600, self.look.text)], 46.0, mid, 134.0)
            }
            Content::Full => self.full(m, now, ptr),
            Content::Volume => {
                let volume = m.levels.volume.unwrap_or(0);
                self.icon(SPEAKER, 12.0, 9.0, 18.0, self.look.text, true)?;
                self.icon(SPEAKER, 12.0, 9.0, 18.0, self.look.text, false)?;
                if volume > 0 {
                    self.icon(WAVES, 12.0, 9.0, 18.0, self.look.text, false)?;
                }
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
                let muted = m.levels.mic_muted == Some(true);
                let label = match m.levels.mic_muted {
                    Some(true) => "Mic muted",
                    Some(false) => "Mic live",
                    None => "No mic",
                };
                let label = [span(label, 14.0, 600, self.look.text)];
                let x = (w - self.measure(&label)? - 26.0) / 2.0;
                let tint = if muted { self.look.red } else { self.look.text };
                self.icon(MIC, x, 9.0, 18.0, tint, false)?;
                if muted {
                    self.icon(SLASH, x, 9.0, 18.0, tint, false)?;
                }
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
            Content::Held | Content::HeldOpen => {
                let size = if what == Content::Held { 18.0 } else { 22.0 };
                let at = (w - size) / 2.0;
                self.icon(PAPER, at, at, size, self.look.text, false)
            }
            Content::Done => {
                let done = [span("Time’s up", 14.0, 600, self.look.text)];
                self.text(&done, At::Middle(w / 2.0), mid)
            }
            Content::Output => {
                let tint = if m.levels.can_switch { self.look.text } else { self.look.muted };
                self.icon(
                    if m.levels.headphones { PHONES } else { BOX },
                    9.0,
                    9.0,
                    18.0,
                    tint,
                    false,
                )
            }
            Content::Bubble(Bubble::Load) => match &readings(m)[..] {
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
            Content::Tall(Bubble::Load) => {
                let parts = readings(m);
                let top = mid - 13.0 * (parts.len() - 1) as f32;
                for (i, (k, v)) in parts.iter().enumerate() {
                    let y = top + 26.0 * i as f32;
                    self.text(&[span(k, 13.0, 500, self.look.muted)], At::Left(16.0), y)?;
                    self.text(&[span(v, 16.0, 600, self.look.text)], At::Right(w - 16.0), y)?;
                }
                Ok(())
            }
            Content::Bubble(b) => {
                let (label, value) = words(b, m, now);
                self.bubble(&label, &value)
            }
            Content::Tall(b) => {
                let (label, value) = words(b, m, now);
                self.text(&[span(&label, 13.0, 500, self.look.muted)], At::Left(16.0), 41.0)?;
                self.text(&[span(&value, 24.0, 600, self.look.text)], At::Left(16.0), 67.0)
            }
        }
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

    fn full(&self, m: &Model, now: f64, ptr: &Pointer) -> Result<()> {
        let song = m.song.as_ref();
        self.cover(song.and_then(|s| s.art.as_deref()), 112.0)?;
        let title = song.map_or("Nothing playing", |s| &s.title);
        let artist = song.map_or("Play something to see it here", |s| &s.artist);
        self.fitted(&[span(title, 17.0, 600, self.look.text)], 132.0, 23.0, 192.0)?;
        self.fitted(&[span(artist, 13.0, 500, self.look.muted)], 132.0, 43.0, 192.0)?;
        let tint = if song.is_some() { self.look.text } else { self.look.track };
        for (b, r) in BUTTONS {
            let (d, size) = match b {
                Button::Prev => (PREV, 20.0),
                Button::Next => (NEXT, 20.0),
                Button::Toggle if m.playing() => (PAUSE, 26.0),
                Button::Toggle => (PLAY, 26.0),
            };
            let (cx, cy) = ((r.l + r.w / 2.0) as f32, (r.t + r.h / 2.0) as f32);
            let mut shrink = 1.0;
            if song.is_some() && ptr.over == Some(b) {
                if ptr.down {
                    shrink = 0.92;
                }
                let radius = 22.0 * shrink;
                let circle = D2D1_ELLIPSE {
                    point: Vector2 { x: cx, y: cy },
                    radiusX: radius,
                    radiusY: radius,
                };
                unsafe { self.dc.FillEllipse(&circle, &self.brush(self.look.hover)?) };
            }
            let size = size * shrink;
            self.icon(d, cx - size / 2.0, cy - size / 2.0, size, tint, true)?;
        }
        let Some(song) = song.filter(|s| s.length > 0.0) else { return Ok(()) };
        let (at, bar) = (song.position(now), seek_bar(song.length));
        self.text(&[span(&clock(at), 13.0, 500, self.look.muted)], At::Left(132.0), 88.0)?;
        let done = (at / song.length) as f32;
        self.bar(bar.l as f32, 86.0, bar.w as f32, done, m.accent())?;
        self.text(&[span(&clock(song.length), 13.0, 500, self.look.muted)], At::Right(454.0), 88.0)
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

    /// Album art at the left end, or a plain tile without any.
    pub fn cover(&self, art: Option<&Art>, size: f32) -> Result<()> {
        let to = D2D_RECT_F { left: 0.0, top: 0.0, right: size, bottom: size };
        let Some(art) = art else {
            unsafe { self.dc.FillRectangle(&to, &self.brush(self.look.hover)?) };
            return Ok(());
        };
        let look = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        unsafe {
            let side = D2D_SIZE_U { width: SIDE, height: SIDE };
            let pixels = Some(art.pixels.as_ptr().cast());
            let picture = self.dc.CreateBitmap(side, pixels, SIDE * 4, &look)?;
            let smooth = D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC;
            self.dc.DrawBitmap(&picture, Some(&to), 1.0, smooth, None, None);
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

/// The label and value of a bubble that has just one of each.
fn words(what: Bubble, m: &Model, now: f64) -> (String, String) {
    let (label, value) = match what {
        Bubble::Clock => return (m.date.clone(), m.time.clone()),
        Bubble::Timer => {
            let label = match m.timer {
                None => "Start",
                Some(t) if t.running() => "Timer",
                Some(_) => "Paused",
            };
            return (label.into(), clock(m.timer_left(now).ceil()));
        }
        Bubble::Mic => (
            "Mic",
            match m.levels.mic_muted {
                Some(true) => "Muted",
                Some(false) => "Live",
                None => "None",
            },
        ),
        // Drawn by themselves, or not at all.
        Bubble::Load | Bubble::Off => ("", ""),
    };
    (label.into(), value.into())
}

/// A whole number, or a dash while there is none.
fn number(v: Option<u32>) -> String {
    v.map_or("–".into(), |v| v.to_string())
}
