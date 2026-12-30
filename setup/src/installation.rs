//! Puts the app on this PC and takes it off again. It only ever deletes files it installed itself.

use crate::registry::{self, Value};
use crate::{File, shortcut};
use kit::system::{known_folder, why};
use kit::windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Programs, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use std::collections::hash_map::RandomState;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io::{self, ErrorKind, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::Duration;

/// The app always gets a folder of this name to itself, so that its files don't end up among others.
pub const FOLDER: &str = "Gallery+";
pub const APP: &str = "GalleryPlus.exe";
pub const REMOVER: &str = "Uninstall.exe";
pub const LIST: &str = "installed-files.txt";
pub const SHORTCUT: &str = "Gallery+.lnk";
pub const LEFTOVER: &str = "GalleryPlus-removed-";
const UNPACKING: &str = ".setup-unpacking";
const ABOUT: &str = "Photo explorer";
/// What Windows calls a photo that is opened with the app.
pub const PHOTO: &str = "GalleryPlus.Photo";
const WINDOWS: &str = "Software";

/// Where the app and its shortcuts go. All of it belongs to the user, so no administrator is needed.
#[derive(Clone, Debug)]
pub struct Places {
    /// The suggested place for the app. People can choose another one.
    pub folder: PathBuf,
    pub desktop: PathBuf,
    pub start_menu: PathBuf,
    /// What the app itself remembers: favorites, albums, people, turned photos, pinned, hidden and secure folders, settings and log. Installing never touches it.
    pub data: PathBuf,
    /// The entry in Windows' list of installed apps.
    pub key: String,
    /// The part of the registry where Windows looks for apps that can open photos.
    pub windows: String,
}

impl Places {
    pub fn usual() -> Option<Places> {
        let local = known_folder(&FOLDERID_LocalAppData)?;
        Some(Places {
            folder: local.join("Programs").join(FOLDER), desktop: known_folder(&FOLDERID_Desktop)?, start_menu: known_folder(&FOLDERID_Programs)?, data: local.join("GalleryPlus"),
            key: r"Software\Microsoft\Windows\CurrentVersion\Uninstall\GalleryPlus".into(), windows: WINDOWS.into(),
        })
    }

    /// All of it inside one folder, to try out a setup without changing anything else on the PC.
    pub fn inside(folder: &Path) -> Places {
        Places { folder: folder.join("Programs").join(FOLDER), desktop: folder.join("Desktop"), start_menu: folder.join("Start menu"), data: folder.join("Data"), key: r"Software\GalleryPlus.Tests\try".into(), windows: r"Software\GalleryPlus.Tests\try windows".into() }
    }
}

#[derive(Debug)]
pub enum Trouble {
    /// A reason not to go on that the user can do something about.
    Known(&'static str),
    Other(String),
}

impl From<io::Error> for Trouble { fn from(error: io::Error) -> Self { Trouble::Other(why(&error)) } }
impl From<kit::windows::core::Error> for Trouble { fn from(error: kit::windows::core::Error) -> Self { Trouble::Other(error.message()) } }

pub type Result<T> = std::result::Result<T, Trouble>;

#[derive(Clone, Debug)]
pub struct Installation {
    places: Places,
    /// Where the app goes.
    pub folder: PathBuf,
    first: PathBuf,
}

impl Installation {
    /// Own is the folder the uninstaller is in. Without it, the app stays where it is, or goes to the suggested place.
    pub fn new(places: Places, own: Option<&Path>) -> Installation {
        let folder = own.filter(|own| own.join(LIST).is_file()).map(plain).or_else(|| home(&places)).unwrap_or_else(|| places.folder.clone());
        Installation { places, first: folder.clone(), folder }
    }

    /// Somebody chose another folder than the one that was offered.
    pub fn is_chosen(&self) -> bool { !is_same(&self.folder, &self.first) }
    pub fn is_suggested(&self) -> bool { is_same(&self.folder, &self.places.folder) }
    pub fn app(&self) -> PathBuf { self.folder.join(APP) }

    /// Opens the app. One that was installed for a trial keeps to the trial's own data.
    pub fn launch(&self) -> bool {
        if Places::usual().is_some_and(|usual| usual.data == self.places.data) { return kit::system::open(&self.app().display().to_string()); }
        std::process::Command::new(self.app()).arg("--data").arg(&self.places.data).spawn().is_ok()
    }

    /// The app is on this PC, and installing takes it to another folder.
    pub fn moves(&self) -> bool { home(&self.places).is_some_and(|home| !is_same(&home, &self.folder)) }

    /// The version on this PC. None if the app isn't installed.
    pub fn installed(&self) -> Option<String> { home(&self.places).filter(|home| home.join(APP).is_file()).and_then(|_| registry::text(&self.places.key, "DisplayVersion")) }

    fn on_desktop(&self) -> PathBuf { self.places.desktop.join(SHORTCUT) }
    fn in_start_menu(&self) -> PathBuf { self.places.start_menu.join(SHORTCUT) }
    pub fn is_on_desktop(&self) -> bool { self.is_ours(&self.on_desktop()) }

    /// A new app comes with a shortcut on the desktop. Someone who took it away doesn't get it back with an update.
    pub fn belongs_on_desktop(&self) -> bool { self.installed().is_none() || self.is_on_desktop() }

    /// A shortcut the user made, to another copy of the app for example, is left alone.
    fn is_ours(&self, link: &Path) -> bool {
        shortcut::target(link).as_deref().and_then(Path::parent).is_some_and(|folder| is_same(folder, &self.folder) || home(&self.places).is_some_and(|home| is_same(folder, &home)))
    }

    /// Sends the app to a folder of its own inside the one somebody picked.
    pub fn choose(&mut self, picked: &Path) -> Result<()> {
        let picked = plain(picked);
        let folder = if picked.file_name().is_some_and(|name| name.eq_ignore_ascii_case(FOLDER)) { picked } else { picked.join(FOLDER) };
        require_allowed(&folder)?;
        self.folder = folder;
        Ok(())
    }

    /// Goes back to the folder that was offered.
    pub fn unchoose(&mut self) { self.folder = self.first.clone(); }

    /// Progress is told how much is done, from 0 to 1.
    pub fn install(&self, files: &[File], version: &str, progress: &dyn Fn(f32)) -> Result<()> {
        let (home, moves) = (home(&self.places), self.moves());
        let closed = || home.iter().chain([&self.folder]).try_for_each(|folder| require_closed(folder));
        closed()?;
        clear_leftovers();
        // Written beside the old version first. If the disk is full, the old one is still whole.
        let fresh = with_ending(&self.folder, UNPACKING);
        delete_folder(&fresh)?;
        let placed = write(files, &fresh, progress).map_err(Trouble::from).and_then(|()| { closed()?; self.place(files, &fresh, home.is_none() || moves) });
        let _ = delete_folder(&fresh);
        placed?;

        fs::create_dir_all(&self.places.start_menu)?;
        shortcut::create(&self.in_start_menu(), &self.app(), ABOUT)?;
        if let Some(home) = home && moves {
            // The page decides about the desktop afterwards. Until then a shortcut that was there keeps working.
            if self.is_on_desktop() { let _ = shortcut::create(&self.on_desktop(), &self.app(), ABOUT); }
            // Windows learns the new place last. If this is cut short, the next try still knows the old one.
            take_out(&home, || Ok(()))?;
        }
        self.register(version)?;
        self.offer()?;
        progress(1.0);
        Ok(())
    }

    /// Puts the new files where the old ones are.
    fn place(&self, files: &[File], fresh: &Path, is_new: bool) -> Result<()> {
        let names: Vec<String> = files.iter().map(|file| file.0.to_owned()).collect();
        let before = listed(&self.folder);
        // Somebody else's files are never replaced, whatever they are called.
        if is_new && names.iter().any(|name| !has(&before, name) && self.folder.join(name).exists()) {
            return Err(Trouble::Known("That folder already has other files with the same names. Choose another one."));
        }
        fs::create_dir_all(&self.folder)?;
        // Names the old files and the new ones until all are in place, so that nothing is forgotten if this is cut short.
        let old: Vec<&String> = before.iter().filter(|name| !has(&names, name)).collect();
        self.write_list(names.iter().chain(old.iter().copied()))?;
        for name in old { discard(&self.folder.join(name))?; }
        for name in &names {
            let target = self.folder.join(name);
            discard(&target)?;
            patiently(|| fs::rename(fresh.join(name), &target))?;
        }
        Ok(self.write_list(names.iter())?)
    }

    fn write_list<'a>(&self, names: impl Iterator<Item = &'a String>) -> io::Result<()> { fs::write(self.folder.join(LIST), names.map(|name| format!("{name}\r\n")).collect::<String>()) }

    fn register(&self, version: &str) -> Result<()> {
        let (folder, app, remover) = (self.folder.display().to_string(), self.app().display().to_string(), self.folder.join(REMOVER).display().to_string());
        let size = listed(&self.folder).iter().filter_map(|name| fs::metadata(self.folder.join(name)).ok()).map(|about| about.len()).sum::<u64>() / 1024;
        Ok(registry::write(&self.places.key, &[
            ("DisplayName", Value::Text("Gallery+")), ("DisplayVersion", Value::Text(version)), ("Publisher", Value::Text("Gallery+ contributors")), ("DisplayIcon", Value::Text(&app)),
            ("InstallLocation", Value::Text(&folder)), ("UninstallString", Value::Text(&format!("\"{remover}\""))), ("QuietUninstallString", Value::Text(&format!("\"{remover}\" /quiet"))),
            ("EstimatedSize", Value::Number(size as u32)), ("NoModify", Value::Number(1)), ("NoRepair", Value::Number(1)),
        ])?)
    }

    fn photo_key(&self) -> String { format!(r"{}\Classes\{PHOTO}", self.places.windows) }
    fn opens_with(&self) -> String { format!("\"{}\" \"%1\"", self.app().display()) }

    /// Lets Windows offer the app for photos. Which app opens them stays as it is, because only the user can change that, in Windows' settings.
    fn offer(&self) -> Result<()> {
        let (windows, photo) = (&self.places.windows, self.photo_key());
        let able = format!(r"{windows}\GalleryPlus\Capabilities");
        registry::write(&photo, &[("", Value::Text("Photo"))])?;
        registry::write(&format!(r"{photo}\DefaultIcon"), &[("", Value::Text(&format!("{},0", self.app().display())))])?;
        registry::write(&format!(r"{photo}\shell\open\command"), &[("", Value::Text(&self.opens_with()))])?;
        registry::write(&able, &[("ApplicationName", Value::Text("Gallery+")), ("ApplicationDescription", Value::Text(ABOUT)), ("ApplicationIcon", Value::Text(&format!("{},0", self.app().display())))])?;
        let kinds: Vec<String> = kit::PHOTO_TYPES.iter().map(|kind| format!(".{kind}")).collect();
        registry::write(&format!(r"{able}\FileAssociations"), &kinds.iter().map(|kind| (kind.as_str(), Value::Text(PHOTO))).collect::<Vec<_>>())?;
        for kind in &kinds { registry::write(&format!(r"{windows}\Classes\{kind}\OpenWithProgids"), &[(PHOTO, Value::Text(""))])?; }
        registry::write(&format!(r"{windows}\RegisteredApplications"), &[("Gallery+", Value::Text(&able))])?;
        self.tell_windows();
        Ok(())
    }

    /// Takes all of that back, unless it belongs to another copy of the app by now.
    fn withdraw(&self) -> Result<()> {
        let (windows, photo) = (&self.places.windows, self.photo_key());
        if registry::text(&format!(r"{photo}\shell\open\command"), "").is_some_and(|command| command != self.opens_with()) { return Ok(()); }
        registry::delete_value(&format!(r"{windows}\RegisteredApplications"), "Gallery+")?;
        for kind in kit::PHOTO_TYPES { registry::delete_value(&format!(r"{windows}\Classes\.{kind}\OpenWithProgids"), PHOTO)?; }
        registry::delete(&format!(r"{windows}\GalleryPlus"))?;
        registry::delete(&photo)?;
        self.tell_windows();
        Ok(())
    }

    fn tell_windows(&self) {
        // SAFETY: a plain call without pointers.
        if self.places.windows == WINDOWS { unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None); } }
    }

    /// Puts a shortcut on the desktop, or takes it away.
    pub fn show_on_desktop(&self, show: bool) -> Result<()> {
        if show { shortcut::create(&self.on_desktop(), &self.app(), ABOUT)?; } else if self.is_on_desktop() { discard(&self.on_desktop())?; }
        Ok(())
    }

    /// With the data, the favorites, albums, people, turned photos, pinned, hidden and secure folders, settings and the log are forgotten, too. Photos and videos always stay.
    pub fn remove(&self, with_data: bool) -> Result<()> {
        require_closed(&self.folder)?;
        clear_leftovers();
        take_out(&self.folder, || {
            for link in [self.in_start_menu(), self.on_desktop()] { if self.is_ours(&link) { discard(&link)?; } }
            if with_data { self.forget()?; }
            self.withdraw()?;
            // Until here Windows still lists the app, so removing can be tried again if something went wrong.
            Ok(registry::delete(&self.places.key)?)
        })
    }

    fn forget(&self) -> Result<()> {
        let (backup, albums) = (self.places.data.join("backup"), self.places.data.join("albums"));
        for (folder, is_data) in [(&backup, is_backup as fn(&str) -> bool), (&albums.join("backup"), is_album_backup), (&albums, is_album), (&self.places.data, is_data)] {
            for file in fs::read_dir(folder).into_iter().flatten().flatten() { if is_data(&file.file_name().to_string_lossy()) { discard(&file.path())?; } }
            delete_if_empty(folder)?;
        }
        Ok(())
    }
}

/// Whether the app wrote a file of this name into its data folder. Each may also be there as it was before the last change, or as it was found damaged.
fn is_data(name: &str) -> bool {
    matches!(name, "log.txt" | "faces.bin" | "faces.bin.new" | "people.lock") || ["favorites", "turns", "pins", "settings", "hidden", "secure", "people"].iter().any(|file| name.strip_prefix(file).is_some_and(is_state))
}

/// What follows the name of a file with data.
fn is_state(rest: &str) -> bool { rest.strip_prefix(".json").is_some_and(|rest| matches!(rest, "" | ".bak" | ".new") || rest.starts_with(".damaged")) }

/// Albums have numbers for names.
fn after_number(name: &str) -> Option<&str> { let rest = name.trim_start_matches(|letter: char| letter.is_ascii_digit()); (rest.len() < name.len()).then_some(rest) }
fn is_album(name: &str) -> bool { after_number(name).or_else(|| name.strip_prefix("order")).is_some_and(is_state) }
fn is_album_backup(name: &str) -> bool { after_number(name).and_then(|rest| rest.strip_prefix('-')).is_some_and(is_day) }

/// The states the app keeps for some days, such as favorites-2026-12-30.json.
fn is_backup(name: &str) -> bool {
    ["favorites-", "turns-"].iter().any(|start| name.strip_prefix(start).is_some_and(is_day))
}

fn is_day(rest: &str) -> bool { rest.strip_suffix(".json").is_some_and(|day| day.len() == 10 && day.chars().all(|letter| letter.is_ascii_digit() || letter == '-')) }

/// Where the app is now, even if an installation or removal was cut short there. None if it isn't on this PC.
fn home(places: &Places) -> Option<PathBuf> {
    registry::text(&places.key, "InstallLocation").filter(|folder| !folder.is_empty()).map(PathBuf::from).filter(|folder| folder.join(APP).is_file() || folder.join(LIST).is_file())
}

/// Deletes the app's own files from a folder, and the folder if nothing else is in it. The uninstaller and the list of files go last.
fn take_out(folder: &Path, meanwhile: impl FnOnce() -> Result<()>) -> Result<()> {
    let last = [REMOVER.to_owned(), LIST.to_owned()];
    for name in listed(folder) { if !has(&last, &name) { discard(&folder.join(name))?; } }
    meanwhile()?;
    for name in last { discard(&folder.join(name))?; }
    Ok(delete_if_empty(folder)?)
}

/// A program that runs can be moved out of its folder, but only within its own drive. From another one, a copy has to do the removing.
/// Returns where to put that copy.
pub fn copy_for(remover: &Path, temporary: &Path) -> Option<PathBuf> {
    let drive = |path: &Path| match path.components().next() { Some(Component::Prefix(prefix)) => match prefix.kind() { Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => Some(letter.to_ascii_uppercase()), _ => None }, _ => None };
    let (from, to) = (drive(remover), drive(temporary));
    (from.is_none() || from != to).then(|| temporary.join(format!("{LEFTOVER}{}.exe", any_name())))
}

/// Tries it out where the folder would go, because Windows has many reasons to refuse.
fn require_allowed(folder: &Path) -> Result<()> {
    let place = folder.ancestors().find(|place| place.exists()).ok_or(Trouble::Known("That folder can't be found. Choose another one."))?;
    let trial = place.join(format!("GalleryPlus-{}", any_name()));
    fs::create_dir(&trial).and_then(|()| patiently(|| fs::remove_dir(&trial))).map_err(|_| Trouble::Known("Windows doesn't allow installing in that folder. Choose another one."))
}

/// A program that runs can't be opened for writing.
fn require_closed(folder: &Path) -> Result<()> {
    let app = folder.join(APP);
    if !app.is_file() || patiently(|| fs::OpenOptions::new().read(true).write(true).share_mode(3).open(&app)).is_ok() { return Ok(()); }
    Err(Trouble::Known("Gallery+ is open. Close it, then try again."))
}

fn write(files: &[File], folder: &Path, progress: &dyn Fn(f32)) -> io::Result<()> {
    let total = files.iter().map(|file| file.1.len()).sum::<usize>().max(1);
    let mut done = 0;
    fs::create_dir_all(folder)?;
    for (name, data) in files {
        let mut to = fs::File::create(folder.join(name))?;
        for part in data.chunks(1 << 16) {
            to.write_all(part)?;
            done += part.len();
            // The rest is moving the files into place.
            progress(0.97 * done as f32 / total as f32);
        }
        // Whole on the disk before the old ones go, even if the power fails in between.
        to.sync_all()?;
    }
    Ok(())
}

/// The app's files are all in one folder, so a name that leads anywhere else is wrong.
fn is_plain(name: &str) -> bool { !matches!(name, "" | "." | "..") && !name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|', '\0']) }

/// The app's files that are in a folder.
fn listed(folder: &Path) -> Vec<String> {
    fs::read_to_string(folder.join(LIST)).unwrap_or_default().lines().filter(|name| is_plain(name) && folder.join(name).is_file()).map(str::to_owned).collect()
}

fn has(names: &[String], name: &str) -> bool { names.iter().any(|one| one.eq_ignore_ascii_case(name)) }

fn is_same(one: &Path, other: &Path) -> bool { one.to_string_lossy().to_lowercase() == other.to_string_lossy().to_lowercase() }

/// Without a backslash at the end.
fn plain(path: &Path) -> PathBuf { path.components().collect() }

fn with_ending(path: &Path, ending: &str) -> PathBuf { let mut path = path.as_os_str().to_owned(); path.push(ending); path.into() }

fn any_name() -> String { format!("{:016x}", RandomState::new().build_hasher().finish()) }

/// Deletes a file. The uninstaller itself is running then and can't be deleted, but it can be moved out of the way.
fn discard(file: &Path) -> io::Result<()> {
    if !file.is_file() { return Ok(()); }
    let aside = || fs::rename(file, std::env::temp_dir().join(format!("{LEFTOVER}{}.{}", any_name(), file.extension().unwrap_or_default().to_string_lossy())));
    fs::remove_file(file).or_else(|_| aside()).or_else(|_| patiently(|| fs::remove_file(file)))
}

/// What an earlier uninstaller couldn't delete, as it was itself.
fn clear_leftovers() {
    for file in fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() { if file.file_name().to_string_lossy().starts_with(LEFTOVER) { let _ = fs::remove_file(file.path()); } }
}

/// Only for the folder this setup makes for itself while it works.
fn delete_folder(folder: &Path) -> io::Result<()> { if folder.is_dir() { patiently(|| fs::remove_dir_all(folder)) } else { Ok(()) } }

fn delete_if_empty(folder: &Path) -> io::Result<()> { if fs::read_dir(folder).is_ok_and(|mut files| files.next().is_none()) { patiently(|| fs::remove_dir(folder)) } else { Ok(()) } }

/// Virus scanners like to hold on to a new file for a moment.
fn patiently<T>(mut work: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for attempt in 1..6 {
        match work() { Err(error) if error.kind() != ErrorKind::NotFound => std::thread::sleep(Duration::from_millis(60 * attempt)), result => return result }
    }
    work()
}
