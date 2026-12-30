//! The page with the people, and what can be done about them.

use crate::app::{AfterEvent, App, AskFor, Scope, Small, Tile, Undo};
use crate::input::{Command, Item, Menu};
use crate::media::{self, is_same, name_of, parent};
use crate::people::{Change, Progress, Search, Shown, Who};
use crate::words::{count, number};
use kit::system::why;
use kit::windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Downloads, FOLDERID_Pictures};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Somebody on the sheet.
pub struct Person { pub id: String, pub shown: Shown, pub small: Small }

impl Person {
    pub fn new(shown: Shown) -> Person { Person { id: id_of(shown.who), shown, small: Small::default() } }
    pub fn spoken(&self) -> String { format!("{}, {}{}", self.shown.name.as_deref().unwrap_or("Somebody without a name"), count(self.shown.photos, "photo"), if self.shown.hidden { ", hidden" } else { "" }) }
}

/// Stands for somebody where photos and folders have their path.
pub fn id_of(who: Who) -> String { format!("person:{who}") }

/// The photos somebody is likely to be in. Nothing else is looked through unless the user says so.
fn usual_places() -> Vec<String> { [FOLDERID_Pictures, FOLDERID_Desktop, FOLDERID_Downloads].iter().filter_map(|id| Some(kit::system::known_folder(id)?.to_string_lossy().into_owned())).filter(|path| media::is_folder(path)).collect() }

/// How looking for faces goes.
pub struct Finding {
    /// Whether the user wants it at all.
    pub on: bool,
    /// Stops it. None while nothing is looked for.
    pub stop: Option<Arc<AtomicBool>>,
    pub at: Progress,
    /// Whether those in the most photos are first. While new ones are found, everybody stays where they are.
    pub sorted: bool,
    /// Hidden people are shown for now, so that they can be brought back.
    pub all: bool,
    /// The folder with the two networks, and the places that are looked through at first.
    pub networks: String, pub usual: fn() -> Vec<String>,
}

impl Default for Finding {
    fn default() -> Finding {
        let beside = std::env::current_exe().ok().and_then(|app| Some(app.parent()?.to_string_lossy().into_owned())).unwrap_or_default();
        // Built by hand, the app is two folders inside the project.
        let networks = [&beside, &media::join(&beside, "..\\..\\models")].into_iter().find(|folder| media::exists(&media::join(folder, crate::faces::KNOWS))).unwrap_or(&beside).clone();
        Finding { on: false, stop: None, at: Progress::default(), sorted: false, all: false, networks, usual: usual_places }
    }
}

impl App {
    /// Looks for faces in photos that are new, if the user wants that and it isn't going on already.
    pub fn find_people(&mut self) {
        self.finding.on = self.data.people.is_on();
        if !self.finding.on || self.finding.stop.is_some() { return; }
        let stop = Arc::new(AtomicBool::new(false));
        self.finding.stop = Some(stop.clone());
        self.finding.at = Progress::default();
        Search { people: self.data.people.clone(), turns: self.data.turns.clone(), veil: (*self.data.veil).clone(), networks: self.finding.networks.clone(), stop, post: self.post.clone() }.begin();
        self.dirty = true;
    }

    pub fn stop_finding(&mut self) { if let Some(stop) = self.finding.stop.take() { stop.store(true, Ordering::Relaxed); self.describe(); self.dirty = true; } }

    /// Other folders are looked through now, or other ones are out of sight.
    pub fn find_people_anew(&mut self) { if self.finding.on { self.stop_finding(); self.find_people(); } }

    pub fn take_faces(&mut self, which: Arc<AtomicBool>, at: Progress) {
        if !self.finding.stop.as_ref().is_some_and(|stop| Arc::ptr_eq(stop, &which)) { return; }
        let over = at.over;
        self.finding.at = at;
        if over { (self.finding.stop, self.finding.sorted) = (None, false); }
        match self.scope { Scope::People => self.refresh(), Scope::Person(who) if over => {
            // Two that seemed to be different may be one now.
            let now = self.data.people.now(who);
            if now == who { self.refresh() } else { self.show_person(now) }
        } _ => {} }
    }

    pub fn turn_people_on(&mut self) {
        let mut folders = (self.finding.usual)();
        // A whole drive would take hours, and is hardly what anybody wants.
        folders.extend(self.data.pins.iter().chain([&self.folder]).filter(|folder| parent(folder).is_some() && !self.data.veil.covers(folder)).cloned());
        self.look_in(folders);
    }

    /// Looks for people in these folders from now on.
    fn look_in(&mut self, folders: Vec<String>) {
        let mut all: Vec<String> = Vec::new();
        for folder in folders { if !all.iter().any(|known| is_same(known, &folder)) { all.push(folder); } }
        if let Err(error) = self.data.people.turn_on(all) { return self.fail_people(&error); }
        self.finding.on = true;
        self.find_people_anew();
        self.refresh();
    }

    pub fn add_people_folder(&mut self, folder: String) { let mut all = self.data.people.folders(); all.push(folder); self.look_in(all); }
    pub fn leave_out_folder(&mut self, folder: &str) { let all = self.data.people.folders().into_iter().filter(|known| !is_same(known, folder)).collect(); self.look_in(all); }

    pub fn forget_people(&mut self) {
        self.stop_finding();
        if let Err(error) = self.data.people.turn_off() { return self.fail_people(&error); }
        self.finding.on = false;
        self.undo = Undo::Nothing;
        self.finish("Forgot all people. The photos stay as they are.".into(), false);
        self.open_people();
    }

    pub fn fail_people(&mut self, error: &io::Error) {
        self.data.log(&format!("Changing the people failed: {error}"));
        self.finish(why(error), false);
    }

    /// Where looking for people begins, and what else can be done about all of them.
    pub fn list_people_folders(&mut self, at: (f32, f32)) {
        let item = |label: String, keys: &'static str, command| Item { label, keys, command: Some(command), enabled: true };
        let mut items: Vec<Item> = self.data.people.folders().into_iter().map(|folder| item(self.name_of_folder(&folder), "Remove", Command::LeaveOut(folder))).collect();
        items.push(item("Add a folder".into(), "", Command::AddPeopleFolder));
        items.push(Item::line());
        items.push(if self.finding.stop.is_some() { item("Stop looking for now".into(), "", Command::StopLooking) } else { item("Look for new photos".into(), "", Command::LookAgain) });
        if self.persons.iter().any(|one| one.shown.hidden) { items.push(item(if self.finding.all { "Don't show hidden people" } else { "Show hidden people" }.into(), "", Command::ShowHiddenPeople)); }
        items.extend([Item::line(), item("Forget all people".into(), "", Command::ForgetPeople)]);
        self.menu = Some(Menu::new(at, items));
        self.dirty = true;
    }

    // ---- One of them ----

    pub fn open_people(&mut self) { self.open_scope(Scope::People); }
    pub fn show_person(&mut self, who: Who) { self.open_scope(Scope::Person(who)); }

    pub fn person_called(&self, who: Who) -> String { self.data.people.name_of(who).unwrap_or_else(|| "Unnamed person".into()) }

    /// How many there are, and how far looking for them is.
    pub fn describe_people(&self) -> String {
        let here = self.persons.iter().filter(|one| self.finding.all || !one.shown.hidden).count();
        let people = if here == 1 { "1 person".into() } else { format!("{} people", number(here)) };
        let at = &self.finding.at;
        if self.finding.stop.is_none() { return format!("{people} in {}", count(self.data.people.count(), "photo")); }
        if at.all == 0 { return format!("{people}, looking for new photos"); }
        format!("{people}, looked at {} of {} so far", number(at.done), count(at.all, "photo"))
    }

    pub fn ask_name(&mut self, who: Who) {
        let name = self.data.people.name_of(who);
        let title = name.as_ref().map_or("Who is this?".into(), |name| format!("Rename {name}"));
        let detail = if name.is_some() { "Without a name, this is somebody unknown again." } else { "The name of somebody who is here already puts both together." };
        self.ask(title, detail.into(), "Save", Some(name.as_deref().unwrap_or("")), AskFor::NamePerson(who));
    }

    /// Returns what is wrong with the name.
    pub fn name_person(&mut self, who: Who, name: &str) -> Option<String> {
        let name = name.trim();
        if !name.is_empty() && let Some(known) = self.data.people.called(name, who) {
            self.ask(format!("Is this {}, too?", self.person_called(known)), "Then the photos of both are put together. You can undo that.".into(), "Put together", None, AskFor::JoinPeople { from: who, into: known });
            return None;
        }
        if let Err(error) = self.data.people.rename(who, name) { return Some(why(&error)); }
        // They move to where they belong now.
        self.finding.sorted = false;
        self.refresh();
        None
    }

    pub fn join_people(&mut self, from: Who, into: Who) {
        match self.data.people.join(from, into) {
            Ok(change) => self.changed_people(change, format!("The photos of both are under {} now.", self.person_called(into))),
            Err(error) => return self.fail_people(&error),
        }
        if self.scope == Scope::Person(from) { self.show_person(into); }
    }

    pub fn hide_person(&mut self, who: Who, hidden: bool) {
        if let Err(error) = self.data.people.hide(who, hidden) { return self.fail_people(&error); }
        self.finish(if hidden { "Hidden. The Folders button above has all hidden people.".into() } else { format!("{} is shown again.", self.person_called(who)) }, false);
        self.refresh();
    }

    /// Somebody else is in these photos.
    pub fn not_person(&mut self, menu: bool) {
        let Scope::Person(who) = self.scope else { return };
        let paths: Vec<String> = self.targets(menu).into_iter().map(|i| self.photos[i].path().to_owned()).collect();
        let Some(first) = paths.first() else { return };
        let what = if paths.len() == 1 { media::split_name(name_of(first)).0.to_owned() } else { count(paths.len(), "photo") };
        match self.data.people.leave(who, &paths) {
            Ok(change) => { for photo in &mut self.photos { photo.selected = false; } let name = self.data.people.name_of(who); self.changed_people(change, format!("Removed {what} from {}. {}", name.as_deref().unwrap_or("this person"), if paths.len() == 1 { "The file stays where it is." } else { "The files stay where they are." })); }
            Err(error) => self.fail_people(&error),
        }
    }

    fn changed_people(&mut self, change: Change, text: String) {
        self.undo = Undo::People(change);
        self.finish(text, true);
        self.refresh();
    }

    pub fn undo_people(&mut self, change: Change) {
        if let Err(error) = self.data.people.take_back(change) { return self.fail_people(&error); }
        self.finish("Everybody is who they were before.".into(), false);
        self.refresh();
    }

    pub fn person_menu(&self, i: usize) -> Vec<Item> {
        let one = &self.persons[i].shown;
        let item = |label: &str, keys, command| Item { label: label.into(), keys, command: Some(command), enabled: true };
        let mut items = vec![item("Open", "Enter", Command::View), item(if one.name.is_some() { "Rename" } else { "Add a name" }, "F2", Command::NamePerson(one.who)), item("Change cover image", "", Command::Cover(one.who))];
        if self.data.people.has_cover(one.who) { items.push(item("Use the newest photo", "", Command::NewestCover(one.who))); }
        items.extend([Item::line(), item(if one.hidden { "Show this person again" } else { "Hide this person" }, "", Command::HidePerson(one.who, !one.hidden))]);
        items
    }

    pub fn ask_name_here(&mut self) {
        match (self.scope, self.current) { (Scope::People, Some(Tile::Person(i))) => { let who = self.persons[i].shown.who; self.ask_name(who); } (Scope::Person(who), _) => self.ask_name(who), _ => {} }
    }

    pub fn choose_people_folder(&mut self) { self.after.push(AfterEvent::ChoosePeople); }
}
