//! Folders that aren't to be seen. Hidden ones stay in the side bar, dimmed, until the user wants them back. Secure ones are gone from everywhere
//! but their own page, which asks for a PIN. Either way nothing on the disk is moved or changed.

use crate::app::{App, AskFor, Pane, Scope, Spot, Timer, Undo};
use crate::media::{is_folder, is_inside, is_same, parent};
use crate::vault::{LONGEST, SHORTEST, wrong_pin};
use crate::veil::Veil;
use kit::edit::Edit;
use kit::system::why;
use std::io;
use std::sync::Arc;

/// Asking for a PIN, step by step.
#[derive(Clone, PartialEq, Debug)]
pub enum PinStep {
    /// A new one, and the same once more.
    New(PinFor), Again(String, PinFor),
    /// The one there is, to go somewhere (and whether to remember the way back), or to choose another one.
    Open(Spot, bool), Old,
}

/// What a new PIN is for: a first folder, or taking the place of the old one.
#[derive(Clone, PartialEq, Debug)]
pub enum PinFor { Folder(String), Change }

/// How long the secure folders stay open after somebody left them, in milliseconds.
const OPEN_FOR: u64 = 2 * 60 * 1000;

impl App {
    /// What isn't to be seen from here. Whoever is in such a folder already sees what is in it.
    pub fn sight(&self) -> Arc<Veil> {
        let veil = &self.data.veil;
        if veil.is_empty() { return veil.clone(); }
        match self.scope { Scope::Folder | Scope::Deep => Arc::new(veil.from(&self.folder)), Scope::Secure => Arc::new(Veil { hidden: veil.hidden.clone(), secure: Vec::new() }), _ => veil.clone() }
    }

    /// Whether this can be put out of sight. Not what Windows' own places are in, or those would be gone, too. And what is behind the PIN is out of sight already.
    pub fn can_hide(&self, folder: &str) -> bool { !self.tree.places.iter().any(|place| is_inside(place, folder)) && !self.data.veil.secures(folder) }

    /// A whole drive would have no place among the secure folders.
    pub fn can_secure(&self, folder: &str) -> bool { self.can_hide(folder) && parent(folder).is_some() }

    fn fail_hiding(&mut self, error: &io::Error) {
        self.data.log(&format!("Saving what is out of sight failed: {error}"));
        self.finish(format!("That couldn't be saved. {}", why(error)), false);
    }

    // ---- Hidden folders ----

    pub fn set_hidden(&mut self, folder: &str, hidden: bool) {
        if hidden && !self.can_hide(folder) { return; }
        let name = self.name_of_folder(folder);
        if let Err(error) = self.data.hide(folder, hidden) { return self.fail_hiding(&error); }
        self.look_anew(folder);
        // Shows where it went.
        self.tree.hidden = hidden.then(|| folder.to_owned());
        if hidden && let Some(up) = parent(folder) && let Some(id) = self.tree.nodes.iter().find(|node| is_same(&node.path, up)).map(|node| node.id) { self.expand(id); }
        self.undo = if hidden { Undo::Hidden(folder.to_owned()) } else { Undo::Nothing };
        self.finish(if hidden { format!("Hid {name}. It stays in the side bar, dimmed. Right-click it there to unhide it.") } else { format!("{name} can be seen again.") }, hidden);
    }

    /// Something else is out of sight now, so everything that is shown has to be put together again.
    fn look_anew(&mut self, folder: &str) {
        self.veil_tree();
        self.count_hearts();
        self.find_people_anew();
        let here = |place: &str| is_same(place, folder) || is_inside(place, folder);
        // Whoever is in there is led out.
        if self.data.veil.covers(folder) && here(&self.folder) {
            let out = parent(folder).filter(|up| !self.data.veil.covers(up)).map_or_else(|| self.safe_folder(), str::to_owned);
            if self.scope.is_gathered() { self.folder = out; self.reload(); } else { self.open_folder(&out, None); }
        } else { self.reload(); }
        if let Some(up) = parent(folder) { self.reread_tree(vec![up.to_owned()]); }
    }

    /// A folder that everybody may see, for where one has to go.
    pub fn safe_folder(&self) -> String {
        let fine = |folder: &&String| !self.data.veil.covers(folder) && is_folder(folder);
        self.data.last_folder.iter().chain(&self.tree.places).find(fine).cloned().unwrap_or("C:\\".into())
    }

    // ---- Secure folders ----

    /// Puts a folder behind the PIN. The first time, the user chooses one.
    pub fn ask_secure(&mut self, folder: String) {
        if !self.can_secure(&folder) { return; }
        self.data.vault.look_again();
        if self.data.vault.has_pin() { self.make_secure(&folder); } else { self.ask_pin(PinStep::New(PinFor::Folder(folder))); }
    }

    fn make_secure(&mut self, folder: &str) {
        let name = self.name_of_folder(folder);
        // The people in there are forgotten, too, and nothing may put them back meanwhile.
        self.stop_finding();
        if let Err(error) = self.data.secure(folder, true) { return self.fail_hiding(&error); }
        self.forget_ways();
        self.look_anew(folder);
        self.undo = Undo::Nothing;
        self.finish(format!("{name} is behind your PIN now. In Gallery+ it is only shown under Secure folders."), false);
    }

    /// Only from the page of the secure folders, so the PIN was asked for already.
    pub fn make_open(&mut self, folder: &str) {
        if !self.unlocked { return; }
        let name = self.name_of_folder(folder);
        if let Err(error) = self.data.secure(folder, false) { return self.fail_hiding(&error); }
        if self.data.vault.folders.is_empty() { self.unlocked = false; self.cancel(Timer::Lock); let safe = self.safe_folder(); self.open_folder(&safe, None); }
        self.look_anew(folder);
        self.finish(format!("{name} is shown among the folders again."), false);
    }

    /// Whether the PIN is needed to go there.
    pub fn is_behind_pin(&self, to: &Spot) -> bool { !self.unlocked && self.is_secret(to) }
    fn is_secret(&self, spot: &Spot) -> bool { spot.scope == Scope::Secure || !spot.scope.is_gathered() && self.data.veil.secures(&spot.folder) }

    /// Whether something is shown that only the PIN opens.
    pub fn is_in_secure(&self) -> bool { self.unlocked && self.is_secret(&self.here()) }

    /// The open folder is one of the secure ones itself, rather than in one of them.
    pub fn is_secure_root(&self) -> bool { self.data.vault.folders.iter().any(|folder| is_same(folder, &self.folder)) }

    /// They stay open as long as one of them is on the screen. The time only runs from when it was left, or the window put away.
    pub fn mind_secure(&mut self, on_screen: bool) {
        if !self.unlocked { return; }
        if on_screen && self.is_in_secure() { self.cancel(Timer::Lock); } else if !self.is_set(Timer::Lock) { self.set(Timer::Lock, OPEN_FOR); }
    }

    /// The app closes. Whoever opens it again within that time doesn't need the PIN, either.
    pub fn leave_secure(&mut self) {
        if !self.unlocked { return; }
        self.mind_secure(false);
        let left = self.time_until(Timer::Lock).unwrap_or(0);
        if let Err(error) = self.data.vault.leave_open(left) { self.data.log(&format!("Keeping the secure folders open failed: {error}")); }
    }

    pub fn find_open(&mut self) { if let Some(left) = self.data.vault.take_open() { self.unlocked = true; self.set(Timer::Lock, left.min(OPEN_FOR)); } }

    /// Closes the secure folders. Nothing of them is left on the screen or on the way back.
    pub fn lock(&mut self) {
        if !self.unlocked { return; }
        self.unlocked = false;
        self.cancel(Timer::Lock);
        let here = self.here();
        self.forget_ways();
        if self.is_secret(&here) || self.data.veil.secures(&self.folder) {
            let folder = self.safe_folder();
            if self.is_secret(&here) { (self.ask, self.undo) = (None, Undo::Nothing); self.go_on(Spot { folder, scope: Scope::Nothing, at: None }, false); } else { self.folder = folder; }
        }
        self.dirty = true;
    }

    /// The ways back and forward don't lead to where only the PIN does.
    fn forget_ways(&mut self) {
        if self.unlocked { return; }
        let (veil, safe) = (self.data.veil.clone(), self.safe_folder());
        for way in self.ways() {
            way.retain(|spot| spot.scope != Scope::Secure && (spot.scope.is_gathered() || !veil.secures(&spot.folder)));
            for spot in way { if veil.secures(&spot.folder) { spot.folder.clone_from(&safe); } }
        }
    }

    // ---- The PIN ----

    pub fn ask_pin(&mut self, step: PinStep) {
        let (title, detail, yes) = match &step {
            PinStep::New(_) => ("Choose a PIN", format!("{SHORTEST} to {LONGEST} digits. It opens your secure folders in Gallery+. The files stay where they are and aren't locked themselves, so other programs can still open them."), "Next"),
            PinStep::Again(..) => ("The same PIN once more", String::new(), "Set PIN"),
            PinStep::Open(..) => ("Enter your PIN", "It opens your secure folders.".into(), "Open"),
            PinStep::Old => ("Enter your PIN", "Then you can choose another one.".into(), "Next"),
        };
        self.ask(title.into(), detail, yes, Some(""), AskFor::Pin(step));
        if let Some(ask) = &mut self.ask && matches!(ask.about, AskFor::Pin(_)) { ask.field = Some(Edit::secret(LONGEST)); }
    }

    /// Returns what is wrong with what was typed.
    pub fn answer_pin(&mut self, step: PinStep, pin: &str) -> Option<String> {
        match step {
            PinStep::New(what) => { if let Some(wrong) = wrong_pin(pin) { return Some(wrong); } self.ask_pin(PinStep::Again(pin.to_owned(), what)); }
            PinStep::Again(first, _) if first != pin => return Some("That isn't the same PIN.".into()),
            PinStep::Again(_, what) => {
                if let Err(error) = self.data.vault.set_pin(pin) { return Some(why(&error)); }
                match what { PinFor::Folder(folder) => self.make_secure(&folder), PinFor::Change => self.finish("Your PIN is another one now.".into(), false) }
            }
            PinStep::Open(to, remember) => {
                if let Err(wrong) = self.data.vault.try_pin(pin) { return Some(wrong); }
                self.unlocked = true;
                self.go(to, remember);
            }
            PinStep::Old => { if let Err(wrong) = self.data.vault.try_pin(pin) { return Some(wrong); } self.ask_pin(PinStep::New(PinFor::Change)); }
        }
        None
    }

    // ---- The pinned folders in the side bar ----

    /// Shows or hides them all, so that they don't push Windows' own places out of sight.
    pub fn toggle_pins(&mut self) {
        self.data.pins_open = !self.data.pins_open;
        self.data.save_settings();
        self.scrolls[Pane::Tree as usize].to = 0.0;
        // The open folder may only have been marked where it can't be seen any more, or the other way around.
        self.tree.forget_click();
        self.reveal_in_tree();
        self.tree.show = None;
        self.dirty = true;
    }
}
