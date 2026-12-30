//! Invented photos and videos for the checks, laid out the way Fujifilm's cameras write them.

use crate::media::{join, parent};
use crate::time::{Moment, Ticks};
use kit::Pixels;
use kit::windows::Win32::Foundation::{FILETIME, HANDLE};
use kit::windows::Win32::Storage::FileSystem::SetFileTime;
use std::os::windows::io::AsRawHandle;

/// Always gives the same row of numbers for the same start.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((value ^ (value >> 31)) % below as u64) as usize
    }
    fn part(&mut self) -> f32 { self.next(1 << 20) as f32 / (1 << 20) as f32 }
}

/// An empty folder for one check. What an earlier run left there is removed.
pub fn scratch(name: &str) -> String {
    let base = std::env::var("GALLERY_SCRATCH").unwrap_or_else(|_| join(&std::env::temp_dir().to_string_lossy(), "gallery-plus-checks"));
    let folder = join(&base, name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// Writes a file, by default with its own path in it, so that no two are alike.
pub fn put(folder: &str, name: &str, data: Option<&[u8]>, time: Option<Ticks>) -> String {
    let path = join(folder, name);
    std::fs::create_dir_all(parent(&path).unwrap()).unwrap();
    std::fs::write(&path, data.unwrap_or(path.as_bytes())).unwrap();
    if let Some(time) = time {
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        let time = FILETIME { dwLowDateTime: time as u32, dwHighDateTime: (time >> 32) as u32 };
        unsafe { SetFileTime(HANDLE(file.as_raw_handle()), None, None, Some(&time)).unwrap(); }
    }
    path
}

// ---- Tags ----

#[derive(Clone, Copy)]
pub enum Tag<'a> { Short(u16, &'a [u16]), Long(u16, &'a [i32]), SLong(u16, &'a [i32]), SByte(u16, i8), Text(u16, &'a str), Ratio(u16, u32, u32), Raw(u16, &'a [u8]) }

use Tag::*;

impl Tag<'_> {
    fn id(&self) -> u16 { match self { Short(id, _) | Long(id, _) | SLong(id, _) | SByte(id, _) | Text(id, _) | Ratio(id, ..) | Raw(id, _) => *id } }

    fn data(&self) -> (u16, usize, Vec<u8>) {
        let longs = |values: &[i32]| values.iter().flat_map(|value| value.to_le_bytes()).collect();
        match self {
            Short(_, values) => (3, values.len(), values.iter().flat_map(|value| value.to_le_bytes()).collect()),
            Long(_, values) => (4, values.len(), longs(values)),
            SLong(_, values) => (9, values.len(), longs(values)),
            SByte(_, value) => (6, 1, vec![*value as u8]),
            Text(_, text) => (2, text.len() + 1, [text.as_bytes(), &[0]].concat()),
            Ratio(_, top, bottom) => (5, 1, [top.to_le_bytes(), bottom.to_le_bytes()].concat()),
            Raw(_, data) => (7, data.len(), data.to_vec()),
        }
    }
}

/// One tag table followed by its data. Offsets count from `at` bytes before it.
fn table(at: usize, tags: &[Tag]) -> Vec<u8> {
    let mut tags = tags.to_vec();
    tags.sort_by_key(Tag::id);
    let (mut head, mut data) = ((tags.len() as u16).to_le_bytes().to_vec(), Vec::new());
    let data_at = at + 2 + tags.len() * 12 + 4;
    for tag in &tags {
        let (kind, count, mut value) = tag.data();
        head.extend(tag.id().to_le_bytes());
        head.extend(kind.to_le_bytes());
        head.extend((count as u32).to_le_bytes());
        if value.len() <= 4 { value.resize(4, 0); head.extend(value); continue; }
        head.extend(((data_at + data.len()) as u32).to_le_bytes());
        data.extend(value);
        if data.len() % 2 == 1 { data.push(0); }
    }
    head.extend([0; 4]);
    head.extend(data);
    head
}

pub fn maker_note(tags: &[Tag]) -> Vec<u8> { [&b"FUJIFILM"[..], &12u32.to_le_bytes(), &table(12, tags)].concat() }

fn stamp(taken: Moment) -> String { format!("{:04}:{:02}:{:02} {:02}:{:02}:{:02}", taken.year, taken.month, taken.day, taken.hour, taken.minute, taken.second) }

pub fn exif(note: Option<&[u8]>, taken: Moment, orientation: u16, iso: u16) -> Vec<u8> {
    let stamp = stamp(taken);
    let isos = [iso];
    let mut exif = vec![Ratio(0x829A, 1, 250), Ratio(0x829D, 28, 10), Short(0x8827, &isos), Text(0x9003, &stamp), Ratio(0x920A, 230, 10), Text(0xA434, "XF23mmF2.8 R WR")];
    if let Some(note) = note { exif.push(Raw(0x927C, note)); }
    let main = |at: i32| table(8, &[Text(0x010F, "FUJIFILM"), Text(0x0110, "X-E5"), Short(0x0112, &[orientation]), Text(0x0132, &stamp), Long(0x8769, &[at])]);
    let at = 8 + main(0).len();
    [&b"II*\0"[..], &8u32.to_le_bytes(), &main(at as i32), &table(at, &exif)].concat()
}

pub fn with_exif(jpeg: &[u8], tiff: &[u8]) -> Vec<u8> {
    [&[0xFF, 0xD8, 0xFF, 0xE1][..], &((tiff.len() + 8) as u16).to_be_bytes(), b"Exif\0\0", tiff, &jpeg[2..]].concat()
}

pub fn raf(jpeg: &[u8], raw: usize) -> Vec<u8> {
    let mut header = [0u8; 148];
    header[..32].copy_from_slice(b"FUJIFILMCCD-RAW 0201FF000000X-E5");
    header[84..88].copy_from_slice(&148u32.to_be_bytes());
    header[88..92].copy_from_slice(&(jpeg.len() as u32).to_be_bytes());
    let mut random = Random(7);
    [&header[..], jpeg, &(0..raw).map(|_| random.next(256) as u8).collect::<Vec<_>>()].concat()
}

/// A video as an X-E5 writes it: a long index first, with a small picture and the shooting details at its end, then the film itself.
pub fn movie(picture: &[u8], note: &[u8], taken: Moment, film_first: bool) -> Vec<u8> {
    fn part(kind: &[u8; 4], inside: &[&[u8]]) -> Vec<u8> { let body = inside.concat(); [&((body.len() + 8) as u32).to_be_bytes()[..], kind, &body].concat() }
    let stamp = stamp(taken);
    let main = |exif: usize, at: usize| table(0, &[Text(0x010F, "FUJIFILM"), Text(0x0110, "X-E5"), Long(0x0201, &[at as i32]), Long(0x0202, &[picture.len() as i32]), Long(0x8769, &[exif as i32])]);
    let start = main(0, 0).len();
    let details = table(start, &[Ratio(0x829A, 1, 50), Ratio(0x829D, 28, 10), Short(0x8827, &[320]), Text(0x9003, &stamp), Raw(0x927C, note)]);
    let tags = [&[0; 16][..], &main(start, start + details.len()), &details, picture].concat();
    let index = part(b"moov", &[&part(b"mvhd", &[&[0; 100]]), &part(b"trak", &[&vec![0; 300_000]]), &part(b"udta", &[&part(b"\xA9fmt", &[&[0; 18]]), &part(b"MVTG", &[&tags]), &part(b"free", &[&[0; 500]])])]);
    let (film, kind) = (part(b"mdat", &[&vec![0; 2_000_000]]), part(b"ftyp", &[&[0; 12]]));
    if film_first { [kind, film, index].concat() } else { [kind, index, film].concat() }
}

pub const RECIPES: &[(&str, &[Tag])] = &[
    ("Classic Chrome", &[Short(0x1001, &[0x82]), Short(0x1002, &[0x100]), SLong(0x100A, &[40, -100]), Short(0x1003, &[0x100]), Short(0x100E, &[0x2E0]), SLong(0x100F, &[-2000]),
        SLong(0x1040, &[24]), SLong(0x1041, &[-16]), SLong(0x1047, &[32]), SLong(0x1048, &[64]), Short(0x104C, &[16]), SLong(0x104E, &[32]), Short(0x1401, &[0x600]), Short(0x1402, &[1]), Short(0x1403, &[400])]),
    ("Reala Ace", &[Short(0x1001, &[3]), Short(0x1002, &[0]), SLong(0x100A, &[0, 0]), Short(0x1003, &[0]), Short(0x100E, &[0]), SLong(0x100F, &[0]),
        SLong(0x1040, &[0]), SLong(0x1041, &[0]), SLong(0x1047, &[0]), SLong(0x1048, &[0]), Short(0x104C, &[0]), SLong(0x104E, &[0]), Short(0x1401, &[0xB00]), Short(0x1402, &[0]), Short(0x140B, &[200])]),
    ("Acros + R filter", &[Short(0x1001, &[0x84]), Short(0x1002, &[0xFF0]), Short(0x1005, &[5200]), SLong(0x100A, &[0, 0]), Short(0x1003, &[0x501]), Short(0x100E, &[0x200]), SLong(0x100F, &[3000]),
        SLong(0x1040, &[-48]), SLong(0x1041, &[-32]), SLong(0x1047, &[64]), SLong(0x1048, &[0]), SByte(0x1049, -2), SByte(0x104B, 3), Short(0x104C, &[32]), SLong(0x104E, &[0]), Short(0x1401, &[0]), Short(0x1444, &[0]), Short(0x1445, &[2])]),
    ("Nostalgic Neg.", &[Short(0x1001, &[2]), Short(0x1002, &[2]), SLong(0x100A, &[60, -80]), Short(0x1003, &[0x0C0]), Short(0x100E, &[0x2E0]), SLong(0x1040, &[16]), SLong(0x1041, &[8]), SLong(0x1047, &[32]), Short(0x104C, &[32]),
        SLong(0x1048, &[32]), SLong(0x104E, &[64]), Short(0x1401, &[0xA00]), Short(0x1402, &[0x100])]),
    ("Velvia", &[Short(0x1001, &[4]), Short(0x1002, &[0x200]), SLong(0x100A, &[0, 0]), Short(0x1003, &[0x0E0]), Short(0x1401, &[0x200]), Short(0x1402, &[0x200])]),
    ("Classic Neg.", &[Short(0x1001, &[3]), Short(0x1002, &[0x400]), SLong(0x100A, &[-20, 20]), Short(0x1003, &[0x180]), Short(0x1401, &[0x800]), Short(0x1402, &[0x201])]),
    ("Provia", &[Short(0x1001, &[3]), Short(0x1002, &[0]), Short(0x1003, &[0]), Short(0x1401, &[0]), Short(0x1402, &[0])]),
    ("Eterna", &[Short(0x1001, &[0]), Short(0x1002, &[1]), Short(0x1003, &[0x4E0]), Short(0x1401, &[0x700]), Short(0x1402, &[0x100])]),
];

/// A small invented landscape, so the window can be judged with something like photos in it.
pub fn landscape(seed: u64, w: u32, h: u32) -> Pixels {
    const LOOKS: [[u32; 4]; 6] = [
        [0x3E6E97, 0xE9C9A0, 0x4C6A72, 0x26352F], [0x7D93A6, 0xF0DFC8, 0x7F8F7A, 0x3F4A35], [0x1E2A44, 0xE2794B, 0x3B3448, 0x15151F],
        [0xA9C4D0, 0xEEF1EC, 0x8FA7A0, 0x5B7350], [0x56423D, 0xDDAE6B, 0x7A5138, 0x2E211C], [0x6E8FB0, 0xD9E2E5, 0xC4B59A, 0x927A58],
    ];
    let mut random = Random(seed);
    let [sky, low, far, near] = LOOKS[random.next(6)];
    let mix = |a: u32, b: u32, part: f32| [0, 8, 16].map(|shift| { let (a, b) = ((a >> shift & 255) as f32, (b >> shift & 255) as f32); a + (b - a) * part });
    let (width, height) = (w as f32, h as f32);
    let sun = (width * (0.2 + random.part() * 0.6), height * (0.2 + random.part() * 0.3), height * 0.05);
    let phases = [random.part() * 6.0, random.part() * 6.0, random.part() * 6.0];
    let mut data = vec![255u8; (w * h * 4) as usize];
    let hills: Vec<[f32; 3]> = (0..w).map(|x| { let x = x as f32 * 1500.0 / width; std::array::from_fn(|i| height * (0.52 + i as f32 * 0.15) + ((x / 170.0 + phases[i]).sin() * 34.0 + (x / 61.0 + phases[i] * 2.0).sin() * 13.0) * height / 1000.0) }).collect();
    for y in 0..h {
        let line = mix(sky, low, y as f32 / height);
        for x in 0..w {
            let mut point = line;
            let away = sun.2 - ((x as f32 - sun.0).powi(2) + (y as f32 - sun.1).powi(2)).sqrt();
            if away > -1.0 { let light = 0.82 * (away + 1.0).min(1.0); for (part, bright) in point.iter_mut().zip([220.0, 243.0, 255.0]) { *part += (bright - *part) * light; } }
            for (i, hill) in hills[x as usize].iter().enumerate() {
                let part = (y as f32 - hill + 0.5).clamp(0.0, 1.0);
                if part > 0.0 { let color = mix(far, near, i as f32 / 2.0); for (old, new) in point.iter_mut().zip(color) { *old += (new - *old) * part; } }
            }
            let at = ((y * w + x) * 4) as usize;
            for i in 0..3 { data[at + i] = point[i] as u8; }
        }
    }
    Pixels { w, h, data }
}

pub fn picture(seed: u64, w: u32, h: u32) -> Vec<u8> { kit::system::start_com(); landscape(seed, w, h).jpeg(0.88).unwrap() }

/// Says when a folder was created.
pub fn created(folder: &str, time: Ticks) {
    use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
    let time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_nanos((time - crate::time::read("1970-01-01T00:00:00Z").unwrap()) as u64 * 100);
    // Windows only opens folders for those who say that they know what they do.
    std::fs::OpenOptions::new().write(true).custom_flags(0x0200_0000).open(folder).unwrap().set_times(std::fs::FileTimes::new().set_created(time)).unwrap();
}

/// Three days in Kyoto: 14 photos, and 16 more in the folders inside. Returns the folder.
pub fn trip(work: &str) -> String {
    // Drawing them takes a while, so every check gets a copy of the same ones.
    static DRAWN: std::sync::OnceLock<Vec<(String, Vec<u8>, Ticks)>> = std::sync::OnceLock::new();
    let drawn = DRAWN.get_or_init(|| std::thread::scope(|threads| {
        let one = |i: usize| {
            let folder = match i { 0..14 => "", 14..20 => "Temples\\", 20..23 => "Old town\\", 23..25 => "Snow\\Morning\\", _ => "Prints\\" };
            let minutes = 17 * 60 - i as u32 * 7;
            let taken = Moment { year: 2026, month: 12, day: if i < 6 { 26 } else { 24 }, hour: minutes / 60, minute: minutes % 60, second: 0 };
            let jpeg = with_exif(&picture(i as u64 + 3, 1500, 1000), &exif(Some(&maker_note(RECIPES[(i * 5 + i / 4) % 8].1)), taken, if i == 4 { 6 } else { 1 }, 125 << (i % 5)));
            let name = format!("{folder}DSCF{}", 2146 - i);
            // The same time on the clock here, wherever that is.
            let time = crate::time::read(&format!("2026-12-{:02}T{:02}:{:02}:00Z", taken.day, taken.hour, taken.minute)).unwrap();
            let there = crate::time::local(time);
            let ahead = (there.day as i64 - taken.day as i64) * 1440 + (there.hour * 60 + there.minute) as i64 - minutes as i64;
            let time = time - ahead * 600_000_000;
            let raw = i.is_multiple_of(3).then(|| (format!("{name}.RAF"), raf(&jpeg, 400_000), time));
            [Some((format!("{name}.JPG"), jpeg, time)), raw]
        };
        let making: Vec<_> = (0..30).map(|i| threads.spawn(move || one(i))).collect();
        making.into_iter().flat_map(|one| one.join().unwrap()).flatten().collect()
    }));
    let home = join(work, "Winter in Kyoto");
    for (name, data, time) in drawn { put(&home, name, Some(data), Some(*time)); }
    std::fs::create_dir_all(join(&home, "Empty")).unwrap();
    home
}

/// Who is in the drawn photos of `family`: five people, six times each, and then several of them at once.
pub fn who_is_in(photo: usize) -> &'static [usize] {
    match photo { 0..6 => &[0], 6..12 => &[1], 12..18 => &[2], 18..24 => &[3], 24..30 => &[4], 30 => &[0, 1], 31 => &[0, 2], 32 => &[1, 2, 3], 33 => &[3, 4], 34 => &[0, 1, 4], _ => &[] }
}

/// 36 photos of people who don't exist, all of them drawn. The first one is DSCF3000. Returns their folder.
pub fn family(work: &str) -> String {
    const ALL: &[u8] = include_bytes!("../samples/people.jpg");
    static DRAWN: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
    let folder = join(work, "Family");
    let drawn = DRAWN.get_or_init(|| {
        kit::system::start_com();
        let sheet = crate::pictures::upright(&crate::media::describe(&put(work, "sheet.jpg", Some(ALL), None)).unwrap(), 0, 4096).unwrap();
        std::fs::remove_file(join(work, "sheet.jpg")).unwrap();
        let (w, h) = (sheet.w as usize / 6, sheet.h as usize / 6);
        std::thread::scope(|threads| {
            let making: Vec<_> = (0..36).map(|i| { let sheet = &sheet; threads.spawn(move || {
                kit::system::start_com();
                // Each is cut out and made three times as large, softly, with a little noise as every camera has it.
                let mut random = Random(i as u64 + 1);
                let (left, top) = (i % 6 * w, i / 6 * h);
                let point = |x: usize, y: usize, part: usize| sheet.data[((top + y.min(h - 1)) * sheet.w as usize + left + x.min(w - 1)) * 4 + part] as usize;
                let mut data = Vec::with_capacity(w * h * 36);
                for y in 0..h * 3 { for x in 0..w * 3 {
                    let noise = random.next(4) + random.next(4);
                    for part in 0..4 {
                    let ((x, right), (y, below)) = ((x / 3, x % 3), (y / 3, y % 3));
                    let line = |y: usize| point(x, y, part) * (3 - right) + point(x + 1, y, part) * right;
                    data.push(((line(y) * (3 - below) + line(y + 1) * below) / 9 + noise).saturating_sub(3).min(255) as u8);
                } } }
                Pixels { w: w as u32 * 3, h: h as u32 * 3, data }.jpeg(0.88).unwrap()
            }) }).collect();
            making.into_iter().map(|one| one.join().unwrap()).collect()
        })
    });
    let start = crate::time::read("2026-11-02T10:00:00Z").unwrap();
    for (i, data) in drawn.iter().enumerate() { put(&folder, &format!("DSCF{}.JPG", 3000 + i), Some(data), Some(start + i as i64 * 600_000_000)); }
    folder
}

/// A real video of two landscapes, one second each, with a quiet tone. Windows makes it.
pub fn video(folder: &str, name: &str, taken: Option<Ticks>) -> String {
    use kit::windows::Foundation::TimeSpan;
    use kit::windows::Media::Editing::{BackgroundAudioTrack, MediaClip, MediaComposition};
    use kit::windows::Storage::StorageFile;
    use kit::windows::core::HSTRING;
    kit::system::start_com();
    let parts = join(folder, "parts");
    let open = |path: String| StorageFile::GetFileFromPathAsync(&HSTRING::from(path)).unwrap().join().unwrap();
    let film = MediaComposition::new().unwrap();
    for seed in [3, 8] {
        let still = open(put(&parts, &format!("{seed}.jpg"), Some(&picture(seed, 640, 360)), None));
        film.Clips().unwrap().Append(&MediaClip::CreateFromImageFileAsync(&still, TimeSpan { Duration: 10_000_000 }).unwrap().join().unwrap()).unwrap();
    }
    let tone: Vec<u8> = (0..88_200).flat_map(|i| (((i as f32 * 0.0627).sin() * 900.0) as i16).to_le_bytes()).collect();
    let wave = [&b"RIFF"[..], &(tone.len() as u32 + 36).to_le_bytes(), b"WAVEfmt ", &16u32.to_le_bytes(), &1u16.to_le_bytes(), &1u16.to_le_bytes(), &44_100u32.to_le_bytes(), &88_200u32.to_le_bytes(),
        &2u16.to_le_bytes(), &16u16.to_le_bytes(), b"data", &(tone.len() as u32).to_le_bytes(), &tone].concat();
    film.BackgroundAudioTracks().unwrap().Append(&BackgroundAudioTrack::CreateFromFileAsync(&open(put(&parts, "tone.wav", Some(&wave), None))).unwrap().join().unwrap()).unwrap();
    let to = open(put(folder, name, Some(&[]), None));
    film.RenderToFileAsync(&to).unwrap().join().unwrap();
    std::fs::remove_dir_all(parts).unwrap();
    let path = join(folder, name);
    if taken.is_some() { let data = std::fs::read(&path).unwrap(); put(folder, name, Some(&data), taken); }
    path
}

/// Writes into a video that it has to be shown a quarter turn to the right, as a phone held upright does.
pub fn lay_on_its_side(path: &str) {
    let mut data = std::fs::read(path).unwrap();
    let tracks: Vec<usize> = data.windows(4).enumerate().filter(|(_, word)| *word == b"tkhd").map(|(at, _)| at).collect();
    for at in tracks {
        let matrix = at + 4 + if data[at + 4] == 1 { 52 } else { 40 };
        for (i, value) in [0i32, 0x10000, 0, -0x10000, 0, 0].into_iter().enumerate() { data[matrix + i * 4..][..4].copy_from_slice(&value.to_be_bytes()); }
    }
    std::fs::write(path, data).unwrap();
}

/// A tiny GIF of three pictures, 8 by 4: all red, then five green points on top, which go again, then four blue ones in the corner.
pub const MOVING: &[u8] = &[71, 73, 70, 56, 57, 97, 8, 0, 4, 0, 129, 0, 0, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 33, 255, 11, 78, 69, 84, 83, 67, 65, 80, 69, 50, 46, 48, 3, 1, 0, 0, 0, 33, 249, 4, 4, 5, 0, 0, 0, 44, 0, 0, 0, 0, 8, 0, 4, 0, 0, 2, 19, 76, 152, 48, 97, 194, 132, 9, 19, 38, 76, 152, 48, 97, 194, 132, 9, 19, 38, 5, 0, 33, 249, 4, 13, 20, 0, 0, 0, 44, 2, 0, 1, 0, 3, 0, 2, 0, 0, 2, 4, 20, 40, 81, 42, 0, 33, 249, 4, 8, 0, 0, 0, 0, 44, 6, 0, 2, 0, 2, 0, 2, 0, 0, 2, 3, 220, 184, 21, 0, 59];
