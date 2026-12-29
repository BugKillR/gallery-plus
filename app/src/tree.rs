//! The folders in the side bar. They are one flat list, in which the insides of an expanded folder follow right after it.

use crate::app::{Act, App, Glide, Pane, Scope};
use crate::desk::{Message, Roots};
use crate::marks::Marks;
use crate::media::{self, FolderEntry, is_folder, is_inside, is_leaf, is_same, name_of, parent};
use kit::Icon;
use kit::windows::Win32::UI::Shell::*;

pub struct Node {
    pub id: u32, pub name: String, pub path: String, pub depth: usize, pub icon: Icon, pub hearts: usize,
    /// One of the folders the user keeps at the top.
    pub pinned: bool,
    pub expanded: bool,
    /// Has no folders inside, so there is nothing to expand.
    pub leaf: bool,
    pub angle: Glide,
    /// The folders inside were asked for and aren't in the list yet.
    reading: bool,
}

/// A step of the way to the open folder.
pub struct Crumb { pub name: String, pub path: String }

#[derive(Default)]
pub struct Tree {
    pub nodes: Vec<Node>,
    /// The row of the open folder.
    pub current: Option<u32>,
    /// Windows' own places and the drives, whether they are pinned or not.
    places: Vec<String>,
    request: u32,
    clicked: Option<u32>,
    /// The folder that is still being looked for.
    goal: Option<String>,
    pub show: Option<u32>,
}

impl Tree {
    pub fn find(&self, id: u32) -> Option<&Node> { self.nodes.iter().find(|node| node.id == id) }
    pub fn find_mut(&mut self, id: u32) -> Option<&mut Node> { self.nodes.iter_mut().find(|node| node.id == id) }
    fn place(&self, id: u32) -> Option<usize> { self.nodes.iter().position(|node| node.id == id) }

    pub fn count_hearts(&mut self, favorites: &Marks) { for node in &mut self.nodes { node.hearts = favorites.count_in(&node.path); } }

    /// Where the insides of a row end.
    fn end(&self, at: usize) -> usize { let depth = self.nodes[at].depth; (at + 1..self.nodes.len()).find(|&next| self.nodes[next].depth <= depth).unwrap_or(self.nodes.len()) }

    fn collapse(&mut self, id: u32) {
        let Some(at) = self.place(id) else { return };
        let end = self.end(at);
        (self.nodes[at].expanded, self.nodes[at].reading) = (false, false);
        self.nodes.drain(at + 1..end);
        if self.current.is_some_and(|current| self.find(current).is_none()) { self.current = None; }
    }
}

fn places() -> Vec<(String, String, Icon)> {
    let known = |name: &str, id, icon| Some((name.to_owned(), kit::system::known_folder(id)?.to_string_lossy().into_owned(), icon));
    let mut places: Vec<_> = [
        known("Pictures", &FOLDERID_Pictures, Icon::Picture), known("Videos", &FOLDERID_Videos, Icon::Film),
        known("Desktop", &FOLDERID_Desktop, Icon::Desktop), known("Downloads", &FOLDERID_Downloads, Icon::Import),
    ].into_iter().flatten().filter(|(_, path, _)| is_folder(path)).collect();
    places.extend(media::drives().into_iter().map(|(name, path)| (name, path, Icon::Drive)));
    places
}

impl App {
    /// Pinned folders first, then Windows' own places. What is expanded stays that way.
    pub fn read_roots(&mut self) {
        self.tree.request += 1;
        let (request, pins, post) = (self.tree.request, self.data.pins.clone(), self.post.clone());
        std::thread::spawn(move || {
            // Those on a drive that isn't connected come back with it.
            let pinned = pins.into_iter().filter(|pin| is_folder(pin)).map(|pin| { let leaf = is_leaf(&pin); (pin, leaf) }).collect();
            post.send(Message::Roots(request, Roots { places: places(), pinned }));
        });
    }

    pub fn take_roots(&mut self, request: u32, roots: Roots) {
        if request != self.tree.request { return; }
        self.tree.places = roots.places.iter().map(|(_, path, _)| path.clone()).collect();
        let name = |path: &str| roots.places.iter().find(|place| is_same(&place.1, path)).map_or_else(|| name_of(path).to_owned(), |place| place.0.clone());
        let mut wanted: Vec<(String, String, Icon, bool, bool)> = roots.pinned.iter().map(|(pin, leaf)| (name(pin), pin.clone(), Icon::Pin, true, *leaf)).collect();
        wanted.extend(roots.places.iter().filter(|(_, path, _)| !roots.pinned.iter().any(|(pin, _)| is_same(pin, path))).map(|(name, path, icon)| (name.clone(), path.clone(), *icon, false, false)));

        let mut before = std::mem::take(&mut self.tree.nodes);
        for (name, path, icon, pinned, leaf) in wanted {
            let known = before.iter().position(|node| node.depth == 0 && node.pinned == pinned && node.path == path && node.name == name);
            if let Some(at) = known {
                let end = (at + 1..before.len()).find(|&next| before[next].depth == 0).unwrap_or(before.len());
                self.tree.nodes.extend(before.drain(at..end));
                continue;
            }
            let node = Node { id: self.id(), hearts: self.data.favorites.count_in(&path), name, path, depth: 0, icon, pinned, expanded: false, leaf, angle: Glide::at(0.0), reading: false };
            self.tree.nodes.push(node);
        }
        if !self.folder.is_empty() { self.reveal_in_tree(); }
    }

    pub fn expand(&mut self, id: u32) {
        let lively = self.lively;
        let Some(node) = self.tree.find_mut(id).filter(|node| !node.expanded) else { return };
        (node.expanded, node.reading) = (true, true);
        node.angle.go(0.0, 90.0, if lively { 140 } else { 0 });
        let (path, post) = (node.path.clone(), self.post.clone());
        std::thread::spawn(move || {
            let inside = media::folders(&path).unwrap_or_default().into_iter().map(|entry| { let leaf = is_leaf(&entry.path); (entry, leaf) }).collect();
            post.send(Message::Inside(id, inside));
        });
    }

    pub fn toggle_node(&mut self, id: u32) {
        let lively = self.lively;
        match self.tree.find_mut(id) {
            Some(node) if node.expanded => { node.angle.go(90.0, 0.0, if lively { 140 } else { 0 }); self.tree.collapse(id); }
            _ => self.expand(id),
        }
        self.dirty = true;
    }

    pub fn take_inside(&mut self, id: u32, inside: Vec<(FolderEntry, bool)>) {
        let Some(at) = self.tree.place(id).filter(|&at| self.tree.nodes[at].reading) else { return };
        let depth = self.tree.nodes[at].depth + 1;
        let node = &mut self.tree.nodes[at];
        (node.reading, node.leaf) = (false, inside.is_empty());
        if inside.is_empty() { (node.expanded, node.angle) = (false, Glide::at(0.0)); }
        let nodes: Vec<Node> = inside.into_iter().map(|(entry, leaf)| Node {
            id: self.id(), hearts: self.data.favorites.count_in(&entry.path), name: entry.name, path: entry.path, depth, icon: Icon::Folder, pinned: false, expanded: false, leaf, angle: Glide::at(0.0), reading: false,
        }).collect();
        self.tree.nodes.splice(at + 1..at + 1, nodes);
        self.look_further();
    }

    /// Opens the way to the folder in the side bar and marks it.
    pub fn reveal_in_tree(&mut self) {
        self.tree.current = None;
        self.tree.goal = None;
        if self.scope == Scope::Favorites { return; }
        // A pinned folder can be in the list twice. The one that was clicked is the one to mark.
        if let Some(clicked) = self.tree.clicked && self.tree.find(clicked).is_some_and(|node| is_same(&node.path, &self.folder)) { self.tree.current = Some(clicked); return; }
        self.tree.clicked = None;
        self.tree.goal = Some(self.folder.clone());
        self.look_further();
    }

    /// Walks down to the folder that is looked for, as far as the list goes, and has the next part of the way read.
    fn look_further(&mut self) {
        let Some(goal) = self.tree.goal.clone() else { return };
        let leads = |node: &Node| is_same(&node.path, &goal) || is_inside(&goal, &node.path);
        let nodes = &self.tree.nodes;
        let Some(mut at) = (0..nodes.len()).filter(|&at| nodes[at].depth == 0 && leads(&nodes[at])).max_by_key(|&at| (nodes[at].path.len(), std::cmp::Reverse(at))) else { return };
        while !is_same(&nodes[at].path, &goal) {
            if !nodes[at].expanded { let id = nodes[at].id; return self.expand(id); }
            if nodes[at].reading { return; }
            let depth = nodes[at].depth + 1;
            let Some(next) = (at + 1..self.tree.end(at)).find(|&next| nodes[next].depth == depth && leads(&nodes[next])) else { self.tree.goal = None; return };
            at = next;
        }
        let id = nodes[at].id;
        (self.tree.goal, self.tree.current, self.tree.show) = (None, Some(id), Some(id));
        self.dirty = true;
    }

    /// Reads folders in the side bar again after their insides changed.
    pub fn reread_tree(&mut self, mut parents: Vec<String>) {
        parents.sort();
        parents.dedup();
        for folder in parents {
            let nodes: Vec<(u32, bool, usize)> = self.tree.nodes.iter().filter(|node| is_same(&node.path, &folder)).map(|node| (node.id, node.expanded, node.depth)).collect();
            for (id, open, depth) in nodes {
                self.tree.collapse(id);
                if open || depth == 0 { self.expand(id); continue; }
                let Some(node) = self.tree.find_mut(id) else { continue };
                node.angle = Glide::at(0.0);
                let (path, post) = (node.path.clone(), self.post.clone());
                std::thread::spawn(move || post.send(Message::Leaf(id, is_leaf(&path))));
            }
        }
        // A pinned folder may have got another name, or be gone.
        self.read_roots();
        self.reveal_in_tree();
    }

    pub fn open_node(&mut self, id: u32) {
        let Some(path) = self.tree.find(id).map(|node| node.path.clone()) else { return };
        self.tree.clicked = Some(id);
        self.open_folder(&path, None);
    }

    /// The folders on the way, starting at the closest of Windows' own places in the side bar. Only the last ones, because the first
    /// matter least. The open folder isn't among them: its name stands right below, as the title.
    pub fn crumbs(&self) -> Vec<Crumb> {
        if self.scope == Scope::Favorites || self.folder.is_empty() { return Vec::new(); }
        let start = self.tree.places.iter().filter(|place| is_same(place, &self.folder) || is_inside(&self.folder, place)).max_by_key(|place| place.len());
        let mut way = Vec::new();
        let mut at = Some(self.folder.as_str());
        while let Some(folder) = at {
            way.push(folder);
            if start.is_some_and(|start| is_same(start, folder)) { break; }
            at = parent(folder);
        }
        let mut crumbs: Vec<Crumb> = way.into_iter().skip(1).take(if self.narrow { 2 } else { 4 }).map(|path| Crumb { name: self.name_of_folder(path), path: path.to_owned() }).collect();
        crumbs.reverse();
        crumbs
    }

    // ---- Pinned folders ----

    pub fn pin_text(&self, folder: &str) -> &'static str { if self.data.is_pinned(folder) { "Unpin from side bar" } else { "Pin to side bar" } }

    pub fn toggle_pin(&mut self, folder: &str) {
        let (pin, name) = (!self.data.is_pinned(folder), self.name_of_folder(folder));
        self.data.pin(folder, pin);
        self.read_roots();
        // Shows where it went.
        if pin { self.scrolls[Pane::Tree as usize].to = 0.0; }
        if self.job.is_none() { self.finish(if pin { format!("Pinned {name} to the top of the side bar.") } else { format!("Unpinned {name}. The folder itself stays where it is.") }, false); }
    }

    /// The folder something can be dropped on or that a menu is about.
    pub fn folder_of(&self, act: &Act) -> Option<String> {
        match act {
            Act::Node(id) | Act::Expand(id) => self.tree.find(*id).map(|node| node.path.clone()),
            Act::Crumb(at) => self.crumbs().into_iter().nth(*at).map(|crumb| crumb.path),
            Act::Tile(crate::app::Tile::Folder(i)) => self.folders.get(*i).map(|folder| folder.entry.path.clone()),
            _ => None,
        }
    }
}
