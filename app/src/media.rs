//! Finds photos, videos and folders on this PC.

use crate::marks::Marks;
use crate::time::Ticks;
use crate::veil::Veil;
use kit::windows::Win32::Storage::FileSystem::*;
use kit::windows::Win32::UI::Shell::StrCmpLogicalW;
use kit::windows::core::HSTRING;
use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::os::windows::fs::{FileTypeExt, MetadataExt};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering as Order};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Kind { None, Jpeg, Heif, Raw, Picture, Video }

/// A photo or video on this PC. `online` means that opening it would download it first, as OneDrive does.
#[derive(Clone, PartialEq, Debug)]
pub struct MediaFile { pub path: String, pub size: u64, pub modified: Ticks, pub online: bool, pub kind: Kind }

/// All files of one press of the shutter, the one shown on screen first.
pub type Shot = Vec<MediaFile>;

#[derive(Clone, PartialEq, Debug)]
pub struct FolderEntry { pub path: String, pub name: String, pub created: Ticks, pub modified: Ticks }

/// What was found in a place. `holds` says for each folder whether there are photos in it, as far as that is known.
#[derive(Default, Debug)]
pub struct Listing { pub folders: Vec<FolderEntry>, pub holds: Vec<Option<bool>>, pub shots: Vec<Shot>, pub missing: usize, pub people: Vec<crate::people::Shown> }

/// A folder at a glance: what its tile shows. Folders without photos don't count.
#[derive(Clone, Default, Debug)]
pub struct Glance { pub photos: usize, pub folders: usize, pub best: Vec<MediaFile> }

impl MediaFile {
    pub fn name(&self) -> &str { name_of(&self.path) }
    pub fn stem(&self) -> &str { split_name(self.name()).0 }
    /// Without the dot.
    pub fn extension(&self) -> &str { split_name(self.name()).1 }
    pub fn folder(&self) -> &str { parent(&self.path).unwrap_or(&self.path) }
}

/// The last part of a path.
pub fn name_of(path: &str) -> &str { let path = path.trim_end_matches('\\'); path.rsplit('\\').next().unwrap_or(path) }

/// The name before the last dot, and what comes after it.
pub fn split_name(name: &str) -> (&str, &str) { name.rsplit_once('.').unwrap_or((name, "")) }

/// The folder something is in. None for a drive.
pub fn parent(path: &str) -> Option<&str> { Path::new(path).parent().and_then(Path::to_str).filter(|parent| !parent.is_empty()) }

pub fn join(folder: &str, name: &str) -> String { format!("{}\\{name}", folder.trim_end_matches('\\')) }

/// A path as Windows compares it: capital letters and a stroke at the end make no difference.
pub fn key(path: &str) -> String { path.trim_end_matches('\\').to_lowercase() }

pub fn is_same(one: &str, other: &str) -> bool { one == other || key(one) == key(other) }

/// Whether a path is somewhere inside a folder.
pub fn is_inside(path: &str, folder: &str) -> bool { let (path, folder) = (path.to_lowercase(), key(folder)); path.len() > folder.len() && path.starts_with(&folder) && path.as_bytes()[folder.len()] == b'\\' && path.len() > folder.len() + 1 }

/// The drive, as in "C:\", or the share of another PC.
pub fn root(path: &str) -> String { Path::new(path).ancestors().last().and_then(Path::to_str).unwrap_or(path).to_owned() }

/// The drive's name as Windows compares it.
pub fn same_drive(one: &str, other: &str) -> bool { is_same(&root(one), &root(other)) }

pub fn is_folder(path: &str) -> bool { Path::new(path).is_dir() }
pub fn is_file(path: &str) -> bool { Path::new(path).is_file() }
pub fn exists(path: &str) -> bool { std::fs::symlink_metadata(path).is_ok() }

pub fn kind_of(name: &str) -> Kind {
    let (_, extension) = split_name(name);
    if extension.is_empty() || extension.len() > 5 { return Kind::None; }
    let mut small = [0u8; 5];
    let small = &mut small[..extension.len()];
    small.copy_from_slice(extension.as_bytes());
    small.make_ascii_lowercase();
    match &*small {
        b"jpg" | b"jpeg" | b"jpe" | b"jfif" => Kind::Jpeg,
        b"hif" | b"heif" | b"heic" => Kind::Heif,
        b"raf" | b"dng" | b"arw" | b"cr2" | b"cr3" | b"nef" | b"orf" | b"rw2" | b"pef" | b"srw" => Kind::Raw,
        b"png" | b"webp" | b"bmp" | b"gif" | b"tif" | b"tiff" | b"avif" | b"jxl" => Kind::Picture,
        b"mov" | b"mp4" | b"m4v" | b"avi" | b"mkv" | b"webm" | b"wmv" | b"3gp" => Kind::Video,
        _ => Kind::None,
    }
}

const HIDDEN: u32 = FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0;
/// Offline, and the two marks of files that are only in the cloud.
const NOT_HERE: u32 = FILE_ATTRIBUTE_OFFLINE.0 | FILE_ATTRIBUTE_RECALL_ON_OPEN.0 | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0;

fn describe_as(path: String, kind: Kind, about: &std::fs::Metadata) -> MediaFile {
    MediaFile { path, size: about.file_size(), modified: about.last_write_time() as Ticks, online: about.file_attributes() & NOT_HERE != 0, kind }
}

pub fn describe(path: &str) -> io::Result<MediaFile> { Ok(describe_as(path.to_owned(), kind_of(name_of(path)), &std::fs::metadata(path)?)) }

/// Everything in one folder that isn't hidden. Windows answers with sizes and times right away, so no file is opened.
fn read(folder: &str, mut file: impl FnMut(MediaFile), mut inner: impl FnMut(FolderEntry, bool)) -> io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        // One that vanished meanwhile, or that can't be read.
        let Ok(entry) = entry else { continue };
        let (Ok(about), Ok(kind)) = (entry.metadata(), entry.file_type()) else { continue };
        if about.file_attributes() & HIDDEN != 0 { continue; }
        let name = entry.file_name().to_string_lossy().into_owned();
        if about.file_attributes() & FILE_ATTRIBUTE_DIRECTORY.0 != 0 {
            inner(FolderEntry { path: join(folder, &name), name, created: about.creation_time() as Ticks, modified: about.last_write_time() as Ticks }, kind.is_symlink_dir());
        } else {
            let kind = kind_of(&name);
            if kind != Kind::None { file(describe_as(join(folder, &name), kind, &about)); }
        }
    }
    Ok(())
}

/// These folders themselves, as far as they are there.
pub fn list_these(folders: &[String]) -> Listing {
    let one = |path: &String| { let about = std::fs::metadata(path).ok().filter(std::fs::Metadata::is_dir)?; Some(FolderEntry { path: path.clone(), name: name_of(path).to_owned(), created: about.creation_time() as Ticks, modified: about.last_write_time() as Ticks }) };
    let mut found: Vec<FolderEntry> = folders.iter().filter_map(one).collect();
    sort_by_name(&mut found);
    Listing { missing: folders.len() - found.len(), folders: found, ..Default::default() }
}

/// Sorts the way Windows does: photo 2 comes before photo 10.
pub fn natural(one: &HSTRING, other: &HSTRING) -> Ordering { unsafe { StrCmpLogicalW(one, other) }.cmp(&0) }

pub fn sort_by_name(folders: &mut [FolderEntry]) { folders.sort_by_cached_key(|folder| ByName(HSTRING::from(&folder.name))); }

#[derive(PartialEq, Eq)]
struct ByName(HSTRING);
impl PartialOrd for ByName { fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self.cmp(other)) } }
impl Ord for ByName { fn cmp(&self, other: &Self) -> Ordering { natural(&self.0, &other.0) } }

pub fn folders(folder: &str) -> io::Result<Vec<FolderEntry>> {
    let mut found = Vec::new();
    read(folder, |_| {}, |entry, _| found.push(entry))?;
    sort_by_name(&mut found);
    Ok(found)
}

/// Has no folders inside.
pub fn is_leaf(folder: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else { return true };
    !entries.flatten().any(|entry| entry.metadata().is_ok_and(|about| about.file_attributes() & FILE_ATTRIBUTE_DIRECTORY.0 != 0 && about.file_attributes() & HIDDEN == 0))
}

pub fn files(folder: &str) -> io::Result<Vec<MediaFile>> {
    let mut found = Vec::new();
    read(folder, |file| found.push(file), |_, _| {})?;
    Ok(found)
}

/// Whether there is a photo or video in a folder or anywhere below it. None if that isn't clear in time, or if it can't be opened.
fn holds_photos(folder: &str, veil: &Veil, cancel: &AtomicBool, until: Instant) -> Option<bool> {
    // What is close is looked at first, because that is where photos usually are.
    let mut todo = VecDeque::from([(folder.to_owned(), 0)]);
    let mut entries = std::fs::read_dir(folder).ok();
    entries.as_ref()?;
    while let Some((folder, depth)) = todo.pop_front() {
        // Folders inside that the user may not open have nothing to show.
        let Some(entries) = entries.take().or_else(|| std::fs::read_dir(&folder).ok()) else { continue };
        for entry in entries.flatten() {
            if cancel.load(Order::Relaxed) || Instant::now() >= until { return None; }
            let (Ok(about), Ok(kind)) = (entry.metadata(), entry.file_type()) else { continue };
            if about.file_attributes() & HIDDEN != 0 { continue; }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if about.file_attributes() & FILE_ATTRIBUTE_DIRECTORY.0 == 0 { if kind_of(&name) != Kind::None { return Some(true); } }
            else if !kind.is_symlink_dir() && depth < 32 { let inner = join(&folder, &name); if !veil.covers(&inner) { todo.push_back((inner, depth + 1)); } }
        }
    }
    Some(false)
}

/// The same for several folders at once, within this time for all of them.
pub fn which_hold(folders: &[FolderEntry], veil: &Veil, cancel: &AtomicBool, time: Duration, threads: usize) -> Vec<Option<bool>> {
    let end = Instant::now() + time;
    let mut holds = vec![None; folders.len()];
    // First a short look at each, so that a few huge ones don't use up the time of all others.
    for each in [time / 8, time] {
        let open: Vec<usize> = (0..folders.len()).filter(|&i| holds[i].is_none()).collect();
        let next = AtomicUsize::new(0);
        let work = || {
            let mut found = Vec::new();
            while let Some(&i) = open.get(next.fetch_add(1, Order::Relaxed)) {
                let now = Instant::now();
                if now >= end { break; }
                found.push((i, holds_photos(&folders[i].path, veil, cancel, end.min(now + each))));
            }
            found
        };
        let found: Vec<(usize, Option<bool>)> = std::thread::scope(|scope| {
            let helpers: Vec<_> = (1..threads.min(open.len())).map(|_| scope.spawn(work)).collect();
            let mut all = work();
            for helper in helpers { all.append(&mut helper.join().unwrap_or_default()); }
            all
        });
        for (i, found) in found { holds[i] = found; }
    }
    holds
}

/// What is in a folder, but for the folders that are out of sight.
pub fn list(folder: &str, veil: &Veil) -> io::Result<Listing> {
    let (mut found, mut inner) = (Vec::new(), Vec::new());
    read(folder, |file| found.push(file), |entry, _| if !veil.covers(&entry.path) { inner.push(entry) })?;
    sort_by_name(&mut inner);
    Ok(Listing { folders: inner, shots: group(found), ..Default::default() })
}

/// Everything in a folder and in the folders inside. Several are read at once, because most of the time goes into waiting for the drive.
pub fn list_deep(folder: &str, veil: &Veil, cancel: &AtomicBool, progress: &(dyn Fn(usize) + Sync)) -> io::Result<Listing> {
    // A folder that can't be opened should say so, instead of looking empty.
    std::fs::read_dir(folder)?;
    struct Todo { folders: Vec<(String, u32)>, busy: usize }
    let (todo, more, count) = (Mutex::new(Todo { folders: vec![(folder.to_owned(), 0)], busy: 0 }), Condvar::new(), AtomicUsize::new(0));
    let work = || {
        let mut found = Vec::new();
        loop {
            let (folder, depth) = {
                let mut todo = todo.lock().unwrap();
                loop {
                    if cancel.load(Order::Relaxed) || (todo.folders.is_empty() && todo.busy == 0) { more.notify_all(); return found; }
                    if let Some(next) = todo.folders.pop() { todo.busy += 1; break next; }
                    todo = more.wait(todo).unwrap();
                }
            };
            let (before, mut inner) = (found.len(), Vec::new());
            // Folders the user may not open are left out.
            let _ = read(&folder, |file| found.push(file), |entry, link| if !link && depth < 32 && !veil.covers(&entry.path) { inner.push((entry.path, depth + 1)) });
            let added = found.len() - before;
            if added > 0 { let all = count.fetch_add(added, Order::Relaxed) + added; if all / 500 != (all - added) / 500 { progress(all); } }
            let mut todo = todo.lock().unwrap();
            todo.busy -= 1;
            todo.folders.append(&mut inner);
            more.notify_all();
        }
    };
    let all = std::thread::scope(|scope| {
        let helpers: Vec<_> = (0..7).map(|_| scope.spawn(work)).collect();
        let mut all = work();
        for helper in helpers { all.append(&mut helper.join().unwrap_or_default()); }
        all
    });
    Ok(Listing { shots: group(all), ..Default::default() })
}

/// The favorites or what is in an album, wherever that is. Folders are read, so that a RAW file finds its JPEG.
pub fn list_marked(favorites: &Marks, veil: &Veil, cancel: &AtomicBool) -> Listing {
    let mut folders: Vec<(String, String)> = favorites.all().into_iter().flat_map(|entry| entry.files).filter(|path| !veil.covers(path)).filter_map(|path| parent(&path).map(|folder| (key(folder), folder.to_owned()))).collect();
    folders.sort();
    folders.dedup_by(|one, other| one.0 == other.0);
    let mut shots = Vec::new();
    for (_, folder) in folders {
        if cancel.load(Order::Relaxed) { break; }
        // One that is gone, or on a drive that isn't connected.
        let Ok(found) = files(&folder) else { continue };
        shots.extend(group(found).into_iter().filter(|shot| favorites.contains(shot)));
    }
    let missing = favorites.count(veil).saturating_sub(shots.len());
    Listing { shots, missing, ..Default::default() }
}

/// The photos that these files belong to, and those in these folders.
pub fn shots_of(paths: &[String]) -> Vec<Shot> {
    let (inside, files_wanted): (Vec<&String>, Vec<&String>) = paths.iter().partition(|path| is_folder(path));
    let wanted: std::collections::HashSet<String> = files_wanted.iter().map(|path| key(path)).collect();
    let mut folders: Vec<&str> = files_wanted.iter().filter_map(|path| parent(path)).collect();
    folders.sort_by_key(|folder| key(folder));
    folders.dedup_by(|one, other| is_same(one, other));
    let mut shots: Vec<Shot> = folders.into_iter().filter_map(|folder| files(folder).ok()).flat_map(group).filter(|shot| shot.iter().any(|file| wanted.contains(&key(&file.path)))).collect();
    shots.extend(inside.into_iter().filter_map(|folder| files(folder).ok()).flat_map(group));
    shots
}

/// Puts a RAW file and the photo of the same name together. Anything else stays on its own: two photos that happen
/// to share a name must both be seen.
pub fn group(files: Vec<MediaFile>) -> Vec<Shot> {
    let mut raws: HashMap<String, Vec<usize>> = HashMap::new();
    let stem = |file: &MediaFile| file.path[..file.path.len() - file.extension().len()].to_lowercase();
    for (i, file) in files.iter().enumerate() { if file.kind == Kind::Raw { raws.entry(stem(file)).or_default().push(i); } }
    // Only one RAW file of a name, and the JPEG rather than the HEIF of that name.
    let mut pairs: HashMap<usize, usize> = HashMap::new();
    if !raws.is_empty() {
        for (i, file) in files.iter().enumerate() {
            if !matches!(file.kind, Kind::Jpeg | Kind::Heif) { continue; }
            if let Some(&[raw]) = raws.get(&stem(file)).map(Vec::as_slice) {
                let photo = pairs.entry(raw).or_insert(i);
                if file.kind < files[*photo].kind { *photo = i; }
            }
        }
    }
    let partner: HashMap<usize, usize> = pairs.iter().map(|(&raw, &photo)| (photo, raw)).collect();
    let mut files: Vec<Option<MediaFile>> = files.into_iter().map(Some).collect();
    let mut shots = Vec::with_capacity(files.len());
    for i in 0..files.len() {
        if pairs.contains_key(&i) { continue; }
        let Some(file) = files[i].take() else { continue };
        let raw = partner.get(&i).and_then(|&raw| files[raw].take());
        shots.push(std::iter::once(file).chain(raw).collect());
    }
    shots
}

/// Counts what is in a folder and picks up to four pictures for its tile, favorites first. Looks one level deeper if it only has folders.
pub fn look_into(folder: &str, veil: &Veil, favorites: &Marks) -> io::Result<Glance> {
    const ENOUGH: usize = 4;
    let pick = |mut shots: Vec<Shot>, most: usize| -> Vec<MediaFile> {
        shots.sort_by_key(|shot| (!favorites.contains(shot), -shot[0].modified));
        shots.into_iter().take(most).map(|mut shot| shot.swap_remove(0)).collect()
    };
    let mut found = list(folder, veil)?;
    let mut holds = which_hold(&found.folders, veil, &AtomicBool::new(false), Duration::from_secs(2), 1).into_iter();
    found.folders.retain(|_| holds.next().flatten() != Some(false));
    let (photos, count) = (found.shots.len(), found.folders.len());
    let mut best = pick(found.shots, ENOUGH);
    for inner in found.folders.iter().take(12) {
        if best.len() >= ENOUGH { break; }
        let most = if best.is_empty() { 2 } else { 1 };
        best.extend(pick(group(files(&inner.path).unwrap_or_default()), most));
    }
    best.truncate(ENOUGH);
    Ok(Glance { photos, folders: count, best })
}

/// What is free on a drive, and how much there is in all.
pub fn free_space(root: &str) -> Option<(u64, u64)> {
    let (mut free, mut total) = (0, 0);
    // SAFETY: both pointers are to locals.
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(root), Some(&mut free), Some(&mut total), None).ok()?; }
    (total > 0).then_some((free, total))
}

/// The drives that have something in them, with their names.
pub fn drives() -> Vec<(String, String)> {
    let all = unsafe { GetLogicalDrives() };
    (0..26u8).filter(|letter| all & (1 << letter) != 0).filter_map(|letter| {
        let letter = (b'A' + letter) as char;
        let path = format!("{letter}:\\");
        let mut name = [0u16; 261];
        // SAFETY: the name's place is as long as Windows is told.
        unsafe { GetVolumeInformationW(&HSTRING::from(&path), Some(&mut name), None, None, None, None).ok()?; }
        let end = name.iter().position(|&unit| unit == 0).unwrap_or(0);
        let label = if end == 0 { "Drive".into() } else { String::from_utf16_lossy(&name[..end]) };
        Some((format!("{label} ({letter}:)"), path))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::{put, scratch};

    /// Only prints numbers.
    #[test]
    #[ignore = "needs folders, given in GALLERY_PROBE"]
    fn looking_for_photos_is_quick() {
        for folder in std::env::var("GALLERY_PROBE").unwrap().split(';') {
            let start = Instant::now();
            let found = list(folder, &Veil::default()).unwrap();
            let listed = start.elapsed();
            let holds = which_hold(&found.folders, &Veil::default(), &AtomicBool::new(false), Duration::from_millis(400), 8);
            let of = |what| holds.iter().filter(|&&one| one == what).count();
            println!("{} folders: {} with photos, {} without, {} unclear; listed in {listed:?}, looked into in {:?}", holds.len(), of(Some(true)), of(Some(false)), of(None), start.elapsed() - listed);
        }
    }

    #[test]
    fn windows_may_open_these() {
        for kind in kit::PHOTO_TYPES { assert!(!matches!(kind_of(&format!("one.{kind}")), Kind::None | Kind::Video), "{kind}"); }
    }

    #[test]
    fn files_of_one_shot_are_together() {
        let work = scratch("group");
        for name in ["DSCF1.JPG", "DSCF1.RAF", "DSCF1.MOV", "DSCF2.RAF", "trip.jpg", "trip.jpeg", "trip.png", "both.heic", "both.jpg", "both.raf", "notes.txt", "deep\\a.jpg", "deep\\er\\b.jpg"] { put(&work, name, None, None); }
        let hidden = put(&work, "hidden.jpg", None, None);
        unsafe { SetFileAttributesW(&HSTRING::from(&hidden), FILE_ATTRIBUTE_HIDDEN).unwrap(); }
        let names = |listing: Listing| { let mut all: Vec<String> = listing.shots.iter().map(|shot| shot.iter().map(MediaFile::name).collect::<Vec<_>>().join("+")).collect(); all.sort(); all.join("|") };
        let see = Veil::default();
        let flat = list(&work, &see).unwrap();
        assert_eq!(flat.folders.iter().map(|folder| folder.name.as_str()).collect::<Vec<_>>(), ["deep"]);
        assert_eq!(names(flat), "DSCF1.JPG+DSCF1.RAF|DSCF1.MOV|DSCF2.RAF|both.heic|both.jpg+both.raf|trip.jpeg|trip.jpg|trip.png", "a RAW joins its JPEG, everything else is seen on its own");
        assert_eq!(list_deep(&work, &see, &AtomicBool::new(false), &|_| {}).unwrap().shots.len(), 10, "with the folders inside");
        // What is out of sight isn't found, and a folder with nothing else in it seems empty.
        let veil = Veil { hidden: vec![key(&join(&work, "deep\\er"))], ..Default::default() };
        assert_eq!((list_deep(&work, &veil, &AtomicBool::new(false), &|_| {}).unwrap().shots.len(), list(&join(&work, "deep"), &veil).unwrap().folders.len()), (9, 0));
        let holds = |veil: &Veil| which_hold(&list(&work, &see).unwrap().folders, veil, &AtomicBool::new(false), Duration::from_secs(5), 2);
        std::fs::remove_file(join(&work, "deep\\a.jpg")).unwrap();
        assert_eq!((holds(&see), holds(&veil)), (vec![Some(true)], vec![Some(false)]));
        assert!(list(&join(&work, "nowhere"), &see).is_err() && list_deep(&join(&work, "nowhere"), &see, &AtomicBool::new(false), &|_| {}).is_err());
        assert!(is_leaf(&join(&work, "deep\\er")) && !is_leaf(&work));
    }

    #[test]
    fn names_and_places() {
        assert_eq!(natural(&"photo 2".into(), &"photo 10".into()), Ordering::Less);
        assert!(is_inside(r"C:\a\b\c.jpg", r"C:\a") && is_inside(r"C:\a", r"C:\") && !is_inside(r"C:\ab\c.jpg", r"C:\a") && !is_inside(r"C:\a", r"C:\a") && !is_inside(r"C:\a\", r"C:\a"));
        assert!(is_same(r"C:\Foto\", r"c:\foto") && !is_same(r"C:\Foto", r"C:\Foto2"));
        assert_eq!((parent(r"C:\a"), parent(r"C:\"), name_of(r"C:\a\b.c.jpg"), root(r"C:\a\b").as_str()), (Some(r"C:\"), None, "b.c.jpg", r"C:\"));
        assert_eq!((kind_of("a.JPG"), kind_of("a.raf"), kind_of("a.MoV"), kind_of("jpg"), kind_of("a.şşş")), (Kind::Jpeg, Kind::Raw, Kind::Video, Kind::None, Kind::None));
    }
}
