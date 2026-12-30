//! Choices, pinned folders and albums, kept in small files on this PC.

use crate::marks::Marks;
use crate::media::{is_inside, is_same, join, key};
use crate::people::People;
use crate::time;
use crate::vault::Vault;
use crate::veil::Veil;
use kit::json::Json;
use kit::windows::Win32::UI::Shell::FOLDERID_LocalAppData;
use std::io::{self, Write};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort { Newest, Oldest, Name, Size }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TileSize { Small, Medium, Large }

impl Sort {
    pub const ALL: [Sort; 4] = [Sort::Newest, Sort::Oldest, Sort::Name, Sort::Size];
    pub fn name(self) -> &'static str { match self { Sort::Newest => "Newest", Sort::Oldest => "Oldest", Sort::Name => "Name", Sort::Size => "Size" } }
}

impl TileSize {
    pub const ALL: [TileSize; 3] = [TileSize::Small, TileSize::Medium, TileSize::Large];
    pub fn name(self) -> &'static str { match self { TileSize::Small => "Small", TileSize::Medium => "Medium", TileSize::Large => "Large" } }
    /// How wide pictures are. Their height is two thirds of that, the shape of most photos.
    pub fn width(self) -> f32 { match self { TileSize::Small => 132.0, TileSize::Medium => 186.0, TileSize::Large => 288.0 } }
}

/// A file or folder that got another path: from where, and to where.
pub type Move = (String, String);

/// The path something inside of what moved has now. None if it wasn't touched.
pub fn followed(path: &str, (from, to): &Move) -> Option<String> {
    if is_same(path, from) { Some(to.clone()) }
    else if is_inside(path, from) { Some(format!("{}{}", to.trim_end_matches('\\'), &path[from.trim_end_matches('\\').len()..])) }
    else { None }
}

/// The old file stays whole until the new one is completely written.
pub fn save(path: &str, value: &Json) -> io::Result<()> {
    let fresh = format!("{path}.new");
    std::fs::write(&fresh, value.write())?;
    std::fs::rename(fresh, path)
}

const ORDER: &str = "order.json";

/// Photos the user gathered under a name. They stay in their folders, the album only knows which ones they are.
#[derive(Clone)]
pub struct Album { pub id: u64, pub name: String, pub photos: Arc<Marks> }

/// How wide the side bar and the details usually are. The user can make them wider or narrower, but only so far.
pub const SIDE: f32 = 248.0;
pub const DETAILS: f32 = 320.0;
pub fn within(wide: f32, usual: f32) -> f32 { wide.round().clamp((usual * 0.7).ceil(), usual * 1.25) }

pub struct Data {
    pub folder: String, pub last_folder: Option<String>, pub sort: Sort, pub tile: TileSize,
    /// Whether folders are kept above the photos. Otherwise they are among them, by the day they were created.
    pub folders_on_top: bool,
    pub pins: Vec<String>, pub favorites: Arc<Marks>, pub turns: Arc<Marks>,
    /// In the order the user gave them, below any new ones.
    pub albums: Vec<Album>,
    /// Folders the user doesn't want to see, those that only the PIN opens, and both together the way everybody asks about them.
    hidden: Vec<String>, pub vault: Vault, pub veil: Arc<Veil>,
    pub people: Arc<People>,
    /// Whether the pinned folders are in sight.
    pub pins_open: bool,
    pub side: f32, pub details: f32,
    /// How loud videos are, from 0 to 1.
    pub volume: f32, pub muted: bool,
}

impl Data {
    pub fn open(folder: Option<String>) -> io::Result<Data> {
        let folder = match folder {
            Some(folder) => folder,
            None => join(&kit::system::known_folder(&FOLDERID_LocalAppData).ok_or(io::ErrorKind::NotFound)?.to_string_lossy(), "GalleryPlus"),
        };
        std::fs::create_dir_all(&folder)?;
        let settings = load(&join(&folder, "settings.json")).unwrap_or(Json::Null);
        let named = |name: &str| settings.get(name).text().unwrap_or("").to_owned();
        let wide = |name: &str, usual: f32| settings.get(name).whole().map_or(usual, |wide| within(wide as f32, usual));
        let mut data = Data {
            last_folder: settings.get("LastFolder").text().map(str::to_owned),
            sort: Sort::ALL.into_iter().find(|sort| sort.name() == named("Sort")).unwrap_or(Sort::Newest),
            tile: TileSize::ALL.into_iter().find(|size| size.name() == named("TileSize")).unwrap_or(TileSize::Medium),
            folders_on_top: !matches!(settings.get("FoldersOnTop"), Json::Bool(false)),
            pins: folders(&folder, PINS).unwrap_or_default(), pins_open: !matches!(settings.get("PinnedOpen"), Json::Bool(false)),
            hidden: folders(&folder, HIDDEN).unwrap_or_default(), vault: Vault::open(&folder), veil: Arc::default(),
            people: Arc::new(People::open(&folder)),
            favorites: Arc::new(Marks::open(join(&folder, "favorites.json"))),
            turns: Arc::new(Marks::open(join(&folder, "turns.json"))),
            volume: (settings.get("Volume").whole().unwrap_or(100) as f32 / 100.0).clamp(0.0, 1.0),
            muted: matches!(settings.get("Muted"), Json::Bool(true)),
            side: wide("SideWidth", SIDE), details: wide("DetailsWidth", DETAILS),
            albums: Vec::new(),
            folder,
        };
        data.read_albums();
        data.weave();
        Ok(data)
    }

    /// Notes anew which folders are out of sight.
    fn weave(&mut self) {
        let keys = |folders: &[String]| folders.iter().map(|folder| key(folder)).collect();
        self.veil = Arc::new(Veil { hidden: keys(&self.hidden), secure: keys(&self.vault.folders) });
    }

    /// Takes a folder out of sight, or lets it be seen again.
    pub fn hide(&mut self, folder: &str, hidden: bool) -> io::Result<()> {
        self.hidden = change_folders(&self.folder, HIDDEN, &self.hidden, |folders| {
            folders.retain(|known| !is_same(known, folder));
            if hidden { folders.push(folder.to_owned()); }
        })?;
        self.weave();
        Ok(())
    }

    /// Puts a folder behind the PIN, or takes it out again.
    pub fn secure(&mut self, folder: &str, secure: bool) -> io::Result<()> {
        if secure { self.vault.put(folder)?; } else { self.vault.take(folder)?; }
        self.weave();
        if secure { self.people.forget(&self.veil.only_secure()); }
        Ok(())
    }

    /// Finds out which albums there are now. Another window may have made or changed some.
    pub fn read_albums(&mut self) {
        let folder = join(&self.folder, "albums");
        let mut ids: Vec<u64> = std::fs::read_dir(&folder).into_iter().flatten().flatten().filter_map(|file| file.file_name().to_str()?.strip_suffix(".json")?.parse().ok()).collect();
        let order: Vec<u64> = load(&join(&folder, ORDER)).and_then(|order| Some(order.list()?.iter().filter_map(|id| id.text()?.parse().ok()).collect())).unwrap_or_default();
        // New ones have no place yet, so they come first, and the newest of them on top.
        ids.sort_by_key(|id| (order.iter().position(|one| one == id).map_or(0, |at| at + 1), std::cmp::Reverse(*id)));
        self.albums = ids.into_iter().map(|id| {
            let photos = match self.album(id) { Some(known) => { known.photos.look_again(); known.photos.clone() } None => Arc::new(Marks::open(join(&folder, &format!("{id}.json")))) };
            Album { id, name: photos.name().unwrap_or("Album".into()), photos }
        }).collect();
    }

    /// Remembers the order the albums have now. It is a file of its own, so that settings of another window don't undo it.
    pub fn keep_album_order(&self) {
        let order = Json::List(self.albums.iter().map(|album| Json::Text(album.id.to_string())).collect());
        if let Err(error) = save(&join(&self.folder, &format!("albums\\{ORDER}")), &order) { self.log(&format!("Saving the order of the albums failed: {error}")); }
    }

    pub fn album(&self, id: u64) -> Option<&Album> { self.albums.iter().find(|album| album.id == id) }

    /// Makes an empty album. Its number says when that was.
    pub fn add_album(&mut self, name: &str) -> io::Result<u64> {
        let folder = join(&self.folder, "albums");
        std::fs::create_dir_all(&folder)?;
        let mut id = time::now() as u64;
        while crate::media::exists(&join(&folder, &format!("{id}.json"))) { id += 1; }
        Marks::begin(join(&folder, &format!("{id}.json")), name)?;
        self.read_albums();
        Ok(id)
    }

    /// Everything that remembers photos by their paths.
    fn marks(&self) -> impl Iterator<Item = &Arc<Marks>> { [&self.favorites, &self.turns].into_iter().chain(self.albums.iter().map(|album| &album.photos)) }
    pub fn all_marks(&self) -> Vec<Arc<Marks>> { self.marks().cloned().collect() }

    pub fn save_settings(&self) {
        let value = Json::Object(vec![
            ("LastFolder".into(), self.last_folder.clone().map_or(Json::Null, Json::Text)),
            ("Sort".into(), Json::Text(self.sort.name().into())),
            ("TileSize".into(), Json::Text(self.tile.name().into())),
            ("FoldersOnTop".into(), Json::Bool(self.folders_on_top)),
            ("Volume".into(), Json::Whole((self.volume * 100.0).round() as i64)),
            ("Muted".into(), Json::Bool(self.muted)),
            ("SideWidth".into(), Json::Whole(self.side as i64)),
            ("DetailsWidth".into(), Json::Whole(self.details as i64)),
            ("PinnedOpen".into(), Json::Bool(self.pins_open)),
        ]);
        if let Err(error) = save(&join(&self.folder, "settings.json"), &value) { self.log(&format!("Saving the settings failed: {error}")); }
    }

    pub fn is_pinned(&self, folder: &str) -> bool { self.pins.iter().any(|pin| is_same(pin, folder)) }

    pub fn pin(&mut self, folder: &str, pinned: bool) {
        self.change_pins(|pins| {
            pins.retain(|pin| !is_same(pin, folder));
            if pinned { pins.push(folder.to_owned()); }
        });
    }

    /// Hearts, turns, albums, people, pins and what is out of sight go along when files or folders get another path.
    pub fn moved(&mut self, moves: &[Move]) {
        for marks in self.marks() { self.report(marks.moved(moves)); }
        self.people.moved(moves);
        let secure = self.vault.moved(moves);
        self.report(secure.map(|_| ()));
        if self.hidden.iter().any(|folder| moves.iter().any(|one| followed(folder, one).is_some())) {
            match change_folders(&self.folder, HIDDEN, &self.hidden, |folders| for one in moves { for folder in folders.iter_mut() { if let Some(now) = followed(folder, one) { *folder = now; } } }) { Ok(now) => self.hidden = now, Err(error) => self.report(Err(error)) }
        }
        self.weave();
        if !self.pins.iter().any(|pin| moves.iter().any(|one| followed(pin, one).is_some())) { return; }
        self.change_pins(|pins| for one in moves { for pin in pins.iter_mut() { if let Some(now) = followed(pin, one) { *pin = now; } } });
    }

    pub fn removed(&mut self, paths: &[String]) {
        for marks in self.marks() { self.report(marks.removed(paths)); }
        self.people.removed(paths);
        let secure = self.vault.removed(paths);
        self.report(secure.map(|_| ()));
        let gone = |pin: &String| paths.iter().any(|path| is_same(pin, path) || is_inside(pin, path));
        if self.hidden.iter().any(gone) {
            match change_folders(&self.folder, HIDDEN, &self.hidden, |folders| folders.retain(|folder| !gone(folder))) { Ok(now) => self.hidden = now, Err(error) => self.report(Err(error)) }
        }
        self.weave();
        if self.pins.iter().any(gone) { self.change_pins(|pins| pins.retain(|pin| !gone(pin))); }
    }

    fn change_pins(&mut self, change: impl FnOnce(&mut Vec<String>)) {
        match change_folders(&self.folder, PINS, &self.pins, change) { Ok(now) => self.pins = now, Err(error) => self.log(&format!("Saving the pinned folders failed: {error}")) }
    }

    fn report(&self, result: io::Result<()>) { if let Err(error) = result { self.log(&format!("Saving what belongs to photos or folders failed: {error}")); } }

    pub fn log(&self, message: &str) { log(&self.folder, message); }
}

/// Logging must not stop the app, so nothing is said if it doesn't work.
pub fn log(folder: &str, message: &str) {
    let at = time::local(time::now());
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(join(folder, "log.txt")) {
        let _ = writeln!(file, "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {message}\r", at.year, at.month, at.day, at.hour, at.minute, at.second);
    }
}

pub fn load(path: &str) -> Option<Json> { Json::read(&std::fs::read_to_string(path).ok()?) }

/// Small files that are only a list of folders.
const PINS: &str = "pins.json";
const HIDDEN: &str = "hidden.json";

/// Changes such a list and returns it. Another window may have changed it in the meantime.
fn change_folders(data: &str, name: &str, known: &[String], change: impl FnOnce(&mut Vec<String>)) -> io::Result<Vec<String>> {
    let mut now = folders(data, name).unwrap_or_else(|| known.to_vec());
    change(&mut now);
    save(&join(data, name), &Json::List(now.iter().cloned().map(Json::Text).collect()))?;
    Ok(now)
}

/// None if there is a file that can't be read.
fn folders(data: &str, name: &str) -> Option<Vec<String>> {
    let path = join(data, name);
    if !crate::media::exists(&path) { return Some(Vec::new()); }
    Some(load(&path)?.list()?.iter().filter_map(|pin| pin.text().map(str::to_owned)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::scratch;

    #[test]
    fn two_windows_and_folders_that_move() {
        let work = scratch("kept");
        let open = || Data::open(Some(work.clone())).unwrap();
        let (mut one, mut other) = (open(), open());
        one.pin(r"C:\Photos\Trips", true);
        other.pin(r"D:\", true);
        one.pin(r"C:\Photos\Family", true);
        assert_eq!(one.pins.join("|"), r"C:\Photos\Trips|D:\|C:\Photos\Family", "pins of another window aren't lost");
        one.moved(&[(r"C:\Photos".into(), r"C:\Pictures".into())]);
        assert_eq!(one.pins.join("|"), r"C:\Pictures\Trips|D:\|C:\Pictures\Family", "pins go along with a folder above them");
        one.removed(&[r"C:\Pictures\Family".into()]);
        one.pin("d:", false);
        assert_eq!(open().pins.join("|"), r"C:\Pictures\Trips", "a deleted folder isn't pinned any more");
        // The same goes for what is out of sight.
        one.hide(r"C:\Pictures\Textures", true).unwrap();
        other.hide(r"D:\Old", true).unwrap();
        one.hide(r"D:\Games", true).unwrap();
        one.vault.set_pin("2580").unwrap();
        one.secure(r"C:\Pictures\Ours", true).unwrap();
        one.moved(&[(r"C:\Pictures".into(), r"C:\Photos".into())]);
        for data in [&one, &open()] { assert!(data.veil.hides(r"C:\Photos\Textures") && data.veil.hides(r"D:\Old") && data.veil.secures(r"C:\Photos\Ours\a.jpg") && !data.veil.covers(r"C:\Pictures\Ours")); }
        one.removed(&[r"C:\Photos\Textures".into()]);
        one.hide(r"d:\old\", false).unwrap();
        one.secure(r"C:\Photos\Ours", false).unwrap();
        assert!(open().veil.hidden == [key(r"D:\Games")] && open().veil.secure.is_empty() && !open().vault.has_pin());
        one.moved(&[(r"C:\Photos".into(), r"C:\Pictures".into())]);
        (one.sort, one.tile, one.last_folder) = (Sort::Size, TileSize::Large, Some("C:\\ışık".into()));
        (one.volume, one.muted, one.folders_on_top, one.side, one.details, one.pins_open) = (0.35, true, false, 300.0, 230.0, false);
        one.save_settings();
        let after = open();
        assert_eq!((after.sort, after.tile, after.last_folder.as_deref()), (Sort::Size, TileSize::Large, Some("C:\\ışık")));
        assert_eq!((after.volume, after.muted, after.folders_on_top, after.side, after.details, after.pins_open), (0.35, true, false, 300.0, 230.0, false));
        assert_eq!([within(10.0, SIDE), within(9000.0, SIDE), within(10.0, DETAILS), within(9000.0, DETAILS)], [174.0, 310.0, 224.0, 400.0]);
        // As the first version wrote them.
        std::fs::write(join(&work, "settings.json"), "{\r\n  \"LastFolder\": \"C:\\\\Users\",\r\n  \"Sort\": \"Oldest\",\r\n  \"TileSize\": \"Small\"\r\n}").unwrap();
        assert_eq!((open().sort, open().tile, open().volume, open().muted, open().folders_on_top), (Sort::Oldest, TileSize::Small, 1.0, false, true));
        assert_eq!((open().side, open().details, open().pins_open), (SIDE, DETAILS, true));
    }
}
