//! Looks for a newer version once, when the app opens. If somebody wants it, its setup is fetched and takes over.
//! GitHub is only asked which version is the newest. Nothing about the user or the PC is sent.

use crate::app::{Act, AfterEvent, App, Ask, AskFor, Focus};
use crate::desk::Message;
use crate::media::join;
use crate::web;
use kit::json::Json;
use std::hash::{BuildHasher, Hasher};
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const SETUP: &str = "GalleryPlusSetup.exe";
const FOLDER: &str = "GalleryPlus-update-";
/// A setup is a few megabytes. Anything much larger isn't one.
const MOST: u64 = 200 << 20;

pub type Version = [u32; 3];

/// A newer version, and the setup that installs it.
#[derive(Clone, PartialEq, Debug)]
pub struct Update { pub version: Version, address: String, size: u64, sha256: String }

/// Where versions are published.
#[derive(Clone, Debug)]
pub struct Source { newest: String, releases: String }

impl Default for Source {
    fn default() -> Source {
        // Set when the app is built to try out updating with a server on this PC.
        match option_env!("GALLERY_TRY_RELEASES") {
            Some(home) => Source { newest: format!("{home}latest"), releases: format!("{home}download/") },
            None => Source { newest: "https://api.github.com/repos/BugKillR/gallery-plus/releases/latest".into(), releases: "https://github.com/BugKillR/gallery-plus/releases/download/".into() },
        }
    }
}

/// As in "0.2.0", with or without a v.
pub fn version(text: &str) -> Option<Version> {
    let mut version = [0; 3];
    let parts: Vec<&str> = text.trim_start_matches('v').split('.').collect();
    if parts.len() > 3 { return None; }
    for (to, part) in version.iter_mut().zip(parts) { *to = part.parse().ok()?; }
    Some(version)
}

pub fn current() -> Version { version(env!("CARGO_PKG_VERSION")).unwrap_or_default() }

pub fn spoken([major, minor, patch]: Version) -> String { format!("{major}.{minor}.{patch}") }

/// The setup leaves a list beside the app. A copy without it was built by hand, and the setup wouldn't replace it.
pub fn is_installed() -> bool { std::env::current_exe().is_ok_and(|app| app.with_file_name("installed-files.txt").is_file()) }

impl Source {
    /// The newest version, or none if this is it.
    fn find(&self, current: Version) -> io::Result<Option<Update>> {
        let answer = web::get(&self.newest, 4 << 20, &AtomicBool::new(false), &|_| {})?;
        let answer = std::str::from_utf8(&answer).ok().and_then(Json::read).ok_or(ErrorKind::InvalidData)?;
        Ok(self.read(&answer, current))
    }

    fn read(&self, release: &Json, current: Version) -> Option<Update> {
        let version = version(release.get("tag_name").text()?).filter(|version| *version > current)?;
        // Published, but its setup may not be there yet.
        let file = release.get("assets").list()?.iter().find(|file| file.get("name").text() == Some(SETUP))?;
        // Only this project's own files, and only with a checksum to compare them with.
        let address = file.get("browser_download_url").text().filter(|address| address.starts_with(&self.releases))?.to_owned();
        let sha256 = file.get("digest").text()?.strip_prefix("sha256:").filter(|sum| sum.len() == 64)?.to_lowercase();
        let size = file.get("size").whole().and_then(|size| u64::try_from(size).ok()).filter(|size| (1..=MOST).contains(size))?;
        Some(Update { version, address, size, sha256 })
    }
}

impl Update {
    /// Fetches the setup into a new folder of its own, once it is sure that it arrived whole. Returns where it is.
    fn fetch(&self, temporary: &Path, cancel: &AtomicBool, progress: &dyn Fn(f32)) -> io::Result<String> {
        let setup = web::get(&self.address, self.size as usize, cancel, &|done| progress(done as f32 / self.size as f32))?;
        if setup.len() as u64 != self.size || web::sha256(&setup)? != self.sha256 { return Err(ErrorKind::InvalidData.into()); }
        let folder = temporary.join(format!("{FOLDER}{:016x}", std::hash::RandomState::new().build_hasher().finish()));
        std::fs::create_dir(&folder)?;
        let path = join(&folder.to_string_lossy(), SETUP);
        if let Err(error) = std::fs::write(&path, setup) { let _ = std::fs::remove_dir_all(&folder); return Err(error); }
        Ok(path)
    }
}

/// Deletes setups that have done their work. One that is still in use stays until next time.
fn clear_leftovers(temporary: &Path) {
    for folder in std::fs::read_dir(temporary).into_iter().flatten().flatten() { if folder.file_name().to_string_lossy().starts_with(FOLDER) { let _ = std::fs::remove_dir_all(folder.path()); } }
}

/// Starts the setup, which waits until this app has closed.
pub fn start(setup: &str) -> io::Result<()> {
    let mut command = std::process::Command::new(setup);
    command.arg("/update").arg(std::process::id().to_string()).current_dir(std::env::temp_dir());
    if let Some(folder) = option_env!("GALLERY_TRY_FOLDER") { command.args(["/try", folder]); }
    command.spawn().map(|_| ())
}

impl App {
    /// Asked once, when the app opens. Being offline is nothing to bother anybody with.
    pub fn look_for_update(&self) {
        let (post, source) = (self.post.clone(), self.source.clone());
        std::thread::spawn(move || { clear_leftovers(&std::env::temp_dir()); post.send(Message::Newest(source.find(current()))); });
    }

    pub fn take_newest(&mut self, newest: io::Result<Option<Update>>) {
        match newest {
            Ok(newest) => self.update = newest,
            Err(error) => return self.data.log(&format!("Looking for an update failed: {error}")),
        }
        // Whoever has begun something in the meantime isn't interrupted. The button in the side bar is there then.
        let busy = self.ask.is_some() || self.menu.is_some() || self.large.open || self.job.is_some() || self.grab.is_some() || self.focus == Focus::Search || self.photos.iter().any(|photo| photo.selected);
        if !busy { self.ask_to_update(); }
    }

    pub fn ask_to_update(&mut self) {
        let Some(update) = &self.update else { return };
        if self.job.is_some() { return; }
        let detail = format!("Gallery+ {} is here. You have {}.\n\nThe app closes for a moment and opens again by itself. Your favorites, albums and settings stay.", spoken(update.version), spoken(current()));
        self.show_update("Update available", detail, "Update", "Later", None);
    }

    fn show_update(&mut self, title: &str, detail: String, yes: &'static str, no: &'static str, part: Option<f32>) {
        self.close_film();
        self.menu = None;
        self.focus = Focus::Zone(if yes.is_empty() { Act::AskSide } else { Act::AskMain });
        self.ask = Some(Ask { title: title.into(), detail, yes, no, field: None, wrong: None, part, about: AskFor::Update, cutting: None });
        self.dirty = true;
    }

    /// The answer to what is shown about an update.
    pub fn answer_update(&mut self, yes: bool) {
        if let Some(cancel) = self.fetching.take() { cancel.store(true, Ordering::Relaxed); return; }
        let Some(update) = self.update.clone().filter(|_| yes && self.job.is_none()) else { return };
        let cancel = Arc::new(AtomicBool::new(false));
        self.fetching = Some(cancel.clone());
        self.show_update("Updating", format!("Getting version {}. The app then closes for a moment and opens again by itself.", spoken(update.version)), "", "Cancel", Some(0.0));
        let (post, shown) = (self.post.clone(), AtomicU32::new(0));
        std::thread::spawn(move || {
            let result = update.fetch(&std::env::temp_dir(), &cancel, &|part| {
                // Once for every percent is enough.
                let percent = (part * 100.0) as u32;
                if shown.swap(percent, Ordering::Relaxed) != percent { post.send(Message::FetchedPart(cancel.clone(), part)); }
            });
            post.send(Message::Fetched(cancel, result));
        });
    }

    /// Whether this is about the download that is on screen, and not about one that was stopped.
    fn is_fetching(&self, which: &Arc<AtomicBool>) -> bool { self.fetching.as_ref().is_some_and(|now| Arc::ptr_eq(now, which)) }

    pub fn take_part(&mut self, which: Arc<AtomicBool>, part: f32) { if self.is_fetching(&which) && let Some(ask) = &mut self.ask { ask.part = Some(part); } }

    pub fn take_setup(&mut self, which: Arc<AtomicBool>, setup: io::Result<String>) {
        if !self.is_fetching(&which) { return; }
        match setup {
            // The page stays until the app closes.
            Ok(setup) => self.after.push(AfterEvent::Update(setup)),
            Err(error) => self.fail_update(&error, if error.kind() == ErrorKind::InvalidData { "The download arrived damaged. Nothing was changed." } else { "The new version couldn't be downloaded. Check the internet connection, then try again." }),
        }
    }

    pub fn fail_update(&mut self, error: &io::Error, detail: &str) {
        self.fetching = None;
        self.data.log(&format!("Updating failed: {error}"));
        self.show_update("The update didn't work", detail.into(), "Try again", "Later", None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::Bench;
    use crate::samples::{scratch, trip};
    use kit::windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    /// A server on this PC. It answers every path it knows with a head and a body, and waits before the last part of slow ones.
    fn server(pages: Vec<(&'static str, String, Vec<u8>)>) -> (String, Arc<AtomicU32>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let (home, asked) = (format!("http://{}/", listener.local_addr().unwrap()), Arc::new(AtomicU32::new(0)));
        let count = asked.clone();
        std::thread::spawn(move || for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            count.fetch_add(1, Ordering::Relaxed);
            let (mut request, mut part) = (Vec::new(), [0; 1024]);
            while !request.windows(4).any(|end| end == b"\r\n\r\n") { match stream.read(&mut part) { Ok(read) if read > 0 => request.extend_from_slice(&part[..read]), _ => break } }
            let request = String::from_utf8_lossy(&request).into_owned();
            assert!(request.contains("User-Agent: GalleryPlus/") && !request.contains("Cookie"), "{request}");
            let path = request.split(' ').nth(1).unwrap_or("").to_owned();
            let Some((_, head, body)) = pages.iter().find(|page| page.0 == path) else { let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"); continue };
            let slow = path.ends_with("slow");
            let status = if head.starts_with("Location: ") { "302 Found" } else { "200 OK" };
            let _ = stream.write_all(format!("HTTP/1.1 {status}\r\nConnection: close\r\n{head}\r\n\r\n").as_bytes());
            for piece in body.chunks(20_000) { if stream.write_all(piece).is_err() { break; } if slow { std::thread::sleep(Duration::from_millis(150)); } }
        });
        (home, asked)
    }

    fn length(body: &[u8]) -> String { format!("Content-Length: {}", body.len()) }

    fn answer(tag: &str, address: &str, setup: &[u8], sum: &str) -> String {
        format!(r#"{{"tag_name":"{tag}","assets":[{{"name":"notes.txt","size":3,"browser_download_url":"https://example.com/notes.txt"}},{{"name":"GalleryPlusSetup.exe","size":{},"digest":"sha256:{sum}","browser_download_url":"{address}"}}]}}"#, setup.len())
    }

    #[test]
    fn only_newer_versions_of_this_project_count() {
        assert_eq!((version("v0.2.0"), version("1.4"), version("v10.0.3")), (Some([0, 2, 0]), Some([1, 4, 0]), Some([10, 0, 3])));
        assert_eq!((version("next"), version("1.2.3.4"), version("1.2-beta"), version("")), (None, None, None, None));
        assert!(current() > [0, 1, 0] && version("0.10.0") > version("0.9.9"));
        let source = Source { newest: String::new(), releases: "https://github.com/BugKillR/gallery-plus/releases/download/".into() };
        let ours = "https://github.com/BugKillR/gallery-plus/releases/download/v0.3.0/GalleryPlusSetup.exe";
        let sum = "AB".repeat(32);
        let read = |text: &str| source.read(&Json::read(text).unwrap(), [0, 2, 0]);
        assert_eq!(read(&answer("v0.3.0", ours, b"setup", &sum)), Some(Update { version: [0, 3, 0], address: ours.into(), size: 5, sha256: "ab".repeat(32) }));
        assert_eq!(read(&answer("v0.2.0", ours, b"setup", &sum)), None, "this one");
        assert_eq!(read(&answer("v0.1.9", ours, b"setup", &sum)), None, "an older one");
        assert_eq!(read(&answer("v0.3.0", "https://example.com/GalleryPlusSetup.exe", b"setup", &sum)), None, "a file from elsewhere");
        assert_eq!(read(&answer("v0.3.0", ours, b"setup", "")), None, "nothing to compare it with");
        assert_eq!(read(&answer("v0.3.0", ours, b"", &sum)), None, "an empty file");
        assert_eq!(read(r#"{"tag_name":"v0.3.0","assets":[]}"#), None, "its setup isn't there yet");
        assert_eq!(read(r#"{"message":"Not Found"}"#), None);
    }

    #[test]
    fn a_setup_arrives_whole_or_not_at_all() {
        let work = scratch("update");
        std::fs::create_dir_all(&work).unwrap();
        let setup: Vec<u8> = (0..250_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let sum = web::sha256(&setup).unwrap();
        let half = setup[..100_000].to_vec();
        let (home, _) = server(vec![("/whole", length(&setup), setup.clone()), ("/unsure", "X: y".into(), setup.clone()), ("/moved", "Location: /whole\r\nContent-Length: 0".into(), Vec::new()), ("/cut", length(&setup), half.clone()), ("/half", length(&half), half), ("/slow", length(&setup), setup.clone())]);
        let update = |path: &str, sha256: &str| Update { version: [9, 0, 0], address: format!("{home}{path}"), size: setup.len() as u64, sha256: sha256.into() };
        let go = AtomicBool::new(false);
        let steps = std::cell::RefCell::new(Vec::new());
        let path = update("whole", &sum).fetch(Path::new(&work), &go, &|part| steps.borrow_mut().push(part)).unwrap();
        assert!(path.ends_with(SETUP) && std::fs::read(&path).unwrap() == setup);
        assert!(steps.borrow().is_sorted() && steps.borrow().last() == Some(&1.0));
        for (path, what) in [("unsure", "a server doesn't have to say how long it is"), ("moved", "and may send the app on to another place, as GitHub does")] { assert!(update(path, &sum).fetch(Path::new(&work), &go, &|_| {}).is_ok(), "{what}"); }
        clear_leftovers(Path::new(&work));
        for (path, sum, what) in [("half", sum.as_str(), "too short"), ("whole", &"0".repeat(64), "not what was published")] {
            assert_eq!(update(path, sum).fetch(Path::new(&work), &go, &|_| {}).unwrap_err().kind(), ErrorKind::InvalidData, "{what}");
        }
        for path in ["cut", "nowhere"] { assert!(update(path, &sum).fetch(Path::new(&work), &go, &|_| {}).is_err(), "{path}"); }
        assert_eq!(update("slow", &sum).fetch(Path::new(&work), &AtomicBool::new(true), &|_| {}).unwrap_err().kind(), ErrorKind::Interrupted);
        assert_eq!(std::fs::read_dir(&work).unwrap().count(), 0, "nothing is left behind, neither of failures nor of old setups");
    }

    /// Asks the real place, as a very old version would.
    #[test]
    #[ignore = "needs the internet"]
    fn github_answers() {
        let update = Source::default().find([0, 0, 1]).unwrap().expect("a version with a setup and its checksum");
        assert!(update.version >= [0, 1, 0] && update.address.ends_with(SETUP), "{update:?}");
        println!("{update:?}");
    }

    #[test]
    fn a_new_version_is_offered_once() {
        let work = scratch("offer");
        let home = trip(&work);
        let setup: Vec<u8> = vec![7; 100_000];
        let sum = web::sha256(&setup).unwrap();
        let mut b = Bench::open(&work, &home, (1440, 850), 1.25);
        let newer = |path: &str, sum: &str| Some(Update { version: [9, 1, 0], address: path.into(), size: 100_000, sha256: sum.into() });
        let (server, asked) = server(vec![("/slow", length(&setup), setup.clone()), ("/latest", "X: y".into(), answer("v9.1.0", "http://127.0.0.1:1/download/x", &setup, &sum).into_bytes())]);

        // As the app does when it opens
        b.app.source = Source { newest: format!("{server}latest"), releases: "http://127.0.0.1:1/download/".into() };
        b.app.look_for_update();
        b.wait("the answer", |app| app.ask.is_some());
        b.settle();
        assert!(b.app.ask.as_ref().unwrap().detail.starts_with("Gallery+ 9.1.0 is here. You have "), "it is offered");
        b.shot("update-offer");
        b.tap(VK_ESCAPE);
        assert!(b.app.ask.is_none() && b.app.fetching.is_none(), "later is fine");
        b.shot("update-later");
        std::thread::sleep(Duration::from_millis(300));
        b.settle();
        assert_eq!(asked.load(Ordering::Relaxed), 1, "and nobody is asked again");

        // It waits in the side bar, and whoever is busy isn't interrupted.
        b.tap(VK_RETURN);
        assert!(b.app.large.open || b.app.ask.is_none());
        b.app.view();
        b.settle();
        b.app.take_newest(Ok(newer("nowhere", &sum)));
        assert!(b.app.large.open && b.app.ask.is_none(), "somebody looking at a photo goes on looking");
        b.tap(VK_ESCAPE);
        b.app.take_newest(Err(io::Error::other("offline")));
        assert!(b.app.ask.is_none() && b.app.update.is_some(), "being offline is only written down");

        // The download fails, and can be tried again.
        b.click(&Act::Update);
        assert!(b.app.ask.is_some());
        b.click(&Act::AskMain);
        b.wait("the failure", |app| app.fetching.is_none());
        b.settle();
        assert_eq!(b.app.ask.as_ref().map(|ask| (ask.title.as_str(), ask.yes)), Some(("The update didn't work", "Try again")));
        b.shot("update-failed");
        b.app.update = newer(&format!("{server}slow"), &sum);
        b.tap(VK_RETURN);
        b.wait("some of it", |app| app.ask.as_ref().is_some_and(|ask| ask.part.is_some_and(|part| part > 0.3)));
        b.shot("update-loading");
        b.tap(VK_RETURN);
        assert!(b.app.ask.is_none() && b.app.fetching.is_none(), "it can be stopped, by the only button there is");
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(900) { b.step(); std::thread::sleep(Duration::from_millis(10)); }
        assert!(b.app.ask.is_none() && b.app.after.is_empty(), "and nothing comes of it");

        // This time it is let through.
        b.app.ask_to_update();
        b.settle();
        b.click(&Act::AskMain);
        b.wait("the setup", |app| !app.after.is_empty());
        let Some(AfterEvent::Update(path)) = b.app.after.pop() else { panic!("no setup") };
        assert_eq!(std::fs::read(&path).unwrap(), setup);
        std::fs::remove_dir_all(Path::new(&path).parent().unwrap()).unwrap();

        // Files on their way come first.
        b.app.fetching = None;
        b.app.ask = None;
        b.app.job = Some(Default::default());
        b.app.ask_to_update();
        assert!(b.app.ask.is_none());
        b.app.close();

        // In a narrow window there is only its sign.
        let mut b = { drop(b); Bench::open(&work, &home, (900, 700), 1.0) };
        b.app.update = newer("nowhere", &sum);
        b.app.dirty = true;
        b.settle();
        b.shot("update-narrow");
        b.click(&Act::Update);
        assert!(b.app.narrow && b.app.ask.is_some());
    }
}
