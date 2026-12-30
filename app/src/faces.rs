//! Finds the faces in a photo and says what each of them looks like, in numbers that are close to each other for the same person.
//! Two small networks do that. Windows itself runs them, on this PC and without the internet.

use kit::Pixels;
use kit::windows::AI::MachineLearning::*;
use kit::windows::Win32::System::WinRT::ML::ILearningModelSessionOptionsNative;
use kit::windows::core::{HSTRING, Interface, Result};

/// The networks, as files beside the app. See THIRD-PARTY.txt.
pub const FINDS: &str = "face_detection_yunet_2023mar.onnx";
pub const KNOWS: &str = "face_recognition_sface_2021dec.onnx";

/// Photos are looked at in this size. Larger ones have nothing more to say about a face.
pub const SIDE: u32 = 2048;
/// What the first network takes, and the size of the squares it divides that into.
const PAGE: usize = 640;
const STEPS: [usize; 3] = [8, 16, 32];
/// What the second one takes, and where it wants the eyes, the nose and the corners of the mouth to be.
const FACE: usize = 112;
const POINTS: [(f32, f32); 5] = [(38.2946, 51.6963), (73.5318, 51.5014), (56.0252, 71.7366), (41.5493, 92.3655), (70.7299, 92.2041)];
/// How sure the first network has to be, and how much of the shorter side of a photo a face takes at least. Anybody smaller is only passing by.
const SURE: f32 = 0.75;
const SMALLEST: f32 = 0.028;

/// What a face looks like, as numbers whose squares add up to `ONE` squared.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look(pub [i8; 128]);
const ONE: f32 = 300.0;

impl Look {
    pub fn of(numbers: &[f32]) -> Look {
        let length = numbers.iter().map(|number| number * number).sum::<f32>().sqrt().max(1e-6);
        let mut look = [0; 128];
        for (to, from) in look.iter_mut().zip(numbers) { *to = (from / length * ONE).round().clamp(-127.0, 127.0) as i8; }
        Look(look)
    }

    /// 1 for the same face, around 0 for two people.
    pub fn like(&self, other: &Look) -> f32 { self.0.iter().zip(&other.0).map(|(one, other)| *one as i32 * *other as i32).sum::<i32>() as f32 / (ONE * ONE) }
}

/// A face, with its place as parts of the upright photo, from 0 to 1.
#[derive(Clone, PartialEq, Debug)]
pub struct Face { pub x: f32, pub y: f32, pub w: f32, pub h: f32, pub look: Look, pub good: f32 }

/// A place where a face seems to be, in points of the photo.
#[derive(Clone, Copy, Debug)]
struct Spot { x: f32, y: f32, w: f32, h: f32, points: [(f32, f32); 5], sure: f32 }

impl Spot {
    fn overlap(&self, other: &Spot) -> f32 {
        let w = (self.x + self.w).min(other.x + other.w) - self.x.max(other.x);
        let h = (self.y + self.h).min(other.y + other.h) - self.y.max(other.y);
        let both = w.max(0.0) * h.max(0.0);
        both / (self.w * self.h + other.w * other.h - both).max(1.0)
    }
}

/// The two networks, ready to work. Each thread needs its own.
pub struct Finder { finds: LearningModelSession, knows: LearningModelSession }

fn open(path: &str) -> Result<LearningModelSession> {
    let model = LearningModel::LoadFromFilePath(&HSTRING::from(path))?;
    let options = LearningModelSessionOptions::new()?;
    options.SetCloseModelOnSessionCreation(true)?;
    // On the thread that asks, which has a low priority, and on no other.
    // SAFETY: a plain call. An older Windows doesn't know it.
    if let Ok(native) = options.cast::<ILearningModelSessionOptionsNative>() { unsafe { let _ = native.SetIntraOpNumThreadsOverride(1); } }
    LearningModelSession::CreateFromModelOnDeviceWithSessionOptions(&model, &LearningModelDevice::Create(LearningModelDeviceKind::Cpu)?, &options)
}

/// Gives a network a picture and returns what it says under these names.
fn ask(session: &LearningModelSession, input: &str, shape: &[i64], data: &[f32], outputs: &[String]) -> Result<Vec<Vec<f32>>> {
    let binding = LearningModelBinding::CreateFromSession(session)?;
    binding.Bind(&HSTRING::from(input), &TensorFloat::CreateFromShapeArrayAndDataArray(shape, data)?)?;
    let said = session.Evaluate(&binding, &HSTRING::new())?.Outputs()?;
    outputs.iter().map(|name| {
        let numbers = said.Lookup(&HSTRING::from(name))?.cast::<TensorFloat>()?.GetAsVectorView()?;
        let mut all = vec![0.0; numbers.Size()? as usize];
        numbers.GetMany(0, &mut all)?;
        Ok(all)
    }).collect()
}

impl Finder {
    /// Opens the networks in this folder. Takes about a sixth of a second.
    pub fn open(folder: &str) -> Result<Finder> { Ok(Finder { finds: open(&crate::media::join(folder, FINDS))?, knows: open(&crate::media::join(folder, KNOWS))? }) }

    /// All faces in an upright photo that are large and clear enough to be recognized, the largest first.
    pub fn faces(&self, photo: &Pixels) -> Result<Vec<Face>> {
        // The network knows faces of up to half its page. Closer ones it only finds in a smaller picture.
        let mut spots = self.spots(photo, PAGE)?;
        spots.extend(self.spots(photo, PAGE * 3 / 8)?);
        spots.sort_by(|one, other| other.sure.total_cmp(&one.sure));
        let mut kept: Vec<Spot> = Vec::new();
        for spot in spots { if kept.iter().all(|other| other.overlap(&spot) < 0.3) { kept.push(spot); } }
        kept.retain(|spot| spot.w.min(spot.h) >= SMALLEST * photo.w.min(photo.h) as f32 && spot.w >= 24.0);
        kept.sort_by(|one, other| (other.w * other.h).total_cmp(&(one.w * one.h)));
        kept.iter().map(|spot| {
            let (w, h) = (photo.w as f32, photo.h as f32);
            Ok(Face { x: spot.x / w, y: spot.y / h, w: spot.w / w, h: spot.h / h, look: self.look(photo, spot)?, good: goodness(spot) })
        }).collect()
    }

    /// Where faces seem to be, looking at the photo with its longer side this long.
    fn spots(&self, photo: &Pixels, side: usize) -> Result<Vec<Spot>> {
        let scale = (side as f32 / photo.w.max(photo.h).max(1) as f32).min(1.0);
        let (w, h) = (((photo.w as f32 * scale) as usize).clamp(1, PAGE), ((photo.h as f32 * scale) as usize).clamp(1, PAGE));
        let small = shrunk(photo, w, h);
        let mut page = vec![0.0f32; 3 * PAGE * PAGE];
        for color in 0..3 { for y in 0..h { for x in 0..w { page[(color * PAGE + y) * PAGE + x] = small[(y * w + x) * 3 + color]; } } }
        let names: Vec<String> = ["cls", "obj", "bbox", "kps"].iter().flat_map(|name| STEPS.map(|step| format!("{name}_{step}"))).collect();
        let said = ask(&self.finds, "input", &[1, 3, PAGE as i64, PAGE as i64], &page, &names)?;
        let mut spots = Vec::new();
        for (at, step) in STEPS.into_iter().enumerate() {
            let (is_face, is_thing, boxes, points) = (&said[at], &said[3 + at], &said[6 + at], &said[9 + at]);
            let (across, size) = (PAGE / step, step as f32);
            for i in 0..across * across {
                let sure = (is_face[i].clamp(0.0, 1.0) * is_thing[i].clamp(0.0, 1.0)).sqrt();
                if sure < SURE { continue; }
                let (column, row) = ((i % across) as f32, (i / across) as f32);
                let one = &boxes[i * 4..][..4];
                let (w, h) = (one[2].exp() * size / scale, one[3].exp() * size / scale);
                let (x, y) = ((column + one[0]) * size / scale - w / 2.0, (row + one[1]) * size / scale - h / 2.0);
                let points = std::array::from_fn(|n| ((points[i * 10 + n * 2] + column) * size / scale, (points[i * 10 + n * 2 + 1] + row) * size / scale));
                spots.push(Spot { x, y, w, h, points, sure });
            }
        }
        Ok(spots)
    }

    /// What this face looks like. Its mirror image is looked at, too, because that makes no difference to who it is.
    fn look(&self, photo: &Pixels, spot: &Spot) -> Result<Look> {
        let face = upright(photo, &spot.points);
        let mut all = vec![0.0f32; 128];
        for mirrored in [false, true] {
            let mut data = vec![0.0f32; 3 * FACE * FACE];
            for y in 0..FACE { for x in 0..FACE {
                let from = &face[(y * FACE + if mirrored { FACE - 1 - x } else { x }) * 3..][..3];
                // This network takes red first, unlike the other one.
                for color in 0..3 { data[(color * FACE + y) * FACE + x] = from[2 - color]; }
            } }
            let said = ask(&self.knows, "data", &[1, 3, FACE as i64, FACE as i64], &data, &["fc1".into()])?;
            for (sum, number) in all.iter_mut().zip(&said[0]) { *sum += number; }
        }
        Ok(Look::of(&all))
    }
}

/// How well a face shows who it is: large, clear and seen from the front, from 0 to 1. The best one stands for its person.
fn goodness(spot: &Spot) -> f32 {
    let [left, right, nose, ..] = spot.points;
    let eyes = (right.0 - left.0).hypot(right.1 - left.1).max(1.0);
    // From the front, the nose is in the middle between the eyes.
    let aside = (((nose.0 - (left.0 + right.0) / 2.0) * (right.0 - left.0) + (nose.1 - (left.1 + right.1) / 2.0) * (right.1 - left.1)) / (eyes * eyes)).abs();
    let front = (1.0 - aside * 1.6).clamp(0.1, 1.0) * (eyes / spot.w.max(1.0) / 0.4).clamp(0.3, 1.0);
    spot.sure * front * (spot.w / 220.0).clamp(0.15, 1.0)
}

/// A smaller picture, three colors a point. Every point is the middle of all it stands for.
fn shrunk(photo: &Pixels, w: usize, h: usize) -> Vec<f32> {
    let (from_w, from_h) = (photo.w as usize, photo.h as usize);
    // How much of which points goes into each new one, along one side.
    let parts = |from: usize, to: usize| -> Vec<(usize, Vec<f32>)> {
        let step = from as f32 / to as f32;
        (0..to).map(|at| {
            let (start, end) = (at as f32 * step, ((at + 1) as f32 * step).min(from as f32));
            let first = (start as usize).min(from - 1);
            let last = ((end.ceil() as usize).max(first + 1)).min(from);
            let mut shares: Vec<f32> = (first..last).map(|one| (end.min(one as f32 + 1.0) - start.max(one as f32)).max(1e-3)).collect();
            let all: f32 = shares.iter().sum();
            for share in &mut shares { *share /= all; }
            (first, shares)
        }).collect()
    };
    let (columns, rows) = (parts(from_w, w), parts(from_h, h));
    let mut small = vec![0.0f32; w * h * 3];
    let mut line = vec![0.0f32; w * 3];
    for (y, (first, shares)) in rows.iter().enumerate() {
        for (n, down) in shares.iter().enumerate() {
            let row = &photo.data[(first + n) * from_w * 4..][..from_w * 4];
            for (x, (first, shares)) in columns.iter().enumerate() {
                let mut sum = [0.0f32; 3];
                for (point, share) in row[first * 4..].as_chunks::<4>().0.iter().zip(shares) { for color in 0..3 { sum[color] += point[color] as f32 * share; } }
                line[x * 3..x * 3 + 3].copy_from_slice(&sum);
            }
            for (to, from) in small[y * w * 3..][..w * 3].iter_mut().zip(&line) { *to += from * down; }
        }
    }
    small
}

/// Turns, moves and resizes a face so that its eyes, nose and mouth are where the network wants them. Three colors a point.
fn upright(photo: &Pixels, points: &[(f32, f32); 5]) -> Vec<f32> {
    // The best way from the wanted places to those in the photo: x' = a x - b y + c, y' = b x + a y + d.
    let middle = |points: &[(f32, f32); 5]| (points.iter().map(|point| point.0).sum::<f32>() / 5.0, points.iter().map(|point| point.1).sum::<f32>() / 5.0);
    let (from, to) = (middle(&POINTS), middle(points));
    let (mut along, mut across, mut size) = (0.0, 0.0, 0.0);
    for (wanted, there) in POINTS.iter().zip(points) {
        let (x, y, u, v) = (wanted.0 - from.0, wanted.1 - from.1, there.0 - to.0, there.1 - to.1);
        (along, across, size) = (along + x * u + y * v, across + x * v - y * u, size + x * x + y * y);
    }
    let (a, b) = (along / size, across / size);
    // Several places for each point where the face is larger than what comes out, so that nothing flickers between them.
    let many = (a.hypot(b).ceil() as usize).clamp(1, 8);
    let (w, h) = (photo.w as i32, photo.h as i32);
    let point = |x: i32, y: i32| -> [f32; 3] {
        if x < 0 || y < 0 || x >= w || y >= h { return [0.0; 3]; }
        let at = (y as usize * w as usize + x as usize) * 4;
        [photo.data[at] as f32, photo.data[at + 1] as f32, photo.data[at + 2] as f32]
    };
    let mut face = vec![0.0f32; FACE * FACE * 3];
    for row in 0..FACE { for column in 0..FACE {
        let mut sum = [0.0f32; 3];
        for n in 0..many * many {
            let part = |n: usize| (n as f32 + 0.5) / many as f32 - 0.5;
            let (x, y) = (column as f32 + part(n % many) - from.0, row as f32 + part(n / many) - from.1);
            let (x, y) = (a * x - b * y + to.0, b * x + a * y + to.1);
            let (left, top) = (x.floor(), y.floor());
            let (right, down) = (x - left, y - top);
            for (dx, dy, share) in [(0, 0, (1.0 - right) * (1.0 - down)), (1, 0, right * (1.0 - down)), (0, 1, (1.0 - right) * down), (1, 1, right * down)] {
                let color = point(left as i32 + dx, top as i32 + dy);
                for n in 0..3 { sum[n] += color[n] * share; }
            }
        }
        for n in 0..3 { face[(row * FACE + column) * 3 + n] = sum[n] / (many * many) as f32; }
    } }
    face
}
