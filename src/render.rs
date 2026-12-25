//! The DirectComposition side: rounded shapes whose edges, contents and
//! fades are all animated by the Windows compositor.

use windows::Win32::Foundation::{HMODULE, HWND, POINT};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::core::{Interface, Result};
use windows_numerics::Matrix3x2;

use crate::draw::{Canvas, Fonts, Pointer, color};
use crate::layout::{Content, Rect, SHAPES};
use crate::model::Model;
use crate::motion::{EASE, MOVE, Segment, Track, bar_cycle};
use crate::pieces::{Piece, Step};
use crate::settings::{Motion, Theme};

const FADE_IN: f64 = 0.16;
const QUIET: f64 = 0.55;
/// Playing bars: left edge, height, and how far into the cycle each one starts.
const BARS: [(f64, f64, f64); 3] = [(190.0, 8.0, 0.1), (194.0, 14.0, 0.5), (198.0, 10.0, 0.3)];

struct Layer {
    content: Content,
    visual: IDCompositionVisual2,
    surface: IDCompositionSurface,
    fade: Track,
    bars: Vec<IDCompositionVisual2>,
    /// Accent and movement the bars were last built for.
    bars_for: Option<(u32, bool)>,
}

struct Shape {
    target: Rect,
    /// The outline and what is inside it.
    parts: [IDCompositionVisual2; 2],
    /// Shapes with nothing in them can't be seen.
    seen: Track,
    edge: IDCompositionRectangleClip,
    body: IDCompositionRectangleClip,
    holder: IDCompositionVisual2,
    /// Left, top, right, bottom, radius, in screen pixels.
    sides: [Track; 5],
    dim: Track,
    layer: Option<Layer>,
    leaving: Option<Layer>,
}

pub struct Renderer {
    device: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    root: IDCompositionVisual2,
    /// The shape in front of all others.
    front: usize,
    shapes: Vec<Shape>,
    scale: f64,
    edge: IDCompositionSurface,
    body: IDCompositionSurface,
    /// The theme `edge` and `body` were last filled for.
    theme: Theme,
    /// False when Windows itself is set to show no animations.
    animate: bool,
}

/// The window to draw in, in screen pixels.
#[derive(Clone, Copy)]
pub struct Stage {
    pub width: f64,
    pub height: f64,
    /// Where the notch's own coordinates start.
    pub left: f64,
    /// Darken everything behind.
    pub dark: bool,
}

/// How dark the desktop gets while arranging.
const DARK: f32 = 0.6;

/// What to show, and the pointer state that affects how it is drawn.
pub struct Scene<'a> {
    pub rects: [Rect; SHAPES],
    pub contents: [Option<Content>; SHAPES],
    pub model: &'a Model,
    pub pointer: Pointer,
    /// Only a second has passed, so only redraw what counts time.
    pub tick: bool,
    /// Sliding out of sight, so don't fade the shapes out first.
    pub hiding: bool,
    /// The shape being dragged, which keeps up with the pointer.
    pub held: Option<usize>,
}

impl Renderer {
    /// `rest` is where the shapes start out.
    pub fn new(
        hwnd: HWND,
        scale: f64,
        animate: bool,
        driver: D3D_DRIVER_TYPE,
        rest: [Rect; SHAPES],
        theme: Theme,
        stage: Stage,
    ) -> Result<Self> {
        unsafe {
            let mut d3d = None;
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT
                    | D3D11_CREATE_DEVICE_SINGLETHREADED
                    | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
                None,
                D3D11_SDK_VERSION,
                Some(&mut d3d),
                None,
                None,
            )?;
            let dxgi: IDXGIDevice = d3d.expect("device is set on success").cast()?;
            let d2d = D2D1CreateDevice(&dxgi, None)?;
            let device: IDCompositionDesktopDevice = DCompositionCreateDevice2(&d2d)?;
            let target = device.CreateTargetForHwnd(hwnd, true)?;
            let (all, root) = (device.CreateVisual()?, device.CreateVisual()?);
            target.SetRoot(&all)?;
            if stage.dark {
                let dark = device.CreateVisual()?;
                dark.SetContent(&fill(&device, D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: DARK })?)?;
                dark.SetTransform2(&Matrix3x2 {
                    m11: (stage.width / 8.0) as f32,
                    m12: 0.0,
                    m21: 0.0,
                    m22: (stage.height / 8.0) as f32,
                    m31: 0.0,
                    m32: 0.0,
                })?;
                dark.SetBitmapInterpolationMode(
                    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                )?;
                all.AddVisual(&dark, false, None)?;
            }
            root.SetOffsetX2(stage.left as f32)?;
            all.AddVisual(&root, false, None)?;
            let (edge, body) = (surface(&device, 8, 8)?, surface(&device, 8, 8)?);
            paint_theme(&edge, &body, theme)?;
            // The main shape is in front, so add the others first.
            let mut made = Vec::new();
            for r in rest.iter().rev() {
                made.push(Shape::new(&device, &root, *r, scale, &edge, &body, stage)?);
            }
            made.reverse();
            device.Commit()?;
            Ok(Self {
                device,
                _target: target,
                root,
                front: 0,
                shapes: made,
                scale,
                edge,
                body,
                theme,
                animate,
            })
        }
    }

    /// Move to a scene and redraw what it shows.
    pub fn show(&mut self, scene: &Scene, fonts: &Fonts, now: f64) -> Result<()> {
        let settings = &scene.model.settings;
        let motion = if self.animate { settings.motion } else { Motion::Off };
        let time = |t: f64| if motion == Motion::Off { 0.0 } else { t };
        let (glide, fade_out) =
            if motion == Motion::Fast { (0.2, 0.03) } else { (time(0.4), time(0.08)) };
        if self.theme != settings.theme {
            self.theme = settings.theme;
            paint_theme(&self.edge, &self.body, self.theme)?;
        }
        if let Some(i) = scene.held {
            self.bring_forward(i)?;
        }
        let (d, scale) = (&self.device, self.scale);
        for (i, s) in self.shapes.iter_mut().enumerate() {
            if s.target != scene.rects[i] {
                s.target = scene.rects[i];
                for (side, to) in s.sides.iter_mut().zip(edges(s.target, scale)) {
                    let glide = if scene.held == Some(i) { 0.0 } else { glide };
                    side.retarget(to, now, 0.0, glide, MOVE);
                }
                s.place(d, scale)?;
            }
            let seen = if scene.contents[i].is_some() { 1.0 } else { 0.0 };
            if s.seen.to != seen && !scene.hiding {
                s.seen.retarget(seen, now, 0.0, fade_out, EASE);
                for part in &s.parts {
                    fade(d, part, &s.seen)?;
                }
            }
            let dim = if scene.model.quiet { QUIET } else { 1.0 };
            if s.dim.to != dim {
                let dur = if scene.model.quiet { 1.2 } else { FADE_IN };
                s.dim.retarget(dim, now, 0.0, time(dur), EASE);
                fade(d, &s.holder, &s.dim)?;
            }
            let had = s.layer.as_ref().map(|l| l.content);
            if had != scene.contents[i] {
                s.swap(d, scene.contents[i], scale, now, fade_out, time(FADE_IN))?;
            }
            if let Some(l) = &mut s.layer
                && (had != Some(l.content) || !scene.tick || counts(l.content))
            {
                l.paint(d, scene, fonts, scale, now)?;
            }
            if let Some(l) = &mut s.layer
                && matches!(l.content, Content::Pill(Piece::Music, _))
            {
                // Also while dimmed. Bars that stand still look like a frozen app.
                let moving = motion != Motion::Off && scene.model.playing();
                l.set_bars(d, scene.model.accent(), scale, moving)?;
            }
        }
        unsafe { self.device.Commit() }
    }

    fn bring_forward(&mut self, i: usize) -> Result<()> {
        if self.front == i {
            return Ok(());
        }
        self.front = i;
        for part in &self.shapes[i].parts {
            unsafe {
                self.root.RemoveVisual(part)?;
                self.root.AddVisual(part, false, None)?;
            }
        }
        Ok(())
    }

    /// Move one shape right away and leave everything else as it is.
    pub fn slide(&mut self, i: usize, to: Rect) -> Result<()> {
        let s = &mut self.shapes[i];
        s.target = to;
        s.sides = edges(to, self.scale).map(Track::fixed);
        s.place(&self.device, self.scale)?;
        unsafe { self.device.Commit() }
    }

    /// Free what has finished fading out.
    pub fn settle(&mut self) -> Result<()> {
        for s in &mut self.shapes {
            if let Some(l) = s.leaving.take() {
                unsafe { s.holder.RemoveVisual(&l.visual)? };
            }
        }
        unsafe { self.device.Commit() }
    }
}

fn counts(c: Content) -> bool {
    use Content::{Piece as Open, Pill};
    matches!(c, Open(Piece::Music, Step::Large) | Open(Piece::Timer, _) | Pill(Piece::Timer, _))
}

fn edges(r: Rect, k: f64) -> [f64; 5] {
    [r.l * k, r.t * k, (r.l + r.w) * k, (r.t + r.h) * k, r.r * k]
}

fn animation(d: &IDCompositionDesktopDevice, segs: &[Segment]) -> Result<IDCompositionAnimation> {
    unsafe {
        let a = d.CreateAnimation()?;
        for s in segs {
            let c = s.c.map(|c| c as f32);
            a.AddCubic(s.begin, c[0], c[1], c[2], c[3])?;
        }
        Ok(a)
    }
}

fn track(d: &IDCompositionDesktopDevice, t: &Track) -> Result<IDCompositionAnimation> {
    let a = animation(d, &t.segments())?;
    unsafe { a.End(t.end(), t.to as f32)? };
    Ok(a)
}

fn fade(d: &IDCompositionDesktopDevice, v: &IDCompositionVisual2, t: &Track) -> Result<()> {
    let v: IDCompositionVisual3 = v.cast()?;
    unsafe { if t.is_still() { v.SetOpacity2(t.to as f32) } else { v.SetOpacity(&track(d, t)?) } }
}

fn surface(d: &IDCompositionDesktopDevice, w: u32, h: u32) -> Result<IDCompositionSurface> {
    unsafe { d.CreateSurface(w, h, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED) }
}

// `AddVisual(v, false, None)` puts `v` in front of its siblings. `true` puts it behind them.

/// A small one-colour surface, stretched to cover the whole window.
fn fill(d: &IDCompositionDesktopDevice, c: D2D1_COLOR_F) -> Result<IDCompositionSurface> {
    let s = surface(d, 8, 8)?;
    flood(&s, c)?;
    Ok(s)
}

fn flood(s: &IDCompositionSurface, c: D2D1_COLOR_F) -> Result<()> {
    unsafe {
        let mut at = POINT::default();
        let dc: ID2D1DeviceContext = s.BeginDraw(None, &mut at)?;
        dc.Clear(Some(&c));
        s.EndDraw()
    }
}

fn paint_theme(
    edge: &IDCompositionSurface,
    body: &IDCompositionSurface,
    theme: Theme,
) -> Result<()> {
    let look = theme.palette();
    let (light, a) = look.edge;
    // Premultiplied.
    let c = light * a;
    flood(edge, D2D1_COLOR_F { r: c, g: c, b: c, a })?;
    flood(body, color(look.notch))
}

impl Shape {
    fn new(
        d: &IDCompositionDesktopDevice,
        root: &IDCompositionVisual2,
        r: Rect,
        scale: f64,
        edge_fill: &IDCompositionSurface,
        body_fill: &IDCompositionSurface,
        stage: Stage,
    ) -> Result<Self> {
        unsafe {
            let part = |colour: &IDCompositionSurface| -> Result<_> {
                let (v, inside, clip) =
                    (d.CreateVisual()?, d.CreateVisual()?, d.CreateRectangleClip()?);
                v.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
                v.SetClip(&clip)?;
                inside.SetContent(colour)?;
                inside.SetBitmapInterpolationMode(
                    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                )?;
                // Enough to cover the window with room to spare on every side.
                let (w, h) = (stage.width as f32 / 8.0, stage.height as f32 / 8.0);
                inside.SetTransform2(&Matrix3x2 {
                    m11: w * 3.0,
                    m12: 0.0,
                    m21: 0.0,
                    m22: h * 3.0,
                    m31: -w * 8.0,
                    m32: -h * 8.0,
                })?;
                v.AddVisual(&inside, false, None)?;
                root.AddVisual(&v, false, None)?;
                Ok((v, clip))
            };
            let (edge_visual, edge) = part(edge_fill)?;
            let (body_visual, body) = part(body_fill)?;
            let holder = d.CreateVisual()?;
            body_visual.AddVisual(&holder, false, None)?;
            let parts = [edge_visual, body_visual];
            let seen = Track::fixed(0.0);
            for part in &parts {
                fade(d, part, &seen)?;
            }
            let s = Self {
                target: r,
                parts,
                seen,
                edge,
                body,
                holder,
                sides: edges(r, scale).map(Track::fixed),
                dim: Track::fixed(1.0),
                layer: None,
                leaving: None,
            };
            s.place(d, scale)?;
            Ok(s)
        }
    }

    /// Send the current side positions to the compositor.
    fn place(&self, d: &IDCompositionDesktopDevice, scale: f64) -> Result<()> {
        let line = scale.round().max(1.0);
        // Sets one property to a number or an animation, whichever the track needs.
        macro_rules! set {
            ($on:expr, $t:expr, $grow:expr, $($anim:ident $fixed:ident),+) => {{
                let t = $t.offset($grow);
                if t.is_still() {
                    $($on.$fixed(t.to as f32)?;)+
                } else {
                    let a = track(d, &t)?;
                    $($on.$anim(&a)?;)+
                }
            }};
        }
        let [l, t, r, b, radius] = &self.sides;
        unsafe {
            for (clip, by) in [(&self.edge, line), (&self.body, 0.0)] {
                set!(clip, l, -by, SetLeft SetLeft2);
                set!(clip, t, -by, SetTop SetTop2);
                set!(clip, r, by, SetRight SetRight2);
                set!(clip, b, by, SetBottom SetBottom2);
                set!(clip, radius, by,
                    SetTopLeftRadiusX SetTopLeftRadiusX2, SetTopLeftRadiusY SetTopLeftRadiusY2,
                    SetTopRightRadiusX SetTopRightRadiusX2, SetTopRightRadiusY SetTopRightRadiusY2,
                    SetBottomLeftRadiusX SetBottomLeftRadiusX2,
                    SetBottomLeftRadiusY SetBottomLeftRadiusY2,
                    SetBottomRightRadiusX SetBottomRightRadiusX2,
                    SetBottomRightRadiusY SetBottomRightRadiusY2);
            }
            set!(self.holder, l, 0.0, SetOffsetX SetOffsetX2);
            set!(self.holder, t, 0.0, SetOffsetY SetOffsetY2);
        }
        Ok(())
    }

    /// Fade the old content out, then the new content in.
    fn swap(
        &mut self,
        d: &IDCompositionDesktopDevice,
        to: Option<Content>,
        scale: f64,
        now: f64,
        out: f64,
        into: f64,
    ) -> Result<()> {
        let old = self.layer.take();
        // Going back to something that is still fading out: pick it up where it is.
        let back = self.leaving.take_if(|l| Some(l.content) == to);
        if let Some(l) = self.leaving.take() {
            unsafe { self.holder.RemoveVisual(&l.visual)? };
        }
        if let Some(mut l) = old {
            l.fade.retarget(0.0, now, 0.0, out, EASE);
            fade(d, &l.visual, &l.fade)?;
            self.leaving = Some(l);
        }
        if let Some(content) = to {
            let mut l = match back {
                Some(l) => l,
                None => {
                    let l = Layer::new(d, content, scale)?;
                    unsafe { self.holder.AddVisual(&l.visual, false, None)? };
                    l
                }
            };
            l.fade.retarget(1.0, now, out, into, EASE);
            fade(d, &l.visual, &l.fade)?;
            self.layer = Some(l);
        }
        Ok(())
    }
}

impl Layer {
    fn new(d: &IDCompositionDesktopDevice, content: Content, scale: f64) -> Result<Self> {
        let (w, h) = content.size();
        let surface = surface(d, (w * scale).ceil() as u32, (h * scale).ceil() as u32)?;
        unsafe {
            let visual = d.CreateVisual()?;
            visual.SetContent(&surface)?;
            Ok(Self {
                content,
                visual,
                surface,
                fade: Track::fixed(0.0),
                bars: Vec::new(),
                bars_for: None,
            })
        }
    }

    fn paint(
        &mut self,
        _d: &IDCompositionDesktopDevice,
        scene: &Scene,
        fonts: &Fonts,
        scale: f64,
        now: f64,
    ) -> Result<()> {
        unsafe {
            let mut at = POINT::default();
            let dc: ID2D1DeviceContext = self.surface.BeginDraw(None, &mut at)?;
            dc.SetDpi(96.0, 96.0);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            dc.Clear(None);
            let k = scale as f32;
            let base = Matrix3x2 {
                m11: k,
                m12: 0.0,
                m21: 0.0,
                m22: k,
                m31: at.x as f32,
                m32: at.y as f32,
            };
            let look = scene.model.settings.theme.palette();
            let drawn = Canvas { dc: &dc, fonts, base, look }.draw(
                self.content,
                scene.model,
                now,
                &scene.pointer,
            );
            self.surface.EndDraw()?;
            drawn
        }
    }

    /// The three playing bars. The compositor loops them, so they cost the app nothing.
    fn set_bars(
        &mut self,
        d: &IDCompositionDesktopDevice,
        accent: u32,
        k: f64,
        moving: bool,
    ) -> Result<()> {
        // Rebuilding restarts the loop, so only do it when something changed.
        if self.bars_for == Some((accent, moving)) {
            return Ok(());
        }
        self.bars_for = Some((accent, moving));
        unsafe {
            for v in self.bars.drain(..) {
                self.visual.RemoveVisual(&v)?;
            }
            for (x, h, phase) in BARS {
                let v = d.CreateVisual()?;
                v.SetContent(&fill(d, color(accent))?)?;
                v.SetBitmapInterpolationMode(
                    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                )?;
                v.SetOffsetX2((x * k).round() as f32)?;
                v.SetOffsetY2((18.0 * k) as f32)?;
                let size = d.CreateScaleTransform()?;
                size.SetScaleX2(((2.0 * k).round() / 8.0) as f32)?;
                size.SetCenterY2(4.0)?;
                let full = h * k / 8.0;
                if moving {
                    let a = animation(d, &bar_cycle(0.35 * full, full, 0.8, phase))?;
                    a.AddRepeat(1.6, 1.6)?;
                    size.SetScaleY(&a)?;
                } else {
                    size.SetScaleY2(full as f32)?;
                }
                // The 8 px swatch grows from its middle, so lift it by half its height.
                v.SetOffsetY2((18.0 * k - 4.0) as f32)?;
                v.SetTransform(&size)?;
                self.visual.AddVisual(&v, false, None)?;
                self.bars.push(v);
            }
        }
        Ok(())
    }
}
