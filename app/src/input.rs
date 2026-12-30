//! The mouse, the keyboard and the menus.

use crate::app::{Act, AfterEvent, App, AskFor, Edge, Focus, Pane, Scope, Show, Tile, Timer};
use crate::covers::Frame;
use crate::data::{DETAILS, SIDE, Sort, TileSize};
use crate::draw::NODE;
use crate::hiding::PinStep;
use crate::media::MediaFile;
use kit::canvas::font;
use kit::edit::Did;
use kit::theme::INK;
use kit::windows::Win32::UI::Input::KeyboardAndMouse::*;
use kit::{Canvas, Rect};
use std::time::Instant;

/// What the mouse holds on to while its button is down.
#[derive(Clone, PartialEq, Debug)]
pub enum Grab {
    /// A photo that may be picked up, and where it was pressed.
    Tile(usize, (f32, f32)),
    /// The grip of a scroll bar: where it was taken, and what was scrolled to then.
    Thumb(Pane, f32, f32),
    /// One of the lines between the parts of the window, and how far beside it the mouse is.
    Edge(Edge, f32),
    /// An album, where it was pressed, and whether it is on its way to another place.
    Album { id: u64, from: (f32, f32), moving: bool },
    /// The photo in a circle, where it was taken, and how it was placed then.
    Cutout((f32, f32), Frame),
    Stage, Seek, Volume, CutZoom, Text, Press,
}

/// Scrolling as in a browser: click the middle mouse button, then move away from that spot. The further, the faster.
/// Any click or key ends it. So does letting go of the button, if it was held down while moving.
pub struct Auto { pub pane: Pane, from: (f32, f32), last: Instant, rest: f32, held: bool, moved: bool, pub speed: f32 }

/// How far the mouse must move with its button down before that counts as dragging.
fn least() -> f32 { (unsafe { kit::windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(kit::windows::Win32::UI::WindowsAndMessaging::SM_CXDRAG) }) as f32 }

const STILL_WITHIN: f32 = 12.0;
const FASTEST: f32 = 9000.0;

/// Points per second for a distance from the starting point. Slow and exact nearby, then quickly faster.
fn speed(distance: f32) -> f32 {
    let away = distance.abs();
    if away <= STILL_WITHIN { 0.0 } else { distance.signum() * (away.powf(2.2) * 0.008).min(FASTEST) }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Command {
    View, Favorite, Turn(u8), Cut, Copy, MoveTo, CopyTo, Rename, CopyPath, GoToFolder, OpenOutside, Reveal, Delete,
    OpenNode(u32), Pin(String), RevealFolder(String), Paste, NewFolder, Reload, SelectAll,
    /// Asks which album. The next two say whether they are about what the menu was opened on, see `targets`.
    AddToAlbum, PutInto(u64, bool),
    /// Without that, only what is ticked is put into it.
    NewAlbum(Option<bool>),
    /// Full screen, a slideshow, and which program Windows opens photos with.
    Full, Slides, ChooseApp,
    /// People: their names, whether they are shown, and where they are looked for.
    Cover(u32), CoverHere, NewestCover(u32),
    NamePerson(u32), HidePerson(u32, bool), NotPerson, LeaveOut(String), AddPeopleFolder, StopLooking, LookAgain, ShowHiddenPeople, ForgetPeople,
    /// Folders out of sight: hidden or not, behind the PIN or not.
    Hide(String, bool), Secure(String, bool), OpenSecure, Lock, ChangePin,
    TakeOut, OpenAlbum(u64), RenameAlbum(u64), DeleteAlbum(u64),
}

/// A line of a menu. Without a command it only separates.
pub struct Item { pub label: String, pub keys: &'static str, pub command: Option<Command>, pub enabled: bool }

impl Item {
    pub fn line() -> Item { Item { label: String::new(), keys: "", command: None, enabled: false } }
    pub fn height(&self) -> f32 { if self.command.is_some() { 30.0 } else { 9.0 } }
}

/// How far a menu is scrolled, and how far it can be. Only one with many albums is higher than the window.
pub struct Menu { pub at: (f32, f32), pub items: Vec<Item>, pub chosen: Option<usize>, pub from: f32, pub most: f32 }

impl Menu {
    pub fn new(at: (f32, f32), items: Vec<Item>) -> Menu { Menu { at, items, chosen: None, from: 0.0, most: 0.0 } }
    pub fn height(&self) -> f32 { self.items.iter().map(Item::height).sum::<f32>() + 10.0 }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button { Left, Right, Middle, Back, Forward }

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Held { pub ctrl: bool, pub shift: bool, pub alt: bool }

pub const SEARCH_FONT: kit::Font = font(13.0, INK);
pub const ASK_FONT: kit::Font = font(14.0, INK);

impl App {
    /// What is at a place in the window. Later things are on top of earlier ones.
    pub fn hit(&self, x: f32, y: f32) -> Option<&kit::ui::Zone<Act>> { self.zones.iter().rev().find(|zone| zone.rect.contains(x, y)) }
    pub fn zone(&self, act: &Act) -> Option<&kit::ui::Zone<Act>> { self.zones.iter().rev().find(|zone| zone.act == *act) }

    /// Finds out anew what the mouse is on, because things may have moved under it.
    pub fn look_under_mouse(&mut self) {
        let hot = self.mouse.and_then(|(x, y)| self.hit(x, y)).filter(|zone| zone.enabled).map(|zone| zone.act.clone());
        let held = matches!(self.grab, Some(Grab::Thumb(..) | Grab::Stage | Grab::Seek | Grab::Volume | Grab::CutZoom | Grab::Cutout(..) | Grab::Text | Grab::Edge(..) | Grab::Album { moving: true, .. })) || self.auto.is_some();
        if hot == self.hot || held { return; }
        self.hot = hot;
        self.dirty = true;
        self.tip = None;
        self.cancel(Timer::Tip);
        if self.down.is_none() && self.hot.as_ref().and_then(|act| self.zone(act)).is_some_and(|zone| !zone.tip.is_empty()) { self.set(Timer::Tip, 600); }
    }

    pub fn show_tip(&mut self) {
        if let (Some(act), Some(at), None) = (&self.hot, self.mouse, &self.menu) { self.tip = Some((act.clone(), at)); }
    }

    pub fn hide_tip(&mut self) { self.cancel(Timer::Tip); if self.tip.take().is_some() { self.dirty = true; } }

    // ---- Mouse ----

    pub fn mouse_move(&mut self, x: f32, y: f32, canvas: Option<&Canvas>) {
        if self.mouse == Some((x, y)) { return; }
        self.mouse = Some((x, y));
        if self.full { self.stir(); }
        match self.grab.clone() {
            Some(Grab::Tile(photo, from)) => {
                if (x - from.0).abs() < least() && (y - from.1).abs() < least() { return; }
                self.grab = None;
                self.hide_tip();
                let load = self.load_of(photo);
                self.after.push(AfterEvent::Drag { paths: load, may_move: !matches!(self.scope, Scope::Album(_)) });
            }
            Some(Grab::Thumb(pane, from, at)) => {
                let scroll = &mut self.scrolls[pane as usize];
                let room = scroll.view.h - thumb_height(scroll.view.h, scroll.content);
                if room > 0.0 { scroll.jump(at + (y - from) / room * scroll.most()); }
                self.dirty = true;
            }
            Some(Grab::Edge(edge, beside)) => self.move_edge(edge, x - beside),
            Some(Grab::Album { id, from, moving }) => {
                if !moving {
                    if (x - from.0).abs() < least() && (y - from.1).abs() < least() { return; }
                    self.down = None;
                    self.hide_tip();
                    self.grab = Some(Grab::Album { id, from, moving: true });
                }
                self.dirty = true;
            }
            Some(Grab::Stage) => self.drag_to((x, y)),
            Some(Grab::Seek) => self.slide_to(&Act::Seek, x),
            Some(Grab::Volume) => self.slide_to(&Act::Volume, x),
            Some(Grab::CutZoom) => self.slide_to(&Act::CutZoom, x),
            Some(Grab::Cutout(from, frame)) => self.move_cutting(frame, x - from.0, y - from.1),
            Some(Grab::Text) => if let Some(canvas) = canvas {
                match (&self.focus, &mut self.ask) { (Focus::Ask, Some(ask)) => if let Some(field) = &mut ask.field { field.drag(canvas, ASK_FONT, x) }, _ => self.search.drag(canvas, SEARCH_FONT, x) }
                self.dirty = true;
            }
            Some(Grab::Press) | None => {}
        }
        if self.auto.is_some() { self.dirty = true; }
        self.look_under_mouse();
        if let Some(Act::Menu(at)) = self.hot && let Some(menu) = &mut self.menu && menu.chosen != Some(at) { menu.chosen = Some(at); self.dirty = true; }
    }

    /// Where the album that is held is now, and between which others it goes if it is let go here: before the one at this place.
    /// None if none is held, or if it would stay where it is.
    pub fn new_place(&self) -> Option<(usize, usize)> {
        let (&Some(Grab::Album { id, moving: true, .. }), Some((_, y))) = (&self.grab, self.mouse) else { return None };
        let at = self.data.albums.iter().position(|album| album.id == id)?;
        let scroll = &self.scrolls[Pane::Albums as usize];
        let to = (((y - scroll.view.y + scroll.at) / NODE).round().max(0.0) as usize).min(self.data.albums.len());
        (to != at && to != at + 1).then_some((at, to))
    }

    /// Scrolls a long list of albums while one is held at its upper or lower end, or beyond.
    pub fn scroll_albums(&mut self, seconds: f32) {
        let (Some(Grab::Album { moving: true, .. }), Some((_, y))) = (&self.grab, self.mouse) else { return };
        let scroll = &mut self.scrolls[Pane::Albums as usize];
        let beyond = (y - scroll.view.y - 8.0).min(0.0) + (y - scroll.view.bottom() + 8.0).max(0.0);
        let more = if beyond < 0.0 { scroll.at > 0.0 } else { beyond > 0.0 && scroll.at < scroll.most() };
        if !more { return; }
        scroll.jump(scroll.at + (beyond * 15.0).clamp(-700.0, 700.0) * seconds);
        self.moving = true;
    }

    pub fn mouse_leave(&mut self) { if self.grab.is_none() { self.mouse = None; self.look_under_mouse(); } }

    fn slide_to(&mut self, act: &Act, x: f32) {
        let Some(rect) = self.zone(act).map(|zone| zone.rect) else { return };
        // The knob is 12 wide, and its middle is what counts.
        let part = ((x - rect.x - 6.0) / (rect.w - 12.0).max(1.0)).clamp(0.0, 1.0);
        match act { Act::Seek => self.seek(part), Act::CutZoom => self.slide_cutting(part), _ => self.set_volume(part) }
    }

    /// Presses a mouse button. Says whether the window should keep hold of the mouse.
    pub fn mouse_down(&mut self, x: f32, y: f32, button: Button, clicks: u32, held: Held, canvas: Option<&Canvas>) -> bool {
        self.mouse = Some((x, y));
        self.look_under_mouse();
        self.hide_tip();
        if self.auto.is_some() { self.stop_auto(); return false; }
        match button {
            Button::Back => { if self.ask.is_none() { if self.menu.is_some() { self.menu = None } else if self.large.open { self.put_away() } else { self.go_back() } } return false; }
            Button::Forward => { if self.ask.is_none() && !self.large.open { self.go_forward(); } return false; }
            Button::Middle => return self.start_auto((x, y)),
            _ => {}
        }
        let Some((act, rect)) = self.hit(x, y).filter(|zone| zone.enabled).map(|zone| (zone.act.clone(), zone.rect)) else { return false };
        self.dirty = true;
        if self.menu.is_some() {
            if let Act::Menu(_) = act { (self.down, self.grab) = (Some(act), Some(Grab::Press)); return true; }
            self.menu = None;
            return false;
        }
        if button == Button::Right { self.open_menu(&act, (x, y)); return false; }
        if self.ask.is_none() && !matches!(act, Act::Search) { self.focus = Focus::Sheet; }
        match act {
            Act::Tile(tile @ Tile::Photo(photo)) => {
                if held.ctrl { self.toggle_by_hand(photo); }
                else if held.shift { self.select_through(photo); }
                else if clicks == 2 { self.choose(tile, false); self.show_large(); }
                else { self.choose(tile, true); self.grab = Some(Grab::Tile(photo, (x, y))); return true; }
            }
            Act::Tile(tile @ Tile::Folder(_)) => { self.choose(tile, true); if clicks == 2 { self.view(); } }
            Act::Tick(photo) => self.toggle_by_hand(photo),
            Act::Love(photo) => {
                let favorite = !self.photos[photo].favorite;
                self.set_favorite(&[photo], favorite);
                if favorite { self.pop(Act::Love(photo)); }
            }
            Act::Stage => {
                // The third and later clicks in a row only count in pairs, or on an arrow.
                let near = self.is_near_arrow((x, y));
                if clicks.is_multiple_of(2) && !near { self.zoom((x, y)); }
                else if clicks == 1 || near { self.take_hold((x, y)); self.grab = Some(Grab::Stage); return true; }
            }
            Act::Seek | Act::Volume | Act::CutZoom => { self.slide_to(&act, x); self.grab = Some(match act { Act::Seek => Grab::Seek, Act::CutZoom => Grab::CutZoom, _ => Grab::Volume }); return true; }
            Act::Cutout => { let Some(frame) = self.cutting_frame() else { return false }; self.grab = Some(Grab::Cutout((x, y), frame)); return true; }
            Act::Thumb(pane) => { self.grab = Some(Grab::Thumb(pane, y, self.scrolls[pane as usize].at)); return true; }
            Act::Edge(edge) => {
                if clicks == 2 {
                    // Back to the usual width.
                    match edge { Edge::Side => self.data.side = SIDE, Edge::Details => self.data.details = DETAILS }
                    self.data.save_settings();
                    return false;
                }
                let (side, details) = self.widths();
                self.grab = Some(Grab::Edge(edge, x - match edge { Edge::Side => side, Edge::Details => self.wide - details }));
                return true;
            }
            Act::Scope(Scope::Album(id)) => {
                self.grab = Some(Grab::Album { id, from: (x, y), moving: false });
                self.down = Some(act);
                return true;
            }
            Act::Track(pane) => {
                let scroll = &mut self.scrolls[pane as usize];
                let middle = rect.y + scroll.at / scroll.content.max(1.0) * rect.h + thumb_height(rect.h, scroll.content) / 2.0;
                scroll.by(scroll.view.h * 0.9 * if y < middle { -1.0 } else { 1.0 });
            }
            Act::Search | Act::AskField => {
                let search = act == Act::Search;
                self.focus = if search { Focus::Search } else { Focus::Ask };
                self.start_blinking();
                if let Some(canvas) = canvas {
                    if search { self.search.press(canvas, SEARCH_FONT, x, clicks, held.shift); }
                    else if let Some(field) = self.ask.as_mut().and_then(|ask| ask.field.as_mut()) { field.press(canvas, ASK_FONT, x, clicks, held.shift); }
                }
                self.grab = Some(Grab::Text);
                return true;
            }
            Act::Sheet | Act::Pane(_) | Act::FilmBar | Act::AskPage | Act::MenuPage | Act::InfoPicture => {}
            act => { (self.down, self.grab) = (Some(act), Some(Grab::Press)); return true; }
        }
        false
    }

    pub fn mouse_up(&mut self, x: f32, y: f32, button: Button) {
        self.mouse = Some((x, y));
        if let Some(auto) = &mut self.auto { if button == Button::Middle { auto.held = false; if auto.moved { self.stop_auto(); } } return; }
        if button != Button::Left { return; }
        self.dirty = true;
        let place = self.new_place();
        match self.grab.take() {
            Some(Grab::Stage) => self.let_go(),
            Some(Grab::Volume | Grab::Edge(..)) => self.data.save_settings(),
            Some(Grab::Album { moving: true, .. }) => if let Some((at, to)) = place {
                let album = self.data.albums.remove(at);
                self.data.albums.insert(if to > at { to - 1 } else { to }, album);
                self.data.keep_album_order();
            }
            Some(Grab::Album { id, .. }) => { self.down = None; self.run(Act::Scope(Scope::Album(id))); }
            Some(Grab::Press) => {
                self.look_under_mouse();
                if let Some(act) = self.down.take() && self.hot.as_ref() == Some(&act) { self.run(act); }
            }
            _ => {}
        }
        self.look_under_mouse();
    }

    /// Something else took the mouse away.
    pub fn mouse_lost(&mut self) {
        match self.grab.take() {
            Some(Grab::Stage) => self.lose_hold(),
            Some(Grab::Edge(..)) => self.data.save_settings(),
            _ => {}
        }
        self.down = None;
        self.stop_auto();
        self.dirty = true;
    }

    fn toggle_by_hand(&mut self, photo: usize) {
        self.toggle(photo);
        if self.photos[photo].selected { self.pop(Act::Tick(photo)); }
    }

    /// The tick and the heart pop when they are set by hand.
    fn pop(&mut self, act: Act) { if self.lively { self.pops.push((act, Instant::now())); } }

    /// The part of the window at this place that has more to show.
    fn pane_at(&self, (x, y): (f32, f32)) -> Option<Pane> {
        if self.large.open && self.large.stage.contains(x, y) { return None; }
        [Pane::Sheet, Pane::Tree, Pane::Info, Pane::Albums].into_iter().find(|&pane| { let scroll = &self.scrolls[pane as usize]; scroll.view.contains(x, y) && scroll.most() > 0.0 })
    }

    pub fn wheel(&mut self, x: f32, y: f32, notches: f32, held: Held) {
        self.mouse = Some((x, y));
        self.hide_tip();
        self.stop_auto();
        self.dirty = true;
        if self.ask.is_some() { return self.wheel_cutting(notches); }
        if let Some(menu) = &mut self.menu && menu.most > 0.0 { menu.from = (menu.from - notches * 60.0).clamp(0.0, menu.most); return; }
        self.menu = None;
        if self.large.open && self.large.stage.contains(x, y) {
            let over_sound = self.hit(x, y).is_some_and(|zone| matches!(zone.act, Act::Volume | Act::Mute));
            if over_sound { let volume = self.data.volume + notches * 0.05; self.set_volume(volume); self.data.save_settings(); } else { self.wheel_large((x, y), notches); }
            return;
        }
        if held.ctrl && self.scrolls[Pane::Sheet as usize].view.contains(x, y) && !self.large.open {
            let at = TileSize::ALL.iter().position(|&size| size == self.data.tile).unwrap_or(1) as f32 + notches.signum();
            if at >= 0.0 && let Some(&size) = TileSize::ALL.get(at as usize) { self.set_tile_size(size); }
            return;
        }
        if let Some(pane) = self.pane_at((x, y)) {
            let mut lines = 3u32;
            use kit::windows::Win32::UI::WindowsAndMessaging::*;
            // SAFETY: the pointer is to a local of the size Windows expects.
            unsafe { let _ = SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, Some((&raw mut lines).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)); }
            let scroll = &mut self.scrolls[pane as usize];
            let step = if lines == u32::MAX { scroll.view.h * 0.9 } else { lines as f32 * 36.0 };
            scroll.by(-notches * step);
        }
    }

    // ---- Scrolling by itself ----

    fn start_auto(&mut self, at: (f32, f32)) -> bool {
        if self.ask.is_some() || self.menu.is_some() { return false; }
        let Some(pane) = self.pane_at(at) else { return false };
        self.auto = Some(Auto { pane, from: at, last: Instant::now(), rest: 0.0, held: true, moved: false, speed: 0.0 });
        self.dirty = true;
        true
    }

    pub fn stop_auto(&mut self) { if self.auto.take().is_some() { self.dirty = true; } }

    /// One picture further. Only whole points are scrolled, which keeps the pictures sharp. The rest counts toward the next one.
    pub fn auto_scroll(&mut self) {
        let (Some(auto), Some(mouse)) = (&mut self.auto, self.mouse) else { return };
        let seconds = auto.last.elapsed().as_secs_f32().min(0.1);
        auto.last = Instant::now();
        let way = (mouse.0 - auto.from.0, mouse.1 - auto.from.1);
        if auto.held && way.0.hypot(way.1) > STILL_WITHIN { auto.moved = true; }
        auto.speed = speed(way.1);
        auto.rest = if auto.speed == 0.0 { 0.0 } else { auto.rest + auto.speed * seconds };
        let step = auto.rest.trunc();
        auto.rest -= step;
        let scroll = &mut self.scrolls[auto.pane as usize];
        scroll.jump(scroll.at + step);
        if auto.speed != 0.0 { self.moving = true; }
    }

    // ---- What buttons do ----

    pub fn run(&mut self, act: Act) {
        self.dirty = true;
        match act {
            Act::Back => self.go_back(),
            Act::Forward => self.go_forward(),
            Act::Up => self.go_up(),
            Act::Crumb(_) => if let Some(folder) = self.folder_of(&act) { self.open_folder(&folder, None); }
            Act::Scope(scope) => if scope != self.scope || self.large.open { self.open_scope(scope); }
            Act::ChooseFolder => self.after.push(AfterEvent::ChooseFolder),
            Act::Pinned => self.toggle_pins(),
            Act::FindPeople => self.turn_people_on(),
            Act::PeopleFolders => { let at = self.zone(&act).map_or((0.0, 0.0), |zone| (zone.rect.x, zone.rect.bottom() + 6.0)); self.list_people_folders(at); }
            Act::NamePerson(i) => { let who = self.persons[i].shown.who; self.ask_name(who); }
            Act::Name => self.ask_name_here(),
            Act::Lock => self.lock(),
            Act::ChangePin => self.ask_pin(PinStep::Old),
            Act::Node(id) => self.open_node(id),
            Act::Expand(id) => self.toggle_node(id),
            Act::Forget => self.forget_missing(),
            Act::NewFolder => self.ask_new_folder(),
            Act::NewAlbum => self.command(Command::NewAlbum(None), false),
            Act::Albums => { let at = self.zone(&act).map_or((0.0, 0.0), |zone| (zone.rect.right() + 6.0, zone.rect.y)); self.list_albums(at); }
            Act::SelectAll => self.command(Command::SelectAll, false),
            Act::AddToAlbum => {
                let button = self.zone(&act).map_or((0.0, 0.0), |zone| (zone.rect.x, zone.rect.y));
                self.choose_album(false, button);
                if let Some(menu) = &mut self.menu { menu.at.1 -= menu.height() + 6.0; }
            }
            Act::TakeOut => self.take_out(false),
            Act::Search => if self.scope != Scope::Nothing { self.focus = Focus::Search; self.search.select_all(); self.start_blinking(); }
            Act::Reload => self.reload(),
            Act::Show(show) => { self.show = show; self.filter(false); }
            Act::Sort(sort) => self.set_sort(sort),
            Act::Size(size) => self.set_tile_size(size),
            Act::FoldersOnTop => self.set_folders_on_top(!self.data.folders_on_top),
            Act::Tile(tile) => { self.choose(tile, true); self.view(); }
            Act::Tick(photo) => self.toggle_by_hand(photo),
            Act::Love(photo) => { let favorite = !self.photos[photo].favorite; self.set_favorite(&[photo], favorite); }
            Act::Select(row) | Act::Unselect(row) => {
                let tiles = match self.rows.get(row).map(|row| &row.what) { Some(crate::app::Line::Heading { tiles, .. }) => tiles.clone(), _ => return };
                self.select(tiles, matches!(act, Act::Select(_)));
            }
            Act::Favorite => self.favorite_targets(false),
            Act::Clear => self.clear_selection(),
            Act::MoveTo => self.ask_where(true, false),
            Act::CopyTo => self.ask_where(false, false),
            Act::Delete => self.ask_delete(false),
            Act::ProgressButton => self.progress_button(),
            Act::Undo => self.undo(),
            Act::InfoHeart | Act::LargeHeart => if let Some(photo) = self.chosen() {
                let favorite = !self.photos[photo].favorite;
                self.set_favorite(&[photo], favorite);
                if favorite { self.pop(act); }
            }
            Act::InfoTurn(by) | Act::Turn(by) => if let Some(photo) = self.chosen() { self.turn(&[photo], by); }
            Act::ViewLarge => if self.large.open { self.put_away() } else { self.view() },
            Act::CopyRecipe => self.copy_recipe(),
            Act::Reveal => self.command(Command::Reveal, false),
            Act::Previous => self.step(-1),
            Act::Next => self.step(1),
            Act::CloseLarge => self.put_away(),
            Act::Full => self.set_full(!self.full),
            Act::Slides => if self.slides { self.stop_slides() } else { self.start_slides() },
            Act::LargeSelect => if let Some(photo) = self.chosen() { self.toggle(photo); }
            Act::Play | Act::FilmButton => self.play_or_pause(),
            Act::Mute => self.mute(),
            Act::Update => self.ask_to_update(),
            Act::AskMain => self.answer(true),
            Act::AskSide => self.answer(false),
            Act::CutCenter => self.center_cutting(),
            Act::Menu(at) => {
                let command = self.menu.as_ref().and_then(|menu| menu.items.get(at)).filter(|item| item.enabled).and_then(|item| item.command.clone());
                if let Some(command) = command {
                    let place = self.menu.take().map_or((0.0, 0.0), |menu| menu.at);
                    if command == Command::AddToAlbum { self.choose_album(true, place) } else { self.command(command, true) }
                }
            }
            Act::Sheet | Act::InfoPicture | Act::Stage | Act::FilmBar | Act::Seek | Act::Volume | Act::Cutout | Act::CutZoom | Act::AskPage | Act::AskField | Act::MenuPage | Act::Thumb(_) | Act::Track(_) | Act::Pane(_) | Act::Edge(_) => {}
        }
    }

    pub fn command(&mut self, command: Command, menu: bool) {
        match command {
            Command::View => if self.large.open { self.put_away() } else { self.view() },
            Command::Favorite => self.favorite_targets(menu),
            Command::Turn(by) => { let photos = self.targets(menu); self.turn(&photos, by); }
            Command::Cut => self.copy(true, menu),
            Command::Copy => self.copy(false, menu),
            Command::MoveTo => self.ask_where(true, menu),
            Command::CopyTo => self.ask_where(false, menu),
            Command::Rename => self.ask_rename(),
            Command::CopyPath => self.copy_path(menu),
            Command::GoToFolder => if let Some(photo) = self.chosen() { let file: MediaFile = self.photos[photo].main().clone(); self.open_folder(file.folder(), Some(file.path.clone())); }
            Command::OpenOutside => if let Some(photo) = self.chosen() { let path = self.photos[photo].path().to_owned(); self.after.push(AfterEvent::Open(path)); }
            Command::Reveal => if !matches!(self.current, Some(Tile::Person(_))) && let Some(path) = self.current_path() { crate::shell::reveal(path); }
            Command::Delete => self.ask_delete(menu),
            Command::Full => self.set_full(!self.full),
            Command::Slides => if self.slides { self.stop_slides() } else { self.start_slides() },
            Command::ChooseApp => self.after.push(AfterEvent::ChooseApp),
            Command::OpenNode(id) => self.open_node(id),
            Command::Pin(folder) => self.toggle_pin(&folder),
            Command::RevealFolder(folder) => self.after.push(AfterEvent::Open(folder)),
            Command::Paste => self.paste(),
            Command::NewFolder => self.ask_new_folder(),
            Command::Reload => self.reload(),
            Command::SelectAll => { let all = self.folder_tiles..self.tiles.len(); self.select(all, true); }
            Command::AddToAlbum => { let place = self.place_of_menu(); self.choose_album(menu, place); }
            Command::PutInto(album, menu) => { let shots = self.shots(&self.targets(menu)); self.put_into(album, shots); }
            Command::NewAlbum(menu) => { let shots = self.shots(&menu.map_or_else(|| self.ticked(), |menu| self.targets(menu))); self.ask_new_album(shots); }
            Command::TakeOut => self.take_out(menu),
            Command::NamePerson(who) => self.ask_name(who),
            Command::Cover(who) => self.ask_cover_of(who),
            Command::CoverHere => self.ask_cover_here(menu),
            Command::NewestCover(who) => self.use_newest_cover(who),
            Command::HidePerson(who, hidden) => self.hide_person(who, hidden),
            Command::NotPerson => self.not_person(menu),
            Command::LeaveOut(folder) => self.leave_out_folder(&folder),
            Command::AddPeopleFolder => self.choose_people_folder(),
            Command::StopLooking => self.stop_finding(),
            Command::LookAgain => self.find_people(),
            Command::ShowHiddenPeople => { self.finding.all = !self.finding.all; self.filter(false); self.describe(); }
            Command::ForgetPeople => self.ask("Forget all people?".into(), "Their names are gone then, too, and nobody is looked for any more. The photos stay as they are.".into(), "Forget", None, AskFor::ForgetPeople),
            Command::Hide(folder, hidden) => self.set_hidden(&folder, hidden),
            Command::Secure(folder, true) => self.ask_secure(folder),
            Command::Secure(folder, false) => self.make_open(&folder),
            Command::OpenSecure => self.open_scope(Scope::Secure),
            Command::Lock => self.lock(),
            Command::ChangePin => self.ask_pin(PinStep::Old),
            Command::OpenAlbum(id) => self.open_scope(Scope::Album(id)),
            Command::RenameAlbum(id) => self.ask_rename_album(id),
            Command::DeleteAlbum(id) => self.ask_delete_album(id),
        }
    }

    // ---- Menus ----

    fn open_menu(&mut self, act: &Act, at: (f32, f32)) {
        if self.ask.is_some() { return; }
        fn item(label: impl Into<String>, keys: &'static str, command: Command) -> Item { Item { label: label.into(), keys, command: Some(command), enabled: true } }
        let line = Item::line;
        let in_album = matches!(self.scope, Scope::Album(_));
        let when = |enabled: bool, item: Item| Item { enabled, ..item };
        let items = match act {
            Act::Tile(tile @ Tile::Folder(i)) => {
                let folder = self.folders[*i].entry.path.clone();
                self.choose(*tile, true);
                let mut items = vec![item("Open", "Enter", Command::View)];
                if self.scope == Scope::Secure { items.push(item("Take out of secure folders", "", Command::Secure(folder.clone(), false))); }
                if !self.data.veil.secures(&folder) { items.push(item(self.pin_text(&folder), "", Command::Pin(folder.clone()))); }
                if self.can_hide(&folder) { items.extend([line(), item("Hide", "", Command::Hide(folder.clone(), true))]); }
                if self.can_secure(&folder) { items.push(item("Add to secure folders", "", Command::Secure(folder, true))); }
                items.extend([line(), item("Rename", "F2", Command::Rename), item("Copy path", "Ctrl+Shift+C", Command::CopyPath), item("Show in File Explorer", "", Command::Reveal), line(), item("Delete", "Del", Command::Delete)]);
                items
            }
            Act::Tile(tile @ Tile::Person(i)) => { self.choose(*tile, true); self.person_menu(*i) }
            Act::NamePerson(i) => { self.choose(Tile::Person(*i), true); self.person_menu(*i) }
            Act::Tile(Tile::Photo(_)) | Act::Tick(_) | Act::Love(_) | Act::Stage | Act::InfoPicture => {
                let tile = match act { Act::Tick(i) | Act::Love(i) => Some(Tile::Photo(*i)), Act::Tile(tile) => Some(*tile), _ => self.current };
                let Some(tile @ Tile::Photo(_)) = tile else { return };
                self.choose(tile, true);
                let photos = self.targets(true);
                let all = photos.iter().all(|&i| self.photos[i].favorite);
                let mut items = vec![
                    if self.large.open { item("Close preview", "Esc", Command::View) } else { item("View large", "Enter", Command::View) },
                    item(if self.full { "Leave full screen" } else { "Full screen" }, "F11", Command::Full), item(if self.slides { "Stop the slideshow" } else { "Slideshow" }, "S", Command::Slides), line(),
                    item(if all { "Remove from favorites" } else { "Add to favorites" }, "F", Command::Favorite), item("Add to album", "A", Command::AddToAlbum)];
                if in_album { items.push(item("Remove from album", "Del", Command::TakeOut)); }
                if let Scope::Person(_) = self.scope { items.extend([when(photos.len() == 1, item("Change cover image", "", Command::CoverHere)), item("Not this person", "", Command::NotPerson)]); }
                items.extend([line(),
                    item("Turn left", "Shift+R", Command::Turn(3)), item("Turn right", "R", Command::Turn(1)), line(),
                    item("Cut", "Ctrl+X", Command::Cut), item("Copy", "Ctrl+C", Command::Copy), item("Move to", "", Command::MoveTo), item("Copy to", "", Command::CopyTo), line(),
                    item("Rename", "F2", Command::Rename), item("Copy path", "Ctrl+Shift+C", Command::CopyPath)]);
                if self.scope != Scope::Folder { items.push(item("Go to its folder", "", Command::GoToFolder)); }
                items.push(when(photos.len() == 1, item("Open with Windows", "", Command::OpenOutside)));
                if crate::update::is_installed() { items.push(item("Always open photos with Gallery+", "", Command::ChooseApp)); }
                items.extend([item("Show in File Explorer", "", Command::Reveal), line(),
                    if in_album { item(if photos.len() == 1 { "Delete the photo" } else { "Delete the photos" }, "", Command::Delete) } else { item("Delete", "Del", Command::Delete) }]);
                items
            }
            Act::Node(id) | Act::Expand(id) => {
                let Some(folder) = self.folder_of(act) else { return };
                let mut items = Vec::new();
                if self.data.veil.hides(&folder) { items.push(item("Unhide", "", Command::Hide(folder.clone(), false))); }
                else {
                    items.extend([item("Open", "", Command::OpenNode(*id)), item(self.pin_text(&folder), "", Command::Pin(folder.clone()))]);
                    if self.can_hide(&folder) { items.extend([line(), item("Hide", "", Command::Hide(folder.clone(), true))]); }
                    if self.can_secure(&folder) { items.push(item("Add to secure folders", "", Command::Secure(folder.clone(), true))); }
                    items.push(line());
                }
                items.push(item("Show in File Explorer", "", Command::RevealFolder(folder)));
                items
            }
            Act::Scope(Scope::Secure) => vec![item("Open", "", Command::OpenSecure), when(self.unlocked, item("Lock", "", Command::Lock)), item("Change PIN", "", Command::ChangePin)],
            Act::Scope(Scope::Album(id)) => vec![item("Open", "", Command::OpenAlbum(*id)), item("Rename", "", Command::RenameAlbum(*id)), line(), item("Delete the album", "", Command::DeleteAlbum(*id))],
            Act::Sheet | Act::Pane(Pane::Sheet) if let Scope::Album(id) = self.scope => vec![when(self.can_paste(), item("Paste", "Ctrl+V", Command::Paste)), when(!self.tiles.is_empty(), item("Select all", "Ctrl+A", Command::SelectAll)),
                item("Reload", "F5", Command::Reload), line(), item("Rename the album", "", Command::RenameAlbum(id)), item("Delete the album", "", Command::DeleteAlbum(id))],
            Act::Sheet | Act::Pane(Pane::Sheet) if self.scope == Scope::People => { if self.finding.on { self.list_people_folders(at); } return; }
            Act::Sheet | Act::Pane(Pane::Sheet) if self.scope == Scope::Secure => vec![item("Reload", "F5", Command::Reload), line(), item("Lock", "", Command::Lock), item("Change PIN", "", Command::ChangePin)],
            Act::Sheet | Act::Pane(Pane::Sheet) if self.scope != Scope::Nothing => {
                let here = !self.scope.is_gathered();
                vec![when(self.can_paste(), item("Paste", "Ctrl+V", Command::Paste)), when(here, item("New folder", "Ctrl+Shift+N", Command::NewFolder)),
                    when(here && !self.data.veil.secures(&self.folder), item(self.pin_text(&self.folder), "", Command::Pin(self.folder.clone()))), item("Reload", "F5", Command::Reload), line(),
                    when(here, item("Show in File Explorer", "", Command::RevealFolder(self.folder.clone())))]
            }
            _ => return,
        };
        self.focus = Focus::Sheet;
        self.menu = Some(Menu::new(at, items));
        self.dirty = true;
    }

    pub fn close_menu(&mut self) { if self.menu.take().is_some() { self.dirty = true; } }

    /// The menu of what is chosen, for the keyboard.
    fn open_menu_here(&mut self) {
        let place = self.place_of_menu();
        self.open_menu(&self.current.map_or(Act::Sheet, Act::Tile), place);
        self.menu_step(1);
    }

    /// Where a menu opens that isn't opened with the mouse.
    fn place_of_menu(&self) -> (f32, f32) {
        let act = self.current.map_or(Act::Sheet, Act::Tile);
        let place = if self.large.open { self.large.stage } else { self.zone(&act).map_or(self.scrolls[Pane::Sheet as usize].view, |zone| zone.rect) };
        (place.x + place.w.min(400.0) / 2.0, place.y + place.h.min(300.0) / 2.0)
    }

    fn menu_step(&mut self, by: isize) {
        let Some(menu) = &mut self.menu else { return };
        let count = menu.items.len() as isize;
        let mut at = menu.chosen.map_or(if by > 0 { -1 } else { count }, |at| at as isize);
        for _ in 0..count {
            at = (at + by).rem_euclid(count);
            if menu.items[at as usize].enabled { menu.chosen = Some(at as usize); break; }
        }
        if let Some(at) = menu.chosen {
            let (y, view) = (menu.items[..at].iter().map(Item::height).sum::<f32>(), menu.height() - 10.0 - menu.most);
            menu.from = menu.from.min(y).max(y + menu.items[at].height() - view).clamp(0.0, menu.most);
        }
        self.dirty = true;
    }

    // ---- Keyboard ----

    /// A key was pressed. False if it means nothing here.
    pub fn key(&mut self, key: VIRTUAL_KEY, held: Held) -> bool {
        self.hide_tip();
        if self.auto.is_some() { self.stop_auto(); if key == VK_ESCAPE { return true; } }
        if key == VK_ESCAPE && matches!(self.grab, Some(Grab::Album { moving: true, .. })) { self.mouse_lost(); return true; }
        let Held { ctrl, shift, alt } = held;
        // The right Alt key counts as both, and only writes letters.
        let ctrl = ctrl && !alt;
        self.dirty = true;
        if self.menu.is_some() {
            match key {
                VK_ESCAPE | VK_MENU | VK_F10 => self.menu = None,
                VK_UP => self.menu_step(-1),
                VK_DOWN | VK_TAB => self.menu_step(1),
                VK_RETURN | VK_SPACE => if let Some(at) = self.menu.as_ref().and_then(|menu| menu.chosen) {
                    self.run(Act::Menu(at));
                    // One menu can lead to another.
                    if self.menu.is_some() { self.menu_step(1); }
                }
                _ => {}
            }
            return true;
        }
        if key == VK_TAB && !ctrl && !alt { if self.quiet { self.stir(); return true; } self.move_focus(if shift { -1 } else { 1 }); return true; }
        if let Focus::Zone(act) = self.focus.clone() && matches!(key, VK_RETURN | VK_SPACE) && !ctrl && !alt { self.run(act); if self.menu.is_some() { self.menu_step(1); } return true; }
        if self.ask.is_some() { return self.ask_key(key, ctrl, shift); }
        if key == VK_F11 { self.set_full(!self.full); return true; }
        if self.focus == Focus::Search && !alt { return self.search_key(key, ctrl, shift); }
        match key {
            VK_ESCAPE if self.full => self.set_full(false),
            VK_ESCAPE if self.large.open => self.put_away(),
            VK_F5 => self.reload(),
            VK_F if ctrl && !shift => { self.close_large(); self.run(Act::Search); }
            VK_UP if alt => self.go_up(),
            VK_LEFT if alt => if self.large.open { self.put_away() } else { self.go_back() },
            VK_RIGHT if alt => if !self.large.open { self.go_forward(); },
            VK_BROWSER_BACK => if self.large.open { self.put_away() } else { self.go_back() },
            VK_BROWSER_FORWARD => if !self.large.open { self.go_forward(); },
            VK_BACK if !self.large.open => self.go_up(),
            VK_Z if ctrl => self.undo(),
            VK_V if ctrl => self.paste(),
            VK_N if ctrl && shift => self.ask_new_folder(),
            VK_APPS => self.open_menu_here(),
            VK_F10 if shift => self.open_menu_here(),
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN if self.current.is_none() && !self.tiles.is_empty() => self.choose(self.tiles[0], true),
            _ if self.current.is_some() && !alt => { if !self.tile_key(key, ctrl, shift) { return false; } }
            _ => return false,
        }
        true
    }

    fn tile_key(&mut self, key: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let large = self.large.open;
        // The arrows belong to the photos again.
        if matches!(key, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END) { self.focus = Focus::Sheet; }
        match key {
            VK_A if ctrl => self.command(Command::SelectAll, false),
            VK_C if ctrl => if shift { self.copy_path(false) } else { self.copy(false, false) },
            VK_X if ctrl => self.copy(true, false),
            _ if ctrl => return false,
            VK_LEFT => self.step(-1),
            VK_RIGHT => self.step(1),
            VK_UP | VK_DOWN if large => { if self.large.film_path.is_none() { return false; } let volume = self.data.volume + if key == VK_UP { 0.05 } else { -0.05 }; self.set_volume(volume); self.data.save_settings(); }
            VK_UP => self.step_row(-1),
            VK_DOWN => self.step_row(1),
            VK_PRIOR | VK_NEXT if !large => { let scroll = &mut self.scrolls[Pane::Sheet as usize]; scroll.by(scroll.view.h * 0.9 * if key == VK_PRIOR { -1.0 } else { 1.0 }); }
            VK_HOME if !large => if let Some(&tile) = self.tiles.first() { self.choose(tile, true); },
            VK_END if !large => if let Some(&tile) = self.tiles.last() { self.choose(tile, true); },
            VK_F => self.favorite_targets(false),
            VK_A => { self.command(Command::AddToAlbum, false); if self.menu.is_some() { self.menu_step(1); } }
            VK_R => { let photos = self.targets(false); self.turn(&photos, if shift { 3 } else { 1 }); }
            VK_S => self.command(Command::Slides, false),
            VK_OEM_PLUS | VK_ADD if large => { let middle = self.large.stage.center(); self.wheel_large(middle, 1.0); }
            VK_OEM_MINUS | VK_SUBTRACT if large => { let middle = self.large.stage.center(); self.wheel_large(middle, -1.0); }
            VK_0 | VK_NUMPAD0 if large => self.unzoom(true),
            VK_SPACE if self.slides => { self.stop_slides(); if self.large.is_playing() { self.play_or_pause(); } }
            VK_M if large && self.large.film_path.is_some() => self.mute(),
            VK_F2 => self.ask_rename(),
            // In an album, the files are only deleted with the menu.
            VK_DELETE => if matches!(self.scope, Scope::Album(_)) { self.take_out(false) } else { self.ask_delete(false) },
            VK_SPACE if large && self.large.film_path.is_some() => self.play_or_pause(),
            VK_SPACE => match self.chosen() { Some(photo) => self.toggle(photo), None => return false },
            VK_RETURN => if large { self.put_away() } else { self.view() },
            VK_ESCAPE if self.photos.iter().any(|photo| photo.selected) => self.clear_selection(),
            _ => return false,
        }
        true
    }

    fn search_key(&mut self, key: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        if key == VK_F5 { self.reload(); return true; }
        if key == VK_ESCAPE && !self.search.is_empty() { self.search.set(""); self.set(Timer::Search, 1); }
        if matches!(key, VK_ESCAPE | VK_RETURN | VK_DOWN) { self.focus = Focus::Sheet; return true; }
        match self.search.key(self.window, key, ctrl, shift) {
            Did::Nothing => return false,
            Did::Moved => {}
            Did::Changed => self.set(Timer::Search, 180),
        }
        self.start_blinking();
        true
    }

    fn ask_key(&mut self, key: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        match key {
            VK_ESCAPE => self.answer(false),
            VK_RETURN => self.answer(true),
            _ if self.cutting_key(key) => {}
            _ => {
                let window = self.window;
                let Some(field) = self.ask.as_mut().and_then(|ask| ask.field.as_mut()) else { return false };
                if field.key(window, key, ctrl, shift) == Did::Nothing { return false; }
                self.focus = Focus::Ask;
                self.start_blinking();
            }
        }
        true
    }

    /// A letter was typed.
    pub fn letter(&mut self, unit: u16) {
        let did = match (&self.focus, &mut self.ask) {
            (Focus::Ask, Some(ask)) => ask.field.as_mut().map_or(Did::Nothing, |field| field.letter(unit)),
            (Focus::Search, None) => { let did = self.search.letter(unit); if did == Did::Changed { self.set(Timer::Search, 180); } did }
            _ => return,
        };
        if did != Did::Nothing { self.start_blinking(); self.dirty = true; }
    }

    /// Puts a whole text into one of the fields.
    pub fn type_in(&mut self, act: &Act, text: &str) {
        match act {
            Act::Search => { self.search.set(text); self.set(Timer::Search, 1); }
            Act::AskField => if let Some(field) = self.ask.as_mut().and_then(|ask| ask.field.as_mut()) { field.set(text); },
            _ => {}
        }
        self.dirty = true;
    }

    /// Where a program for writing Chinese or Japanese puts its window.
    pub fn caret(&self) -> Option<(f32, f32)> {
        match (&self.focus, &self.ask) { (Focus::Ask, Some(ask)) => ask.field.as_ref().map(|field| field.caret_at), (Focus::Search, _) => Some(self.search.caret_at), _ => None }
    }

    /// The Tab key goes from one thing to the next. The photos count as one, because the arrow keys go through them.
    fn move_focus(&mut self, by: isize) {
        let first = self.zones.iter().rposition(|zone| zone.act == Act::AskPage).map_or(0, |at| at + 1);
        let stops: Vec<Act> = self.zones[first..].iter().filter(|zone| zone.focus && zone.enabled && zone.rect.w > 0.0).map(|zone| zone.act.clone()).collect();
        if stops.is_empty() { return; }
        let now = match &self.focus { Focus::Sheet => Act::Sheet, Focus::Search => Act::Search, Focus::Ask => Act::AskField, Focus::Zone(act) => act.clone() };
        let next = match stops.iter().position(|stop| *stop == now) { Some(at) => (at as isize + by).rem_euclid(stops.len() as isize) as usize, None if by > 0 => 0, None => stops.len() - 1 };
        self.focus_on(stops[next].clone());
    }

    pub fn focus_on(&mut self, act: Act) {
        self.focus = match act { Act::Sheet | Act::Stage | Act::Tile(_) => Focus::Sheet, Act::Search => Focus::Search, Act::AskField => Focus::Ask, act => Focus::Zone(act) };
        match &mut self.focus {
            Focus::Search => { self.search.select_all(); self.start_blinking(); }
            Focus::Ask => { if let Some(field) = self.ask.as_mut().and_then(|ask| ask.field.as_mut()) { field.select_all(); } self.start_blinking(); }
            _ => {}
        }
        self.dirty = true;
    }
}

/// How long the grip of a scroll bar is.
pub fn thumb_height(track: f32, content: f32) -> f32 { (track * track / content.max(track).max(1.0)).max(40.0).min(track) }

/// Where the grip is.
pub fn thumb(track: Rect, at: f32, content: f32) -> Rect {
    let h = thumb_height(track.h, content);
    let most = (content - track.h).max(1.0);
    Rect::new(track.x, track.y + (track.h - h) * (at / most).clamp(0.0, 1.0), track.w, h)
}

pub const SHOWS: [(Show, &str); 5] = [(Show::All, "All"), (Show::Photos, "Photos"), (Show::Raw, "RAW"), (Show::Videos, "Videos"), (Show::Favorites, "")];
pub const SORTS: [Sort; 4] = Sort::ALL;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grips_and_speed() {
        assert_eq!(thumb_height(500.0, 100_000.0), 40.0);
        assert_eq!(thumb_height(500.0, 1000.0), 250.0);
        assert_eq!(thumb(Rect::new(0.0, 10.0, 10.0, 500.0), 500.0, 1000.0), Rect::new(0.0, 260.0, 10.0, 250.0));
        assert_eq!((speed(5.0), speed(-12.0)), (0.0, 0.0));
        assert!(speed(100.0) > speed(50.0) * 3.0 && speed(-100.0) == -speed(100.0) && speed(5000.0) == FASTEST);
    }
}
