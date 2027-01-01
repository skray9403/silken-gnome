//! Drawing. Icons and text are drawn in software into small surfaces; the Windows
//! compositor moves, scales and blurs them on the GPU. Loading the graphics driver
//! ourselves would cost about 28 MB.
use crate::window::Surface;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::UI::{Color, Composition::{Desktop::DesktopWindowTarget, *}};
use windows::Win32::Foundation::{HMODULE, POINT};
use windows::Win32::Graphics::{Direct2D::{Common::*, *}, Direct3D::*, Direct3D11::*, DirectWrite::*, Dxgi::{Common::*, IDXGIDevice, IDXGIDevice3}};
use windows::Win32::System::WinRT::Composition::*;
use windows::core::*;
use windows_numerics::{Matrix3x2, Vector2};

pub type Rgba = [f32; 4];
fn color(c: Rgba) -> D2D1_COLOR_F { D2D1_COLOR_F { r: c[0], g: c[1], b: c[2], a: c[3] } }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Font { Text, Bold, /** Large text: titles and big numbers. */ Title, /** A very large clock. */ Thin, Icon, /** Every letter equally wide. */ Code }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align { Left, Center, Right }

pub struct Scene { pub root: ContainerVisual, _target: DesktopWindowTarget }

pub struct Gfx {
    pub comp: Compositor,
    device: CompositionGraphicsDevice,
    d2d: ID2D1Device,
    d3d: ID3D11DeviceContext,
    write: IDWriteFactory,
    formats: RefCell<HashMap<(Font, u32), IDWriteTextFormat>>,
    fluent_icons: bool,
    /// How many pictures were drawn so far.
    drawn: Cell<u32>,
}

/// A position that is counted as Windows does, in bytes.
fn byte_of(s: &str, units: u32) -> usize { let mut n = 0; s.char_indices().find(|(_, c)| { let here = n >= units; n += c.len_utf16() as u32; here }).map_or(s.len(), |x| x.0) }

impl Gfx {
    pub fn new() -> Result<Self> {
        unsafe {
            let comp = Compositor::new()?;
            let mut d3d = None;
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut d3d), None, None)?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d3d = d3d.ok_or(Error::from_hresult(HRESULT(-1)))?;
            let d2d = factory.CreateDevice(&d3d.cast::<IDXGIDevice>()?)?;
            let device = comp.cast::<ICompositorInterop>()?.CreateGraphicsDevice(&d2d)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut fluent_icons = true;
            let mut coll = None;
            if write.GetSystemFontCollection(&mut coll, false).is_ok() {
                if let Some(coll) = coll {
                    let mut idx = 0u32;
                    let mut exists = windows::Win32::Foundation::BOOL(0);
                    if coll.FindFamilyName(w!("Segoe Fluent Icons"), &mut idx, &mut exists).is_ok() {
                        fluent_icons = exists.as_bool();
                    }
                }
            }
            Ok(Self { comp, device, d2d, d3d: d3d.GetImmediateContext()?, write, formats: Default::default(), fluent_icons, drawn: Cell::new(0) })
        }
    }

    pub fn scene(&self, s: &Surface) -> Result<Scene> {
        let target = unsafe { self.comp.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(s.hwnd(), true)? };
        let root = self.comp.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { X: 1., Y: 1. })?;
        target.SetRoot(&root)?;
        Ok(Scene { root, _target: target })
    }

    pub fn solid(&self, c: Rgba) -> Result<CompositionColorBrush> {
        let b = |v: f32| (v * 255.).round() as u8;
        self.comp.CreateColorBrushWithColor(Color { A: b(c[3]), R: b(c[0]), G: b(c[1]), B: b(c[2]) })
    }

    /// What is behind the window, blurred by Windows, with its colours put through a matrix: five rows
    /// (red, green, blue, alpha and what is added) of four columns. Windows does all of it on the GPU.
    pub fn backdrop(&self, colours: &[f32; 20]) -> Result<CompositionBrush> {
        let b = self.comp.CreateEffectFactory(&crate::effect::matrix(colours)?)?.CreateBrush()?;
        b.SetSourceParameter(h!("back"), &self.comp.CreateHostBackdropBrush()?)?;
        b.cast()
    }

    pub fn drawn(&self) -> u32 { self.drawn.get() }
    /// Gives back the memory that Direct3D keeps ready for the next picture, about 4 MB after a panel was open. What is on
    /// screen stays. Takes 1 to 4 ms, so call it when nothing has been drawn for a while.
    pub fn rest(&self) {
        unsafe {
            self.d3d.ClearState();
            self.d3d.Flush();
            if let Ok(d) = self.d3d.GetDevice().and_then(|d| d.cast::<IDXGIDevice3>()) { d.Trim() }
        }
    }

    /// Draws into a new surface and returns a brush for it. Sizes are physical pixels.
    pub fn draw(&self, w: f32, h: f32, f: impl FnOnce(&Canvas) -> Result<()>) -> Result<CompositionSurfaceBrush> {
        self.drawn.set(self.drawn.get().wrapping_add(1));
        let size = windows::Foundation::Size { Width: w.ceil().max(1.), Height: h.ceil().max(1.) };
        let surface = self.device.CreateDrawingSurface(size, DirectXPixelFormat::B8G8R8A8UIntNormalized, DirectXAlphaMode::Premultiplied)?;
        unsafe {
            let it: ICompositionDrawingSurfaceInterop = surface.cast()?;
            let mut at = POINT::default();
            let dc: ID2D1DeviceContext = it.BeginDraw(None, &mut at)?;
            dc.SetDpi(96., 96.);
            dc.SetTransform(&Matrix3x2::translation(at.x as f32, at.y as f32));
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            dc.Clear(Some(&color([0.; 4])));
            let done = f(&Canvas { dc, gfx: self });
            it.EndDraw()?;
            // Direct3D frees what was thrown away only when it flushes. Without this, the drawings of a window
            // that closes before Windows has shown them pile up without limit.
            self.d3d.Flush();
            done?;
        }
        let b = self.comp.CreateSurfaceBrushWithSurface(&surface)?;
        b.SetBitmapInterpolationMode(CompositionBitmapInterpolationMode::MagLinearMinLinearMipLinear)?;
        // The picture is up to a pixel larger than asked. Without this it would be shrunk to fit, which blurs text.
        if (size.Width, size.Height) != (w, h) {
            b.SetStretch(CompositionStretch::None)?;
            b.SetHorizontalAlignmentRatio(0.)?;
            b.SetVerticalAlignmentRatio(0.)?;
        }
        Ok(b)
    }

    /// Premultiplied BGRA pixels, `size` x `size`.
    pub fn image(&self, size: u32, pixels: &[u8]) -> Result<CompositionSurfaceBrush> {
        assert_eq!(pixels.len(), (size * size * 4) as usize);
        self.draw(size as f32, size as f32, |c| unsafe {
            let p = D2D1_BITMAP_PROPERTIES { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96., dpiY: 96. };
            let b = c.dc.cast::<ID2D1RenderTarget>()?.CreateBitmap(D2D_SIZE_U { width: size, height: size }, Some(pixels.as_ptr() as _), size * 4, &p)?;
            c.dc.cast::<ID2D1RenderTarget>()?.DrawBitmap(&b, None, 1., D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            Ok(())
        })
    }

    fn format(&self, font: Font, px: f32) -> Result<IDWriteTextFormat> {
        let key = (font, (px * 4.) as u32);
        if let Some(f) = self.formats.borrow().get(&key) { return Ok(f.clone()) }
        let family = match font { Font::Icon => if self.fluent_icons { w!("Segoe Fluent Icons") } else { w!("Segoe MDL2 Assets") }, Font::Title | Font::Thin => w!("Segoe UI Variable Display"), Font::Code => w!("Consolas"), _ => w!("Segoe UI Variable Text") };
        let weight = match font { Font::Bold | Font::Title => DWRITE_FONT_WEIGHT_SEMI_BOLD, Font::Thin => DWRITE_FONT_WEIGHT_LIGHT, _ => DWRITE_FONT_WEIGHT_NORMAL };
        unsafe {
            let f = self.write.CreateTextFormat(family, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, px, w!("en-us"))?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &self.write.CreateEllipsisTrimmingSign(&f)?)?;
            self.formats.borrow_mut().insert(key, f.clone());
            Ok(f)
        }
    }
    fn layout(&self, s: &str, font: Font, px: f32, w: f32, h: f32) -> Result<IDWriteTextLayout> {
        let t: Vec<u16> = s.encode_utf16().collect();
        unsafe { self.write.CreateTextLayout(&t, &self.format(font, px)?, w, h) }
    }
    /// How far along the text a position, in bytes, is.
    pub fn text_at(&self, s: &str, font: Font, px: f32, byte: usize) -> f32 {
        let n = s[..byte].encode_utf16().count() as u32;
        let (mut x, mut y, mut m) = (0., 0., DWRITE_HIT_TEST_METRICS::default());
        match self.layout(s, font, px, 100_000., 100.) { Ok(l) if unsafe { l.HitTestTextPosition(n, false, &mut x, &mut y, &mut m) }.is_ok() => x, _ => 0. }
    }
    /// The position, in bytes, nearest to a point along the text.
    pub fn text_hit(&self, s: &str, font: Font, px: f32, x: f32) -> usize {
        let (mut after, mut inside, mut m) = (Default::default(), Default::default(), DWRITE_HIT_TEST_METRICS::default());
        let Ok(l) = self.layout(s, font, px, 100_000., 100.) else { return 0 };
        if unsafe { l.HitTestPoint(x, 50., &mut after, &mut inside, &mut m) }.is_err() { return 0 }
        byte_of(s, m.textPosition + if after.as_bool() { m.length } else { 0 })
    }
    /// A paragraph as wide as this, from its top.
    fn lines(&self, s: &str, font: Font, px: f32, w: f32) -> Result<IDWriteTextLayout> {
        let l = self.layout(s, font, px, w.max(1.), 100_000.)?;
        unsafe { l.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?; l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?; }
        Ok(l)
    }
    /// How high a paragraph is. An empty one is as high as a line.
    pub fn para_high(&self, s: &str, font: Font, px: f32, w: f32) -> f32 {
        let mut m = DWRITE_TEXT_METRICS::default();
        match self.lines(s, font, px, w) { Ok(l) if unsafe { l.GetMetrics(&mut m) }.is_ok() => m.height.ceil(), _ => 0. }
    }
    /// Where a position in a paragraph, in bytes, is: left, top and the height of its line.
    pub fn para_at(&self, s: &str, font: Font, px: f32, w: f32, byte: usize) -> [f32; 3] {
        let n = s[..byte].encode_utf16().count() as u32;
        let (mut x, mut y, mut m) = (0., 0., DWRITE_HIT_TEST_METRICS::default());
        match self.lines(s, font, px, w) { Ok(l) if unsafe { l.HitTestTextPosition(n, false, &mut x, &mut y, &mut m) }.is_ok() => [x, m.top, m.height], _ => [0.; 3] }
    }
    /// The position in a paragraph, in bytes, nearest to a point.
    pub fn para_hit(&self, s: &str, font: Font, px: f32, w: f32, [x, y]: [f32; 2]) -> usize {
        let (mut after, mut inside, mut m) = (Default::default(), Default::default(), DWRITE_HIT_TEST_METRICS::default());
        let Ok(l) = self.lines(s, font, px, w) else { return 0 };
        if unsafe { l.HitTestPoint(x, y, &mut after, &mut inside, &mut m) }.is_err() { return 0 }
        byte_of(s, m.textPosition + if after.as_bool() { m.length } else { 0 })
    }
    /// The areas that a part of a paragraph covers.
    pub fn para_part(&self, s: &str, font: Font, px: f32, w: f32, (from, to): (usize, usize)) -> Vec<[f32; 4]> {
        let units = |b: usize| s[..b].encode_utf16().count() as u32;
        let Ok(l) = self.lines(s, font, px, w) else { return vec![] };
        let (mut all, mut n) = (vec![DWRITE_HIT_TEST_METRICS::default(); 64], 0);
        if unsafe { l.HitTestTextRange(units(from), units(to) - units(from), 0., 0., Some(&mut all), &mut n) }.is_err() { return vec![] }
        all[..(n as usize).min(64)].iter().map(|m| [m.left, m.top, m.width, m.height]).collect()
    }
    /// Draws without a window, and gives back premultiplied BGRA pixels. For looking at our own pictures in tests.
    pub fn pixels(&self, w: u32, h: u32, f: impl FnOnce(&Canvas) -> Result<()>) -> Result<Vec<u8>> {
        unsafe {
            let dc = self.d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
            let make = |options| dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &D2D1_BITMAP_PROPERTIES1 { pixelFormat: format, dpiX: 96., dpiY: 96., bitmapOptions: options, ..Default::default() });
            let (drawn, read) = (make(D2D1_BITMAP_OPTIONS_TARGET)?, make(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)?);
            dc.SetTarget(&drawn);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            dc.BeginDraw();
            dc.Clear(Some(&color([0.; 4])));
            let done = f(&Canvas { dc: dc.clone(), gfx: self });
            dc.EndDraw(None, None)?;
            done?;
            read.CopyFromBitmap(None, &drawn, None)?;
            let m = read.Map(D2D1_MAP_OPTIONS_READ)?;
            let v = (0..h).flat_map(|y| std::slice::from_raw_parts(m.bits.add((y * m.pitch) as usize), w as usize * 4).to_vec()).collect();
            read.Unmap()?;
            Ok(v)
        }
    }

    pub fn text_width(&self, s: &str, font: Font, px: f32) -> f32 {
        let mut m = DWRITE_TEXT_METRICS::default();
        match self.layout(s, font, px, 10_000., 100.) { Ok(l) if unsafe { l.GetMetrics(&mut m) }.is_ok() => m.widthIncludingTrailingWhitespace.ceil(), _ => 0. }
    }
    /// Whether a paragraph shows whole in this width and height.
    pub fn fits(&self, s: &str, font: Font, px: f32, w: f32, h: f32) -> bool {
        let mut m = DWRITE_TEXT_METRICS::default();
        // With the real height, what is cut off wouldn't be counted.
        let Ok(l) = self.layout(s, font, px, w, 100_000.) else { return false };
        unsafe {
            if l.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP).is_err() || l.GetMetrics(&mut m).is_err() || m.height > h || m.width > w { return false }
            let (mut lines, mut n) = (vec![DWRITE_LINE_METRICS::default(); m.lineCount as usize], 0);
            l.GetLineMetrics(Some(&mut lines), &mut n).is_ok() && lines.iter().all(|l| !l.isTrimmed.as_bool())
        }
    }
}

/// The outline of a drawing.
pub struct Path(ID2D1PathGeometry);

pub struct Canvas<'a> { dc: ID2D1DeviceContext, gfx: &'a Gfx }

impl Canvas<'_> {
    /// Draws something else with its corner at a point.
    pub fn at(&self, [x, y]: [f32; 2], f: impl FnOnce(&Self) -> Result<()>) -> Result<()> {
        unsafe {
            let mut old = Matrix3x2::default();
            self.dc.GetTransform(&mut old);
            self.dc.SetTransform(&(Matrix3x2::translation(x, y) * old));
            let done = f(self);
            self.dc.SetTransform(&old);
            done
        }
    }
    /// Draws something else turned by so many degrees around a point, and `k` times as large.
    pub fn turned(&self, degrees: f32, k: f32, [x, y]: [f32; 2], f: impl FnOnce(&Self) -> Result<()>) -> Result<()> {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (sin, cos) = (sin * k, cos * k);
        unsafe {
            let mut old = Matrix3x2::default();
            self.dc.GetTransform(&mut old);
            self.dc.SetTransform(&(Matrix3x2 { M11: cos, M12: sin, M21: -sin, M22: cos, M31: x - x * cos + y * sin, M32: y - x * sin - y * cos } * old));
            let done = f(self);
            self.dc.SetTransform(&old);
            done
        }
    }
    /// Draws something else wider and higher by these factors, seen from a point.
    pub fn stretched(&self, [sx, sy]: [f32; 2], [x, y]: [f32; 2], f: impl FnOnce(&Self) -> Result<()>) -> Result<()> {
        unsafe {
            let mut old = Matrix3x2::default();
            self.dc.GetTransform(&mut old);
            self.dc.SetTransform(&(Matrix3x2 { M11: sx, M12: 0., M21: 0., M22: sy, M31: x - x * sx, M32: y - y * sy } * old));
            let done = f(self);
            self.dc.SetTransform(&old);
            done
        }
    }
    /// An outline, written as [`shell_core::path::read`] understands it.
    pub fn path(&self, s: &str) -> Result<Path> {
        use shell_core::path::Step;
        let v = |p: [f32; 2]| Vector2 { X: p[0], Y: p[1] };
        unsafe {
            let path = self.dc.GetFactory()?.CreatePathGeometry()?;
            let sink = path.Open()?;
            let mut open = false;
            for step in shell_core::path::read(s) {
                match step {
                    Step::Move(p) => { if open { sink.EndFigure(D2D1_FIGURE_END_OPEN) } sink.BeginFigure(v(p), D2D1_FIGURE_BEGIN_FILLED); open = true }
                    Step::Close => if std::mem::take(&mut open) { sink.EndFigure(D2D1_FIGURE_END_CLOSED) },
                    Step::Line(p) if open => sink.AddLine(v(p)),
                    Step::Curve([a, b, c]) if open => sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v(a), point2: v(b), point3: v(c) }),
                    _ => {}
                }
            }
            if open { sink.EndFigure(D2D1_FIGURE_END_OPEN) }
            sink.Close()?;
            Ok(Path(path))
        }
    }
    pub fn fill_path(&self, p: &Path, c: Rgba) -> Result<()> { unsafe { self.dc.FillGeometry(&p.0, &self.brush(c)?, None) } Ok(()) }
    /// Filled from the first colour at the height `from` to the last at `to`.
    pub fn fade_path(&self, p: &Path, (from, to): (f32, f32), colours: &[Rgba]) -> Result<()> {
        let last = (colours.len().max(2) - 1) as f32;
        let stops: Vec<_> = colours.iter().enumerate().map(|(i, c)| D2D1_GRADIENT_STOP { position: i as f32 / last, color: color(*c) }).collect();
        unsafe {
            let target: ID2D1RenderTarget = self.dc.cast()?;
            let stops = target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            let b = target.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: 0., Y: from }, endPoint: Vector2 { X: 0., Y: to } }, None, &stops)?;
            self.dc.FillGeometry(&p.0, &b, None);
        }
        Ok(())
    }
    /// A line along it, with round ends and corners.
    pub fn stroke_path(&self, p: &Path, width: f32, c: Rgba) -> Result<()> {
        unsafe {
            let round = self.dc.GetFactory()?.CreateStrokeStyle(&D2D1_STROKE_STYLE_PROPERTIES { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, lineJoin: D2D1_LINE_JOIN_ROUND, ..Default::default() }, None)?;
            self.dc.DrawGeometry(&p.0, &self.brush(c)?, width, &round);
        }
        Ok(())
    }
    /// Draws only inside an outline.
    pub fn inside(&self, p: &Path, f: impl FnOnce(&Self) -> Result<()>) -> Result<()> {
        unsafe {
            let all = D2D_RECT_F { left: -1e6, top: -1e6, right: 1e6, bottom: 1e6 };
            let mut layer = D2D1_LAYER_PARAMETERS { contentBounds: all, geometricMask: std::mem::ManuallyDrop::new(Some(p.0.cast()?)), maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, maskTransform: Matrix3x2::identity(), opacity: 1., ..Default::default() };
            self.dc.cast::<ID2D1RenderTarget>()?.PushLayer(&layer, None);
            // It isn't let go by itself.
            std::mem::ManuallyDrop::drop(&mut layer.geometricMask);
            let done = f(self);
            self.dc.PopLayer();
            done
        }
    }
    fn brush(&self, c: Rgba) -> Result<ID2D1SolidColorBrush> { unsafe { self.dc.cast::<ID2D1RenderTarget>()?.CreateSolidColorBrush(&color(c), None) } }
    fn shape([x, y, w, h]: [f32; 4], r: f32) -> D2D1_ROUNDED_RECT { D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, radiusX: r, radiusY: r } }
    pub fn fill(&self, area: [f32; 4], radius: f32, c: Rgba) -> Result<()> {
        unsafe { self.dc.FillRoundedRectangle(&Self::shape(area, radius), &self.brush(c)?) }
        Ok(())
    }
    pub fn stroke(&self, area: [f32; 4], radius: f32, width: f32, c: Rgba) -> Result<()> {
        unsafe { self.dc.DrawRoundedRectangle(&Self::shape(area, radius), &self.brush(c)?, width, None) }
        Ok(())
    }
    /// A round line `width` wide just inside an area, from the top as far around as `part` says.
    pub fn ring(&self, [x, y, w, h]: [f32; 4], width: f32, part: f32, c: Rgba) -> Result<()> {
        let (r, mid) = (w.min(h) / 2. - width / 2., [x + w / 2., y + h / 2.]);
        if part >= 0.999 { return self.stroke([mid[0] - r, mid[1] - r, 2. * r, 2. * r], r, width, c) }
        let to = part.max(0.) * std::f32::consts::TAU;
        unsafe {
            let f = self.dc.GetFactory()?;
            let path = f.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(Vector2 { X: mid[0], Y: mid[1] - r }, D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT { point: Vector2 { X: mid[0] + r * to.sin(), Y: mid[1] - r * to.cos() }, size: D2D_SIZE_F { width: r, height: r }, rotationAngle: 0., sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE, arcSize: if part > 0.5 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL } });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            let ends = f.CreateStrokeStyle(&D2D1_STROKE_STYLE_PROPERTIES { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, ..Default::default() }, None)?;
            self.dc.DrawGeometry(&path, &self.brush(c)?, width, &ends);
        }
        Ok(())
    }
    /// The middle of a picture of any shape, resized to fill an area, with round corners. The pixels are premultiplied BGRA.
    pub fn picture(&self, pixels: &[u8], from: (u32, u32), area: [f32; 4], radius: f32) -> Result<()> { self.part(pixels, from, area, area, radius) }
    /// The same, but only `area` of it is shown.
    pub fn part(&self, pixels: &[u8], from: (u32, u32), [x, y, w, h]: [f32; 4], area: [f32; 4], radius: f32) -> Result<()> {
        let to = [w, h].map(|n| n.round().max(1.) as u32);
        let to = (to[0], to[1]);
        let own;
        let pixels = if to == from { pixels } else { own = shell_core::pixels::resize(pixels, from, shell_core::pixels::middle(from, (w, h)), to); &own };
        self.shaped(pixels, to, [x, y], area, radius)
    }
    /// A picture in its own size, `w` x `h` pixels, with round corners.
    pub fn photo(&self, pixels: &[u8], (w, h): (u32, u32), [x, y]: [f32; 2], radius: f32) -> Result<()> { self.shaped(pixels, (w, h), [x, y], [x, y, w as f32, h as f32], radius) }
    fn shaped(&self, pixels: &[u8], (w, h): (u32, u32), [x, y]: [f32; 2], area: [f32; 4], radius: f32) -> Result<()> {
        unsafe {
            let target: ID2D1RenderTarget = self.dc.cast()?;
            let p = D2D1_BITMAP_PROPERTIES { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96., dpiY: 96. };
            let b = target.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(pixels.as_ptr() as _), w * 4, &p)?;
            let brush = target.CreateBitmapBrush(&b, None, None)?;
            brush.SetTransform(&Matrix3x2::translation(x, y));
            self.dc.FillRoundedRectangle(&Self::shape(area, radius), &brush);
        }
        Ok(())
    }
    /// Draws only inside an area.
    pub fn within(&self, [x, y, w, h]: [f32; 4], f: impl FnOnce(&Self) -> Result<()>) -> Result<()> {
        unsafe {
            self.dc.PushAxisAlignedClip(&D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, D2D1_ANTIALIAS_MODE_ALIASED);
            let done = f(self);
            self.dc.PopAxisAlignedClip();
            done
        }
    }
    /// A line through the points, with round ends.
    pub fn line(&self, points: &[[f32; 2]], width: f32, c: Rgba) -> Result<()> {
        let b = self.brush(c)?;
        for p in points.windows(2) {
            let v = |p: [f32; 2]| Vector2 { X: p[0], Y: p[1] };
            unsafe { self.dc.DrawLine(v(p[0]), v(p[1]), &b, width, None) }
        }
        for [x, y] in points { self.fill([x - width / 2., y - width / 2., width, width], width / 2., c)? }
        Ok(())
    }
    pub fn text(&self, s: &str, font: Font, px: f32, [x, y, w, h]: [f32; 4], align: Align, c: Rgba) -> Result<()> {
        let l = self.gfx.layout(s, font, px, w, h)?;
        unsafe {
            l.SetTextAlignment(match align { Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING, Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER, Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING })?;
            self.dc.DrawTextLayout(Vector2 { X: x, Y: y }, &l, &self.brush(c)?, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        Ok(())
    }
    /// Text that goes on in the next line, from the top of the area. What doesn't fit ends in dots.
    pub fn paragraph(&self, s: &str, font: Font, px: f32, [x, y, w, h]: [f32; 4], c: Rgba) -> Result<()> {
        let l = self.gfx.layout(s, font, px, w, h)?;
        unsafe {
            l.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            self.dc.DrawTextLayout(Vector2 { X: x, Y: y }, &l, &self.brush(c)?, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Part of the test below, as graphics need the UI thread.
    fn a_paragraph_knows_where_its_letters_are(g: &Gfx) {
        let s = "Größe 👍 one two three four five six seven eight";
        let one = g.para_high("", Font::Text, 13., 120.);
        assert!(one > 13. && g.para_high("a", Font::Text, 13., 120.) == one && g.para_high(s, Font::Text, 13., 120.) >= 2. * one);
        for (at, _) in s.char_indices().filter(|c| c.1.is_ascii_alphabetic()) {
            let [x, y, h] = g.para_at(s, Font::Text, 13., 120., at);
            assert_eq!(g.para_hit(s, Font::Text, 13., 120., [x + 0.5, y + h / 2.]), at);
        }
        let all = g.para_part(s, Font::Text, 13., 120., (0, s.len()));
        assert!(all.len() >= 2 && all[1][1] > all[0][1]);
    }
    /// Prints how long drawing takes, one after another and as the first after a rest. Shows nothing:
    /// cargo test --profile fast -p platform live_speed -- --ignored --nocapture
    #[test]
    #[ignore = "for measuring"]
    fn live_speed() {
        let _session = crate::window::start().unwrap().expect("another copy is running: set SHELL_COPY");
        let g = Gfx::new().unwrap();
        let panel = || {
            let t = std::time::Instant::now();
            let all: Vec<_> = (0..12).map(|n| g.draw(360., 60., |c| {
                c.fill([4., 4., 352., 52.], 12., [0.2, 0.3, 0.5, 0.8])?;
                c.text(&format!("Line {n} of a panel"), Font::Bold, 14., [16., 8., 300., 20.], Align::Left, [1.; 4])?;
                c.text("Something smaller below it", Font::Text, 12., [16., 30., 300., 20.], Align::Left, [1.; 4])
            }).unwrap()).collect();
            (t.elapsed().as_secs_f64() * 1000., all).0
        };
        let first = panel();
        let mid = |f: &dyn Fn()| { let mut v: Vec<f64> = (0..150).map(|_| { f(); std::thread::sleep(std::time::Duration::from_millis(4)); panel() }).collect(); v.sort_by(f64::total_cmp); format!("middle {:.2} ms, 95% under {:.2}, longest {:.2}", v[75], v[142], v[149]) };
        println!("the very first {first:.2} ms\none after another: {}\nafter a rest: {}", mid(&|| {}), mid(&|| g.rest()));
    }
    /// Glass falls back to a plain tint when this fails, so nobody would notice at once.
    #[test]
    fn windows_accepts_our_glass() {
        let Some(_session) = crate::window::start().unwrap() else { println!("skipped: another copy is running"); return };
        let g = Gfx::new().unwrap();
        a_paragraph_knows_where_its_letters_are(&g);
        let mut same = [0.; 20];
        for i in 0..4 { same[i * 5] = 1. }
        g.backdrop(&same).expect("a matrix over the blurred backdrop");
        g.backdrop(&same).expect("a second one");
        // Drawing goes on after a rest, and is counted.
        let draw = || g.draw(40., 20., |c| c.text("a", Font::Text, 13., [0., 0., 40., 20.], Align::Left, [1.; 4])).map(|_| ());
        for n in 1..=3 { draw().expect("a picture"); g.rest(); assert_eq!(g.drawn(), n) }
    }
}
