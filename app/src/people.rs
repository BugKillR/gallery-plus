//! Who is in which photo. Faces that look alike belong to the same person, and the user can say who that is.
//! All of it is found out on this PC, kept there in two files of the app, and never leaves it. The photos themselves aren't changed.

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
/// How much faces have to be alike to be of one person: one face and another one, a face and somebody who is known better, and two groups of faces.
const ALONE: f32 = 0.50;
const KNOWN: f32 = 0.45;
const GROUPS: f32 = 0.40;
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

/// A face, whose it is, and whose it isn't because the user said so.
#[derive(Clone, PartialEq, Debug)]
struct Known { face: Face, who: Who, not: Vec<Who> }

/// A photo that was looked at.
#[derive(Clone, PartialEq, Debug)]
struct Seen { path: String, key: String, size: u64, modified: Ticks, turn: u8, faces: Vec<Known> }

/// What the user changed, so that it can be taken back.
#[derive(Default, Debug)]
pub struct Change { faces: Vec<(String, usize, Who, Vec<Who>)>, person: Option<(Who, Person)> }

#[derive(Default)]
struct Inner {
    read: bool, on: bool, folders: Vec<String>, persons: BTreeMap<Who, Person>, seen: Vec<Seen>, by_key: HashMap<String, usize>, next: Who,
    /// Held open while this window works with the files. Another window has to leave them alone until then.
    hold: Option<File>, searches: usize, changed: bool, saved: Option<Instant>,
    /// Counts what the user changed, and remembers who turned out to be somebody else.
    said: usize, became: HashMap<Who, Who>,
}

pub struct People {
    data: String, inner: Mutex<Inner>,
    /// Drawn faces are all much more alike than real ones, so the checks ask for more. 1 for real ones.
    pub strict: f32,
}

const ELSEWHERE: &str = "Another window of Gallery+ is looking for people right now. Close that one first.";
const FACES: &str = "faces.bin";
const NAMES: &str = "people.json";
const BEGIN: &[u8] = b"Gallery+ faces 1\n";

impl People {
    pub fn open(data: &str) -> People { People { data: data.to_owned(), inner: Default::default(), strict: 1.0 } }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        let mut inner = self.inner.lock().unwrap_or_else(|broken| broken.into_inner());
        if !inner.read { self.read(&mut inner); }
        inner
    }

    fn enough(&self, alike: f32) -> f32 { 1.0 - (1.0 - alike) * self.strict }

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
        inner.seen = match std::fs::read(join(&self.data, FACES)) {
            Ok(data) => unpack(&data).unwrap_or_else(|| { log(&self.data, "The faces that were found can't be read, so they are looked for again."); Vec::new() }),
            Err(_) => Vec::new(),
        };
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
        std::fs::write(&fresh, pack(&inner.seen))?;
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
        Ok(())
    }

    /// Who this is now. Two that seemed to be different may have turned out to be the same person.
    pub fn now(&self, mut who: Who) -> Who { let inner = self.inner(); while let Some(&next) = inner.became.get(&who) { who = next; } who }

    /// Everybody who is in enough photos or has a name, those in the most photos first.
    pub fn shown(&self, veil: &Veil) -> Vec<Shown> {
        let inner = self.inner();
        struct One<'a> { photos: usize, last: usize, newest: (&'a Seen, &'a Face) }
        let mut all: HashMap<Who, One> = HashMap::new();
        for (at, seen) in inner.seen.iter().enumerate() {
            if veil.covers_key(&seen.key) { continue; }
            for Known { face, who, .. } in &seen.faces {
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
        shown.sort_by_key(|one| (std::cmp::Reverse(one.photos), one.who));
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
            for seen in &mut inner.seen { for (at, face) in seen.faces.iter_mut().enumerate() {
                if face.who != from && !(face.who == into && face.not.contains(&from)) { continue; }
                change.faces.push((seen.key.clone(), at, face.who, face.not.clone()));
                face.who = into;
                face.not.retain(|not| *not != into && *not != from);
            } }
            change
        })
    }

    /// This isn't who it was taken for in these photos. Whoever else it may be is looked for right away.
    pub fn leave(&self, who: Who, paths: &[String]) -> io::Result<Change> {
        let alike = |alike| self.enough(alike);
        self.change(|inner| {
            let mut change = Change::default();
            for path in paths {
                let Some(&at) = inner.by_key.get(&key(path)) else { continue };
                for face in 0..inner.seen[at].faces.len() {
                    let place = inner.seen[at].key.clone();
                    let one = &mut inner.seen[at].faces[face];
                    if one.who != who { continue; }
                    change.faces.push((place, face, who, one.not.clone()));
                    one.not.push(who);
                    one.who = 0;
                    let (look, not) = (one.face.look, one.not.clone());
                    let taken: Vec<Who> = inner.seen[at].faces.iter().map(|face| face.who).chain(not).collect();
                    let now = inner.whose(&look, &taken, &alike);
                    inner.seen[at].faces[face].who = now;
                }
            }
            change
        })
    }

    pub fn take_back(&self, change: Change) -> io::Result<()> {
        self.change(|inner| {
            for (key, face, who, not) in change.faces { if let Some(&at) = inner.by_key.get(&key) && let Some(face) = inner.seen[at].faces.get_mut(face) { (face.who, face.not) = (who, not); } }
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
            if before.get(&place).is_some_and(|known| known.size == file.size && known.modified == file.modified && known.turn == turn) { seen.extend(before.remove(&place)); }
            else { before.remove(&place); left.push((file, turn)); }
        }
        // Another program may have moved or renamed some. They are the same if they are as large and as old, and gone from their old place.
        let mut gone: HashMap<(u64, Ticks), Vec<String>> = HashMap::new();
        for one in before.values() { gone.entry((one.size, one.modified)).or_default().push(one.key.clone()); }
        let mut now: HashMap<String, String> = HashMap::new();
        left.retain(|(file, turn)| {
            let Some(alike) = gone.get_mut(&(file.size, file.modified)) else { return true };
            let Some(at) = alike.iter().position(|old| before.get(old).is_some_and(|old| old.turn == *turn && !exists(&old.path))) else { return true };
            let Some(one) = before.remove(&alike.swap_remove(at)) else { return true };
            now.insert(one.key.clone(), file.path.clone());
            seen.push(Seen { path: file.path.clone(), key: key(&file.path), ..one });
            false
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
        let mut known: Vec<Known> = Vec::with_capacity(faces.len());
        for face in faces {
            // Nobody is in a photo twice.
            let taken: Vec<Who> = known.iter().map(|face| face.who).collect();
            let who = inner.whose(&face.look, &taken, &|alike| self.enough(alike));
            known.push(Known { face, who, not: Vec::new() });
        }
        let seen = Seen { path: file.path.clone(), key: key(&file.path), size: file.size, modified: file.modified, turn, faces: known };
        match inner.by_key.get(&seen.key) {
            Some(&at) => inner.seen[at] = seen,
            None => { let at = inner.seen.len(); inner.by_key.insert(seen.key.clone(), at); inner.seen.push(seen); }
        }
        inner.changed = true;
        if inner.saved.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(20) && let Err(error) = self.write(&mut inner) { log(&self.data, &format!("Saving the people failed: {error}")); inner.saved = Some(Instant::now()); }
    }

    /// Puts groups together that turn out to be the same person, now that there is more to compare.
    fn join_alike(&self) {
        struct Group { who: Who, sum: [f32; 128], faces: usize, photos: HashSet<usize>, not: Vec<Who>, said: bool }
        let inner = self.inner();
        let mut groups: BTreeMap<Who, Group> = BTreeMap::new();
        for (at, seen) in inner.seen.iter().enumerate() { for face in &seen.faces {
            let group = groups.entry(face.who).or_insert_with(|| Group { who: face.who, sum: [0.0; 128], faces: 0, photos: HashSet::new(), not: Vec::new(), said: inner.persons.contains_key(&face.who) });
            for (sum, part) in group.sum.iter_mut().zip(&face.face.look.0) { *sum += *part as f32 / 300.0; }
            group.faces += 1;
            group.photos.insert(at);
            group.not.extend(&face.not);
        } }
        // Comparing them takes a while, and the window doesn't have to wait for it.
        let said = inner.said;
        drop(inner);
        // The largest first, because they are the surest.
        let mut groups: Vec<Group> = groups.into_values().collect();
        groups.sort_by_key(|group| (std::cmp::Reverse(group.faces), group.who));
        let mut became: HashMap<Who, Who> = HashMap::new();
        let mut at = 0;
        while at < groups.len() && groups[at].faces > 1 {
            let one = &groups[at];
            let best = groups.iter().enumerate().skip(at + 1).filter_map(|(i, other)| {
                let alike = one.sum.iter().zip(&other.sum).map(|(one, other)| one * other).sum::<f32>() / (one.faces * other.faces) as f32;
                let enough = self.enough(if other.faces >= 3 { GROUPS } else { KNOWN });
                // Two people in one photo are two people, and so are two with names.
                let may = alike >= enough && !(one.said && other.said) && !one.not.contains(&other.who) && !other.not.contains(&one.who) && one.photos.is_disjoint(&other.photos);
                may.then_some((alike, i))
            }).max_by(|one, other| one.0.total_cmp(&other.0));
            let Some((_, i)) = best else { at += 1; continue };
            let other = groups.remove(i);
            let one = &mut groups[at];
            // Whoever has a name keeps it.
            let (stays, goes) = if other.said { (other.who, one.who) } else { (one.who, other.who) };
            became.insert(goes, stays);
            one.who = stays;
            one.said |= other.said;
            one.faces += other.faces;
            one.photos.extend(other.photos);
            one.not.extend(other.not);
            for (sum, part) in one.sum.iter_mut().zip(&other.sum) { *sum += part; }
        }
        let mut inner = self.inner();
        if became.is_empty() || inner.said != said { return; }
        let now = |mut who: Who| { while let Some(&next) = became.get(&who) { who = next; } who };
        for face in inner.seen.iter_mut().flat_map(|seen| &mut seen.faces) { face.who = now(face.who); for not in &mut face.not { *not = now(*not); } }
        // Whoever is somebody again isn't anybody else any more. So this never goes round in circles.
        for stays in became.values() { inner.became.remove(stays); }
        inner.became.extend(became);
        inner.changed = true;
    }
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

    /// Whose face this is: that of the person whose faces are the most like it, or of somebody new.
    fn whose(&mut self, look: &Look, taken: &[Who], enough: &dyn Fn(f32) -> f32) -> Who {
        // The three faces of everybody that are the closest.
        let mut close: HashMap<Who, ([f32; 3], usize)> = HashMap::new();
        for face in self.seen.iter().flat_map(|seen| &seen.faces) {
            let alike = look.like(&face.face.look);
            if alike < 0.2 || face.who == 0 { continue; }
            let (best, many) = close.entry(face.who).or_insert(([0.0; 3], 0));
            *many += 1;
            if alike > best[2] { best[2] = alike; best.sort_by(|one, other| other.total_cmp(one)); }
        }
        // Somebody with a name whose photos aren't known, because they were lost or taken away.
        for (who, person) in &self.persons { if let Some(own) = &person.look && !close.contains_key(who) { let alike = own.like(look); close.insert(*who, ([alike; 3], 3)); } }
        let best = close.into_iter().filter(|(who, _)| !taken.contains(who)).filter_map(|(who, (best, many))| {
            let used = many.min(3);
            let alike = best[..used].iter().sum::<f32>() / used as f32;
            (alike >= enough(if many == 1 { ALONE } else { KNOWN })).then_some((alike, who))
        }).max_by(|one, other| one.0.total_cmp(&other.0).then(other.1.cmp(&one.1)));
        best.map_or_else(|| { self.next += 1; self.next - 1 }, |(_, who)| who)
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

fn pack(seen: &[Seen]) -> Vec<u8> {
    let mut data = BEGIN.to_vec();
    data.extend((seen.len() as u32).to_le_bytes());
    for one in seen {
        data.extend((one.path.len() as u16).to_le_bytes());
        data.extend(one.path.as_bytes());
        data.extend(one.size.to_le_bytes());
        data.extend(one.modified.to_le_bytes());
        data.extend([one.turn, one.faces.len().min(255) as u8]);
        for Known { face, who, not } in one.faces.iter().take(255) {
            for part in [face.x, face.y, face.w, face.h, face.good] { data.extend(part.to_le_bytes()); }
            data.extend(who.to_le_bytes());
            data.push(not.len().min(255) as u8);
            for not in not.iter().take(255) { data.extend(not.to_le_bytes()); }
            data.extend(face.look.0.map(|part| part as u8));
        }
    }
    data
}

/// None if anything in it isn't as it was written.
fn unpack(data: &[u8]) -> Option<Vec<Seen>> {
    struct Reader<'a>(&'a [u8]);
    impl<'a> Reader<'a> {
        fn take(&mut self, count: usize) -> Option<&'a [u8]> { let (first, rest) = self.0.split_at_checked(count)?; self.0 = rest; Some(first) }
        fn four(&mut self) -> Option<[u8; 4]> { self.take(4)?.try_into().ok() }
        fn eight(&mut self) -> Option<[u8; 8]> { self.take(8)?.try_into().ok() }
        fn part(&mut self) -> Option<f32> { self.four().map(f32::from_le_bytes).filter(|part| part.is_finite()) }
    }
    let mut from = Reader(data.strip_prefix(BEGIN)?);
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
            let not = (0..from.take(1)?[0]).map(|_| from.four().map(u32::from_le_bytes)).collect::<Option<Vec<Who>>>()?;
            let mut look = [0i8; 128];
            for (to, from) in look.iter_mut().zip(from.take(128)?) { *to = *from as i8; }
            faces.push(Known { face: Face { x, y, w, h, look: Look(look), good }, who, not });
        }
        all.push(Seen { key: key(&path), path, size, modified, turn: turn % 4, faces });
    }
    from.0.is_empty().then_some(all)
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
        let known = count - left.len();
        self.post.send(Message::Faces(self.stop.clone(), Progress { done: known, all: count, over: false, trouble: None }));
        let (next, done, said) = (AtomicUsize::new(0), AtomicUsize::new(0), Mutex::new(Instant::now()));
        let trouble = Mutex::new(None);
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
                // Now and then there is enough new to compare everybody again.
                if now % 400 == 0 { self.people.join_alike(); }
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
        self.people.join_alike();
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

    fn face(look: &[f32; 128], x: f32) -> Face { Face { x, y: 0.2, w: 0.1, h: 0.15, look: Look::of(look), good: 0.8 } }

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
        people.join_alike();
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
        people.join_alike();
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
        std::fs::rename(&to, &from).unwrap();
        assert!(people.tidy(list(&from), &[]).is_empty(), "not even after another program moved it");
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
    fn the_file_is_read_as_it_was_written() {
        let mut random = Random(9);
        let looks: Vec<[f32; 128]> = (0..3).map(|_| near(&mut random, &[0.0; 128], 0.0)).collect();
        let all: Vec<Seen> = (0..3).map(|i| Seen { path: format!("C:\\ışık\\{i}.jpg"), key: key(&format!("C:\\ışık\\{i}.jpg")), size: 1 << 40, modified: -5, turn: i as u8, faces: (0..i).map(|n| Known { face: face(&looks[n], 0.5), who: 7 + n as u32, not: vec![1; n] }).collect() }).collect();
        let data = pack(&all);
        assert_eq!(unpack(&data).unwrap(), all);
        for end in 0..data.len() { assert!(unpack(&data[..end]).is_none(), "cut off at {end}"); }
        for _ in 0..3000 { let mut wrong = data.clone(); let at = random.next(wrong.len()); wrong[at] = random.next(256) as u8; let _ = unpack(&wrong); }
        let look = Look::of(&looks[0]);
        assert_eq!(look_from(&look.0.iter().map(|part| format!("{:02x}", *part as u8)).collect::<String>()), Some(look));
        assert!((look.like(&look) - 1.0).abs() < 0.01 && look.like(&Look::of(&looks[1])).abs() < 0.35);
    }
}
