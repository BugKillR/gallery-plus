//! What the setup's window shows. There is one page at a time: a question, the work, and how it went.

use crate::installation::{Installation, Result, Trouble};
use crate::{File, VERSION, wait_for};
use kit::canvas::font;
use kit::system::start_com;
use kit::theme::*;
use kit::ui::{Kind, Role, Touch, Ui, Zone};
use kit::{Canvas, Rect};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;

/// The size of the window's inside.
pub const SIZE: (f32, f32) = (704.0, 402.0);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act { Change, Reset, Option, Main, Side }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step { Install, Update, Remove, Open }

/// What only the window can do.
#[derive(PartialEq, Eq, Debug)]
pub enum Wish { ChooseFolder(Option<PathBuf>), Launch, Close }

pub struct Page {
    pub installation: Installation,
    files: Option<&'static [File]>,
    version: &'static str,
    pub heading: &'static str,
    pub detail: String,
    pub main: Option<(&'static str, Step)>,
    pub side: &'static str,
    /// The box to tick, whether it is shown, and whether it is ticked.
    pub option: (&'static str, bool, bool),
    pub place: bool,
    work: Option<Work>,
    /// The app that is closing to be updated.
    closing: Option<String>,
    pub wish: Option<Wish>,
    pub dirty: bool,
    pub zones: Vec<Zone<Act>>,
    pub hot: Option<Act>,
    down: Option<Act>,
    pub focus: Option<Act>,
    /// The keyboard is in use, so it is shown where it is.
    by_keys: bool,
}

/// What goes on in the background. The answer says whether Windows refused the shortcut on the desktop.
struct Work { step: Step, progress: Arc<AtomicU32>, thread: JoinHandle<Result<bool>> }

impl Page {
    pub fn new(installation: Installation, files: Option<&'static [File]>, version: &'static str) -> Page {
        let option = if files.is_some() { ("Add a shortcut to the desktop", true, installation.belongs_on_desktop()) } else { ("Also delete favorites, albums, people, pins and settings", true, false) };
        let mut page = Page {
            installation, files, version, heading: "", detail: String::new(), main: None, side: "", option, place: false, work: None, closing: None, wish: None, dirty: true,
            zones: Vec::new(), hot: None, down: None, focus: None, by_keys: false,
        };
        if page.files.is_some() { page.ask_to_install(); } else { page.show("Remove Gallery+?", "Your photos and videos stay where they are. Your favorites and albums are kept for the next time, unless you tick the box.".into(), Some(("Remove", Step::Remove)), "Cancel", true, false); }
        page
    }

    /// Asked for in the app already, so it begins right away, and opens the app again in the end.
    pub fn update(installation: Installation, files: Option<&'static [File]>, version: &'static str, app: String) -> Page {
        let mut page = Page::new(installation, files, version);
        page.closing = Some(app);
        page.show("Updating Gallery+", format!("Version {version} is on its way. The app opens again by itself."), None, "Close", false, false);
        page.start(Step::Update);
        page
    }

    fn show(&mut self, heading: &'static str, detail: String, main: Option<(&'static str, Step)>, side: &'static str, option: bool, place: bool) {
        (self.heading, self.detail, self.main, self.side, self.option.1, self.place, self.dirty) = (heading, detail, main, side, option, place, true);
        self.focus = Some(if main.is_some() { Act::Main } else { Act::Side });
    }

    fn ask_to_install(&mut self) {
        const SAFE: &str = "Your favorites, albums and settings stay as they are.";
        let new = self.version;
        let (detail, main) = match self.installation.installed() {
            None => ("A photo explorer for your folders, with favorites, albums, pinned folders and film simulation recipes.".into(), "Install"),
            Some(old) if self.installation.moves() => (format!("Version {new} goes to the new folder, and the app leaves the old one. {SAFE}"), if old == new { "Move" } else { "Update" }),
            Some(old) if old == new => (format!("Version {new} is already on this PC. Installing it again repairs it and keeps your favorites, albums and settings."), "Install again"),
            Some(old) => (format!("You have version {old}. This one is {new}. {SAFE}"), "Update"),
        };
        self.show("Gallery+", detail, Some((main, Step::Install)), "Cancel", true, true);
    }

    /// Nothing can be pressed then. It takes seconds, and stopping halfway would leave the app broken.
    pub fn is_working(&self) -> bool { self.work.is_some() }

    pub fn run(&mut self, act: Act) {
        if self.is_working() { return; }
        self.dirty = true;
        match act {
            Act::Option => self.option.2 = !self.option.2,
            // The nearest folder that is there already. The app's own usually isn't yet.
            Act::Change => self.wish = Some(Wish::ChooseFolder(self.installation.folder.ancestors().skip(1).find(|folder| folder.is_dir()).map(Path::to_owned))),
            Act::Reset => { self.installation.unchoose(); self.ask_to_install(); }
            Act::Side => self.wish = Some(Wish::Close),
            Act::Main => if let Some((_, step)) = self.main { self.start(step); }
        }
    }

    pub fn choose(&mut self, picked: &Path) {
        self.dirty = true;
        match self.installation.choose(picked) {
            Ok(()) => self.ask_to_install(),
            Err(Trouble::Known(text)) => self.detail = text.into(),
            Err(Trouble::Other(text)) => self.detail = text,
        }
    }

    fn start(&mut self, step: Step) {
        if step == Step::Open { self.wish = Some(Wish::Launch); return; }
        let (installation, ticked, files, version, progress) = (self.installation.clone(), self.option.2, self.files, self.version, Arc::new(AtomicU32::new(0)));
        let (done, closing) = (progress.clone(), self.closing.take());
        let thread = std::thread::spawn(move || {
            start_com();
            if let Some(app) = closing { wait_for(&app); }
            let Some(files) = files.filter(|_| step != Step::Remove) else { return installation.remove(ticked).map(|()| false) };
            installation.install(files, version, &|part| done.store((part * 1000.0) as u32, Ordering::Relaxed))?;
            // Protection against ransomware, for one, keeps unknown programs off the desktop. The app is installed all the same.
            Ok(installation.show_on_desktop(ticked).is_err() && ticked)
        });
        self.work = Some(Work { step, progress, thread });
        self.dirty = true;
    }

    /// Called again and again while something goes on.
    pub fn tick(&mut self) {
        self.dirty |= self.is_working();
        let Some(work) = self.work.take_if(|work| work.thread.is_finished()) else { return };
        let ticked = self.option.2;
        match work.thread.join().unwrap_or_else(|_| Err(Trouble::Other("Something unexpected happened.".into()))) {
            Ok(_) if work.step == Step::Remove => self.show("Gallery+ is removed", "Your photos and videos are still where they were.".into(), None, "Close", false, false),
            Ok(refused) => {
                let detail = if refused { "Windows didn't allow a shortcut on the desktop. You'll find the app in the Start menu." } else if ticked { "You'll find it on the desktop and in the Start menu." } else { "You'll find it in the Start menu." };
                self.show("Gallery+ is ready", detail.into(), Some(("Open Gallery+", Step::Open)), "Close", false, false);
                if work.step == Step::Update { self.wish = Some(Wish::Launch); }
            }
            Err(trouble) => {
                let (heading, detail) = match trouble { Trouble::Known(text) => (self.heading, text.into()), Trouble::Other(text) => ("That didn't work", text) };
                self.show(heading, detail, Some(("Try again", work.step)), "Close", false, self.files.is_some());
            }
        }
    }

    // ---- Mouse and keyboard ----

    pub fn at(&self, x: f32, y: f32) -> Option<Act> { self.zones.iter().rfind(|zone| zone.rect.contains(x, y)).map(|zone| zone.act) }

    pub fn mouse_move(&mut self, at: Option<(f32, f32)>) {
        let hot = at.and_then(|(x, y)| self.at(x, y));
        if hot != self.hot { self.hot = hot; self.dirty = true; }
    }

    pub fn mouse_down(&mut self, x: f32, y: f32) {
        self.down = self.at(x, y);
        (self.by_keys, self.dirty) = (false, true);
        if self.down.is_some() { self.focus = self.down; }
    }

    pub fn mouse_up(&mut self, x: f32, y: f32) {
        let down = self.down.take();
        self.dirty = true;
        if down.is_some() && down == self.at(x, y) { self.run(down.expect("just checked")); }
    }

    pub fn tab(&mut self, back: bool) {
        let at = self.zones.iter().position(|zone| Some(zone.act) == self.focus);
        let count = self.zones.len();
        if count == 0 { return; }
        let next = match at { _ if !self.by_keys && at.is_some() => at.unwrap_or(0), Some(at) => (at + if back { count - 1 } else { 1 }) % count, None => 0 };
        (self.focus, self.by_keys, self.dirty) = (Some(self.zones[next].act), true, true);
    }

    /// Enter presses the button the keyboard is on, or else the main one.
    pub fn enter(&mut self) { let act = self.focus.filter(|act| *act != Act::Option).unwrap_or(if self.main.is_some() { Act::Main } else { Act::Side }); self.run(act); }
    pub fn space(&mut self) { if let Some(act) = self.focus { self.run(act); } }

    pub fn close(&mut self) { if !self.is_working() { self.wish = Some(Wish::Close); } }

    // ---- Drawing ----

    pub fn paint(&mut self, canvas: &mut Canvas) -> kit::windows::core::Result<()> {
        self.dirty = false;
        canvas.begin(PAGE);
        let mut ui = Ui::new(canvas, Touch { hot: self.hot, down: self.down, focus: self.focus.filter(|_| self.by_keys) });
        let (left, width, bottom) = (40.0, 360.0, SIZE.1 - 36.0);
        ui.c.logo(Rect::new(SIZE.0 - 48.0 - 224.0, (SIZE.1 - 8.0 - 224.0) / 2.0, 224.0, 224.0));

        // The plus is red wherever the name stands, as in the logo.
        let large = font(30.0, INK).bold();
        let line = ui.c.line(large);
        if let Some((before, after)) = self.heading.split_once('+') {
            let x = left + ui.c.width(before, large);
            ui.c.text(before, Rect::new(left, 28.0, width, line), large);
            ui.c.text("+", Rect::new(x, 28.0, 40.0, line), large.color(HEART));
            ui.c.text(after, Rect::new(x + ui.c.width("+", large), 28.0, width, line), large);
        } else { ui.c.text(self.heading, Rect::new(left, 28.0, width, line), large); }
        ui.c.text(&self.detail, Rect::new(left, 28.0 + line + 12.0, width, 160.0), font(15.0, QUIET).height(23.0).wraps());

        let mut y = bottom - 38.0;
        if let Some(work) = &self.work {
            let doing = match work.step { Step::Remove => "Removing", Step::Update => "Updating", _ => "Installing" };
            ui.meter(left, bottom - 21.0, 320.0, work.progress.load(Ordering::Relaxed) as f32 / 1000.0);
            ui.c.text(doing, Rect::new(left, bottom - 21.0 - 12.0 - 18.0, width, 18.0), font(14.0, QUIET));
        } else {
            let mut x = left;
            if let Some((label, _)) = self.main {
                let w = ui.button_size(label, Kind::Primary).0.max(116.0);
                ui.button(Act::Main, Rect::new(x, y, w, 38.0), label, Kind::Primary, true);
                x += w + 8.0;
            }
            // Alone, the way out is the main button.
            let (kind, w) = if self.main.is_some() { (Kind::Ghost, ui.button_size(self.side, Kind::Ghost).0 + 12.0) } else { (Kind::Primary, 116.0) };
            ui.button(Act::Side, Rect::new(x, y, w, 38.0), self.side, kind, true);
            if self.option.1 { y -= 22.0 + 18.0; ui.tick(Act::Option, left, y, self.option.0, self.option.2); }
            if self.place { y -= 20.0; draw_place(&mut ui, &self.installation, left, width, y); }
        }
        // As one reads, and as the Tab key goes.
        ui.zones.sort_by(|one, other| (one.rect.y.round(), one.rect.x).partial_cmp(&(other.rect.y.round(), other.rect.x)).unwrap_or(std::cmp::Ordering::Equal));
        self.zones = ui.zones;
        canvas.end()
    }
}

/// Where the app goes, with the buttons to change that.
fn draw_place(ui: &mut Ui<Act>, installation: &Installation, left: f32, width: f32, bottom: f32) {
    let change = ui.button_size("Change", Kind::Plain);
    let chosen = installation.is_chosen();
    let words = width - change.0 - 16.0;
    let label = if installation.is_suggested() { "Install to (recommended)" } else { "Install to" };
    let small = font(13.0, INK).height(18.0).wraps();
    let path = short(&installation.folder.display().to_string(), |text| ui.c.measure(text, small, words).1 <= 37.0);
    let text = 18.0 + 3.0 + ui.c.measure(&path, small, words).1;
    let buttons = change.1 + if chosen { 4.0 + 28.0 } else { 0.0 };
    let middle = bottom - text.max(buttons) / 2.0;
    ui.c.text(label, Rect::new(left, middle - text / 2.0, words, 18.0), font(13.0, QUIET));
    ui.c.text(&path, Rect::new(left, middle - text / 2.0 + 21.0, words, 36.0), small);
    let r = Rect::new(left + width - change.0, middle - buttons / 2.0, change.0, change.1);
    ui.button(Act::Change, r, "Change", Kind::Plain, true).name("Change where the app is installed");
    if chosen { ui.button(Act::Reset, Rect::new(r.x, r.bottom() + 4.0, r.w, 28.0), "Reset", Kind::Ghost, true).name("Go back to the first folder").role(Role::Button); }
}

/// The path as it is shown: it breaks between folders rather than inside their names, and leaves some out if there are too many.
pub fn short(path: &str, fits: impl Fn(&str) -> bool) -> String {
    let shown = |path: &str| path.replace(' ', "\u{A0}").replace('\\', "\u{200B}\\");
    let parts: Vec<&str> = path.split('\\').collect();
    (0..parts.len().saturating_sub(2)).map(|out| if out == 0 { shown(path) } else { shown(&format!("{}\\\u{2026}\\{}", parts[0], parts[1 + out..].join("\\"))) }).find(|text| fits(text)).unwrap_or_else(|| shown(path))
}

/// Shown instead of anything else on a PC that is too old.
pub fn too_old(installation: Installation) -> Page {
    let mut page = Page::new(installation, Some(&[]), VERSION);
    page.show("Gallery+", "Gallery+ needs Windows 10 version 2004 or later.".into(), None, "Close", false, false);
    page
}
