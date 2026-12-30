//! The checks. They work in folders of their own and with a registry key nobody else uses, and never show a window.

use crate::installation::{APP, Installation, LEFTOVER, LIST, PHOTO, Places, REMOVER, SHORTCUT, Trouble, copy_for};
use crate::page::{Act, Page, SIZE, Wish, short};
use crate::window::{Screen, hidden, look};
use crate::{File, registry, shortcut};
use kit::access::begin;
use kit::canvas::Graphics;
use kit::system::start_com;
use kit::windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use kit::windows::Win32::UI::Accessibility::*;
use kit::windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN, VK_SPACE, VK_TAB};
use kit::windows::Win32::UI::WindowsAndMessaging::*;
use kit::windows::core::{BSTR, Interface};
use kit::Canvas;
use std::cell::RefCell;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const FIRST: &[File] = &[(APP, b"app 1"), (REMOVER, b"remover 1"), ("old.dll", b"old"), ("same.dll", b"same 1")];
const SECOND: &[File] = &[(APP, b"app 2"), (REMOVER, b"remover 2"), ("new.dll", b"new"), ("same.dll", b"same 2")];
const FIRST_FILES: &str = "GalleryPlus.exe Uninstall.exe installed-files.txt old.dll same.dll";
const SECOND_FILES: &str = "GalleryPlus.exe Uninstall.exe installed-files.txt new.dll same.dll";
/// As the first version of the app wrote it.
const FAVORITES: &str = "[\r\n  {\r\n    \"Files\": [\r\n      \"C:\\\\Fotoğraflar\\\\DSCF2146.JPG\",\r\n      \"C:\\\\Fotoğraflar\\\\DSCF2146.RAF\"\r\n    ],\r\n    \"Size\": 474812,\r\n    \"ModifiedUtc\": \"2026-12-26T14:00:00Z\",\r\n    \"AddedUtc\": \"2026-12-29T20:11:31.5226318Z\"\r\n  }\r\n]";

/// A PC of its own.
struct Pc { root: PathBuf, places: Places }

impl Pc {
    fn new(name: &str) -> Pc {
        start_com();
        // People's folders have names in every language.
        let root = std::env::var_os("GALLERY_SCRATCH").map_or_else(std::env::temp_dir, PathBuf::from).join(format!("gallery-setup {name} ışık 写真"));
        let _ = fs::remove_dir_all(&root);
        let places = Places { folder: root.join("Programs\\Gallery+"), desktop: root.join("Desktop"), start_menu: root.join("Start"), data: root.join("Data"), key: format!(r"Software\GalleryPlus.Tests\{name}"), windows: format!(r"Software\GalleryPlus.Tests\{name} windows") };
        for key in [&places.key, &places.windows] { let _ = registry::delete(key); }
        for folder in [&places.desktop, &places.data.join("backup"), &places.data.join("albums\\backup")] { fs::create_dir_all(folder).unwrap(); }
        for file in ["favorites.json", "favorites.json.bak", "turns.json", "pins.json", "settings.json", "log.txt", "backup\\favorites-2026-12-30.json", "albums\\639.json", "albums\\639.json.bak", "albums\\order.json", "albums\\backup\\639-2026-12-30.json", "favorites.json.damaged-639", "hidden.json", "secure.json", "secure.json.damaged", "people.json", "faces.bin", "faces.bin.new", "people.lock", "mine.txt", "favorites.txt"] {
            fs::write(places.data.join(file), if file.starts_with("favorites.json") { FAVORITES } else { file }).unwrap();
        }
        Pc { root, places }
    }
    fn setup(&self) -> Installation { Installation::new(self.places.clone(), None) }
    fn on_desktop(&self) -> PathBuf { self.places.desktop.join(SHORTCUT) }
    fn in_start_menu(&self) -> PathBuf { self.places.start_menu.join(SHORTCUT) }
    fn files(&self) -> String { files(&self.places.folder) }
    /// What Windows is told about photos.
    fn told(&self, key: &str, name: &str) -> Option<String> { registry::text(&format!(r"{}\{key}", self.places.windows), name) }
    fn entry(&self, name: &str) -> Option<String> { registry::text(&self.places.key, name) }
    /// Every file of the app's own folder, with what is in it and when it was written.
    fn data(&self) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
        let mut all: Vec<_> = [&self.places.data, &self.places.data.join("backup"), &self.places.data.join("albums"), &self.places.data.join("albums\\backup")].into_iter().flat_map(|folder| fs::read_dir(folder).into_iter().flatten().flatten()).map(|file| file.path()).filter(|path| path.is_file())
            .map(|path| (path.clone(), fs::read(&path).unwrap(), fs::metadata(&path).unwrap().modified().unwrap())).collect();
        all.sort();
        all
    }
}

impl Drop for Pc { fn drop(&mut self) { for key in [&self.places.key, &self.places.windows] { let _ = registry::delete(key); } if !std::thread::panicking() { let _ = fs::remove_dir_all(&self.root); } } }

fn files(folder: &Path) -> String {
    let Ok(all) = fs::read_dir(folder) else { return "none".into() };
    let mut names: Vec<String> = all.flatten().filter(|file| file.path().is_file()).map(|file| file.file_name().into_string().unwrap()).collect();
    names.sort();
    names.join(" ")
}

fn read(path: impl AsRef<Path>) -> String { fs::read_to_string(path).unwrap() }
fn is_known(result: Result<(), Trouble>, start: &str) -> bool { matches!(result, Err(Trouble::Known(text)) if text.starts_with(start)) }

/// A harmless program of Windows under another name, for checks about files in use. It has no window.
struct Running(Child);
impl Running {
    fn new(file: &Path) -> Running {
        fs::copy(Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32\\ping.exe"), file).unwrap();
        let child = Command::new(file).args(["-n", "60", "127.0.0.1"]).creation_flags(0x0800_0000).stdout(Stdio::null()).current_dir(std::env::temp_dir()).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(200));
        Running(child)
    }
}
impl Drop for Running { fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); std::thread::sleep(Duration::from_millis(200)); } }

#[test]
fn installs_updates_and_removes() {
    let pc = Pc::new("first");
    let setup = pc.setup();
    let app = pc.places.folder.join(APP);
    assert_eq!(setup.installed(), None, "nothing is installed at first");
    let steps = RefCell::new(Vec::new());
    setup.install(FIRST, "1.0.0", &|part| steps.borrow_mut().push(part)).unwrap();
    assert!(!setup.is_on_desktop(), "the desktop is left alone");
    setup.show_on_desktop(true).unwrap();
    assert_eq!(pc.files(), FIRST_FILES, "the app's files are in place");
    let steps = steps.into_inner();
    assert!(steps.len() > 2 && steps.is_sorted() && steps.last() == Some(&1.0), "progress only goes up, and ends at the end");
    assert!(!pc.root.join("Programs\\Gallery+.setup-unpacking").exists(), "nothing is left beside the folder");
    assert_eq!(setup.installed().as_deref(), Some("1.0.0"), "the version is known afterwards");
    assert_eq!((shortcut::target(&pc.in_start_menu()), shortcut::target(&pc.on_desktop())), (Some(app.clone()), Some(app.clone())), "the Start menu opens the app, and the desktop too, once asked");
    assert_eq!(pc.entry("DisplayName").as_deref(), Some("Gallery+"), "Windows lists it by name");
    assert_eq!(pc.entry("UninstallString"), Some(format!("\"{}\"", pc.places.folder.join(REMOVER).display())), "and knows how to remove it");

    fs::write(pc.places.folder.join("mine.jpg"), "a photo somebody put here").unwrap();
    setup.install(SECOND, "2.0.0", &|_| {}).unwrap();
    assert!(setup.is_on_desktop(), "an update keeps the shortcut on the desktop");
    setup.show_on_desktop(false).unwrap();
    assert_eq!(pc.files(), SECOND_FILES.replace("new.dll", "mine.jpg new.dll"), "an update takes its old files away and leaves others alone");
    assert_eq!((read(&app).as_str(), setup.installed().as_deref()), ("app 2", Some("2.0.0")), "the app is the new one");
    assert!(!pc.on_desktop().exists() && pc.in_start_menu().exists(), "the shortcut goes away when asked, and the Start menu keeps its own");

    let list = pc.places.folder.join(LIST);
    fs::write(&list, format!("{}..\\..\\Data\\mine.txt\r\n{}\r\n..\r\n", read(&list), pc.places.data.join("mine.txt").display())).unwrap();
    shortcut::create(&pc.on_desktop(), Path::new("C:\\Windows\\System32\\notepad.exe"), "").unwrap();
    setup.show_on_desktop(false).unwrap();
    setup.remove(false).unwrap();
    assert_eq!(pc.files(), "mine.jpg", "removing deletes the app and nothing else");
    assert!(pc.places.data.join("mine.txt").exists(), "a list that names files elsewhere is not followed");
    assert!(!pc.in_start_menu().exists() && pc.on_desktop().exists(), "it is gone from the Start menu, but a shortcut to something else stays");
    assert_eq!((setup.installed(), pc.entry("DisplayName")), (None, None), "Windows doesn't list it any more");
}

#[test]
fn windows_can_open_photos_with_it() {
    let pc = Pc::new("photos");
    let command = format!(r"Classes\{PHOTO}\shell\open\command");
    // Another app is there already, and stays.
    registry::write(&format!(r"{}\Classes\.jpg\OpenWithProgids", pc.places.windows), &[("Other.Photo", registry::Value::Text(""))]).unwrap();
    registry::write(&format!(r"{}\RegisteredApplications", pc.places.windows), &[("Other", registry::Value::Text("there"))]).unwrap();
    let mut setup = pc.setup();
    setup.install(FIRST, "1.0.0", &|_| {}).unwrap();
    assert_eq!(pc.told(&command, ""), Some(format!("\"{}\" \"%1\"", pc.places.folder.join(APP).display())));
    let able = pc.told("RegisteredApplications", "Gallery+").unwrap();
    assert_eq!(registry::text(&able, "ApplicationName").as_deref(), Some("Gallery+"), "Windows' settings find it by name");
    for kind in [".jpg", ".heic", ".png", ".gif", ".raf"] {
        assert_eq!(registry::text(&format!(r"{able}\FileAssociations"), kind).as_deref(), Some(PHOTO), "{kind}");
        assert_eq!(pc.told(&format!(r"Classes\{kind}\OpenWithProgids"), PHOTO).as_deref(), Some(""), "{kind}");
        assert_eq!(pc.told(&format!(r"Classes\{kind}"), ""), None, "it is only offered, the user decides");
    }
    assert_eq!(registry::text(&format!(r"{able}\FileAssociations"), ".mp4"), None);

    setup.choose(&pc.root.join("Elsewhere")).unwrap();
    setup.install(SECOND, "2.0.0", &|_| {}).unwrap();
    assert_eq!(pc.told(&command, ""), Some(format!("\"{}\" \"%1\"", pc.root.join("Elsewhere\\Gallery+").join(APP).display())), "it moves along with the app");
    setup.remove(false).unwrap();
    assert_eq!((pc.told(&command, ""), registry::text(&able, "ApplicationName"), pc.told("RegisteredApplications", "Gallery+"), pc.told(r"Classes\.jpg\OpenWithProgids", PHOTO)), (None, None, None, None), "nothing of it is left");
    assert_eq!((pc.told("RegisteredApplications", "Other").as_deref(), pc.told(r"Classes\.jpg\OpenWithProgids", "Other.Photo").as_deref()), (Some("there"), Some("")), "and other apps keep theirs");
}

#[test]
fn favorites_are_never_touched() {
    let pc = Pc::new("favorites");
    let before = pc.data();
    assert_eq!(before.len(), 21);
    let mut setup = pc.setup();
    setup.install(FIRST, "1.0.0", &|_| {}).unwrap();
    assert_eq!(pc.data(), before, "installing doesn't touch the favorites");
    for (files, version) in [(SECOND, "2.0.0"), (FIRST, "3.0.0"), (SECOND, "3.0.0")] { pc.setup().install(files, version, &|_| {}).unwrap(); }
    assert_eq!(pc.data(), before, "neither does any update or repair");
    setup.choose(&pc.root).unwrap();
    setup.install(FIRST, "4.0.0", &|_| {}).unwrap();
    assert_eq!(pc.data(), before, "nor moving the app");
    setup.remove(false).unwrap();
    assert_eq!(pc.data(), before, "nor removing it, unless asked to");
    pc.setup().install(FIRST, "5.0.0", &|_| {}).unwrap();
    assert_eq!(pc.data(), before, "so they are all there again afterwards");
    pc.setup().remove(true).unwrap();
    assert_eq!((files(&pc.places.data).as_str(), pc.places.data.join("backup").exists() || pc.places.data.join("albums").exists()), ("favorites.txt mine.txt", false), "asked to, it forgets everything the app wrote, and only that");
}

#[test]
fn goes_where_somebody_chooses() {
    let pc = Pc::new("places");
    let (apps, other) = (pc.root.join("My apps"), pc.root.join("Other\\gallery+"));
    let chosen = apps.join("Gallery+");
    fs::create_dir_all(&apps).unwrap();
    fs::create_dir_all(&other).unwrap();
    fs::write(apps.join("same.dll"), "not ours").unwrap();
    let mut setup = pc.setup();
    let state = |setup: &Installation| (setup.folder.clone(), setup.is_suggested(), setup.is_chosen());
    assert_eq!(state(&setup), (pc.places.folder.clone(), true, false), "one place is suggested");
    setup.choose(&apps).unwrap();
    assert_eq!(state(&setup), (chosen.clone(), false, true), "in another one the app gets a folder of its own");
    assert_eq!((files(&apps).as_str(), chosen.exists()), ("same.dll", false), "and choosing leaves nothing behind");
    setup.choose(Path::new(&format!("{}\\", chosen.display()))).unwrap();
    assert_eq!(setup.folder, chosen, "but not a second one inside its own");
    setup.unchoose();
    assert_eq!(setup.folder, pc.places.folder, "the suggestion can be taken after all");
    assert!(is_known(setup.choose(&apps.join("same.dll\\x")), "Windows doesn't allow"), "a folder that can't be made is refused");
    assert_eq!(setup.folder, pc.places.folder, "and not remembered");

    setup.choose(&apps).unwrap();
    setup.install(FIRST, "1.0.0", &|_| {}).unwrap();
    setup.show_on_desktop(true).unwrap();
    assert_eq!((files(&chosen).as_str(), pc.files().as_str()), (FIRST_FILES, "none"), "the app goes where somebody chose, and not to the suggested place");
    assert_eq!((pc.entry("InstallLocation"), shortcut::target(&pc.in_start_menu())), (Some(chosen.display().to_string()), Some(chosen.join(APP))), "Windows knows where that is");

    let mut next = pc.setup();
    assert_eq!((next.folder.clone(), next.installed().as_deref(), next.moves(), next.is_on_desktop()), (chosen.clone(), Some("1.0.0"), false, true), "the next setup finds it there");
    next.install(SECOND, "2.0.0", &|_| {}).unwrap();
    assert_eq!((files(&chosen).as_str(), pc.files().as_str()), (SECOND_FILES, "none"), "and updates it in place, without a second copy");

    fs::write(chosen.join("mine.jpg"), "a photo somebody put here").unwrap();
    fs::write(other.join("same.dll"), "not ours").unwrap();
    next.choose(&other).unwrap();
    assert!(next.moves() && next.installed().as_deref() == Some("2.0.0"), "an installed app can move");
    assert!(is_known(next.install(FIRST, "3.0.0", &|_| {}), "That folder already has"), "but never over somebody's files");
    assert_eq!((read(other.join("same.dll")).as_str(), files(&other).as_str(), files(&chosen)), ("not ours", "same.dll", SECOND_FILES.replace("new.dll", "mine.jpg new.dll")), "which stay as they were, and so does the app");
    fs::remove_file(other.join("same.dll")).unwrap();
    fs::write(other.join("note.txt"), "not ours").unwrap();
    {
        let _running = Running::new(&chosen.join(APP));
        assert!(is_known(next.install(FIRST, "3.0.0", &|_| {}), "Gallery+ is open"), "an app that is open doesn't move");
    }
    next.install(FIRST, "3.0.0", &|_| {}).unwrap();
    assert_eq!((files(&chosen).as_str(), files(&other)), ("mine.jpg", FIRST_FILES.replace("old.dll", "note.txt old.dll")), "moving takes the app and nothing else out of the old folder");
    assert!(!next.moves() && next.is_on_desktop(), "the shortcut on the desktop comes along");
    assert_eq!((shortcut::target(&pc.on_desktop()), pc.entry("InstallLocation")), (Some(other.join(APP)), Some(other.display().to_string())), "and opens the app in its new place");

    // A removal that was cut short after the app itself was gone.
    fs::remove_file(other.join(APP)).unwrap();
    assert_eq!((pc.setup().folder, pc.setup().installed()), (other.clone(), None), "half an app is still found");
    pc.setup().install(FIRST, "3.0.0", &|_| {}).unwrap();
    Installation::new(pc.places.clone(), Some(Path::new(&format!("{}\\", other.display())))).remove(false).unwrap();
    assert_eq!((files(&other).as_str(), read(apps.join("same.dll")).as_str()), ("note.txt", "not ours"), "removing empties only what the app brought");
    assert!(!pc.in_start_menu().exists() && !pc.on_desktop().exists() && pc.entry("InstallLocation").is_none(), "no trace of the app is left");
    assert_eq!(pc.setup().folder, pc.places.folder, "and the suggested place is suggested again");

    assert_eq!(copy_for(Path::new(r"C:\Apps\Uninstall.exe"), Path::new(r"c:\Temp\")), None, "on one drive the uninstaller can step aside");
    for far in [r"D:\Apps\Uninstall.exe", r"\\server\share\Uninstall.exe"] {
        let copy = copy_for(Path::new(far), Path::new(r"C:\Temp\")).expect("from another one it sends a copy");
        assert!(copy.parent() == Some(Path::new(r"C:\Temp")) && copy.file_name().unwrap().to_str().unwrap().starts_with(LEFTOVER), "which is cleared away later");
    }
}

#[test]
fn trouble_leaves_the_app_whole() {
    let pc = Pc::new("trouble");
    let setup = pc.setup();
    let leftovers = || fs::read_dir(std::env::temp_dir()).unwrap().flatten().filter(|file| file.file_name().to_string_lossy().starts_with(LEFTOVER)).count();
    setup.install(FIRST, "1.0.0", &|_| {}).unwrap();
    setup.show_on_desktop(true).unwrap();
    {
        // Something else holds on to one file halfway through.
        use std::os::windows::fs::OpenOptionsExt;
        let _held = fs::OpenOptions::new().read(true).share_mode(1).open(pc.places.folder.join("same.dll")).unwrap();
        assert!(matches!(setup.install(SECOND, "2.0.0", &|_| {}), Err(Trouble::Other(_))), "a file in use stops an update");
    }
    assert!(!pc.root.join("Programs\\Gallery+.setup-unpacking").exists(), "which cleans up after itself");
    setup.install(SECOND, "2.0.0", &|_| {}).unwrap();
    assert_eq!(pc.files(), SECOND_FILES, "and works the next time, with no old file forgotten");
    {
        let _running = Running::new(&pc.places.folder.join(APP));
        assert!(is_known(setup.install(FIRST, "1.0.0", &|_| {}), "Gallery+ is open"), "an app that is open isn't replaced");
        assert!(is_known(setup.remove(true), "Gallery+ is open"), "or removed");
    }
    assert_eq!((pc.files().as_str(), pc.data().len()), (SECOND_FILES, 21), "all of it is still there");
    {
        // Windows runs the uninstaller from the folder it has to delete.
        let _running = Running::new(&pc.places.folder.join(REMOVER));
        setup.remove(false).unwrap();
        assert!(!pc.places.folder.exists(), "the uninstaller removes the folder it runs from");
        assert!(!pc.on_desktop().exists(), "its desktop shortcut is gone too");
        assert_eq!(leftovers(), 1, "the running uninstaller waits among the temporary files");
    }
    setup.install(FIRST, "1.0.0", &|_| {}).unwrap();
    assert_eq!(leftovers(), 0, "until the next setup clears it away");
    setup.remove(false).unwrap();
}

/// The page in a window that is never shown, used through Windows' own messages.
struct Bench(HWND);

impl Bench {
    fn new(pc: &Pc, files: Option<&'static [File]>, version: &'static str) -> Bench {
        let canvas = Canvas::new(Graphics::open().unwrap(), None, (SIZE.0 as u32, SIZE.1 as u32), 1.0).unwrap();
        let bench = Bench(hidden(Page::new(pc.setup(), files, version), canvas));
        look(|shell| shell.page.paint(&mut shell.canvas).unwrap());
        bench
    }
    fn send(&self, message: u32, wparam: usize, lparam: isize) { unsafe { SendMessageW(self.0, message, Some(WPARAM(wparam)), Some(LPARAM(lparam))); } }
    fn key(&self, key: u16) { self.send(WM_KEYDOWN, key as usize, 0); }
    fn click(&self, act: Act) {
        let (x, y) = look(|shell| shell.page.zones.iter().find(|zone| zone.act == act).unwrap_or_else(|| panic!("{act:?} isn't there")).rect.center()).unwrap();
        let at = (x as isize) | (y as isize) << 16;
        for message in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] { self.send(message, 0, at); }
    }
    fn page<R>(&self, work: impl FnOnce(&mut Page) -> R) -> R { look(|shell| { let result = work(&mut shell.page); shell.page.paint(&mut shell.canvas).unwrap(); result }).unwrap() }
    /// The heading and what can be pressed.
    fn seen(&self) -> String { self.page(|page| [Some(page.heading), page.main.map(|main| main.0), Some(page.side)].into_iter().flatten().collect::<Vec<_>>().join("|")) }
    fn detail(&self) -> String { self.page(|page| page.detail.clone()) }
    fn finish(&self) {
        let start = Instant::now();
        while self.page(|page| page.is_working()) { std::thread::sleep(Duration::from_millis(5)); self.send(WM_TIMER, 1, 0); assert!(start.elapsed() < Duration::from_secs(20), "it never ends"); }
    }
    fn is_open(&self) -> bool { unsafe { IsWindow(Some(self.0)) }.as_bool() }
    /// Saves what the page looks like, if somebody wants to see it.
    fn shot(&self, name: &str) {
        let Some(folder) = std::env::var_os("GALLERY_SHOTS") else { return };
        fs::create_dir_all(&folder).unwrap();
        look(|shell| { shell.page.paint(&mut shell.canvas).unwrap(); fs::write(Path::new(&folder).join(format!("setup-{name}.png")), shell.canvas.copy().unwrap().png().unwrap()).unwrap(); });
    }
}

impl Drop for Bench { fn drop(&mut self) { if self.is_open() { unsafe { let _ = DestroyWindow(self.0); } } } }

#[test]
fn the_pages_lead_through_it() {
    let pc = Pc::new("pages");
    let apps = pc.root.join("My apps");
    fs::create_dir_all(&apps).unwrap();

    let first = Bench::new(&pc, Some(FIRST), "1.0.0");
    assert_eq!(first.seen(), "Gallery+|Install|Cancel", "a new PC is offered the app");
    assert_eq!(first.page(|page| (page.option, page.place, page.zones.iter().map(|zone| zone.act).collect::<Vec<_>>())),
        (("Add a shortcut to the desktop", true, true), true, vec![Act::Change, Act::Option, Act::Main, Act::Side]), "with a shortcut on the desktop, unless somebody unticks it, and nothing to take back yet");
    first.shot("install");
    first.page(|page| { page.run(Act::Change); assert_eq!(page.wish.take(), Some(Wish::ChooseFolder(Some(pc.root.clone()))), "choosing begins in the nearest folder that is there"); });
    first.click(Act::Option);
    first.page(|page| page.choose(&apps));
    assert_eq!(first.page(|page| (page.installation.folder.clone(), page.option.2, page.zones.iter().any(|zone| zone.act == Act::Reset))), (apps.join("Gallery+"), false, true), "another folder can be chosen, which leaves the box as it was");
    first.shot("chosen");
    fs::write(apps.join("file"), "").unwrap();
    first.page(|page| page.choose(&apps.join("file\\x")));
    assert!(first.detail().starts_with("Windows doesn't allow") && first.page(|page| page.installation.folder == apps.join("Gallery+")), "a folder that doesn't work is explained, and the last one stays");
    first.click(Act::Reset);
    assert_eq!(first.page(|page| page.installation.folder.clone()), pc.places.folder, "and the recommended one is a click away");
    first.click(Act::Option);
    first.click(Act::Main);
    assert!(first.page(|page| page.is_working() && page.zones.is_empty()), "while it works there is nothing to press");
    first.shot("installing");
    first.send(WM_CLOSE, 0, 0);
    assert!(first.is_open(), "and the window can't be closed");
    first.finish();
    assert_eq!(first.seen(), "Gallery+ is ready|Open Gallery+|Close", "then the app can be opened");
    assert_eq!(first.detail(), "You'll find it on the desktop and in the Start menu.");
    first.shot("ready");
    assert_eq!(first.page(|page| { page.run(Act::Main); (page.wish.take(), page.installation.app()) }), (Some(Wish::Launch), pc.places.folder.join(APP)));
    assert!(pc.on_desktop().exists() && pc.setup().installed().as_deref() == Some("1.0.0"), "it really is installed");
    first.click(Act::Side);
    assert!(!first.is_open(), "the window closes");

    // With the keyboard alone.
    let again = Bench::new(&pc, Some(FIRST), "1.0.0");
    assert_eq!((again.seen().as_str(), again.page(|page| page.option.2)), ("Gallery+|Install again|Cancel", true), "the same version repairs, and a shortcut that is there stays ticked");
    again.shot("again");
    again.key(VK_TAB.0);
    assert_eq!(again.page(|page| page.focus), Some(Act::Main), "the first Tab shows where the keyboard is");
    for _ in 0..3 { again.key(VK_TAB.0); }
    assert_eq!(again.page(|page| page.focus), Some(Act::Option), "and the next ones go round");
    again.shot("keyboard");
    again.key(VK_SPACE.0);
    again.key(VK_RETURN.0);
    again.finish();
    assert!(!pc.on_desktop().exists() && again.detail() == "You'll find it in the Start menu.", "without the tick the shortcut goes away");
    again.key(VK_ESCAPE.0);
    assert!(!again.is_open());

    let again = Bench::new(&pc, Some(FIRST), "1.0.0");
    assert!(!again.page(|page| page.option.2), "and doesn't come back by itself");
    // A folder in its place, as a stand-in for a desktop that Windows protects.
    fs::create_dir(pc.on_desktop()).unwrap();
    again.click(Act::Option);
    again.click(Act::Main);
    again.finish();
    assert!(again.seen().starts_with("Gallery+ is ready") && again.detail().starts_with("Windows didn't allow"), "a protected desktop doesn't stop the installation, and the page says so");
    fs::remove_dir(pc.on_desktop()).unwrap();
    drop(again);

    let update = Bench::new(&pc, Some(SECOND), "2.0.0");
    assert_eq!((update.seen().as_str(), update.detail().as_str()), ("Gallery+|Update|Cancel", "You have version 1.0.0. This one is 2.0.0. Your favorites, albums and settings stay as they are."), "another version updates");
    update.shot("update");
    {
        let _running = Running::new(&pc.places.folder.join(APP));
        update.click(Act::Main);
        update.finish();
        assert_eq!((update.seen().as_str(), update.detail().as_str()), ("Gallery+|Try again|Close", "Gallery+ is open. Close it, then try again."), "an open app has to be closed first");
        update.shot("open");
    }
    update.click(Act::Main);
    update.finish();
    assert_eq!(pc.setup().installed().as_deref(), Some("2.0.0"), "trying again finishes the update");
    drop(update);

    let update = Bench::new(&pc, Some(FIRST), "2.0.0");
    update.page(|page| page.choose(&apps));
    assert_eq!(update.seen(), "Gallery+|Move|Cancel", "an installed app can move to another folder");
    update.shot("move");
    update.click(Act::Main);
    update.finish();
    assert_eq!((pc.entry("InstallLocation"), pc.files().as_str()), (Some(apps.join("Gallery+").display().to_string()), "none"), "and really does");
    drop(update);

    let remove = Bench::new(&pc, None, "2.0.0");
    assert_eq!((remove.seen().as_str(), remove.page(|page| (page.option.1, page.option.2, page.place))), ("Remove Gallery+?|Remove|Cancel", (true, false, false)), "without files it removes, and keeps the favorites unless asked");
    remove.shot("remove");
    remove.click(Act::Main);
    remove.finish();
    assert_eq!(remove.seen(), "Gallery+ is removed|Close", "then only closing is left");
    remove.shot("removed");
    assert!(!apps.join("Gallery+").exists() && apps.join("file").exists() && pc.data().len() == 21, "it really is gone, and nothing else");
}

#[test]
fn an_update_needs_no_clicks() {
    let pc = Pc::new("update");
    pc.setup().install(FIRST, "1.0.0", &|_| {}).unwrap();
    let before = pc.data();
    let update = |app: String| {
        let canvas = Canvas::new(Graphics::open().unwrap(), None, (SIZE.0 as u32, SIZE.1 as u32), 1.0).unwrap();
        let bench = Bench(hidden(Page::update(pc.setup(), Some(SECOND), "2.0.0", app), canvas));
        look(|shell| shell.page.paint(&mut shell.canvas).unwrap());
        bench
    };
    let finish = |bench: &Bench| bench.page(|page| { while page.is_working() { std::thread::sleep(Duration::from_millis(5)); page.tick(); } });

    // It waits for the app, which closes a moment later.
    let mut app = Running::new(&pc.places.folder.join(APP));
    let bench = update(app.0.id().to_string());
    std::thread::sleep(Duration::from_millis(300));
    assert!(bench.page(|page| page.is_working() && page.zones.is_empty()) && pc.setup().installed().as_deref() == Some("1.0.0"), "nothing is replaced while the app is open");
    assert_eq!((bench.page(|page| page.heading), bench.detail().as_str()), ("Updating Gallery+", "Version 2.0.0 is on its way. The app opens again by itself."));
    bench.shot("updating");
    app.0.kill().unwrap();
    finish(&bench);
    assert_eq!((bench.page(|page| page.wish.take()), pc.setup().installed().as_deref()), (Some(Wish::Launch), Some("2.0.0")), "then it goes on by itself, and opens the app");
    assert_eq!((pc.files().as_str(), pc.on_desktop().exists()), (SECOND_FILES, false), "without a shortcut on the desktop that nobody asked for");
    assert_eq!(bench.seen(), "Gallery+ is ready|Open Gallery+|Close", "if Windows refuses, the button is still there");
    drop(bench);

    // Another window of the app is still open.
    let other = Running::new(&pc.places.folder.join(APP));
    let bench = update("0".into());
    finish(&bench);
    assert_eq!((bench.seen().as_str(), bench.detail().as_str(), bench.page(|page| page.wish.take())), ("Updating Gallery+|Try again|Close", "Gallery+ is open. Close it, then try again.", None));
    bench.shot("update-open");
    drop(other);
    bench.page(|page| page.run(Act::Main));
    finish(&bench);
    assert_eq!(bench.page(|page| page.wish.take()), Some(Wish::Launch), "trying again opens it too");
    assert_eq!(pc.data(), before, "the favorites are as they were");
}

#[test]
fn a_screen_reader_can_use_it() {
    let pc = Pc::new("access");
    let bench = Bench::new(&pc, Some(FIRST), "1.0.0");
    let walk = || {
        let root: IRawElementProviderFragment = begin(bench.0, &Screen).cast().unwrap();
        bench.send(WM_TIMER, 1, 0);
        let mut all = Vec::new();
        let mut next = unsafe { root.Navigate(NavigateDirection_FirstChild) }.ok();
        while let Some(one) = next {
            let simple: IRawElementProviderSimple = one.cast().unwrap();
            all.push((unsafe { BSTR::try_from(&simple.GetPropertyValue(UIA_NamePropertyId).unwrap()).unwrap().to_string() }, simple));
            next = unsafe { one.Navigate(NavigateDirection_NextSibling) }.ok();
        }
        all
    };
    let names: Vec<String> = walk().into_iter().map(|one| one.0).collect();
    for name in ["A photo explorer for your folders, with favorites, albums, pinned folders and film simulation recipes.", "Install to (recommended)", "Change where the app is installed", "Add a shortcut to the desktop", "Install", "Cancel"] {
        assert!(names.iter().any(|one| one == name), "{name} is missing in {names:?}");
    }
    let find = |name: &str| walk().into_iter().find(|one| one.0 == name).unwrap_or_else(|| panic!("{name} isn't there")).1;
    unsafe {
        let tick: IToggleProvider = find("Add a shortcut to the desktop").GetPatternProvider(UIA_TogglePatternId).unwrap().cast().unwrap();
        tick.Toggle().unwrap();
        assert!(!bench.page(|page| page.option.2));
        assert_eq!(tick.ToggleState().unwrap(), ToggleState_Off);
        find("Install").GetPatternProvider(UIA_InvokePatternId).unwrap().cast::<IInvokeProvider>().unwrap().Invoke().unwrap();
    }
    bench.finish();
    assert!(pc.setup().installed().is_some() && !pc.on_desktop().exists());
    find("Open Gallery+");
    pc.setup().remove(false).unwrap();
}

/// Draws the pictures for the README into the folder in GALLERY_DOCS.
#[test]
#[ignore = "needs a folder for the pictures, given in GALLERY_DOCS"]
fn pictures_for_the_readme() {
    let docs = PathBuf::from(std::env::var_os("GALLERY_DOCS").expect("GALLERY_DOCS"));
    let pc = Pc::new("readme");
    let mut shown = Installation::new(Places { folder: r"C:\Users\You\AppData\Local\Programs\Gallery+".into(), ..pc.places.clone() }, None);
    let mut canvas = Canvas::new(Graphics::open().unwrap(), None, ((SIZE.0 * 1.5) as u32, (SIZE.1 * 1.5) as u32), 1.5).unwrap();
    let mut save = |page: &mut Page, name: &str| { page.paint(&mut canvas).unwrap(); fs::write(docs.join(name), canvas.copy().unwrap().png().unwrap()).unwrap(); };
    save(&mut Page::new(shown.clone(), Some(FIRST), "1.0.0"), "setup.png");
    shown = pc.setup();
    let mut page = Page::new(shown, Some(FIRST), "1.0.0");
    page.run(Act::Main);
    while page.is_working() { std::thread::sleep(Duration::from_millis(5)); page.tick(); }
    save(&mut page, "setup-done.png");
}

#[test]
fn long_paths_are_shortened() {
    let path = r"C:\Users\Somebody\AppData\Local\Programs\Gallery+";
    let plain = |text: String| text.replace('\u{200B}', "").replace('\u{A0}', " ");
    assert_eq!(plain(short(path, |_| true)), path);
    assert_eq!(plain(short(path, |text| text.chars().filter(|&letter| letter != '\u{200B}').count() < 40)), "C:\\\u{2026}\\AppData\\Local\\Programs\\Gallery+");
}
