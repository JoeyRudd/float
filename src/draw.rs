//! Draws what is inside each shape. Coordinates are the prototype's pixels.

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use crate::art::{Art, SIDE};
use crate::layout::{BUTTONS, Button, Content, VOLUME, seek_bar};
use crate::model::{Model, clock};
use crate::path::{self, Cmd};

pub const NOTCH: u32 = 0x000000;
const TEXT: u32 = 0xe6e5e2;
const MUTED: u32 = 0x96948f;
const TRACK: u32 = 0x2b2a28;
const HOVER: u32 = 0x262523;
const RED: u32 = 0xf0705a;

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
#[cfg(test)]
pub const ICONS: [&str; 10] = [PREV, PLAY, PAUSE, NEXT, SPEAKER, WAVES, PHONES, BOX, MIC, SLASH];

static FONT: &[u8] = include_bytes!("../assets/fonts/HankenGrotesk.ttf");

pub fn color(rgb: u32) -> D2D1_COLOR_F {
    let c = |shift: u32| ((rgb >> shift) & 255) as f32 / 255.0;
    D2D1_COLOR_F { r: c(16), g: c(8), b: c(0), a: 1.0 }
}

struct Span<'a> {
    text: &'a str,
    size: f32,
    weight: i32,
    color: u32,
}

const fn span(text: &str, size: f32, weight: i32, color: u32) -> Span<'_> {
    Span { text, size, weight, color }
}

#[derive(Clone, Copy)]
enum At {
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
                self.text(&[span(&m.time, 14.0, 600, TEXT)], At::Middle(w / 2.0), mid)
            }
            Content::Load => {
                let [cpu, gpu, ram] = [m.load.cpu, m.load.gpu, m.load.ram].map(percent);
                let parts = [("CPU ", &*cpu), ("GPU ", &*gpu), ("RAM ", &*ram)];
                let mut widths = [0.0; 3];
                for (at, (k, v)) in widths.iter_mut().zip(parts) {
                    *at = self.measure(&[span(k, 14.0, 500, MUTED), span(v, 14.0, 600, TEXT)])?;
                }
                let mut x = (w - widths.iter().sum::<f32>() - 28.0) / 2.0;
                for (width, (k, v)) in widths.iter().zip(parts) {
                    let pair = [span(k, 14.0, 500, MUTED), span(v, 14.0, 600, TEXT)];
                    self.text(&pair, At::Left(x), mid)?;
                    x += width + 14.0;
                }
                Ok(())
            }
            Content::Timer | Content::SideTimer => {
                let left = clock(m.timer_left(now).ceil());
                self.text(&[span(&left, 14.0, 600, TEXT)], At::Middle(w / 2.0), mid)
            }
            Content::Play => {
                self.cover(song.and_then(|s| s.art.as_deref()), 36.0)?;
                self.fitted(&[span(title, 14.0, 600, TEXT)], 46.0, mid, 134.0)
            }
            Content::Full => self.full(m, now, ptr),
            Content::Volume => {
                let volume = m.levels.volume.unwrap_or(0);
                self.icon(SPEAKER, 12.0, 9.0, 18.0, TEXT, true)?;
                self.icon(SPEAKER, 12.0, 9.0, 18.0, TEXT, false)?;
                if volume > 0 {
                    self.icon(WAVES, 12.0, 9.0, 18.0, TEXT, false)?;
                }
                self.bar(VOLUME.l as f32, 16.0, VOLUME.w as f32, volume as f32 / 100.0, TEXT)?;
                let v = volume.to_string();
                self.text(&[span(&v, 14.0, 600, TEXT)], At::Right(232.0), mid)
            }
            Content::Mic => {
                let muted = m.levels.mic_muted == Some(true);
                let label = match m.levels.mic_muted {
                    Some(true) => "Mic muted",
                    Some(false) => "Mic live",
                    None => "No mic",
                };
                let label = [span(label, 14.0, 600, TEXT)];
                let x = (w - self.measure(&label)? - 26.0) / 2.0;
                let tint = if muted { RED } else { TEXT };
                self.icon(MIC, x, 9.0, 18.0, tint, false)?;
                if muted {
                    self.icon(SLASH, x, 9.0, 18.0, tint, false)?;
                }
                self.text(&label, At::Left(x + 26.0), mid)
            }
            Content::File => {
                let (a, b) = if m.dropped {
                    ("brief.pdf kept", "Drag it out when you need it")
                } else {
                    ("Drop to keep here", "brief.pdf")
                };
                self.text(&[span(a, 14.0, 600, TEXT)], At::Middle(w / 2.0), 27.0)?;
                self.text(&[span(b, 13.0, 500, MUTED)], At::Middle(w / 2.0), 46.0)
            }
            Content::Output => {
                let tint = if m.levels.can_switch { TEXT } else { MUTED };
                self.icon(
                    if m.levels.headphones { PHONES } else { BOX },
                    9.0,
                    9.0,
                    18.0,
                    tint,
                    false,
                )
            }
            Content::BubbleClock => {
                self.text(&[span(&m.date, 13.0, 500, MUTED)], At::Left(16.0), mid)?;
                self.text(&[span(&m.time, 16.0, 600, TEXT)], At::Right(w - 16.0), mid)
            }
            Content::BubbleLoad => {
                fn pair<'a>(k: &'a str, v: &'a str) -> [Span<'a>; 2] {
                    [span(k, 13.0, 500, MUTED), span(v, 14.0, 600, TEXT)]
                }
                self.text(&pair("CPU ", &percent(m.load.cpu)), At::Left(16.0), mid)?;
                self.text(&pair("GPU ", &percent(m.load.gpu)), At::Right(w - 16.0), mid)
            }
        }
    }

    fn full(&self, m: &Model, now: f64, ptr: &Pointer) -> Result<()> {
        let song = m.song.as_ref();
        self.cover(song.and_then(|s| s.art.as_deref()), 112.0)?;
        let title = song.map_or("Nothing playing", |s| &s.title);
        let artist = song.map_or("Play something to see it here", |s| &s.artist);
        self.fitted(&[span(title, 17.0, 600, TEXT)], 132.0, 23.0, 192.0)?;
        self.fitted(&[span(artist, 13.0, 500, MUTED)], 132.0, 43.0, 192.0)?;
        let tint = if song.is_some() { TEXT } else { TRACK };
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
                unsafe { self.dc.FillEllipse(&circle, &self.brush(HOVER)?) };
            }
            let size = size * shrink;
            self.icon(d, cx - size / 2.0, cy - size / 2.0, size, tint, true)?;
        }
        let Some(song) = song.filter(|s| s.length > 0.0) else { return Ok(()) };
        let (at, bar) = (song.position(now), seek_bar(song.length));
        self.text(&[span(&clock(at), 13.0, 500, MUTED)], At::Left(132.0), 88.0)?;
        let done = (at / song.length) as f32;
        self.bar(bar.l as f32, 86.0, bar.w as f32, done, song.accent())?;
        self.text(&[span(&clock(song.length), 13.0, 500, MUTED)], At::Right(454.0), 88.0)
    }

    fn brush(&self, rgb: u32) -> Result<ID2D1SolidColorBrush> {
        unsafe { self.dc.CreateSolidColorBrush(&color(rgb), None) }
    }

    /// A 4 px progress bar.
    fn bar(&self, x: f32, y: f32, w: f32, done: f32, rgb: u32) -> Result<()> {
        for (w, rgb) in [(w, TRACK), (w * done, rgb)] {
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

    fn measure(&self, spans: &[Span]) -> Result<f32> {
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { self.layout(spans)?.GetMetrics(&mut m)? };
        Ok(m.widthIncludingTrailingWhitespace)
    }

    fn text(&self, spans: &[Span], at: At, middle: f32) -> Result<()> {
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
            self.dc.DrawTextLayout(origin, &l, &self.brush(TEXT)?, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
        Ok(())
    }

    /// Left-aligned text that ends in "…" when it is wider than `room`.
    fn fitted(&self, spans: &[Span], x: f32, middle: f32, room: f32) -> Result<()> {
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
            self.dc.DrawTextLayout(origin, &l, &self.brush(TEXT)?, D2D1_DRAW_TEXT_OPTIONS_CLIP);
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
    fn icon(&self, d: &str, x: f32, y: f32, size: f32, rgb: u32, fill: bool) -> Result<()> {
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

    /// Album art at the left end, or a plain tile without any.
    fn cover(&self, art: Option<&Art>, size: f32) -> Result<()> {
        let to = D2D_RECT_F { left: 0.0, top: 0.0, right: size, bottom: size };
        let Some(art) = art else {
            unsafe { self.dc.FillRectangle(&to, &self.brush(HOVER)?) };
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

fn percent(v: Option<u32>) -> String {
    v.map_or("–".into(), |v| v.to_string())
}
