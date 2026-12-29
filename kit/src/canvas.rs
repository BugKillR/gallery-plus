//! Draws a window with the graphics card. All places are in units of 1/96 inch, whatever the screen's scale.

use crate::icons::{Icon, Stroke, strokes};
use crate::theme::Color;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::thread::JoinHandle;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

static GEIST: &[u8] = include_bytes!("../assets/Geist-Regular.ttf");

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self { Rect { x, y, w, h } }
    pub fn right(&self) -> f32 { self.x + self.w }
    pub fn bottom(&self) -> f32 { self.y + self.h }
    pub fn center(&self) -> (f32, f32) { (self.x + self.w / 2.0, self.y + self.h / 2.0) }
    pub fn contains(&self, x: f32, y: f32) -> bool { x >= self.x && x < self.right() && y >= self.y && y < self.bottom() }
    /// Smaller by this much on every side.
    pub fn inset(&self, by: f32) -> Rect { self.cut(by, by, by, by) }
    pub fn cut(&self, left: f32, top: f32, right: f32, bottom: f32) -> Rect { Rect::new(self.x + left, self.y + top, (self.w - left - right).max(0.0), (self.h - top - bottom).max(0.0)) }
    pub fn moved(&self, x: f32, y: f32) -> Rect { Rect::new(self.x + x, self.y + y, self.w, self.h) }
    /// A smaller one in the middle.
    pub fn middle(&self, w: f32, h: f32) -> Rect { Rect::new(self.x + (self.w - w) / 2.0, self.y + (self.h - h) / 2.0, w, h) }
    pub fn common(&self, other: &Rect) -> Rect {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        Rect::new(x, y, (self.right().min(other.right()) - x).max(0.0), (self.bottom().min(other.bottom()) - y).max(0.0))
    }
    /// The largest place in here with the shape of a picture.
    pub fn fit(&self, w: f32, h: f32) -> Rect {
        if w <= 0.0 || h <= 0.0 { return *self; }
        let scale = (self.w / w).min(self.h / h);
        self.middle(w * scale, h * scale)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Align { Left, Center, Right }

/// How words look.
#[derive(Clone, Copy, Debug)]
pub struct Font { pub size: f32, pub color: Color, pub bold: bool, pub wraps: bool, pub height: f32, pub align: Align }

pub const fn font(size: f32, color: Color) -> Font { Font { size, color, bold: false, wraps: false, height: 0.0, align: Align::Left } }

impl Font {
    pub const fn bold(self) -> Self { Font { bold: true, ..self } }
    pub const fn wraps(self) -> Self { Font { wraps: true, ..self } }
    /// The distance from one line to the next.
    pub const fn height(self, height: f32) -> Self { Font { height, ..self } }
    pub const fn center(self) -> Self { Font { align: Align::Center, ..self } }
    pub const fn right(self) -> Self { Font { align: Align::Right, ..self } }
    pub const fn color(self, color: Color) -> Self { Font { color, ..self } }
}

/// A picture in memory: blue, green, red and alpha for every point, row after row.
#[derive(Clone, Default)]
pub struct Pixels { pub w: u32, pub h: u32, pub data: Vec<u8> }

/// A picture on the graphics card.
#[derive(Clone)]
pub struct Picture { pub w: u32, pub h: u32, bitmap: ID2D1Bitmap1 }

impl Picture {
    pub fn bytes(&self) -> usize { self.w as usize * self.h as usize * 4 }
    pub fn is(&self, other: &Picture) -> bool { self.bitmap == other.bitmap }
}

/// The graphics card, which takes a moment to start. That is done beside everything else.
pub struct Graphics(ID3D11Device);

// Only handed over once, before anything is drawn.
unsafe impl Send for Graphics {}

impl Graphics {
    pub fn start() -> JoinHandle<Result<Graphics>> { std::thread::spawn(Graphics::open) }

    pub fn open() -> Result<Graphics> {
        let open = |kind| {
            let mut device = None;
            // SAFETY: the only pointer handed over is to the local above.
            unsafe { D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, None)? };
            Ok(device.expect("a device that was made"))
        };
        // Without a usable graphics card, Windows draws with the processor.
        let device: ID3D11Device = open(D3D_DRIVER_TYPE_HARDWARE).or_else(|_: windows::core::Error| open(D3D_DRIVER_TYPE_WARP))?;
        // Windows' video player uses it from threads of its own.
        // SAFETY: a plain call on a live object.
        unsafe { let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true); }
        Ok(Graphics(device))
    }
}

struct Laid { layout: IDWriteTextLayout, w: f32, h: f32, used: Cell<u64> }

pub struct Canvas {
    d3d: ID3D11Device,
    dc: ID2D1DeviceContext,
    factory: ID2D1Factory1,
    swap: Option<IDXGISwapChain1>,
    target: Option<ID2D1Bitmap1>,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle1,
    write: IDWriteFactory5,
    fonts: IDWriteFontCollection1,
    formats: RefCell<HashMap<u64, IDWriteTextFormat>>,
    laid: RefCell<HashMap<u64, Rc<Laid>>>,
    icons: RefCell<HashMap<Icon, ID2D1PathGeometry1>>,
    corners: RefCell<HashMap<[u32; 3], ID2D1PathGeometry1>>,
    moves: RefCell<Vec<Matrix3x2>>,
    /// Everything that was written on the last picture, for a screen reader. Only kept once somebody asks.
    pub said: RefCell<Option<Vec<(String, Rect)>>>,
    frame: u64,
    size: (u32, u32),
    /// How many points of the screen one unit is.
    pub scale: f32,
}

const FORMAT: D2D1_PIXEL_FORMAT = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE };

fn color(color: Color) -> D2D1_COLOR_F {
    let part = |shift: u32| ((color >> shift) & 255) as f32 / 255.0;
    D2D1_COLOR_F { r: part(16), g: part(8), b: part(0), a: part(24) }
}

// SAFETY, for this whole block: every call goes to a live object of the thread that draws, and every pointer is to a local that outlives the call.
#[allow(clippy::missing_safety_doc)]
impl Canvas {
    /// Draws into a window, or only into memory if there is none.
    pub fn new(graphics: Graphics, window: Option<HWND>, size: (u32, u32), scale: f32) -> Result<Canvas> {
        unsafe {
            let Graphics(d3d) = graphics;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dxgi: IDXGIDevice1 = d3d.cast()?;
            dxgi.SetMaximumFrameLatency(1)?;
            let dc = factory.CreateDevice(&dxgi)?.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let swap = match window {
                None => None,
                Some(window) => {
                    let about = DXGI_SWAP_CHAIN_DESC1 {
                        Width: size.0.max(1), Height: size.1.max(1), Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 2,
                        Scaling: DXGI_SCALING_NONE, SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD, AlphaMode: DXGI_ALPHA_MODE_IGNORE, ..Default::default()
                    };
                    let maker: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
                    let swap = maker.CreateSwapChainForHwnd(&d3d, window, &about, None, None)?;
                    let _ = maker.MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES);
                    let page = color(crate::theme::PAGE);
                    let _ = swap.SetBackgroundColor(&DXGI_RGBA { r: page.r, g: page.g, b: page.b, a: 1.0 });
                    Some(swap)
                }
            };
            let write: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let brush = dc.CreateSolidColorBrush(&color(crate::theme::INK), None)?;
            let round = factory.CreateStrokeStyle(&D2D1_STROKE_STYLE_PROPERTIES1 {
                startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, dashCap: D2D1_CAP_STYLE_ROUND, lineJoin: D2D1_LINE_JOIN_ROUND, miterLimit: 10.0, ..Default::default()
            }, None)?;
            let mut canvas = Canvas {
                fonts: Self::geist(&write)?, d3d, dc, factory, swap, target: None, brush, round, write, size, scale, frame: 0,
                formats: Default::default(), laid: Default::default(), icons: Default::default(), corners: Default::default(), moves: Default::default(), said: Default::default(),
            };
            canvas.aim()?;
            Ok(canvas)
        }
    }

    unsafe fn geist(write: &IDWriteFactory5) -> Result<IDWriteFontCollection1> {
        unsafe {
            let loader = write.CreateInMemoryFontFileLoader()?;
            write.RegisterFontFileLoader(&loader)?;
            let file = loader.CreateInMemoryFontFileReference(write, GEIST.as_ptr().cast(), GEIST.len() as u32, None)?;
            let set = write.CreateFontSetBuilder()?;
            set.AddFontFile(&file)?;
            write.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)
        }
    }

    /// Makes the window's surface, or the one in memory, what is drawn on.
    fn aim(&mut self) -> Result<()> {
        unsafe {
            let dpi = 96.0 * self.scale;
            let about = D2D1_BITMAP_PROPERTIES1 { pixelFormat: FORMAT, dpiX: dpi, dpiY: dpi, bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW, colorContext: Default::default() };
            let target = match &self.swap {
                Some(swap) => self.dc.CreateBitmapFromDxgiSurface(&swap.GetBuffer::<IDXGISurface>(0)?, Some(&about))?,
                None => self.dc.CreateBitmap(D2D_SIZE_U { width: self.size.0.max(1), height: self.size.1.max(1) }, None, 0, &D2D1_BITMAP_PROPERTIES1 { bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET, ..about })?,
            };
            self.dc.SetTarget(&target);
            self.dc.SetDpi(dpi, dpi);
            self.target = Some(target);
            Ok(())
        }
    }

    pub fn resize(&mut self, size: (u32, u32), scale: f32) -> Result<()> {
        if size == self.size && scale == self.scale || size.0 == 0 || size.1 == 0 { return Ok(()); }
        if scale != self.scale { self.laid.borrow_mut().clear(); }
        (self.size, self.scale) = (size, scale);
        unsafe {
            self.dc.SetTarget(None);
            self.target = None;
            if let Some(swap) = &self.swap { swap.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?; }
        }
        self.aim()
    }

    /// The width and height in units.
    pub fn area(&self) -> Rect { Rect::new(0.0, 0.0, self.size.0 as f32 / self.scale, self.size.1 as f32 / self.scale) }

    pub fn begin(&mut self, background: Color) {
        self.frame += 1;
        if let Some(said) = self.said.get_mut() { said.clear(); }
        unsafe {
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.Clear(Some(&color(background)));
        }
    }

    /// Finishes the drawing. An error means that the graphics card has to be started again.
    pub fn end(&mut self) -> Result<()> {
        unsafe { self.dc.EndDraw(None, None)?; }
        // What wasn't on screen for a while is laid out again when it comes back.
        if self.frame.is_multiple_of(240) {
            let old = self.frame.saturating_sub(240);
            self.laid.borrow_mut().retain(|_, laid| laid.used.get() > old);
        }
        Ok(())
    }

    /// Puts the drawing on screen. Waits for the screen, so that moving things move evenly.
    pub fn show(&mut self) -> Result<()> {
        match &self.swap { Some(swap) => unsafe { swap.Present(1, DXGI_PRESENT(0)).ok() }, None => Ok(()) }
    }

    /// What was just drawn. Has to be asked for before it is shown.
    pub fn copy(&self) -> Result<Pixels> {
        unsafe {
            let (w, h) = self.size;
            let about = D2D1_BITMAP_PROPERTIES1 { pixelFormat: FORMAT, dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW, colorContext: Default::default() };
            let copy = self.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &about)?;
            copy.CopyFromBitmap(None, self.target.as_ref().expect("something to draw on"), None)?;
            let mapped = copy.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut data = Vec::with_capacity((w * h * 4) as usize);
            for row in 0..h as usize { data.extend_from_slice(std::slice::from_raw_parts(mapped.bits.add(row * mapped.pitch as usize), w as usize * 4)); }
            copy.Unmap()?;
            for alpha in data.iter_mut().skip(3).step_by(4) { *alpha = 255; }
            Ok(Pixels { w, h, data })
        }
    }

    // ---- Shapes ----

    /// The closest place that falls exactly on the screen's points.
    pub fn snap(&self, at: f32) -> f32 { (at * self.scale).round() / self.scale }

    fn exact(&self, r: Rect) -> D2D_RECT_F { D2D_RECT_F { left: self.snap(r.x), top: self.snap(r.y), right: self.snap(r.right()), bottom: self.snap(r.bottom()) } }

    fn paint(&self, with: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&color(with)); }
        &self.brush
    }

    pub fn fill(&self, r: Rect, radius: f32, with: Color) {
        if r.w <= 0.0 || r.h <= 0.0 { return; }
        let rect = self.exact(r);
        unsafe {
            if radius <= 0.0 { self.dc.FillRectangle(&rect, self.paint(with)); }
            else { self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius }, self.paint(with)); }
        }
    }

    /// A line around the inside of a shape's edge.
    pub fn outline(&self, r: Rect, radius: f32, with: Color, width: f32) {
        let width = (width * self.scale).round().max(1.0) / self.scale;
        let (e, half) = (self.exact(r), width / 2.0);
        let rect = D2D_RECT_F { left: e.left + half, top: e.top + half, right: e.right - half, bottom: e.bottom - half };
        let radius = (radius - half).max(0.0);
        unsafe { self.dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius }, self.paint(with), width, None); }
    }

    /// A shape with a line around it.
    pub fn card(&self, r: Rect, radius: f32, inside: Color, line: Color) { self.fill(r, radius, inside); self.outline(r, radius, line, 1.0); }

    /// The thinnest line there is, along the top of a place.
    pub fn rule(&self, x: f32, y: f32, w: f32, with: Color) { let thin = self.thin(); self.fill(Rect::new(x, self.snap(y), w, thin), 0.0, with); }
    pub fn upright(&self, x: f32, y: f32, h: f32, with: Color) { let thin = self.thin(); self.fill(Rect::new(self.snap(x), y, thin, h), 0.0, with); }
    pub fn thin(&self) -> f32 { self.scale.round().max(1.0) / self.scale }

    fn shape(&self, build: impl FnOnce(&ID2D1GeometrySink)) -> ID2D1PathGeometry1 {
        unsafe {
            let path = self.factory.CreatePathGeometry().expect("a shape");
            let sink = path.Open().expect("a shape to draw into");
            build(&sink);
            let _ = sink.Close();
            path
        }
    }

    /// Covers the four corners of a picture, so that it looks rounded on a background of this colour.
    pub fn corners(&self, r: Rect, radius: f32, background: Color) {
        let e = self.exact(r);
        let (w, h) = (e.right - e.left, e.bottom - e.top);
        let mut known = self.corners.borrow_mut();
        let shape = known.entry([w.to_bits(), h.to_bits(), radius.to_bits()]).or_insert_with(|| self.shape(|sink| unsafe {
            // A little further out, so that nothing of the picture shines through at the edge.
            for (x, y, dx, dy) in [(0.0, 0.0, 1.0, 1.0), (w, 0.0, -1.0, 1.0), (w, h, -1.0, -1.0), (0.0, h, 1.0, -1.0)] {
                let point = |a: f32, b: f32| Vector2 { X: x + dx * a, Y: y + dy * b };
                sink.BeginFigure(point(-0.02, -0.02), D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLine(point(radius, -0.02));
                sink.AddLine(point(radius, 0.0));
                sink.AddArc(&D2D1_ARC_SEGMENT { point: point(0.0, radius), size: D2D_SIZE_F { width: radius, height: radius }, rotationAngle: 0.0,
                    sweepDirection: if dx * dy > 0.0 { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_CLOCKWISE }, arcSize: D2D1_ARC_SIZE_SMALL });
                sink.AddLine(point(-0.02, radius));
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
        })).clone();
        drop(known);
        self.moved(Matrix3x2::translation(e.left, e.top), || unsafe { self.dc.FillGeometry(&shape, self.paint(background), None) });
    }

    /// Lines as if the 24 by 24 field of the icon filled the place.
    pub fn icon(&self, icon: Icon, r: Rect, line: Color, inside: Option<Color>, width: f32) {
        let shape = self.icons.borrow_mut().entry(icon).or_insert_with(|| self.shape(|sink| unsafe {
            let mut open = false;
            let point = |(x, y): (f32, f32)| Vector2 { X: x, Y: y };
            for stroke in strokes(icon.path()) {
                match stroke {
                    Stroke::Move(x, y) => {
                        if open { sink.EndFigure(D2D1_FIGURE_END_OPEN); }
                        sink.BeginFigure(point((x, y)), D2D1_FIGURE_BEGIN_FILLED);
                        open = true;
                    }
                    Stroke::Line(x, y) => sink.AddLine(point((x, y))),
                    Stroke::Curve([a, b, c, d, x, y]) => sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: point((a, b)), point2: point((c, d)), point3: point((x, y)) }),
                    Stroke::Arc { radius, large, clockwise, to } => sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: point(to), size: D2D_SIZE_F { width: radius, height: radius }, rotationAngle: 0.0,
                        sweepDirection: if clockwise { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE },
                        arcSize: if large { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                    }),
                    Stroke::Close => { sink.EndFigure(D2D1_FIGURE_END_CLOSED); open = false; }
                }
            }
            if open { sink.EndFigure(D2D1_FIGURE_END_OPEN); }
        })).clone();
        let scale = r.w / 24.0;
        self.moved(Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: r.x, M32: r.y }, || unsafe {
            if let Some(inside) = inside { self.dc.FillGeometry(&shape, self.paint(inside), None); }
            self.dc.DrawGeometry(&shape, self.paint(line), width, &self.round);
        });
    }

    /// Photos on a wall, with a plus where the fourth would hang. Drawn on a field of 32 by 32.
    pub fn logo(&self, r: Rect) {
        let unit = r.w / 32.0;
        for (x, y, w, h, radius, with) in [
            (2.0, 2.0, 13.0, 17.0, 2.0, 0xFFFFFFFF), (2.0, 21.0, 13.0, 9.0, 2.0, 0xFF5C5C5C), (17.0, 2.0, 13.0, 13.0, 2.0, 0xFF8A8A8A),
            (17.0, 21.0, 13.0, 5.0, 1.0, crate::theme::HEART), (21.0, 17.0, 5.0, 13.0, 1.0, crate::theme::HEART),
        ] { self.fill(Rect::new(r.x + x * unit, r.y + y * unit, w * unit, h * unit), radius * unit, with); }
    }

    // ---- Moving and cutting off ----

    fn moved<T>(&self, by: Matrix3x2, draw: impl FnOnce() -> T) -> T {
        let before = self.moves.borrow().last().copied().unwrap_or(Matrix3x2::identity());
        let now = by * before;
        self.moves.borrow_mut().push(now);
        unsafe { self.dc.SetTransform(&now); }
        let result = draw();
        self.moves.borrow_mut().pop();
        unsafe { self.dc.SetTransform(&before); }
        result
    }

    /// Everything drawn meanwhile is larger or smaller, seen from a point.
    pub fn scaled<T>(&self, by: f32, from: (f32, f32), draw: impl FnOnce() -> T) -> T {
        if by == 1.0 { return draw(); }
        self.moved(Matrix3x2 { M11: by, M12: 0.0, M21: 0.0, M22: by, M31: from.0 * (1.0 - by), M32: from.1 * (1.0 - by) }, draw)
    }

    /// Everything drawn meanwhile is turned around a point.
    pub fn turned<T>(&self, degrees: f32, from: (f32, f32), draw: impl FnOnce() -> T) -> T {
        if degrees == 0.0 { return draw(); }
        self.moved(Matrix3x2::rotation_around(degrees, Vector2 { X: from.0, Y: from.1 }), draw)
    }

    /// Nothing outside this place is drawn until it is let go of again.
    pub fn clip(&self, r: Rect) { unsafe { self.dc.PushAxisAlignedClip(&self.exact(r), D2D1_ANTIALIAS_MODE_ALIASED); } }
    pub fn unclip(&self) { unsafe { self.dc.PopAxisAlignedClip(); } }

    // ---- Pictures ----

    pub fn upload(&self, pixels: &Pixels) -> Result<Picture> {
        let about = D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED, ..FORMAT }, dpiX: 96.0, dpiY: 96.0, ..Default::default() };
        assert!(pixels.data.len() >= pixels.w as usize * pixels.h as usize * 4, "a picture with all its points");
        let bitmap = unsafe { self.dc.CreateBitmap(D2D_SIZE_U { width: pixels.w, height: pixels.h }, Some(pixels.data.as_ptr().cast()), pixels.w * 4, &about)? };
        Ok(Picture { w: pixels.w, h: pixels.h, bitmap })
    }

    /// A picture that Windows' video player can draw on, and the surface it does that with.
    pub fn screen(&self, w: u32, h: u32) -> Result<(Picture, IDXGISurface)> {
        let about = D3D11_TEXTURE2D_DESC {
            Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT, BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32, ..Default::default()
        };
        unsafe {
            let mut texture = None;
            self.d3d.CreateTexture2D(&about, None, Some(&mut texture))?;
            let surface: IDXGISurface = texture.expect("a surface that was made").cast()?;
            let bitmap = self.dc.CreateBitmapFromDxgiSurface(&surface, Some(&D2D1_BITMAP_PROPERTIES1 { pixelFormat: FORMAT, dpiX: 96.0, dpiY: 96.0, ..Default::default() }))?;
            Ok((Picture { w, h, bitmap }, surface))
        }
    }

    /// Fills the place with the picture, whatever its shape, after that many quarter turns to the right.
    pub fn picture(&self, picture: &Picture, r: Rect, turn: u8, opacity: f32) { self.part(picture, r, turn, None, opacity); }

    fn part(&self, picture: &Picture, r: Rect, turn: u8, from: Option<D2D_RECT_F>, opacity: f32) {
        let source = from.unwrap_or(D2D_RECT_F { left: 0.0, top: 0.0, right: picture.w as f32, bottom: picture.h as f32 });
        let lying = if turn % 2 == 1 { r.middle(r.h, r.w) } else { r };
        let ratio = lying.w * self.scale / (source.right - source.left);
        // Point for point where it has just the right size, which is also the sharpest.
        let how = if (ratio - 1.0).abs() < 0.004 { D2D1_INTERPOLATION_MODE_LINEAR } else { D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC };
        let to = D2D_RECT_F { left: lying.x, top: lying.y, right: lying.right(), bottom: lying.bottom() };
        self.turned(turn as f32 * 90.0, r.center(), || unsafe { self.dc.DrawBitmap(&picture.bitmap, Some(&to), opacity, how, from.as_ref().map(|from| from as *const _), None); });
    }

    /// Where all of a picture goes that is this large, in points of the screen, when it may use this place.
    pub fn whole_place(&self, (w, h): (u32, u32), r: Rect) -> Rect {
        let (w, h) = (w as f32 / self.scale, h as f32 / self.scale);
        let fit = r.fit(w, h);
        // Made for this very place, so it goes exactly onto the screen's points.
        if (fit.w - w).abs() * self.scale < 1.5 && (fit.h - h).abs() * self.scale < 1.5 { Rect::new(self.snap(r.x + (r.w - w) / 2.0), self.snap(r.y + (r.h - h) / 2.0), w, h) } else { fit }
    }

    /// All of the picture, as large as the place allows.
    pub fn whole(&self, picture: &Picture, r: Rect, turn: u8, opacity: f32) {
        let size = if turn % 2 == 1 { (picture.h, picture.w) } else { (picture.w, picture.h) };
        self.picture(picture, self.whole_place(size, r), turn, opacity);
    }

    /// Fills the place, and cuts off what is too much of the picture.
    pub fn cover(&self, picture: &Picture, r: Rect, turn: u8) {
        let (w, h) = (picture.w as f32, picture.h as f32);
        if r.w <= 0.0 || r.h <= 0.0 || w <= 0.0 || h <= 0.0 { return; }
        let (wide, high) = if turn % 2 == 1 { (r.h, r.w) } else { (r.w, r.h) };
        let scale = (wide / w).max(high / h);
        let (part_w, part_h) = (wide / scale, high / scale);
        let (left, top) = ((w - part_w) / 2.0, (h - part_h) / 2.0);
        self.part(picture, r, turn, Some(D2D_RECT_F { left, top, right: left + part_w, bottom: top + part_h }), 1.0);
    }

    // ---- Words ----

    fn format(&self, font: &Font) -> IDWriteTextFormat {
        let key = (font.size.to_bits() as u64) << 32 | ((font.height * 16.0) as u64) << 4 | (font.bold as u64) << 3 | (font.wraps as u64) << 2 | font.align as u64;
        self.formats.borrow_mut().entry(key).or_insert_with(|| unsafe {
            let weight = if font.bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
            let format = self.write.CreateTextFormat(w!("Geist"), &self.fonts, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, font.size, w!("en-US")).expect("a text format");
            let _ = format.SetWordWrapping(if font.wraps { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP });
            let _ = format.SetTextAlignment(match font.align { Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING, Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER, Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING });
            if font.height > 0.0 { let _ = format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, font.height, font.height * 0.5 + font.size * 0.36); }
            if !font.wraps && let Ok(sign) = self.write.CreateEllipsisTrimmingSign(&format) {
                let _ = format.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &sign);
            }
            format
        }).clone()
    }

    fn lay(&self, text: &str, font: &Font, width: f32) -> Rc<Laid> {
        let mut key = DefaultHasher::new();
        (text, font.size.to_bits(), font.height.to_bits(), font.bold, font.wraps, font.align as u8, width.to_bits()).hash(&mut key);
        let laid = self.laid.borrow_mut().entry(key.finish()).or_insert_with(|| unsafe {
            let words: Vec<u16> = text.encode_utf16().collect();
            let layout = self.write.CreateTextLayout(&words, &self.format(font), width.max(0.0), 100_000.0).expect("words on a line");
            let mut about = DWRITE_TEXT_METRICS::default();
            let _ = layout.GetMetrics(&mut about);
            Rc::new(Laid { layout, w: about.widthIncludingTrailingWhitespace, h: about.height, used: Cell::new(0) })
        }).clone();
        laid.used.set(self.frame);
        laid
    }

    /// The width and height words take, if they may be this wide.
    pub fn measure(&self, text: &str, font: Font, width: f32) -> (f32, f32) {
        let laid = self.lay(text, &font, width);
        (laid.w, laid.h)
    }

    /// The width of one line, however long it is.
    pub fn width(&self, text: &str, font: Font) -> f32 { self.lay(text, &Font { wraps: false, align: Align::Left, ..font }, 100_000.0).w.ceil() }

    /// The height of one line.
    pub fn line(&self, font: Font) -> f32 { if font.height > 0.0 { font.height } else { self.lay("Ag", &font, 1000.0).h } }

    /// Writes from the top of a place. Returns the height.
    pub fn text(&self, text: &str, r: Rect, font: Font) -> f32 {
        if text.is_empty() || r.w <= 0.0 { return 0.0; }
        let laid = self.lay(text, &font, r.w);
        if let Some(said) = &mut *self.said.borrow_mut() { said.push((text.to_owned(), Rect { h: laid.h, ..r })); }
        unsafe { self.dc.DrawTextLayout(Vector2 { X: self.snap(r.x), Y: self.snap(r.y) }, &laid.layout, self.paint(font.color), D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT); }
        laid.h
    }

    /// Writes in the middle of a place's height.
    pub fn label(&self, text: &str, r: Rect, font: Font) {
        if text.is_empty() || r.w <= 0.0 { return; }
        let h = self.lay(text, &font, r.w).h;
        self.text(text, Rect::new(r.x, r.y + (r.h - h) / 2.0, r.w, h), font);
    }

    // For typing: where a letter begins, and which letter is at a place.
    pub(crate) fn place_of(&self, text: &str, font: Font, letter: usize) -> f32 {
        let laid = self.lay(text, &font, 100_000.0);
        let (mut x, mut y, mut about) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
        unsafe { let _ = laid.layout.HitTestTextPosition(letter as u32, false, &mut x, &mut y, &mut about); }
        x
    }

    pub(crate) fn letter_at(&self, text: &str, font: Font, x: f32) -> usize {
        let laid = self.lay(text, &font, 100_000.0);
        let (mut after, mut inside, mut about) = (Default::default(), Default::default(), DWRITE_HIT_TEST_METRICS::default());
        unsafe { let _ = laid.layout.HitTestPoint(x, 0.0, &mut after, &mut inside, &mut about); }
        about.textPosition as usize + if after.as_bool() { about.length as usize } else { 0 }
    }
}
