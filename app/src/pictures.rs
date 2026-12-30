//! Turns files into pictures, as small as they are needed. Never on the window's own thread.

use crate::covers::{CLOSEST, Cut};
use crate::media::{Kind, MediaFile};
use crate::meta::{self, Info};
use crate::shell;
use kit::Pixels;
use kit::system::wide;
use kit::windows::Win32::Foundation::GENERIC_READ;
use kit::windows::Win32::Graphics::Imaging::*;
use kit::windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use kit::windows::core::{Interface, Result};
use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt;

const LARGEST: u64 = 400 << 20;

/// How a picture should fill the place it is made for, in points of the screen.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Shape {
    /// All of it, no larger than this.
    Fit(u32, u32),
    /// Exactly this large, with what is too much cut off.
    Cover(u32, u32),
}

/// A photo as it is in its file.
struct Original { data: Vec<u8>, start: usize, length: usize, orientation: u8 }

/// A photo ready to be shown, with what is known about it. The size is that of the photo itself.
/// If it moves, the frames are all of its pictures, and how many milliseconds each of them stays.
#[derive(Clone, Default)]
pub struct Loaded { pub picture: Option<Pixels>, pub info: Option<Info>, pub size: (u32, u32), pub frames: Vec<(Pixels, u32)> }

fn factory() -> Result<IWICImagingFactory> {
    thread_local!(static FACTORY: RefCell<Option<IWICImagingFactory>> = const { RefCell::new(None) });
    FACTORY.with_borrow_mut(|known| {
        if let Some(factory) = known { return Ok(factory.clone()); }
        // SAFETY: a plain call. Threads that get here have started COM.
        let factory: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        Ok(known.insert(factory).clone())
    })
}

fn size_of(source: &IWICBitmapSource) -> Result<(u32, u32)> {
    let (mut w, mut h) = (0, 0);
    // SAFETY: both pointers are to locals.
    unsafe { source.GetSize(&mut w, &mut h)?; }
    Ok((w, h))
}

/// Everything a picture consists of, in the order the graphics card wants.
fn points(source: &IWICBitmapSource) -> Result<Pixels> {
    let (w, h) = size_of(source)?;
    if w as u64 * h as u64 > 500_000_000 { return Err(kit::windows::core::Error::empty()); }
    let mut data = vec![0u8; w as usize * h as usize * 4];
    // SAFETY: the buffer has room for all of it.
    unsafe {
        let converter = factory()?.CreateFormatConverter()?;
        converter.Initialize(source, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        converter.CopyPixels(std::ptr::null(), w * 4, &mut data)?;
    }
    Ok(Pixels { w, h, data })
}

fn scaled(source: &IWICBitmapSource, (w, h): (u32, u32)) -> Result<IWICBitmapSource> {
    if size_of(source)? == (w, h) { return Ok(source.clone()); }
    // SAFETY: plain calls on live objects.
    unsafe {
        let scaler = factory()?.CreateBitmapScaler()?;
        scaler.Initialize(source, w, h, WICBitmapInterpolationModeHighQualityCubic)?;
        scaler.cast()
    }
}

/// How large a picture gets in a place. Never larger than it is.
pub fn target((w, h): (u32, u32), shape: Shape) -> (u32, u32) {
    let scale = match shape {
        Shape::Fit(most_w, most_h) => (most_w as f64 / w as f64).min(most_h as f64 / h as f64),
        Shape::Cover(all_w, all_h) => (all_w as f64 / w as f64).max(all_h as f64 / h as f64),
    }.min(1.0);
    (((w as f64 * scale).round() as u32).max(1), ((h as f64 * scale).round() as u32).max(1))
}

fn swap_if(sideways: bool, (w, h): (u32, u32)) -> (u32, u32) { if sideways { (h, w) } else { (w, h) } }

impl Original {
    /// The picture in the file, with its size as it is stored there.
    fn open(&self) -> Result<IWICBitmapSource> {
        // SAFETY: the data lives in this original, which outlives everything that is read from it here.
        unsafe {
            let factory = factory()?;
            let stream = factory.CreateStream()?;
            stream.InitializeFromMemory(&self.data[self.start..self.start + self.length])?;
            factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?.cast()
        }
    }

    /// Upright, with the size of the whole photo.
    fn decode(&self, shape: Shape) -> Result<(Pixels, (u32, u32))> {
        let source = self.open()?;
        let real = swap_if(self.orientation >= 5, size_of(&source)?);
        let size = swap_if(self.orientation >= 5, target(real, shape));
        // A JPEG can be read smaller right away, which is much faster. Others need all their colours before they are made smaller.
        let small = if self.data[self.start..].starts_with(&[0xFF, 0xD8]) { points(&scaled(&source, size)?)? } else { shrink(points(&source)?, size)? };
        Ok((crop(turned(small, self.orientation), shape), real))
    }
}

/// One of the pictures of a GIF: where it goes, how long it stays in hundredths of a second, and what becomes of it afterwards.
struct Part { left: usize, top: usize, w: usize, h: usize, pause: u32, after: u8 }

/// The size of a GIF, and what it says about its pictures. None if it isn't one.
fn parts(data: &[u8]) -> Option<((usize, usize), Vec<Part>)> {
    if !data.starts_with(b"GIF8") { return None; }
    let number = |at: usize| data.get(at..at + 2).map(|two| u16::from_le_bytes([two[0], two[1]]) as usize);
    let colors = |flags: u8| if flags & 0x80 != 0 { 3 << ((flags & 7) + 1) } else { 0usize };
    let behind = |mut at: usize| loop { let length = *data.get(at)? as usize; at += 1 + length; if length == 0 { return Some(at); } };
    let (mut at, mut all, mut pause, mut after) = (13 + colors(*data.get(10)?), Vec::new(), 0, 0);
    while let Some(&kind) = data.get(at) {
        let next = match kind {
            0x21 => {
                if data.get(at + 1) == Some(&0xF9) { (after, pause) = (*data.get(at + 3)? >> 2 & 7, number(at + 4)? as u32); }
                behind(at + 2)
            }
            0x2C => {
                all.push(Part { left: number(at + 1)?, top: number(at + 3)?, w: number(at + 5)?, h: number(at + 7)?, pause, after });
                (pause, after) = (0, 0);
                behind(at + 11 + colors(*data.get(at + 9)?))
            }
            _ => None,
        };
        let Some(next) = next else { break };
        at = next;
    }
    Some(((number(6)?, number(8)?), all))
}

/// All pictures of a moving GIF one after the other take no more memory than this. Large ones are made smaller for it.
const MOST_FRAMES: usize = 128 << 20;

/// The pictures of a moving GIF, each as it looks on top of those before it. Empty for one that doesn't move.
fn frames(data: &[u8], shape: Shape, wanted: &dyn Fn() -> bool) -> Result<(Vec<(Pixels, u32)>, (u32, u32))> {
    let nothing = || Ok((Vec::new(), (0, 0)));
    let Some(((w, h), parts)) = parts(data) else { return nothing() };
    if parts.len() < 2 || w * h == 0 || w * h > 40_000_000 { return nothing(); }
    // SAFETY: the data outlives everything that is read from it here.
    let (_stream, decoder) = unsafe {
        let stream = factory()?.CreateStream()?;
        stream.InitializeFromMemory(data)?;
        let decoder = factory()?.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        (stream, decoder)
    };
    let (mut to_w, mut to_h) = target((w as u32, h as u32), shape);
    let all = to_w as usize * to_h as usize * 4 * parts.len();
    if all > MOST_FRAMES { let less = (MOST_FRAMES as f64 / all as f64).sqrt(); (to_w, to_h) = (((to_w as f64 * less) as u32).max(1), ((to_h as f64 * less) as u32).max(1)); }
    let (mut screen, mut made) = (vec![0u8; w * h * 4], Vec::with_capacity(parts.len()));
    for (at, part) in parts.iter().enumerate() {
        if !wanted() { return nothing(); }
        // What comes after a damaged picture is left out.
        // SAFETY: a plain call.
        let Ok(picture) = unsafe { decoder.GetFrame(at as u32) }.and_then(|frame| points(&frame.cast()?)) else { break };
        let before = (part.after == 3).then(|| screen.clone());
        let (wide, high) = ((picture.w as usize).min(part.w).min(w.saturating_sub(part.left)), (picture.h as usize).min(part.h).min(h.saturating_sub(part.top)));
        // A damaged one may lie beside the screen, where nothing of it is seen.
        let high = if wide == 0 { 0 } else { high };
        let line = |y: usize| { let start = ((part.top + y) * w + part.left) * 4; start..start + wide * 4 };
        for y in 0..high {
            let from = &picture.data[y * picture.w as usize * 4..][..wide * 4];
            for (to, from) in screen[line(y)].as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0) { if from[3] != 0 { *to = *from; } }
        }
        // Browsers show very short ones for a tenth of a second, and most GIFs count on that.
        made.push((shrink(Pixels { w: w as u32, h: h as u32, data: screen.clone() }, (to_w, to_h))?, if part.pause <= 1 { 100 } else { part.pause * 10 }));
        if let Some(before) = before { screen = before; } else if part.after == 2 { for y in 0..high { screen[line(y)].fill(0); } }
    }
    if made.len() < 2 { return nothing(); }
    Ok((made, (w as u32, h as u32)))
}

/// A picture that is already in memory.
pub fn decode(data: Vec<u8>) -> Result<Pixels> {
    let length = data.len();
    Original { data, start: 0, length, orientation: 1 }.decode(Shape::Fit(8000, 8000)).map(|(picture, _)| picture)
}

fn shrink(picture: Pixels, size: (u32, u32)) -> Result<Pixels> {
    if (picture.w, picture.h) == size { return Ok(picture); }
    // SAFETY: the data is copied before the call returns.
    unsafe {
        let bitmap = factory()?.CreateBitmapFromMemory(picture.w, picture.h, &GUID_WICPixelFormat32bppPBGRA, picture.w * 4, &picture.data)?;
        points(&scaled(&bitmap.cast()?, size)?)
    }
}

fn crop(picture: Pixels, shape: Shape) -> Pixels {
    let Shape::Cover(w, h) = shape else { return picture };
    let (w, h) = (w.min(picture.w), h.min(picture.h));
    cut(picture, w, h)
}

/// The middle of a picture.
fn cut(picture: Pixels, w: u32, h: u32) -> Pixels {
    if (w, h) == (picture.w, picture.h) { return picture; }
    let (left, top) = (((picture.w - w) / 2) as usize * 4, ((picture.h - h) / 2) as usize);
    let (row, line) = (picture.w as usize * 4, w as usize * 4);
    let data = picture.data.chunks_exact(row).skip(top).take(h as usize).flat_map(|points| &points[left..left + line]).copied().collect();
    Pixels { w, h, data }
}

pub fn turned(picture: Pixels, orientation: u8) -> Pixels {
    let (w, h) = (picture.w as usize, picture.h as usize);
    // Where the point of the first corner comes from, and how far apart the next ones to the right and below are.
    let (start, right, down): (usize, isize, isize) = match orientation {
        2 => (w - 1, -1, w as isize),
        3 => (w * h - 1, -1, -(w as isize)),
        4 => ((h - 1) * w, 1, -(w as isize)),
        5 => (0, w as isize, 1),
        6 => ((h - 1) * w, -(w as isize), 1),
        7 => (w * h - 1, -(w as isize), -1),
        8 => (w - 1, w as isize, -1),
        _ => return picture,
    };
    let (wide, high) = if orientation >= 5 { (h, w) } else { (w, h) };
    let mut data = vec![0u8; picture.data.len()];
    // In small squares, because points above each other are far apart in memory.
    const SIDE: usize = 32;
    for top in (0..high).step_by(SIDE) {
        for left in (0..wide).step_by(SIDE) {
            for y in top..(top + SIDE).min(high) {
                let mut from = start as isize + y as isize * down + left as isize * right;
                for to in &mut data[(y * wide + left) * 4..(y * wide + (left + SIDE).min(wide)) * 4].as_chunks_mut::<4>().0.iter_mut() {
                    let at = from as usize * 4;
                    to.copy_from_slice(&picture.data[at..at + 4]);
                    from += right;
                }
            }
        }
    }
    Pixels { w: wide as u32, h: high as u32, data }
}

// ---- Files ----

pub fn open(path: &str) -> io::Result<File> {
    const ONE_AFTER_THE_OTHER: u32 = 0x0800_0000;
    std::fs::OpenOptions::new().read(true).custom_flags(ONE_AFTER_THE_OTHER).open(path)
}

fn header(file: &mut File) -> io::Result<Vec<u8>> {
    let mut data = Vec::with_capacity(meta::HEADER);
    file.take(meta::HEADER as u64).read_to_end(&mut data)?;
    Ok(data)
}

/// The camera's settings, from the start of the file.
pub fn details(file: &MediaFile) -> Option<Info> {
    // Reading a file that is only online would download it.
    if file.online { return None; }
    match file.kind {
        Kind::Jpeg | Kind::Heif | Kind::Raw => meta::read(&header(&mut open(&file.path).ok()?).ok()?),
        Kind::Video => meta::read_video(&mut open(&file.path).ok()?).map(|(_, info)| info),
        _ => None,
    }
}

/// The settings, and how many points the photo has. Reads no more of the file than that takes.
pub fn about(file: &MediaFile) -> (Option<Info>, Option<(u32, u32)>) {
    let info = details(file);
    if file.online || matches!(file.kind, Kind::Video | Kind::None) { return (info, None); }
    let sideways = info.as_ref().is_some_and(|info| info.orientation >= 5);
    let read = || -> io::Result<Vec<u8>> { let mut data = Vec::new(); open(&file.path)?.take(1 << 20).read_to_end(&mut data)?; Ok(data) };
    let size = match file.kind {
        Kind::Raw => read().ok().and_then(|data| meta::raf_preview(&data).and_then(|(at, _)| jpeg_size(&data, at))),
        _ => None,
    };
    let of_windows = || -> Result<(u32, u32)> {
        // SAFETY: the text outlives the call.
        unsafe { size_of(&factory()?.CreateDecoderFromFilename(&wide(&file.path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?.cast()?) }
    };
    (info, size.or_else(|| of_windows().ok()).map(|size| swap_if(sideways, size)))
}

/// The width and height that a JPEG says it has.
fn jpeg_size(data: &[u8], start: usize) -> Option<(u32, u32)> {
    let mut at = start + 2;
    while let Some(&[0xFF, marker, high, low]) = data.get(at..at + 4) {
        if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let size = data.get(at + 5..at + 9)?;
            return Some((u16::from_be_bytes([size[2], size[3]]) as u32, u16::from_be_bytes([size[0], size[1]]) as u32));
        }
        at += 2 + u16::from_be_bytes([high, low]) as usize;
    }
    None
}

/// The photo itself. Gives up as soon as nobody wants it any more.
pub fn load(file: &MediaFile, shape: Shape, wanted: &dyn Fn() -> bool) -> Loaded {
    if matches!(file.kind, Kind::Video | Kind::None) || file.size > LARGEST { return Loaded::default(); }
    let Ok(original) = read(file, wanted) else { return Loaded::default() };
    let info = if file.kind == Kind::Picture { None } else { meta::read(&original.data) };
    let original = Original { orientation: info.as_ref().map_or(1, |info| info.orientation), ..original };
    if !wanted() { return Loaded::default(); }
    if let Ok((frames, size)) = frames(&original.data, shape, wanted) && let Some((first, _)) = frames.first() { return Loaded { picture: Some(first.clone()), info, size, frames }; }
    match original.decode(shape) {
        Ok((picture, size)) => Loaded { picture: Some(picture), info, size, frames: Vec::new() },
        Err(_) => Loaded { info, ..Default::default() },
    }
}

/// A photo as somebody looks at it, turned the way the user wants it. Nothing of it moves.
pub fn upright(file: &MediaFile, turn: u8, side: u32) -> Option<Pixels> {
    if matches!(file.kind, Kind::Video | Kind::None) || file.size > LARGEST { return None; }
    let original = read(file, &|| true).ok()?;
    let orientation = if file.kind == Kind::Picture { 1 } else { meta::read(&original.data).map_or(1, |info| info.orientation) };
    let (picture, _) = Original { orientation, ..original }.decode(Shape::Fit(side, side)).ok()?;
    Some(turned(picture, [1, 6, 3, 8][turn as usize % 4]))
}

/// The part of a photo that stands for somebody, as a square of this size.
pub fn cover(file: &MediaFile, turn: u8, cut: &Cut, side: u32) -> Option<Pixels> {
    // How large the photo has to be for that. Until it is there, its shape isn't known.
    let zoom = match cut { Cut::Chosen(frame) => frame.zoom, Cut::Face { place: [_, _, w, h], alone } => 1.0 / (w.max(*h) * Cut::around(*alone)).max(0.01) }.clamp(1.0, CLOSEST);
    let photo = upright(file, turn, (side as f32 * zoom * 1.8).clamp(256.0, 4096.0) as u32)?;
    let size = (photo.w as f32, photo.h as f32);
    let (left, top, square) = cut.frame(size).square(size);
    let (left, top) = (left as usize, top as usize);
    let (row, line) = (photo.w as usize * 4, (square as usize).max(1) * 4);
    let data: Vec<u8> = photo.data.chunks_exact(row).skip(top).take(line / 4).flat_map(|points| &points[left * 4..left * 4 + line]).copied().collect();
    let cut = Pixels { w: (line / 4) as u32, h: (data.len() / line) as u32, data };
    let side = side.min(cut.w).max(1);
    shrink(cut, (side, side)).ok()
}

/// A RAF holds a finished JPEG near its start, so the rest of that file is never read.
fn read(file: &MediaFile, wanted: &dyn Fn() -> bool) -> io::Result<Original> {
    let mut stream = open(&file.path)?;
    let mut data = header(&mut stream)?;
    let all = stream.metadata()?.len() as usize;
    let (start, end) = meta::raf_preview(&data).map_or((0, all), |(at, length)| (at, (at + length).min(all)));
    data.reserve_exact(end.saturating_sub(data.len()));
    while data.len() < end {
        if !wanted() { return Err(io::ErrorKind::Interrupted.into()); }
        let more = (end - data.len()).min(8 << 20);
        if (&mut stream).take(more as u64).read_to_end(&mut data)? == 0 { break; }
    }
    let length = end.min(data.len()).saturating_sub(start);
    Ok(Original { data, start, length, orientation: 1 })
}

/// A small picture for a tile. None if there is none for this kind of file.
pub fn thumbnail(file: &MediaFile, shape: Shape) -> Option<Pixels> {
    let (w, h) = match shape { Shape::Fit(w, h) => (w, h), Shape::Cover(w, h) => { let long = (w * 3 / 2).max(h * 3 / 2); (long, long) } };
    let ready = match shell::thumbnail(&file.path, w.max(h)) {
        Some(ready) => ready,
        None if file.online => return None,
        None if file.kind != Kind::Video => return load(file, shape, &|| true).picture,
        None => {
            let still = meta::read_video(&mut open(&file.path).ok()?)?.0?;
            without_bars(decode(still).ok()?)
        }
    };
    let size = target((ready.w, ready.h), shape);
    shrink(ready, size).ok().map(|picture| crop(picture, shape))
}

/// Cameras pad the 4:3 thumbnails of their 3:2 photos with black bars. Cuts those off, and nothing that isn't black.
fn without_bars(picture: Pixels) -> Pixels {
    let (w, h) = (picture.w, picture.h);
    let bar = h.saturating_sub(w * 2 / 3) / 2;
    if w * 3 != h * 4 || bar < 3 { return picture; }
    let row = w as usize * 4;
    // JPEG smears the photo's edge a little into the bar, so the row next to it doesn't count.
    let black = |from: u32, rows: u32| picture.data[from as usize * row..(from + rows) as usize * row].as_chunks::<4>().0.iter().all(|point| point[..3].iter().all(|&part| part <= 20));
    if !black(0, bar - 2) || !black(h - bar + 2, bar - 2) { return picture; }
    cut(picture, w, h - 2 * bar)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gif_is_taken_apart() {
        kit::system::start_com();
        let gif = crate::samples::MOVING;
        let (all, size) = frames(gif, Shape::Fit(800, 800), &|| true).unwrap();
        assert_eq!((size, all.iter().map(|(_, pause)| *pause).collect::<Vec<_>>()), ((8, 4), vec![50, 200, 100]));
        let looks = |at: usize| all[at].0.data.as_chunks::<4>().0.iter().map(|point| match point { [0, 0, 255, 255] => 'r', [0, 255, 0, 255] => 'g', [255, 0, 0, 255] => 'b', _ => '?' }).collect::<String>();
        assert_eq!((looks(0), looks(1), looks(2)), ("r".repeat(32), "rrrrrrrrrrgrgrrrrrgggrrrrrrrrrrr".into(), "rrrrrrrrrrrrrrrrrrrrrrbbrrrrrrbb".into()));
        // Cut off anywhere, or with nonsense in it, it is never a reason to stop.
        for length in 0..gif.len() { let _ = frames(&gif[..length], Shape::Fit(8, 8), &|| true); }
        for at in 6..gif.len() { for value in [0, 0x2C, 0xFF] { let mut other = gif.to_vec(); other[at] = value; let _ = frames(&other, Shape::Fit(8, 8), &|| true); } }
        assert!(frames(b"\xFF\xD8\xFF", Shape::Fit(8, 8), &|| true).unwrap().0.is_empty());
    }
    use crate::media::describe;
    use crate::samples::{self, RECIPES, exif, maker_note, movie, put, raf, scratch, with_exif};
    use crate::time::Moment;

    /// Not transparent, and not all black.
    fn colored(picture: &Pixels) -> bool {
        let at = ((4 * picture.w + picture.w / 2) * 4) as usize;
        picture.data[at + 3] == 255 && picture.data[at..at + 3].iter().map(|&part| part as u32).sum::<u32>() > 60
    }

    #[test]
    fn photos_stand_upright() {
        kit::system::start_com();
        let work = scratch("pictures");
        let taken = Moment { year: 2026, month: 12, day: 24, hour: 16, minute: 5, second: 9 };
        let jpeg = with_exif(&samples::picture(3, 1500, 1000), &exif(Some(&maker_note(RECIPES[0].1)), taken, 6, 400));
        let file = |name: &str, data: &[u8]| describe(&put(&work, name, Some(data), None)).unwrap();
        for file in [file("tall.jpg", &jpeg), file("raw.raf", &raf(&jpeg, 400_000))] {
            let loaded = load(&file, Shape::Fit(800, 800), &|| true);
            let picture = loaded.picture.unwrap();
            assert_eq!((picture.w, picture.h, loaded.size), (533, 800, (1000, 1500)), "{} is turned upright and scaled down", file.name());
            assert_eq!(details(&file).unwrap().recipe.unwrap().film, "Classic Chrome");
            let (info, size) = about(&file);
            assert_eq!((info.unwrap().iso, size), (Some(400), Some((1000, 1500))), "{} says how large it is", file.name());
            let small = thumbnail(&file, Shape::Fit(186, 124)).unwrap();
            assert!(small.h == 124 && small.w < 124 && colored(&small), "{} has a thumbnail, upright and not empty", file.name());
            assert_eq!(thumbnail(&file, Shape::Cover(92, 61)).map(|small| (small.w, small.h)), Some((92, 61)));
        }
        let film = file("film.mov", &movie(&samples::picture(4, 160, 120), &maker_note(RECIPES[1].1), taken, false));
        assert!(thumbnail(&film, Shape::Fit(186, 124)).is_some(), "the camera's own picture stands for a video Windows can't read");
        assert_eq!(load(&file("tiny.jpg", &samples::picture(5, 300, 200)), Shape::Fit(2000, 2000), &|| true).picture.unwrap().w, 300, "a small photo isn't blown up");
        assert_eq!(load(&file("clear.png", &samples::landscape(1, 90, 60).png().unwrap()), Shape::Fit(45, 45), &|| true).picture.unwrap().h, 30);
        let broken = file("broken.jpg", &[1, 2, 3, 4]);
        assert!(load(&broken, Shape::Fit(800, 800), &|| true).picture.is_none() && thumbnail(&broken, Shape::Fit(186, 124)).is_none(), "a broken file has no picture and does no harm");
        assert!(load(&file("late.jpg", &jpeg), Shape::Fit(800, 800), &|| false).picture.is_none());
    }

    /// Measures a real folder. Reads only, and names no files.
    #[test]
    #[ignore = "needs a folder, given in GALLERY_PROBE"]
    fn probe() {
        let folder = std::env::var("GALLERY_PROBE").unwrap();
        let clock = std::time::Instant::now();
        let shots = crate::media::list_deep(&folder, &Default::default(), &Default::default(), &|_| {}).unwrap().shots;
        println!("{} photos listed in {:?}", shots.len(), clock.elapsed());
        let mut kinds: std::collections::BTreeMap<String, Vec<MediaFile>> = Default::default();
        for file in shots.into_iter().flatten() { let some = kinds.entry(file.extension().to_lowercase()).or_default(); if some.len() < 16 { some.push(file); } }
        std::thread::scope(|scope| for (kind, files) in &kinds { scope.spawn(move || {
            kit::system::start_com();
            let time = |work: &dyn Fn(&MediaFile) -> bool| { let clock = std::time::Instant::now(); let good = files.iter().filter(|file| work(file)).count(); format!("{good} in {:.1} ms each", clock.elapsed().as_secs_f64() * 1000.0 / files.len() as f64) };
            println!("{kind:5} {} files   small {}   again {}   as before {}   details {}   large {}", files.len(), time(&|file| thumbnail(file, Shape::Fit(186, 124)).is_some()), time(&|file| thumbnail(file, Shape::Fit(186, 124)).is_some()),
                time(&|file| shell::thumbnail(&file.path, 384).is_some()), time(&|file| details(file).is_some_and(|info| info.recipe.is_some())), time(&|file| load(file, Shape::Fit(2000, 1300), &|| true).picture.is_some()));
        }); });
    }

    #[test]
    fn turning() {
        // Two rows of three points, told apart by their first part.
        let small = |points: &[u8], w: u32| Pixels { w, h: points.len() as u32 / w, data: points.iter().flat_map(|&point| [point, 0, 0, 255]).collect() };
        let read = |picture: Pixels| (picture.w, picture.data.iter().step_by(4).copied().collect::<Vec<_>>());
        for (orientation, w, points) in [
            (1, 3, [1, 2, 3, 4, 5, 6]), (2, 3, [3, 2, 1, 6, 5, 4]), (3, 3, [6, 5, 4, 3, 2, 1]), (4, 3, [4, 5, 6, 1, 2, 3]),
            (5, 2, [1, 4, 2, 5, 3, 6]), (6, 2, [4, 1, 5, 2, 6, 3]), (7, 2, [6, 3, 5, 2, 4, 1]), (8, 2, [3, 6, 2, 5, 1, 4]),
        ] {
            assert_eq!(read(turned(small(&[1, 2, 3, 4, 5, 6], 3), orientation)), (w, points.to_vec()), "orientation {orientation}");
        }
        let large = samples::landscape(9, 301, 77);
        assert_eq!(turned(turned(large.clone(), 6), 8).data, large.data);
    }
}
