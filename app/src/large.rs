//! The large view: one photo at a time, which slides over to the next, and plays if it is a video.

use crate::app::{App, Glide, Tile, Timer};
use crate::desk::{Large, Post};
use crate::film::{Film, News};
use crate::pictures::{Loaded, Shape};
use kit::{Canvas, Picture, Pixels, Rect};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

// How many times larger: a double click, the most there is, and one notch of the mouse wheel.
const CLOSER: f32 = 3.0;
const CLOSEST: f32 = 8.0;
const NOTCH: f32 = 1.25;
const KEPT: usize = 5;
/// How long a photo of a slideshow stays, in milliseconds.
pub const SLIDE: u64 = 4000;
/// How long the mouse must be still in full screen until everything but the photo goes away.
const STILL: u64 = 2500;

/// A picture on its way somewhere, with how it is turned.
#[derive(Clone)]
pub struct Shown { pub picture: Picture, pub turn: u8, pub size: Option<(u32, u32)> }

pub struct Preview { pub id: u32, pub shape: Shape, pub picture: Picture, frames: Vec<(Pixels, u32)> }

/// A photo that moves: whose it is, which of its pictures is shown, and until when.
struct Tape { id: u32, at: usize, until: Instant, picture: Picture }

pub struct LargeView {
    pub open: bool,
    /// Where pictures go, and the whole black area around them. Known as soon as the window was drawn once.
    pub stage: Rect,
    pub scale: f32,
    /// In full screen, a photo may use all of it.
    pub whole: bool,
    tape: Option<Tape>,
    /// The newest first. Holds the photos on both sides, so that sliding shows them sharp right away.
    pub previews: VecDeque<Preview>,
    pub sharp: Option<Preview>,
    wanted_sharp: Option<(u32, Shape)>,
    failed: Vec<(u32, Shape)>,
    /// Pictures that still have to go to the graphics card.
    pub fresh: Vec<(u32, Shape, Loaded, bool)>,

    pub film: Option<Film>,
    pub film_path: Option<String>,
    pub broken: bool,
    films: u32,

    pub slide: Glide,
    pub before: Option<Shown>,
    pub after: Option<Shown>,
    stepped: Option<Instant>,

    // Where the photo is heading while it still glides there.
    pub size: f32,
    pub spot: (f32, f32),
    from: (f32, (f32, f32)),
    pub zoom: Glide,
    pub spin: Glide,

    hold: Option<(f32, f32)>,
    pub dragging: bool,
    drag: f32,
    spot_from: (f32, f32),
    trail: (f32, Instant),
    pace: f32,
    tilt: (f32, Option<Instant>, bool),
}

impl LargeView {
    pub fn new() -> LargeView {
        LargeView {
            open: false, stage: Rect::default(), scale: 1.0, whole: false, tape: None, previews: VecDeque::new(), sharp: None, wanted_sharp: None, failed: Vec::new(), fresh: Vec::new(),
            film: None, film_path: None, broken: false, films: 0, slide: Glide::at(0.0), before: None, after: None, stepped: None,
            size: 1.0, spot: (0.0, 0.0), from: (1.0, (0.0, 0.0)), zoom: Glide::at(1.0), spin: Glide::at(0.0),
            hold: None, dragging: false, drag: 0.0, spot_from: (0.0, 0.0), trail: (0.0, Instant::now()), pace: 0.0, tilt: (0.0, None, false),
        }
    }

    pub fn forget(&mut self) { self.previews.clear(); self.failed.clear(); self.fresh.clear(); (self.sharp, self.wanted_sharp, self.tape) = (None, None, None); }

    pub fn is_zoomed(&self) -> bool { self.size > 1.0 }
    pub fn is_playing(&self) -> bool { self.film.as_ref().is_some_and(|film| film.playing) }

    /// The part of the stage that a picture may use.
    pub fn area(&self) -> Rect { if self.whole { self.stage } else { self.stage.cut(24.0, 24.0, 24.0, 12.0) } }

    /// How far everything is moved to the side right now.
    pub fn offset(&self) -> f32 { if self.dragging && !self.is_zoomed() { self.drag } else { self.slide.now() } }

    /// How large the photo is right now, and how far it is moved.
    pub fn closer(&self) -> (f32, (f32, f32)) {
        let part = self.zoom.part();
        if part >= 1.0 { return (self.size, self.spot); }
        let between = |from: f32, to: f32| from + (to - from) * part;
        (between(self.from.0, self.size), (between(self.from.1.0, self.spot.0), between(self.from.1.1, self.spot.1)))
    }

    /// The size to load a photo in, so that it is just sharp on this screen.
    pub fn shape(&self, turn: u8) -> Shape {
        let area = self.area();
        let (w, h) = ((area.w * self.scale) as u32, (area.h * self.scale) as u32);
        if turn % 2 == 1 { Shape::Fit(h.max(1), w.max(1)) } else { Shape::Fit(w.max(1), h.max(1)) }
    }

    pub fn kept(&self, id: u32) -> Option<&Preview> { self.previews.iter().find(|kept| kept.id == id) }

    /// Puts what arrived on the graphics card.
    pub fn upload(&mut self, canvas: &Canvas) {
        for (id, shape, loaded, sharp) in std::mem::take(&mut self.fresh) {
            let Some(picture) = loaded.picture.and_then(|picture| canvas.upload(&picture).ok()) else { if !sharp { self.failed.push((id, shape)); } continue };
            let preview = Preview { id, shape, picture, frames: loaded.frames };
            if sharp { if self.is_zoomed() { self.sharp = Some(preview); } continue; }
            self.previews.retain(|kept| kept.id != id);
            self.previews.push_front(preview);
            self.previews.truncate(KEPT);
        }
    }

    /// Goes on with a photo that moves. Says in how many milliseconds its next picture is due, or none if it doesn't move.
    pub fn play_tape(&mut self, canvas: &Canvas, id: u32) -> Option<u64> {
        let Some(kept) = self.previews.iter().find(|kept| kept.id == id && !kept.frames.is_empty()) else { self.tape = None; return None };
        let (now, pause) = (Instant::now(), |at: usize| Duration::from_millis(kept.frames[at].1 as u64));
        if self.tape.as_ref().is_none_or(|tape| tape.id != id || tape.at >= kept.frames.len()) { self.tape = Some(Tape { id, at: 0, until: now + pause(0), picture: kept.picture.clone() }); }
        let tape = self.tape.as_mut()?;
        let before = tape.at;
        // After a longer break it goes on where it was.
        if now > tape.until + Duration::from_secs(1) { tape.until = now; }
        while tape.until <= now { tape.at = (tape.at + 1) % kept.frames.len(); tape.until += pause(tape.at); }
        if tape.at != before && let Ok(picture) = canvas.upload(&kept.frames[tape.at].0) { tape.picture = picture; }
        Some(tape.until.saturating_duration_since(now).as_millis() as u64)
    }

    /// Where a picture goes, with the whole of it in view.
    pub fn place(&self, canvas: &Canvas, shown: &Shown) -> Rect {
        let turned = |(w, h): (u32, u32)| if shown.turn % 2 == 1 { (h, w) } else { (w, h) };
        let made = canvas.whole_place(turned((shown.picture.w, shown.picture.h)), self.area());
        // A thumbnail is rounded to whole points, which would make the photo jump a little once the real one arrives.
        let Some((w, h)) = shown.size.map(turned).filter(|_| (made.w * self.scale - turned((shown.picture.w, shown.picture.h)).0 as f32).abs() > 1.5) else { return made };
        self.area().fit(w as f32, h as f32)
    }
}

/// Fits a place to a photo of this size, however it is turned.
fn lying(area: Rect, (w, h): (u32, u32), turn: u8) -> Rect { if turn % 2 == 1 { area.fit(h as f32, w as f32) } else { area.fit(w as f32, h as f32) } }

pub fn clock(seconds: f64) -> String {
    let all = seconds.max(0.0) as u64;
    if all >= 3600 { format!("{}:{:02}:{:02}", all / 3600, all / 60 % 60, all % 60) } else { format!("{}:{:02}", all / 60, all % 60) }
}

impl App {
    pub fn show_large(&mut self) {
        if self.large.open || self.chosen().is_none() { return; }
        self.large.open = true;
        self.find_film();
        self.want_large();
        self.focus = crate::app::Focus::Sheet;
        self.dirty = true;
    }

    /// Back to the sheet. The cross, Esc, Enter, a click beside the picture and a mouse's back button do it with `put_away`.
    pub fn close_large(&mut self) {
        if !self.large.open { return; }
        (self.large.hold, self.large.dragging) = (None, false);
        self.close_film();
        self.stop_slide();
        self.unzoom(false);
        (self.large.open, self.large.tape) = (false, None);
        self.set_full(false);
        self.want_large();
        self.dirty = true;
    }

    // ---- Full screen ----

    /// Only the photo, on the whole screen, or back into the window. From the sheet, the chosen photo opens.
    pub fn set_full(&mut self, full: bool) {
        if full && !self.large.open {
            if self.chosen().is_none() && let Some(&first) = self.tiles.iter().find(|tile| matches!(tile, Tile::Photo(_))) { self.choose(first, true); }
            self.show_large();
            if !self.large.open { return; }
        }
        if self.full == full { return; }
        if !full { self.stop_slides(); }
        self.full = full;
        self.unzoom(false);
        self.stir();
        self.hide_tip();
        self.dirty = true;
    }

    /// The mouse moved, so the buttons are there again for a while.
    pub fn stir(&mut self) {
        if self.quiet { self.quiet = false; self.dirty = true; }
        if self.full { self.set(Timer::Rest, STILL); } else { self.cancel(Timer::Rest); }
    }

    /// The mouse was still for a while.
    pub fn rest(&mut self) {
        if !self.full { return; }
        if self.menu.is_some() || self.ask.is_some() || self.grab.is_some() { return self.set(Timer::Rest, STILL); }
        self.hide_tip();
        self.quiet = true;
    }

    /// Shows one photo after the other in full screen, beginning with the chosen one.
    pub fn start_slides(&mut self) {
        self.set_full(true);
        if !self.full { return; }
        self.slides = true;
        self.set(Timer::Slides, SLIDE);
        self.stir();
        self.dirty = true;
    }

    /// Stays with the photo that is shown.
    pub fn stop_slides(&mut self) {
        if !self.slides { return; }
        self.slides = false;
        self.cancel(Timer::Slides);
        self.dirty = true;
    }

    pub fn next_slide(&mut self) {
        let (true, true, Some(i)) = (self.slides, self.large.open, self.chosen()) else { return };
        // Not while somebody looks closer or is asked something. A video is played to its end.
        if self.menu.is_some() || self.ask.is_some() || self.large.hold.is_some() || self.large.is_zoomed() || self.large.is_playing() { return self.set(Timer::Slides, 500); }
        if self.photos[i].is_video() && self.large.film.is_none() && !self.large.broken { self.play_or_pause(); return self.set(Timer::Slides, 500); }
        let first = self.tiles.iter().find_map(|tile| if let Tile::Photo(i) = tile { Some(*i) } else { None });
        self.set(Timer::Slides, SLIDE);
        if let Some(next) = self.beside(1).or(first).filter(|&next| next != i) { self.choose(Tile::Photo(next), true); }
    }

    /// Opens a folder, or shows a photo large.
    pub fn view(&mut self) {
        match self.current { Some(Tile::Folder(i)) => { let folder = self.folders[i].entry.path.clone(); self.open_folder(&folder, None); } Some(Tile::Person(i)) => { let who = self.persons[i].shown.who; self.show_person(who); } _ => self.show_large() }
    }

    // ---- Pictures ----

    /// The photo beside the chosen one.
    pub fn beside(&self, by: isize) -> Option<usize> {
        // Folders among the photos are passed over.
        let mut at = self.place_of(Tile::Photo(self.chosen()?))?;
        loop { at = at.checked_add_signed(by)?; if let Tile::Photo(i) = *self.tiles.get(at)? { return Some(i); } }
    }

    /// The best picture there is of a photo right now.
    pub fn best(&self, photo: usize) -> Option<Shown> {
        let photo = self.photos.get(photo)?;
        let picture = self.large.kept(photo.id).map(|kept| &kept.picture).or(photo.small.picture.as_ref())?;
        Some(Shown { picture: picture.clone(), turn: photo.turn, size: photo.size })
    }

    /// What the middle of the large view shows. A video that is playing has its own picture.
    pub fn shown(&self) -> Option<Shown> {
        let i = self.chosen()?;
        let photo = &self.photos[i];
        if let Some(picture) = self.large.film.as_ref().and_then(|film| film.picture.as_ref()) { return Some(Shown { picture: picture.clone(), turn: photo.turn, size: None }); }
        if let Some(tape) = self.large.tape.as_ref().filter(|tape| tape.id == photo.id) { return Some(Shown { picture: tape.picture.clone(), turn: photo.turn, size: photo.size }); }
        if let Some(sharp) = self.large.sharp.as_ref().filter(|sharp| sharp.id == photo.id) { return Some(Shown { picture: sharp.picture.clone(), turn: photo.turn, size: photo.size }); }
        self.best(i)
    }

    /// Asks for the photo in the middle and for those on both sides. While the sheet is shown, only for the chosen one, so that it opens at once.
    pub fn want_large(&mut self) {
        let mut tasks = Vec::new();
        if self.large.stage.w > 0.0 && let Some(i) = self.chosen() {
            let sides = if self.large.open { [Some(i), self.beside(1), self.beside(-1)] } else { [Some(i), None, None] };
            for (at, photo) in sides.into_iter().enumerate().filter_map(|(at, photo)| Some((at, &self.photos[photo?]))) {
                // A photo that is only in the cloud is downloaded by reading it, so that is only done for the one shown.
                if photo.main().online && (at > 0 || !self.large.open) { continue; }
                let shape = self.large.shape(photo.turn);
                if self.large.kept(photo.id).is_some_and(|kept| kept.shape == shape || photo.is_video()) || self.large.failed.contains(&(photo.id, shape)) { continue; }
                tasks.push(Large { id: photo.id, file: photo.main().clone(), shape, sharp: false });
            }
            if let Some((id, shape)) = self.large.wanted_sharp && self.photos[i].id == id && self.large.is_zoomed() {
                tasks.insert(0, Large { id, file: self.photos[i].main().clone(), shape, sharp: true });
            }
        }
        self.desk.want_large(tasks);
    }

    pub fn take_preview(&mut self, id: u32, shape: Shape, loaded: Loaded) {
        if let Some(photo) = self.photo_mut(id) {
            if photo.info.is_none() { photo.info.clone_from(&loaded.info); }
            if loaded.size.0 > 0 { photo.size = Some(loaded.size); }
            self.large.fresh.push((id, shape, loaded, false));
        }
    }

    pub fn take_sharp(&mut self, id: u32, shape: Shape, loaded: Loaded) {
        if self.chosen().is_some_and(|i| self.photos[i].id == id) { self.large.fresh.push((id, shape, loaded, true)); }
    }

    // ---- Sliding ----

    /// Called when the next photo is already in the middle: moves everything back by one width and lets it glide in.
    pub fn slide(&mut self, way: i32, leaving: Option<Shown>) {
        // With an arrow key held down, photos follow each other too quickly to slide.
        let quick = self.large.stepped.is_some_and(|at| at.elapsed() < Duration::from_millis(250));
        self.large.stepped = Some(Instant::now());
        self.large.spin = Glide::at(0.0);
        if way == 0 || (quick && !self.large.dragging) { return self.stop_slide(); }
        let from = self.large.offset() + way as f32 * self.large.stage.w;
        (self.large.before, self.large.after) = if way > 0 { (leaving, None) } else { (None, leaving) };
        self.glide_home(from);
    }

    fn glide_home(&mut self, from: f32) {
        self.large.drag = 0.0;
        if !self.lively || from == 0.0 { return self.stop_slide(); }
        self.large.slide.go(from, 0.0, 320);
        self.dirty = true;
    }

    fn stop_slide(&mut self) {
        (self.large.slide, self.large.drag) = (Glide::at(0.0), 0.0);
        (self.large.before, self.large.after) = (None, None);
        self.dirty = true;
    }

    pub fn is_near_arrow(&self, (x, y): (f32, f32)) -> bool {
        // Narrowly missing an arrow counts as hitting it, and shouldn't close anything.
        let stage = self.large.stage;
        (x - stage.x).min(stage.right() - x) < 84.0 && (y - stage.center().1).abs() < 70.0
    }

    /// Where the photo in the middle is on screen right now.
    pub fn picture_place(&self) -> Option<Rect> {
        let shown = self.shown()?;
        let base = lying(self.large.area(), shown.size.unwrap_or((shown.picture.w, shown.picture.h)), shown.turn);
        let (size, spot) = self.large.closer();
        Some(Rect::new(base.x + spot.0 + self.large.offset(), base.y + spot.1, base.w * size, base.h * size))
    }

    fn is_on_picture(&self, (x, y): (f32, f32)) -> bool { self.picture_place().is_some_and(|place| place.contains(x, y)) }

    /// The picture's place with the whole of it in view.
    fn base(&self) -> Option<Rect> {
        let shown = self.shown()?;
        Some(lying(self.large.area(), shown.size.unwrap_or((shown.picture.w, shown.picture.h)), shown.turn))
    }

    pub fn take_hold(&mut self, at: (f32, f32)) {
        self.stop_slide();
        let large = &mut self.large;
        (large.hold, large.dragging, large.pace, large.trail) = (Some(at), false, 0.0, (at.0, Instant::now()));
        large.spot_from = large.spot;
    }

    pub fn drag_to(&mut self, at: (f32, f32)) {
        let Some(from) = self.large.hold else { return };
        let (x, y) = (at.0 - from.0, at.1 - from.1);
        if self.large.is_zoomed() {
            // Up close, dragging looks around in the photo and never leaves it.
            if !self.large.dragging && x.hypot(y) < 4.0 { return; }
            self.large.dragging = true;
            let spot = self.large.spot_from;
            return self.move_spot((spot.0 + x, spot.1 + y));
        }
        if !self.large.dragging {
            if x.abs() < 6.0 { return; }
            self.large.dragging = true;
            self.large.before = self.beside(-1).and_then(|photo| self.best(photo));
            self.large.after = self.beside(1).and_then(|photo| self.best(photo));
        }
        let elapsed = self.large.trail.1.elapsed().as_secs_f32() * 1000.0;
        if elapsed >= 15.0 { self.large.pace = (at.0 - self.large.trail.0) / elapsed; self.large.trail = (at.0, Instant::now()); }
        // With nothing further on that side, the picture only gives a little.
        self.large.drag = if self.beside(if x > 0.0 { -1 } else { 1 }).is_none() { x * 0.25 } else { x };
        self.dirty = true;
    }

    pub fn let_go(&mut self) {
        let Some(at) = self.large.hold.take() else { return };
        if !self.large.dragging { return self.click_at(at); }
        if self.large.is_zoomed() { self.large.dragging = false; return; }
        let drag = self.large.drag;
        let way = if drag < 0.0 { 1 } else { -1 };
        let flicked = self.large.trail.1.elapsed() < Duration::from_millis(80) && self.large.pace * (way as f32) < -0.5;
        if self.beside(way).is_some() && (flicked || drag.abs() > self.large.stage.w * 0.18) { self.step(way); self.large.dragging = false; }
        else { self.large.dragging = false; self.glide_home(drag); }
    }

    /// The mouse was taken away while it held the picture.
    pub fn lose_hold(&mut self) {
        if self.large.hold.take().is_none() { return; }
        let drag = self.large.drag;
        self.large.dragging = false;
        if !self.large.is_zoomed() { self.glide_home(drag); }
    }

    fn click_at(&mut self, at: (f32, f32)) {
        if self.is_near_arrow(at) { self.step(if at.0 < self.large.stage.center().0 { -1 } else { 1 }); }
        else if self.is_on_picture(at) { self.stop_slides(); self.play_or_pause(); }
        else if !self.full { self.put_away(); }
    }

    /// Two fingers sideways on a touchpad, or a tilted wheel. One movement is one photo, however long it rolls on.
    pub fn tilt(&mut self, delta: f32) {
        if self.large.tilt.1.is_none_or(|at| at.elapsed() > Duration::from_millis(200)) { self.large.tilt = (0.0, None, false); }
        self.large.tilt.1 = Some(Instant::now());
        if self.large.is_zoomed() { let spot = self.large.spot; return self.move_spot((spot.0 - delta, spot.1)); }
        if self.large.tilt.2 { return; }
        self.large.tilt.0 += delta;
        if self.large.tilt.0.abs() < 90.0 { return; }
        self.large.tilt.2 = true;
        let way = self.large.tilt.0.signum() as isize;
        self.step(way);
    }

    // ---- Looking closer ----

    fn can_zoom(&self) -> bool { self.chosen().is_some_and(|i| !self.photos[i].is_video()) && self.shown().is_some() }

    /// A double click on a photo brings that spot closer, and another one shows the whole photo again.
    pub fn zoom(&mut self, at: (f32, f32)) {
        if self.large.is_zoomed() { return self.unzoom(true); }
        if self.can_zoom() && self.is_on_picture(at) { self.zoom_to(CLOSER, at); }
    }

    /// Rolling the mouse wheel forward brings the spot under the mouse closer, and rolling it back moves away again.
    pub fn wheel_large(&mut self, at: (f32, f32), notches: f32) {
        // Not while the photo is being dragged.
        if notches == 0.0 || self.large.hold.is_some() || !self.can_zoom() { return; }
        // A touchpad sends many small parts of a notch.
        let size = (self.large.size * NOTCH.powf(notches)).min(CLOSEST);
        if size == self.large.size { return; }
        if notches < 0.0 && size < 1.01 { self.unzoom(true) } else { self.zoom_to(size, at) }
    }

    fn zoom_to(&mut self, size: f32, at: (f32, f32)) {
        if !self.large.is_zoomed() { self.stop_slide(); }
        let Some(base) = self.base() else { return };
        // What is under the mouse stays there. Next to the photo, that is its closest edge.
        let (spot, before) = (self.large.spot, self.large.size);
        let by = size / before;
        let x = (at.0 - base.x).clamp(spot.0, spot.0 + base.w * before);
        let y = (at.1 - base.y).clamp(spot.1, spot.1 + base.h * before);
        let spot = self.within((x + (spot.0 - x) * by, y + (spot.1 - y) * by), size, base);
        self.glide_zoom(size, spot, true);
        self.set(Timer::Sharpen, 150);
    }

    pub fn unzoom(&mut self, glide: bool) {
        if !self.large.is_zoomed() { return; }
        self.glide_zoom(1.0, (0.0, 0.0), glide);
        self.cancel(Timer::Sharpen);
        self.large.wanted_sharp = None;
        if !glide { self.large.sharp = None; }
    }

    /// The preview is made for the size of the window, so up close the photo is read again in more detail.
    pub fn sharpen(&mut self) {
        let (Some(i), Some(base), true) = (self.chosen(), self.base(), self.large.open && self.large.is_zoomed()) else { return };
        let photo = &self.photos[i];
        let (base, size) = (if photo.turn % 2 == 1 { (base.h, base.w) } else { (base.w, base.h) }, self.large.size * self.large.scale);
        let (mut w, mut h) = ((base.0 * size).ceil() as u32, (base.1 * size).ceil() as u32);
        // No larger than the photo itself.
        if let Some(real) = photo.size && real.0 <= w { (w, h) = real; }
        let has = self.shown().map_or(0, |shown| shown.picture.w);
        if has + 2 >= w || self.large.sharp.as_ref().is_some_and(|sharp| matches!(sharp.shape, Shape::Fit(before, _) if before >= w)) { return; }
        self.large.wanted_sharp = Some((photo.id, Shape::Fit(w, h)));
        self.want_large();
    }

    /// Keeps the enlarged photo filling the view, or in its middle where it is smaller than that.
    fn within(&self, spot: (f32, f32), size: f32, base: Rect) -> (f32, f32) {
        let stage = self.large.stage;
        let side = |at: f32, from: f32, size: f32, view: f32| if size <= view { (view - size) / 2.0 - from } else { at.clamp(view - size - from, -from) };
        (side(spot.0, base.x - stage.x, base.w * size, stage.w), side(spot.1, base.y - stage.y, base.h * size, stage.h))
    }

    fn move_spot(&mut self, spot: (f32, f32)) {
        let Some(base) = self.base() else { return };
        let size = self.large.size;
        let spot = self.within(spot, size, base);
        self.glide_zoom(size, spot, false);
    }

    fn glide_zoom(&mut self, size: f32, spot: (f32, f32), glide: bool) {
        self.large.from = self.large.closer();
        (self.large.size, self.large.spot) = (size, spot);
        if glide && self.lively { self.large.zoom.go(0.0, 1.0, 260); } else { self.large.zoom = Glide::at(1.0); }
        self.dirty = true;
    }

    // ---- Turning ----

    /// The photo in the middle was just turned, and now moves over to how it is.
    pub fn spin(&mut self, by: u8) {
        self.unzoom(false);
        self.stop_slide();
        let from = self.large.spin.now() + match by % 4 { 1 => -90.0, 2 => -180.0, 3 => 90.0, _ => 0.0 };
        self.large.spin.go(from, 0.0, if self.lively { 260 } else { 0 });
        self.want_large();
    }

    // ---- Videos ----

    pub fn find_film(&mut self) {
        if !self.large.open || self.large.film.is_some() { return; }
        self.large.film_path = self.chosen().filter(|&i| self.photos[i].is_video()).map(|i| self.photos[i].path().to_owned());
    }

    pub fn play_or_pause(&mut self) {
        let Some(path) = self.large.film_path.clone() else { return };
        if self.large.film.is_none() {
            self.large.films += 1;
            let post: Post = self.post.clone();
            match Film::open(&path, self.data.volume, self.data.muted, self.large.films, post) {
                Ok(film) => self.large.film = Some(film),
                Err(error) => return self.film_failed(&error.message()),
            }
        }
        if let Some(film) = &mut self.large.film { if film.playing { film.pause() } else { film.play() } }
        self.dirty = true;
    }

    pub fn close_film(&mut self) {
        (self.large.film, self.large.film_path, self.large.broken) = (None, None, false);
        self.dirty = true;
    }

    fn film_failed(&mut self, why: &str) {
        let name = self.current_path().unwrap_or_default().to_owned();
        self.data.log(&format!("Playing {name} failed: {why}"));
        self.close_film();
        self.large.broken = true;
    }

    pub fn take_film(&mut self, number: u32, news: News) {
        let Some(film) = self.large.film.as_mut().filter(|film| film.number == number) else { return };
        match news {
            News::Ended => film.has_ended(),
            News::Failed(why) => self.film_failed(&why),
            News::Frame | News::Opened => {}
        }
    }

    pub fn seek(&mut self, part: f32) { if let Some(film) = &mut self.large.film { film.seek(film.length() * part.clamp(0.0, 1.0) as f64); self.dirty = true; } }

    /// Moves the sound up or down. Choosing how loud also ends the silence.
    pub fn set_volume(&mut self, volume: f32) {
        self.data.volume = (volume.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        self.data.muted = false;
        self.tell_sound();
    }

    pub fn mute(&mut self) {
        // With the slider at the very bottom, taking the silence away has to bring some sound back.
        if self.data.volume == 0.0 { (self.data.volume, self.data.muted) = (0.5, false); } else { self.data.muted = !self.data.muted; }
        self.tell_sound();
        self.data.save_settings();
    }

    fn tell_sound(&mut self) {
        if let Some(film) = &self.large.film { film.sound(self.data.volume, self.data.muted); }
        self.dirty = true;
    }

    /// What to say about a video, next to it and in the large view.
    pub fn video_note(&self) -> &'static str { if self.large.broken { "Windows can't play this video here." } else if self.large.open { "" } else { "View large to watch this video." } }
}
