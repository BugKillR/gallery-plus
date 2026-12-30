//! Albums: photos from anywhere, gathered under a name. An album only knows where they are, so nothing on the disk is copied, moved or deleted.

use crate::app::{App, AskFor, Pane, Scope, Undo};
use crate::data::Album;
use crate::desk::Message;
use crate::input::{Command, Item, Menu};
use crate::media::{self, Shot, key};
use crate::veil::Veil;
use crate::words::{count, number};
use kit::system::why;
use std::collections::HashSet;
use std::io;

const STAY: &str = "The files stay where they are.";

impl App {
    pub fn shots(&self, photos: &[usize]) -> Vec<Shot> { photos.iter().map(|&i| self.photos[i].files.clone()).collect() }

    fn album(&self, id: u64) -> Option<Album> { self.data.album(id).cloned() }

    /// What a message calls these photos: the name of a single one, or else how many there are.
    fn call(&self, shots: &[Shot]) -> String { match shots { [one] => one[0].stem().to_owned(), all => count(all.len(), "photo") } }

    fn fail_album(&mut self, error: &io::Error) {
        self.data.log(&format!("Saving an album failed: {error}"));
        self.data.read_albums();
        self.finish(format!("The album couldn't be saved. {}", why(error)), false);
    }

    // ---- What is in an album ----

    pub fn put_into(&mut self, id: u64, shots: Vec<Shot>) {
        let Some(album) = self.album(id) else { return };
        if shots.is_empty() { return self.finish("There are no photos or videos among these.".into(), false); }
        album.photos.look_again();
        let (known, new): (Vec<Shot>, Vec<Shot>) = shots.into_iter().partition(|shot| album.photos.contains(shot));
        if let Err(error) = album.photos.set(&new.iter().collect::<Vec<_>>(), true) { return self.fail_album(&error); }
        let name = &album.name;
        let unseen = new.iter().any(|shot| self.data.veil.covers(&shot[0].path));
        let mut text = match (new.len(), known.len()) {
            (0, 1) => format!("{} is already in {name}.", self.call(&known)),
            (0, _) => format!("These are already in {name}."),
            (_, 0) => format!("Added {} to {name}.", self.call(&new)),
            (_, some) => format!("Added {} to {name}. {} in it already.", self.call(&new), if some == 1 { "1 was".into() } else { format!("{} were", number(some)) }),
        };
        if unseen { text += " Photos of hidden or secure folders aren't shown there."; }
        for photo in &mut self.photos { photo.selected = false; }
        let undo = !new.is_empty();
        if undo { self.undo = Undo::Album { id, shots: new, put: true }; }
        self.finish(text, undo);
        if self.scope == Scope::Album(id) { self.refresh(); }
    }

    pub fn take_from(&mut self, id: u64, shots: Vec<Shot>, can_undo: bool) {
        let Some(album) = self.album(id) else { return };
        if shots.is_empty() { return; }
        if let Err(error) = album.photos.set(&shots.iter().collect::<Vec<_>>(), false) { return self.fail_album(&error); }
        let text = format!("Removed {} from {}. {}", self.call(&shots), album.name, if shots.len() == 1 { "The file stays where it is." } else { STAY });
        for photo in &mut self.photos { photo.selected = false; }
        if can_undo { self.undo = Undo::Album { id, shots, put: false }; }
        self.finish(text, can_undo);
        if self.scope == Scope::Album(id) { self.refresh(); }
    }

    /// Takes photos out of the open album.
    pub fn take_out(&mut self, menu: bool) { if let Scope::Person(_) = self.scope { return self.not_person(menu); } if let Scope::Album(id) = self.scope { let shots = self.shots(&self.targets(menu)); self.take_from(id, shots, true); } }

    /// Files from anywhere, for example dropped from File Explorer. Of a RAW file and its JPEG, one is enough to find the other.
    pub fn gather(&mut self, paths: Vec<String>, id: u64) {
        let mut wanted: HashSet<String> = paths.iter().map(|path| key(path)).collect();
        let here: Vec<Shot> = self.visible().map(|i| &self.photos[i].files).filter(|shot| shot.iter().any(|file| wanted.contains(&key(&file.path)))).cloned().collect();
        for file in here.iter().flatten() { wanted.remove(&key(&file.path)); }
        if wanted.is_empty() { return self.put_into(id, here); }
        let post = self.post.clone();
        std::thread::spawn(move || post.send(Message::Gathered(id, media::shots_of(&paths))));
    }

    // ---- The albums themselves ----

    pub fn ask_new_album(&mut self, shots: Vec<Shot>) {
        let detail = match shots.len() { 0 => format!("It gathers photos from any folder. {STAY}"), 1 => format!("{} goes into it. The file stays where it is.", self.call(&shots)), some => format!("{} go into it. {STAY}", count(some, "photo")) };
        let name = (1..).map(|at| if at == 1 { "New album".to_owned() } else { format!("New album {at}") }).find(|name| self.wrong_name(name, None).is_none()).unwrap_or_default();
        self.ask("New album".into(), detail, "Create", Some(&name), AskFor::NewAlbum { shots });
    }

    pub fn ask_rename_album(&mut self, id: u64) { if let Some(album) = self.album(id) { self.ask(format!("Rename {}", album.name), String::new(), "Rename", Some(&album.name), AskFor::RenameAlbum(id)); } }

    pub fn ask_delete_album(&mut self, id: u64) {
        let Some(album) = self.album(id) else { return };
        let detail = match album.photos.count(&Veil::default()) { 0 => "It is empty.".into(), 1 => "Only the album goes. The photo in it stays where it is.".into(), some => format!("Only the album goes. The {} in it stay where they are.", count(some, "photo")) };
        self.ask(format!("Delete the album {}?", album.name), detail, "Delete", None, AskFor::DeleteAlbum(id));
    }

    /// Two albums of the same name couldn't be told apart.
    fn wrong_name(&self, name: &str, own: Option<u64>) -> Option<String> {
        if name.is_empty() { return Some("Type a name first.".into()); }
        self.data.albums.iter().any(|album| Some(album.id) != own && album.name.to_lowercase() == name.to_lowercase()).then(|| "There is already an album with this name.".into())
    }

    /// Makes an album and puts photos into it. Returns what is wrong with the name.
    pub fn make_album(&mut self, name: &str, shots: Vec<Shot>) -> Option<String> {
        let name = name.trim();
        self.data.read_albums();
        if let Some(wrong) = self.wrong_name(name, None) { return Some(wrong); }
        // The new one is on top.
        self.scrolls[Pane::Albums as usize].jump(0.0);
        match self.data.add_album(name) {
            Ok(_) if shots.is_empty() => self.finish(format!("Created {name}. Select photos and click Add to album{}.", if self.narrow { "" } else { ", or drag them onto its name" }), false),
            Ok(id) => self.put_into(id, shots),
            Err(error) => { self.data.log(&format!("Creating an album failed: {error}")); return Some(why(&error)); }
        }
        None
    }

    pub fn rename_album(&mut self, id: u64, name: &str) -> Option<String> {
        let name = name.trim();
        self.data.read_albums();
        if let Some(wrong) = self.wrong_name(name, Some(id)) { return Some(wrong); }
        let album = self.album(id)?;
        if let Err(error) = album.photos.rename(name) { return Some(why(&error)); }
        self.data.read_albums();
        None
    }

    pub fn delete_album(&mut self, id: u64) {
        let Some(album) = self.album(id) else { return };
        if let Err(error) = album.photos.discard() { return self.fail_album(&error); }
        self.data.read_albums();
        self.leave_album(id);
        self.finish(format!("Deleted the album {}. Its photos are still where they were.", album.name), false);
    }

    // ---- Choosing one ----

    /// Asks which album photos go into, with a menu.
    pub fn choose_album(&mut self, menu: bool, at: (f32, f32)) {
        let photos = self.targets(menu);
        if photos.is_empty() || self.ask.is_some() { return; }
        self.data.read_albums();
        let mut items = vec![Item { label: "New album".into(), keys: "", command: Some(Command::NewAlbum(Some(menu))), enabled: true }];
        if !self.data.albums.is_empty() { items.push(Item::line()); }
        items.extend(self.data.albums.iter().map(|album| {
            let all = photos.iter().all(|&i| album.photos.contains(&self.photos[i].files));
            Item { label: album.name.clone(), keys: if all { "Already in it" } else { "" }, command: Some(Command::PutInto(album.id, menu)), enabled: !all }
        }));
        self.menu = Some(Menu::new(at, items));
        self.dirty = true;
    }

    /// The albums, where the side bar has no room for their names.
    pub fn list_albums(&mut self, at: (f32, f32)) {
        self.data.read_albums();
        let mut items = vec![Item { label: "New album".into(), keys: "", command: Some(Command::NewAlbum(None)), enabled: true }];
        if !self.data.albums.is_empty() { items.push(Item::line()); }
        items.extend(self.data.albums.iter().map(|album| Item { label: album.name.clone(), keys: "", command: Some(Command::OpenAlbum(album.id)), enabled: true }));
        self.menu = Some(Menu::new(at, items));
        self.dirty = true;
    }

    pub fn ticked(&self) -> Vec<usize> { self.visible().filter(|&i| self.photos[i].selected).collect() }
}
