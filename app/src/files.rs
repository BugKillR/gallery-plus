//! Working with files: copy, move, rename, delete, the clipboard, and dropping.

use crate::app::{AfterEvent, App, Ask, AskFor, Bar, Focus, Scope, Tile, Timer, Undo};
use crate::data::Move;
use crate::desk::Message;
use crate::jobs::{self, JobResult};
use crate::media::{self, Kind, is_folder, is_inside, is_same, join, key, name_of, parent};
use crate::words::{count, number};
use kit::system::why;
use kit::edit::Edit;
use kit::system::{Clipboard, copy_text};
use kit::windows::Win32::Foundation::HWND;
use kit::windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use kit::windows::core::w;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const BUSY: &str = "Another program is using the clipboard. Try again.";
/// What Windows calls a list of files.
const FILES: u32 = 15;

fn drop_effect() -> u32 { unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) } }

/// Files the way File Explorer hands them over.
fn pack(paths: &[String]) -> Vec<u8> {
    // The size of this beginning, a place that isn't used, and that the names are in Unicode.
    let mut data = [20u32, 0, 0, 0, 1].iter().flat_map(|part| part.to_le_bytes()).collect::<Vec<u8>>();
    for path in paths { data.extend(path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes)); }
    data.extend([0, 0]);
    data
}

/// Reads such a list again.
pub fn unpack(data: &[u8]) -> Vec<String> {
    let part = |at: usize| data.get(at..at + 4).map_or(0, |part| u32::from_le_bytes(part.try_into().expect("four bytes")));
    // Less than its own beginning is not a list.
    let names = data.get((part(0) as usize).max(20)..).unwrap_or_default();
    let units: Vec<u16> = if part(16) == 0 { names.iter().map(|&byte| byte as u16).collect() } else { names.as_chunks().0.iter().map(|unit| u16::from_le_bytes(*unit)).collect() };
    units.split(|&unit| unit == 0).take_while(|name| !name.is_empty()).map(String::from_utf16_lossy).collect()
}

/// What a drop would do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Effect { None, Copy, Move }

/// What takes in what is dropped.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Goal { Nothing, Folder(String), Album(u64) }

/// As in File Explorer: moves on the same drive and copies to another one, unless Shift or Ctrl says otherwise.
pub fn effect_of(files: &[String], target: &str, ctrl: bool, shift: bool, may_move: bool) -> Effect {
    let Some(first) = files.first() else { return Effect::None };
    let moving = !ctrl && (shift || media::same_drive(first, target)) && may_move;
    if files.iter().any(|file| is_same(file, target) || is_inside(target, file)) { return Effect::None; }
    if moving && files.iter().all(|file| parent(file).is_some_and(|folder| is_same(folder, target))) { return Effect::None; }
    if moving { Effect::Move } else { Effect::Copy }
}

impl App {
    fn paths_of(&self, photos: &[usize]) -> Vec<Vec<String>> { photos.iter().map(|&i| self.photos[i].files.iter().map(|file| file.path.clone()).collect()).collect() }

    // ---- Copying and moving ----

    pub fn ask_where(&mut self, moving: bool, menu: bool) {
        let shots = self.paths_of(&self.targets(menu));
        if !shots.is_empty() && self.job.is_none() { self.after.push(AfterEvent::SendTo { shots, moving }); }
    }

    /// Files from anywhere, for example dropped from File Explorer.
    pub fn receive(&mut self, paths: Vec<String>, target: &str, moving: bool) {
        let (folders, files): (Vec<String>, Vec<String>) = paths.into_iter().partition(|path| is_folder(path));
        let mut shots: Vec<Vec<String>> = folders.into_iter().map(|folder| vec![folder]).collect();
        shots.extend(media::group(files.iter().filter_map(|file| media::describe(file).ok()).collect()).into_iter().map(|shot| shot.into_iter().map(|file| file.path).collect()));
        self.transfer(shots, target, moving);
    }

    pub fn transfer(&mut self, shots: Vec<Vec<String>>, target: &str, moving: bool) {
        if self.job.is_some() || shots.is_empty() { return; }
        let stop = self.start_job("Starting".into(), Some(0.0));
        self.job_count = (shots.len(), moving);
        let (post, target) = (self.post.clone(), target.to_owned());
        std::thread::spawn(move || {
            let photos = shots.iter().all(|shot| media::kind_of(&shot[0]) != Kind::None && !is_folder(&shot[0]));
            let tell = post.clone();
            let result = jobs::transfer(&shots, &target, moving, &|at, name| tell.send(Message::JobAt(at, name.to_owned())), &stop);
            post.send(Message::Transferred { result, target, moving, photos });
        });
    }

    fn start_job(&mut self, text: String, part: Option<f32>) -> Arc<AtomicBool> {
        self.undo = Undo::Nothing;
        self.bar = Bar::Working { text, part };
        self.dirty = true;
        let stop = Arc::new(AtomicBool::new(false));
        self.job = Some(stop.clone());
        stop
    }

    pub fn show_progress(&mut self, at: usize, name: &str) {
        if self.job.as_ref().is_none_or(|stop| stop.load(Ordering::Relaxed)) { return; }
        let (all, moving) = self.job_count;
        self.bar = Bar::Working { text: format!("{} {} of {}, {name}", if moving { "Moving" } else { "Copying" }, number(at + 1), number(all)), part: Some(at as f32 / all.max(1) as f32) };
    }

    pub fn transferred(&mut self, result: JobResult, target: &str, moving: bool, photos: bool) {
        self.job = None;
        let undo = moving && !result.done.is_empty();
        if undo { self.data.moved(&result.done); self.undo = Undo::Moves(result.done.clone()); }
        for (path, why) in &result.failed { self.data.log(&format!("{} {path} to {target} failed: {why}", if moving { "Moving" } else { "Copying" })); }
        let mut text = format!("{}{} {} to {}.", if result.stopped { "Stopped. " } else { "" }, if moving { "Moved" } else { "Copied" },
            count(result.shots, if photos { "photo" } else { "item" }), self.name_of_folder(target));
        if !result.failed.is_empty() {
            let names: Vec<&str> = result.failed.iter().take(3).map(|(path, _)| name_of(path)).collect();
            let more = if result.failed.len() > 3 { format!(" and {} more", result.failed.len() - 3) } else { String::new() };
            text += &format!(" Couldn't {} {}{more}: {}", if moving { "move" } else { "copy" }, names.join(", "), result.failed[0].1);
        }
        if result.shots == 0 && result.failed.is_empty() && !result.stopped { text = "These are already in that folder.".into(); }
        for photo in &mut self.photos { photo.selected = false; }
        self.finish(text, undo);
        self.count_hearts();
        self.refresh();
        if result.done.iter().any(|(_, to)| is_folder(to)) { self.reread_tree(parents(&result.done)); }
    }

    /// Says how something went, in the place where the selection is otherwise.
    pub fn finish(&mut self, text: String, undo: bool) { self.bar = Bar::Said { text, undo }; self.dirty = true; }

    pub fn hide_message(&mut self) { if self.job.is_none() { self.bar = Bar::Choose; self.dirty = true; } }

    pub fn progress_button(&mut self) {
        if let Some(stop) = &self.job {
            stop.store(true, Ordering::Relaxed);
            if let Bar::Working { text, .. } = &mut self.bar { *text = "Stopping".into(); }
            return;
        }
        self.hide_message();
    }

    pub fn undo(&mut self) {
        if self.job.is_some() { return; }
        let moves = match std::mem::take(&mut self.undo) {
            Undo::Nothing => return,
            Undo::Moves(moves) => moves,
            Undo::People(change) => return self.undo_people(change),
            Undo::Hidden(folder) => return self.set_hidden(&folder, false),
            Undo::Album { id, shots, put } => return if put { self.take_from(id, shots, false) } else { self.put_into(id, shots) },
        };
        let post = self.post.clone();
        std::thread::spawn(move || post.send(Message::Undone { back: jobs::undo(&moves), of: moves.len() }));
    }

    pub fn undone(&mut self, back: Vec<Move>, of: usize) {
        self.data.moved(&back);
        self.finish(if back.len() == of { "Everything is back where it was.".into() } else { format!("{} of {} went back. The others were changed in the meantime.", count(back.len(), "file"), number(of)) }, false);
        self.count_hearts();
        self.list(back.last().map(|(_, to)| to.clone()).or_else(|| self.current_path().map(str::to_owned)));
        if back.iter().any(|(_, to)| is_folder(to)) { self.reread_tree(parents(&back)); }
    }

    // ---- Names, new folders, deleting ----

    pub fn ask_rename(&mut self) {
        if let Some(Tile::Person(_)) = self.current { return self.ask_name_here(); }
        let Some(tile) = self.current.filter(|_| self.job.is_none()) else { return };
        self.close_film();
        let (files, name, detail): (Vec<String>, String, String) = match tile {
            Tile::Folder(i) => (vec![self.folders[i].entry.path.clone()], self.folders[i].entry.name.clone(), String::new()),
            Tile::Photo(i) => {
                let photo = &self.photos[i];
                let detail = if photo.files.len() > 1 { format!("The {} file get the same name.", photo.format().replace(" + ", " and the ")) } else { String::new() };
                (photo.files.iter().map(|file| file.path.clone()).collect(), photo.name().to_owned(), detail)
            }
            Tile::Person(_) => return,
        };
        self.ask(format!("Rename {name}"), detail, "Rename", Some(&name), AskFor::Rename { files, folder: matches!(tile, Tile::Folder(_)) });
    }

    pub fn ask_new_folder(&mut self) {
        if self.scope.is_gathered() || self.folder.is_empty() { return; }
        let detail = format!("In {}", self.name_of_folder(&self.folder));
        self.ask("New folder".into(), detail, "Create", Some("New folder"), AskFor::NewFolder);
    }

    pub fn ask_delete(&mut self, menu: bool) {
        if self.job.is_some() { return; }
        let photos = self.targets(menu);
        let folder = match self.current { Some(Tile::Folder(i)) if photos.is_empty() || menu => Some(i), _ => None };
        if folder.is_none() && photos.is_empty() { return; }
        self.close_film();
        let paths: Vec<String> = match folder { Some(i) => vec![self.folders[i].entry.path.clone()], None => self.paths_of(&photos).into_iter().flatten().collect() };
        let hearts = folder.map_or_else(|| photos.iter().filter(|&&i| self.photos[i].favorite).count(), |i| self.folders[i].hearts);
        let what = match folder {
            Some(i) => format!("the folder {}", self.folders[i].entry.name),
            None if photos.len() == 1 => self.photos[photos[0]].name().to_owned(),
            None => count(photos.len(), "photo"),
        };
        let mut detail = if folder.is_some() { "Everything in it goes to the Recycle Bin too, and you can bring it back from there.".into() }
            else if paths.len() > photos.len() { format!("{}, because RAW files go along. You can bring them back from the Recycle Bin.", count(paths.len(), "file")) }
            else { format!("You can bring {} back from the Recycle Bin.", if paths.len() > 1 { "them" } else { "it" }) };
        if hearts > 0 { detail += &if folder.is_none() && photos.len() == 1 { "\nIt is a favorite.".into() } else { format!("\n{} among them.", count(hearts, "favorite")) }; }
        let folder = folder.map(|i| self.folders[i].entry.path.clone());
        self.ask(format!("Delete {what}?"), detail, "Delete", None, AskFor::Delete { paths, what, folder });
    }

    /// Asks something in the window itself. With `text` there is a line to type in.
    pub fn ask(&mut self, title: String, detail: String, yes: &'static str, text: Option<&str>, about: AskFor) {
        if self.ask.is_some() { return; }
        let field = text.map(|text| { let mut field = Edit::new(200); field.set(text); field.select_all(); field });
        self.focus = if field.is_some() { Focus::Ask } else { Focus::Zone(crate::app::Act::AskMain) };
        self.ask = Some(Ask { title, detail, yes, no: "Cancel", field, wrong: None, part: None, about, cutting: None });
        self.start_blinking();
        self.dirty = true;
    }

    pub fn start_blinking(&mut self) { self.blink = true; self.set(Timer::Blink, 530); }

    pub fn answer(&mut self, yes: bool) {
        // Nothing to agree to while something is on its way.
        if yes && self.ask.as_ref().is_some_and(|ask| ask.yes.is_empty()) { return; }
        let Some(mut ask) = self.ask.take() else { return };
        self.dirty = true;
        self.focus = Focus::Sheet;
        if matches!(ask.about, AskFor::Update) { return self.answer_update(yes); }
        if !yes { return; }
        let text = ask.field.as_ref().map(|field| field.text().to_owned()).unwrap_or_default();
        let wrong = match &ask.about {
            AskFor::Rename { files, folder } => match jobs::rename(files, &text) {
                Ok(done) if done.is_empty() => None,
                Ok(done) => {
                    self.data.moved(&done);
                    let name = files.first().map(|file| if *folder { name_of(file) } else { media::split_name(name_of(file)).0 }).unwrap_or_default().to_owned();
                    self.undo = Undo::Moves(done.clone());
                    self.finish(format!("Renamed {name}."), true);
                    self.count_hearts();
                    if *folder { self.reread_tree(parents(&done)); }
                    self.list(done.into_iter().next().map(|(_, to)| to));
                    None
                }
                Err(wrong) => Some(wrong),
            },
            AskFor::NewFolder => self.make_folder(&text),
            AskFor::NewAlbum { shots } => self.make_album(&text, shots.clone()),
            AskFor::RenameAlbum(id) => self.rename_album(*id, &text),
            AskFor::DeleteAlbum(id) => return self.delete_album(*id),
            AskFor::Delete { .. } => { if let AskFor::Delete { paths, what, folder } = ask.about { self.delete(paths, what, folder); } return; }
            AskFor::NamePerson(who) => self.name_person(*who, &text),
            AskFor::Cover(who) => match ask.cutting.take() {
                Some(cutting) if cutting.frame.is_some() => return self.save_cover(*who, cutting),
                // The photo isn't there yet.
                cutting => { ask.cutting = cutting; self.ask = Some(ask); self.focus = Focus::Zone(crate::app::Act::AskMain); return; }
            },
            AskFor::JoinPeople { from, into } => return self.join_people(*from, *into),
            AskFor::ForgetPeople => return self.forget_people(),
            AskFor::Pin(step) => {
                let wrong = self.answer_pin(step.clone(), &text);
                if wrong.is_some() && let Some(field) = &mut ask.field { field.set(""); }
                wrong
            }
            AskFor::Update => return,
        };
        if wrong.is_some() { ask.wrong = wrong; self.ask = Some(ask); self.focus = Focus::Ask; }
    }

    fn make_folder(&mut self, name: &str) -> Option<String> {
        let name = name.trim().trim_end_matches('.');
        if name.is_empty() { return Some("Type a name first.".into()); }
        if name.contains(|letter: char| letter < ' ' || "\\/:*?\"<>|".contains(letter)) { return Some("A name can't contain \\ / : * ? \" < > |".into()); }
        let path = join(&self.folder, name);
        if media::exists(&path) { return Some("Something with this name is already there.".into()); }
        if let Err(error) = std::fs::create_dir(&path) { return Some(why(&error)); }
        // Still empty, but it was made to be filled.
        self.made.insert(key(&path));
        self.list((self.scope == Scope::Folder).then_some(path));
        let folder = self.folder.clone();
        self.reread_tree(vec![folder]);
        None
    }

    fn delete(&mut self, paths: Vec<String>, what: String, folder: Option<String>) {
        if self.job.is_some() { return; }
        self.start_job(format!("Deleting {what}"), None);
        let (post, recycle, window) = (self.post.clone(), self.recycle.clone(), self.window.0 as isize);
        std::thread::spawn(move || {
            kit::system::start_com();
            let gone = recycle(&paths, HWND(window as *mut _));
            post.send(Message::Recycled { gone, of: paths.len(), what, folder });
        });
    }

    pub fn recycled(&mut self, gone: Vec<String>, of: usize, what: &str, folder: Option<String>) {
        self.job = None;
        self.data.removed(&gone);
        self.finish(if gone.len() == of { format!("Deleted {what}. {} can be brought back from the Recycle Bin.", if of > 1 { "They" } else { "It" }) }
            else if gone.is_empty() { "Nothing was deleted.".into() }
            else { format!("Deleted {} of {}. The others are in use or protected.", number(gone.len()), count(of, "file")) }, false);
        self.count_hearts();
        self.refresh();
        if let Some(folder) = folder { self.reread_tree(parent(&folder).map(str::to_owned).into_iter().collect()); }
    }

    // ---- Clipboard ----

    pub fn copy(&mut self, moving: bool, menu: bool) {
        let photos = self.targets(menu);
        if photos.is_empty() { return; }
        let paths: Vec<String> = if moving { self.paths_of(&photos).into_iter().flatten().collect() } else { self.handed_out(&photos) };
        let sharing = !moving && matches!(self.scope, Scope::Album(_));
        let left_out = sharing && photos.iter().any(|&i| self.photos[i].files.len() > 1);
        let put = Clipboard::open(self.window).is_some_and(|clipboard| {
            clipboard.clear();
            clipboard.put(FILES, &pack(&paths)).is_ok() && clipboard.put(drop_effect(), &(if moving { 2u32 } else { 5 }).to_le_bytes()).is_ok()
        });
        if !put { return self.finish(BUSY.into(), false); }
        for photo in &mut self.photos { photo.cut = false; }
        if moving { for &i in &photos { self.photos[i].cut = true; } }
        self.finish(format!("{} {}{}. Paste with Ctrl+V in another {}.", if moving { "Cut" } else { "Copied" }, count(photos.len(), "photo"), if left_out { " without RAW files" } else { "" },
            if sharing { "program or folder" } else { "folder, here or in File Explorer" }), false);
    }

    pub fn can_paste(&self) -> bool { matches!(self.scope, Scope::Folder | Scope::Deep | Scope::Album(_)) && Clipboard::has(FILES) }

    pub fn paste(&mut self) {
        if self.job.is_some() || !self.can_paste() { return; }
        let Some(clipboard) = Clipboard::open(self.window) else { return self.finish(BUSY.into(), false) };
        let paths = clipboard.get(FILES).map(|data| unpack(&data)).unwrap_or_default();
        let moving = clipboard.get(drop_effect()).is_some_and(|effect| effect.first().is_some_and(|effect| effect & 2 != 0));
        // An album only remembers where they are, so files that were cut can still be pasted into a folder.
        if let Scope::Album(id) = self.scope { drop(clipboard); return self.gather(paths, id); }
        // Cut files can only be pasted once.
        if moving { clipboard.clear(); }
        drop(clipboard);
        let folder = self.folder.clone();
        self.receive(paths, &folder, moving);
        for photo in &mut self.photos { photo.cut = false; }
    }

    pub fn copy_path(&mut self, menu: bool) {
        let paths: Vec<String> = match self.current { Some(Tile::Folder(i)) => vec![self.folders[i].entry.path.clone()], Some(Tile::Person(_)) => return, _ => self.targets(menu).into_iter().map(|i| self.photos[i].path().to_owned()).collect() };
        if paths.is_empty() { return; }
        let done = copy_text(self.window, &paths.join("\r\n"));
        self.finish(if !done { BUSY.into() } else if paths.len() == 1 { format!("Copied the path {}", paths[0]) } else { format!("Copied {}.", count(paths.len(), "path")) }, false);
    }

    pub fn copy_recipe(&mut self) {
        let Some(text) = self.chosen().and_then(|i| Some(self.photos[i].info.as_ref()?.recipe.as_ref()?.to_text())) else { return };
        self.copied = Some(if copy_text(self.window, &text) { "Copied" } else { "Clipboard is busy, try again" });
        self.dirty = true;
    }

    // ---- Dropping ----

    /// The files that other programs get. Out of an album, only those that can be seen: that is what gets shared, and hardly anybody takes RAW files.
    fn handed_out(&self, photos: &[usize]) -> Vec<String> {
        if matches!(self.scope, Scope::Album(_)) { return photos.iter().map(|&i| self.photos[i].path().to_owned()).collect(); }
        self.paths_of(photos).into_iter().flatten().collect()
    }

    /// What a photo that is picked up with the mouse takes along.
    pub fn load_of(&self, photo: usize) -> Vec<String> {
        let photos = if self.photos[photo].selected { self.visible().filter(|&i| self.photos[i].selected).collect() } else { vec![photo] };
        self.handed_out(&photos)
    }

    /// Something is dropped here. The answer is for the program it comes from.
    pub fn take_drop(&mut self, files: Vec<String>, target: Goal, effect: Effect) {
        self.target = None;
        if effect == Effect::None || self.job.is_some() { return; }
        match target { Goal::Nothing => {} Goal::Folder(folder) => self.receive(files, &folder, effect == Effect::Move), Goal::Album(id) => self.gather(files, id) }
    }
}

fn parents(moves: &[Move]) -> Vec<String> { moves.iter().flat_map(|(from, to)| [parent(from), parent(to)]).flatten().map(str::to_owned).collect() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_of_files_and_drops() {
        let paths = vec![r"C:\ışık\a.jpg".to_owned(), r"D:\b.raf".to_owned()];
        assert_eq!(unpack(&pack(&paths)), paths);
        assert_eq!(unpack(&[1, 2, 3]), Vec::<String>::new());
        let one = |path: &str| vec![path.to_owned()];
        let effect = |file: &str, target: &str, ctrl, shift| effect_of(&one(file), target, ctrl, shift, true);
        assert_eq!(effect(r"C:\a\1.jpg", r"C:\b", false, false), Effect::Move);
        assert_eq!(effect(r"C:\a\1.jpg", r"D:\b", false, false), Effect::Copy);
        assert_eq!(effect(r"C:\a\1.jpg", r"D:\b", false, true), Effect::Move);
        assert_eq!(effect(r"C:\a\1.jpg", r"C:\b", true, false), Effect::Copy);
        assert_eq!(effect(r"C:\a\1.jpg", r"C:\A", false, false), Effect::None, "already there");
        assert_eq!(effect(r"C:\a\1.jpg", r"C:\a", true, false), Effect::Copy, "a copy beside it");
        assert_eq!(effect(r"C:\a", r"C:\a\b", false, false), Effect::None, "not into itself");
        assert_eq!(effect_of(&one(r"C:\a\1.jpg"), r"C:\b", false, false, false), Effect::Copy);
    }
}
