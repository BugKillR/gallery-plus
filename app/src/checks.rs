//! Uses the whole app as somebody in front of it would, only that it draws into memory.

use crate::app::{Act, App, Bar, Edge, Focus, Line, Pane, Scope, Show, Tile};
use crate::files::{Effect, Goal};
use crate::data::{Data, Sort, TileSize};
use crate::desk::Post;
use crate::draw;
use crate::input::{Button, Held};
use crate::media::{join, name_of};
use crate::samples;
use crate::veil::Veil;
use kit::canvas::Graphics;
use kit::windows::Win32::UI::Input::KeyboardAndMouse::*;
use kit::windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};
use kit::{Canvas, Rect};
use std::time::{Duration, Instant};

pub struct Bench { pub app: App, pub canvas: Canvas }

impl Bench {
    /// The app with data of its own, looking at a folder.
    pub fn open(work: &str, folder: &str, (w, h): (u32, u32), scale: f32) -> Bench {
        kit::system::start_com();
        let canvas = Canvas::new(Graphics::open().unwrap(), None, ((w as f32 * scale) as u32, (h as f32 * scale) as u32), scale).unwrap();
        let mut data = Data::open(Some(join(work, "data"))).unwrap();
        // Nobody wants to hear the checks.
        data.muted = true;
        // Drawn people are much more alike than real ones.
        let mut people = crate::people::People::open(&join(work, "data"));
        people.strict = 0.36;
        data.people = std::sync::Arc::new(people);
        // Should the folder not open, then the app never goes on to the user's own pictures.
        if data.last_folder.as_ref().is_none_or(|last| data.veil.secures(last)) { data.last_folder = Some(work.to_owned()); }
        let mut app = App::new(data, Post::default());
        app.finding.networks = join(env!("CARGO_MANIFEST_DIR"), "..\\models");
        app.finding.usual = Vec::new;
        app.recycle = std::sync::Arc::new(|paths, _| { for path in paths { let _ = if crate::media::is_folder(path) { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) }; } paths.to_vec() });
        app.start(Some(folder.to_owned()));
        let mut bench = Bench { app, canvas };
        bench.settle();
        bench
    }

    pub fn step(&mut self) {
        // Windows' video player tells some of its news only to a thread that listens to messages, as that of a window does.
        let mut message = MSG::default();
        unsafe { while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() { DispatchMessageW(&message); } }
        self.app.pump();
        self.app.tick();
        if (self.app.dirty || self.app.moving) && !self.app.is_holding() { draw::paint(&mut self.app, &mut self.canvas).unwrap(); }
    }

    /// Goes on until nothing happens any more.
    pub fn settle(&mut self) {
        let (start, mut quiet) = (Instant::now(), 0);
        while quiet < 4 {
            self.step();
            let playing = self.app.large.is_playing();
            let busy = !playing && (self.app.dirty || self.app.moving) || !self.app.listed && self.app.trouble.is_none() || self.app.job.is_some() || self.app.finding.stop.is_some() || !self.app.desk.is_quiet()
                || [crate::app::Timer::Search, crate::app::Timer::Preload, crate::app::Timer::Sharpen, crate::app::Timer::Hold].iter().any(|&timer| self.app.is_set(timer));
            quiet = if busy { 0 } else { quiet + 1 };
            assert!(start.elapsed() < Duration::from_secs(20), "the app doesn't come to rest");
            std::thread::sleep(Duration::from_millis(if busy { 1 } else { 5 }));
        }
    }

    pub fn wait(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let start = Instant::now();
        while !done(&self.app) { self.step(); std::thread::sleep(Duration::from_millis(2)); assert!(start.elapsed() < Duration::from_secs(10), "waited in vain: {what}"); }
    }

    pub fn place(&self, act: &Act) -> Rect { self.app.zone(act).unwrap_or_else(|| panic!("{act:?} isn't on screen")).rect }

    pub fn point(&mut self, act: &Act) -> (f32, f32) {
        let (x, y) = self.place(act).center();
        self.app.mouse_move(x, y, Some(&self.canvas));
        (x, y)
    }

    pub fn click_with(&mut self, act: &Act, button: Button, clicks: u32, held: Held) {
        let (x, y) = self.point(act);
        for click in 1..=clicks {
            self.app.mouse_down(x, y, button, click, held, Some(&self.canvas));
            self.app.mouse_up(x, y, button);
        }
        self.settle();
    }

    pub fn click(&mut self, act: &Act) { self.click_with(act, Button::Left, 1, Held::default()); }

    pub fn key(&mut self, key: VIRTUAL_KEY, held: Held) -> bool { let used = self.app.key(key, held); self.settle(); used }
    pub fn tap(&mut self, key: VIRTUAL_KEY) -> bool { self.key(key, Held::default()) }
    pub fn write(&mut self, text: &str) { for unit in text.encode_utf16() { self.app.letter(unit); } self.settle(); }

    /// What the window looks like now, where the checks were asked to keep that.
    pub fn shot(&mut self, name: &str) {
        let Some(folder) = std::env::var("GALLERY_SHOTS").ok() else { return };
        self.app.dirty = true;
        self.step();
        let _ = std::fs::create_dir_all(&folder);
        std::fs::write(join(&folder, &format!("{name}.png")), self.canvas.copy().unwrap().png().unwrap()).unwrap();
    }

    pub fn names(&self) -> Vec<String> { self.app.visible().map(|i| self.app.photos[i].name().to_owned()).collect() }
    pub fn photo(&self, name: &str) -> usize { self.app.photos.iter().position(|photo| photo.name() == name).unwrap_or_else(|| panic!("no photo {name}")) }
}

pub const CTRL: Held = Held { ctrl: true, shift: false, alt: false };
pub const SHIFT: Held = Held { ctrl: false, shift: true, alt: false };

fn all_drawn(app: &App) -> bool { app.zones.iter().all(|zone| match zone.act { Act::Tile(Tile::Photo(i)) => app.photos[i].small.picture.is_some(), Act::Tile(Tile::Folder(i)) => app.folders[i].minis.iter().all(|mini| mini.small.picture.is_some()), _ => true }) }

#[test]
fn a_folder_is_shown() {
    let work = samples::scratch("sheet");
    let home = samples::trip(&work);
    let mut b = Bench::open(&work, &home, (1440, 850), 1.25);

    // What is there
    assert_eq!(b.names().len(), 14, "photos of the folder, RAW files with their JPEG");
    assert_eq!(b.app.folders.iter().map(|folder| folder.entry.name.as_str()).collect::<Vec<_>>(), ["Empty", "Old town", "Prints", "Snow", "Temples"]);
    assert!(all_drawn(&b.app) && b.app.photos[b.photo("DSCF2146")].small.picture.is_some(), "what is in sight has its pictures");
    assert!(b.app.photos[b.photo("DSCF2133")].film().is_some(), "every photo's film simulation is known in the end, so that it can be found");
    let minis = |b: &Bench, i: usize| b.app.folders[i].minis.len();
    assert_eq!((minis(&b, 4), minis(&b, 3), minis(&b, 0)), (4, 2, 0), "a folder shows four of its pictures, or what is in the folders inside");
    assert!(b.app.folders[0].bare && b.app.place_of(Tile::Folder(0)).is_none() && b.app.folder_tiles == 4, "a folder without photos isn't shown");
    assert!(b.app.detail.starts_with("14 photos, 4 folders, "), "nor counted: {}", b.app.detail);

    // Hearts
    for name in ["DSCF2146", "DSCF2144", "DSCF2139"] { let photo = b.photo(name); b.app.set_favorite(&[photo], true); }
    b.settle();
    assert!(b.app.hearts == 3 && b.app.detail.ends_with("3 favorites"), "{} {}", b.app.hearts, b.app.detail);
    b.click(&Act::Tile(Tile::Folder(4)));
    b.click_with(&Act::Tile(Tile::Folder(4)), Button::Left, 2, Held::default());
    assert_eq!((b.app.title(), b.names().len()), ("Temples".into(), 6), "a double click opens a folder");
    for i in [3, 4] { b.app.set_favorite(&[i], true); }
    b.click(&Act::Up);
    assert_eq!(b.app.current, Some(Tile::Folder(4)), "going up chooses the folder one came from");
    assert_eq!(b.app.folders[4].hearts, 2, "a folder counts the favorites in it");
    assert_eq!(b.app.folders[4].minis.iter().map(|mini| mini.favorite).collect::<Vec<_>>(), [true, true, false, false], "the small pictures on a folder show favorites first, with a heart");
    assert!(["DSCF2146", "DSCF2144"].iter().all(|name| b.app.photos[b.photo(name)].favorite) && !b.app.photos[b.photo("DSCF2145")].favorite, "hearts are still there after coming back");
    b.click(&Act::Back);
    assert_eq!(b.app.title(), "Temples");
    b.click(&Act::Forward);
    assert_eq!(b.app.title(), "Winter in Kyoto");

    // Pinned folders
    let rows = |b: &Bench| b.app.tree.nodes.iter().map(|node| (node.name.clone(), node.pinned, b.app.tree.current == Some(node.id))).collect::<Vec<_>>();
    let pinned = |b: &Bench| rows(b).into_iter().filter(|row| row.1).map(|row| row.0).collect::<Vec<_>>().join("|");
    let current = |b: &Bench| rows(b).iter().filter(|row| row.2).count();
    let places = |b: &Bench| b.app.tree.nodes.iter().filter(|node| node.depth == 0).count();
    b.wait("the folder in the side bar", |app| app.tree.nodes.iter().any(|node| app.tree.current == Some(node.id) && node.name == "Winter in Kyoto" && node.hearts == 5));
    let (before, of_windows) = (rows(&b).len(), places(&b));
    b.app.toggle_pin(&join(&home, "Temples"));
    b.wait("the pin", |app| app.tree.nodes[0].name == "Temples");
    assert!(b.app.tree.nodes[0].hearts == 2 && b.app.tree.current != Some(b.app.tree.nodes[0].id) && rows(&b).len() == before + 1, "a pinned folder stands on top with its hearts, and what was expanded stays so");
    assert_eq!(current(&b), 1, "pinning another folder leaves the open one marked");
    b.app.toggle_pin(&home);
    b.wait("the second pin", |app| app.tree.nodes[1].pinned);
    b.settle();
    assert_eq!((pinned(&b).as_str(), current(&b), b.app.tree.current == Some(b.app.tree.nodes[1].id)), ("Temples|Winter in Kyoto", 1, true), "only one row is marked, although the folder is there twice");
    assert!(!b.app.crumbs().is_empty(), "the way to a pinned folder is still shown");
    let row = |b: &Bench, i: usize| Act::Node(b.app.tree.nodes[i].id);
    let pin = |b: &mut Bench, i: usize| { b.app.scrolls[Pane::Tree as usize].jump(0.0); b.app.dirty = true; b.settle(); let act = row(b, i); b.click_with(&act, Button::Right, 1, Held::default()); let menu = b.app.menu.as_ref().unwrap(); let at = menu.items.iter().position(|item| item.label.contains("pin to") || item.label.contains("pin from") || item.label.starts_with("Pin")).unwrap(); (menu.items[at].label.clone(), Act::Menu(at)) };
    let (label, choose) = pin(&mut b, 1);
    assert_eq!(label, "Unpin from side bar");
    b.shot("menu");
    b.click(&choose);
    assert_eq!(pinned(&b), "Temples");
    let (label, choose) = pin(&mut b, 1);
    let first = b.app.tree.nodes[1].name.clone();
    assert_eq!(label, "Pin to side bar");
    b.click(&choose);
    b.settle();
    assert_eq!((pinned(&b), places(&b)), (format!("Temples|{first}"), of_windows + 2), "one of Windows' own places is there twice, because the pinned folders can be put away");
    let path = b.app.tree.nodes[1].path.clone();

    // The pinned folders have a heading that puts them away, and brings them back.
    let seen = |b: &Bench| b.app.zones.iter().filter_map(|zone| if let Act::Node(id) = zone.act { b.app.tree.find(id) } else { None }).map(|node| (node.pinned, node.name.clone())).collect::<Vec<_>>();
    b.app.scrolls[Pane::Tree as usize].jump(0.0);
    b.app.dirty = true;
    b.settle();
    assert_eq!(seen(&b)[..2].iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>(), ["Temples", first.as_str()]);
    let top = b.place(&Act::Node(b.app.tree.nodes[2].id)).y;
    b.click(&Act::Pinned);
    b.shot("pinned-closed");
    assert!(!seen(&b)[0].0 && seen(&b)[0].1 == first && b.place(&Act::Node(b.app.tree.nodes[2].id)).y < top - 60.0, "Windows' own places move up");
    assert!(!Data::open(Some(join(&work, "data"))).unwrap().pins_open, "the next time they are away, too");
    assert_eq!((b.app.zone(&Act::Pinned).unwrap().name.as_str(), current(&b)), ("Pinned, 2 folders", 1));
    b.click(&Act::Pinned);
    assert!(seen(&b)[0].0 && b.app.data.pins_open);
    b.app.toggle_pin(&path);
    b.settle();
    b.app.toggle_pin(&home);
    b.settle();
    assert_eq!((pinned(&b).as_str(), places(&b)), ("Temples|Winter in Kyoto", of_windows + 2), "Windows' own places are all still there");

    // Choosing
    let [first, second, third, fourth] = ["DSCF2146", "DSCF2145", "DSCF2144", "DSCF2143"].map(|name| b.photo(name));
    b.click(&Act::Tick(second));
    b.click(&Act::Tick(fourth));
    b.app.choose(Tile::Photo(first), true);
    b.settle();
    b.shot("1-folder");
    let chosen = |b: &Bench| b.app.photos.iter().filter(|photo| photo.selected).count();
    assert_eq!(chosen(&b), 2);
    b.click(&Act::Favorite);
    assert!(b.app.photos[second].favorite && b.app.photos[fourth].favorite, "the main button makes all chosen photos favorites");
    b.click(&Act::Favorite);
    assert!(!b.app.photos[second].favorite && !b.app.photos[fourth].favorite, "and then takes them away");
    b.click(&Act::Clear);
    assert_eq!(chosen(&b), 0);
    b.click_with(&Act::Tile(Tile::Photo(second)), Button::Left, 1, CTRL);
    b.click_with(&Act::Tile(Tile::Photo(fourth)), Button::Left, 1, SHIFT);
    assert!([second, third, fourth].iter().all(|&i| b.app.photos[i].selected) && chosen(&b) == 3, "Shift chooses everything in between");
    b.tap(VK_ESCAPE);
    assert_eq!(chosen(&b), 0);
    b.key(VK_A, CTRL);
    assert_eq!(chosen(&b), 14);
    b.click(&Act::Clear);

    // The keyboard
    b.app.focus = Focus::Sheet;
    b.app.choose(Tile::Photo(second), true);
    b.tap(VK_F);
    assert!(b.app.photos[second].favorite, "F adds a heart");
    b.tap(VK_F);
    assert!(!b.app.photos[second].favorite, "and takes it away");
    b.tap(VK_LEFT);
    assert_eq!(b.app.current, Some(Tile::Photo(first)));
    b.tap(VK_LEFT);
    assert_eq!(b.app.current, Some(Tile::Folder(4)), "from the first photo on to the folders");
    b.tap(VK_DOWN);
    assert!(b.app.chosen().is_some(), "and down to the photos again");
    b.tap(VK_END);
    assert_eq!(b.app.current_path().map(|path| path.ends_with("DSCF2133.JPG")), Some(true));
    let sheet = Pane::Sheet as usize;
    assert_eq!(b.app.scrolls[sheet].at, b.app.scrolls[sheet].most(), "the last photo is scrolled into view");
    b.tap(VK_HOME);
    assert_eq!((b.app.current, b.app.scrolls[sheet].at), (Some(Tile::Folder(1)), 0.0));
    let (x, y) = b.place(&Act::Sheet).center();
    b.app.wheel(x, y, -2.0, Held::default());
    b.settle();
    assert!(b.app.scrolls[sheet].at > 100.0, "the wheel scrolls");
    b.app.focus = Focus::Sheet;
    let seen: Vec<Act> = (0..12).map(|_| { b.tap(VK_TAB); match &b.app.focus { Focus::Zone(act) => act.clone(), Focus::Search => Act::Search, _ => Act::Sheet } }).collect();
    assert!(seen.windows(2).all(|two| two[0] != two[1]), "the Tab key goes on and on: {seen:?}");

    // Filters
    b.click(&Act::Show(Show::Favorites));
    assert_eq!(b.names().len(), 3, "only favorites");
    b.click(&Act::Show(Show::Raw));
    assert_eq!(b.names().len(), 5, "only shots with a RAW file");
    b.click(&Act::Show(Show::Videos));
    assert_eq!(b.names().len(), 0);
    b.click(&Act::Show(Show::All));
    b.key(VK_F, CTRL);
    b.write("velvia");
    assert!(!b.names().is_empty() && b.app.visible().all(|i| b.app.photos[i].film() == Some("Velvia")), "photos are found by film simulation, {:?}", b.names());
    b.shot("search");
    b.tap(VK_ESCAPE);
    assert_eq!((b.names().len(), &b.app.focus), (14, &Focus::Sheet));
    b.click(&Act::Sort(Sort::Name));
    assert_eq!(b.names()[0], "DSCF2133");
    b.click(&Act::Sort(Sort::Oldest));
    assert_eq!(b.names()[0], "DSCF2133");
    b.click(&Act::Sort(Sort::Newest));
    assert_eq!(b.names()[0], "DSCF2146");
    let wide = b.app.columns;
    b.click(&Act::Size(TileSize::Small));
    assert!(b.app.columns > wide);
    b.click(&Act::Size(TileSize::Large));
    b.shot("large-tiles");
    assert!(b.app.columns < wide);

    // All favorites, and everything
    b.click(&Act::Size(TileSize::Medium));
    b.click(&Act::Scope(Scope::Favorites));
    assert_eq!((b.names().len(), b.app.title()), (5, "Favorites".into()));
    assert!(all_drawn(&b.app));
    b.shot("5-favorites");
    b.click(&Act::Scope(Scope::Deep));
    assert_eq!(b.names().len(), 30, "with subfolders");
    b.app.close();

    // A narrow window, and what is still known afterwards
    let mut b = { let (work, scale) = (work.clone(), 1.0); drop(b); Bench::open(&work, &home, (900, 700), scale) };
    b.shot("6-narrow");
    assert!(b.app.narrow && b.app.hearts == 5);
    let data = Data::open(Some(join(&work, "data"))).unwrap();
    assert_eq!((data.last_folder.as_deref(), data.pins), (Some(home.as_str()), vec![join(&home, "Temples"), home.clone()]), "the folder and the pins are remembered");
    nothing_wrong(&work);
}

#[test]
fn windows_can_open_a_photo() {
    let work = samples::scratch("opened");
    let home = samples::trip(&work);
    samples::put(&home, "Temples\\notes.txt", Some(b"words"), None);
    let last = |work: &str| Data::open(Some(join(work, "data"))).unwrap().last_folder;
    { let mut b = Bench::open(&work, &home, (1000, 700), 1.0); b.app.close(); }
    assert_eq!(last(&work), Some(home.clone()));

    // The photo is large at once, and the others of its folder are beside it.
    let mut b = Bench::open(&work, &join(&home, "Temples\\DSCF2130.JPG"), (1440, 850), 1.0);
    assert!(b.app.large.open && b.app.current_path().is_some_and(|path| path.ends_with("Temples\\DSCF2130.JPG")), "{:?}", b.app.current_path());
    assert_eq!((b.app.title(), b.names().len()), ("Temples".into(), 6));
    b.shot("opened");
    b.tap(VK_RIGHT);
    assert!(b.app.large.open && b.app.current_path().is_some_and(|path| path.ends_with("DSCF2129.JPG")), "{:?}", b.app.current_path());
    // Closing it leads to no folder. The user chooses on the left what to see next.
    b.click(&Act::CloseLarge);
    assert!(!b.app.large.open && b.app.scope == Scope::Nothing && b.app.tiles.is_empty() && b.app.current.is_none() && b.app.title().is_empty() && b.app.tree.current.is_none());
    assert!(b.app.zone(&Act::Reload).is_none() && b.app.zone(&Act::Search).is_none() && b.app.zone(&Act::Favorite).is_none() && !b.app.can_go_back() && !b.app.can_go_up());
    b.shot("blank");
    for key in [VK_ESCAPE, VK_RETURN, VK_LEFT, VK_SPACE, VK_DELETE, VK_S, VK_F2, VK_BACK, VK_F5, VK_F11] { b.tap(key); }
    b.key(VK_F, CTRL);
    b.key(VK_A, CTRL);
    b.key(VK_N, Held { ctrl: true, shift: true, alt: false });
    b.click_with(&Act::Sheet, Button::Right, 1, Held::default());
    assert!(b.app.scope == Scope::Nothing && b.app.ask.is_none() && b.app.menu.is_none() && !b.app.full && !b.app.large.open && b.app.focus == Focus::Sheet, "there is nothing to do anything with");
    b.app.close();
    assert_eq!(last(&work), Some(home.clone()), "looking at one photo doesn't change where the app begins");
    b.click(&Act::Scope(Scope::Favorites));
    assert!(b.app.scope == Scope::Favorites && !b.app.can_go_back());
    b.app.open_photo(&join(&home, "Temples\\DSCF2130.JPG"));
    b.settle();
    b.tap(VK_ESCAPE);
    assert!(b.app.scope == Scope::Favorites && !b.app.can_go_back(), "what was here before the photo is here again");
    // Its folder is still the one these two are about, and going there on purpose counts.
    { let mut b = Bench::open(&work, &join(&home, "Temples\\DSCF2130.JPG"), (1000, 700), 1.0);
      b.tap(VK_RETURN);
      assert_eq!(b.app.scope, Scope::Nothing);
      b.shot("blank-narrow");
      b.click(&Act::Scope(Scope::Folder));
      assert_eq!((b.app.title(), b.names().len()), ("Temples".into(), 6));
      let photo = b.photo("DSCF2130");
      b.click_with(&Act::Tile(Tile::Photo(photo)), Button::Left, 2, Held::default());
      b.tap(VK_ESCAPE);
      assert!(b.app.title() == "Temples" && !b.app.large.open, "opened from here, so closing it stays here");
      b.app.close(); }
    assert_eq!(last(&work), Some(join(&home, "Temples")));
    { let mut b = Bench::open(&work, &home, (1000, 700), 1.0); b.app.close(); }
    // Whatever was ticked stays there to work with.
    { let mut b = Bench::open(&work, &join(&home, "Temples\\DSCF2130.JPG"), (1440, 850), 1.0);
      b.tap(VK_SPACE);
      b.tap(VK_ESCAPE);
      assert!(b.app.title() == "Temples" && b.app.ticked().len() == 1); }

    // Another one opens in the window that is there, unless something would get lost.
    { let mut b = Bench::open(&work, &home, (1440, 850), 1.0);
      assert!(b.app.open_photo(&join(&home, "Temples\\DSCF2130.JPG")));
      b.settle();
      assert!(b.app.large.open && b.app.title() == "Temples" && b.app.current_path().is_some_and(|path| path.ends_with("DSCF2130.JPG")));
      assert!(b.app.open_photo(&join(&home, "DSCF2143.JPG")));
      b.settle();
      assert!(b.app.large.open && b.app.current_path().is_some_and(|path| path.ends_with("DSCF2143.JPG")));
      b.tap(VK_ESCAPE);
      assert!(b.app.title() == name_of(&home) && !b.app.large.open && !b.app.can_go_back(), "back to where the user was");
      let photo = b.photo("DSCF2143");
      b.app.choose(Tile::Photo(photo), false);
      assert!(!b.app.open_photo(&join(&home, "gone.jpg")) && !b.app.open_photo(&join(&home, "Temples\\notes.txt")));
      b.tap(VK_SPACE);
      assert!(!b.app.open_photo(&join(&home, "Temples\\DSCF2130.JPG")), "ticked photos stay ticked");
      b.app.close(); }
    assert_eq!(last(&work), Some(home.clone()));

    // Its RAW file stands for the photo. Whoever goes on to another folder from here is there again the next time.
    let mut b = { drop(b); Bench::open(&work, &join(&home, "DSCF2143.RAF"), (1440, 850), 1.0) };
    assert!(b.app.large.open && b.app.current_path().is_some_and(|path| path.ends_with("DSCF2143.JPG")));
    b.tap(VK_ESCAPE);
    b.app.open_folder(&join(&home, "Prints"), None);
    b.settle();
    assert!(!b.app.large.open);
    b.app.close();
    assert_eq!(last(&work), Some(join(&home, "Prints")));

    // Anything else is nothing to show, so the app begins where it was.
    for other in ["Temples\\notes.txt", "gone.jpg"] {
        let b = Bench::open(&work, &join(&home, other), (1000, 700), 1.0);
        assert!(!b.app.large.open && b.app.title() == "Prints", "{other}");
    }
    nothing_wrong(&work);
}

#[test]
fn a_photo_can_fill_the_screen() {
    let work = samples::scratch("full");
    let home = samples::trip(&work);
    let mut b = Bench::open(&work, &home, (1440, 850), 1.0);
    // Nothing is chosen yet, so it begins with the first photo.
    b.tap(VK_F11);
    let first = b.app.chosen().unwrap();
    assert!(b.app.full && b.app.large.open && matches!(b.app.tiles[..=b.app.folder_tiles].last(), Some(Tile::Photo(i)) if *i == first));
    assert_eq!((b.app.large.stage.w, b.app.large.stage.h), (1440.0, 850.0), "all of the screen is for the photo");
    let photo = b.app.picture_place().unwrap();
    assert!(photo.h == 850.0 || photo.w == 1440.0, "{photo:?}");
    assert!(b.app.zone(&Act::Search).is_none() && b.app.zone(&Act::InfoHeart).is_none() && b.app.zone(&Act::Scope(Scope::Favorites)).is_none());
    b.shot("full");

    // The buttons go away after a while, and come back with the mouse.
    b.wait("the buttons to go", |app| app.quiet);
    b.settle();
    assert!(b.app.zone(&Act::Next).is_none() && b.app.zone(&Act::Full).is_none());
    b.shot("full-quiet");
    b.tap(VK_RIGHT);
    assert!(b.app.quiet && b.app.chosen() != Some(first), "the keyboard doesn't bring them back");
    b.app.mouse_move(700.0, 400.0, None);
    b.settle();
    assert!(!b.app.quiet);
    b.click(&Act::Previous);
    assert_eq!(b.app.chosen(), Some(first));
    // Beside the photo is still the photo's screen.
    b.app.mouse_move(200.0, 840.0, None);
    b.app.mouse_down(200.0, 840.0, Button::Left, 1, Held::default(), None);
    b.app.mouse_up(200.0, 840.0, Button::Left);
    b.settle();
    assert!(b.app.full && b.app.large.open);

    // Closer and back with the keyboard, too.
    b.tap(VK_ADD);
    assert!(b.app.large.size > 1.2);
    b.tap(VK_0);
    assert_eq!(b.app.large.size, 1.0);

    b.tap(VK_ESCAPE);
    assert!(!b.app.full && b.app.large.open && b.app.zone(&Act::Scope(Scope::Favorites)).is_some(), "Esc goes back into the window first");
    b.shot("full-left");
    b.click(&Act::Full);
    assert!(b.app.full);
    b.click(&Act::CloseLarge);
    assert!(!b.app.full && !b.app.large.open && !b.app.quiet);
    nothing_wrong(&work);
}

#[test]
fn photos_follow_each_other_by_themselves() {
    let work = samples::scratch("slides");
    let home = samples::trip(&work);
    let mut b = Bench::open(&work, &join(&home, "Temples"), (1440, 850), 1.0);
    let last = b.app.tiles.iter().rev().find_map(|tile| if let Tile::Photo(i) = tile { Some(*i) } else { None }).unwrap();
    let first = b.app.tiles.iter().find_map(|tile| if let Tile::Photo(i) = tile { Some(*i) } else { None }).unwrap();
    b.app.choose(Tile::Photo(first), true);
    b.tap(VK_S);
    assert!(b.app.slides && b.app.full && b.app.chosen() == Some(first));
    b.shot("slides");
    b.wait("the next photo", |app| app.chosen() != Some(first));
    b.settle();
    // From the last one it goes on with the first.
    b.app.choose(Tile::Photo(last), true);
    b.app.next_slide();
    b.settle();
    assert!(b.app.chosen() == Some(first) && b.app.slides && b.app.is_set(crate::app::Timer::Slides));
    // Whoever looks closer isn't disturbed.
    b.tap(VK_ADD);
    b.app.next_slide();
    assert_eq!(b.app.chosen(), Some(first));
    b.tap(VK_SPACE);
    assert!(!b.app.slides && b.app.full && !b.app.is_set(crate::app::Timer::Slides) && !b.app.photos[first].selected, "Space stays with this photo");
    b.tap(VK_S);
    b.tap(VK_ESCAPE);
    assert!(!b.app.slides && !b.app.full && b.app.large.open);
    nothing_wrong(&work);
}

#[test]
fn a_gif_moves() {
    let work = samples::scratch("moving");
    let home = samples::trip(&work);
    samples::put(&home, "Moving\\one.gif", Some(samples::MOVING), None);
    let mut b = Bench::open(&work, &join(&home, "Moving"), (1440, 850), 1.0);
    let photo = b.photo("one");
    b.app.choose(Tile::Photo(photo), true);
    b.app.show_large();
    b.settle();
    assert_eq!(b.app.photos[photo].size, Some((8, 4)));
    // The middle of what is shown, point by point.
    let look = |b: &mut Bench, column: u32, line: u32| {
        let (place, screen) = (b.app.picture_place().unwrap(), b.canvas.copy().unwrap());
        let (x, y) = ((place.x + (column as f32 + 0.5) * place.w / 8.0) as usize, (place.y + (line as f32 + 0.5) * place.h / 4.0) as usize);
        let at = (y * screen.w as usize + x) * 4;
        <[u8; 3]>::try_from(&screen.data[at..at + 3]).unwrap()
    };
    let mut seen = Vec::new();
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(900) {
        b.step();
        let now = [look(&mut b, 2, 1), look(&mut b, 7, 3)];
        if seen.last() != Some(&now) { seen.push(now); }
        std::thread::sleep(Duration::from_millis(5));
    }
    let (red, green, blue) = ([0, 0, 255], [0, 255, 0], [255, 0, 0]);
    let round = [[red, red], [green, red], [red, blue]];
    let places: Vec<usize> = seen.iter().map(|one| round.iter().position(|other| one == other).unwrap_or_else(|| panic!("{seen:?}"))).collect();
    // Now and then one may be left out, if the computer is busy.
    let in_order = places.windows(2).filter(|pair| pair[1] == (pair[0] + 1) % 3).count();
    assert!(places.len() >= 5 && in_order * 3 >= (places.len() - 1) * 2, "{seen:?}");
    b.tap(VK_ESCAPE);
    assert!(!b.app.large.open);
    nothing_wrong(&work);
}

#[test]
fn the_lines_between_can_be_dragged() {
    let work = samples::scratch("widths");
    let home = samples::trip(&work);
    let mut b = Bench::open(&work, &home, (1440, 850), 1.0);
    let sheet = |b: &Bench| { let r = b.place(&Act::Sheet); (r.x, b.app.wide - r.right()) };
    let drag = |b: &mut Bench, edge: Edge, by: f32| {
        let (x, y) = b.point(&Act::Edge(edge));
        b.app.mouse_down(x, y, Button::Left, 1, Held::default(), None);
        // In steps, as a hand does it.
        for step in 1..=8 { b.app.mouse_move(x + by * step as f32 / 8.0, y + step as f32, None); b.settle(); }
        assert_eq!(b.app.hot, Some(Act::Edge(edge)), "the line stays lit while it is held");
        b.shot(&format!("widths-{edge:?}-{by}"));
        b.app.mouse_up(x + by, y, Button::Left);
        b.settle();
    };
    assert_eq!(sheet(&b), (248.0, 320.0));
    drag(&mut b, Edge::Side, 60.0);
    drag(&mut b, Edge::Details, -40.0);
    assert_eq!(sheet(&b), (308.0, 360.0), "a line follows the mouse, and the other one stays");
    // Close to where it usually is, it goes right there, and only leaves with a clear pull.
    drag(&mut b, Edge::Side, -50.0);
    drag(&mut b, Edge::Details, 27.0);
    assert_eq!(sheet(&b), (248.0, 320.0));
    drag(&mut b, Edge::Side, 12.0);
    assert_eq!(sheet(&b), (248.0, 320.0));
    drag(&mut b, Edge::Side, 20.0);
    assert_eq!(sheet(&b), (268.0, 320.0));
    drag(&mut b, Edge::Side, 40.0);
    drag(&mut b, Edge::Details, -40.0);
    assert_eq!(sheet(&b), (308.0, 360.0));
    b.app.close();

    // It is remembered. From 70 % of the usual width to a quarter more, and no further.
    let mut b = { drop(b); Bench::open(&work, &home, (1700, 900), 1.0) };
    assert_eq!(sheet(&b), (308.0, 360.0));
    drag(&mut b, Edge::Side, 500.0);
    drag(&mut b, Edge::Details, -500.0);
    assert_eq!(sheet(&b), (310.0, 400.0));
    assert!(all_drawn(&b.app));
    drag(&mut b, Edge::Side, -500.0);
    drag(&mut b, Edge::Details, 500.0);
    assert_eq!(sheet(&b), (174.0, 224.0));
    b.app.scrolls[Pane::Info as usize].jump(0.0);
    b.shot("widths-least");
    let folder = b.app.folders.iter().position(|folder| folder.entry.name == "Temples").unwrap();
    b.app.choose(Tile::Folder(folder), true);
    b.settle();
    b.shot("widths-least-folder");
    b.click_with(&Act::Edge(Edge::Side), Button::Left, 2, Held::default());
    b.click_with(&Act::Edge(Edge::Details), Button::Left, 2, Held::default());
    assert_eq!(sheet(&b), (248.0, 320.0), "a double click brings back the usual width");
    assert!(b.app.grab.is_none());

    // In a small window the photos keep their room, and what was wide is wide again in a large one.
    drag(&mut b, Edge::Side, 500.0);
    drag(&mut b, Edge::Details, -500.0);
    b.app.close();
    let mut b = { drop(b); Bench::open(&work, &home, (1100, 700), 1.0) };
    assert_eq!(sheet(&b), (248.0, 320.0));
    drag(&mut b, Edge::Details, 40.0);
    drag(&mut b, Edge::Side, 500.0);
    assert_eq!(sheet(&b), (288.0, 280.0), "one can have what the other one gave away");
    b.app.close();
    let b = { drop(b); Bench::open(&work, &home, (900, 700), 1.0) };
    assert!(b.app.narrow && b.app.zone(&Act::Edge(Edge::Side)).is_none() && sheet(&b) == (64.0, 280.0));
    nothing_wrong(&work);
}

#[test]
fn albums_can_be_put_in_order() {
    let work = samples::scratch("order");
    let home = samples::trip(&work);
    let mut b = Bench::open(&work, &home, (1440, 850), 1.0);
    let make = |b: &mut Bench, name: &str| { b.click(&Act::NewAlbum); b.key(VK_A, CTRL); b.write(name); b.tap(VK_RETURN); };
    for name in ["One", "Two", "Three", "Four"] { make(&mut b, name); }
    let names = |b: &Bench| b.app.data.albums.iter().map(|album| album.name.clone()).collect::<Vec<_>>().join(" ");
    let row = |b: &Bench, name: &str| Act::Scope(Scope::Album(b.app.data.albums.iter().find(|album| album.name == name).unwrap().id));
    assert_eq!(names(&b), "Four Three Two One");

    // A press with a slight tremble still opens it.
    let act = row(&b, "Two");
    let (x, y) = b.point(&act);
    b.app.mouse_down(x, y, Button::Left, 1, Held::default(), None);
    b.app.mouse_move(x + 1.0, y + 1.0, None);
    b.app.mouse_up(x + 1.0, y + 1.0, Button::Left);
    b.settle();
    assert_eq!((b.app.title(), names(&b)), ("Two".into(), "Four Three Two One".into()));

    let carry = |b: &mut Bench, name: &str, by: f32| {
        let act = row(b, name);
        let (x, y) = b.point(&act);
        b.app.mouse_down(x, y, Button::Left, 1, Held::default(), None);
        for step in 1..=10 { b.app.mouse_move(x, y + by * step as f32 / 10.0, None); b.settle(); }
        (x, y + by)
    };
    let (x, y) = carry(&mut b, "One", -77.0);
    b.shot("order-carried");
    assert_eq!((names(&b).as_str(), b.app.new_place()), ("Four Three Two One", Some((3, 1))), "nothing moves yet, a line shows where it would go");
    b.app.mouse_up(x, y, Button::Left);
    b.settle();
    assert_eq!((b.app.title(), names(&b)), ("Two".into(), "Four One Three Two".into()), "being carried doesn't open it");
    let (x, y) = carry(&mut b, "Four", 900.0);
    b.shot("order-last");
    b.app.mouse_up(x, y, Button::Left);
    assert_eq!(names(&b), "One Three Two Four", "far below is the end");
    // Right above and right below itself is where it is already.
    for by in [-20.0, 20.0] {
        let (x, y) = carry(&mut b, "Three", by);
        assert_eq!(b.app.new_place(), None);
        b.app.mouse_up(x, y, Button::Left);
        assert_eq!(names(&b), "One Three Two Four");
    }

    // Escape, and a mouse that something else takes away, leave everything as it was.
    carry(&mut b, "Four", -80.0);
    b.tap(VK_ESCAPE);
    assert_eq!((names(&b), b.app.grab.is_none()), ("One Three Two Four".into(), true));
    b.app.mouse_up(x, y, Button::Left);
    carry(&mut b, "One", 50.0);
    assert_eq!(b.app.new_place(), Some((0, 2)));
    b.app.mouse_lost();
    b.settle();
    assert_eq!(names(&b), "One Three Two Four");

    // It is remembered, also while other windows save their settings. A new album is on top, and one that is gone leaves no gap.
    let other = Data::open(Some(b.app.data.folder.clone())).unwrap();
    other.save_settings();
    let two = b.app.data.albums[2].id;
    b.app.ask_delete_album(two);
    b.tap(VK_RETURN);
    make(&mut b, "Five");
    assert_eq!(names(&b), "Five One Three Four");
    b.app.close();
    let mut b = { drop(b); Bench::open(&work, &home, (1440, 700), 1.0) };
    assert_eq!(names(&b), "Five One Three Four");

    // More albums than fit: carried beyond the end, the list goes along.
    for number in 1..=12 { make(&mut b, &format!("N{number}")); }
    let scroll = |b: &Bench| b.app.scrolls[Pane::Albums as usize];
    b.app.scrolls[Pane::Albums as usize].jump(0.0);
    b.app.dirty = true;
    b.settle();
    assert!(scroll(&b).most() > 0.0 && names(&b).starts_with("N12 N11 "));
    let act = row(&b, "N12");
    let (x, y) = b.point(&act);
    b.app.mouse_down(x, y, Button::Left, 1, Held::default(), None);
    let below = scroll(&b).view.bottom() + 40.0;
    b.app.mouse_move(x, below, None);
    b.wait("the end of the list", |app| app.scrolls[Pane::Albums as usize].at == app.scrolls[Pane::Albums as usize].most());
    b.settle();
    b.shot("order-scrolled");
    assert_eq!(b.app.new_place(), Some((0, 16)));
    b.app.mouse_up(x, below, Button::Left);
    b.settle();
    assert!(names(&b).starts_with("N11 N10 ") && names(&b).ends_with(" Five One Three Four N12"), "{}", names(&b));
    nothing_wrong(&work);
}

#[test]
fn folders_without_photos_are_left_out() {
    let work = samples::scratch("bare");
    let home = samples::trip(&work);
    // Folders in folders without a photo at the end, only other files, a video far down, and a photo that is hidden from everyone.
    std::fs::create_dir_all(join(&home, "Projects\\one\\src")).unwrap();
    samples::put(&home, "Projects\\one\\src\\notes.txt", Some(b"words"), None);
    samples::put(&home, "Papers\\bill.pdf", Some(b"words"), None);
    samples::put(&home, "Trips\\2026\\May\\walk.mp4", Some(b"film"), None);
    std::fs::create_dir_all(join(&home, "Trips\\2027")).unwrap();
    let mut b = Bench::open(&work, &home, (1440, 850), 1.25);
    let shown = |b: &Bench| b.app.tiles.iter().filter_map(|tile| match tile { Tile::Folder(i) => Some(b.app.folders[*i].entry.name.clone()), _ => None }).collect::<Vec<_>>();
    assert_eq!(shown(&b), ["Old town", "Prints", "Snow", "Temples", "Trips"], "only those with a photo or video somewhere inside");
    let trips = b.app.folders.iter().position(|folder| folder.entry.name == "Trips").unwrap();
    assert_eq!(b.app.folders[trips].contents().as_deref(), Some("1 folder"), "and the others don't count");
    assert!(b.app.detail.starts_with("14 photos, 5 folders, "), "{}", b.app.detail);
    b.shot("bare-left-out");

    // Something arrives, close by and far down.
    samples::put(&home, "Papers\\scan.jpg", Some(&samples::picture(4, 300, 200)), None);
    b.app.come_back();
    b.wait("the folder that has a photo now", |app| app.detail.starts_with("14 photos, 6 folders, "));
    b.settle();
    samples::put(&home, "Projects\\one\\src\\logo.png", Some(&samples::picture(4, 300, 200)), None);
    b.app.reload();
    let columns = b.app.columns;
    b.app.set_columns(columns + 1);
    b.app.set_columns(columns);
    assert!(b.app.rows.is_empty(), "a window that changes its size meanwhile does no harm");
    b.settle();
    assert_eq!(shown(&b), ["Old town", "Papers", "Prints", "Projects", "Snow", "Temples", "Trips"]);

    // The last photo leaves while its folder is the chosen one.
    let papers = b.app.folders.iter().position(|folder| folder.entry.name == "Papers").unwrap();
    b.app.choose(Tile::Folder(papers), true);
    b.settle();
    std::fs::remove_file(join(&home, "Papers\\scan.jpg")).unwrap();
    b.app.come_back();
    b.wait("the folder to go", |app| app.detail.starts_with("14 photos, 6 folders, "));
    b.settle();
    assert!(!shown(&b).contains(&"Papers".into()) && b.app.current.is_some_and(|tile| b.app.place_of(tile).is_some()), "what is chosen is always there");

    // If it only turns out late, when the tile is drawn.
    let snow = b.app.folders.iter().position(|folder| folder.entry.name == "Snow").unwrap();
    b.app.choose(Tile::Folder(snow), true);
    let id = b.app.folders[snow].id;
    b.app.post.send(crate::desk::Message::Glance(id, Ok(Default::default())));
    b.settle();
    assert!(!shown(&b).contains(&"Snow".into()) && b.app.detail.starts_with("14 photos, 5 folders, "));
    assert!(matches!(b.app.current, Some(Tile::Folder(i)) if b.app.folders[i].entry.name == "Temples"), "the next one is chosen");

    // A folder with nothing but such folders says so. One that was made here stays, because it is about to be filled.
    b.app.open_folder(&join(&home, "Projects\\one"), None);
    b.settle();
    std::fs::remove_file(join(&home, "Projects\\one\\src\\logo.png")).unwrap();
    b.app.come_back();
    b.wait("an empty page", |app| app.tiles.is_empty());
    b.shot("bare-nothing-else");
    b.key(VK_N, Held { ctrl: true, shift: true, alt: false });
    b.write("Best of");
    b.tap(VK_RETURN);
    b.settle();
    b.click(&Act::Reload);
    b.settle();
    assert_eq!(shown(&b), ["Best of"]);
    nothing_wrong(&work);
}

#[test]
fn folders_can_be_among_the_photos() {
    let work = samples::scratch("folders");
    let home = samples::trip(&work);
    for (name, time) in [("Temples", "2026-12-26T11:00:00Z"), ("Prints", "2026-12-25T11:00:00Z"), ("Snow", "2026-12-20T11:00:00Z"), ("Empty", "2026-12-20T09:00:00Z"), ("Old town", "2026-12-29T09:00:00Z")] {
        samples::created(&join(&home, name), crate::time::read(time).unwrap());
    }
    let mut b = Bench::open(&work, &home, (1440, 850), 1.25);
    // Every heading with the folders below it, and how many photos.
    let days = |b: &Bench| b.app.rows.iter().filter_map(|row| match &row.what {
        Line::Heading { title, tiles, group } => {
            let folders: Vec<&str> = b.app.tiles[tiles.clone()].iter().filter_map(|tile| match tile { Tile::Folder(i) => Some(b.app.folders[*i].entry.name.as_str()), _ => None }).collect();
            Some(format!("{title}: {} + {}{}", folders.join(", "), tiles.len() - folders.len(), if group.is_some() { ", all" } else { "" }))
        }
        _ => None,
    }).collect::<Vec<_>>();
    assert!(b.app.data.folders_on_top && days(&b)[0].starts_with("Folders: Old town, Prints, Snow, Temples + 0"), "on top at first: {:?}", days(&b));
    b.shot("folders-on-top");
    let photo = b.photo("DSCF2146");
    b.app.choose(Tile::Photo(photo), true);
    b.click(&Act::FoldersOnTop);
    b.shot("folders-among");
    assert_eq!(days(&b), [
        "Tuesday, 29 December 2026: Old town + 0", "Saturday, 26 December 2026: Temples + 6, all", "Friday, 25 December 2026: Prints + 0", "Thursday, 24 December 2026:  + 8, all", "Sunday, 20 December 2026: Snow + 0",
    ], "each one is on the day it was created");
    assert_eq!((b.app.current, b.names().len(), b.app.detail.starts_with("14 photos, 4 folders, ")), (Some(Tile::Photo(photo)), 14, true), "what was chosen stays, and no photo is lost");
    assert!(all_drawn(&b.app));
    let order = |b: &Bench| b.app.tiles.iter().map(|tile| match tile { Tile::Photo(i) => b.app.photos[*i].files[0].modified, Tile::Folder(i) => b.app.folders[*i].entry.created, Tile::Person(_) => 0 }).collect::<Vec<_>>();
    assert!(order(&b).is_sorted_by(|a, b| a >= b), "by the time too, within a day");

    // Keys go through folders and photos alike. The large view only knows photos.
    let temples = b.app.folders.iter().position(|folder| folder.entry.name == "Temples").unwrap();
    let at = b.app.tiles.iter().position(|&tile| tile == Tile::Folder(temples)).unwrap();
    let last = b.app.tiles[..at].iter().rev().find_map(|tile| match tile { Tile::Photo(i) => Some(*i), _ => None });
    let next = b.app.tiles[at..].iter().find_map(|tile| match tile { Tile::Photo(i) => Some(*i), _ => None }).unwrap();
    let before = last.unwrap_or(photo);
    b.app.focus = Focus::Sheet;
    b.app.choose(Tile::Photo(before), true);
    b.tap(VK_RETURN);
    assert!(b.app.large.open);
    b.tap(VK_RIGHT);
    let second = b.app.chosen().unwrap();
    b.tap(VK_LEFT);
    assert_eq!(b.app.chosen(), Some(before), "there and back");
    for _ in 0..20 { b.tap(VK_RIGHT); }
    assert_eq!(b.app.photos[b.app.chosen().unwrap()].name(), "DSCF2133", "through all of them, past every folder, to the last photo");
    assert!(second != before && next < b.app.photos.len());
    b.tap(VK_ESCAPE);
    b.tap(VK_HOME);
    assert!(matches!(b.app.current, Some(Tile::Folder(_))), "the newest is a folder");
    b.tap(VK_RIGHT);
    b.tap(VK_LEFT);
    assert!(matches!(b.app.current, Some(Tile::Folder(_))));

    // Selecting is only for photos.
    let chosen = |b: &Bench| b.app.photos.iter().filter(|photo| photo.selected).count();
    b.key(VK_A, CTRL);
    assert_eq!((chosen(&b), b.app.photos.len()), (14, 14));
    b.click(&Act::Clear);
    let row = b.app.rows.iter().position(|row| matches!(&row.what, Line::Heading { title, .. } if title.starts_with("Saturday"))).unwrap();
    b.click(&Act::Select(row));
    assert_eq!(chosen(&b), 6, "a day's button takes its photos, not its folders");
    b.click(&Act::Clear);

    // The other orders, the filters and the search
    b.click(&Act::Sort(Sort::Oldest));
    assert!(order(&b).is_sorted() && days(&b)[0] == "Sunday, 20 December 2026: Snow + 0", "{:?}", days(&b));
    b.click(&Act::Sort(Sort::Name));
    assert_eq!(days(&b), ["Folders and photos: Old town, Prints, Snow, Temples + 14, all"]);
    assert_eq!(b.app.tiles[0], Tile::Photo(b.photo("DSCF2133")), "by name, all of them together");
    b.click(&Act::Sort(Sort::Size));
    assert!(b.app.tiles[14..].iter().all(|tile| matches!(tile, Tile::Folder(_))), "a folder has no size, so it comes last");
    b.click(&Act::Show(Show::Raw));
    assert_eq!((b.names().len(), b.app.tiles.len()), (5, 5), "a filter for photos hides folders");
    assert!(!b.app.zone(&Act::FoldersOnTop).unwrap().enabled, "and there is nothing to switch then");
    b.click(&Act::Show(Show::All));
    b.click(&Act::Sort(Sort::Newest));
    b.key(VK_F, CTRL);
    b.write("temples");
    assert_eq!(days(&b), ["Saturday, 26 December 2026: Temples + 0"]);
    b.tap(VK_ESCAPE);
    b.app.close();

    // It is remembered, and there is room for it in a narrow window.
    let mut b = { drop(b); Bench::open(&work, &home, (900, 700), 1.0) };
    assert!(!b.app.data.folders_on_top && days(&b).len() == 5);
    b.shot("folders-narrow");
    b.click(&Act::FoldersOnTop);
    assert!(b.app.data.folders_on_top && days(&b)[0].starts_with("Folders: "), "and back on top");
    b.shot("folders-narrow-on-top");
    b.click(&Act::Scope(Scope::Favorites));
    assert!(b.app.zone(&Act::FoldersOnTop).is_none(), "favorites have no folders");
    nothing_wrong(&work);
}

fn nothing_wrong(work: &str) { assert_eq!(std::fs::read_to_string(join(work, "data\\log.txt")).unwrap_or_default(), "", "nothing went wrong on the way"); }

/// Opens the menu of something and takes the line that is called this.
fn from_menu(b: &mut Bench, act: &Act, label: &str) {
    b.click_with(act, Button::Right, 1, Held::default());
    pick(b, label);
}

fn pick(b: &mut Bench, label: &str) {
    let at = { let menu = b.app.menu.as_ref().unwrap(); menu.items.iter().position(|item| item.label == label && item.enabled).unwrap_or_else(|| panic!("no {label} among {:?}", menu.items.iter().map(|item| item.label.as_str()).collect::<Vec<_>>())) };
    b.click(&Act::Menu(at));
}

fn labels(b: &Bench) -> Vec<&str> { b.app.menu.as_ref().map_or(Vec::new(), |menu| menu.items.iter().map(|item| item.label.as_str()).collect()) }
fn said(b: &Bench) -> &str { if let Bar::Said { text, .. } = &b.app.bar { text } else { "" } }
fn tile_of(b: &Bench, folder: &str) -> Act { Act::Tile(Tile::Folder(b.app.folders.iter().position(|one| one.entry.name == folder).unwrap_or_else(|| panic!("no folder {folder}")))) }
fn has_tile(b: &Bench, folder: &str) -> bool { b.app.tiles.iter().any(|tile| matches!(tile, Tile::Folder(i) if b.app.folders[*i].entry.name == folder)) }

#[test]
fn people_are_found_by_their_faces() {
    let work = samples::scratch("people-page");
    let home = samples::family(&work);
    samples::put(&home, "Landscape\\DSCF4000.JPG", Some(&samples::picture(4, 900, 600)), None);
    let mut b = Bench::open(&work, &home, (1440, 850), 1.0);
    assert!(b.app.finding.stop.is_none() && !crate::media::exists(&join(&work, "data\\people.json")), "nobody is looked for before the user wants it");
    b.click(&Act::Scope(Scope::People));
    b.shot("people-before");
    assert!(b.app.persons.is_empty() && b.app.finding.stop.is_none() && b.app.zone(&Act::Search).is_none());
    b.click(&Act::FindPeople);
    assert!(b.app.finding.at.trouble.is_none(), "{:?}", b.app.finding.at);
    b.app.mouse_leave();
    assert_eq!(b.app.current, None);
    b.shot("people");

    // Everybody is there once, with all of their photos.
    let photos = |b: &Bench| b.app.persons.iter().map(|one| one.shown.photos).collect::<Vec<_>>();
    assert_eq!((photos(&b), b.app.detail.as_str()), (vec![9, 9, 8, 8, 8], "5 people in 37 photos"));
    assert!(b.app.persons.iter().all(|one| one.small.picture.is_some()), "their faces are shown");
    let real = |b: &Bench| { let first = b.app.photos.iter().map(|photo| photo.name()[4..].parse::<usize>().unwrap() - 3000).collect::<Vec<_>>(); (0..5).find(|who| (0..36).all(|photo| samples::who_is_in(photo).contains(who) == first.contains(&photo))) };
    let mut all = Vec::new();
    for i in 0..5 {
        b.click(&Act::Tile(Tile::Person(i)));
        all.push(real(&b).expect("one person's photos, and only those"));
        b.click(&Act::Up);
        assert_eq!((b.app.scope, b.app.current), (Scope::People, Some(Tile::Person(i))), "going up leads back to everybody");
    }
    all.sort();
    assert_eq!(all, [0, 1, 2, 3, 4]);

    // The keys go from one to the next.
    b.tap(VK_HOME);
    b.tap(VK_RIGHT);
    assert_eq!(b.app.current, Some(Tile::Person(1)));
    b.tap(VK_RETURN);
    assert!(matches!(b.app.scope, Scope::Person(_)));
    b.tap(VK_BACK);

    // Names
    b.click(&Act::NamePerson(0));
    assert!(b.app.ask.is_some());
    b.write("Ada");
    b.tap(VK_RETURN);
    assert_eq!(b.app.persons[0].shown.name.as_deref(), Some("Ada"));
    let act = Act::Tile(Tile::Person(1));
    from_menu(&mut b, &act, "Add a name");
    b.write("ada");
    b.shot("people-name");
    b.tap(VK_RETURN);
    assert!(b.app.ask.as_ref().unwrap().title == "Is this Ada, too?");
    b.tap(VK_RETURN);
    assert_eq!((photos(&b), said(&b)), (vec![16, 8, 8, 8], "The photos of both are under Ada now."), "two of the photos show both");
    b.click(&Act::Undo);
    assert_eq!(photos(&b), [9, 8, 8, 8, 9], "whoever comes back does so at the end");
    // Those with a name come first.
    let names = |b: &Bench| b.app.persons.iter().map(|one| one.shown.name.clone().unwrap_or_default()).collect::<Vec<_>>();
    b.click(&Act::NamePerson(3));
    b.write("Can");
    b.tap(VK_RETURN);
    assert_eq!((photos(&b), names(&b)), (vec![9, 8, 9, 8, 8], ["Ada", "Can", "", "", ""].map(str::to_owned).to_vec()));
    b.shot("people-order");
    let act = Act::Tile(Tile::Person(1));
    from_menu(&mut b, &act, "Rename");
    b.tap(VK_BACK);
    b.tap(VK_RETURN);
    assert_eq!((photos(&b), names(&b)[0].as_str()), (vec![9, 9, 8, 8, 8], "Ada"));
    b.app.search.set("ad");
    b.app.set(crate::app::Timer::Search, 1);
    b.settle();
    assert_eq!(b.app.tiles.len(), 1, "names can be searched");
    b.shot("people-named");
    b.app.search.set("");
    b.app.set(crate::app::Timer::Search, 1);
    b.settle();

    // The page of one of them
    let ada = b.app.persons.iter().position(|one| one.shown.name.is_some()).unwrap();
    b.click(&Act::Tile(Tile::Person(ada)));
    assert_eq!((b.app.title(), b.app.photos.len()), ("Ada".into(), 9));
    let first = b.app.photos[0].path().to_owned();
    b.click(&Act::Tile(Tile::Photo(0)));
    b.shot("person");
    from_menu(&mut b, &Act::Tile(Tile::Photo(0)), "Not this person");
    assert!(b.app.photos.len() == 8 && b.app.photos.iter().all(|photo| photo.path() != first) && crate::media::exists(&first), "{}", said(&b));
    b.key(VK_Z, CTRL);
    assert_eq!(b.app.photos.len(), 9);
    b.click(&Act::Tick(1));
    b.click(&Act::Tick(2));
    b.click(&Act::TakeOut);
    assert_eq!((b.app.photos.len(), said(&b)), (7, "Removed 2 photos from Ada. The files stay where they are."));
    b.click(&Act::Undo);
    b.click(&Act::Name);
    b.write("Ada Example");
    b.tap(VK_RETURN);
    assert_eq!(b.app.title(), "Ada Example");

    // The newest photo stands for somebody until another one is chosen.
    let cover = |b: &Bench| b.app.persons.iter().find(|one| one.shown.name.is_some()).unwrap().shown.cover.clone();
    let Tile::Photo(first) = b.app.tiles[0] else { panic!("a photo") };
    let newest = b.app.photos[first].path().to_owned();
    // One in which they are alone
    let other = b.app.photos.iter().position(|photo| { let number = photo.name()[4..].parse::<usize>().unwrap() - 3000; number < 30 && number % 6 == 4 }).unwrap();
    let chosen = b.app.photos[other].path().to_owned();
    from_menu(&mut b, &Act::Tile(Tile::Photo(other)), "Change cover image");
    b.wait("the photo", |app| app.ask.as_ref().unwrap().cutting.as_ref().unwrap().frame.is_some());
    b.settle();
    let frame = |b: &Bench| b.app.ask.as_ref().unwrap().cutting.as_ref().unwrap().frame.unwrap();
    let at_first = frame(&b);
    let (x, y) = b.place(&Act::Cutout).center();
    b.app.wheel(x, y, 3.0, Held::default());
    assert!(frame(&b).zoom > at_first.zoom * 1.4);
    b.app.mouse_down(x, y, Button::Left, 1, Held::default(), None);
    b.app.mouse_move(x + 40.0, y, None);
    b.app.mouse_up(x + 40.0, y, Button::Left);
    assert!(frame(&b).x < at_first.x && frame(&b).y == at_first.y, "the picture goes along with the mouse, so what is further left is in the circle");
    b.settle();
    b.shot("cover");
    let slider = b.place(&Act::CutZoom);
    b.app.mouse_down(slider.x, slider.center().1, Button::Left, 1, Held::default(), None);
    assert_eq!(frame(&b).zoom, 1.0);
    b.app.mouse_move(slider.right(), slider.center().1, None);
    b.app.mouse_up(slider.right(), slider.center().1, Button::Left);
    assert!((frame(&b).zoom - 10.0).abs() < 0.01);
    b.click(&Act::CutCenter);
    assert_eq!(frame(&b), at_first);
    b.tap(VK_OEM_PLUS);
    b.tap(VK_RIGHT);
    let placed = frame(&b);
    assert!(placed.zoom > at_first.zoom && placed.x < at_first.x);
    b.tap(VK_RETURN);
    assert_eq!(said(&b), "Changed the cover image of Ada Example.");
    b.click(&Act::Back);
    assert!(cover(&b).path == chosen && matches!(&cover(&b).cut, crate::covers::Cut::Chosen(now) if (now.x - placed.x).abs() < 0.001 && (now.zoom - placed.zoom).abs() < 0.001));
    b.shot("people-cover");
    let ada = Act::Tile(Tile::Person(b.app.persons.iter().position(|one| one.shown.name.is_some()).unwrap()));
    from_menu(&mut b, &ada, "Change cover image");
    b.wait("the photo", |app| app.ask.as_ref().unwrap().cutting.as_ref().unwrap().frame.is_some());
    assert!((frame(&b).zoom - placed.zoom).abs() < 0.001, "it is as it was left");
    b.tap(VK_ESCAPE);
    from_menu(&mut b, &ada, "Use the newest photo");
    assert_eq!(cover(&b).path, newest);
    assert!(b.app.persons.iter().all(|one| one.small.picture.is_some()));

    // Somebody who isn't to be seen
    from_menu(&mut b, &Act::Tile(Tile::Person(4)), "Hide this person");
    assert_eq!((b.app.tiles.len(), b.app.persons.len()), (4, 5));
    b.click(&Act::PeopleFolders);
    b.shot("people-folders");
    pick(&mut b, "Show hidden people");
    assert_eq!(b.app.tiles.len(), 5);
    from_menu(&mut b, &Act::Tile(Tile::Person(4)), "Show this person again");
    b.click(&Act::PeopleFolders);
    assert!(!labels(&b).iter().any(|label| label.ends_with("hidden people")) && !b.app.finding.all);
    b.tap(VK_ESCAPE);
    assert_eq!(b.app.tiles.len(), 5);
    b.app.close();
    drop(b);

    // The next time they are there at once. What moved is known, what is new is looked at, and what is hidden isn't shown.
    let mut b = Bench::open(&work, &home, (1000, 700), 1.0);
    b.click(&Act::Scope(Scope::People));
    b.app.mouse_leave();
    b.shot("people-narrow");
    assert_eq!((photos(&b), b.app.persons.iter().filter_map(|one| one.shown.name.clone()).collect::<Vec<_>>()), (vec![9, 9, 8, 8, 8], vec!["Ada Example".to_owned()]));
    let more = join(&home, "More");
    std::fs::create_dir_all(&more).unwrap();
    for i in 24..30 { std::fs::rename(join(&home, &format!("DSCF{}.JPG", 3000 + i)), join(&more, &format!("Four {i}.jpg"))).unwrap(); }
    std::fs::copy(join(&more, "Four 24.jpg"), join(&more, "again.jpg")).unwrap();
    b.click(&Act::PeopleFolders);
    pick(&mut b, "Look for new photos");
    assert_eq!(photos(&b).into_iter().max(), Some(9));
    assert_eq!((photos(&b).iter().sum::<usize>(), b.app.detail.as_str()), (43, "5 people in 38 photos"));
    b.app.set_hidden(&more, true);
    b.settle();
    assert_eq!((photos(&b).iter().sum::<usize>(), b.app.persons.len()), (34, 4), "in two photos, somebody without a name isn't shown");
    b.app.set_hidden(&more, false);
    b.settle();
    assert_eq!((photos(&b).iter().sum::<usize>(), b.app.persons.len()), (43, 5));

    // Forgetting everybody leaves nothing behind but the photos.
    b.click(&Act::PeopleFolders);
    pick(&mut b, "Forget all people");
    b.tap(VK_RETURN);
    assert!(!b.app.finding.on && b.app.persons.is_empty() && b.app.zone(&Act::FindPeople).is_some());
    for name in ["people.json", "faces.bin", "people.lock"] { assert!(!crate::media::exists(&join(&work, &format!("data\\{name}"))), "{name}"); }
    nothing_wrong(&work);
}

#[test]
fn folders_can_be_hidden() {
    let work = samples::scratch("hidden");
    let home = samples::trip(&work);
    let temples = join(&home, "Temples");
    let mut b = Bench::open(&work, &home, (1440, 850), 1.0);
    let album = b.app.data.add_album("Japan").unwrap();
    b.app.open_folder(&temples, None);
    b.settle();
    b.app.set_favorite(&[0, 1], true);
    let shots = b.app.shots(&[0, 1, 2]);
    b.app.put_into(album, shots);
    b.app.open_folder(&home, None);
    b.settle();
    assert_eq!(b.app.tree.current.and_then(|id| b.app.tree.find(id)).map(|node| node.name.as_str()), Some("Winter in Kyoto"));
    let node = |b: &Bench| b.app.tree.nodes.iter().find(|node| node.name == "Temples").map(|node| (Act::Node(node.id), node.veiled, node.hearts)).unwrap();
    let count = |b: &Bench| (b.app.hearts, b.app.data.album(album).unwrap().photos.count(&b.app.data.veil));
    assert_eq!(count(&b), (2, 3));

    let tile = tile_of(&b, "Temples");
    from_menu(&mut b, &tile, "Hide");
    b.wait("the hidden folder in the side bar", |app| app.tree.nodes.iter().any(|node| node.name == "Temples"));
    b.settle();
    b.shot("hidden");
    assert!(!has_tile(&b, "Temples") && has_tile(&b, "Prints") && node(&b).1, "it is gone from the middle, but still in the side bar");
    assert_eq!((count(&b), node(&b).2), ((0, 0), 0), "nor is anything in it counted");
    let act = node(&b).0;
    b.click(&act);
    assert_eq!((b.app.title().as_str(), b.app.zone(&Act::Expand(if let Act::Node(id) = act { id } else { 0 })).is_none()), ("Winter in Kyoto", true), "a click on it does nothing");
    b.click(&Act::Scope(Scope::Deep));
    assert_eq!(b.app.photos.len(), 24, "nor are its photos shown with the subfolders");
    for scope in [Scope::Favorites, Scope::Album(album)] { b.app.open_scope(scope); b.settle(); assert_eq!((b.app.photos.len(), b.app.missing), (0, 0)); }
    b.click(&Act::Scope(Scope::Folder));

    // It stays so, until the user wants it back.
    b.app.close();
    drop(b);
    let mut b = Bench::open(&work, &home, (1440, 850), 1.0);
    b.wait("the folder in the side bar", |app| app.tree.current.is_some());
    let open = b.app.tree.current.unwrap();
    b.app.toggle_node(open);
    b.wait("the folders in it", |app| app.tree.nodes.iter().any(|node| node.name == "Temples"));
    b.settle();
    assert!(node(&b).1 && !has_tile(&b, "Temples"));
    let act = node(&b).0;
    if let Act::Node(id) = act { (b.app.tree.show, b.app.dirty) = (Some(id), true); }
    b.settle();
    b.click_with(&act, Button::Right, 1, Held::default());
    assert_eq!(labels(&b), ["Unhide", "Show in File Explorer"]);
    b.shot("unhide");
    pick(&mut b, "Unhide");
    assert!(has_tile(&b, "Temples") && !node(&b).1 && count(&b) == (2, 3) && node(&b).2 == 2);

    // Undo, a folder that is open, and one that is opened on purpose
    let tile = tile_of(&b, "Temples");
    from_menu(&mut b, &tile, "Hide");
    b.click(&Act::Undo);
    assert!(has_tile(&b, "Temples"));
    b.app.open_folder(&temples, None);
    b.settle();
    b.app.set_hidden(&temples, true);
    b.settle();
    assert_eq!(b.app.title(), "Winter in Kyoto", "whoever is in there is led out");
    b.app.open_folder(&temples, None);
    b.settle();
    assert_eq!((b.app.title(), b.app.photos.len()), ("Temples".into(), 6), "whoever goes there on purpose sees it");
    b.app.open_folder(&home, None);
    b.settle();
    b.app.set_hidden(&join(&home, "Snow\\Morning"), true);
    b.settle();
    assert!(!has_tile(&b, "Snow"), "a folder with nothing but hidden folders is as good as empty");
    let root = crate::media::root(&home);
    assert!(!b.app.can_hide(&root) && !b.app.can_secure(&root) && !b.app.can_hide("C:\\Users") && b.app.can_secure(&home), "what Windows' own places are in can't be hidden");
    nothing_wrong(&work);
}

#[test]
fn secure_folders_need_a_pin() {
    let work = samples::scratch("secure");
    let home = samples::trip(&work);
    let ours = join(&home, "Temples");
    let mut b = Bench::open(&work, &home, (1440, 850), 1.0);
    b.app.data.pin(&ours, true);
    b.app.read_roots();
    b.click(&tile_of(&b, "Temples"));
    b.app.open_folder(&ours, None);
    b.settle();
    b.app.set_favorite(&[0], true);
    b.click(&Act::Up);
    assert!(b.app.zone(&Act::Scope(Scope::Secure)).is_none() && b.app.hearts == 1);

    // The first time, the PIN is chosen.
    let tile = tile_of(&b, "Temples");
    from_menu(&mut b, &tile, "Add to secure folders");
    let wrong = |b: &Bench| b.app.ask.as_ref().and_then(|ask| ask.wrong.clone()).unwrap_or_default();
    b.write("2 5x");
    b.tap(VK_RETURN);
    assert_eq!(wrong(&b), "Use at least 4 digits.");
    b.write("2580");
    assert_eq!(b.app.ask.as_ref().unwrap().field.as_ref().unwrap().shown(), "\u{2022}\u{2022}\u{2022}\u{2022}");
    b.shot("pin");
    b.tap(VK_RETURN);
    b.write("2581");
    b.tap(VK_RETURN);
    assert_eq!((wrong(&b).as_str(), has_tile(&b, "Temples")), ("That isn't the same PIN.", true));
    b.write("2580");
    b.tap(VK_RETURN);
    b.shot("secured");
    let seen = |b: &Bench| has_tile(b, "Temples") || b.app.tree.nodes.iter().any(|node| node.name == "Temples") || b.app.hearts > 0;
    assert!(b.app.ask.is_none() && !seen(&b), "{}", said(&b));
    b.click(&Act::Scope(Scope::Deep));
    assert_eq!(b.app.photos.len(), 24);
    assert!(b.app.back.iter().all(|spot| spot.folder != ours), "the way back doesn't lead there");

    // Only the PIN opens it.
    b.click(&Act::Scope(Scope::Secure));
    assert!(b.app.scope == Scope::Deep && b.app.ask.is_some());
    b.write("0000");
    b.tap(VK_RETURN);
    assert_eq!((wrong(&b).as_str(), b.app.scope), ("That isn't the PIN.", Scope::Deep));
    b.write("2580");
    b.tap(VK_RETURN);
    b.app.mouse_leave();
    b.shot("secure");
    assert!(b.app.scope == Scope::Secure && has_tile(&b, "Temples") && b.app.tiles.len() == 1);
    b.click_with(&tile_of(&b, "Temples"), Button::Left, 2, Held::default());
    assert_eq!((b.app.title(), b.app.photos.len(), b.app.crumbs().len()), ("Temples".into(), 6, 0), "where it is stays unsaid");
    b.shot("in-secure");
    b.click(&Act::Up);
    assert_eq!((b.app.scope, b.app.current), (Scope::Secure, Some(Tile::Folder(0))));
    b.app.open_folder(&ours, None);
    b.settle();
    b.click(&Act::Lock);
    assert!(b.app.scope == Scope::Nothing && b.app.photos.is_empty() && !b.app.unlocked && b.app.folder != ours);
    while b.app.can_go_back() { b.key(VK_LEFT, Held { alt: true, ..Default::default() }); assert!(b.app.ask.is_none() && !seen(&b) && b.app.folder != ours && b.app.scope != Scope::Secure); if b.app.scope == Scope::Nothing { break; } }
    b.app.open_folder(&ours, None);
    b.settle();
    assert!(b.app.ask.is_some());
    b.tap(VK_ESCAPE);
    assert!(b.app.ask.is_none() && b.app.photos.iter().all(|photo| !photo.path().contains("Temples")));

    // It stays open while somebody is there, and for two minutes after that.
    let running = |b: &Bench| b.app.time_until(crate::app::Timer::Lock).is_some_and(|left| (100_000..=120_000).contains(&left));
    let there = |b: &Bench| b.app.ask.is_none() && b.app.folder == ours && b.app.photos.len() == 6;
    let stays = |b: &Bench| b.app.unlocked && !b.app.is_set(crate::app::Timer::Lock);
    b.app.open_scope(Scope::Secure);
    b.write("2580");
    b.tap(VK_RETURN);
    assert!(b.app.scope == Scope::Secure && stays(&b));
    b.app.open_folder(&ours, None);
    b.settle();
    assert!(b.app.ask.is_none() && stays(&b));
    b.app.open_scope(Scope::Favorites);
    b.settle();
    assert!(running(&b) && !seen(&b));
    b.app.set(crate::app::Timer::Lock, 5_000);
    b.app.open_folder(&home, None);
    b.settle();
    assert!(b.app.time_until(crate::app::Timer::Lock).is_some_and(|left| left <= 5_000), "going around elsewhere doesn't make it longer");
    b.app.open_folder(&ours, None);
    b.settle();
    assert!(there(&b) && stays(&b), "back within that time, nobody is asked");
    b.app.open_folder(&home, None);
    b.settle();
    b.app.set(crate::app::Timer::Lock, 0);
    b.settle();
    assert!(!b.app.unlocked && b.app.scope == Scope::Folder && b.app.folder == home, "what is on the screen elsewhere stays");
    b.app.open_folder(&ours, None);
    assert!(b.app.ask.is_some());
    b.write("2580");
    b.tap(VK_RETURN);
    // Minimized, and back in time. The second time nobody comes back.
    b.app.mind_secure(false);
    assert!(running(&b));
    b.app.mind_secure(true);
    assert!(there(&b) && stays(&b));
    b.app.mind_secure(false);
    b.app.set(crate::app::Timer::Lock, 0);
    b.settle();
    assert!(!b.app.unlocked && b.app.scope == Scope::Nothing);

    // Closing the app and opening it again within that time is no different.
    b.app.open_folder(&ours, None);
    b.write("2580");
    b.tap(VK_RETURN);
    assert!(b.app.close());
    drop(b);
    let mut b = Bench::open(&work, &ours, (1000, 700), 1.0);
    assert!(there(&b) && stays(&b));
    b.app.lock();
    b.settle();
    assert!(!seen(&b) && b.app.scope == Scope::Nothing);
    b.app.close();
    drop(b);

    // Neither starting again nor asking for the folder opens it. A photo from File Explorer does open.
    assert_ne!(Data::open(Some(join(&work, "data"))).unwrap().last_folder.as_deref(), Some(ours.as_str()));
    let mut b = Bench::open(&work, &ours, (1000, 700), 1.0);
    assert!(b.app.ask.is_some() && !seen(&b) && b.app.folder == work);
    b.shot("pin-narrow");
    b.tap(VK_ESCAPE);
    assert!(b.app.open_photo(&join(&ours, "DSCF2130.JPG")));
    b.settle();
    assert!(b.app.large.open && b.app.photos.len() == 6);
    b.click(&Act::CloseLarge);
    assert!(b.app.folder != ours && b.app.photos.iter().all(|photo| !photo.path().contains("Temples")));

    // Another PIN
    b.app.open_folder(&home, None);
    b.settle();
    b.click(&Act::Scope(Scope::Secure));
    b.write("2580");
    b.tap(VK_RETURN);
    b.click(&Act::ChangePin);
    for pin in ["2580", "13579", "13579"] { b.write(pin); b.tap(VK_RETURN); }
    assert_eq!(said(&b), "Your PIN is another one now.");
    assert_eq!(b.app.data.vault.try_pin("13579"), Ok(()));

    // And out again
    let tile = tile_of(&b, "Temples");
    from_menu(&mut b, &tile, "Take out of secure folders");
    assert!(b.app.zone(&Act::Scope(Scope::Secure)).is_none() && !b.app.data.vault.has_pin() && b.app.hearts == 1);
    b.app.open_folder(&home, None);
    b.settle();
    assert!(has_tile(&b, "Temples") && std::fs::read_dir(&ours).unwrap().count() == 8, "the files were there all the time");
    nothing_wrong(&work);
}

#[test]
fn photos_are_seen_large_and_turned() {
    let work = samples::scratch("large");
    let home = samples::trip(&work);
    let mut b = Bench::open(&work, &home, (1440, 850), 1.0);
    let photo = b.photo("DSCF2146");
    b.click(&Act::Love(photo));
    b.click(&Act::Tile(Tile::Photo(photo)));
    b.tap(VK_RETURN);
    b.shot("2-large");
    b.click(&Act::LargeHeart);
    assert!(!b.app.photos[photo].favorite, "the heart in the large view");
    b.click(&Act::LargeHeart);

    // Turning
    let place = |b: &Bench| b.app.picture_place().unwrap();
    let lying = place(&b);
    assert!((lying.w / lying.h - 1.5).abs() < 0.01, "{lying:?}");
    b.click(&Act::Turn(1));
    let upright = place(&b);
    assert!((upright.h / upright.w - 1.5).abs() < 0.01 && upright.h > lying.h, "a photo turned to the right stands, and uses the height there is: {upright:?}");
    b.shot("turned");
    b.tap(VK_R);
    assert_eq!(b.app.photos[photo].turn, 2, "R turns on");
    b.key(VK_R, SHIFT);
    b.key(VK_R, SHIFT);
    b.key(VK_R, SHIFT);
    assert_eq!(b.app.photos[photo].turn, 3, "and Shift+R back, past the start");
    let left = b.canvas.copy().unwrap();
    b.click(&Act::Turn(2 + 1));
    b.click(&Act::Turn(1));
    assert!(b.canvas.copy().unwrap().data == left.data, "there and back again looks the same");
    b.click(&Act::CloseLarge);
    b.shot("turned-tile");
    let bytes = std::fs::read(join(&home, "DSCF2146.JPG")).unwrap();
    b.click(&Act::Tick(photo));
    let other = b.photo("DSCF2144");
    b.click(&Act::Tick(other));
    b.app.focus = Focus::Sheet;
    b.tap(VK_R);
    assert_eq!((b.app.photos[photo].turn, b.app.photos[other].turn), (0, 1), "all chosen photos turn together");
    assert!(std::fs::read(join(&home, "DSCF2146.JPG")).unwrap() == bytes, "the file itself isn't touched");
    b.tap(VK_ESCAPE);

    // On to the next, by button, key and mouse
    b.app.choose(Tile::Photo(photo), true);
    b.tap(VK_RETURN);
    b.click(&Act::Next);
    assert_eq!(b.app.chosen(), Some(b.photo("DSCF2145")));
    b.tap(VK_LEFT);
    assert_eq!(b.app.chosen(), Some(photo));
    let (x, y) = lying.center();
    b.app.mouse_down(x, y, Button::Left, 1, Held::default(), None);
    for step in 1..=20 { b.app.mouse_move(x - step as f32 * 22.0, y, None); b.step(); }
    b.shot("dragged");
    b.app.mouse_up(x - 440.0, y, Button::Left);
    b.settle();
    assert_eq!(b.app.chosen(), Some(b.photo("DSCF2145")), "pushing a photo aside brings the next one");
    b.tap(VK_LEFT);

    // Closer
    b.click_with(&Act::Stage, Button::Left, 2, Held::default());
    assert!(b.app.large.is_zoomed() && place(&b).w > lying.w * 1.3, "a double click zooms in");
    b.shot("zoomed");
    let was = place(&b);
    b.app.mouse_down(x, y, Button::Left, 1, Held::default(), None);
    b.app.mouse_move(x + 60.0, y + 40.0, None);
    b.app.mouse_up(x + 60.0, y + 40.0, Button::Left);
    b.settle();
    let now = place(&b);
    assert!((now.x - was.x - 60.0).abs() < 2.0 && b.app.chosen() == Some(photo), "a zoomed photo is moved around instead: {was:?} {now:?}");
    b.click_with(&Act::Stage, Button::Left, 2, Held::default());
    assert!(!b.app.large.is_zoomed());
    b.app.wheel(x, y, 3.0, CTRL);
    b.settle();
    assert!(b.app.large.is_zoomed(), "Ctrl and the wheel zoom");
    b.tap(VK_ESCAPE);
    assert!(!b.app.large.open);

    // Turns are remembered, and go along with a renamed file.
    std::fs::rename(join(&home, "DSCF2144.JPG"), join(&home, "Harbour.JPG")).unwrap();
    b.wait("the new name", |app| app.photos.iter().any(|photo| photo.name() == "Harbour"));
    assert_eq!(b.app.photos[b.photo("Harbour")].turn, 1);
    b.app.close();
    drop(b);
    let b = Bench::open(&work, &home, (1440, 850), 1.0);
    assert_eq!(b.app.photos[b.photo("Harbour")].turn, 1, "a turned photo is still turned the next time");
    nothing_wrong(&work);
}

#[test]
fn files_are_moved_and_renamed() {
    let work = samples::scratch("files");
    let home = samples::trip(&work);
    let mut b = Bench::open(&work, &home, (1440, 850), 1.0);
    for name in ["DSCF2146", "DSCF2140"] { let photo = b.photo(name); b.app.set_favorite(&[photo], true); }
    b.app.data.favorites.set(&[&vec![crate::media::describe(&join(&home, "Temples\\DSCF2130.JPG")).unwrap()], &vec![crate::media::describe(&join(&home, "Temples\\DSCF2129.JPG")).unwrap()]], true).unwrap();
    b.app.count_hearts();
    let photo = b.photo("DSCF2146");
    b.click(&Act::Tile(Tile::Photo(photo)));

    b.tap(VK_F2);
    assert!(b.app.ask.is_some(), "renaming asks for a name");
    b.write("DSCF2145");
    b.click(&Act::AskMain);
    assert!(b.app.ask.as_ref().is_some_and(|ask| ask.wrong.is_some()), "a taken name is refused");
    b.shot("3-rename");
    b.key(VK_A, CTRL);
    b.write("Golden pavilion");
    b.tap(VK_RETURN);
    let renamed = &b.app.photos[b.photo("Golden pavilion")];
    assert!(renamed.favorite && renamed.files.len() == 2 && crate::media::is_file(&join(&home, "Golden pavilion.RAF")), "a renamed photo keeps its heart and its RAW file");
    assert_eq!(b.app.chosen(), Some(b.photo("Golden pavilion")), "and stays chosen");

    let said = |b: &Bench| match &b.app.bar { Bar::Said { text, undo } => (text.clone(), *undo), _ => (String::new(), false) };
    let shots = vec![renamed.files.iter().map(|file| file.path.clone()).collect()];
    b.app.transfer(shots, &join(&home, "Prints"), true);
    b.settle();
    assert_eq!((b.names().len(), said(&b)), (13, ("Moved 1 photo to Prints.".into(), true)));
    assert_eq!(b.app.data.favorites.count_in(&join(&home, "Prints"), &Veil::default()), 1, "a moved photo keeps its heart");
    b.click(&Act::Undo);
    b.wait("the way back", |app| app.visible().count() == 14);
    assert!(b.app.photos[b.photo("Golden pavilion")].favorite, "undo brings it back with its heart");

    let photo = b.photo("DSCF2140");
    b.settle();
    b.app.choose(Tile::Photo(photo), true);
    b.tap(VK_DELETE);
    b.shot("4-delete");
    b.click(&Act::AskSide);
    assert!(b.app.ask.is_none() && crate::media::exists(&join(&home, "DSCF2140.JPG")), "cancel deletes nothing");
    b.tap(VK_DELETE);
    b.click(&Act::AskMain);
    b.settle();
    assert!(b.names().len() == 13 && !crate::media::exists(&join(&home, "DSCF2140.JPG")) && !crate::media::exists(&join(&home, "DSCF2140.RAF")), "a photo goes together with its RAW file");

    // Folders
    let temples = join(&home, "Temples");
    b.app.toggle_pin(&temples);
    b.app.toggle_pin(&home);
    b.settle();
    b.app.receive(vec![temples.clone()], &join(&home, "Prints"), true);
    b.settle();
    assert_eq!(b.app.data.favorites.count_in(&join(&home, "Prints\\Temples"), &Veil::default()), 2, "a moved folder keeps the hearts in it");
    assert_eq!(b.app.data.pins, [join(&home, "Prints\\Temples"), home.clone()], "and its pin");
    b.click(&Act::Undo);
    b.wait("the folder", |app| app.folders.iter().any(|folder| folder.entry.name == "Temples" && folder.hearts == 2));
    assert_eq!(b.app.data.pins, [temples.clone(), home.clone()]);
    b.app.receive(vec![join(&home, "DSCF2145.JPG")], &join(&home, "Empty"), false);
    b.wait("the copy", |app| app.folders.iter().any(|folder| folder.entry.name == "Empty" && folder.contents().as_deref() == Some("1 photo")));
    assert!(crate::media::is_file(&join(&home, "DSCF2145.JPG")), "copying leaves the original, and the folder's tile shows the new photo");
    b.settle();
    b.key(VK_N, Held { ctrl: true, shift: true, alt: false });
    b.write("Best of");
    b.tap(VK_RETURN);
    b.settle();
    assert!(matches!(b.app.current, Some(Tile::Folder(i)) if b.app.folders[i].entry.name == "Best of"), "a new folder is chosen right away");
    b.wait("the new folder in the side bar", |app| app.tree.nodes.iter().any(|node| node.name == "Best of"));

    // Dropping
    let photo = b.photo("DSCF2143");
    b.app.choose(Tile::Photo(photo), true);
    b.settle();
    let files = b.app.load_of(photo);
    assert_eq!(files.len(), 2, "both files of a shot are dragged");
    b.app.scrolls[0].jump(0.0);
    b.app.dirty = true;
    b.settle();
    let best = b.app.folders.iter().position(|folder| folder.entry.name == "Best of").unwrap();
    let (x, y) = b.place(&Act::Tile(Tile::Folder(best))).center();
    let drop = |b: &mut Bench, x, y, ctrl, files: &[String]| crate::window::drop_at(&mut b.app, x, y, files, ctrl, false, true);
    assert_eq!(drop(&mut b, x, y, false, &files), (Effect::Move, Goal::Folder(join(&home, "Best of"))));
    b.shot("dropping");
    assert_eq!(drop(&mut b, x, y, true, &files).0, Effect::Copy);
    let (sx, sy) = b.place(&Act::Sheet).center();
    assert_eq!(drop(&mut b, sx, sy, false, &files).0, Effect::None, "nothing happens where it already is");
    assert_eq!(b.app.target, None);
    let (effect, target) = drop(&mut b, x, y, false, &files);
    b.app.take_drop(files, target, effect);
    b.app.target = None;
    b.settle();
    assert!(crate::media::is_file(&join(&home, "Best of\\DSCF2143.RAF")) && b.names().len() == 12);

    // Changes made by other programs
    for kind in ["JPG", "RAF"] { std::fs::rename(join(&home, &format!("Golden pavilion.{kind}")), join(&home, &format!("outside.{}", kind.to_lowercase()))).unwrap(); }
    b.wait("the new name", |app| app.photos.iter().any(|photo| photo.name() == "outside" && photo.favorite));
    std::fs::remove_dir_all(&home).unwrap();
    b.wait("the missing folder", |app| app.trouble.is_some() || app.folder != home);
    b.shot("gone");
}

#[test]
fn photos_are_gathered_in_albums() {
    let work = samples::scratch("albums");
    let home = samples::trip(&work);
    let files = |folder: &str| { let mut all: Vec<String> = crate::media::files(folder).unwrap().into_iter().map(|file| file.path).collect(); all.sort(); all };
    let on_disk = |home: &str| [home.to_owned(), join(home, "Temples"), join(home, "Empty")].map(|folder| files(&folder));
    let before = on_disk(&home);
    let mut b = Bench::open(&work, &home, (1440, 850), 1.0);
    for name in ["DSCF2146", "DSCF2140"] { let photo = b.photo(name); b.app.set_favorite(&[photo], true); }
    b.app.data.favorites.set(&[&vec![crate::media::describe(&join(&home, "Temples\\DSCF2130.JPG")).unwrap()]], true).unwrap();
    b.app.count_hearts();
    let said = |b: &Bench| match &b.app.bar { Bar::Said { text, undo } => (text.clone(), *undo), _ => (String::new(), false) };
    let pick = |b: &mut Bench, label: &str| { let at = b.app.menu.as_ref().expect("a menu").items.iter().position(|item| item.label == label).unwrap_or_else(|| panic!("no {label}")); b.click(&Act::Menu(at)); };
    let new_name = |b: &mut Bench, name: &str| { b.write(name); b.tap(VK_RETURN); };

    // A new one, of favorites
    b.click(&Act::Scope(Scope::Favorites));
    b.key(VK_A, CTRL);
    b.shot("album-foot");
    b.click(&Act::AddToAlbum);
    b.shot("album-menu-first");
    pick(&mut b, "New album");
    b.shot("album-ask");
    new_name(&mut b, "  ");
    assert_eq!(b.app.ask.as_ref().and_then(|ask| ask.wrong.as_deref()), Some("Type a name first."));
    b.app.type_in(&Act::AskField, "Kyoto");
    b.tap(VK_RETURN);
    assert_eq!(said(&b), ("Added 3 photos to Kyoto.".into(), true));
    let kyoto = b.app.data.albums[0].id;
    let count = |b: &Bench| b.app.data.album(kyoto).unwrap().photos.count(&Veil::default());
    assert!(count(&b) == 3 && b.app.ticked().is_empty() && b.app.scope == Scope::Favorites);
    b.click(&Act::Scope(Scope::Album(kyoto)));
    let mut names = b.names();
    names.sort();
    assert_eq!((b.app.title().as_str(), names.as_slice()), ("Kyoto", ["DSCF2130", "DSCF2140", "DSCF2146"].map(str::to_owned).as_slice()));
    assert!(b.app.detail.starts_with("3 photos, ") && b.app.detail.ends_with("3 favorites") && !b.app.can_go_up(), "{}", b.app.detail);
    b.shot("album");

    // One more, from its folder
    b.click(&Act::Back);
    b.click(&Act::Scope(Scope::Folder));
    let photo = b.photo("DSCF2139");
    b.app.choose(Tile::Photo(photo), true);
    b.settle();
    b.click_with(&Act::Tile(Tile::Photo(photo)), Button::Right, 1, Held::default());
    b.shot("album-menu-photo");
    pick(&mut b, "Add to album");
    b.shot("album-menu-second");
    pick(&mut b, "Kyoto");
    assert_eq!((said(&b).0.as_str(), count(&b)), ("Added DSCF2139 to Kyoto.", 4));
    b.tap(VK_A);
    let menu = b.app.menu.as_ref().unwrap();
    assert!(menu.chosen == Some(0) && menu.items.iter().any(|item| item.label == "Kyoto" && !item.enabled && item.keys == "Already in it"), "what is in it already can't be added again");
    b.tap(VK_ESCAPE);
    b.key(VK_Z, CTRL);
    assert_eq!(count(&b), 3, "undo takes it out again");

    // Dropping: Windows hands over paths, and a RAW file alone brings its JPEG along.
    let drop = |b: &mut Bench, act: &Act, files: &[String]| { let (x, y) = b.place(act).center(); crate::window::drop_at(&mut b.app, x, y, files, false, false, true) };
    let row = Act::Scope(Scope::Album(kyoto));
    let here = b.photo("DSCF2143");
    let carried = b.app.load_of(here);
    assert_eq!(drop(&mut b, &row, &carried), (Effect::Copy, Goal::Album(kyoto)));
    assert_eq!(b.app.target, Some(row.clone()));
    b.shot("album-drop");
    b.app.take_drop(carried.clone(), Goal::Album(kyoto), Effect::Copy);
    b.settle();
    assert_eq!((count(&b), drop(&mut b, &row, &carried).0), (4, Effect::None), "and what is in there needs nothing");
    b.app.target = None;
    let far = join(&home, "Temples\\DSCF2129.JPG");
    b.app.take_drop(vec![far.clone(), join(&home, "none.txt")], Goal::Album(kyoto), Effect::Copy);
    b.wait("what was dropped from another folder", |app| app.data.album(kyoto).unwrap().photos.has(&far));
    b.app.take_drop(vec![join(&home, "Temples")], Goal::Album(kyoto), Effect::Copy);
    b.wait("a whole folder", |app| app.data.album(kyoto).unwrap().photos.count(&Veil::default()) == 9);
    assert_eq!(said(&b).0, "Added 4 photos to Kyoto. 2 were in it already.");
    b.click(&Act::Undo);
    assert_eq!(count(&b), 5);

    // Sharing: everything at once, without RAW files
    b.click(&row);
    b.click(&Act::SelectAll);
    b.shot("album-selected");
    let photo = b.photo("DSCF2146");
    let load = b.app.load_of(photo);
    assert!(load.len() == 5 && load.iter().all(|path| path.ends_with(".JPG")), "{load:?}");
    let (x, y) = b.place(&Act::Tile(Tile::Photo(photo))).center();
    b.app.mouse_down(x, y, Button::Left, 1, Held::default(), None);
    b.app.mouse_move(x + 30.0, y, None);
    assert_eq!(b.app.after.pop(), Some(crate::app::AfterEvent::Drag { paths: load.clone(), may_move: false }), "and whoever takes them can't move them away");
    b.app.mouse_up(x + 30.0, y, Button::Left);
    assert_eq!(drop(&mut b, &Act::Sheet, &load).0, Effect::None);
    b.app.clear_selection();

    // Out of it again
    b.app.choose(Tile::Photo(photo), true);
    b.tap(VK_DELETE);
    assert!(b.app.ask.is_none() && count(&b) == 4 && b.app.data.favorites.count(&Veil::default()) == 3, "the Delete key only takes it out of the album");
    assert_eq!(said(&b), ("Removed DSCF2146 from Kyoto. The file stays where it is.".into(), true));
    b.click(&Act::Undo);
    b.wait("what was taken out", |app| app.photos.len() == 5);
    let photo = b.photo("DSCF2146");
    b.app.choose(Tile::Photo(photo), true);
    b.tap(VK_RETURN);
    b.tap(VK_DELETE);
    b.wait("the next photo", |app| app.photos.len() == 4);
    b.settle();
    assert!(b.app.large.open && b.app.chosen() == Some(b.photo("DSCF2143")), "in the large view, the next one follows");
    b.shot("album-large");
    b.tap(VK_ESCAPE);
    b.key(VK_Z, CTRL);
    b.wait("what was taken out", |app| app.photos.len() == 5);
    b.settle();
    assert_eq!(on_disk(&home), before, "nothing happened on the disk");

    // It goes along with files that are renamed, moved, or changed by others
    let photo = b.photo("DSCF2146");
    b.app.choose(Tile::Photo(photo), true);
    b.tap(VK_F2);
    new_name(&mut b, "Pavilion");
    assert!(b.names().contains(&"Pavilion".into()) && b.app.missing == 0);
    b.app.receive(["JPG", "RAF"].map(|kind| join(&home, &format!("DSCF2140.{kind}"))).to_vec(), &join(&home, "Empty"), true);
    b.wait("the moved photo", |app| app.photos.iter().any(|photo| photo.path().ends_with("Empty\\DSCF2140.JPG")));
    b.settle();
    assert!(b.names().len() == 5 && b.app.missing == 0 && b.app.data.album(kyoto).unwrap().photos.has(&join(&home, "Empty\\DSCF2140.JPG")));
    std::fs::remove_file(&far).unwrap();
    b.click(&Act::Reload);
    assert_eq!(b.app.missing, 1);
    b.shot("album-missing");
    b.click(&Act::Forget);
    assert!(b.app.missing == 0 && count(&b) == 4);

    // Names
    b.click(&Act::NewAlbum);
    new_name(&mut b, "kyoto");
    assert!(b.app.ask.as_ref().is_some_and(|ask| ask.wrong.is_some()), "two albums can't have the same name");
    b.app.type_in(&Act::AskField, "Instagram, ışık");
    b.tap(VK_RETURN);
    let other = b.app.data.albums[0].id;
    assert!(b.app.data.albums.len() == 2 && other != kyoto && b.app.scope == Scope::Album(kyoto), "the newest is on top");
    b.click(&Act::Scope(Scope::Album(other)));
    b.shot("album-empty");
    b.click_with(&row, Button::Right, 1, Held::default());
    b.shot("album-menu-row");
    pick(&mut b, "Rename");
    new_name(&mut b, "Japan");
    assert_eq!(b.app.data.album(kyoto).unwrap().name, "Japan");
    assert!(b.app.close());
    std::mem::drop(b);

    // The next time, in a small window
    let mut b = Bench::open(&work, &home, (860, 560), 1.0);
    assert_eq!(b.app.data.albums.iter().map(|album| (album.name.as_str(), album.photos.count(&Veil::default()))).collect::<Vec<_>>(), [("Instagram, ışık", 0), ("Japan", 4)]);
    b.click(&Act::Albums);
    b.shot("album-narrow-menu");
    pick(&mut b, "Japan");
    assert_eq!(b.app.title(), "Japan");
    b.key(VK_A, CTRL);
    b.shot("album-narrow");
    let whole = |b: &Bench| b.app.zones.iter().filter(|zone| matches!(zone.act, Act::Favorite | Act::AddToAlbum | Act::TakeOut | Act::Delete | Act::MoveTo | Act::CopyTo | Act::Clear)).all(|zone| zone.rect.x >= 64.0 + 20.0);
    assert!(whole(&b));
    b.click(&Act::Scope(Scope::Folder));
    let all = b.app.folder_tiles..b.app.tiles.len();
    b.app.select(all, true);
    b.settle();
    b.shot("album-narrow-foot");
    assert!(whole(&b));

    // More albums than fit into a menu
    for at in 0..30 { b.app.data.add_album(&format!("Album {at}")).unwrap(); }
    b.click(&Act::Albums);
    b.shot("album-many");
    let most = b.app.menu.as_ref().unwrap().most;
    assert!(most > 100.0);
    b.tap(VK_UP);
    let menu = b.app.menu.as_ref().unwrap();
    assert!(menu.chosen == Some(menu.items.len() - 1) && menu.from == most, "the keyboard brings the last one into view");
    b.shot("album-many-last");
    b.tap(VK_RETURN);
    assert_eq!(b.app.title(), "Japan");

    // Gone
    b.app.command(crate::input::Command::DeleteAlbum(kyoto), true);
    b.settle();
    b.shot("album-delete");
    b.tap(VK_RETURN);
    assert!(b.app.data.album(kyoto).is_none() && b.app.scope == Scope::Folder && b.app.photos.len() > 4, "deleting an album leads back to the folder");
    while b.app.can_go_back() { b.click(&Act::Back); assert_ne!(b.app.scope, Scope::Album(kyoto)); }
    assert!(crate::media::is_file(&join(&home, "Pavilion.JPG")) && crate::media::is_file(&join(&home, "Pavilion.RAF")) && Data::open(Some(join(&work, "data"))).unwrap().album(kyoto).is_none());
    nothing_wrong(&work);
}

#[test]
fn a_video_is_played() {
    let work = samples::scratch("film");
    let home = join(&work, "Videos");
    std::fs::create_dir_all(&home).unwrap();
    samples::video(&home, "a.mp4", None);
    let data = std::fs::read(join(&home, "a.mp4")).unwrap();
    samples::lay_on_its_side(&samples::put(&home, "b.mp4", Some(&data), None));
    samples::put(&home, "c.mp4", Some(b"not a video"), None);
    let mut b = Bench::open(&work, &home, (1440, 850), 1.0);
    b.click(&Act::Sort(Sort::Name));
    assert_eq!(b.names(), ["a", "b", "c"]);
    let photo = b.photo("a");
    b.app.data.volume = 0.8;
    b.app.data.muted = false;
    // Nobody wants to hear the checks.
    b.app.data.muted = true;
    b.app.choose(Tile::Photo(photo), true);
    b.tap(VK_RETURN);
    b.shot("film-still");
    let film = |app: &App| app.large.film.as_ref().map(|film| (film.playing, film.position(), film.picture.is_some())).unwrap_or_default();
    b.point(&Act::Play);
    let (x, y) = b.place(&Act::Play).center();
    b.app.mouse_down(x, y, Button::Left, 1, Held::default(), None);
    b.app.mouse_up(x, y, Button::Left);
    b.wait("the video", |app| film(app).2 && film(app).1 > 0.2);
    b.tap(VK_SPACE);
    assert!(!film(&b.app).0, "the space bar stops it");
    b.shot("film-1");

    // Sound
    let sound = |b: &Bench| b.app.large.film.as_ref().unwrap().heard();
    assert_eq!(sound(&b), (0.8, true));
    let bar = b.place(&Act::Volume);
    let press = |b: &mut Bench, x: f32| { b.app.mouse_move(x, bar.center().1, None); b.app.mouse_down(x, bar.center().1, Button::Left, 1, Held::default(), None); b.app.mouse_up(x, bar.center().1, Button::Left); b.settle(); };
    b.app.mouse_move(x, y, None);
    b.settle();
    // Very quiet, and only for a moment: the video stands still.
    press(&mut b, bar.x + bar.w * 0.25);
    let (volume, muted) = sound(&b);
    assert!((volume - 0.25).abs() < 0.08 && !muted, "the slider sets how loud it is, and ends the silence: {volume}");
    b.tap(VK_DOWN);
    assert!((sound(&b).0 - volume + 0.05).abs() < 0.011, "the arrow down makes it quieter");
    b.tap(VK_UP);
    b.tap(VK_M);
    assert!(sound(&b).1, "M switches the sound off");
    b.click(&Act::Mute);
    assert!(!sound(&b).1);
    b.click(&Act::Mute);
    let known = Data::open(Some(join(&work, "data"))).unwrap();
    assert!(known.muted && (known.volume - sound(&b).0).abs() < 0.011, "the next video is as loud: {}", known.volume);

    // Turning
    let place = b.app.picture_place().unwrap();
    assert!((place.w / place.h - 16.0 / 9.0).abs() < 0.02, "{place:?}");
    b.tap(VK_R);
    let upright = b.app.picture_place().unwrap();
    assert!((upright.h / upright.w - 16.0 / 9.0).abs() < 0.02, "a video is turned, too: {upright:?}");
    b.shot("film-turned");

    // To the end, and from the start again
    let seek = b.place(&Act::Seek);
    let (sx, sy) = (seek.x + seek.w * 0.9, seek.center().1);
    b.app.mouse_move(sx, sy, None);
    b.app.mouse_down(sx, sy, Button::Left, 1, Held::default(), None);
    b.app.mouse_up(sx, sy, Button::Left);
    b.wait("the place near the end", |app| film(app).1 > 1.6);
    b.tap(VK_SPACE);
    b.wait("the end", |app| !film(app).0);
    b.settle();
    // Without waiting for the rest, because on a busy PC a video this short is over by then.
    b.app.key(VK_SPACE, Held::default());
    b.wait("the start", |app| film(app).0 && film(app).1 < 1.5);
    b.app.play_or_pause();

    // One that lies on its side, as phones write them
    b.tap(VK_RIGHT);
    assert!(b.app.large.film.is_none(), "going on ends the video");
    let still = b.app.picture_place().unwrap();
    b.shot("film-side-still");
    b.tap(VK_SPACE);
    b.wait("the second video", |app| film(app).2 && film(app).1 > 0.2);
    b.app.play_or_pause();
    b.settle();
    b.shot("film-side");
    let shown = b.app.picture_place().unwrap();
    assert!(still.h > still.w && (shown.w - still.w).abs() < 3.0 && (shown.h - still.h).abs() < 3.0, "it stands upright, still and playing: {still:?} {shown:?}");

    b.tap(VK_RIGHT);
    b.tap(VK_SPACE);
    b.wait("the message", |app| app.large.broken);
    b.settle();
    b.shot("film-broken");
    b.tap(VK_ESCAPE);
    assert!(b.app.large.film.is_none() && !b.app.large.open, "closing the large view ends the video");
}

/// Looks at a folder of one's own, given in GALLERY_LOOK.
#[test]
#[ignore = "needs a folder, given in GALLERY_LOOK"]
fn look() {
    let folder = std::env::var("GALLERY_LOOK").expect("GALLERY_LOOK");
    let work = samples::scratch("look");
    let mut bench = Bench::open(&work, &folder, (1440, 850), 1.0);
    bench.shot("sheet");
    let first = bench.app.visible().next();
    if let Some(i) = first {
        bench.click(&Act::Tile(Tile::Photo(i)));
        bench.click(&Act::Love(i));
        bench.click(&Act::Tick(i));
        bench.shot("chosen");
        bench.tap(VK_RETURN);
        bench.shot("large");
    }
}

/// Draws the pictures for the README into the folder in GALLERY_DOCS. They show their paths, so the photos go where GALLERY_SCRATCH says.
#[test]
#[ignore = "needs a folder for the pictures, given in GALLERY_DOCS"]
fn pictures_for_the_readme() {
    let docs = std::env::var("GALLERY_DOCS").expect("GALLERY_DOCS");
    // Drawn over the ones from last time, if there are any.
    let work = join(&std::env::var("GALLERY_SCRATCH").expect("GALLERY_SCRATCH"), "Japan");
    let home = samples::trip(&work);
    std::fs::remove_dir(join(&home, "Empty")).unwrap();
    let clip = samples::video(&home, "Morning walk.mp4", crate::time::read("2026-12-24T09:12:00Z"));
    let portraits = join(&work, "Portraits");
    samples::put(&portraits, "one.jpg", Some(&samples::picture(5, 900, 600)), None);
    let data = std::env::temp_dir().join("gallery-plus-readme").to_string_lossy().into_owned();
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    {
        let mut data = Data::open(Some(join(&data, "data"))).unwrap();
        for folder in [&home, &portraits] { data.pin(folder, true); }
        for name in ["Prints for Mum", "For Instagram"] { data.add_album(name).unwrap(); }
    }
    let mut b = Bench::open(&data, &home, (1440, 860), 1.25);
    // Nobody needs to know which other drives this PC has, or how full it is.
    let save = |b: &mut Bench, name: &str| { b.app.tree.nodes.retain(|node| node.icon != kit::Icon::Drive || node.path.starts_with('C')); b.app.space = Some(("C:".into(), Some(Some((412 << 30, 1000 << 30))))); b.app.dirty = true; b.step(); std::fs::write(join(&docs, name), b.canvas.copy().unwrap().png().unwrap()).unwrap(); };
    for name in ["DSCF2146", "DSCF2144", "DSCF2140", "DSCF2137"] { let photo = b.photo(name); b.app.set_favorite(&[photo], true); }
    let temples = b.app.folders.iter().position(|folder| folder.entry.name == "Temples").unwrap();
    b.click_with(&Act::Tile(Tile::Folder(temples)), Button::Left, 2, Held::default());
    for i in [1, 3] { b.app.set_favorite(&[i], true); }
    b.click(&Act::Up);
    for (at, names) in [(1, ["DSCF2145", "DSCF2141"].as_slice()), (0, &["DSCF2146", "DSCF2144", "DSCF2143", "DSCF2140", "DSCF2137", "DSCF2136"])] {
        let shots = b.app.shots(&names.iter().map(|name| b.photo(name)).collect::<Vec<_>>());
        b.app.put_into(b.app.data.albums[at].id, shots);
    }
    b.app.hide_message();
    let photo = b.photo("DSCF2142");
    b.app.choose(Tile::Photo(photo), true);
    b.key(VK_R, SHIFT);
    let photo = b.photo("DSCF2146");
    b.app.choose(Tile::Photo(photo), true);
    b.app.mouse_leave();
    b.settle();
    save(&mut b, "folder.png");
    b.app.open_scope(crate::app::Scope::Favorites);
    b.settle();
    save(&mut b, "favorites.png");
    b.app.open_scope(crate::app::Scope::Album(b.app.data.albums[0].id));
    b.settle();
    b.click(&Act::SelectAll);
    b.app.mouse_leave();
    b.settle();
    save(&mut b, "album.png");
    b.app.open_folder(&home, None);
    b.settle();
    let photo = b.photo("DSCF2143");
    b.click(&Act::Tile(Tile::Photo(photo)));
    b.tap(VK_RETURN);
    b.app.mouse_leave();
    b.settle();
    save(&mut b, "large.png");
    b.tap(VK_ESCAPE);
    let photo = b.app.photos.iter().position(|photo| photo.files[0].path == clip).unwrap();
    b.app.choose(Tile::Photo(photo), true);
    b.tap(VK_RETURN);
    b.tap(VK_SPACE);
    b.wait("the video", |app| app.large.film.as_ref().is_some_and(|film| film.picture.is_some() && film.position() > 0.5));
    b.tap(VK_SPACE);
    b.app.data.volume = 0.7;
    b.app.data.muted = false;
    let (x, y) = b.place(&Act::Volume).center();
    b.app.mouse_move(x, y, None);
    save(&mut b, "video.png");
}
