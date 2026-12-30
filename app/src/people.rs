//! Who is in which photo. Faces that look alike belong to the same person, and the user can say who that is.
//! All of it is found out on this PC, kept there in two files of the app, and never leaves it. The photos themselves aren't changed.

use crate::alike::{AHEAD, AS_BEFORE, Group, MANY, MIDDLE, SEVERAL, enough, enough_for_unclear, put_together};
use crate::covers::{Cut, Frame};
use crate::data::{Move, load, log, save};
use crate::desk::{Message, Post};
use crate::faces::{Face, Finder, Look};
use crate::marks::Marks;
use crate::media::{self, Kind, MediaFile, exists, is_inside, is_same, join, key, root};
use crate::pictures;
use crate::time::Ticks;
use crate::veil::Veil;
use kit::json::Json;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub type Who = u32;

/// In how many photos somebody without a name has to be. Otherwise everybody who once walked by would be here.
pub const ENOUGH: usize = 3;
/// Icons and the like are smaller than any photo with a face in it.
const LEAST_BYTES: u64 = 10_000;

/// The photo that stands for somebody, and which part of it is shown.
#[derive(Clone, PartialEq, Debug)]
pub struct Cover { pub path: String, pub turn: u8, pub cut: Cut }

/// Somebody, as shown among the people.
#[derive(Clone, PartialEq, Debug)]
pub struct Shown { pub who: Who, pub name: Option<String>, pub hidden: bool, pub photos: usize, pub cover: Cover }

/// What the user said about somebody. The look is there to know a named person again, should the other file get lost.
/// Without a photo that was chosen, it is always the newest one that stands for them.
#[derive(Clone, PartialEq, Debug, Default)]
struct Person { name: Option<String>, hidden: bool, look: Option<Look>, cover: Option<Chosen> }

/// The photo the user chose for somebody, how it was turned then, and which part of it is shown.
#[derive(Clone, PartialEq, Debug)]
struct Chosen { path: String, turn: u8, frame: Frame }

/// A face, whose it is, and whose it isn't because the user said so. It is 0 if nobody knows, as with many faces that aren't clear.
/// `was` is somebody the user knows, for whom an older version took it without being right for sure.
#[derive(Clone, PartialEq, Debug)]
struct Known { face: Face, who: Who, was: Who, not: Vec<Who> }

/// A photo that was looked at. If an older version did that, it is looked at once more.
#[derive(Clone, PartialEq, Debug)]
struct Seen { path: String, key: String, size: u64, modified: Ticks, turn: u8, old: bool, faces: Vec<Known> }

/// What the user changed, so that it can be taken back.
#[derive(Default, Debug)]
pub struct Change { faces: Vec<(String, Face, Who, Vec<Who>)>, person: Option<(Who, Person)> }

#[derive(Default)]
struct Inner {
    read: bool, on: bool, folders: Vec<String>, persons: BTreeMap<Who, Person>, seen: Vec<Seen>, by_key: HashMap<String, usize>, next: Who,
    /// Held open while this window works with the files. Another window has to leave them alone until then.
    hold: Option<File>, searches: usize, changed: bool, saved: Option<Instant>,
    /// Counts what the user changed, and remembers who turned out to be somebody else.
    said: usize, became: HashMap<Who, Who>,
    /// How many faces came since everybody was compared with everybody.
    fresh: usize,
}

pub struct People {
    data: String, inner: Mutex<Inner>,
    /// Drawn faces are all much more alike than real ones, so the checks ask for more. 1 for real ones.
    pub strict: f32,
}

const ELSEWHERE: &str = "Another window of Gallery+ is looking for people right now. Close that one first.";
const FACES: &str = "faces.bin";
const NAMES: &str = "people.json";
const BEGIN: &[u8] = b"Gallery+ faces 2\n";
const BEGIN_1: &[u8] = b"Gallery+ faces 1\n";
/// What the files are called as an older version left them.
const OLDER: &str = "older";

impl People {
    pub fn open(data: &str) -> People { People { data: data.to_owned(), inner: Default::default(), strict: 1.0 } }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        let mut inner = self.inner.lock().unwrap_or_else(|broken| broken.into_inner());
        if !inner.read { self.read(&mut inner); }
        inner
    }

    fn strictly(&self, alike: f32) -> f32 { 1.0 - (1.0 - alike) * self.strict }

    // ---- The files ----

    fn read(&self, inner: &mut Inner) {
        inner.read = true;
        let path = join(&self.data, NAMES);
        let names = load(&path);
        if names.is_none() && exists(&path) { let _ = std::fs::copy(&path, format!("{path}.damaged-{}", crate::time::now())); }
        let names = names.unwrap_or(Json::Null);
        inner.on = matches!(names.get("On"), Json::Bool(true));
        inner.folders = names.get("Folders").list().unwrap_or_default().iter().filter_map(|folder| folder.text().map(str::to_owned)).collect();
        inner.persons = names.get("People").list().unwrap_or_default().iter().filter_map(|one| Some((one.get("Id").whole()? as Who, Person {
            name: one.get("Name").text().map(str::to_owned), hidden: matches!(one.get("Hidden"), Json::Bool(true)), look: one.get("Look").text().and_then(look_from), cover: chosen_from(one.get("Cover")),
        }))).collect();
        let data = std::fs::read(join(&self.data, FACES)).ok();
        (inner.seen, inner.fresh) = data.as_ref().map(|data| unpack(data).unwrap_or_else(|| { log(&self.data, "The faces that were found can't be read, so they are looked for again."); Default::default() })).unwrap_or_default();
        if data.is_some_and(|data| data.starts_with(BEGIN_1)) && !inner.seen.is_empty() {
            // Names are a lot of work, so there is a way back.
            for name in [FACES, NAMES] { let path = join(&self.data, name); let _ = std::fs::copy(&path, format!("{path}.{OLDER}")); }
            inner.keep_the_said(&|alike| self.strictly(alike));
        }
        inner.next = inner.persons.keys().copied().chain(inner.seen.iter().flat_map(|seen| &seen.faces).map(|face| face.who)).max().unwrap_or(0) + 1;
        inner.index();
    }

    /// Makes sure that no other window works with the files. False if one does.
    fn hold(&self, inner: &mut Inner) -> bool {
        if inner.hold.is_some() { return true; }
        // Windows deletes it as soon as it is closed.
        const GONE_WITH_IT: u32 = 0x0400_0000;
        let Ok(file) = std::fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).custom_flags(GONE_WITH_IT).open(join(&self.data, "people.lock")) else { return false };
        // The other one may have changed something since they were read here.
        self.read(inner);
        inner.hold = Some(file);
        true
    }

    /// Another window may have found somebody in the meantime.
    pub fn look_again(&self) { let mut inner = self.inner(); if inner.hold.is_none() { self.read(&mut inner); } }

    fn write_names(&self, inner: &mut Inner) -> io::Result<()> {
        // What somebody looks like, from all of their faces.
        let mut looks: HashMap<Who, [f32; 128]> = HashMap::new();
        for face in inner.seen.iter().flat_map(|seen| &seen.faces) {
            if !inner.persons.contains_key(&face.who) { continue; }
            let sum = looks.entry(face.who).or_insert([0.0; 128]);
            for (sum, part) in sum.iter_mut().zip(&face.face.look.0) { *sum += *part as f32 * face.face.good.max(0.05); }
        }
        for (who, person) in &mut inner.persons { if let Some(sum) = looks.get(who) { person.look = Some(Look::of(sum)); } }
        let people = inner.persons.iter().map(|(who, person)| Json::Object(vec![
            ("Id".into(), Json::Whole(*who as i64)), ("Name".into(), person.name.clone().map_or(Json::Null, Json::Text)), ("Hidden".into(), Json::Bool(person.hidden)),
            ("Look".into(), person.look.as_ref().map_or(Json::Null, |look| Json::Text(look.0.iter().map(|part| format!("{:02x}", *part as u8)).collect()))),
            ("Cover".into(), person.cover.as_ref().map_or(Json::Null, |Chosen { path, turn, frame }| Json::Object(vec![("Photo".into(), Json::Text(path.clone())), ("Turn".into(), Json::Whole(*turn as i64)), ("X".into(), part(frame.x)), ("Y".into(), part(frame.y)), ("Zoom".into(), part(frame.zoom))]))),
        ])).collect();
        save(&join(&self.data, NAMES), &Json::Object(vec![
            ("On".into(), Json::Bool(inner.on)), ("Folders".into(), Json::List(inner.folders.iter().cloned().map(Json::Text).collect())), ("People".into(), Json::List(people)),
        ]))
    }

    fn write_faces(&self, inner: &mut Inner) -> io::Result<()> {
        let (path, fresh) = (join(&self.data, FACES), join(&self.data, &format!("{FACES}.new")));
        std::fs::write(&fresh, pack(&inner.seen, inner.fresh))?;
        std::fs::rename(fresh, path)
    }

    fn write(&self, inner: &mut Inner) -> io::Result<()> {
        self.write_names(inner)?;
        self.write_faces(inner)?;
        (inner.changed, inner.saved) = (false, Some(Instant::now()));
        Ok(())
    }

    /// Saves what was found and isn't saved yet.
    pub fn save(&self) {
        // Nothing was ever read, so there is nothing new either.
        let Ok(mut inner) = self.inner.lock() else { return };
        if inner.changed && inner.hold.is_some() && let Err(error) = self.write(&mut inner) { log(&self.data, &format!("Saving the people failed: {error}")); }
    }

    /// Changes something that the user wants changed, and saves it.
    fn change<T>(&self, change: impl FnOnce(&mut Inner) -> T) -> io::Result<T> {
        let mut inner = self.inner();
        let held = inner.hold.is_some();
        if !self.hold(&mut inner) { return Err(io::Error::other(ELSEWHERE)); }
        let done = change(&mut inner);
        inner.said += 1;
        let written = self.write(&mut inner);
        if !held { inner.hold = None; }
        written.map(|()| done)
    }

    // ---- What is known ----

    pub fn is_on(&self) -> bool { self.inner().on }
    pub fn folders(&self) -> Vec<String> { self.inner().folders.clone() }

    pub fn turn_on(&self, folders: Vec<String>) -> io::Result<()> { self.change(|inner| (inner.on, inner.folders) = (true, folders)) }

    /// Forgets everybody, and doesn't look for faces any more.
    pub fn turn_off(&self) -> io::Result<()> {
        self.change(|inner| *inner = Inner { read: true, hold: inner.hold.take(), searches: inner.searches, said: inner.said, next: 1, ..Default::default() })?;
        for name in [FACES, NAMES] { std::fs::remove_file(join(&self.data, name))?; }
        self.forget_the_older();
        Ok(())
    }

    fn forget_the_older(&self) { for name in [FACES, NAMES] { let _ = std::fs::remove_file(format!("{}.{OLDER}", join(&self.data, name))); } }

    /// Who this is now. Two that seemed to be different may have turned out to be the same person.
    pub fn now(&self, mut who: Who) -> Who { let inner = self.inner(); while let Some(&next) = inner.became.get(&who) { who = next; } who }

    /// Everybody who is in enough photos or has a name. Those with a name come first, and among them and the others those in the most photos.
    pub fn shown(&self, veil: &Veil) -> Vec<Shown> {
        let inner = self.inner();
        struct One<'a> { photos: usize, last: usize, newest: (&'a Seen, &'a Face) }
        let mut all: HashMap<Who, One> = HashMap::new();
        for (at, seen) in inner.seen.iter().enumerate() {
            if veil.covers_key(&seen.key) { continue; }
            for Known { face, who, .. } in seen.faces.iter().filter(|face| face.who != 0) {
                let one = all.entry(*who).or_insert(One { photos: 0, last: usize::MAX, newest: (seen, face) });
                if one.last != at { (one.photos, one.last) = (one.photos + 1, at); }
                if (seen.modified, &seen.key) > (one.newest.0.modified, &one.newest.0.key) { one.newest = (seen, face); }
            }
        }
        let mut shown: Vec<Shown> = all.into_iter().filter_map(|(who, one)| {
            let person = inner.persons.get(&who);
            let name = person.and_then(|person| person.name.clone());
            if name.is_none() && one.photos < ENOUGH { return None; }
            // The one that was chosen, as long as they are in it and it can be seen.
            let chosen = person.and_then(|person| person.cover.as_ref()).and_then(|chosen| {
                let seen = &inner.seen[*inner.by_key.get(&key(&chosen.path))?];
                (!veil.covers_key(&seen.key) && seen.faces.iter().any(|face| face.who == who)).then(|| Cover { path: seen.path.clone(), turn: seen.turn, cut: Cut::Chosen(chosen.frame.turned(seen.turn + 4 - chosen.turn)) })
            });
            let cover = chosen.unwrap_or_else(|| cover_of(one.newest.0, one.newest.1));
            Some(Shown { who, name, hidden: person.is_some_and(|person| person.hidden), photos: one.photos, cover })
        }).collect();
        shown.sort_by_key(|one| (one.name.is_none(), std::cmp::Reverse(one.photos), one.who));
        shown
    }

    /// One of these files as the cover of somebody who is in it, cut around the face.
    pub fn cover_in(&self, who: Who, paths: &[String]) -> Option<Cover> {
        let inner = self.inner();
        paths.iter().find_map(|path| { let seen = &inner.seen[*inner.by_key.get(&key(path))?]; Some(cover_of(seen, &seen.faces.iter().find(|face| face.who == who)?.face)) })
    }

    pub fn has_cover(&self, who: Who) -> bool { self.inner().persons.get(&who).is_some_and(|person| person.cover.is_some()) }

    /// How many photos were looked at.
    pub fn count(&self) -> usize { self.inner().seen.len() }

    pub fn photos_of(&self, who: Who, veil: &Veil) -> Vec<String> {
        self.inner().seen.iter().filter(|seen| seen.faces.iter().any(|face| face.who == who) && !veil.covers_key(&seen.key)).map(|seen| seen.path.clone()).collect()
    }

    pub fn is_there(&self, who: Who) -> bool { self.inner().seen.iter().any(|seen| seen.faces.iter().any(|face| face.who == who)) }
    pub fn name_of(&self, who: Who) -> Option<String> { self.inner().persons.get(&who)?.name.clone() }
    #[cfg(test)]
    pub fn is_hidden(&self, who: Who) -> bool { self.inner().persons.get(&who).is_some_and(|person| person.hidden) }

    /// The names of those in a photo, from left to right.
    pub fn names_in(&self, path: &str) -> Vec<String> {
        let inner = self.inner();
        let Some(&at) = inner.by_key.get(&key(path)) else { return Vec::new() };
        let mut names: Vec<(f32, String)> = inner.seen[at].faces.iter().filter_map(|face| Some((face.face.x, inner.persons.get(&face.who).filter(|person| !person.hidden)?.name.clone()?))).collect();
        names.sort_by(|one, other| one.0.total_cmp(&other.0));
        let mut names: Vec<String> = names.into_iter().map(|(_, name)| name).collect();
        names.dedup();
        names
    }

    /// Somebody else who has this name already.
    pub fn called(&self, name: &str, except: Who) -> Option<Who> {
        let name = name.trim().to_lowercase();
        self.inner().persons.iter().find(|(who, person)| **who != except && person.name.as_ref().is_some_and(|other| other.to_lowercase() == name)).map(|(who, _)| *who)
    }

    // ---- What the user changes ----

    /// Gives somebody a name. An empty one takes it away again.
    pub fn rename(&self, who: Who, name: &str) -> io::Result<()> {
        let name = Some(name.trim()).filter(|name| !name.is_empty()).map(str::to_owned);
        self.change(|inner| { inner.person(who).name = name; inner.drop_unsaid(); })
    }

    pub fn hide(&self, who: Who, hidden: bool) -> io::Result<()> { self.change(|inner| { inner.person(who).hidden = hidden; inner.drop_unsaid(); }) }

    /// The photo that stands for somebody, how it is turned, and which part of it is shown. Without one it is the newest.
    pub fn choose_cover(&self, who: Who, cover: Option<(String, u8, Frame)>) -> io::Result<()> {
        self.change(|inner| { inner.person(who).cover = cover.map(|(path, turn, frame)| Chosen { path, turn, frame }); inner.drop_unsaid(); })
    }

    /// These two are the same person.
    pub fn join(&self, from: Who, into: Who) -> io::Result<Change> {
        self.change(|inner| {
            let mut change = Change { faces: Vec::new(), person: inner.persons.remove(&from).map(|person| (from, person)) };
            if let Some((_, Person { cover: Some(cover), .. })) = &change.person { inner.person(into).cover.get_or_insert_with(|| cover.clone()); }
            for seen in &mut inner.seen { for face in &mut seen.faces {
                if face.who != from && !(face.who == into && face.not.contains(&from)) { continue; }
                change.faces.push((seen.key.clone(), face.face.clone(), face.who, face.not.clone()));
                face.who = into;
                face.not.retain(|not| *not != into && *not != from);
            } }
            change
        })
    }

    /// This isn't who it was taken for in these photos. Whoever else it may be is looked for right away.
    pub fn leave(&self, who: Who, paths: &[String]) -> io::Result<Change> {
        self.change(|inner| {
            let mut change = Change::default();
            for path in paths {
                let Some(&at) = inner.by_key.get(&key(path)) else { continue };
                for face in 0..inner.seen[at].faces.len() {
                    let place = inner.seen[at].key.clone();
                    let one = &mut inner.seen[at].faces[face];
                    if one.who != who { continue; }
                    change.faces.push((place, one.face.clone(), who, one.not.clone()));
                    one.not.push(who);
                    one.who = 0;
                    let (own, not) = (one.face.clone(), one.not.clone());
                    let taken: Vec<Who> = inner.seen[at].faces.iter().map(|face| face.who).chain(not).collect();
                    let now = inner.whose(&own, &taken, &|alike| self.strictly(alike));
                    inner.seen[at].faces[face].who = now;
                }
            }
            change
        })
    }

    pub fn take_back(&self, change: Change) -> io::Result<()> {
        self.change(|inner| {
            // The photo may have been looked at again in the meantime.
            for (key, was, who, not) in change.faces { if let Some(&at) = inner.by_key.get(&key) && let Some(face) = inner.seen[at].faces.iter_mut().find(|face| face.face.is_at(&was)) { (face.who, face.not) = (who, not); } }
            if let Some((who, person)) = change.person { inner.persons.insert(who, person); }
        })
    }

    // ---- What happens to the photos ----

    /// Does something about photos that are known, if there are any. Without any people that costs nothing.
    fn follow(&self, change: impl FnOnce(&mut Inner) -> bool) {
        if !exists(&join(&self.data, FACES)) { return; }
        let mut inner = self.inner();
        let held = inner.hold.is_some();
        if !self.hold(&mut inner) { return; }
        if change(&mut inner) {
            inner.said += 1;
            inner.index();
            if let Err(error) = self.write(&mut inner) { log(&self.data, &format!("Saving the people failed: {error}")); }
        }
        if !held { inner.hold = None; }
    }

    pub fn moved(&self, moves: &[Move]) {
        // There can be thousands of photos and thousands of moves.
        let moves: HashMap<String, (usize, &str)> = moves.iter().map(|(from, to)| (key(from), (from.trim_end_matches('\\').len(), to.trim_end_matches('\\')))).collect();
        self.follow(|inner| {
            let mut changed = false;
            for seen in &mut inner.seen {
                let Some(&(length, to)) = upwards(&seen.key).find_map(|place| moves.get(place)) else { continue };
                seen.path = format!("{to}{}", seen.path.get(length..).unwrap_or_default());
                (seen.key, changed) = (key(&seen.path), true);
            }
            for cover in inner.persons.values_mut().filter_map(|person| person.cover.as_mut()) {
                if let Some(&(length, to)) = upwards(&key(&cover.path)).find_map(|place| moves.get(place)) { cover.path = format!("{to}{}", cover.path.get(length..).unwrap_or_default()); }
            }
            changed
        });
    }

    pub fn removed(&self, paths: &[String]) {
        let gone: HashSet<String> = paths.iter().map(|path| key(path)).collect();
        self.follow(|inner| {
            let before = inner.seen.len();
            inner.seen.retain(|seen| !upwards(&seen.key).any(|place| gone.contains(place)));
            inner.drop_covers(|cover| upwards(cover).any(|place| gone.contains(place)));
            inner.seen.len() < before
        });
    }

    /// Nothing is remembered about photos behind the PIN.
    pub fn forget(&self, veil: &Veil) {
        if !veil.secure.is_empty() { self.forget_the_older(); }
        self.follow(|inner| {
            let before = inner.seen.len();
            inner.seen.retain(|seen| !veil.covers_key(&seen.key));
            inner.drop_covers(|cover| veil.covers_key(cover));
            inner.seen.len() < before
        });
    }

    // ---- Looking for faces ----

    /// Compares what is known with what is there now, and returns the photos that still have to be looked at. Nothing is known about some folders, because they couldn't be read.
    fn tidy(&self, files: Vec<(MediaFile, u8)>, unread: &[String]) -> Vec<(MediaFile, u8)> {
        let mut inner = self.inner();
        if !inner.on { return Vec::new(); }
        let mut before: HashMap<String, Seen> = std::mem::take(&mut inner.seen).into_iter().map(|seen| (seen.key.clone(), seen)).collect();
        let (mut seen, mut left) = (Vec::with_capacity(files.len()), Vec::new());
        for (file, turn) in files {
            let place = key(&file.path);
            if before.get(&place).is_some_and(|known| known.size == file.size && known.modified == file.modified && known.turn == turn) {
                let one = before.remove(&place);
                if one.as_ref().is_some_and(|one| one.old) { left.push((file, turn)); }
                seen.extend(one);
            }
            else { before.remove(&place); left.push((file, turn)); }
        }
        // Another program may have moved or renamed some. They are the same if they are as large and as old, and gone from their old place.
        // Several can be, as with photos that were taken in a row. Then the name tells which is which.
        let mut gone: HashMap<(u64, Ticks), Vec<String>> = HashMap::new();
        for one in before.values() { gone.entry((one.size, one.modified)).or_default().push(one.key.clone()); }
        let mut now: HashMap<String, String> = HashMap::new();
        left.retain(|(file, turn)| {
            let Some(alike) = gone.get_mut(&(file.size, file.modified)) else { return true };
            let may = |old: &String| before.get(old).is_some_and(|old| old.turn == *turn && !exists(&old.path));
            let name = key(media::name_of(&file.path));
            let Some(at) = alike.iter().position(|old| media::name_of(old) == name && may(old)).or_else(|| alike.iter().position(may)) else { return true };
            let Some(one) = before.remove(&alike.swap_remove(at)) else { return true };
            now.insert(one.key.clone(), file.path.clone());
            let old = one.old;
            seen.push(Seen { path: file.path.clone(), key: key(&file.path), ..one });
            old
        });
        // Those on a drive that isn't connected come back with it.
        let mut drives: HashMap<String, bool> = HashMap::new();
        seen.extend(before.into_values().filter(|seen| unread.iter().any(|folder| is_inside(&seen.path, folder)) || !*drives.entry(root(&seen.path)).or_insert_with_key(|drive| exists(drive))));
        inner.seen = seen;
        for cover in inner.persons.values_mut().filter_map(|person| person.cover.as_mut()) { if let Some(now) = now.get(&key(&cover.path)) { cover.path.clone_from(now); } }
        inner.index();
        inner.changed = true;
        left.sort_by_key(|(file, _)| std::cmp::Reverse(file.modified));
        left
    }

    /// Notes who is in a photo.
    fn add(&self, file: &MediaFile, turn: u8, faces: Vec<Face>) {
        let mut inner = self.inner();
        // The user may not want any of this any more.
        if !inner.on { return; }
        inner.fresh += faces.len();
        // What the user said about the faces in this photo still holds, if it is the same photo.
        let at = inner.by_key.get(&key(&file.path)).copied();
        let before = at.map(|at| &mut inner.seen[at]).filter(|seen| seen.size == file.size && seen.modified == file.modified && seen.turn == turn).map(|seen| std::mem::take(&mut seen.faces)).unwrap_or_default();
        let mut known: Vec<Known> = Vec::with_capacity(faces.len());
        for face in faces {
            let before = before.iter().find(|before| before.face.is_at(&face));
            let (was, not) = before.map(|before| (before.was, before.not.clone())).unwrap_or_default();
            // Nobody is in a photo twice.
            let taken: Vec<Who> = known.iter().map(|face| face.who).chain(not.iter().copied()).collect();
            let who = before.map(|before| before.who).filter(|who| inner.persons.contains_key(who) && !taken.contains(who)).unwrap_or_else(|| inner.whose(&face, &taken, &|alike| self.strictly(alike)));
            known.push(Known { face, who, was, not });
        }
        // Whoever has a name keeps their photo even if their face wouldn't be found there any more.
        for one in &before {
            if inner.persons.get(&one.who).is_some_and(|person| person.name.is_some()) && known.iter().all(|face| face.who != one.who && !face.face.is_at(&one.face)) { known.push(one.clone()); }
        }
        let seen = Seen { path: file.path.clone(), key: key(&file.path), size: file.size, modified: file.modified, turn, old: false, faces: known };
        match inner.by_key.get(&seen.key) {
            Some(&at) => inner.seen[at] = seen,
            None => { let at = inner.seen.len(); inner.by_key.insert(seen.key.clone(), at); inner.seen.push(seen); }
        }
        // If nothing is left of somebody because an older version took things for faces that are none, nobody else should be taken for them.
        for Known { who, .. } in before {
            if inner.persons.contains_key(&who) && !inner.seen.iter().flat_map(|seen| &seen.faces).any(|face| face.who == who) { inner.person(who).look = None; }
        }
        inner.changed = true;
        if inner.saved.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(20) && let Err(error) = self.write(&mut inner) { log(&self.data, &format!("Saving the people failed: {error}")); inner.saved = Some(Instant::now()); }
    }

    /// Whether so many faces are new that everybody should be compared with everybody again.
    fn is_due(&self, least: usize, part: usize) -> bool { let inner = self.inner(); inner.fresh >= least.max(inner.seen.iter().map(|seen| seen.faces.len()).sum::<usize>() / part) }

    /// Compares everybody with everybody again, now that there is more to compare. What the user said stays as it is.
    fn settle(&self) {
        struct Place { seen: usize, face: usize, own: Face, who: Who, was: Who, not: Vec<Who> }
        let inner = self.inner();
        // Those the user said something about: who they are, or that somebody isn't them.
        let said: HashSet<Who> = inner.persons.keys().copied().chain(inner.seen.iter().flat_map(|seen| &seen.faces).flat_map(|face| face.not.iter().copied())).collect();
        let places: Vec<Place> = inner.seen.iter().enumerate().flat_map(|(seen, one)| one.faces.iter().enumerate().map(move |(face, known)| Place { seen, face, own: known.face.clone(), who: known.who, was: known.was, not: known.not.clone() })).collect();
        let looks: Vec<(Who, Look)> = inner.persons.iter().filter_map(|(who, person)| Some((*who, person.look?))).collect();
        let (then, fresh, is_older) = (inner.said, inner.fresh, inner.seen.iter().any(|seen| seen.old));
        // Comparing them takes a while, and the window doesn't have to wait for it.
        drop(inner);
        let strict = |alike: f32| self.strictly(alike);
        let mut known: BTreeMap<Who, Group> = BTreeMap::new();
        let mut groups: Vec<Group> = Vec::new();
        for (at, place) in places.iter().enumerate() {
            let is_said = said.contains(&place.who);
            if !is_said && !place.own.is_clear() { continue; }
            let group = if is_said { known.entry(place.who).or_insert_with(|| Group::new(Some(place.who))) } else { groups.push(Group::new(None)); groups.last_mut().unwrap() };
            group.is_in(place.seen, &place.not);
            group.members.push(at);
            if place.own.is_clear() { group.add(&place.own.look); }
        }
        // If nothing better is known about somebody, their other faces have to do.
        for group in known.values_mut().filter(|group| group.faces == 0) { for at in group.members.clone() { group.add(&places[at].own.look); } }
        for (who, look) in &looks { known.entry(*who).or_insert_with(|| Group::remembered(*who, look)); }
        let mut groups = put_together(known.into_values().chain(groups).collect(), &strict);

        // The others can be one of those, if it is clear which. Without clear faces of somebody there is nothing to go by.
        let is_several = |group: &Group| group.members.iter().filter(|at| places[**at].own.is_clear()).count() >= SEVERAL;
        // Those whom an older version took for somebody with a name are them if they are a little like them, and not more like somebody else with a name.
        // That can be said once all photos were looked at again.
        if !is_older {
            let (mut named, rest): (Vec<Group>, Vec<Group>) = groups.into_iter().partition(|group| group.said.is_some());
            groups = Vec::new();
            for group in rest {
                let was = places[group.members[0]].was;
                let is_was = was != 0 && group.members.iter().filter(|at| places[**at].was == was).count() * 2 > group.members.len();
                let best = named.iter().enumerate().filter(|(_, one)| is_was && is_several(one)).map(|(i, one)| (i, one.alike(&group))).max_by(|one, other| one.1.total_cmp(&other.1));
                match best { Some((i, by)) if named[i].said == Some(was) && by >= strict(AS_BEFORE) && named[i].may_be(&group) => named[i].take(group), _ => groups.push(group) }
            }
            groups.splice(0..0, named);
        }
        let several: Vec<bool> = groups.iter().map(is_several).collect();
        let mut others: Vec<(f32, usize, usize)> = places.iter().enumerate().filter(|(_, place)| !place.own.is_clear() && !said.contains(&place.who)).filter_map(|(at, place)| {
            let look = std::array::from_fn(|n| place.own.look.part(n));
            let like = || groups.iter().enumerate().filter(|(i, _)| several[*i]).map(|(i, group)| (i, group.like(&look)));
            if !is_older && place.was != 0 && let Some((one, by)) = like().max_by(|one, other| one.1.total_cmp(&other.1)) && groups[one].said == Some(place.was) && by >= strict(AS_BEFORE) { return Some((by, at, one)); }
            let (one, by) = clearly_one(like().map(|(i, by)| (i, by - strict(enough_for_unclear(groups[i].faces)))), AHEAD * self.strict)?;
            Some((by, at, one))
        }).collect();
        others.sort_by(|one, other| other.0.total_cmp(&one.0));
        for (_, at, one) in others { if groups[one].may_have(places[at].seen, &places[at].not) { groups[one].is_in(places[at].seen, &places[at].not); groups[one].members.push(at); } }

        // Everybody stays who they were as far as possible, because the user may be looking at them right now.
        let mut shares: Vec<(usize, usize, Who)> = Vec::new();
        for (i, group) in groups.iter().enumerate() {
            let mut were: HashMap<Who, usize> = HashMap::new();
            for &at in &group.members { let who = places[at].who; if who != 0 && !said.contains(&who) { *were.entry(who).or_default() += 1; } }
            shares.extend(were.into_iter().map(|(who, many)| (many, i, who)));
        }
        shares.sort_by_key(|&(many, i, who)| (std::cmp::Reverse(many), who, i));
        let mut now: Vec<Who> = groups.iter().map(|group| group.said.unwrap_or(0)).collect();
        let mut stay: HashSet<Who> = HashSet::new();
        for &(_, i, who) in &shares { if now[i] == 0 && !stay.contains(&who) { now[i] = who; stay.insert(who); } }

        let mut inner = self.inner();
        if inner.said != then { return; }
        for now in now.iter_mut().filter(|now| **now == 0) { *now = inner.next; inner.next += 1; }
        // Whoever isn't there any more is now who most of their faces belong to.
        let mut became: HashMap<Who, Who> = HashMap::new();
        for &(_, i, who) in &shares { if !stay.contains(&who) { became.entry(who).or_insert(now[i]); } }
        let mut whose = vec![0; places.len()];
        for (group, now) in groups.iter().zip(&now) { for &at in &group.members { whose[at] = *now; } }
        // Photos may have come in the meantime, or have been looked at again.
        let mut done: HashSet<(usize, usize)> = HashSet::new();
        for (place, who) in places.iter().zip(whose) {
            if let Some(face) = inner.seen.get_mut(place.seen).and_then(|seen| seen.faces.get_mut(place.face)) && face.face == place.own { face.who = who; done.insert((place.seen, place.face)); }
        }
        for (at, seen) in inner.seen.iter_mut().enumerate() { for (i, face) in seen.faces.iter_mut().enumerate() { if !done.contains(&(at, i)) && let Some(now) = became.get(&face.who) { face.who = *now; } } }
        // Whoever is somebody again isn't anybody else any more. So this never goes round in circles.
        for stays in became.values() { inner.became.remove(stays); }
        inner.became.extend(became);
        inner.fresh = inner.fresh.saturating_sub(fresh);
        inner.changed = true;
    }
}

/// The best of these, if it is good enough and nobody else is almost as good.
fn clearly_one<T: Copy>(all: impl Iterator<Item = (T, f32)>, ahead: f32) -> Option<(T, f32)> {
    let (mut best, mut next): (Option<(T, f32)>, f32) = (None, f32::MIN);
    for (one, by) in all { match best { Some((_, than)) if by <= than => next = next.max(by), _ => { next = best.map_or(next, |best| best.1); best = Some((one, by)); } } }
    best.filter(|(_, by)| *by >= 0.0 && by - next >= ahead)
}

impl Inner {
    fn index(&mut self) { self.by_key = self.seen.iter().enumerate().map(|(at, seen)| (seen.key.clone(), at)).collect(); }

    fn person(&mut self, who: Who) -> &mut Person { self.persons.entry(who).or_default() }

    /// Only those the user said something about need to be remembered.
    fn drop_unsaid(&mut self) { self.persons.retain(|_, person| person.name.is_some() || person.hidden || person.cover.is_some()); }

    fn drop_covers(&mut self, gone: impl Fn(&str) -> bool) {
        for person in self.persons.values_mut() { if person.cover.as_ref().is_some_and(|cover| gone(&key(&cover.path))) { person.cover = None; } }
        self.drop_unsaid();
    }

    /// Whose face this is, as far as that can be said now: that of the person it is the most like, or of somebody new. 0 if it isn't clear enough for that.
    fn whose(&mut self, own: &Face, taken: &[Who], strict: &dyn Fn(f32) -> f32) -> Who {
        #[derive(Default)]
        struct Sum { clear: (f32, usize), all: (f32, usize) }
        let mut sums: HashMap<Who, Sum> = HashMap::new();
        for Known { face, who, .. } in self.seen.iter().flat_map(|seen| &seen.faces).filter(|face| face.who != 0) {
            let (alike, sum) = (own.look.like(&face.look), sums.entry(*who).or_default());
            sum.all = (sum.all.0 + alike, sum.all.1 + 1);
            if face.is_clear() { sum.clear = (sum.clear.0 + alike, sum.clear.1 + 1); }
        }
        // Somebody the user knows whose photos aren't known, because they were lost or taken away.
        for (who, person) in &self.persons { if let Some(look) = &person.look && !sums.contains_key(who) { sums.insert(*who, Sum { clear: (0.0, 0), all: (look.like(&own.look) * MIDDLE * MANY as f32, MANY) }); } }
        let clear = own.is_clear();
        let fits = sums.into_iter().filter(|(who, _)| !taken.contains(who)).filter_map(|(who, sum)| {
            let (alike, many) = if sum.clear.1 > 0 || !clear { sum.clear } else { sum.all };
            (clear || many >= SEVERAL).then(|| (who, alike / many as f32 - strict(if clear { enough(1, many) } else { enough_for_unclear(many) })))
        });
        // Those that aren't clear have to be ahead, too.
        let ahead = if clear { 0.0 } else { 1.0 - strict(1.0 - AHEAD) };
        match clearly_one(fits, ahead) { Some((who, _)) => who, None if clear => { self.next += 1; self.next - 1 } None => 0 }
    }

    /// An older version put faces together that only had the light or the place in common, and knew nothing about how clear they are.
    /// So all of that is forgotten, except for whom the user said something about: they keep the faces that are really alike.
    fn keep_the_said(&mut self, strict: &dyn Fn(f32) -> f32) {
        let mut theirs: HashMap<Who, Vec<(usize, usize)>> = HashMap::new();
        for (at, seen) in self.seen.iter_mut().enumerate() { for (i, face) in seen.faces.iter_mut().enumerate() {
            if self.persons.contains_key(&face.who) { theirs.entry(face.who).or_default().push((at, i)); } else { face.who = 0; }
        } }
        for (who, places) in theirs {
            let looks: Vec<Look> = places.iter().map(|&(at, i)| self.seen[at].faces[i].face.look).collect();
            // It only put those together of which at least two were this much alike. If there are several such parts, the user did that, and all of them are right.
            let mut left: Vec<usize> = (0..places.len()).collect();
            while let Some(first) = left.pop() {
                let (mut part, mut next) = (vec![first], 0);
                while next < part.len() {
                    let look = &looks[part[next]];
                    left.retain(|&other| { let is_far = look.like(&looks[other]) < strict(0.4); if !is_far { part.push(other); } is_far });
                    next += 1;
                }
                let groups = put_together(part.iter().map(|&n| { let mut one = Group::new(None); one.members.push(n); one.add(&looks[n]); one }).collect(), strict);
                let most = groups.iter().map(|group| group.faces).max().unwrap_or(0);
                for group in groups.iter().filter(|group| most > 1 && group.faces < most && group.faces * 7 < part.len()) { for &n in &group.members {
                    let (at, i) = places[n];
                    (self.seen[at].faces[i].who, self.seen[at].faces[i].was) = (0, who);
                } }
            }
        }
    }
}

/// A path, the folder it is in, the one above that, and so on.
fn upwards(key: &str) -> impl Iterator<Item = &str> { std::iter::successors(Some(key), |place| place.rfind('\\').map(|end| &place[..end])) }

fn cover_of(seen: &Seen, face: &Face) -> Cover { Cover { path: seen.path.clone(), turn: seen.turn, cut: Cut::Face { place: [face.x, face.y, face.w, face.h], alone: seen.faces.len() == 1 } } }

// ---- What is written down about a cover ----

/// Exact enough for every photo, and easy to read.
fn part(part: f32) -> Json { Json::Whole((part * 100_000.0).round() as i64) }

fn chosen_from(cover: &Json) -> Option<Chosen> {
    let part = |name| Some(cover.get(name).whole()? as f32 / 100_000.0);
    Some(Chosen { path: cover.get("Photo").text()?.to_owned(), turn: (cover.get("Turn").whole()? & 3) as u8, frame: Frame { x: part("X")?, y: part("Y")?, zoom: part("Zoom")? } })
}

// ---- The file with the faces ----

fn look_from(text: &str) -> Option<Look> {
    if text.len() != 256 || !text.is_ascii() { return None; }
    let mut look = [0i8; 128];
    for (at, part) in look.iter_mut().enumerate() { *part = u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).ok()? as i8; }
    Some(Look(look))
}

fn pack(seen: &[Seen], fresh: usize) -> Vec<u8> {
    let mut data = BEGIN.to_vec();
    data.extend((fresh as u32).to_le_bytes());
    data.extend((seen.len() as u32).to_le_bytes());
    for one in seen {
        data.extend((one.path.len() as u16).to_le_bytes());
        data.extend(one.path.as_bytes());
        data.extend(one.size.to_le_bytes());
        data.extend(one.modified.to_le_bytes());
        data.extend([one.turn | if one.old { OLD } else { 0 }, one.faces.len().min(255) as u8]);
        for Known { face, who, was, not } in one.faces.iter().take(255) {
            for part in [face.x, face.y, face.w, face.h, face.good] { data.extend(part.to_le_bytes()); }
            data.extend(who.to_le_bytes());
            data.extend(was.to_le_bytes());
            data.push(not.len().min(255) as u8);
            for not in not.iter().take(255) { data.extend(not.to_le_bytes()); }
            data.extend(face.look.0.map(|part| part as u8));
        }
    }
    data
}

/// Beside how a photo is turned: that an older version looked at it.
const OLD: u8 = 0x80;

/// None if anything in it isn't as it was written.
fn unpack(data: &[u8]) -> Option<(Vec<Seen>, usize)> {
    struct Reader<'a>(&'a [u8]);
    impl<'a> Reader<'a> {
        fn take(&mut self, count: usize) -> Option<&'a [u8]> { let (first, rest) = self.0.split_at_checked(count)?; self.0 = rest; Some(first) }
        fn four(&mut self) -> Option<[u8; 4]> { self.take(4)?.try_into().ok() }
        fn eight(&mut self) -> Option<[u8; 8]> { self.take(8)?.try_into().ok() }
        fn part(&mut self) -> Option<f32> { self.four().map(f32::from_le_bytes).filter(|part| part.is_finite()) }
    }
    let (first, data) = match data.strip_prefix(BEGIN_1) { Some(data) => (true, data), None => (false, data.strip_prefix(BEGIN)?) };
    let mut from = Reader(data);
    let fresh = if first { 0 } else { u32::from_le_bytes(from.four()?) as usize };
    let count = u32::from_le_bytes(from.four()?) as usize;
    let mut all = Vec::with_capacity(count.min(data.len() / 20));
    for _ in 0..count {
        let length = u16::from_le_bytes(from.take(2)?.try_into().ok()?) as usize;
        let path = str::from_utf8(from.take(length)?).ok()?.to_owned();
        let (size, modified) = (u64::from_le_bytes(from.eight()?), Ticks::from_le_bytes(from.eight()?));
        let &[turn, count] = from.take(2)? else { return None };
        let mut faces = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let (x, y, w, h, good) = (from.part()?, from.part()?, from.part()?, from.part()?, from.part()?);
            let who = u32::from_le_bytes(from.four()?);
            let was = if first { 0 } else { u32::from_le_bytes(from.four()?) };
            let not = (0..from.take(1)?[0]).map(|_| from.four().map(u32::from_le_bytes)).collect::<Option<Vec<Who>>>()?;
            let mut look = [0i8; 128];
            for (to, from) in look.iter_mut().zip(from.take(128)?) { *to = *from as i8; }
            faces.push(Known { face: Face { x, y, w, h, look: Look(look), good: if first { 0.0 } else { good } }, who, was, not });
        }
        // Where the first version found nobody, there still is nobody.
        all.push(Seen { key: key(&path), path, size, modified, turn: turn % 4, old: if first { !faces.is_empty() } else { turn & OLD != 0 }, faces });
    }
    from.0.is_empty().then_some((all, fresh))
}

// ---- Going through the photos ----

/// How far that is. Trouble is why it can't be done.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Progress { pub done: usize, pub all: usize, pub over: bool, pub trouble: Option<String> }

/// Everything that is needed to look for faces.
pub struct Search { pub people: Arc<People>, pub turns: Arc<Marks>, pub veil: Veil, pub networks: String, pub stop: Arc<AtomicBool>, pub post: Post }

impl Search {
    /// Looks at every photo that is new or was changed, beside everything else and without getting in its way.
    pub fn begin(self) { std::thread::spawn(move || { let (which, post) = (self.stop.clone(), self.post.clone()); let end = self.run(); post.send(Message::Faces(which, end)); }); }

    fn run(self) -> Progress {
        let end = |done, all, trouble: Option<String>| Progress { done, all, over: true, trouble };
        { let mut inner = self.people.inner(); if !self.people.hold(&mut inner) { return end(0, 0, Some(ELSEWHERE.into())); } inner.searches += 1; }
        // Other windows may have the files again afterwards.
        struct Done<'a>(&'a People);
        impl Drop for Done<'_> { fn drop(&mut self) { self.0.save(); let mut inner = self.0.inner(); inner.searches -= 1; if inner.searches == 0 { inner.hold = None; } } }
        let _done = Done(&self.people);
        let folders = self.people.folders();
        let (mut files, mut unread): (Vec<(MediaFile, u8)>, Vec<String>) = Default::default();
        for (at, folder) in folders.iter().enumerate() {
            // One inside another one is looked through with it.
            if self.veil.covers(folder) || folders.iter().enumerate().any(|(i, other)| is_inside(folder, other) || (i < at && is_same(folder, other))) { continue; }
            let Ok(found) = media::list_deep(folder, &self.veil, &self.stop, &|_| {}) else { unread.push(folder.clone()); continue };
            files.extend(found.shots.iter().filter(|shot| !matches!(shot[0].kind, Kind::Video | Kind::None) && !shot[0].online && shot[0].size >= LEAST_BYTES).map(|shot| (shot[0].clone(), self.turns.turn_of(shot))));
        }
        // What is listed isn't all there is if somebody stopped it.
        if self.stop.load(Ordering::Relaxed) { return end(0, 0, None); }
        let count = files.len();
        let left = self.people.tidy(files, &unread);
        let is_older = self.people.inner().seen.iter().any(|seen| seen.old);
        let known = count - left.len();
        self.post.send(Message::Faces(self.stop.clone(), Progress { done: known, all: count, over: false, trouble: None }));
        let (next, done, said) = (AtomicUsize::new(0), AtomicUsize::new(0), Mutex::new(Instant::now()));
        let (trouble, settling) = (Mutex::new(None), Mutex::new(()));
        let work = || {
            use kit::windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
            use kit::windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST};
            // SAFETY: plain calls about this thread.
            unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST); }
            let finder = match Finder::open(&self.networks) { Ok(finder) => finder, Err(error) => { *trouble.lock().unwrap() = Some(error.message()); return; } };
            while let Some((file, turn)) = left.get(next.fetch_add(1, Ordering::Relaxed)) {
                if self.stop.load(Ordering::Relaxed) { return; }
                let faces = crate::desk::careful(|| pictures::upright(file, *turn, crate::faces::SIDE).and_then(|photo| finder.faces(&photo).ok())).flatten();
                self.people.add(file, *turn, faces.unwrap_or_default());
                let now = done.fetch_add(1, Ordering::Relaxed) + 1;
                // Now and then there is enough new to compare everybody again. One thread does that while the others go on.
                if now % 50 == 0 && let Ok(_one) = settling.try_lock() && self.people.is_due(100, 4) { self.people.settle(); }
                let mut said = said.lock().unwrap();
                if said.elapsed() > Duration::from_millis(700) { *said = Instant::now(); self.post.send(Message::Faces(self.stop.clone(), Progress { done: known + now, all: count, over: false, trouble: None })); }
            }
        };
        let threads = std::thread::available_parallelism().map_or(1, |all| all.get() / 5).clamp(1, 3).min(left.len());
        std::thread::scope(|scope| for _ in 0..threads { scope.spawn(work); });
        if let Some(error) = trouble.into_inner().ok().flatten() && done.load(Ordering::Relaxed) == 0 {
            log(&self.people.data, &format!("Looking for faces isn't possible: {error}"));
            return end(known, count, Some("Faces can't be recognized on this PC. This needs Windows 10, version 1809 or newer, and all files of Gallery+. Installing it again may help.".into()));
        }
        // A few new ones were already put where they belong.
        if !self.stop.load(Ordering::Relaxed) && (is_older || self.people.is_due(1, 50)) { self.people.settle(); }
        end(known + done.load(Ordering::Relaxed), count, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::{Random, put, scratch};

    /// A look that is this much like another one.
    fn near(random: &mut Random, one: &[f32; 128], alike: f32) -> [f32; 128] {
        let any: [f32; 128] = std::array::from_fn(|_| random.next(2001) as f32 / 1000.0 - 1.0);
        let length = |all: &[f32; 128]| all.iter().map(|part| part * part).sum::<f32>().sqrt();
        let (a, b) = (length(one).max(1e-6), length(&any));
        std::array::from_fn(|i| one[i] / a * alike + any[i] / b * (1.0 - alike * alike).sqrt())
    }

    fn face(look: &[f32; 128], x: f32) -> Face { Face { x, y: 0.2, w: 0.1, h: 0.15, look: Look::of(look), good: 1.5 } }

    #[test]
    fn faces_are_put_together() {
        let work = scratch("people");
        let mut random = Random(5);
        let nobody = [0.0; 128];
        let who: Vec<[f32; 128]> = (0..12).map(|_| near(&mut random, &nobody, 0.0)).collect();
        let people = People::open(&work);
        people.turn_on(vec![join(&work, "photos")]).unwrap();
        // As a search does while it adds photos.
        assert!(people.hold(&mut people.inner()));
        // Real photos of one person are about 0.55 alike, so each is 0.75 like the middle of them.
        let mut truth = Vec::new();
        for i in 0..180 {
            let mut here: Vec<usize> = vec![random.next(12), random.next(12)];
            here.dedup();
            let path = put(&work, &format!("photos\\{i}.jpg"), None, None);
            let faces: Vec<Face> = here.iter().enumerate().map(|(at, &one)| face(&near(&mut random, &who[one], 0.75), at as f32 * 0.4)).collect();
            people.add(&media::describe(&path).unwrap(), 0, faces);
            truth.push((path, here));
        }
        people.settle();
        let shown = people.shown(&Veil::default());
        assert_eq!(shown.len(), 12, "{:?}", shown.iter().map(|one| one.photos).collect::<Vec<_>>());
        for one in &shown {
            let photos = people.photos_of(one.who, &Veil::default());
            let owner = (0..12).max_by_key(|&owner| truth.iter().filter(|(path, here)| here.contains(&owner) && photos.contains(path)).count()).unwrap();
            assert!(truth.iter().all(|(path, here)| here.contains(&owner) == photos.contains(path)), "a person has all of their photos, and no others");
        }

        // Names, and what the user knows better
        let (one, other) = (shown[0].who, shown[1].who);
        people.rename(one, " Ayşe ").unwrap();
        assert_eq!((people.name_of(one).as_deref(), people.called("AYŞE", other), people.called("Ayşe", one)), (Some("Ayşe"), Some(one), None));
        let before = people.photos_of(one, &Veil::default());
        let change = people.leave(one, &before[..1]).unwrap();
        assert_eq!(people.photos_of(one, &Veil::default()), before[1..]);
        people.settle();
        assert!(!people.photos_of(one, &Veil::default()).contains(&before[0]), "it doesn't come back by itself");
        people.take_back(change).unwrap();
        assert_eq!(people.photos_of(one, &Veil::default()), before);
        let both = people.photos_of(other, &Veil::default()).len();
        let change = people.join(other, one).unwrap();
        assert!(!people.is_there(other) && people.photos_of(one, &Veil::default()).len() > both);
        people.take_back(change).unwrap();
        assert_eq!((people.photos_of(one, &Veil::default()).len(), people.photos_of(other, &Veil::default()).len()), (before.len(), both));
        people.hide(other, true).unwrap();
        people.rename(other, "Can").unwrap();
        people.rename(other, "").unwrap();
        assert!(people.is_hidden(other) && people.name_of(other).is_none());

        // The newest photo stands for somebody, unless the user chose another one.
        let cover = |who: Who, veil: &Veil| people.shown(veil).into_iter().find(|one| one.who == who).unwrap().cover;
        let newest = |people: &People| { let inner = people.inner(); inner.seen.iter().filter(|seen| seen.faces.iter().any(|face| face.who == one)).max_by_key(|seen| (seen.modified, seen.key.clone())).unwrap().path.clone() };
        assert_eq!(cover(one, &Veil::default()).path, newest(&people));
        assert!(matches!(cover(one, &Veil::default()).cut, Cut::Face { .. }));
        let older = before.iter().filter(|path| **path != newest(&people)).nth(6).unwrap().clone();
        let frame = Frame { x: 0.25, y: 0.5, zoom: 2.0 };
        people.choose_cover(one, Some((older.clone(), 3, frame))).unwrap();
        assert_eq!(cover(one, &Veil::default()), Cover { path: older.clone(), turn: 0, cut: Cut::Chosen(frame.turned(1)) }, "it goes along when the photo is turned");
        assert_eq!(cover(one, &Veil { hidden: vec![key(&older)], ..Default::default() }).path, newest(&people), "a hidden photo isn't shown here, either");
        let change = people.leave(one, &[older.clone()]).unwrap();
        assert_eq!(cover(one, &Veil::default()).path, newest(&people), "nor one with somebody else in it");
        people.take_back(change).unwrap();

        // Another window has to wait while this one works, and finds everything afterwards.
        people.save();
        let second = People::open(&work);
        assert_eq!(second.shown(&Veil::default()), people.shown(&Veil::default()));
        assert!(second.rename(other, "Can").is_err());
        people.inner().hold = None;
        second.rename(other, "Can").unwrap();
        people.look_again();
        assert_eq!(people.name_of(other).as_deref(), Some("Can"));
        drop((people, second));
        let people = People::open(&work);
        assert!(people.is_on() && people.name_of(other).as_deref() == Some("Can") && people.is_hidden(other));

        // Photos that move, go, are behind the PIN, or were moved by another program
        assert!(people.hold(&mut people.inner()));
        let (from, to) = (join(&work, "photos"), join(&work, "elsewhere"));
        std::fs::rename(&from, &to).unwrap();
        people.moved(&[(from.clone(), to.clone())]);
        assert!(people.photos_of(one, &Veil::default()).iter().all(|path| is_inside(path, &to)));
        let chosen = |people: &People| people.inner().persons[&one].cover.as_ref().map(|cover| cover.path.clone());
        assert_eq!(chosen(&people), Some(join(&to, media::name_of(&older))), "the cover image is still the same photo");
        assert!(people.shown(&Veil { secure: vec![key(&to)], ..Default::default() }).is_empty());
        let list = |folder: &str| -> Vec<(MediaFile, u8)> { media::files(folder).unwrap().into_iter().map(|file| (file, 0)).collect() };
        assert!(people.tidy(list(&to), &[]).is_empty(), "nothing is looked at twice");
        // Some that were taken in a row are as large and as old as each other.
        std::fs::rename(&to, &from).unwrap();
        for seen in &mut people.inner().seen { seen.modified = 7; }
        assert!(people.tidy(list(&from).into_iter().map(|(file, turn)| (MediaFile { modified: 7, ..file }, turn)).collect(), &[]).is_empty(), "not even after another program moved it");
        for (file, _) in list(&from) { let mut inner = people.inner(); let at = inner.by_key[&key(&file.path)]; inner.seen[at].modified = file.modified; }
        assert_eq!({ let mut now = people.photos_of(one, &Veil::default()); now.sort(); now }, { let mut all = before.clone(); all.sort(); all });
        assert_eq!(people.photos_of(one, &Veil::default()).len(), before.len());
        assert_eq!(chosen(&people).as_ref(), Some(&older));
        std::fs::write(&before[1], b"another photo").unwrap();
        assert_eq!(people.tidy(list(&from), &[]).len(), 1, "one that was changed is looked at again");
        people.removed(&before[2..3]);
        assert_eq!(people.photos_of(one, &Veil::default()).len(), before.len() - 2);
        assert!(people.tidy(Vec::new(), &[from.clone()]).is_empty() && people.photos_of(one, &Veil::default()).len() == before.len() - 2, "a folder that can't be read right now keeps its people");
        people.removed(&[older.clone()]);
        assert_eq!(chosen(&people), None);
        people.save();
        drop(people);

        // Without the file with the faces, those with names are known again. A damaged one doesn't stop anything.
        std::fs::write(join(&work, FACES), b"Gallery+ faces 1\nrubbish").unwrap();
        let people = People::open(&work);
        assert!(people.hold(&mut people.inner()));
        assert!(people.count() == 0 && people.name_of(one).as_deref() == Some("Ayşe"));
        let index = truth.iter().find(|(path, _)| *path == before[3]).unwrap();
        let ayse = index.1.iter().copied().max_by_key(|&owner| truth.iter().filter(|(path, here)| here.contains(&owner) && before.contains(path)).count()).unwrap();
        for path in &before[3..6] { people.add(&media::describe(path).unwrap(), 0, vec![face(&near(&mut random, &who[ayse], 0.75), 0.1)]); }
        assert_eq!(people.photos_of(one, &Veil::default()).len(), 3);
        people.turn_off().unwrap();
        assert!(!people.is_on() && !exists(&join(&work, FACES)) && !exists(&join(&work, NAMES)) && people.shown(&Veil::default()).is_empty());
    }

    #[test]
    fn only_clear_faces_say_who_there_is() {
        let work = scratch("people-unclear");
        let mut random = Random(21);
        let (one, other, light) = (near(&mut random, &[0.0; 128], 0.0), near(&mut random, &[0.0; 128], 0.0), near(&mut random, &[0.0; 128], 0.0));
        let people = People::open(&work);
        people.turn_on(vec![work.clone()]).unwrap();
        assert!(people.hold(&mut people.inner()));
        let mut count = 0;
        let mut add = |look: [f32; 128], good: f32| {
            count += 1;
            let path = put(&work, &format!("{count}.jpg"), None, None);
            people.add(&media::describe(&path).unwrap(), 0, vec![Face { good, ..face(&look, 0.1) }]);
            path
        };
        // Blurred ones in the same light are very much alike, whoever they are.
        for _ in 0..8 { add(near(&mut random, &light, 0.9), 0.6); }
        for _ in 0..10 { add(near(&mut random, &one, 0.75), 1.5); add(near(&mut random, &other, 0.75), 1.5); }
        let blurred = add(near(&mut random, &one, 0.7), 0.6);
        for _ in 0..2 {
            let shown = people.shown(&Veil::default());
            assert_eq!(shown.iter().map(|one| one.photos).collect::<Vec<_>>(), [11, 10]);
            assert!(people.photos_of(shown[0].who, &Veil::default()).contains(&blurred));
            people.settle();
        }
    }

    #[test]
    fn what_an_older_version_mixed_up_is_sorted_out() {
        let work = scratch("people-older");
        let mut random = Random(33);
        let who: Vec<[f32; 128]> = (0..3).map(|_| near(&mut random, &[0.0; 128], 0.0)).collect();
        // Three photos show things that aren't faces, which the user hid.
        let thing = near(&mut random, &[0.0; 128], 0.0);
        let (mut all, mut looks): (Vec<Seen>, Vec<[f32; 128]>) = Default::default();
        for i in 0..37 {
            let (theirs, look) = match i {
                0 | 2 => (4, near(&mut random, &who[0], 0.65)),
                1..20 => (4, near(&mut random, &who[0], 0.75)),
                // The user said that this is Ada, too, although nobody else would think so.
                20 | 21 => (4, near(&mut random, &who[1], 0.75)),
                22..30 => (5, near(&mut random, &who[2], 0.75)),
                30 => (0, thing),
                31..34 => (6, near(&mut random, &thing, 0.75)),
                // Two of somebody else that only look like a single photo of Ada each, and Ada from the side
                34 | 35 => { let other = near(&mut random, &thing.map(|part| -part), 0.9); (4, std::array::from_fn(|n| looks[(i - 34) * 2][n] * 0.42 + other[n] * 0.908)) }
                _ => (4, near(&mut random, &looks[5], 0.55)),
            };
            looks.push(look);
            let path = put(&work, &format!("{i}.jpg"), None, None);
            let file = media::describe(&path).unwrap();
            let faces = if theirs == 0 { Vec::new() } else { vec![Known { face: Face { good: 0.4, ..face(&look, 0.1) }, who: theirs, was: 0, not: if i == 25 { vec![4] } else { Vec::new() } }] };
            all.push(Seen { path: path.clone(), key: key(&path), size: file.size, modified: file.modified, turn: 0, old: false, faces });
        }
        // As the first version wrote it
        let mut first = [BEGIN_1, &(all.len() as u32).to_le_bytes()].concat();
        for one in &all {
            first.extend([&(one.path.len() as u16).to_le_bytes(), one.path.as_bytes(), &one.size.to_le_bytes(), &one.modified.to_le_bytes(), &[0, one.faces.len() as u8]].concat());
            for Known { face, who, not, .. } in &one.faces {
                for part in [face.x, face.y, face.w, face.h, face.good] { first.extend(part.to_le_bytes()); }
                first.extend(who.to_le_bytes());
                first.push(not.len() as u8);
                for not in not { first.extend(not.to_le_bytes()); }
                first.extend(face.look.0.map(|part| part as u8));
            }
        }
        std::fs::write(join(&work, FACES), &first).unwrap();
        std::fs::write(join(&work, NAMES), r#"{"On": true, "Folders": [], "People": [{"Id": 4, "Name": "Ada", "Hidden": false}, {"Id": 6, "Hidden": true}]}"#).unwrap();

        let people = People::open(&work);
        assert!(people.hold(&mut people.inner()));
        let theirs = people.photos_of(4, &Veil::default());
        assert_eq!((0..37).filter(|&i| theirs.contains(&all[i].path)).collect::<Vec<_>>(), (0..22).collect::<Vec<_>>(), "Ada is still there, without those that aren't sure");
        assert_eq!(people.shown(&Veil::default()).iter().map(|one| (one.who, one.hidden)).collect::<Vec<_>>(), [(4, false), (6, true)]);
        // Every photo with a face is looked at once more, and only once.
        let list = || all.iter().map(|seen| (media::describe(&seen.path).unwrap(), 0)).collect::<Vec<(MediaFile, u8)>>();
        let left = people.tidy(list(), &[]);
        assert_eq!(left.len(), 36);
        let look = |people: &People, (file, turn): &(MediaFile, u8)| {
            let one = &all.iter().find(|seen| seen.path == file.path).unwrap().faces[0];
            // One of Ada's isn't found any more.
            people.add(file, *turn, if one.who == 6 || file.path == all[1].path { Vec::new() } else { vec![Face { good: if file.path == all[36].path { 0.9 } else { 1.5 }, ..one.face.clone() }] });
        };
        for one in left.iter().filter(|(file, _)| all.iter().any(|seen| seen.path == file.path && seen.faces.iter().all(|face| face.who != 6))).take(12) { look(&people, one); }
        people.save();
        drop(people);
        let people = People::open(&work);
        assert!(people.hold(&mut people.inner()));
        let left = people.tidy(list(), &[]);
        assert_eq!(left.len(), 24, "it goes on where it was");
        // Nor does one that isn't clear become one of the things that are still there.
        let blurred = put(&work, "blurred.jpg", None, None);
        people.add(&media::describe(&blurred).unwrap(), 0, vec![Face { good: 0.6, ..face(&near(&mut random, &thing, 0.75), 0.1) }]);
        people.settle();
        assert_eq!(people.photos_of(6, &Veil::default()).len(), 3);
        people.removed(&[blurred]);
        assert!(people.inner().persons[&6].look.is_some());
        for one in &left { look(&people, one); }
        assert!(people.inner().persons[&6].look.is_none(), "nobody is taken for a thing");
        people.settle();
        assert!(people.tidy(list(), &[]).is_empty());
        assert_eq!(people.shown(&Veil::default()).iter().map(|one| (one.name.clone(), one.photos)).collect::<Vec<_>>(), [(Some("Ada".to_owned()), 23), (None, 8)]);
        let theirs = people.photos_of(4, &Veil::default());
        assert!((0..22).chain([36]).all(|i| theirs.contains(&all[i].path)) && !theirs.contains(&all[34].path) && !theirs.contains(&all[35].path));
        assert_eq!(people.inner().seen.iter().flat_map(|seen| &seen.faces).filter(|face| face.not == [4]).count(), 1, "what the user said about a photo is still known");
        // The way back, until everybody is forgotten
        assert_eq!(std::fs::read(join(&work, "faces.bin.older")).unwrap(), first);
        assert!(std::fs::read_to_string(join(&work, "people.json.older")).unwrap().contains("Ada"));
        people.turn_off().unwrap();
        assert!(!exists(&join(&work, "faces.bin.older")) && !exists(&join(&work, "people.json.older")));
    }

    /// Looks at the photos of a list again and tells how long that takes: GALLERY_FACES is a folder with a copy of the app's files.
    #[test]
    #[ignore]
    fn measure() {
        let work = std::env::var("GALLERY_FACES").unwrap();
        let people = People::open(&work);
        assert!(people.hold(&mut people.inner()));
        let left: Vec<(MediaFile, u8)> = people.inner().seen.iter().filter(|seen| seen.old).filter_map(|seen| Some((media::describe(&seen.path).ok()?, seen.turn))).collect();
        println!("{} photos, {} of them with somebody the user named", left.len(), people.shown(&Veil::default()).iter().map(|one| one.photos).sum::<usize>());
        let (next, start) = (AtomicUsize::new(0), Instant::now());
        std::thread::scope(|scope| for _ in 0..10 { scope.spawn(|| {
            kit::system::start_com();
            let finder = Finder::open(&join(env!("CARGO_MANIFEST_DIR"), "..\\models")).unwrap();
            while let Some((file, turn)) = left.get(next.fetch_add(1, Ordering::Relaxed)) {
                let faces = pictures::upright(file, *turn, crate::faces::SIDE).and_then(|photo| finder.faces(&photo).ok()).unwrap_or_default();
                people.add(file, *turn, faces);
            }
        }); });
        println!("looked at in {:.0?}", start.elapsed());
        let count = |people: &People| people.shown(&Veil::default()).iter().map(|one| one.photos).collect::<Vec<_>>();
        println!("one after the other: {:?}", count(&people));
        let start = Instant::now();
        people.settle();
        println!("compared in {:.1?}: {:?}", start.elapsed(), count(&people));
        people.save();
    }

    #[test]
    fn the_file_is_read_as_it_was_written() {
        let mut random = Random(9);
        let looks: Vec<[f32; 128]> = (0..3).map(|_| near(&mut random, &[0.0; 128], 0.0)).collect();
        let all: Vec<Seen> = (0..3).map(|i| Seen { path: format!("C:\\ışık\\{i}.jpg"), key: key(&format!("C:\\ışık\\{i}.jpg")), size: 1 << 40, modified: -5, turn: i as u8, old: i == 1, faces: (0..i).map(|n| Known { face: face(&looks[n], 0.5), who: 7 + n as u32, was: n as u32, not: vec![1; n] }).collect() }).collect();
        let data = pack(&all, 17);
        assert_eq!(unpack(&data).unwrap(), (all, 17));
        for end in 0..data.len() { assert!(unpack(&data[..end]).is_none(), "cut off at {end}"); }
        for _ in 0..3000 { let mut wrong = data.clone(); let at = random.next(wrong.len()); wrong[at] = random.next(256) as u8; let _ = unpack(&wrong); }
        let look = Look::of(&looks[0]);
        assert_eq!(look_from(&look.0.iter().map(|part| format!("{:02x}", *part as u8)).collect::<String>()), Some(look));
        assert!((look.like(&look) - 1.0).abs() < 0.01 && look.like(&Look::of(&looks[1])).abs() < 0.35);
    }
}
