//! Reads exposure data and Fujifilm's film settings from the start of a photo or video.

use crate::time::Moment;
use crate::words::tenth;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};

#[derive(Clone, PartialEq, Debug)]
pub struct Recipe { pub film: String, pub lines: Vec<(&'static str, String)> }

impl Recipe {
    pub fn to_text(&self) -> String {
        std::iter::once(format!("Film simulation: {}", self.film)).chain(self.lines.iter().map(|(label, value)| format!("{label}: {value}"))).collect::<Vec<_>>().join("\r\n")
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Info {
    pub model: Option<String>, pub orientation: u8, pub taken: Option<Moment>, pub seconds: Option<f64>, pub aperture: Option<f64>,
    pub iso: Option<i32>, pub focal: Option<f64>, pub lens: Option<String>, pub recipe: Option<Recipe>,
}

impl Info {
    pub fn exposure(&self) -> Vec<String> {
        let mut parts = Vec::new();
        if let Some(seconds) = self.seconds.filter(|&seconds| seconds > 0.0) { parts.push(if seconds < 0.3 { format!("1/{:.0} s", 1.0 / seconds) } else { format!("{} s", tenth(seconds)) }); }
        if let Some(aperture) = self.aperture.filter(|&aperture| aperture > 0.0) { parts.push(format!("f/{}", tenth(aperture))); }
        if let Some(iso) = self.iso.filter(|&iso| iso > 0) { parts.push(format!("ISO {iso}")); }
        if let Some(focal) = self.focal.filter(|&focal| focal > 0.0) { parts.push(format!("{} mm", tenth(focal))); }
        parts
    }
}

// ---- Tag tables, as in Exif data and in Fujifilm's maker notes ----

#[derive(Clone, Copy)]
struct Entry { kind: u16, count: usize, at: usize }

type Table = HashMap<u16, Entry>;

/// Never reads out of bounds, whatever a file claims.
struct Tiff<'a> { data: &'a [u8], origin: usize, little: bool }

impl Tiff<'_> {
    fn bytes<const N: usize>(&self, at: usize) -> Option<[u8; N]> { self.data.get(at..at.checked_add(N)?)?.try_into().ok() }
    fn u16(&self, at: usize) -> Option<u16> { self.bytes(at).map(|bytes| if self.little { u16::from_le_bytes(bytes) } else { u16::from_be_bytes(bytes) }) }
    fn u32(&self, at: usize) -> Option<u32> { self.bytes(at).map(|bytes| if self.little { u32::from_le_bytes(bytes) } else { u32::from_be_bytes(bytes) }) }

    fn table(&self, offset: u32) -> Table {
        let mut table = Table::new();
        let start = self.origin + offset as usize;
        for i in 0..self.u16(start).unwrap_or(0) as usize {
            let at = start + 2 + i * 12;
            let (Some(tag), Some(kind), Some(count), Some(value)) = (self.u16(at), self.u16(at + 2), self.u32(at + 4), self.u32(at + 8)) else { break };
            let size = match kind { 1 | 2 | 6 | 7 => 1, 3 | 8 => 2, 4 | 9 | 11 => 4, 5 | 10 | 12 => 8, _ => continue };
            let (count, bytes) = (count as usize, size * count as usize);
            let place = if bytes <= 4 { at + 8 } else { self.origin + value as usize };
            if count > 0 && place + bytes <= self.data.len() { table.entry(tag).or_insert(Entry { kind, count, at: place }); }
        }
        table
    }

    fn whole(&self, table: &Table, tag: u16, index: usize) -> Option<i32> {
        let entry = table.get(&tag).filter(|entry| index < entry.count)?;
        match entry.kind {
            1 | 7 => Some(self.data[entry.at + index] as i32),
            6 => Some(self.data[entry.at + index] as i8 as i32),
            3 => self.u16(entry.at + index * 2).map(i32::from),
            8 => self.u16(entry.at + index * 2).map(|value| value as i16 as i32),
            4 | 9 => self.u32(entry.at + index * 4).map(|value| value as i32),
            _ => None,
        }
    }

    fn fraction(&self, table: &Table, tag: u16) -> Option<f64> {
        let entry = table.get(&tag)?;
        let (top, bottom) = (self.u32(entry.at)?, self.u32(entry.at + 4).filter(|&bottom| bottom != 0)?);
        match entry.kind { 5 => Some(top as f64 / bottom as f64), 10 => Some(top as i32 as f64 / bottom as i32 as f64), _ => None }
    }

    fn text(&self, table: &Table, tag: u16) -> Option<String> {
        let entry = table.get(&tag).filter(|entry| entry.kind == 2)?;
        let text = &self.data[entry.at..entry.at + entry.count];
        let text = String::from_utf8_lossy(text.split(|&letter| letter == 0).next().unwrap_or_default()).trim().to_owned();
        (!text.is_empty()).then_some(text)
    }
}

// ---- Photos ----

/// How much of a photo is needed. Exif in a JPEG is at most 64 KB, and a RAF puts a short header first.
pub const HEADER: usize = 72 * 1024;

pub fn read(data: &[u8]) -> Option<Info> {
    let origin = find(data)?;
    let little = match data.get(origin)? { b'I' => true, b'M' => false, _ => return None };
    let tiff = Tiff { data, origin, little };
    Some(describe(&tiff, &tiff.table(tiff.u32(origin + 4)?)))
}

fn describe(tiff: &Tiff, main: &Table) -> Info {
    let exif = tiff.whole(main, 0x8769, 0).map(|at| tiff.table(at as u32)).unwrap_or_default();
    Info {
        model: tiff.text(main, 0x0110),
        orientation: tiff.whole(main, 0x0112, 0).filter(|turn| (1..=8).contains(turn)).unwrap_or(1) as u8,
        taken: tiff.text(&exif, 0x9003).or_else(|| tiff.text(main, 0x0132)).and_then(|text| moment(&text)),
        seconds: tiff.fraction(&exif, 0x829A),
        aperture: tiff.fraction(&exif, 0x829D),
        iso: tiff.whole(&exif, 0x8827, 0),
        focal: tiff.fraction(&exif, 0x920A),
        lens: tiff.text(&exif, 0xA434),
        recipe: exif.get(&0x927C).and_then(|note| maker_note(tiff.data, note)),
    }
}

/// "2026:12:24 16:05:09"
fn moment(text: &str) -> Option<Moment> {
    let part = |from: usize, to: usize| text.get(from..to)?.parse::<u32>().ok();
    let moment = Moment { year: part(0, 4)? as i32, month: part(5, 7)?, day: part(8, 10)?, hour: part(11, 13)?, minute: part(14, 16)?, second: part(17, 19)? };
    ((1..=12).contains(&moment.month) && (1..=31).contains(&moment.day) && moment.hour < 24 && moment.minute < 60).then_some(moment)
}

/// Where the full-size JPEG in a RAF file is, and how long it is.
pub fn raf_preview(header: &[u8]) -> Option<(usize, usize)> {
    if header.len() < 92 || !header.starts_with(b"FUJIFILMCCD-RAW ") { return None; }
    let number = |at: usize| u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]) as usize;
    let (at, length) = (number(84), number(88));
    ((92..=1 << 20).contains(&at) && (4..=200 << 20).contains(&length)).then_some((at, length))
}

fn position(data: &[u8], what: &[u8]) -> Option<usize> { data.windows(what.len()).position(|part| part == what) }

/// Where the first tag table's header begins.
fn find(data: &[u8]) -> Option<usize> {
    let start = raf_preview(data).map_or(0, |(at, _)| at);
    if data.get(start..start + 2) == Some(&[0xFF, 0xD8]) {
        let mut at = start + 2;
        while let Some(&[0xFF, marker, high, low]) = data.get(at..at + 4) {
            let length = u16::from_be_bytes([high, low]) as usize;
            if matches!(marker, 0xD9 | 0xDA) || length < 2 { return None; }
            if marker == 0xE1 && data[at + 4..].starts_with(b"Exif\0\0") { return Some(at + 10); }
            at += 2 + length;
        }
        return None;
    }
    // HEIF keeps Exif in a separate item. Fujifilm puts it near the front.
    if data.get(4..8) == Some(b"ftyp") { return position(data, b"Exif\0\0II*\0").or_else(|| position(data, b"Exif\0\0MM\0*")).map(|at| at + 6); }
    None
}

// ---- Fujifilm ----

fn maker_note(data: &[u8], note: &Entry) -> Option<Recipe> {
    if note.count < 14 || !data[note.at..].starts_with(b"FUJIFILM") { return None; }
    // Fujifilm's notes always put the small end first, with offsets counted from the note itself.
    let tiff = Tiff { data, origin: note.at, little: true };
    let tags = tiff.table(tiff.u32(note.at + 8)?);
    if tags.is_empty() { return None; }
    let value = |tag: u16| tiff.whole(&tags, tag, 0);
    let (film, mono) = film(value(0x1401), value(0x1003));
    let mut lines = Vec::new();
    let mut add = |label: &'static str, value: Option<String>| if let Some(value) = value { lines.push((label, value)); };
    add("Dynamic range", dynamic_range(value));
    add("Grain", grain(value(0x1047), value(0x104C)));
    add("Color Chrome", strength(value(0x1048)).map(str::to_owned));
    add("Color Chrome FX Blue", strength(value(0x104E)).map(str::to_owned));
    add("White balance", white_balance(value(0x1002), value(0x1005), value(0x100A), tiff.whole(&tags, 0x100A, 1)));
    add("Highlight", value(0x1041).map(|raw| signed(-raw as f64 / 16.0)));
    add("Shadow", value(0x1040).map(|raw| signed(-raw as f64 / 16.0)));
    if mono {
        add("Mono warm/cool", value(0x1049).map(|raw| signed(raw as f64)));
        add("Mono magenta/green", value(0x104B).map(|raw| signed(raw as f64)));
    } else { add("Color", level(value(0x1003), &[(0x000, 0), (0x080, 1), (0x100, 2), (0x0C0, 3), (0x0E0, 4), (0x180, -1), (0x400, -2), (0x4C0, -3), (0x4E0, -4)])); }
    add("Sharpness", level(value(0x1001), &[(0x00, -4), (0x01, -3), (0x02, -2), (0x82, -1), (0x03, 0), (0x84, 1), (0x04, 2), (0x05, 3), (0x06, 4)]));
    add("High ISO NR", level(value(0x100E), &[(0x000, 0), (0x180, 1), (0x100, 2), (0x1C0, 3), (0x1E0, 4), (0x280, -1), (0x200, -2), (0x2C0, -3), (0x2E0, -4)]));
    add("Clarity", value(0x100F).map(|raw| signed((raw / 1000) as f64)));
    Some(Recipe { film, lines })
}

/// The film's name, and whether it is black and white with tones to choose.
fn film(mode: Option<i32>, saturation: Option<i32>) -> (String, bool) {
    // Black-and-white films are recorded in the saturation tag instead of the film tag.
    let mono = match saturation {
        Some(0x300) => "Monochrome", Some(0x301) => "Monochrome + R filter", Some(0x302) => "Monochrome + Ye filter", Some(0x303) => "Monochrome + G filter",
        Some(0x500) => "Acros", Some(0x501) => "Acros + R filter", Some(0x502) => "Acros + Ye filter", Some(0x503) => "Acros + G filter",
        Some(0x310) => return ("Sepia".into(), false),
        _ => "",
    };
    if !mono.is_empty() { return (mono.into(), true); }
    let name = match mode {
        Some(0x000) => "Provia", Some(0x120) => "Astia", Some(0x200 | 0x400) => "Velvia", Some(0x500) => "Pro Neg. Std", Some(0x501) => "Pro Neg. Hi", Some(0x600) => "Classic Chrome",
        Some(0x700) => "Eterna", Some(0x800) => "Classic Neg.", Some(0x900) => "Bleach Bypass", Some(0xA00) => "Nostalgic Neg.", Some(0xB00) => "Reala Ace",
        Some(other) => return (format!("Unknown film (0x{other:X})"), false),
        None => "Not recorded",
    };
    (name.into(), false)
}

fn dynamic_range(value: impl Fn(u16) -> Option<i32>) -> Option<String> {
    let some = |tag: u16| value(tag).filter(|&value| value > 0);
    if let Some(priority) = some(0x1444).or_else(|| some(0x1445)) {
        return Some(format!("D-Range Priority {}", match priority { 1 => "weak".into(), 2 => "strong".into(), 3 => "plus".into(), other => other.to_string() }));
    }
    match value(0x1402)? {
        0x000 => Some(some(0x140B).map_or("Auto".into(), |chosen| format!("Auto (DR{chosen})"))),
        0x001 => some(0x1403).map(|set| format!("DR{set}")),
        0x100 => Some("DR100".into()), 0x200 => Some("DR200".into()), 0x201 => Some("DR400".into()),
        _ => None,
    }
}

fn strength(raw: Option<i32>) -> Option<&'static str> { match raw? { 0 => Some("Off"), 32 => Some("Weak"), 64 => Some("Strong"), _ => None } }

fn grain(roughness: Option<i32>, size: Option<i32>) -> Option<String> {
    let strength = strength(roughness)?;
    Some(match size { Some(16) if strength != "Off" => format!("{strength}, small"), Some(32) if strength != "Off" => format!("{strength}, large"), _ => strength.into() })
}

fn white_balance(mode: Option<i32>, kelvin: Option<i32>, red: Option<i32>, blue: Option<i32>) -> Option<String> {
    let chosen = kelvin.filter(|&kelvin| kelvin > 0).map_or("Color temperature".into(), |kelvin| format!("{kelvin} K"));
    let name = match mode? {
        0x000 => "Auto", 0x001 => "Auto, white priority", 0x002 => "Auto, ambience priority", 0x100 => "Daylight", 0x200 => "Shade",
        0x300 => "Fluorescent 1", 0x301 => "Fluorescent 2", 0x302 => "Fluorescent 3", 0x400 => "Incandescent", 0x600 => "Underwater",
        0xF00 => "Custom 1", 0xF01 => "Custom 2", 0xF02 => "Custom 3",
        0xFF0 => &chosen,
        _ => return None,
    }.to_owned();
    let (Some(mut red), Some(mut blue)) = (red, blue) else { return Some(name) };
    // Current cameras store each step of the shift as 20.
    if red % 20 == 0 && blue % 20 == 0 { (red, blue) = (red / 20, blue / 20); }
    Some(if red == 0 && blue == 0 { name } else { format!("{name}, R {} B {}", signed(red as f64), signed(blue as f64)) })
}

fn level(raw: Option<i32>, levels: &[(i32, i32)]) -> Option<String> { let raw = raw?; levels.iter().find(|(code, _)| *code == raw).map(|(_, level)| signed(*level as f64)) }

fn signed(value: f64) -> String { let text = tenth(value); if value > 0.0 && text != "0" { format!("+{text}") } else { text } }

// ---- Videos ----

/// Fujifilm cameras put a small picture and the shooting details of a video near its start, in a box named MVTG.
/// An X-E5 puts it 5.4 MB into the file, so a video of several gigabytes needn't be read any further.
pub fn read_video(stream: &mut (impl Read + Seek)) -> Option<(Option<Vec<u8>>, Info)> {
    let all = stream.seek(SeekFrom::End(0)).ok()?;
    let mut at = stream.seek(SeekFrom::Start(0)).ok()?;
    loop {
        let mut header = [0u8; 16];
        stream.read_exact(&mut header[..8]).ok()?;
        let (mut size, mut used) = (u32::from_be_bytes(header[..4].try_into().ok()?) as u64, 8);
        if size == 1 {
            stream.read_exact(&mut header[8..]).ok()?;
            (size, used) = (u64::from_be_bytes(header[8..].try_into().ok()?), 16);
        }
        if size < used { return None; }
        at += used;
        match &header[4..8] {
            // What these two contain follows right after them, so there is nothing to skip.
            b"moov" | b"udta" => continue,
            b"MVTG" if size - used <= 1 << 20 => {
                let mut tags = vec![0; (size - used) as usize];
                stream.read_exact(&mut tags).ok()?;
                return video_tags(&tags);
            }
            _ => {}
        }
        at = at.checked_add(size - used)?;
        if at >= all { return None; }
        stream.seek(SeekFrom::Start(at)).ok()?;
    }
}

/// The same details as a photo's, but without the usual header.
fn video_tags(data: &[u8]) -> Option<(Option<Vec<u8>>, Info)> {
    let tiff = Tiff { data, origin: 16, little: true };
    let main = tiff.table(0);
    if main.is_empty() { return None; }
    let picture = || {
        let (at, length) = (tiff.whole(&main, 0x0201, 0)? as usize + 16, tiff.whole(&main, 0x0202, 0)? as usize);
        data.get(at..at.checked_add(length)?).filter(|picture| picture.starts_with(&[0xFF, 0xD8])).map(<[u8]>::to_vec)
    };
    Some((picture(), describe(&tiff, &main)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::{self, RECIPES, exif, maker_note, movie, with_exif};
    use std::io::Cursor;

    fn at(text: &str) -> Moment { moment(text).unwrap() }

    #[test]
    fn films_are_recognized() {
        let photo = samples::picture(1, 60, 40);
        for (name, tags) in RECIPES {
            let info = read(&with_exif(&photo, &exif(Some(&maker_note(tags)), at("2026:12:24 16:05:09"), 6, 400))).unwrap();
            assert_eq!(info.recipe.as_ref().unwrap().film, *name);
            assert_eq!((info.orientation, info.exposure().join("  "), info.lens.as_deref(), info.taken), (6, "1/250 s  f/2.8  ISO 400  23 mm".into(), Some("XF23mmF2.8 R WR"), Some(at("2026:12:24 16:05:09"))));
        }
        let recipe = |i: usize| read(&with_exif(&photo, &exif(Some(&maker_note(RECIPES[i].1)), at("2026:12:24 16:05:09"), 1, 400))).unwrap().recipe.unwrap().to_text();
        assert_eq!(recipe(0), "Film simulation: Classic Chrome\r\nDynamic range: DR400\r\nGrain: Weak, small\r\nColor Chrome: Strong\r\nColor Chrome FX Blue: Weak\r\nWhite balance: Daylight, R +2 B -5\r\nHighlight: +1\r\nShadow: -1.5\r\nColor: +2\r\nSharpness: -1\r\nHigh ISO NR: -4\r\nClarity: -2");
        assert_eq!(recipe(2), "Film simulation: Acros + R filter\r\nDynamic range: D-Range Priority strong\r\nGrain: Strong, large\r\nColor Chrome: Off\r\nColor Chrome FX Blue: Off\r\nWhite balance: 5200 K\r\nHighlight: +2\r\nShadow: +3\r\nMono warm/cool: -2\r\nMono magenta/green: +3\r\nSharpness: +1\r\nHigh ISO NR: -2\r\nClarity: +3");
    }

    #[test]
    fn videos_carry_a_picture() {
        let still = samples::picture(2, 160, 120);
        for first in [false, true] {
            let film = movie(&still, &maker_note(RECIPES[3].1), at("2026:12:24 16:05:09"), first);
            let (picture, info) = read_video(&mut Cursor::new(&film)).unwrap();
            assert_eq!((picture.as_ref(), info.recipe.unwrap().film.as_str(), info.iso), (Some(&still), "Nostalgic Neg.", Some(320)));
            for cut in [0, 7, 40, 3000, 300_300] { assert!(read_video(&mut Cursor::new(&film[..cut])).is_none(), "a video that breaks off does no harm"); }
        }
    }

    #[test]
    fn broken_files_do_no_harm() {
        let whole = with_exif(&samples::picture(1, 60, 40), &exif(Some(&maker_note(RECIPES[0].1)), at("2026:12:24 16:05:09"), 1, 400));
        for end in 0..whole.len().min(1200) { read(&whole[..end]); }
        let mut random = samples::Random(5);
        for _ in 0..20_000 {
            let mut broken = whole[..900.min(whole.len())].to_vec();
            for _ in 0..4 { let at = random.next(broken.len()); broken[at] = random.next(256) as u8; }
            read(&broken);
        }
        assert!(read(&[1, 2, 3, 4]).is_none() && read(&[]).is_none());
    }
}
