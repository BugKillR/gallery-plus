//! The hearts, which photos the user turned, and what is in an album. Each is kept in a small file of the app, so the photos themselves are never changed.
//! Besides its path, a photo is known by its size and exact time, which finds it again after another program moved or renamed it.

use crate::data::{Move, followed, save};
use crate::media::{MediaFile, Shot, exists, is_inside, is_same, join, key, name_of, parent, root, split_name};
use crate::time::{self, Ticks};
use crate::veil::Veil;
use kit::json::Json;
use std::collections::HashMap;
use std::io;
use std::sync::Mutex;
use std::time::SystemTime;

#[derive(Clone, Debug)]
pub struct Entry {
    /// All files of the shot, the one shown on screen first.
    pub files: Vec<String>,
    size: u64,
    modified: Ticks,
    added: Ticks,
    /// Quarter turns to the right.
    turn: u8,
}

#[derive(Default)]
struct Inner {
    /// Only an album has one.
    name: Option<String>,
    entries: Vec<Entry>, by_path: HashMap<String, usize>, stamp: Option<SystemTime>,
    /// The file is there, but another program doesn't let it be read. Writing now would lose what is in it.
    locked: bool,
}

pub struct Marks { path: String, inner: Mutex<Inner> }

impl Marks {
    pub fn open(path: String) -> Marks {
        let marks = Marks { path, inner: Default::default() };
        marks.read(&mut marks.inner.lock().unwrap());
        marks
    }

    /// Begins a new album.
    pub fn begin(path: String, name: &str) -> io::Result<Marks> {
        let marks = Marks { path, inner: Default::default() };
        marks.rename(name)?;
        Ok(marks)
    }

    pub fn name(&self) -> Option<String> { self.inner.lock().unwrap().name.clone() }
    pub fn rename(&self, name: &str) -> io::Result<()> { self.change(|inner| { inner.name = Some(name.to_owned()); true }) }

    /// Forgets all of it for good, with the state before the last change, which would otherwise take over.
    pub fn discard(&self) -> io::Result<()> { let _ = std::fs::remove_file(self.spare()); std::fs::remove_file(&self.path) }

    /// Another window may have changed them in the meantime.
    pub fn look_again(&self) { let mut inner = self.inner.lock().unwrap(); if self.stamp() != inner.stamp { self.read(&mut inner); } }

    pub fn has(&self, path: &str) -> bool { self.inner.lock().unwrap().by_path.contains_key(&key(path)) }

    /// How many there are, without those that are out of sight.
    pub fn count(&self, veil: &Veil) -> usize {
        let inner = self.inner.lock().unwrap();
        if veil.is_empty() { inner.entries.len() } else { inner.entries.iter().filter(|entry| !veil.covers(&entry.files[0])).count() }
    }
    pub fn all(&self) -> Vec<Entry> { self.inner.lock().unwrap().entries.clone() }

    pub fn contains(&self, shot: &[MediaFile]) -> bool {
        let inner = self.inner.lock().unwrap();
        !inner.by_path.is_empty() && shot.iter().any(|file| inner.by_path.contains_key(&key(&file.path)))
    }

    /// Favorites in a folder and in the folders inside.
    pub fn count_in(&self, folder: &str, veil: &Veil) -> usize { self.inner.lock().unwrap().entries.iter().filter(|entry| is_inside(&entry.files[0], folder) && !veil.covers(&entry.files[0])).count() }

    pub fn set(&self, shots: &[&Shot], favorite: bool) -> io::Result<()> {
        self.change(|inner| {
            let mut changed = false;
            for shot in shots {
                let known: Vec<usize> = shot.iter().filter_map(|file| inner.by_path.get(&key(&file.path)).copied()).collect();
                if favorite != known.is_empty() { continue; }
                changed = true;
                if favorite { inner.entries.push(Entry::of(shot, 0)); }
                else { let mut i = 0; inner.entries.retain(|_| { i += 1; !known.contains(&(i - 1)) }); }
                inner.index();
            }
            changed
        })
    }

    /// How far the user turned a photo, in quarter turns to the right.
    pub fn turn_of(&self, shot: &[MediaFile]) -> u8 {
        let inner = self.inner.lock().unwrap();
        if inner.by_path.is_empty() { return 0; }
        shot.iter().find_map(|file| inner.by_path.get(&key(&file.path))).map_or(0, |&i| inner.entries[i].turn)
    }

    /// Turns photos further. One that is back to how it was isn't kept in mind any longer.
    pub fn turn(&self, shots: &[&Shot], by: u8) -> io::Result<()> {
        self.change(|inner| {
            for shot in shots {
                match shot.iter().find_map(|file| inner.by_path.get(&key(&file.path)).copied()) {
                    Some(i) => inner.entries[i].turn = (inner.entries[i].turn + by) % 4,
                    None => inner.entries.push(Entry::of(shot, by % 4)),
                }
            }
            inner.entries.retain(|entry| entry.turn > 0);
            true
        })
    }

    /// Marks go along when files or whole folders get another path.
    pub fn moved(&self, moves: &[Move]) -> io::Result<()> {
        self.change(|inner| {
            let mut changed = false;
            for one in moves { for entry in &mut inner.entries { for file in &mut entry.files { if let Some(now) = followed(file, one) { *file = now; changed = true; } } } }
            changed
        })
    }

    pub fn removed(&self, paths: &[String]) -> io::Result<()> {
        self.change(|inner| {
            for entry in &mut inner.entries { entry.files.retain(|file| !paths.iter().any(|path| is_same(file, path) || is_inside(file, path))); }
            let before = inner.entries.len();
            inner.entries.retain(|entry| !entry.files.is_empty());
            inner.entries.len() < before
        })
    }

    /// Forgets favorites whose files are gone. Those on a drive that isn't connected are kept.
    pub fn forget_missing(&self) -> io::Result<usize> {
        let mut gone = 0;
        self.change(|inner| {
            let before = inner.entries.len();
            inner.entries.retain(|entry| !has_drive(&entry.files[0]) || entry.files.iter().any(|file| exists(file)));
            gone = before - inner.entries.len();
            gone > 0
        })?;
        Ok(gone)
    }

    /// Recognizes favorites among the files of a folder that were moved or renamed outside of this app. True if there were any.
    pub fn recognize(&self, shots: &[Shot]) -> bool {
        let mut guard = self.inner.lock().unwrap();
        let inner = &mut *guard;
        // What another window did in the meantime must not be written over.
        if self.stamp() != inner.stamp { self.read(inner); }
        if inner.locked || inner.entries.is_empty() { return false; }
        let mut known: HashMap<(u64, Ticks), Vec<usize>> = HashMap::new();
        for (i, entry) in inner.entries.iter().enumerate() { known.entry((entry.size, entry.modified)).or_default().push(i); }
        let mut found: Vec<(usize, Vec<String>)> = Vec::new();
        for shot in shots {
            let Some(alike) = known.get(&(shot[0].size, shot[0].modified)) else { continue };
            if shot.iter().any(|file| inner.by_path.contains_key(&key(&file.path))) { continue; }
            let same = alike.iter().copied().find(|&i| {
                let old = &inner.entries[i].files[0];
                split_name(old).1.eq_ignore_ascii_case(shot[0].extension()) && has_left(old, &shot[0].path) && found.iter().all(|(other, _)| *other != i)
            });
            if let Some(i) = same { found.push((i, shot.iter().map(|file| file.path.clone()).collect())); }
        }
        if found.is_empty() { return false; }
        for (i, files) in found { inner.entries[i].files = files; }
        inner.index();
        // Found again next time if it can't be written now.
        let _ = self.write(inner);
        true
    }

    fn change(&self, what: impl FnOnce(&mut Inner) -> bool) -> io::Result<()> {
        let mut inner = self.inner.lock().unwrap();
        let named = inner.name.is_some();
        // Another window may have changed them in the meantime.
        if inner.locked || self.stamp() != inner.stamp { self.read(&mut inner); }
        if inner.locked { return Err(io::ErrorKind::ResourceBusy.into()); }
        // Or deleted the whole album.
        if named && inner.name.is_none() { return Err(io::ErrorKind::NotFound.into()); }
        if !what(&mut inner) { return Ok(()); }
        inner.index();
        self.write(&mut inner).inspect_err(|_| self.read(&mut inner))
    }

    fn stamp(&self) -> Option<SystemTime> { std::fs::metadata(&self.path).and_then(|about| about.modified()).ok() }

    /// The state before the last change. It takes over if the file itself is damaged or gone.
    fn spare(&self) -> String { format!("{}.bak", self.path) }

    fn read(&self, inner: &mut Inner) {
        let spare = || std::fs::read(self.spare()).ok().and_then(|text| entries(&text)).unwrap_or_default();
        inner.locked = false;
        match std::fs::read(&self.path) {
            Ok(text) => (inner.name, inner.entries) = entries(&text).unwrap_or_else(|| {
                // Never written over: it may still be possible to save what is in it.
                let _ = std::fs::copy(&self.path, format!("{}.damaged-{}", self.path, time::now()));
                spare()
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (inner.name, inner.entries) = spare(),
            Err(_) => { inner.locked = true; if inner.entries.is_empty() { (inner.name, inner.entries) = spare(); } }
        }
        inner.stamp = self.stamp();
        inner.index();
    }

    fn write(&self, inner: &mut Inner) -> io::Result<()> {
        let list = Json::List(inner.entries.iter().map(|entry| Json::Object([
            ("Files".into(), Json::List(entry.files.iter().cloned().map(Json::Text).collect())), ("Size".into(), Json::Whole(entry.size as i64)),
            ("ModifiedUtc".into(), Json::Text(time::write(entry.modified))), ("AddedUtc".into(), Json::Text(time::write(entry.added))),
        ].into_iter().chain((entry.turn > 0).then(|| ("Turn".into(), Json::Whole(entry.turn as i64 * 90)))).collect())).collect());
        let all = match &inner.name { Some(name) => Json::Object(vec![("Name".into(), Json::Text(name.clone())), ("Photos".into(), list)]), None => list };
        self.keep();
        save(&self.path, &all)?;
        inner.stamp = self.stamp();
        Ok(())
    }

    /// Keeps the state before a change, and besides that the one each of the last days began with.
    fn keep(&self) {
        if !std::fs::read(&self.path).is_ok_and(|text| entries(&text).is_some()) { return; }
        let _ = std::fs::copy(&self.path, self.spare());
        let (Some(folder), today) = (parent(&self.path).map(|folder| join(folder, "backup")), time::local(time::now())) else { return };
        let name = split_name(name_of(&self.path)).0;
        let daily = join(&folder, &format!("{name}-{:04}-{:02}-{:02}.json", today.year, today.month, today.day));
        if exists(&daily) || std::fs::create_dir_all(&folder).is_err() || std::fs::copy(&self.path, daily).is_err() { return; }
        let mut days: Vec<String> = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|file| file.file_name().to_string_lossy().into_owned())
            .filter(|file| file.strip_prefix(name).is_some_and(|day| day.starts_with('-') && day.ends_with(".json"))).collect();
        days.sort();
        for old in days.iter().rev().skip(DAYS) { let _ = std::fs::remove_file(join(&folder, old)); }
    }
}

/// How many days can be gone back.
const DAYS: usize = 10;

/// What such a file says, with the name if it is an album. None if it is damaged.
fn entries(text: &[u8]) -> Option<(Option<String>, Vec<Entry>)> {
    let all = Json::read(str::from_utf8(text).ok()?)?;
    let name = all.get("Name").text().map(str::to_owned);
    let list = if name.is_some() { all.get("Photos") } else { &all };
    Some((name, list.list()?.iter().map(|entry| Entry {
        files: entry.get("Files").list().unwrap_or_default().iter().filter_map(|file| file.text().map(str::to_owned)).collect(),
        size: entry.get("Size").whole().unwrap_or(0) as u64,
        modified: entry.get("ModifiedUtc").text().and_then(time::read).unwrap_or(0),
        added: entry.get("AddedUtc").text().and_then(time::read).unwrap_or(0),
        turn: (entry.get("Turn").whole().unwrap_or(0) / 90).rem_euclid(4) as u8,
    }).filter(|entry| !entry.files.is_empty()).collect()))
}

impl Entry {
    fn of(shot: &[MediaFile], turn: u8) -> Entry { Entry { files: shot.iter().map(|file| file.path.clone()).collect(), size: shot[0].size, modified: shot[0].modified, added: time::now(), turn } }
}

impl Inner {
    fn index(&mut self) { self.by_path = self.entries.iter().enumerate().flat_map(|(i, entry)| entry.files.iter().map(move |file| (key(file), i))).collect(); }
}

fn has_drive(path: &str) -> bool { exists(&root(path)) }

/// A copy isn't a favorite. Only when nothing is left at the old place is the new file the same photo.
fn has_left(old: &str, now: &str) -> bool {
    if has_drive(old) { return !exists(old); }
    // A memory stick that got another letter.
    key(&old[root(old).len()..]) == key(&now[root(now).len()..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{describe, group, list, list_marked};
    use crate::samples::{put, scratch};
    use std::sync::atomic::AtomicBool;

    #[test]
    fn hearts_stay_with_their_photos() {
        let work = scratch("hearts");
        let (folder, store) = (join(&work, "hearts"), join(&work, "favorites.json"));
        let shot = |paths: &[&String]| -> Shot { paths.iter().map(|path| describe(path).unwrap()).collect() };
        let at = |text: &str| time::read(text);
        let (jpeg, raf, other) = (put(&folder, "a.jpg", None, at("2026-01-01T00:00:00Z")), put(&folder, "a.raf", None, at("2026-01-01T00:00:00Z")), put(&folder, "deep\\b.jpg", None, at("2026-01-02T03:04:05.1234567Z")));
        let hearts = Marks::open(store.clone());
        hearts.set(&[&shot(&[&jpeg, &raf]), &shot(&[&other])], true).unwrap();
        hearts.set(&[&shot(&[&jpeg, &raf])], true).unwrap();
        assert_eq!(hearts.count(&Veil::default()), 2, "a favorite counts once");
        assert!(Marks::open(store.clone()).contains(&shot(&[&jpeg])), "favorites are still there after a restart");
        assert_eq!((hearts.count_in(&folder, &Veil::default()), hearts.count_in(&join(&folder, "deep"), &Veil::default())), (2, 1), "favorites in a folder include those further inside");

        std::fs::remove_file(&jpeg).unwrap();
        assert_eq!(list_marked(&hearts, &Veil::default(), &AtomicBool::new(false)).shots.len(), 2, "without its JPEG, the RAW file is still a favorite");

        let elsewhere = join(&work, "elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let moved = join(&elsewhere, "renamed.jpg");
        std::fs::copy(&other, &moved).unwrap();
        hearts.recognize(&list(&elsewhere, &Veil::default()).unwrap().shots);
        assert!(!hearts.contains(&shot(&[&moved])), "a copy of a favorite isn't one");
        std::fs::remove_file(&other).unwrap();
        assert!(hearts.recognize(&list(&elsewhere, &Veil::default()).unwrap().shots));
        assert!(hearts.contains(&shot(&[&moved])), "a favorite is recognized after another program moved and renamed it");

        let place = join(&work, "new place");
        hearts.moved(&[(elsewhere.clone(), place.clone())]).unwrap();
        std::fs::rename(&elsewhere, &place).unwrap();
        assert!(hearts.contains(&shot(&[&join(&place, "renamed.jpg")])), "hearts go along with a folder");

        let second = Marks::open(store.clone());
        let (c, d) = (put(&folder, "c.jpg", None, None), put(&folder, "d.jpg", None, None));
        second.set(&[&shot(&[&c])], true).unwrap();
        hearts.set(&[&shot(&[&d])], true).unwrap();
        assert_eq!(Marks::open(store.clone()).count(&Veil::default()), 4, "two windows don't undo each other's favorites");
        std::fs::remove_file(&c).unwrap();
        assert_eq!(list_marked(&hearts, &Veil::default(), &AtomicBool::new(false)).missing, 1, "a favorite whose file is gone is counted as missing");
        assert_eq!(hearts.forget_missing().unwrap(), 1, "and can be forgotten");
        hearts.set(&[&group(vec![describe(&d).unwrap()])[0]], false).unwrap();
        assert_eq!(Marks::open(store.clone()).count(&Veil::default()), 2, "a heart can be taken away");

        let turns = Marks::open(join(&work, "turns.json"));
        let (one, both) = (shot(&[&d]), shot(&[&d, &raf]));
        turns.turn(&[&both], 1).unwrap();
        turns.turn(&[&one], 1).unwrap();
        assert_eq!((turns.turn_of(&one), turns.turn_of(&shot(&[&raf])), Marks::open(join(&work, "turns.json")).turn_of(&one)), (2, 2, 2), "a photo stays turned, with its RAW file");
        turns.moved(&[(folder.clone(), join(&work, "gone"))]).unwrap();
        assert_eq!((turns.turn_of(&one), turns.count_in(&join(&work, "gone"), &Veil::default())), (0, 1), "and goes along");
        turns.moved(&[(join(&work, "gone"), folder.clone())]).unwrap();
        turns.turn(&[&one], 2).unwrap();
        assert_eq!(Marks::open(join(&work, "turns.json")).count(&Veil::default()), 0, "turned all the way round, there is nothing to remember");

        std::fs::write(&store, "{ broken").unwrap();
        assert_eq!(Marks::open(store.clone()).count(&Veil::default()), 3, "with a damaged file, the state before the last change takes over");
        assert_eq!(std::fs::read_dir(&work).unwrap().flatten().filter(|file| file.file_name().to_string_lossy().starts_with("favorites.json.damaged-")).count(), 1, "and the damaged one is kept");
    }

    #[test]
    fn albums_have_names() {
        let work = scratch("named");
        let store = join(&work, "7.json");
        let shot = |name: &str| -> Shot { vec![describe(&put(&work, name, None, None)).unwrap()] };
        let (a, b) = (shot("a.jpg"), shot("b.jpg"));
        let one = Marks::begin(store.clone(), "Kyoto, \"ışık\"").unwrap();
        let other = Marks::open(store.clone());
        one.set(&[&a], true).unwrap();
        other.set(&[&b], true).unwrap();
        other.rename("Japan").unwrap();
        one.look_again();
        assert_eq!((one.name().as_deref(), one.count(&Veil::default()), one.has(&a[0].path.to_uppercase()), one.has("C:\\else.jpg")), (Some("Japan"), 2, true, false), "two windows can use the same album");

        // A file is moved by another program, while the two windows know different things.
        let c = shot("c.jpg");
        one.set(&[&c], true).unwrap();
        let moved = join(&work, "elsewhere\\a.jpg");
        std::fs::create_dir_all(join(&work, "elsewhere")).unwrap();
        std::fs::rename(&a[0].path, &moved).unwrap();
        assert!(other.recognize(&list(&join(&work, "elsewhere"), &Veil::default()).unwrap().shots));
        let now = Marks::open(store.clone());
        assert!(now.count(&Veil::default()) == 3 && now.has(&moved) && now.has(&c[0].path), "finding a photo again doesn't undo what the other window did");

        one.discard().unwrap();
        assert!(other.set(&[&a], false).is_err() && !other.recognize(&list(&work, &Veil::default()).unwrap().shots) && !exists(&store), "a deleted album doesn't come back");
        assert_eq!((Marks::open(store.clone()).name(), Marks::open(store).count(&Veil::default())), (None, 0));
    }

    #[test]
    fn hearts_are_never_lost() {
        let work = scratch("never lost");
        let store = join(&work, "favorites.json");
        let shot = |name: &str| -> Shot { vec![describe(&put(&work, name, None, None)).unwrap()] };
        // As the first version wrote it.
        let first = shot("first.jpg");
        let path = first[0].path.replace('\\', "\\\\");
        std::fs::write(&store, format!("[\r\n  {{\r\n    \"Files\": [\r\n      \"{path}\"\r\n    ],\r\n    \"Size\": 12,\r\n    \"ModifiedUtc\": \"2026-12-26T14:00:00Z\",\r\n    \"AddedUtc\": \"2026-12-29T20:11:31.5226318Z\"\r\n  }}\r\n]")).unwrap();
        let hearts = Marks::open(store.clone());
        assert!(hearts.contains(&first), "the favorites of the first version are all there after the update");

        hearts.set(&[&shot("second.jpg")], true).unwrap();
        let days = || std::fs::read_dir(join(&work, "backup")).unwrap().flatten().map(|file| file.file_name().into_string().unwrap()).collect::<Vec<_>>();
        assert_eq!(days().len(), 1, "the state each day began with is kept");
        for day in 10..30 { put(&join(&work, "backup"), &format!("favorites-2020-01-{day}.json"), None, None); }
        std::fs::remove_file(join(&join(&work, "backup"), days().iter().max().unwrap())).unwrap();
        hearts.set(&[&shot("third.jpg")], true).unwrap();
        assert!(days().len() == DAYS && !days().contains(&"favorites-2020-01-10.json".into()), "but not forever: {:?}", days());

        std::fs::remove_file(&store).unwrap();
        assert_eq!(Marks::open(store.clone()).count(&Veil::default()), 2, "even a deleted file comes back, as it was before the last change");
        hearts.set(&[&shot("fourth.jpg")], true).unwrap();
        assert_eq!(Marks::open(store.clone()).count(&Veil::default()), 3);

        // Another program holds on to the file.
        let held = { use std::os::windows::fs::OpenOptionsExt; std::fs::OpenOptions::new().read(true).share_mode(0).open(&store).unwrap() };
        let late = Marks::open(store.clone());
        assert!(late.set(&[&shot("fifth.jpg")], true).is_err() && late.count(&Veil::default()) == 2, "what can't be read isn't written over");
        drop(held);
        late.set(&[&shot("fifth.jpg")], true).unwrap();
        assert_eq!(Marks::open(store).count(&Veil::default()), 4, "and everything is there again afterwards");
    }
}
