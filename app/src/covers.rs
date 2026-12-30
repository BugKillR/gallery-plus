//! The picture that stands for somebody among the people: their newest photo, or one the user chose. It is shown in a circle, and the user can
//! move and enlarge it there. Only that place is remembered, the photo itself isn't changed.

use crate::app::{App, AskFor, Scope, Small, Tile};
use crate::desk::Message;
use crate::media;
use crate::people::{Cover, Who};
use crate::pictures;
use kit::{Picture, Pixels};
use kit::windows::Win32::UI::Input::KeyboardAndMouse::*;

/// Which part of an upright photo is in the circle: where its middle is, from 0 to 1, and how much larger the photo is than when it just fills the circle.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Frame { pub x: f32, pub y: f32, pub zoom: f32 }

pub const CLOSEST: f32 = 10.0;

impl Frame {
    /// The square around the circle in a photo of this size: its left, its top and how long its sides are. It never reaches beyond the photo.
    pub fn square(&self, (w, h): (f32, f32)) -> (f32, f32, f32) {
        let side = w.min(h) / self.zoom.clamp(1.0, CLOSEST);
        let at = |middle: f32, all: f32| (middle * all - side / 2.0).min(all - side).max(0.0);
        (at(self.x, w), at(self.y, h), side)
    }

    /// The same part, with its middle where it really is.
    fn within(self, size: (f32, f32)) -> Frame {
        let (left, top, side) = self.square(size);
        Frame { x: (left + side / 2.0) / size.0, y: (top + side / 2.0) / size.1, zoom: self.zoom.clamp(1.0, CLOSEST) }
    }

    /// The same part of the photo after so many quarter turns to the right.
    pub fn turned(self, turns: u8) -> Frame { (0..turns % 4).fold(self, |frame, _| Frame { x: 1.0 - frame.y, y: frame.x, ..frame }) }
}

/// How the photo is cut: as the user wants it, or around the face, which is there with its left, top, width and height from 0 to 1.
#[derive(Clone, PartialEq, Debug)]
pub enum Cut { Chosen(Frame), Face { place: [f32; 4], alone: bool } }

impl Cut {
    /// How many times as large as the face the circle is. Whoever is alone in a photo gets more of it.
    pub fn around(alone: bool) -> f32 { if alone { 4.0 } else { 2.8 } }

    pub fn frame(&self, size: (f32, f32)) -> Frame {
        match *self {
            Cut::Chosen(frame) => frame,
            Cut::Face { place: [x, y, w, h], alone } => {
                let face = (w * size.0).max(h * size.1).max(1.0);
                Frame { x: x + w / 2.0, y: y + h / 2.0, zoom: size.0.min(size.1) / (face * Cut::around(alone)) }
            }
        }.within(size)
    }
}

/// The photo in the question about somebody's cover image.
pub struct Cutting {
    pub path: String, turn: u8,
    /// As it was at first, and around the face.
    cut: Cut, usual: Cut,
    /// None until the photo is there.
    pub frame: Option<Frame>, pub size: (f32, f32), pixels: Option<Pixels>, pub picture: Option<Picture>,
    /// Which photo is waited for.
    id: u32,
}

impl Cutting {
    /// Brings the photo to the graphics card once it is there.
    pub fn upload(&mut self, canvas: &kit::Canvas) { if let Some(pixels) = self.pixels.take() { self.picture = canvas.upload(&pixels).ok(); } }

    pub fn zoom(&self) -> f32 { self.frame.map_or(1.0, |frame| frame.zoom) }
    /// Where the grip of the slider is. Every bit of it enlarges by as much as any other.
    pub fn part(&self) -> f32 { self.zoom().ln() / CLOSEST.ln() }
}

/// How wide the circle is in the question.
pub const CIRCLE: f32 = 180.0;

impl App {
    /// The photo that was clicked becomes the cover image of whoever is on this page.
    pub fn ask_cover_here(&mut self, menu: bool) {
        let (Scope::Person(who), &[photo]) = (self.scope, self.targets(menu).as_slice()) else { return };
        let paths: Vec<String> = self.photos[photo].files.iter().map(|file| file.path.clone()).collect();
        if let Some(cover) = self.data.people.cover_in(who, &paths) { self.ask_cover(who, cover); }
    }

    /// The cover image somebody has now can be moved and enlarged.
    pub fn ask_cover_of(&mut self, who: Who) {
        if let Some(cover) = self.persons.iter().find(|one| one.shown.who == who).map(|one| one.shown.cover.clone()) { self.ask_cover(who, cover); }
    }

    fn ask_cover(&mut self, who: Who, cover: Cover) {
        if self.ask.is_some() { return; }
        let Some(usual) = self.data.people.cover_in(who, std::slice::from_ref(&cover.path)).map(|cover| cover.cut) else { return };
        self.ask("Change cover image".into(), "Drag the picture to move it.".into(), "Save", None, AskFor::Cover(who));
        let id = self.id();
        let Some(ask) = &mut self.ask else { return };
        let (path, turn, post) = (cover.path.clone(), cover.turn, self.post.clone());
        ask.cutting = Some(Cutting { path: cover.path, turn, cut: cover.cut, usual, frame: None, size: (1.0, 1.0), pixels: None, picture: None, id });
        std::thread::spawn(move || {
            kit::system::start_com();
            post.send(Message::Cutting(id, media::describe(&path).ok().and_then(|file| pictures::upright(&file, turn, 1600))));
        });
    }

    pub fn take_cutting(&mut self, id: u32, pixels: Option<Pixels>) {
        let Some(ask) = &mut self.ask else { return };
        let Some(cutting) = ask.cutting.as_mut().filter(|cutting| cutting.id == id) else { return };
        match pixels {
            Some(pixels) => {
                cutting.size = (pixels.w as f32, pixels.h as f32);
                (cutting.frame, cutting.pixels) = (Some(cutting.cut.frame(cutting.size)), Some(pixels));
            }
            None => ask.wrong = Some("This photo can't be shown.".into()),
        }
        self.dirty = true;
    }

    fn cutting(&mut self) -> Option<&mut Cutting> { self.ask.as_mut()?.cutting.as_mut() }

    pub fn cutting_frame(&mut self) -> Option<Frame> { self.cutting()?.frame }

    /// Moves the picture by so many points from where it was.
    pub fn move_cutting(&mut self, from: Frame, x: f32, y: f32) {
        let Some(cutting) = self.cutting() else { return };
        let size = cutting.size;
        let points = from.square(size).2 / CIRCLE;
        cutting.frame = Some(Frame { x: from.x - x * points / size.0, y: from.y - y * points / size.1, ..from }.within(size));
        self.dirty = true;
    }

    pub fn zoom_cutting(&mut self, zoom: f32) {
        let Some(cutting) = self.cutting() else { return };
        let Some(frame) = cutting.frame else { return };
        cutting.frame = Some(Frame { zoom, ..frame }.within(cutting.size));
        self.dirty = true;
    }

    /// The same with the grip of the slider, from 0 to 1.
    pub fn slide_cutting(&mut self, part: f32) { self.zoom_cutting(CLOSEST.powf(part.clamp(0.0, 1.0))); }

    pub fn wheel_cutting(&mut self, notches: f32) { if let Some(frame) = self.cutting_frame() { self.zoom_cutting(frame.zoom * 1.15f32.powf(notches)); } }

    /// The face is in the middle again.
    pub fn center_cutting(&mut self) {
        let Some(cutting) = self.cutting() else { return };
        if cutting.frame.is_some() { cutting.frame = Some(cutting.usual.frame(cutting.size)); }
        self.dirty = true;
    }

    /// A key while the picture is being placed. The picture goes where the arrow points, as it does with the mouse.
    pub fn cutting_key(&mut self, key: VIRTUAL_KEY) -> bool {
        let Some(frame) = self.cutting_frame() else { return false };
        const STEP: f32 = 6.0;
        match key {
            VK_LEFT => self.move_cutting(frame, -STEP, 0.0),
            VK_RIGHT => self.move_cutting(frame, STEP, 0.0),
            VK_UP => self.move_cutting(frame, 0.0, -STEP),
            VK_DOWN => self.move_cutting(frame, 0.0, STEP),
            VK_OEM_PLUS | VK_ADD => self.wheel_cutting(1.0),
            VK_OEM_MINUS | VK_SUBTRACT => self.wheel_cutting(-1.0),
            VK_0 | VK_NUMPAD0 => self.center_cutting(),
            _ => return false,
        }
        true
    }

    pub fn save_cover(&mut self, who: Who, cutting: Cutting) {
        let Some(frame) = cutting.frame else { return };
        if let Err(error) = self.data.people.choose_cover(who, Some((cutting.path, cutting.turn, frame))) { return self.fail_people(&error); }
        self.changed_cover(who, format!("Changed the cover image of {}.", self.data.people.name_of(who).as_deref().unwrap_or("this person")));
    }

    /// Whatever photo is the newest one stands for them again.
    pub fn use_newest_cover(&mut self, who: Who) {
        if let Err(error) = self.data.people.choose_cover(who, None) { return self.fail_people(&error); }
        self.changed_cover(who, "The newest photo is the cover image from now on.".into());
    }

    fn changed_cover(&mut self, who: Who, text: String) {
        self.finish(text, false);
        if self.scope != Scope::People { return; }
        if let Some(i) = self.persons.iter().position(|one| one.shown.who == who) { self.current = Some(Tile::Person(i)); self.persons[i].small = Small::default(); }
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_circle_stays_within_its_photo() {
        let size = (1500.0, 1000.0);
        let near = |one: Frame, other: Frame| (one.x - other.x).abs() + (one.y - other.y).abs() + (one.zoom - other.zoom).abs() < 0.001;
        assert_eq!(Frame { x: 0.5, y: 0.5, zoom: 1.0 }.square(size), (250.0, 0.0, 1000.0));
        assert_eq!(Frame { x: 0.0, y: 2.0, zoom: 4.0 }.square(size), (0.0, 750.0, 250.0));
        assert!(near(Frame { x: -3.0, y: 0.9, zoom: 0.1 }.within(size), Frame { x: 1.0 / 3.0, y: 0.5, zoom: 1.0 }));
        // Around a face a tenth as high as the photo
        let face = [0.6, 0.2, 0.05, 0.1];
        let (alone, among) = (Cut::Face { place: face, alone: true }.frame(size), Cut::Face { place: face, alone: false }.frame(size));
        assert!(near(alone, Frame { x: 0.625, y: 0.25, zoom: 2.5 }) && among.zoom > alone.zoom, "{alone:?} {among:?}");
        // One that fills the photo, and one at its edge
        assert!(near(Cut::Face { place: [0.2, 0.0, 0.6, 1.0], alone: true }.frame(size), Frame { x: 0.5, y: 0.5, zoom: 1.0 }));
        assert!(near(Cut::Face { place: [0.0, 0.0, 0.05, 0.1], alone: true }.frame(size), Frame { x: 200.0 / 1500.0, y: 0.2, zoom: 2.5 }));
        // What is at the upper left is at the upper right after a turn to the right.
        assert!(near(Frame { x: 0.1, y: 0.2, zoom: 3.0 }.turned(1), Frame { x: 0.8, y: 0.1, zoom: 3.0 }) && near(alone.turned(3).turned(1), alone) && near(alone.turned(0), alone));
    }
}
