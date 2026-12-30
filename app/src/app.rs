//! Where the window is, what it lists, and the photo or folder that is chosen. Knows nothing of Windows' window itself, so the checks can use it alone.

use crate::covers::Cutting;
use crate::data::{DETAILS, Data, SIDE, Sort, TileSize, within};
use crate::desk::{Desk, Message, Post, SmallKey, Task, Watch};
use crate::hiding::PinStep;
use crate::input::{Auto, Grab, Menu};
use crate::large::LargeView;
use crate::media::{self, FolderEntry, Glance, Kind, Listing, MediaFile, Shot, is_same, key, name_of, parent};
use crate::meta::Info;
use crate::people::Who;
use crate::persons::{Finding, Person, id_of};
use crate::pictures::Shape;
use crate::time::{self, Moment, Ticks};
use crate::tree::Tree;
use crate::update::{Source, Update};
use crate::words::{count, fold, number, size};
use kit::system::why;
use kit::edit::Edit;
use kit::ui::Zone;
use kit::windows::Win32::Foundation::HWND;
use kit::windows::Win32::UI::Shell::{FOLDERID_Pictures, FOLDERID_Profile};
use kit::windows::core::HSTRING;
use kit::{Icon, Picture, Pixels, Rect};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scope {
    Folder, Deep, Favorites, Album(u64),
    /// Everybody who was found in the photos, and the photos of one of them.
    People, Person(u32),
    /// The folders that only the PIN opens.
    Secure,
    /// Nothing at all, until somebody chooses something in the side bar.
    Nothing,
}

impl Scope {
    /// Photos from anywhere, rather than those of the open folder.
    pub fn is_gathered(self) -> bool { !matches!(self, Scope::Folder | Scope::Deep) }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show { All, Photos, Raw, Videos, Favorites }

/// Anything on the sheet, by its place in the lists of folders, photos and people.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tile { Folder(usize), Photo(usize), Person(usize) }

/// The parts of the window that scroll.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pane { Sheet, Tree, Info, Albums }

/// The lines that can be dragged: beside the side bar, and beside the details.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge { Side, Details }

/// Everything in the window that can be pointed at.
#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    Back, Forward, Up, Crumb(usize), Scope(Scope), ChooseFolder, Albums, NewAlbum, Pinned, Node(u32), Expand(u32),
    FindPeople, PeopleFolders, NamePerson(usize), Name, Lock, ChangePin,
    Forget, NewFolder, SelectAll, Search, Reload, Show(Show), Sort(Sort), Size(TileSize), FoldersOnTop,
    Sheet, Tile(Tile), Tick(usize), Love(usize), Select(usize), Unselect(usize),
    Favorite, AddToAlbum, TakeOut, Clear, MoveTo, CopyTo, Delete, ProgressButton, Undo,
    InfoPicture, InfoHeart, InfoTurn(u8), ViewLarge, CopyRecipe, Reveal,
    Stage, Previous, Next, CloseLarge, Full, Slides, LargeHeart, Turn(u8), LargeSelect, Play, FilmBar, FilmButton, Seek, Mute, Volume,
    Update, AskPage, AskMain, AskSide, AskField, Cutout, CutZoom, CutCenter, MenuPage, Menu(usize), Thumb(Pane), Track(Pane), Pane(Pane), Edge(Edge),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Focus { Sheet, Search, Ask, Zone(Act) }

/// A small picture, made for one size.
#[derive(Default)]
pub struct Small { pub picture: Option<Picture>, pub shape: Option<Shape>, pub used: u64 }

impl Small {
    /// Nothing could be made of the file.
    pub fn is_none(&self) -> bool { self.shape.is_some() && self.picture.is_none() }
}

/// One press of the shutter: a photo, a photo with its RAW file, or a video.
pub struct Photo {
    pub id: u32, pub files: Shot, pub favorite: bool, pub selected: bool,
    /// Waiting to be pasted somewhere else.
    pub cut: bool,
    /// Quarter turns to the right, as the user wants it.
    pub turn: u8,
    /// The folder it is in, set where photos of several folders are shown together.
    pub place: Option<String>,
    pub info: Option<Info>, pub size: Option<(u32, u32)>,
    /// Whether its settings were looked for, and also its size.
    pub looked: bool, pub known: bool,
    pub taken: Moment, pub small: Small,
}

impl Photo {
    pub fn main(&self) -> &MediaFile { &self.files[0] }
    pub fn path(&self) -> &str { &self.files[0].path }
    pub fn name(&self) -> &str { self.files[0].stem() }
    pub fn is_video(&self) -> bool { self.files[0].kind == Kind::Video }
    pub fn has_raw(&self) -> bool { self.files.iter().any(|file| file.kind == Kind::Raw) }
    pub fn bytes(&self) -> u64 { self.files.iter().map(|file| file.size).sum() }
    pub fn film(&self) -> Option<&str> { Some(&self.info.as_ref()?.recipe.as_ref()?.film) }
    /// The last line under the picture.
    pub fn note(&self) -> Option<&str> { self.film().or(self.place.as_deref()) }
    pub fn format(&self) -> String {
        self.files.iter().map(|file| match file.kind { Kind::Jpeg => "JPEG".into(), Kind::Heif => "HEIF".into(), Kind::Raw => "RAW".into(), Kind::Video => "Video".into(), _ => file.extension().to_uppercase() }).collect::<Vec<String>>().join(" + ")
    }
    pub fn spoken(&self) -> String {
        let mut name = format!("{}, {}, {}", self.name(), self.format(), size(self.bytes()));
        if let Some(note) = self.note() { name = format!("{name}, {note}"); }
        if self.favorite { name.push_str(", favorite"); }
        if self.selected { name.push_str(", selected"); }
        name
    }
}

/// One of the small pictures on a folder.
pub struct Mini { pub file: MediaFile, pub favorite: bool, pub turn: u8, pub small: Small }

pub struct Folder {
    pub id: u32, pub entry: FolderEntry,
    /// Favorites in here and in the folders inside.
    pub hearts: usize,
    pub glance: Option<Glance>,
    /// It couldn't be looked into, so it isn't tried again until the folder is reloaded.
    pub closed: bool, pub minis: Vec<Mini>,
    /// Without a photo or video anywhere in it, so it isn't shown.
    pub bare: bool,
}

impl Folder {
    pub fn contents(&self) -> Option<String> {
        let glance = self.glance.as_ref()?;
        Some(match (glance.photos, glance.folders) {
            (0, 0) => "No photos".into(),
            (photos, 0) => count(photos, "photo"),
            (0, folders) => count(folders, "folder"),
            (photos, folders) => format!("{}, {}", count(photos, "photo"), count(folders, "folder")),
        })
    }
}

/// A line of the sheet: a heading, or tiles beside each other. Ranges count in the list of tiles.
pub struct Row { pub y: f32, pub h: f32, pub what: Line }

pub enum Line {
    /// With what can be selected at once, "day" or "all".
    Heading { title: String, tiles: Range<usize>, group: Option<&'static str> },
    Tiles(Range<usize>),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Spot { pub folder: String, pub scope: Scope, pub at: Option<String> }

/// What the bar at the bottom shows.
pub enum Bar { Choose, Working { text: String, part: Option<f32> }, Said { text: String, undo: bool } }

/// What can be taken back.
#[derive(Default)]
pub enum Undo {
    #[default] Nothing,
    Moves(Vec<crate::data::Move>),
    /// Photos that were put into an album or taken out of it.
    Album { id: u64, shots: Vec<Shot>, put: bool },
    /// Who is in which photo, and a folder that was hidden.
    People(crate::people::Change), Hidden(String),
}

pub enum AskFor { Rename { files: Vec<String>, folder: bool }, NewFolder, NewAlbum { shots: Vec<Shot> }, RenameAlbum(u64), DeleteAlbum(u64), Delete { paths: Vec<String>, what: String, folder: Option<String> }, NamePerson(Who), Cover(Who), JoinPeople { from: Who, into: Who }, ForgetPeople, Pin(PinStep), Update }

/// A question in the window itself, sometimes with a line to type in.
pub struct Ask {
    pub title: String, pub detail: String,
    /// The two answers. Without words for the first one, there is only the other.
    pub yes: &'static str, pub no: &'static str,
    pub field: Option<Edit>, pub wrong: Option<String>,
    /// How much of a download is done, from 0 to 1.
    pub part: Option<f32>, pub about: AskFor,
    /// The photo to place in a circle.
    pub cutting: Option<Cutting>,
}

impl Ask { pub fn progress(&self) -> String { self.part.map(|part| format!("Downloading, {:.0}%", part * 100.0)).unwrap_or_default() } }

/// What has to wait until the window has finished what it is doing, because it takes over for a while.
#[derive(Debug, PartialEq)]
pub enum AfterEvent { ChooseFolder, SendTo { shots: Vec<Vec<String>>, moving: bool }, Drag { paths: Vec<String>, may_move: bool }, Open(String), Update(String), ChooseApp, ChoosePeople }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Timer { Search, Watch, Preload, Sharpen, Blink, Tip, Hold, Slides, Rest, Tape, Lock }

/// Whether this is a photo or a video that is there.
pub fn is_photo(path: &str) -> bool { media::kind_of(name_of(path)) != Kind::None && media::is_file(path) }

/// A value on its way to another one. Fast at first, then gentle.
#[derive(Clone, Copy)]
pub struct Glide { from: f32, pub to: f32, start: Instant, length: f32 }

impl Glide {
    pub fn at(to: f32) -> Glide { Glide { from: to, to, start: Instant::now(), length: 0.0 } }
    pub fn go(&mut self, from: f32, to: f32, milliseconds: u32) { *self = Glide { from, to, start: Instant::now(), length: milliseconds as f32 / 1000.0 }; }
    /// How much of the way is done, from 0 to 1.
    pub fn part(&self) -> f32 {
        let part = if self.length <= 0.0 { 1.0 } else { (self.start.elapsed().as_secs_f32() / self.length).min(1.0) };
        1.0 - (1.0 - part).powi(5)
    }
    pub fn now(&self) -> f32 { let part = self.part(); if part >= 1.0 { self.to } else { self.from + (self.to - self.from) * part } }
    pub fn is_moving(&self) -> bool { self.part() < 1.0 }
}

#[derive(Clone, Copy, Default)]
pub struct Scroll { pub at: f32, pub to: f32, pub view: Rect, pub content: f32 }

impl Scroll {
    pub fn most(&self) -> f32 { (self.content - self.view.h).max(0.0) }
    pub fn by(&mut self, distance: f32) { self.to = (self.to + distance).clamp(0.0, self.most()); }
    pub fn jump(&mut self, to: f32) { self.to = to.clamp(0.0, self.most()); self.at = self.to; }
}

pub struct App {
    pub data: Data,
    pub post: Post,
    pub desk: Desk,
    pub window: HWND,
    pub after: Vec<AfterEvent>,
    /// Something changed, so the window has to be drawn again.
    pub dirty: bool,
    /// Something is on its way, so the next picture has to follow right after this one.
    pub moving: bool,
    /// Windows' own setting for things that move.
    pub lively: bool,
    timers: Vec<(Timer, Instant)>,
    pub frame: u64,
    pub drawn: Instant,

    // Where it is
    pub folder: String,
    pub scope: Scope,
    pub back: Vec<Spot>,
    forward: Vec<Spot>,
    pub visit: u64,
    listing: u64,
    cancel: Arc<AtomicBool>,
    at: Option<String>,
    watch: Option<Watch>,
    pub listed: bool,
    pub detail: String,
    pub trouble: Option<String>,
    pub missing: usize,
    /// The drive, and what is free on it. Nothing in the middle means that it was asked and didn't say.
    pub space: Option<(String, Option<Option<(u64, u64)>>)>,

    // What is there
    ids: u32,
    pub folders: Vec<Folder>,
    /// New folders that were made here. They are shown even while there is nothing in them.
    pub made: HashSet<String>,
    pub photos: Vec<Photo>,
    photo_at: HashMap<u32, usize>,
    pub persons: Vec<Person>,
    pub finding: Finding,
    /// The PIN was entered, and nobody left yet.
    pub unlocked: bool,
    pub tiles: Vec<Tile>,
    /// How many folders are kept above everything else. There are none if they are among the photos.
    pub folder_tiles: usize,
    pub rows: Vec<Row>,
    pub columns: usize,
    pub show: Show,
    pub search: Edit,
    pub current: Option<Tile>,
    pub reveal: Option<(Tile, bool)>,
    pub fresh: Vec<(SmallKey, Shape, Option<Pixels>)>,
    pub info_small: (u32, Small),
    pub hearts: usize,

    // Working with files
    pub job: Option<Arc<AtomicBool>>,
    pub job_count: (usize, bool),
    pub bar: Bar,
    pub undo: Undo,
    pub ask: Option<Ask>,
    /// A newer version, if there is one, and the switch that stops its download.
    pub update: Option<Update>,
    pub fetching: Option<Arc<AtomicBool>>,
    pub source: Source,
    pub copied: Option<&'static str>,
    pub recycle: Arc<dyn Fn(&[String], HWND) -> Vec<String> + Send + Sync>,

    pub tree: Tree,
    pub large: LargeView,

    // How it looks and is used
    pub zones: Vec<Zone<Act>>,
    pub mouse: Option<(f32, f32)>,
    pub hot: Option<Act>,
    pub down: Option<Act>,
    pub grab: Option<Grab>,
    pub focus: Focus,
    pub menu: Option<Menu>,
    pub auto: Option<Auto>,
    pub target: Option<Act>,
    pub tip: Option<(Act, (f32, f32))>,
    pub blink: bool,
    pub pops: Vec<(Act, Instant)>,
    pub highlight: Glide,
    pub scrolls: [Scroll; 4],
    /// The photo that Windows was asked to open, until it is on screen, and the folder it is in.
    opened: Option<String>,
    visited: Option<String>,
    /// Where closing that photo leads. Nowhere as soon as somebody goes to another place from there.
    before: Option<Spot>,
    /// Only the photo is shown, on the whole screen, and the mouse was still for so long that not even the buttons are.
    pub full: bool,
    pub quiet: bool,
    /// One photo follows the other by itself.
    pub slides: bool,
    pub narrow: bool,
    /// How wide the window is.
    pub wide: f32,
}

impl App {
    pub fn new(data: Data, post: Post) -> App {
        let hearts = data.favorites.count(&data.veil);
        App {
            desk: Desk::open(post.clone(), data.favorites.clone()), large: LargeView::new(), tree: Tree::default(),
            data, post, window: HWND::default(), after: Vec::new(), dirty: true, moving: false, lively: kit::system::moves(), timers: Vec::new(), frame: 0, drawn: Instant::now(),
            folder: String::new(), scope: Scope::Folder, back: Vec::new(), forward: Vec::new(), visit: 0, listing: 0, cancel: Default::default(), at: None, watch: None,
            listed: false, detail: String::new(), trouble: None, missing: 0, space: None,
            ids: 0, folders: Vec::new(), made: HashSet::new(), photos: Vec::new(), photo_at: HashMap::new(), persons: Vec::new(), finding: Finding::default(), unlocked: false, tiles: Vec::new(), folder_tiles: 0, rows: Vec::new(), columns: 1, show: Show::All, search: Edit::new(200),
            current: None, reveal: None, fresh: Vec::new(), info_small: Default::default(), hearts,
            job: None, job_count: (0, false), bar: Bar::Choose, undo: Undo::Nothing, ask: None, update: None, fetching: None, source: Source::default(), copied: None, recycle: Arc::new(|paths, owner| crate::shell::recycle(paths, owner)),
            zones: Vec::new(), mouse: None, hot: None, down: None, grab: None, focus: Focus::Sheet, menu: None, auto: None, target: None, tip: None, blink: true, pops: Vec::new(),
            highlight: Glide::at(0.0), scrolls: Default::default(), opened: None, visited: None, before: None, full: false, quiet: false, slides: false, narrow: false, wide: 0.0,
        }
    }

    /// Begins with a photo that Windows was asked to open, or with a folder: the one asked for, otherwise the one from last time, otherwise the pictures.
    pub fn start(&mut self, place: Option<String>) {
        self.read_roots();
        self.find_open();
        if place.as_deref().is_some_and(|photo| self.open_photo(photo)) { return; }
        let known = |id| kit::system::known_folder(id).map(|path| path.to_string_lossy().into_owned());
        // One that needs the PIN is asked for once there is something behind the question.
        let secure = place.clone().filter(|folder| media::is_folder(folder) && self.data.veil.secures(folder));
        let choices = [place, self.data.last_folder.clone(), known(&FOLDERID_Pictures), known(&FOLDERID_Profile)];
        let folder = choices.into_iter().flatten().find(|choice| media::is_folder(choice) && !self.data.veil.secures(choice)).unwrap_or("C:\\".into());
        self.open_folder(&folder, None);
        if let Some(secure) = secure { self.open_folder(&secure, None); }
    }

    /// Shows a photo that Windows was asked to open, as if it had been opened from its folder here. Closing it leads back to what was
    /// here before. If that was nothing, the user chooses what to see next.
    /// False if it isn't one, or if somebody is in the middle of something.
    pub fn open_photo(&mut self, photo: &str) -> bool {
        let Some(folder) = parent(photo).filter(|_| is_photo(photo)) else { return false };
        if self.ask.is_some() || self.job.is_some() || self.photos.iter().any(|photo| photo.selected) { return false; }
        self.remember_folder();
        self.close_menu();
        let visiting = self.before.take();
        let first = visiting.is_none();
        let before = visiting.unwrap_or_else(|| if self.folder.is_empty() || self.scope == Scope::Nothing { Spot { folder: folder.to_owned(), scope: Scope::Nothing, at: None } } else { self.here() });
        // Whoever found it on the disk may see it, even if its folder is a secure one.
        self.go_on(Spot { folder: folder.to_owned(), scope: Scope::Folder, at: Some(photo.to_owned()) }, first);
        (self.opened, self.visited, self.before) = (Some(photo.to_owned()), Some(self.folder.clone()), Some(before));
        true
    }

    /// The user is done with the photo on screen.
    pub fn put_away(&mut self) {
        let before = self.before.take();
        self.close_large();
        // What was ticked meanwhile is still there to work with.
        let Some(before) = before.filter(|_| !self.photos.iter().any(|photo| photo.selected)) else { return };
        let same = |spot: &Spot, folder: &str, scope: Scope| spot.scope == scope && is_same(&spot.folder, folder);
        if self.back.last().is_some_and(|last| same(last, &before.folder, before.scope)) { self.back.pop(); }
        if !same(&before, &self.folder, self.scope) { self.go(before, false); }
    }

    /// The app only runs because Windows was asked to open a photo.
    pub fn is_visit(&self) -> bool { self.visited.is_some() }

    /// Looking at a single photo doesn't change where the app begins the next time.
    fn remember_folder(&mut self) {
        let only_visited = self.visited.as_deref().is_some_and(|visited| is_same(visited, &self.folder));
        if !self.folder.is_empty() && !only_visited && !self.data.veil.secures(&self.folder) { self.data.last_folder = Some(self.folder.clone()); self.data.save_settings(); }
    }

    pub fn id(&mut self) -> u32 { self.ids += 1; self.ids }

    // ---- Time ----

    pub fn set(&mut self, timer: Timer, milliseconds: u64) {
        self.cancel(timer);
        self.timers.push((timer, Instant::now() + Duration::from_millis(milliseconds)));
    }

    pub fn cancel(&mut self, timer: Timer) { self.timers.retain(|(other, _)| *other != timer); }
    pub fn is_set(&self, timer: Timer) -> bool { self.timers.iter().any(|(other, _)| *other == timer) }
    pub fn time_until(&self, timer: Timer) -> Option<u64> { self.timers.iter().find(|(other, _)| *other == timer).map(|(_, at)| at.saturating_duration_since(Instant::now()).as_millis() as u64) }
    pub fn next_timer(&self) -> Option<Instant> { self.timers.iter().map(|(_, at)| *at).min() }

    /// Does what is due.
    pub fn tick(&mut self) {
        let now = Instant::now();
        while let Some(i) = self.timers.iter().position(|(_, at)| *at <= now) {
            let (timer, _) = self.timers.swap_remove(i);
            match timer {
                Timer::Search => self.filter(false),
                Timer::Watch if self.job.is_some() => self.set(Timer::Watch, 700),
                Timer::Watch => self.refresh(),
                Timer::Preload => self.want_large(),
                Timer::Sharpen => self.sharpen(),
                Timer::Blink => { self.blink = !self.blink; if matches!(self.focus, Focus::Search | Focus::Ask) { self.set(Timer::Blink, 530); } }
                Timer::Tip => self.show_tip(),
                Timer::Slides => self.next_slide(),
                Timer::Rest => self.rest(),
                Timer::Lock => self.lock(),
                Timer::Hold | Timer::Tape => {}
            }
            self.dirty = true;
        }
    }

    /// Takes in what the others have found.
    pub fn pump(&mut self) {
        for message in self.post.take() {
            match message {
                Message::Counting(listing, files) => if listing == self.listing && !self.listed { self.detail = format!("Looking for photos, {} files so far", number(files)); self.cancel(Timer::Hold); }
                Message::Listed(listing, found) => if listing == self.listing { self.take(found); }
                Message::Small(key, shape, picture) => self.fresh.push((key, shape, picture)),
                Message::Glance(id, glance) => self.take_glance(id, glance),
                Message::Details(id, info) => self.take_info(id, info),
                Message::About(id, info, size) => {
                    if let Some(photo) = self.photo_mut(id) { (photo.size, photo.known) = (photo.size.or(size), true); }
                    self.take_info(id, info);
                }
                Message::Preview(id, shape, loaded) => self.take_preview(id, shape, loaded),
                Message::Sharp(id, shape, loaded) => self.take_sharp(id, shape, loaded),
                Message::Changed(visit) => { if visit == self.visit { self.set(Timer::Watch, 700); } continue; }
                Message::Roots(request, roots) => self.take_roots(request, roots),
                Message::Inside(id, inside) => self.take_inside(id, inside),
                Message::Leaf(id, leaf) => if let Some(node) = self.tree.find_mut(id) { node.leaf = leaf; }
                Message::Space(root, space) => if self.space.as_ref().is_some_and(|(known, _)| *known == root) { self.space = Some((root, Some(space))); }
                Message::JobAt(at, name) => self.show_progress(at, &name),
                Message::Transferred { result, target, moving, photos } => self.transferred(result, &target, moving, photos),
                Message::Undone { back, of } => self.undone(back, of),
                Message::Gathered(album, shots) => self.put_into(album, shots),
                Message::Recycled { gone, of, what, folder } => self.recycled(gone, of, &what, folder),
                Message::Cutting(id, pixels) => self.take_cutting(id, pixels),
                Message::Faces(which, at) => self.take_faces(which, at),
                Message::Film(film, news) => self.take_film(film, news),
                Message::Newest(newest) => self.take_newest(newest),
                Message::FetchedPart(which, part) => self.take_part(which, part),
                Message::Fetched(which, setup) => self.take_setup(which, setup),
            }
            self.dirty = true;
        }
    }

    // ---- Going places ----

    pub fn here(&self) -> Spot { Spot { folder: self.folder.clone(), scope: self.scope, at: self.current_path().map(str::to_owned) } }

    pub fn open_folder(&mut self, folder: &str, at: Option<String>) {
        let folder = if folder.len() > 3 { folder.trim_end_matches('\\') } else { folder }.to_owned();
        self.go(Spot { folder, scope: Scope::Folder, at }, true);
    }

    pub fn open_scope(&mut self, scope: Scope) { if !self.folder.is_empty() { self.go(Spot { folder: self.folder.clone(), scope, at: self.current_path().map(str::to_owned) }, true); } }

    pub fn can_go_back(&self) -> bool { !self.back.is_empty() }
    pub fn can_go_forward(&self) -> bool { !self.forward.is_empty() }
    pub fn can_go_up(&self) -> bool { match self.scope { Scope::Person(_) => true, Scope::Folder | Scope::Deep => parent(&self.folder).is_some() || self.is_secure_root(), _ => false } }
    pub fn ways(&mut self) -> [&mut Vec<Spot>; 2] { [&mut self.back, &mut self.forward] }

    pub fn go_back(&mut self) { if let Some(to) = self.back.pop() { let here = self.here(); self.forward.push(here); self.go(to, false); } }
    pub fn go_forward(&mut self) { if let Some(to) = self.forward.pop() { let here = self.here(); self.back.push(here); self.go(to, false); } }
    pub fn go_up(&mut self) {
        if !self.can_go_up() { return; }
        let folder = self.folder.clone();
        match self.scope {
            Scope::Person(who) => self.go(Spot { folder, scope: Scope::People, at: Some(id_of(who)) }, true),
            // Where it is on the disk is nobody's business.
            _ if self.is_secure_root() => self.go(Spot { at: Some(folder.clone()), folder, scope: Scope::Secure }, true),
            _ => self.open_folder(parent(&folder).unwrap_or(&folder), Some(folder.clone())),
        }
    }

    /// Goes somewhere else, but asks for the PIN first where one is needed.
    pub fn go(&mut self, to: Spot, remember: bool) { if self.is_behind_pin(&to) { self.ask_pin(PinStep::Open(to, remember)); } else { self.go_on(to, remember); } }

    pub fn go_on(&mut self, mut to: Spot, remember: bool) {
        self.data.read_albums();
        if let Scope::Person(who) = to.scope { let now = self.data.people.now(who); to.scope = if self.data.people.is_there(now) { Scope::Person(now) } else { Scope::People }; }
        // Deleted in the meantime, in another window.
        if let Scope::Album(id) = to.scope && self.data.album(id).is_none() { to.scope = Scope::Folder; }
        if remember && !self.folder.is_empty() && self.scope != Scope::Nothing && (&to.folder, to.scope) != (&self.folder, self.scope) { let here = self.here(); self.back.push(here); self.forward.clear(); }
        // Whoever goes on to the folder of a photo that Windows opened wants to be there.
        if self.scope == Scope::Nothing && !to.scope.is_gathered() { self.visited = None; }
        self.close_large();
        self.before = None;
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Default::default();
        self.visit += 1;
        self.opened = None;
        (self.folder, self.scope, self.listed, self.missing, self.trouble) = (to.folder, to.scope, false, 0, None);
        self.folders.clear();
        self.photos.clear();
        self.photo_at.clear();
        self.persons.clear();
        self.tiles.clear();
        self.rows.clear();
        self.folder_tiles = 0;
        self.fresh.clear();
        self.large.forget();
        self.desk.want(Vec::new());
        self.desk.later(std::iter::empty());
        (self.current, self.reveal, self.menu, self.auto) = (None, None, None, None);
        self.scrolls[Pane::Sheet as usize] = Scroll { view: self.scrolls[Pane::Sheet as usize].view, ..Default::default() };
        self.hide_message();
        self.cancel(Timer::Search);
        self.cancel(Timer::Watch);
        self.search.set("");
        if self.scope == Scope::Favorites && self.show == Show::Favorites { self.show = Show::All; }
        self.move_highlight();
        self.watch = None;
        if !self.scope.is_gathered() {
            match Watch::start(&self.folder, self.scope == Scope::Deep, self.visit, self.post.clone()) {
                Ok(watch) => self.watch = Some(watch),
                Err(error) => self.data.log(&format!("Watching {} isn't possible: {}", self.folder, error.message())),
            }
        }
        self.focus = Focus::Sheet;
        self.mind_secure(true);
        self.detail = "Looking for photos".into();
        // Most folders are there at once. Until then the window keeps what it showed, instead of being empty for a moment.
        self.set(Timer::Hold, 90);
        self.list(to.at);
        if self.scope == Scope::People { self.find_people(); }
        self.reveal_in_tree();
        self.ask_space();
        self.dirty = true;
    }

    /// Goes back to the folder if this album is open, and never again to the album.
    pub fn leave_album(&mut self, id: u64) {
        for way in [&mut self.back, &mut self.forward] { way.retain(|spot| spot.scope != Scope::Album(id)); }
        if self.scope == Scope::Album(id) { self.go(Spot { folder: self.folder.clone(), scope: Scope::Folder, at: None }, false); }
    }

    /// Nothing to draw yet, because the next folder is about to be there.
    pub fn is_holding(&self) -> bool { self.is_set(Timer::Hold) }

    fn move_highlight(&mut self) {
        let Some(to) = self.row() else { return };
        if self.highlight.to != to { let from = self.highlight.now(); self.highlight.go(from, to, if self.lively { 220 } else { 0 }); }
    }

    /// Lists the place again after something changed. Photos that are still the same stay as they are, and so does the place scrolled to.
    pub fn refresh(&mut self) {
        if self.folder.is_empty() { return; }
        if !self.scope.is_gathered() && !media::is_folder(&self.folder) {
            // The folder itself was renamed or removed, so go to the closest one that is still there.
            let mut up = self.folder.as_str();
            while !media::is_folder(up) { match parent(up) { Some(above) => up = above, None => { up = "C:\\"; break; } } }
            let up = up.to_owned();
            return self.open_folder(&up, None);
        }
        let at = self.current_path().map(str::to_owned);
        self.list(at);
    }

    /// The window is in use again. Windows only tells about changes right in this folder, but another program may have put photos into the folders inside, or taken them away.
    pub fn come_back(&mut self) { if self.listed && self.scope == Scope::Folder && !self.folders.is_empty() { self.set(Timer::Watch, 1); } }

    pub fn list(&mut self, at: Option<String>) {
        // An earlier wish still counts if this one has none.
        if at.is_some() { self.at = at; }
        self.listing += 1;
        let (listing, folder, scope, cancel, post) = (self.listing, self.folder.clone(), self.scope, self.cancel.clone(), self.post.clone());
        let (marks, gathered, people) = (self.data.all_marks(), self.gathered(), self.data.people.clone());
        let (sight, veil, secure) = (self.sight(), self.data.veil.clone(), if self.unlocked { self.data.vault.folders.clone() } else { Vec::new() });
        std::thread::spawn(move || {
            let found = match scope {
                Scope::Folder => media::list(&folder, &sight).map(|mut found| {
                    // Nearly always done at once. What takes longer is found out when its tile is drawn.
                    found.holds = media::which_hold(&found.folders, &sight, &cancel, Duration::from_millis(400), 8);
                    found
                }),
                Scope::Deep => { let tell = post.clone(); media::list_deep(&folder, &sight, &cancel, &|files| tell.send(Message::Counting(listing, files))) }
                Scope::Favorites | Scope::Album(_) => Ok(media::list_marked(&gathered, &veil, &cancel)),
                Scope::People => { people.look_again(); Ok(Listing { people: people.shown(&veil), ..Default::default() }) }
                Scope::Person(who) => Ok(Listing { shots: media::shots_of(&people.photos_of(who, &veil)), ..Default::default() }),
                Scope::Secure => Ok(media::list_these(&secure)),
                Scope::Nothing => Ok(Listing::default()),
            };
            if cancel.load(Ordering::Relaxed) { return; }
            if let Ok(found) = &found { for marks in marks { marks.recognize(&found.shots); } }
            post.send(Message::Listed(listing, found));
        });
    }

    /// What the album knows, if one is open, and otherwise the favorites.
    pub fn gathered(&self) -> Arc<crate::marks::Marks> {
        match self.scope { Scope::Album(id) => self.data.album(id).map(|album| album.photos.clone()), _ => None }.unwrap_or_else(|| self.data.favorites.clone())
    }

    fn take(&mut self, found: std::io::Result<Listing>) {
        self.cancel(Timer::Hold);
        let found = match found {
            Ok(found) => found,
            Err(error) => {
                self.data.log(&format!("Opening {} failed: {error}", self.folder));
                self.detail = "Can't be opened".into();
                self.trouble = Some(if error.kind() == std::io::ErrorKind::PermissionDenied { "Windows doesn't allow this folder to be opened.".into() } else { format!("This folder can't be opened.\n{}", why(&error)) });
                return;
            }
        };
        let first = !self.listed;
        (self.listed, self.missing, self.trouble) = (true, found.missing, None);
        let was = self.current_path().map(str::to_owned);
        let place = self.current.and_then(|tile| self.place_of(tile));
        let (show_place, sight) = (self.scope != Scope::Folder, self.sight());

        // Everybody stays where they are, but at the end of a search those in the most photos come first. Those with a name are always before the others.
        let stay = self.finding.sorted || self.finding.stop.is_some();
        if self.scope == Scope::People && !stay { self.finding.sorted = true; }
        let places: HashMap<u32, usize> = self.persons.iter().filter(|_| stay).enumerate().map(|(i, one)| (one.shown.who, i)).collect();
        let mut before: HashMap<u32, Person> = std::mem::take(&mut self.persons).into_iter().map(|one| (one.shown.who, one)).collect();
        self.persons = found.people.into_iter().map(|shown| match before.remove(&shown.who) {
            // The old picture stays until there is one of the new face.
            Some(mut one) => { if one.shown.cover != shown.cover { one.small.shape = None; } one.shown = shown; one }
            None => Person::new(shown),
        }).collect();
        if self.scope == Scope::People && !self.persons.iter().any(|one| one.shown.hidden) { self.finding.all = false; }
        self.persons.sort_by_key(|one| (one.shown.name.is_none(), places.get(&one.shown.who).copied().unwrap_or(usize::MAX)));

        let mut before: HashMap<String, Photo> = std::mem::take(&mut self.photos).into_iter().map(|photo| (key(photo.path()), photo)).collect();
        let mut photos = Vec::with_capacity(found.shots.len());
        for files in found.shots {
            let (favorite, turn) = (self.data.favorites.contains(&files), self.data.turns.turn_of(&files));
            let known = before.remove(&key(&files[0].path));
            if let Some(mut known) = known {
                let same = known.files == files;
                (known.favorite, known.turn) = (favorite, turn);
                if !same { let id = self.id(); known = Photo { taken: time::local(files[0].modified), id, files, info: None, size: None, looked: false, known: false, small: Small::default(), ..known }; }
                photos.push(known);
                continue;
            }
            let place = (show_place && !is_same(files[0].folder(), &self.folder)).then(|| name_of(files[0].folder()).to_owned());
            photos.push(Photo { id: self.id(), taken: time::local(files[0].modified), files, favorite, selected: false, cut: false, turn, place, info: None, size: None, looked: false, known: false, small: Small::default() });
        }
        self.photos = photos;
        self.photo_at = self.photos.iter().enumerate().map(|(i, photo)| (photo.id, i)).collect();

        let mut before: HashMap<String, Folder> = std::mem::take(&mut self.folders).into_iter().map(|folder| (key(&folder.entry.path), folder)).collect();
        for (entry, holds) in found.folders.into_iter().zip(found.holds.into_iter().chain(std::iter::repeat(None))) {
            let mut folder = match before.remove(&key(&entry.path)) {
                Some(known) if known.entry == entry => known,
                _ => Folder { id: self.id(), hearts: self.data.favorites.count_in(&entry.path, &sight), entry, glance: None, closed: false, minis: Vec::new(), bare: false },
            };
            if let Some(holds) = holds {
                // Something arrived deep inside, so what was seen before no longer counts.
                if holds && folder.bare { folder.glance = None; }
                folder.bare = !holds && !self.made.contains(&key(&folder.entry.path));
            }
            self.folders.push(folder);
        }
        self.describe();

        self.current = None;
        self.filter(true);
        let at = self.at.take().or(was.clone());
        let next = at.as_deref().and_then(|at| self.tiles.iter().copied().find(|&tile| match tile {
            // The RAW file of a photo stands for the photo, too.
            Tile::Photo(i) => self.photos[i].files.iter().any(|file| is_same(&file.path, at)),
            Tile::Folder(_) | Tile::Person(_) => is_same(self.path_of(tile), at),
        }));
        let next = next.or_else(|| self.tiles.get(place?.min(self.tiles.len().checked_sub(1)?)).copied());
        // Nobody is singled out among the people before the user does it.
        match next.or_else(|| self.first_tile().filter(|_| self.scope != Scope::People)) {
            None => self.leave(),
            // Still the same photo, so nothing moves and nothing closes.
            Some(next) if was.as_deref().is_some_and(|was| is_same(was, self.path_of(next))) => { self.current = Some(next); self.set(Timer::Preload, 1); }
            Some(next) => { self.current = None; self.choose(next, !first || at.is_some()); }
        }
        if self.large.open && !matches!(self.current, Some(Tile::Photo(_))) { self.close_large(); }
        if let Some(opened) = self.opened.take() {
            if self.chosen().is_some_and(|i| self.photos[i].files.iter().any(|file| is_same(&file.path, &opened))) { self.show_large(); }
            else { self.before = None; self.finish(format!("{} can't be shown, because it is hidden.", name_of(&opened)), false); }
        }
        let known: Vec<_> = self.photos.iter().filter(|photo| photo.info.is_none() && !photo.looked).take(5000).map(|photo| (photo.id, photo.main().clone())).collect();
        self.desk.later(known.into_iter());
    }

    /// Nothing is chosen any more.
    fn leave(&mut self) { self.close_large(); self.current = None; }

    pub fn describe(&mut self) {
        // Among the favorites, every photo is one.
        if self.scope == Scope::Nothing { return self.detail.clear(); }
        if self.scope == Scope::People { return self.detail = if self.finding.on { self.describe_people() } else { String::new() }; }
        let secure = self.scope == Scope::Secure;
        let everywhere = self.scope == Scope::Favorites;
        let hearts = if everywhere { 0 } else { self.photos.iter().filter(|photo| photo.favorite).count() };
        let some = |number: usize, noun: &str| (number > 0).then(|| count(number, noun));
        self.detail = crate::words::join([
            (!secure).then(|| count(self.photos.len(), if everywhere { "favorite" } else { "photo" })), some(self.folders.iter().filter(|folder| !folder.bare).count(), "folder"),
            (!self.photos.is_empty()).then(|| size(self.photos.iter().map(Photo::bytes).sum())), some(hearts, "favorite"),
            (self.missing > 0).then(|| format!("{} can't be found right now", number(self.missing))),
        ]);
    }

    fn ask_space(&mut self) {
        let root = media::root(&self.folder);
        if self.space.as_ref().is_none_or(|(known, _)| *known != root) { self.space = Some((root.clone(), None)); }
        let post = self.post.clone();
        // A sleeping or distant drive takes its time.
        std::thread::spawn(move || { let space = media::free_space(&root); post.send(Message::Space(root, space)); });
    }

    pub fn title(&self) -> String {
        match self.scope { Scope::Nothing => String::new(), Scope::Favorites => "Favorites".into(), Scope::People => "People".into(), Scope::Person(who) => self.person_called(who), Scope::Secure => "Secure folders".into(), Scope::Album(id) => self.data.album(id).map_or("Album".into(), |album| album.name.clone()), _ => self.name_of_folder(&self.folder) }
    }

    pub fn reload(&mut self) {
        if self.scope == Scope::People { self.find_people(); }
        self.folders.clear();
        self.tiles.clear();
        self.rows.clear();
        self.folder_tiles = 0;
        self.current = match self.current { Some(Tile::Folder(_)) => None, other => other };
        // As in go(), so that nothing flickers.
        self.set(Timer::Hold, 90);
        self.refresh();
        self.focus = Focus::Sheet;
    }

    // ---- How wide everything is ----

    /// How wide the side bar usually is, and how much room the photos keep in any case.
    fn usual(&self) -> (f32, f32) { let side = if self.narrow { 64.0 } else { SIDE }; (side, (self.wide - side - DETAILS).min(crate::draw::NARROW_BELOW - SIDE - DETAILS)) }

    /// How wide the side bar and the details are now. In a small window, whatever was made wider gives way to the photos.
    pub fn widths(&self) -> (f32, f32) {
        let (usual, least) = self.usual();
        let (side, details) = (if self.narrow { usual } else { self.data.side }, self.data.details);
        let (more, also) = ((side - usual).max(0.0), (details - DETAILS).max(0.0));
        let part = ((least - (self.wide - side - details)) / (more + also).max(1.0)).clamp(0.0, 1.0);
        (side - more * part, details - also * part)
    }

    /// Puts one of the lines here, as far as that is possible. Close to its usual place it goes right there, so that it is easy to put back. The other one stays where it is.
    pub fn move_edge(&mut self, edge: Edge, x: f32) {
        let (side, details) = self.widths();
        let room = self.wide - self.usual().1;
        let near = |wide: f32, usual: f32| if (wide - usual).abs() <= 14.0 { usual } else { within(wide, usual) };
        if !self.narrow { self.data.side = side.round(); }
        self.data.details = details.round();
        match edge {
            Edge::Side => self.data.side = near(x, SIDE).min((room - details).floor()),
            Edge::Details => self.data.details = near(self.wide - x, DETAILS).min((room - side).floor()),
        }
        self.dirty = true;
    }

    // ---- The sheet ----

    pub fn path_of(&self, tile: Tile) -> &str { match tile { Tile::Folder(i) => &self.folders[i].entry.path, Tile::Photo(i) => self.photos[i].path(), Tile::Person(i) => &self.persons[i].id } }
    pub fn current_path(&self) -> Option<&str> { self.current.map(|tile| self.path_of(tile)) }
    /// The chosen photo, if it is one.
    pub fn chosen(&self) -> Option<usize> { match self.current { Some(Tile::Photo(i)) => Some(i), _ => None } }
    pub fn place_of(&self, tile: Tile) -> Option<usize> { self.tiles.iter().position(|&other| other == tile) }
    pub fn photo_mut(&mut self, id: u32) -> Option<&mut Photo> { let i = *self.photo_at.get(&id)?; self.photos.get_mut(i) }
    /// The photos on the sheet, in its order.
    pub fn visible(&self) -> impl DoubleEndedIterator<Item = usize> + Clone + '_ { self.tiles.iter().filter_map(|tile| match tile { Tile::Photo(i) => Some(*i), _ => None }) }
    /// What is chosen if nothing else says so: the first photo, or else the first folder.
    fn first_tile(&self) -> Option<Tile> { self.visible().next().map(Tile::Photo).or(self.tiles.first().copied()) }

    pub fn filter(&mut self, keep_place: bool) {
        if !self.listed { return; }
        self.cancel(Timer::Search);
        let words: Vec<String> = fold(self.search.text()).split_whitespace().map(str::to_owned).collect();
        let fits = |text: &str| { let text = fold(text); words.iter().all(|word| text.contains(word)) };
        let photos: Vec<usize> = (0..self.photos.len()).filter(|&i| {
            let photo = &self.photos[i];
            (match self.show { Show::All => true, Show::Photos => !photo.is_video(), Show::Raw => photo.has_raw(), Show::Videos => photo.is_video(), Show::Favorites => photo.favorite })
                && (words.is_empty() || fits(&format!("{} {} {}", photo.files.iter().map(MediaFile::name).collect::<Vec<_>>().join(", "), photo.film().unwrap_or(""), photo.place.as_deref().unwrap_or(""))))
        }).collect();
        let mut seen = vec![false; self.photos.len()];
        for &i in &photos { seen[i] = true; }

        let whole = matches!(self.scope, Scope::People | Scope::Secure);
        let folders = (0..self.folders.len()).filter(|&i| (whole || self.show == Show::All) && !self.folders[i].bare && (words.is_empty() || fits(&self.folders[i].entry.name))).map(Tile::Folder);
        let (mut tiles, mut sorted): (Vec<Tile>, Vec<Tile>) = if self.data.folders_on_top || whole { (folders.collect(), Vec::new()) } else { (Vec::new(), folders.collect()) };
        self.folder_tiles = tiles.len();
        tiles.extend((0..self.persons.len()).filter(|&i| { let one = &self.persons[i].shown; (self.finding.all || !one.hidden) && (words.is_empty() || fits(one.name.as_deref().unwrap_or(""))) }).map(Tile::Person));
        sorted.extend(photos.into_iter().map(Tile::Photo));
        // A folder has no size of its own, so by size it comes last.
        let bytes = |tile: Tile| match tile { Tile::Photo(i) => self.photos[i].bytes(), _ => 0 };
        if self.data.sort == Sort::Size { sorted.sort_by_key(|&tile| std::cmp::Reverse(bytes(tile))); } else {
            let mut all: Vec<(Tile, Ticks, HSTRING)> = sorted.into_iter().map(|tile| match tile {
                Tile::Photo(i) => (tile, self.photos[i].files[0].modified, HSTRING::from(self.photos[i].name())),
                Tile::Folder(i) => (tile, self.folders[i].entry.created, HSTRING::from(&self.folders[i].entry.name)),
                Tile::Person(_) => (tile, 0, HSTRING::new()),
            }).collect();
            all.sort_by(|a, b| match self.data.sort {
                Sort::Newest => b.1.cmp(&a.1).then_with(|| media::natural(&b.2, &a.2)),
                Sort::Oldest => a.1.cmp(&b.1).then_with(|| media::natural(&a.2, &b.2)),
                _ => media::natural(&a.2, &b.2),
            });
            sorted = all.into_iter().map(|(tile, ..)| tile).collect();
        }
        tiles.append(&mut sorted);
        self.tiles = tiles;
        for (photo, seen) in self.photos.iter_mut().zip(seen) { photo.selected &= seen; }
        self.build_rows();
        if keep_place { return; }
        self.scrolls[Pane::Sheet as usize].jump(0.0);
        if self.current.is_some_and(|tile| self.place_of(tile).is_none()) {
            match self.first_tile() { Some(tile) => self.choose(tile, false), None => self.leave() }
        }
    }

    pub fn build_rows(&mut self) {
        let mut rows = Vec::new();
        let mut y = 0.0;
        let mut add = |h: f32, what: Line| { rows.push(Row { y, h, what }); y += h; };
        let high = self.data.tile.width() * 2.0 / 3.0;
        let is_folder = |at: usize| !matches!(self.tiles[at], Tile::Photo(_));
        // Photos have one line more below their picture.
        let strips = |range: Range<usize>, add: &mut dyn FnMut(f32, Line)| for start in range.clone().step_by(self.columns) {
            let strip = start..(start + self.columns).min(range.end);
            add(high + if strip.clone().all(is_folder) { 64.0 } else { 82.0 }, Line::Tiles(strip));
        };
        if self.folder_tiles > 0 {
            add(44.0, Line::Heading { title: "Folders".into(), tiles: 0..self.folder_tiles, group: None });
            strips(0..self.folder_tiles, &mut add);
        }
        let people = self.scope == Scope::People;
        if people { add(10.0, Line::Heading { title: String::new(), tiles: 0..0, group: None }); strips(0..self.tiles.len(), &mut add); }
        let all = self.folder_tiles..self.tiles.len();
        // Only photos can be selected.
        let group = |range: &Range<usize>, name| (!range.clone().all(is_folder)).then_some(name);
        if people {} else if matches!(self.data.sort, Sort::Newest | Sort::Oldest) {
            let days: Vec<Moment> = self.tiles.iter().map(|tile| match *tile { Tile::Photo(i) => self.photos[i].taken, Tile::Folder(i) => time::local(self.folders[i].entry.created), Tile::Person(_) => Moment::default() }).collect();
            let mut start = all.start;
            while start < all.end {
                let of = days[start];
                let end = (start..all.end).find(|&at| !days[at].same_day(&of)).unwrap_or(all.end);
                add(52.0, Line::Heading { title: of.long_date(), tiles: start..end, group: group(&(start..end), "day") });
                strips(start..end, &mut add);
                start = end;
            }
        } else if !all.is_empty() {
            let folders = all.clone().filter(|&at| is_folder(at)).count();
            let title = if folders == 0 { "Photos" } else if folders == all.len() { "Folders" } else { "Folders and photos" };
            add(52.0, Line::Heading { title: title.into(), tiles: all.clone(), group: group(&all, "all") });
            strips(all, &mut add);
        }
        self.rows = rows;
        let sheet = &mut self.scrolls[Pane::Sheet as usize];
        sheet.content = y;
        let to = sheet.to;
        sheet.jump(to);
    }

    pub fn row_of(&self, tile: Tile) -> Option<usize> {
        let place = self.place_of(tile)?;
        self.rows.iter().position(|row| matches!(&row.what, Line::Tiles(range) if range.contains(&place)))
    }

    pub fn set_columns(&mut self, columns: usize) {
        if columns == self.columns { return; }
        self.columns = columns;
        self.build_rows();
        self.reveal = self.current.map(|tile| (tile, false));
    }

    pub fn set_sort(&mut self, sort: Sort) {
        self.data.sort = sort;
        self.data.save_settings();
        self.filter(false);
        self.reveal = self.current.map(|tile| (tile, false));
    }

    /// Keeps folders above the photos, or puts them among them.
    pub fn set_folders_on_top(&mut self, on_top: bool) {
        self.data.folders_on_top = on_top;
        self.data.save_settings();
        self.filter(false);
        self.reveal = self.current.map(|tile| (tile, false));
    }

    pub fn set_tile_size(&mut self, size: TileSize) {
        if self.data.tile == size { return; }
        self.data.tile = size;
        self.data.save_settings();
        self.build_rows();
        self.reveal = self.current.map(|tile| (tile, false));
    }

    /// Makes this the chosen photo or folder.
    pub fn choose(&mut self, tile: Tile, scroll: bool) {
        let changed = self.current != Some(tile);
        let step = match (self.current, tile) { (Some(was @ Tile::Photo(_)), Tile::Photo(_)) if self.large.open => self.place_of(tile).cmp(&self.place_of(was)) as i32, _ => 0 };
        let leaving = if changed && self.large.open { self.shown() } else { None };
        if changed { self.close_film(); self.unzoom(false); self.scrolls[Pane::Info as usize].jump(0.0); self.copied = None; }
        self.current = Some(tile);
        if scroll { self.reveal = Some((tile, true)); }
        self.dirty = true;
        let Tile::Photo(_) = tile else { if self.large.open { self.close_large(); } return };
        if !self.large.open { self.set(Timer::Preload, 200); return; }
        if changed { self.slide(step, leaving); self.find_film(); if self.slides { self.set(Timer::Slides, crate::large::SLIDE); } }
        self.want_large();
    }

    /// One further. The large view only knows photos, the sheet also steps onto folders.
    pub fn step(&mut self, by: isize) {
        let next = if self.large.open { self.beside(by).map(Tile::Photo) } else { self.current.and_then(|tile| self.tiles.get(self.place_of(tile)?.checked_add_signed(by)?).copied()) };
        if let Some(next) = next { self.choose(next, true); }
    }

    pub fn step_row(&mut self, by: isize) {
        let Some((row, place)) = self.current.and_then(|tile| Some((self.row_of(tile)?, self.place_of(tile)?))) else { return };
        let Line::Tiles(range) = &self.rows[row].what else { return };
        let column = place - range.start;
        let mut next = row;
        while let Some(at) = next.checked_add_signed(by).filter(|&at| at < self.rows.len()) {
            next = at;
            if let Line::Tiles(range) = &self.rows[at].what { let tile = self.tiles[(range.start + column).min(range.end - 1)]; return self.choose(tile, true); }
        }
    }

    // ---- What the others found ----

    fn take_info(&mut self, id: u32, info: Option<Info>) {
        let searching = !self.search.is_empty();
        let Some(photo) = self.photo_mut(id) else { return };
        let before = photo.film().is_some();
        photo.looked = true;
        if photo.info.is_none() { photo.info = info; }
        if searching && !before && photo.film().is_some() && !self.is_set(Timer::Search) { self.set(Timer::Search, 180); }
    }

    fn take_glance(&mut self, id: u32, glance: std::io::Result<Glance>) {
        let Some(i) = self.folders.iter().position(|folder| folder.id == id) else { return };
        match glance {
            Ok(glance) => {
                let (favorites, turns) = (&self.data.favorites, &self.data.turns);
                self.folders[i].minis = glance.best.iter().map(|file| { let shot = std::slice::from_ref(file); Mini { file: file.clone(), favorite: favorites.contains(shot), turn: turns.turn_of(shot), small: Small::default() } }).collect();
                let bare = (glance.photos, glance.folders) == (0, 0) && self.scope != Scope::Secure && !self.made.contains(&key(&self.folders[i].entry.path));
                self.folders[i].glance = Some(glance);
                if bare { self.leave_out(i); }
            }
            Err(error) => {
                self.folders[i].closed = true;
                self.data.log(&format!("Looking into {} failed: {error}", self.folders[i].entry.path));
            }
        }
    }

    /// Takes a folder off the sheet, once it is clear that there are no photos in it.
    fn leave_out(&mut self, i: usize) {
        self.folders[i].bare = true;
        let place = self.current.and_then(|tile| self.place_of(tile));
        self.describe();
        self.filter(true);
        if self.current != Some(Tile::Folder(i)) { return; }
        match place.and_then(|place| self.tiles.get(place.min(self.tiles.len().checked_sub(1)?)).copied()) { Some(next) => self.choose(next, false), None => self.leave() }
    }

    pub fn small_mut(&mut self, key: SmallKey) -> Option<&mut Small> {
        match key {
            SmallKey::Photo(id) => self.photo_mut(id).map(|photo| &mut photo.small),
            SmallKey::Info(id) => (self.info_small.0 == id).then_some(&mut self.info_small.1),
            SmallKey::Mini(id, at) => self.folders.iter_mut().find(|folder| folder.id == id)?.minis.get_mut(at as usize).map(|mini| &mut mini.small),
            SmallKey::Person(who) => self.persons.iter_mut().find(|one| one.shown.who == who).map(|one| &mut one.small),
        }
    }

    /// Lets go of pictures that weren't on screen for the longest time.
    pub fn forget_old(&mut self) {
        const MOST: usize = 96 << 20;
        let frame = self.frame;
        let mut all: Vec<(u64, &mut Small)> = self.photos.iter_mut().map(|photo| &mut photo.small).chain(self.folders.iter_mut().flat_map(|folder| &mut folder.minis).map(|mini| &mut mini.small)).chain(self.persons.iter_mut().map(|one| &mut one.small))
            .filter(|small| small.picture.is_some()).map(|small| (small.used, small)).collect();
        let bytes = |small: &Small| small.picture.as_ref().map_or(0, Picture::bytes);
        let mut total: usize = all.iter().map(|(_, small)| bytes(small)).sum();
        if total <= MOST { return; }
        all.sort_by_key(|(used, _)| *used);
        for (used, small) in all {
            if total <= MOST * 3 / 4 || used == frame { break; }
            total -= bytes(small);
            *small = Small::default();
        }
    }

    /// The graphics card was started again, and nothing that was on it is left.
    pub fn lose_pictures(&mut self) {
        self.close_film();
        self.find_film();
        self.large.forget();
        self.large.slide = Glide::at(0.0);
        (self.large.before, self.large.after) = (None, None);
        self.info_small = Default::default();
        for photo in &mut self.photos { photo.small = Small::default(); }
        for mini in self.folders.iter_mut().flat_map(|folder| &mut folder.minis) { mini.small = Small::default(); }
        for one in &mut self.persons { one.small = Small::default(); }
        self.want_large();
    }

    pub fn ask_for(&mut self, tasks: Vec<Task>) { self.desk.want(tasks); }

    // ---- Favorites and turning ----

    pub fn set_favorite(&mut self, photos: &[usize], favorite: bool) {
        if photos.is_empty() { return; }
        let shots: Vec<&Shot> = photos.iter().map(|&i| &self.photos[i].files).collect();
        if let Err(error) = self.data.favorites.set(&shots, favorite) {
            self.data.log(&format!("Saving favorites failed: {error}"));
            return self.finish(format!("The favorites couldn't be saved. {}", why(&error)), false);
        }
        for &i in photos { self.photos[i].favorite = favorite; }
        self.describe();
        self.count_hearts();
        // In the list of favorites a photo stays until the list is opened again, so that a slip can be put right.
    }

    /// If all of them are favorites already, takes the hearts away again.
    pub fn favorite_targets(&mut self, menu: bool) {
        let photos = self.targets(menu);
        let all = photos.iter().all(|&i| self.photos[i].favorite);
        self.set_favorite(&photos, !all);
    }

    pub fn count_hearts(&mut self) {
        let sight = self.sight();
        self.hearts = self.data.favorites.count(&self.data.veil);
        for folder in &mut self.folders { folder.hearts = self.data.favorites.count_in(&folder.entry.path, &sight); }
        self.tree.count_hearts(&self.data.favorites, &self.data.veil);
        self.dirty = true;
    }

    /// Turns photos and videos by quarter turns to the right. Only the app remembers that, the files stay as they are.
    pub fn turn(&mut self, photos: &[usize], by: u8) {
        if photos.is_empty() { return; }
        let shots: Vec<&Shot> = photos.iter().map(|&i| &self.photos[i].files).collect();
        if let Err(error) = self.data.turns.turn(&shots, by) {
            self.data.log(&format!("Saving turned photos failed: {error}"));
            return self.finish(format!("Turning couldn't be saved. {}", why(&error)), false);
        }
        for &i in photos { self.photos[i].turn = (self.photos[i].turn + by) % 4; }
        if self.large.open && self.chosen().is_some_and(|i| photos.contains(&i)) { self.spin(by); }
        self.dirty = true;
    }

    pub fn forget_missing(&mut self) {
        if self.scope == Scope::Secure {
            let gone: Vec<String> = self.data.vault.folders.iter().filter(|folder| !media::exists(folder) && media::exists(&media::root(folder))).cloned().collect();
            for folder in &gone { if let Err(error) = self.data.secure(folder, false) { return self.finish(format!("That couldn't be saved. {}", why(&error)), false); } }
            self.finish(if gone.is_empty() { "The missing folders are on a drive that isn't connected, so they were kept.".into() } else { format!("Forgot {} that no longer exist.", count(gone.len(), "folder")) }, false);
            return self.refresh();
        }
        let noun = if self.scope == Scope::Favorites { "favorite" } else { "photo" };
        match self.gathered().forget_missing() {
            Ok(0) => self.finish(format!("The missing {noun}s are on a drive that isn't connected, so they were kept."), false),
            Ok(gone) => self.finish(format!("Forgot {} whose files no longer exist.", count(gone, noun)), false),
            Err(error) => self.finish(format!("That couldn't be saved. {}", why(&error)), false),
        }
        self.count_hearts();
        self.refresh();
    }

    // ---- Selection ----

    /// What an action is about: everything ticked, or else the chosen photo. In the large view it is always the photo on screen,
    /// and a menu that was opened on a photo without a tick is only about that one.
    pub fn targets(&self, menu: bool) -> Vec<usize> {
        let ticked = self.ticked();
        let chosen = self.chosen();
        let only_chosen = self.large.open || ticked.is_empty() || (menu && !chosen.is_some_and(|i| self.photos[i].selected));
        if only_chosen { chosen.into_iter().collect() } else { ticked }
    }

    pub fn toggle(&mut self, photo: usize) {
        self.hide_message();
        self.photos[photo].selected = !self.photos[photo].selected;
        if self.current != Some(Tile::Photo(photo)) { self.choose(Tile::Photo(photo), true); }
        self.dirty = true;
    }

    pub fn select_through(&mut self, photo: usize) {
        let place = |tile| self.place_of(tile).unwrap_or(self.folder_tiles);
        let (from, to) = (self.chosen().map_or(self.folder_tiles, |i| place(Tile::Photo(i))), place(Tile::Photo(photo)));
        self.select(from.min(to)..from.max(to) + 1, true);
        self.choose(Tile::Photo(photo), true);
    }

    /// Everything on this part of the sheet.
    pub fn select(&mut self, tiles: Range<usize>, selected: bool) {
        self.hide_message();
        for tile in &self.tiles[tiles] { if let Tile::Photo(i) = *tile { self.photos[i].selected = selected; } }
        self.dirty = true;
    }

    pub fn clear_selection(&mut self) { self.hide_message(); for photo in &mut self.photos { photo.selected = false; } self.dirty = true; }

    /// The end of the app. False if files are still on their way.
    pub fn close(&mut self) -> bool {
        if self.job.is_some() {
            if let Bar::Working { text, .. } = &mut self.bar { *text = "Files are still being copied or moved. Stop that first, or wait a moment.".into(); }
            self.dirty = true;
            return false;
        }
        self.close_film();
        self.stop_finding();
        self.data.people.save();
        self.leave_secure();
        self.cancel.store(true, Ordering::Relaxed);
        self.watch = None;
        self.remember_folder();
        true
    }

    /// A folder's own name, or how Windows calls it.
    pub fn name_of_folder(&self, folder: &str) -> String {
        if let Some(root) = self.tree.nodes.iter().find(|node| node.depth == 0 && is_same(&node.path, folder)) { return root.name.clone(); }
        let name = name_of(folder);
        if name.is_empty() { folder.to_owned() } else { name.to_owned() }
    }

    // ---- The rows at the top of the side bar ----

    /// What they are. The secure folders have one as soon as there is such a folder, and the albums only where there is no room for their names.
    pub fn side_rows(&self) -> Vec<(Act, Icon, &'static str)> {
        let mut rows = vec![(Act::Scope(Scope::Folder), Icon::Folder, "This folder"), (Act::Scope(Scope::Deep), Icon::Grid, "With subfolders"), (Act::Scope(Scope::Favorites), Icon::Heart, "Favorites"), (Act::Scope(Scope::People), Icon::People, "People")];
        if !self.data.vault.folders.is_empty() { rows.push((Act::Scope(Scope::Secure), Icon::Lock, "Secure folders")); }
        rows.push((Act::ChooseFolder, Icon::OpenFolder, "Choose a folder"));
        if self.narrow { rows.push((Act::Albums, Icon::Album, "Albums")); }
        rows
    }

    /// Which of them stands for what is shown.
    pub fn row(&self) -> Option<f32> {
        let scope = if let Scope::Person(_) = self.scope { Scope::People } else { self.scope };
        self.side_rows().iter().position(|(act, ..)| *act == Act::Scope(scope)).map(|at| at as f32)
    }
}
