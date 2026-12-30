//! Work done beside the window. The window says what it needs right now, most urgent first, and says so again whenever that changes.
//! So nothing waits behind pictures that were scrolled past long ago.

use crate::film::{self, News};
use crate::marks::Marks;
use crate::media::{self, FolderEntry, Glance, Kind, Listing, MediaFile, Shot};
use crate::meta::Info;
use crate::pictures::{self, Loaded, Shape};
use crate::veil::Veil;
use kit::windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use kit::windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use kit::windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
use kit::windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use kit::{Icon, Pixels};
use std::collections::VecDeque;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use crate::data::Move;
use crate::jobs::JobResult;
use crate::update::Update;

/// Which small picture is meant.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SmallKey { Photo(u32), Info(u32), Mini(u32, u8), Person(u32) }

/// What the side bar starts with.
pub struct Roots { pub places: Vec<(String, String, Icon)>, pub pinned: Vec<(String, bool)> }

/// Everything the window hears from elsewhere.
pub enum Message {
    Counting(u64, usize),
    Listed(u64, io::Result<Listing>),
    Small(SmallKey, Shape, Option<Pixels>),
    Glance(u32, io::Result<Glance>),
    Details(u32, Option<Info>),
    About(u32, Option<Info>, Option<(u32, u32)>),
    Preview(u32, Shape, Loaded),
    Sharp(u32, Shape, Loaded),
    Changed(u64),
    Roots(u32, Roots),
    Inside(u32, Vec<(FolderEntry, bool)>),
    Leaf(u32, bool),
    Space(String, Option<(u64, u64)>),
    JobAt(usize, String),
    Transferred { result: JobResult, target: String, moving: bool, photos: bool },
    Undone { back: Vec<Move>, of: usize },
    /// The photos that were meant for an album.
    Gathered(u64, Vec<Shot>),
    Recycled { gone: Vec<String>, of: usize, what: String, folder: Option<String> },
    Film(u32, News),
    /// The photo in which somebody chooses a cover image.
    Cutting(u32, Option<Pixels>),
    /// How far looking for faces is, and which search that is.
    Faces(Arc<AtomicBool>, crate::people::Progress),
    /// What GitHub says about the newest version, how much of its setup is there, and where it is in the end.
    Newest(io::Result<Option<Update>>),
    FetchedPart(Arc<AtomicBool>, f32),
    Fetched(Arc<AtomicBool>, io::Result<String>),
}

/// The way to the window, from any thread.
#[derive(Clone, Default)]
pub struct Post { queue: Arc<Mutex<Vec<Message>>>, window: Arc<AtomicIsize> }

impl Post {
    pub fn aim(&self, window: HWND) { self.window.store(window.0 as isize, Ordering::Release); }

    pub fn send(&self, message: Message) {
        let first = { let mut queue = self.queue.lock().unwrap(); queue.push(message); queue.len() == 1 };
        let window = self.window.load(Ordering::Acquire);
        // One call is enough, because the window then takes all there is.
        if first && window != 0 { unsafe { let _ = PostMessageW(Some(HWND(window as *mut _)), WM_APP, WPARAM(0), LPARAM(0)); } }
    }

    pub fn take(&self) -> Vec<Message> { std::mem::take(&mut *self.queue.lock().unwrap()) }
}

pub enum Task { Small(SmallKey, MediaFile, Shape), Glance(u32, String, Arc<Veil>), About(u32, MediaFile), Face(u32, crate::people::Cover, Shape) }

#[derive(PartialEq, Clone, Copy)]
enum Key { Small(SmallKey, Shape), Glance(u32), About(u32) }

impl Task {
    fn key(&self) -> Key { match self { Task::Small(key, _, shape) => Key::Small(*key, *shape), Task::Glance(id, ..) => Key::Glance(*id), Task::About(id, _) => Key::About(*id), Task::Face(who, _, shape) => Key::Small(SmallKey::Person(*who), *shape) } }
}

#[derive(Default)]
struct Board { wanted: VecDeque<Task>, busy: Vec<Key>, idle: VecDeque<(u32, MediaFile)>, closed: bool }

/// A whole photo to load. A sharp one is for looking closer.
pub struct Large { pub id: u32, pub file: MediaFile, pub shape: Shape, pub sharp: bool }

#[derive(Default)]
struct LargeBoard { wanted: VecDeque<Large>, busy: Vec<(u32, Shape)>, still_wanted: Vec<(u32, Shape)>, closed: bool }

pub struct Desk { board: Arc<(Mutex<Board>, Condvar)>, large: Arc<(Mutex<LargeBoard>, Condvar)> }

impl Desk {
    pub fn open(post: Post, favorites: Arc<Marks>) -> Desk {
        let desk = Desk { board: Default::default(), large: Default::default() };
        let threads = std::thread::available_parallelism().map_or(4, usize::from).saturating_sub(2).clamp(2, 8);
        for _ in 0..threads {
            let (board, post, favorites) = (desk.board.clone(), post.clone(), favorites.clone());
            std::thread::spawn(move || {
                kit::system::start_com();
                // Drawing and scrolling go first.
                unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL); }
                work(&board, &post, &favorites);
            });
        }
        for _ in 0..2 {
            let (board, post) = (desk.large.clone(), post.clone());
            std::thread::spawn(move || {
                unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
                work_large(&board, &post);
            });
        }
        desk
    }

    /// Replaces what was wanted before. What is being worked on already goes on.
    pub fn want(&self, tasks: Vec<Task>) {
        let (board, more) = &*self.board;
        let mut board = board.lock().unwrap();
        if tasks.is_empty() && board.wanted.is_empty() { return; }
        board.wanted = tasks.into();
        let busy = std::mem::take(&mut board.busy);
        board.wanted.retain(|task| !busy.contains(&task.key()));
        board.busy = busy;
        more.notify_all();
    }

    /// Reads the settings of these photos while nothing else is going on.
    pub fn later(&self, photos: impl Iterator<Item = (u32, MediaFile)>) {
        let (board, more) = &*self.board;
        board.lock().unwrap().idle = photos.collect();
        more.notify_all();
    }

    pub fn want_large(&self, tasks: Vec<Large>) {
        let (board, more) = &*self.large;
        let mut board = board.lock().unwrap();
        board.still_wanted = tasks.iter().map(|task| (task.id, task.shape)).collect();
        board.wanted = tasks.into();
        let busy = std::mem::take(&mut board.busy);
        board.wanted.retain(|task| !busy.contains(&(task.id, task.shape)));
        board.busy = busy;
        more.notify_all();
    }

    /// Nothing is happening any more. For the checks.
    #[cfg(test)]
    pub fn is_quiet(&self) -> bool {
        let (board, large) = (self.board.0.lock().unwrap(), self.large.0.lock().unwrap());
        board.wanted.is_empty() && board.busy.is_empty() && board.idle.is_empty() && large.wanted.is_empty() && large.busy.is_empty()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        { let (board, more) = &*self.board; let mut board = board.lock().unwrap(); board.wanted.clear(); board.idle.clear(); board.closed = true; more.notify_all(); }
        { let (board, more) = &*self.large; let mut board = board.lock().unwrap(); board.wanted.clear(); board.still_wanted.clear(); board.closed = true; more.notify_all(); }
    }
}

/// A file that makes Windows' own parts stumble must not end the app.
pub fn careful<T>(work: impl FnOnce() -> T) -> Option<T> { catch_unwind(AssertUnwindSafe(work)).ok() }

fn work((board, more): &(Mutex<Board>, Condvar), post: &Post, favorites: &Marks) {
    enum Next { Task(Task), Details(u32, MediaFile) }
    loop {
        let next = {
            let mut board = board.lock().unwrap();
            loop {
                if board.closed { return; }
                if let Some(task) = board.wanted.pop_front() { let key = task.key(); board.busy.push(key); break Next::Task(task); }
                if let Some((id, file)) = board.idle.pop_front() { break Next::Details(id, file); }
                board = more.wait(board).unwrap();
            }
        };
        let task = match next {
            Next::Details(id, file) => { post.send(Message::Details(id, careful(|| pictures::details(&file)).flatten())); continue; }
            Next::Task(task) => task,
        };
        let key = task.key();
        post.send(match task {
            Task::Small(key, file, shape) => Message::Small(key, shape, careful(|| pictures::thumbnail(&file, shape)).flatten()),
            Task::Glance(id, folder, veil) => Message::Glance(id, careful(|| media::look_into(&folder, &veil, favorites)).unwrap_or(Err(io::ErrorKind::Other.into()))),
            Task::Face(who, cover, shape) => {
                let (Shape::Fit(side, _) | Shape::Cover(side, _)) = shape;
                Message::Small(SmallKey::Person(who), shape, careful(|| pictures::cover(&media::describe(&cover.path).ok()?, cover.turn, &cover.cut, side)).flatten())
            }
            Task::About(id, file) => { let (info, size) = careful(|| pictures::about(&file)).unwrap_or_default(); Message::About(id, info, size) }
        });
        board.lock().unwrap().busy.retain(|busy| *busy != key);
    }
}

fn work_large((board, more): &(Mutex<LargeBoard>, Condvar), post: &Post) {
    loop {
        let task = {
            let mut board = board.lock().unwrap();
            loop {
                if board.closed { return; }
                if let Some(task) = board.wanted.pop_front() { board.busy.push((task.id, task.shape)); break task; }
                board = more.wait(board).unwrap();
            }
        };
        let key = (task.id, task.shape);
        let wanted = || board.lock().unwrap().still_wanted.contains(&key);
        let loaded = careful(|| {
            if task.file.kind == Kind::Video { return Loaded { picture: film::still(&task.file.path), ..Default::default() }; }
            pictures::load(&task.file, task.shape, &wanted)
        }).unwrap_or_default();
        // What was given up halfway isn't a photo that can't be shown.
        if wanted() || loaded.picture.is_some() { post.send(if task.sharp { Message::Sharp(task.id, task.shape, loaded) } else { Message::Preview(task.id, task.shape, loaded) }); }
        board.lock().unwrap().busy.retain(|busy| *busy != key);
    }
}

// ---- Watching a folder ----

pub struct Watch(kit::windows::Win32::Foundation::HANDLE);

impl Watch {
    /// Tells the window whenever something in the folder changes.
    pub fn start(folder: &str, deep: bool, visit: u64, post: Post) -> kit::windows::core::Result<Watch> {
        use kit::windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_EVENT, WAIT_OBJECT_0};
        use kit::windows::Win32::Storage::FileSystem::*;
        use kit::windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForMultipleObjects, WaitForSingleObject};
        struct Owned(HANDLE);
        // SAFETY: Windows allows these from any thread.
        unsafe impl Send for Owned {}
        // SAFETY: the thread closes what it was given once it is told to stop, and nobody else does.
        unsafe {
            let changes = FindFirstChangeNotificationW(&kit::system::wide(folder), deep, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE)?;
            let stop = CreateEventW(None, true, false, None)?;
            let (changes, end) = (Owned(changes), Owned(stop));
            std::thread::spawn(move || {
                let (changes, end) = ({ changes }, { end });
                while WaitForMultipleObjects(&[end.0, changes.0], false, INFINITE) == WAIT_EVENT(WAIT_OBJECT_0.0 + 1) {
                    post.send(Message::Changed(visit));
                    // Many changes come at once while files are being copied.
                    if WaitForSingleObject(end.0, 200) == WAIT_OBJECT_0 || FindNextChangeNotification(changes.0).is_err() { break; }
                }
                let _ = FindCloseChangeNotification(changes.0);
                WaitForSingleObject(end.0, INFINITE);
                let _ = CloseHandle(end.0);
            });
            Ok(Watch(stop))
        }
    }
}

impl Drop for Watch { fn drop(&mut self) { unsafe { let _ = kit::windows::Win32::System::Threading::SetEvent(self.0); } } }
