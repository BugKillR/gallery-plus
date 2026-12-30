//! Draws the window. Nothing in it is kept from one time to the next: where things are follows from what the app knows,
//! and every place that can be clicked is noted down on the way.

use crate::app::{Act, App, Bar, Edge, Focus, Folder, Line, Pane, Scope, Scroll, Show, Small, Tile};
use crate::covers::{CIRCLE, Cutting};
use crate::data::{Album, DETAILS, SIDE, TileSize};
use crate::desk::{SmallKey, Task};
use crate::input::{ASK_FONT, Grab, SEARCH_FONT, SHOWS, SORTS, thumb};
use crate::large::{Shown, clock};
use crate::media::MediaFile;
use crate::persons::Person;
use crate::pictures::Shape;
use crate::tree::{HEADING, TreeLine};
use crate::update::spoken;
use crate::veil::Veil;
use crate::words::{count, join, number, size};
use kit::canvas::font;
use kit::theme::*;
use kit::ui::{Kind, Role, Touch, Ui};
use kit::{Canvas, Icon, Rect};
use std::sync::Arc;
use std::time::Instant;

type Pen<'c> = Ui<'c, Act>;

pub const NARROW_BELOW: f32 = 1100.0;
const HEART_CIRCLE: Color = 0xB3000000;

/// What is still missing for this picture of the window, most urgent first.
#[derive(Default)]
struct Needs { now: Vec<Task>, soon: Vec<Task>, later: Vec<Task>, frame: u64, scale: f32, veil: Arc<Veil> }

impl Needs {
    fn glance(&self, folder: &Folder) -> Option<Task> { (folder.glance.is_none() && !folder.closed).then(|| Task::Glance(folder.id, folder.entry.path.clone(), self.veil.clone())) }

    fn shape(&self, w: f32, h: f32, turn: u8, cover: bool) -> Shape {
        let (w, h) = ((w * self.scale).round() as u32, (h * self.scale).round() as u32);
        let (w, h) = if turn % 2 == 1 { (h, w) } else { (w, h) };
        if cover { Shape::Cover(w, h) } else { Shape::Fit(w, h) }
    }
}

/// Notes that a small picture is in use, and asks for it if there is none of this size.
fn need(list: &mut Vec<Task>, frame: u64, key: SmallKey, file: &MediaFile, small: &mut Small, shape: Shape) {
    small.used = frame;
    if small.shape != Some(shape) { list.push(Task::Small(key, file.clone(), shape)); }
}

pub fn paint(app: &mut App, c: &mut Canvas) -> kit::windows::core::Result<()> {
    let passed = app.drawn.elapsed().as_secs_f32().min(0.05);
    app.drawn = Instant::now();
    app.frame += 1;
    (app.dirty, app.moving) = (false, false);
    take_pictures(app, c);
    app.auto_scroll();
    app.scroll_albums(passed);
    for scroll in &mut app.scrolls {
        let way = scroll.to - scroll.at;
        if way.abs() < 0.4 || !app.lively { scroll.at = scroll.to; } else { scroll.at += way * (1.0 - (-passed * 18.0).exp()); app.moving = true; }
    }

    c.begin(PAGE);
    let all = c.area();
    let mut needs = Needs { frame: app.frame, scale: c.scale, veil: app.sight(), ..Default::default() };
    let focus = match &app.focus { Focus::Zone(act) => Some(act.clone()), _ => None };
    let touch = Touch { hot: if app.auto.is_some() { None } else { app.hot.clone() }, down: app.down.clone(), focus };
    let mut ui = Ui::new(c, touch);

    (app.wide, app.narrow) = (all.w, all.w < NARROW_BELOW);
    let (side, details_wide) = if app.full { (0.0, 0.0) } else { app.widths() };
    let (side, info) = (ui.c.snap(side), if matches!(app.current, Some(Tile::Folder(_) | Tile::Photo(_))) { ui.c.snap(details_wide) } else { 0.0 });
    let middle = Rect::new(side, 0.0, (all.w - side - info).max(0.0), all.h);
    app.large.stage = middle.cut(0.0, 0.0, 0.0, if app.full { 0.0 } else { 60.0 });
    app.large.whole = app.full;
    if !app.full { side_bar(&mut ui, app, Rect::new(0.0, 0.0, side, all.h)); }
    if app.large.open { large(&mut ui, app, middle); } else if app.scope == Scope::Nothing { blank(&mut ui, app, middle); } else {
        let top = head(&mut ui, app, middle);
        let bottom = foot(&mut ui, app, middle);
        sheet(&mut ui, app, Rect::new(middle.x, top, middle.w, (bottom - top).max(0.0)), &mut needs);
    }
    if info > 0.0 { details(&mut ui, app, Rect::new(middle.right(), 0.0, info, all.h), &mut needs); }
    if !app.narrow && !app.full { edge(&mut ui, app, Edge::Side, side, all.h); }
    if info > 0.0 { edge(&mut ui, app, Edge::Details, middle.right(), all.h); }
    if app.ask.is_some() { question(&mut ui, app, all); }
    if app.menu.is_some() { menu(&mut ui, app, all); }
    tip(&mut ui, app, all);

    app.zones = std::mem::take(&mut ui.zones);
    drop(ui);
    let mut tasks = needs.now;
    tasks.append(&mut needs.soon);
    tasks.append(&mut needs.later);
    app.ask_for(tasks);
    if app.frame.is_multiple_of(30) { app.forget_old(); }
    let glides = [&app.highlight, &app.large.slide, &app.large.zoom, &app.large.spin].iter().any(|glide| glide.is_moving());
    app.moving |= glides || !app.pops.is_empty() || app.tree.nodes.iter().any(|node| node.angle.is_moving());
    if !app.large.slide.is_moving() && !app.large.dragging && (app.large.before.is_some() || app.large.after.is_some()) { (app.large.before, app.large.after) = (None, None); }
    if !app.large.is_zoomed() && !app.large.zoom.is_moving() { app.large.sharp = None; }
    app.pops.retain(|(_, start)| start.elapsed().as_millis() < 320);
    app.look_under_mouse();
    c.end()
}

/// Puts pictures that were made in the meantime on the graphics card, but no more than fit between two pictures of the screen.
fn take_pictures(app: &mut App, c: &Canvas) {
    let start = Instant::now();
    let mut fresh = std::mem::take(&mut app.fresh).into_iter();
    for (key, shape, pixels) in fresh.by_ref() {
        let picture = pixels.and_then(|pixels| c.upload(&pixels).ok());
        let frame = app.frame;
        if let Some(small) = app.small_mut(key) {
            if picture.is_some() || small.picture.is_none() { small.picture = picture; }
            (small.shape, small.used) = (Some(shape), frame);
        }
        if start.elapsed().as_millis() >= 6 { break; }
    }
    app.fresh = fresh.collect();
    app.moving |= !app.fresh.is_empty();
    let stage = app.large.stage;
    app.large.scale = c.scale;
    app.large.upload(c);
    if let Some(cutting) = app.ask.as_mut().and_then(|ask| ask.cutting.as_mut()) { cutting.upload(c); }
    if let Some(film) = &mut app.large.film && let Err(error) = film.fetch(c) { app.data.log(&format!("Showing a video failed: {}", error.message())); }
    // A photo that moves shows its next picture when it is due.
    if app.large.open && let Some(i) = app.chosen() {
        let id = app.photos[i].id;
        if let Some(next) = app.large.play_tape(c, id) { app.set(crate::app::Timer::Tape, next); }
    }
    // The first time, or in a window of another size, the photo is needed in another size.
    if stage.w > 0.0 && app.large.open && let Some(i) = app.chosen() {
        let photo = &app.photos[i];
        if !photo.is_video() && app.large.kept(photo.id).is_some_and(|kept| kept.shape != app.large.shape(photo.turn)) { app.want_large(); }
    }
}

/// A line that can be dragged. It lights up when the mouse is on it, and more so while it is held at its usual place.
fn edge(ui: &mut Pen, app: &App, edge: Edge, x: f32, h: f32) {
    let act = Act::Edge(edge);
    let usual = match edge { Edge::Side => app.data.side == SIDE, Edge::Details => app.data.details == DETAILS };
    let held = matches!(app.grab, Some(Grab::Edge(..)));
    if ui.is_hot(&act) { ui.c.fill(Rect::new(x - 1.0, 0.0, 2.0, h), 0.0, if held && usual { 0xFFB4B4B4 } else { 0xFF5C5C5C }); }
    ui.zone(act, Rect::new(x - 1.0, 0.0, 7.0, h)).role(Role::None).no_focus().arrow();
}

fn heart_mark(c: &Canvas, r: Rect, on: bool) { c.icon(Icon::Heart, r, if on { HEART } else { INK }, on.then_some(HEART), 1.9); }

/// The tick and the heart pop when they are set by hand: small, then a little too large, then as they are.
fn popped(app: &App, act: &Act) -> f32 {
    let Some((_, start)) = app.pops.iter().rev().find(|(popped, _)| popped == act) else { return 1.0 };
    let part = (start.elapsed().as_secs_f32() / 0.32).min(1.0);
    let ease = |part: f32| 1.0 - (1.0 - part) * (1.0 - part);
    if part < 0.55 { 0.6 + 0.6 * ease(part / 0.55) } else { 1.2 - 0.2 * ease((part - 0.55) / 0.45) }
}

// ---- Side bar ----

fn side_bar(ui: &mut Pen, app: &mut App, r: Rect) {
    ui.c.upright(r.right() - ui.c.thin(), r.y, r.h, LINE);
    let (name, under) = (font(15.0, WHITE).bold(), font(12.0, FAINT));
    let (first, second) = (ui.c.line(name), ui.c.line(under));
    let brand = if app.narrow { 32.0 } else { (first + second).max(32.0) };
    ui.c.logo(Rect::new(15.0, 13.0 + (brand - 32.0) / 2.0, 32.0, 32.0));
    if !app.narrow {
        let y = 13.0 + (brand - first - second) / 2.0;
        let w = ui.c.text("Gallery", Rect::new(59.0, y, 150.0, first), name).min(0.0) + ui.c.width("Gallery", name);
        ui.c.text("+", Rect::new(59.0 + w, y, 30.0, first), name.color(HEART));
        ui.c.text("Photo explorer", Rect::new(59.0, y + first, 170.0, second), under);
    }
    let top = 38.0 + brand;
    let row = |at: usize| Rect::new(12.0, top + at as f32 * 40.0, r.w - 24.0, 38.0);
    let (rows, here, in_album) = (app.side_rows(), app.row(), matches!(app.scope, Scope::Album(_)));
    if here.is_some() { ui.c.fill(row(0).moved(0.0, app.highlight.now() * 40.0), 6.0, CONTROL); }
    let last = rows.len() - 1;
    for (at, (act, icon, name)) in rows.into_iter().enumerate() {
        // Most of them show something. The others only open a menu or a window.
        let (r, place, albums) = (row(at), matches!(act, Act::Scope(_)), act == Act::Albums);
        let (on, hot) = (here == Some(at as f32) || albums && in_album, ui.is_hot(&act));
        if !place && (on || hot) { ui.c.fill(r, 6.0, if on { CONTROL } else { RAISED }); }
        ui.c.icon(icon, Rect::new(r.x + 11.0, r.y + 10.0, 18.0, 18.0), if on { WHITE } else if hot && !place { INK } else { FAINT }, None, 1.9);
        if !app.narrow {
            ui.c.label(name, Rect::new(r.x + 41.0, r.y, r.w - 45.0, r.h), font(14.0, if on { WHITE } else if hot { INK } else { QUIET }));
            if act == Act::Scope(Scope::Favorites) {
                let (hearts, words) = (number(app.hearts), font(11.0, QUIET).bold());
                let (w, h) = (ui.c.width(&hearts, words) + 16.0, ui.c.line(words) + 4.0);
                let badge = Rect::new(r.right() - 11.0 - w, r.y + (r.h - h) / 2.0, w, h);
                ui.c.card(badge, h / 2.0, CONTROL, STRONG_LINE);
                ui.c.label(&hearts, badge, words.center());
            }
        }
        ui.ring(&act, r);
        let zone = ui.zone(act, r).name(name).on(on);
        if place { zone.role(Role::Choice); }
        if app.narrow { zone.tip(name); }
    }
    if app.narrow {
        for pane in [Pane::Tree, Pane::Albums] { app.scrolls[pane as usize] = Scroll::default(); }
        new_update(ui, app, Rect::new(12.0, r.h - 50.0, r.w - 24.0, 38.0));
        return;
    }

    let (small, words) = (font(12.0, QUIET), font(13.0, INK));
    let (first, second) = (ui.c.line(small), ui.c.line(words));
    let h = 11.0 + first + 4.0 + second + 9.0 + 4.0 + 14.0;
    let card = Rect::new(12.0, r.h - 12.0 - h, r.w - 25.0, h);
    let (drive, text, used) = match &app.space {
        Some((root, Some(Some((free, total))))) => (format!("Free on {}", root.trim_end_matches('\\')), format!("{} of {}", size(*free), size(*total)), 1.0 - *free as f32 / *total as f32),
        Some((root, None)) => (format!("Free on {}", root.trim_end_matches('\\')), String::new(), 0.0),
        _ => ("This place".into(), "Free space isn't known".into(), 0.0),
    };
    ui.c.card(card, 6.0, PANEL, LINE);
    let inside = card.cut(15.0, 11.0, 15.0, 14.0);
    ui.c.text(&drive, Rect { h: first, ..inside }, small);
    ui.c.text(&text, Rect::new(inside.x, inside.y + first + 4.0, inside.w + 12.0, second), words);
    ui.meter(inside.x, inside.bottom() - 4.0, inside.w, used);
    let start = row(last).bottom() + 14.0;
    let end = if new_update(ui, app, Rect::new(card.x, card.y - 50.0, card.w, 38.0)) { card.y - 58.0 } else { card.y };
    let all = Rect::new(12.0, start, r.w - 13.0, end - start);
    let below = albums(ui, app, all);
    tree(ui, app, all.cut(0.0, below, 0.0, 0.0));
}

/// A newer version that is waiting. False if there is none.
fn new_update(ui: &mut Pen, app: &App, r: Rect) -> bool {
    let Some(update) = &app.update else { return false };
    let (act, enabled, version) = (Act::Update, app.job.is_none(), spoken(update.version));
    let hot = enabled && ui.is_hot(&act);
    let strength = if enabled { 1.0 } else { 0.4 };
    ui.c.fill(r, 6.0, if hot { HOVER } else { CONTROL });
    ui.c.icon(Icon::Import, Rect::new(r.x + 11.0, r.y + 10.0, 18.0, 18.0), faded(WHITE, strength), None, 1.9);
    if !app.narrow {
        ui.c.label("New update", Rect::new(r.x + 41.0, r.y, r.w - 52.0, r.h), font(14.0, faded(WHITE, strength)));
        ui.c.label(&version, Rect::new(r.x + 41.0, r.y, r.w - 54.0, r.h), font(12.0, faded(QUIET, strength)).right());
    }
    ui.ring(&act, r);
    let zone = ui.zone(act, r).name(format!("New update, version {version}")).enabled(enabled);
    if app.narrow { zone.tip(format!("New update, version {version}")); }
    true
}

/// How high a row of the side bar is.
pub const NODE: f32 = 31.0;

/// The albums. They stay in sight while the folders below are scrolled, and leave them more than half of the place. Returns how much they took.
fn albums(ui: &mut Pen, app: &mut App, r: Rect) -> f32 {
    let words = font(12.0, FAINT);
    let first = ui.c.line(words);
    ui.c.text("Albums", Rect::new(r.x + 11.0, r.y, r.w, first), words);
    ui.icon_button(Act::NewAlbum, Rect::new(r.right() - 42.0, r.y + (first - 24.0) / 2.0, 26.0, 24.0), Icon::Plus, 14.0, true).tip("New album");
    let (many, most) = (app.data.albums.len(), ((r.h * 0.42 / NODE) as usize).max(1));
    let list = Rect::new(r.x, r.y + first + 6.0, r.w, many.min(most) as f32 * NODE);
    let scroll = &mut app.scrolls[Pane::Albums as usize];
    (scroll.view, scroll.content) = (list, many as f32 * NODE);
    scroll.to = scroll.to.clamp(0.0, scroll.most());
    scroll.at = scroll.at.min(scroll.most());
    let scroll = *scroll;
    ui.clip(list);
    for (at, one) in app.data.albums.iter().enumerate().skip((scroll.at / NODE) as usize).take(most + 1) {
        let held = matches!(app.grab, Some(Grab::Album { id, moving: true, .. }) if id == one.id);
        album(ui, app, one, Rect::new(r.x, ui.c.snap(list.y + at as f32 * NODE - scroll.at), r.w - 11.0, NODE), held);
    }
    // A line between two albums shows where the one that is held would go.
    if let Some((_, to)) = app.new_place() {
        let y = ui.c.snap((list.y + to as f32 * NODE - scroll.at).clamp(list.y + 3.0, list.bottom() - 3.0));
        ui.c.fill(Rect::new(r.x + 6.0, y - 1.0, r.w - 21.0, 2.0), 0.0, WHITE);
        ui.c.fill(Rect::new(r.x + 3.0, y - 3.0, 6.0, 6.0), 3.0, WHITE);
    }
    ui.unclip();
    scroll_bar(ui, &scroll, Pane::Albums);
    list.bottom() - r.y + if many > 0 { 14.0 } else { 10.0 }
}

fn tree(ui: &mut Pen, app: &mut App, r: Rect) {
    let r = Rect { h: r.h.max(0.0), ..r };
    let (lines, high) = app.tree.lines(app.data.pins_open);
    let show = app.tree.show.take().and_then(|id| lines.iter().find(|(_, line)| matches!(line, TreeLine::Node(at) if app.tree.nodes[*at].id == id))).map(|(y, _)| *y);
    let scroll = &mut app.scrolls[Pane::Tree as usize];
    (scroll.view, scroll.content) = (r, high);
    scroll.to = scroll.to.clamp(0.0, scroll.most());
    if let Some(y) = show {
        if y < scroll.to { scroll.jump(y); } else if y + NODE > scroll.to + r.h { scroll.jump(y + NODE - r.h); }
    }
    scroll.at = scroll.at.min(scroll.most());
    let (scroll, bar) = (*scroll, if scroll.most() > 0.0 { 10.0 } else { 0.0 });
    // In a narrow side bar, folders inside others move in less, so that more of their names can be read.
    let step = (11.0 - (SIDE - 13.0 - r.w).max(0.0) * 0.081).max(5.0);
    ui.clip(r);
    for &(y, line) in lines.iter().filter(|(y, _)| *y + NODE > scroll.at && *y < scroll.at + r.h) {
        let row = Rect::new(r.x, ui.c.snap(r.y + y - scroll.at), r.w - 1.0 - bar, NODE);
        let node = match line {
            TreeLine::Node(at) => &app.tree.nodes[at],
            line => { tree_heading(ui, app, Rect { h: HEADING, ..row }, line == TreeLine::Pinned); continue; }
        };
        if node.veiled { veiled(ui, node, row, step); continue; }
        let (open, expand) = (Act::Node(node.id), Act::Expand(node.id));
        let (hot, current) = (ui.is_hot(&open) || ui.is_hot(&expand), app.tree.current == Some(node.id));
        let color = if current { WHITE } else if hot { INK } else { QUIET };
        if current || hot { ui.c.fill(row, 6.0, if current { CONTROL } else { RAISED }); }
        if app.target.as_ref() == Some(&open) { ui.c.outline(row, 6.0, WHITE, 1.0); }
        let x = row.x + 5.0 + node.depth.min(6) as f32 * step;
        let mut right = row.right() - 11.0;
        if node.hearts > 0 {
            let (hearts, words) = (number(node.hearts), font(11.0, FAINT));
            let w = ui.c.width(&hearts, words);
            ui.c.label(&hearts, Rect::new(right - w, row.y, w + 1.0, row.h), words);
            heart_mark(ui.c, Rect::new(right - w - 14.0, row.y + (row.h - 10.0) / 2.0, 10.0, 10.0), true);
            right -= w + 20.0;
        }
        ui.c.icon(node.icon, Rect::new(x + 25.0, row.y + 8.0, 15.0, 15.0), color, None, 1.9);
        ui.c.label(&node.name, Rect::new(x + 49.0, row.y, right - x - 49.0, row.h), font(13.0, color));
        ui.ring(&open, row.inset(2.0));
        let hearts = if node.hearts > 0 { format!(", {}", count(node.hearts, "favorite")) } else { String::new() };
        ui.zone(open, row).name(format!("{}{hearts}", node.name)).tip(&node.path).role(Role::Item).on(current);
        if !node.leaf {
            let r = Rect::new(x, row.y + 3.5, 22.0, 24.0);
            let hot = ui.is_hot(&expand);
            if hot { ui.c.fill(r, 6.0, if current { HOVER } else { CONTROL }); }
            ui.c.turned(node.angle.now(), r.center(), || ui.c.icon(Icon::Right, r.middle(12.0, 12.0), if hot { INK } else { QUIET }, None, 1.9));
            ui.zone(expand, r).tip(if node.expanded { "Hide the folders inside" } else { "Show the folders inside" }).no_focus();
        }
    }
    ui.unclip();
    scroll_bar(ui, &scroll, Pane::Tree);
}

/// What is above the pinned folders, which a click puts away or brings back, and above all others.
fn tree_heading(ui: &mut Pen, app: &App, r: Rect, pinned: bool) {
    let words = font(12.0, FAINT);
    let (name, high) = (if pinned { "Pinned" } else { "Folders" }, ui.c.line(words));
    if !pinned { ui.c.text(name, Rect::new(r.x + 11.0, r.y, r.w, high), words); return; }
    let (act, open) = (Act::Pinned, app.data.pins_open);
    let color = if ui.is_hot(&act) { INK } else { FAINT };
    let w = ui.c.width(name, words);
    ui.c.text(name, Rect::new(r.x + 11.0, r.y, w + 1.0, high), words.color(color));
    let arrow = Rect::new(r.x + 17.0 + w, r.y + (high - 11.0) / 2.0, 11.0, 11.0);
    ui.c.turned(if open { 90.0 } else { 0.0 }, arrow.center(), || ui.c.icon(Icon::Right, arrow, color, None, 1.9));
    let many = app.data.pins.iter().filter(|pin| !app.data.veil.secures(pin)).count();
    // While they are out of sight, this says that there are some.
    if !open { ui.c.text(&number(many), Rect::new(r.x + 11.0, r.y, r.w - 22.0, high), words.right()); }
    let place = Rect { h: high + 4.0, y: r.y - 2.0, ..r };
    ui.ring(&act, place);
    ui.zone(act, place).name(format!("Pinned, {}", count(many, "folder"))).tip(if open { "Hide the pinned folders" } else { "Show the pinned folders" }).role(Role::Tick).on(open);
}

/// A folder the user has hidden. It is there so that it can be brought back, and does nothing else.
fn veiled(ui: &mut Pen, node: &crate::tree::Node, row: Rect, step: f32) {
    let (x, color) = (row.x + 5.0 + node.depth.min(6) as f32 * step, faded(QUIET, 0.45));
    ui.c.icon(Icon::Unseen, Rect::new(x + 25.0, row.y + 8.0, 15.0, 15.0), color, None, 1.9);
    ui.c.label(&node.name, Rect::new(x + 49.0, row.y, row.right() - 11.0 - x - 49.0, row.h), font(13.0, color));
    ui.zone(Act::Node(node.id), row).name(format!("{}, hidden", node.name)).tip("Hidden. Right-click to unhide it").role(Role::Item).no_focus().arrow();
}

fn album(ui: &mut Pen, app: &App, album: &Album, row: Rect, held: bool) {
    let act = Act::Scope(Scope::Album(album.id));
    let (hot, current, photos) = (ui.is_hot(&act), app.scope == Scope::Album(album.id), album.photos.count(&app.data.veil));
    let color = if held { FAINT } else if current { WHITE } else if hot { INK } else { QUIET };
    if current || hot { ui.c.fill(row, 6.0, if current { CONTROL } else { RAISED }); }
    if app.target.as_ref() == Some(&act) { ui.c.outline(row, 6.0, WHITE, 1.0); }
    let (many, words) = (number(photos), font(11.0, FAINT));
    let w = ui.c.width(&many, words);
    ui.c.label(&many, Rect::new(row.right() - 11.0 - w, row.y, w + 1.0, row.h), words);
    ui.c.icon(Icon::Album, Rect::new(row.x + 13.0, row.y + 8.0, 15.0, 15.0), color, None, 1.9);
    ui.c.label(&album.name, row.cut(41.0, 0.0, 17.0 + w, 0.0), font(13.0, color));
    ui.ring(&act, row.inset(2.0));
    ui.zone(act, row).name(format!("{}, {}", album.name, count(photos, "photo"))).tip("Drag photos here to add them, or drag the album to another place").role(Role::Choice).on(current);
}

fn scroll_bar(ui: &mut Pen, scroll: &Scroll, pane: Pane) {
    if scroll.most() <= 0.0 { return; }
    let track = Rect::new(scroll.view.right() - 10.0, scroll.view.y, 10.0, scroll.view.h);
    ui.zone(Act::Track(pane), track).role(Role::None).no_focus().arrow();
    let (grip, act) = (thumb(track, scroll.at, scroll.content), Act::Thumb(pane));
    ui.c.fill(grip.cut(2.0, 0.0, 2.0, 0.0), 3.0, if ui.is_hot(&act) { 0xFF5C5C5C } else { 0xFF333333 });
    ui.zone(act, grip).role(Role::None).no_focus().arrow();
}

// ---- The top: where this is, and what is shown ----

/// Returns where the sheet begins.
fn head(ui: &mut Pen, app: &mut App, r: Rect) -> f32 {
    let mut x = r.x + 22.0;
    for (act, icon, tip, enabled) in [
        (Act::Back, Icon::Left, "Back (Alt+Left)", app.can_go_back()), (Act::Forward, Icon::Right, "Forward (Alt+Right)", app.can_go_forward()), (Act::Up, Icon::Up, "Up one folder (Alt+Up)", app.can_go_up()),
    ] {
        ui.icon_button(act, Rect::new(x, 11.0, 30.0, 28.0), icon, 16.0, enabled).tip(tip);
        x += 30.0;
    }
    x += 8.0;
    for (at, crumb) in app.crumbs().into_iter().enumerate() {
        if at > 0 { ui.c.icon(Icon::Right, Rect::new(x, 19.5, 11.0, 11.0), FAINT, None, 1.9); x += 11.0; }
        let act = Act::Crumb(at);
        let w = (ui.c.width(&crumb.name, font(13.0, QUIET)) + 14.0).min(180.0);
        let place = Rect::new(x, 11.0, w + 2.0, 28.0);
        if place.right() > r.right() - 20.0 { break; }
        let hot = ui.is_hot(&act);
        if hot { ui.c.fill(place.inset(1.0), 6.0, CONTROL); }
        if app.target.as_ref() == Some(&act) { ui.c.outline(place, 6.0, WHITE, 1.0); }
        ui.c.label(&crumb.name, place.cut(8.0, 0.0, 7.0, 0.0), font(13.0, if hot { INK } else { QUIET }));
        ui.ring(&act, place);
        ui.zone(act, place).name(&crumb.name).tip(&crumb.path);
        x += w + 2.0;
    }

    // The name of the place, with the search beside it.
    let (title, quiet) = (font(26.0, INK).bold(), font(14.0, QUIET).wraps());
    let (y, high) = (44.0, ui.c.line(title));
    let (field, reload) = (if app.narrow { 150.0 } else { 210.0 }, ui.button_size("Reload", Kind::Plain).0);
    // Nobody is there before the user wants to have people found, and people and secure folders aren't sorted.
    let (off, whole) = (app.scope == Scope::People && !app.finding.on, matches!(app.scope, Scope::People | Scope::Secure));
    let mut buttons: Vec<(Act, &str, String)> = Vec::new();
    if !app.narrow && !app.scope.is_gathered() { buttons.push((Act::NewFolder, "New folder", String::new())); }
    match app.scope {
        Scope::People => buttons.push((Act::PeopleFolders, "Folders", "Where people are looked for, and more".into())),
        Scope::Person(who) => buttons.push((Act::Name, if app.data.people.name_of(who).is_some() { "Rename" } else { "Add a name" }, String::new())),
        Scope::Secure => buttons.push((Act::ChangePin, "Change PIN", String::new())),
        _ => {}
    }
    if app.is_in_secure() { buttons.push((Act::Lock, "Lock", "Close the secure folders until the PIN is entered again".into())); }
    if app.scope.is_gathered() && app.missing > 0 {
        let what = match app.scope { Scope::Favorites => "favorites whose files", Scope::Secure => "folders that", _ => "photos whose files" };
        buttons.push((Act::Forget, "Forget missing", format!("Removes the {what} no longer exist")));
    }
    let w = field + 8.0 + reload + 8.0 + buttons.iter().map(|(_, label, _)| ui.button_size(label, Kind::Ghost).0).sum::<f32>();
    let right = r.right() - 24.0;
    // Only where it leaves enough for the name of the album. Ctrl+A does the same.
    let select = ui.button_size("Select all", Kind::Ghost).0;
    let all = matches!(app.scope, Scope::Album(_)) && !app.tiles.is_empty() && right - w - select - r.x - 28.0 >= 160.0;
    if all { buttons.insert(0, (Act::SelectAll, "Select all", "Select all (Ctrl+A)".into())); }
    let w = if off { 0.0 } else if all { w + select } else { w };
    let words = Rect::new(r.x + 28.0, y, (right - w - r.x - 28.0).max(60.0), high);
    ui.c.text(&app.title(), words, title);
    let below = ui.c.text(&app.detail, Rect::new(words.x, y + high + 3.0, words.w - 16.0, 100.0), quiet);
    let bottom = y + (high + 3.0 + below).max(34.0);
    if off { return bottom + 10.0; }
    let middle = bottom - 17.0;
    ui.button(Act::Reload, Rect::new(right - reload, bottom - 34.0, reload, 34.0), "Reload", Kind::Plain, true).tip("Reload (F5)");
    let place = Rect::new(right - reload - 8.0 - field, bottom - 34.0, field, 34.0);
    search(ui, app, place);
    let mut left = place.x - 8.0;
    for (act, label, tip) in buttons {
        left = ui.button_before(act, left, middle, label, Kind::Ghost, true, 34.0);
        if let Some(zone) = ui.zones.last_mut() { zone.tip(tip); }
    }

    // What is shown, in which order and how large.
    let (mut x, mut y) = (r.x + 28.0, bottom + 10.0);
    let widths = |ui: &Pen, names: &[&str]| names.iter().map(|name| if name.is_empty() { 14.0 } else { ui.c.width(name, font(13.0, INK)) } + 26.0).collect::<Vec<f32>>();
    let shows: Vec<(Act, &str, bool, &str)> = SHOWS.into_iter().map(|(show, name)| (Act::Show(show), name, app.show == show, if name.is_empty() { "Only favorites" } else { "" })).collect();
    let sorts = SORTS.into_iter().map(|sort| (Act::Sort(sort), sort.name(), app.data.sort == sort, "")).collect();
    let sizes = TileSize::ALL.into_iter().zip(["S", "M", "L"]).map(|(size, name)| (Act::Size(size), name, app.data.tile == size, "Size of the previews (Ctrl+mouse wheel)")).collect();
    for group in if whole { vec![sizes] } else { vec![shows, sorts, sizes] } {
        let widths = widths(ui, &group.iter().map(|part| part.1).collect::<Vec<_>>());
        let w = widths.iter().sum::<f32>() + 6.0;
        if x + w > right && x > r.x + 28.0 { (x, y) = (r.x + 28.0, y + 42.0); }
        ui.c.outline(Rect::new(x, y, w, 34.0), 6.0, LINE, 1.0);
        let mut at = x + 3.0;
        for ((act, name, on, tip), w) in group.into_iter().zip(widths) {
            let part = Rect::new(at, y + 3.0, w, 28.0);
            let color = if on { WHITE } else if ui.is_hot(&act) { INK } else { QUIET };
            if on { ui.c.card(part, 4.0, HOVER, STRONG_LINE); }
            if name.is_empty() { ui.c.icon(Icon::Heart, part.middle(14.0, 14.0), color, None, 1.9); } else { ui.c.label(name, part, font(13.0, color).center()); }
            ui.ring(&act, part);
            let spoken = match &act { Act::Size(size) => size.name(), Act::Show(Show::Favorites) => "Only favorites", _ => name };
            ui.zone(act, part).name(spoken).tip(tip).role(Role::Choice).on(on);
            at += w;
        }
        x += w + 10.0;
    }
    if app.scope == Scope::Folder { (x, y) = folders_on_top(ui, app, (x, y), r.x + 28.0, right); }
    let _ = x;
    y + 42.0
}

/// Switches between folders above the photos and folders among them. Where words don't fit, the icon has to do. Returns where it is.
fn folders_on_top(ui: &mut Pen, app: &App, (mut x, mut y): (f32, f32), left: f32, right: f32) -> (f32, f32) {
    let (act, on, enabled) = (Act::FoldersOnTop, app.data.folders_on_top, app.show == Show::All);
    let label = "Folders on top";
    let (small, wide) = (46.0, 46.0 + 6.0 + ui.c.width(label, font(13.0, INK)));
    let mut w = if x + wide > right { small } else { wide };
    if x + w > right { (x, y, w) = (left, y + 42.0, wide); }
    let (all, hot) = (Rect::new(x, y, w, 34.0), enabled && ui.is_hot(&act));
    ui.c.outline(all, 6.0, LINE, 1.0);
    let part = all.inset(3.0);
    if on { ui.c.card(part, 4.0, faded(HOVER, if enabled { 1.0 } else { 0.4 }), faded(STRONG_LINE, if enabled { 1.0 } else { 0.4 })); }
    let color = if !enabled { faded(QUIET, 0.4) } else if on { WHITE } else if hot { INK } else { QUIET };
    ui.c.icon(Icon::Folder, Rect::new(part.x + 13.0, part.y + 7.0, 14.0, 14.0), color, None, 1.9);
    if w == wide { ui.c.label(label, part.cut(33.0, 0.0, 0.0, 0.0), font(13.0, color)); }
    ui.ring(&act, part);
    let tip = if on { "Folders are above the photos. Click to put each one on the day it was created" } else { "Folders are among the photos, on the day they were created. Click to keep them on top" };
    ui.zone(act, part).name(label).tip(tip).role(Role::Tick).on(on).enabled(enabled);
    (x, y)
}

fn search(ui: &mut Pen, app: &mut App, r: Rect) {
    let focused = app.focus == Focus::Search;
    ui.c.card(r, 6.0, CONTROL, if focused { QUIET } else { STRONG_LINE });
    ui.c.icon(Icon::Search, Rect::new(r.x + 12.0, r.y + 10.0, 14.0, 14.0), FAINT, None, 1.9);
    let inside = r.cut(33.0, 1.0, 11.0, 1.0);
    if app.search.is_empty() { ui.c.label(if matches!(app.scope, Scope::People | Scope::Secure) { "Search name" } else { "Search name or film" }, inside.cut(1.0, 0.0, 0.0, 0.0), font(13.0, FAINT)); }
    app.search.draw(ui.c, inside, SEARCH_FONT, focused, app.blink);
    ui.zone(Act::Search, r).name("Search here").tip("Search here (Ctrl+F)").role(Role::Field).arrow();
}

// ---- The bottom: what is selected, or how the work goes ----

/// Returns where the sheet ends.
fn foot(ui: &mut Pen, app: &App, r: Rect) -> f32 {
    let (left, right, words) = (r.x + 28.0, r.right() - 24.0, font(14.0, INK));
    let (text, part, undo) = match &app.bar {
        // There are no photos to tick.
        Bar::Choose if matches!(app.scope, Scope::People | Scope::Secure) => return r.bottom(),
        Bar::Choose => {
            let chosen = app.ticked();
            let loved = !chosen.is_empty() && chosen.iter().all(|&i| app.photos[i].favorite);
            let files: usize = chosen.iter().map(|&i| app.photos[i].files.len()).sum();
            let say = |files: Option<usize>| join([Some(format!("{} selected", count(chosen.len(), "photo"))), files.map(|files| count(files, "file")), Some(size(chosen.iter().map(|&i| app.photos[i].bytes()).sum()))]);
            let mut text = if chosen.is_empty() { "Tick photos to work with several at once".into() } else { say((files > chosen.len()).then_some(files)) };
            let main = if loved { "Remove from favorites" } else { "Add to favorites" };
            let mut buttons = Vec::new();
            if !chosen.is_empty() {
                buttons.push(if matches!(app.scope, Scope::Album(_)) { (Act::TakeOut, "Remove from album", Kind::Plain) } else { (Act::AddToAlbum, "Add to album", Kind::Plain) });
                if let Scope::Person(_) = app.scope { buttons.push((Act::TakeOut, "Not this person", Kind::Plain)); }
                buttons.extend([(Act::Delete, "Delete", Kind::Plain), (Act::CopyTo, "Copy to", Kind::Plain), (Act::MoveTo, "Move to", Kind::Plain), (Act::Clear, "Clear", Kind::Ghost)]);
                // The files of an album are only deleted with the menu.
                if matches!(app.scope, Scope::Album(_)) { buttons.remove(1); }
            }
            let room = right - left;
            let wide = |ui: &Pen, buttons: &[(Act, &str, Kind)]| ui.button_size(main, Kind::Primary).0 + 8.0 + buttons.iter().map(|(_, label, kind)| ui.button_size(label, *kind).0 + 8.0).sum::<f32>();
            // Where the buttons don't fit, the menu of a photo still has these.
            if wide(ui, &buttons) > room { buttons.retain(|(act, ..)| !matches!(act, Act::CopyTo | Act::MoveTo)); }
            // The words get shorter, or a line of their own, if there is no room beside the buttons.
            let fits = |ui: &Pen, text: &str| chosen.is_empty() || wide(ui, &buttons) + 8.0 + ui.c.width(text, words) <= room;
            if !fits(ui, &text) && fits(ui, &say(None)) { text = say(None); }
            let above = if !fits(ui, &text) { ui.c.line(words) + 4.0 } else { 0.0 };
            let top = r.bottom() - 63.0 - above;
            ui.c.rule(r.x, top, r.w, LINE);
            let middle = r.bottom() - 31.0;
            let mut x = ui.button_before(Act::Favorite, right, middle, main, Kind::Primary, !chosen.is_empty(), 38.0) - 16.0;
            for (act, label, kind) in buttons {
                x = ui.button_before(act, x, middle, label, kind, true, 28.0) - 8.0;
                if label == "Clear" && let Some(zone) = ui.zones.last_mut() { zone.name("Clear selection"); }
            }
            let words_at = if above > 0.0 { Rect::new(left, top + 9.0, room, above) } else { Rect::new(left, top, x - 8.0 - left, 63.0) };
            ui.c.label(&text, words_at, words);
            return top;
        }
        Bar::Working { text, part } => (text, *part, false),
        Bar::Said { text, undo } => (text, None, *undo),
    };
    let working = app.job.is_some();
    // While files go to the Recycle Bin there is nothing to stop.
    let button = !working || part.is_some();
    let mut x = right;
    let stop = ui.button_size(if working { "Stop" } else { "Done" }, Kind::Plain).0.max(76.0);
    if button { x -= stop + 8.0; }
    if undo { x -= ui.button_size("Undo", Kind::Ghost).0 + 16.0; }
    let w = (x - 8.0 - left).max(40.0);
    let high = ui.c.measure(text, words.wraps(), w).1 + if part.is_some() { 12.0 } else { 0.0 };
    let h = 25.0 + high.max(38.0);
    let top = r.bottom() - h;
    ui.c.rule(r.x, top, r.w, LINE);
    let middle = top + (h + 1.0) / 2.0;
    let y = middle - high / 2.0;
    ui.c.text(text, Rect::new(left, y, w, high), words.wraps());
    if let Some(part) = part { ui.meter(left, y + high - 4.0, w, part); }
    if button { ui.button(Act::ProgressButton, Rect::new(right - stop, middle - 17.0, stop, 34.0), if working { "Stop" } else { "Done" }, Kind::Plain, true); }
    if undo { ui.button_before(Act::Undo, right - stop - 8.0, middle, "Undo", Kind::Ghost, true, 34.0); if let Some(zone) = ui.zones.last_mut() { zone.tip("Undo (Ctrl+Z)"); } }
    top
}

// ---- The sheet ----

fn sheet(ui: &mut Pen, app: &mut App, r: Rect, needs: &mut Needs) {
    ui.zone(Act::Sheet, r).name("Photos").role(Role::None).arrow();
    let frame = app.data.tile.width() + 18.0;
    app.set_columns((((r.w - 19.0 - 4.0 - 10.0 - 2.0) / frame) as usize).max(1));
    let reveal = app.reveal.take().and_then(|(tile, glide)| Some((app.row_of(tile)?, glide)));
    let scroll = &mut app.scrolls[Pane::Sheet as usize];
    scroll.view = r;
    scroll.to = scroll.to.clamp(0.0, scroll.most());
    if let Some((row, glide)) = reveal {
        // Shows the heading along with its first strip.
        let first = if row > 0 && matches!(app.rows[row - 1].what, Line::Heading { .. }) { row - 1 } else { row };
        let (top, bottom) = (app.rows[first].y, app.rows[row].y + app.rows[row].h);
        let to = if bottom > scroll.to + r.h { bottom - r.h } else { scroll.to };
        scroll.to = to.min(top).clamp(0.0, scroll.most());
        if !glide || !app.lively || (scroll.to - scroll.at).abs() > r.h * 1.5 { scroll.at = scroll.to; } else if scroll.at != scroll.to { app.moving = true; }
    }
    scroll.at = scroll.at.min(scroll.most());
    let scroll = *scroll;

    if app.trouble.is_some() || (app.listed && app.tiles.is_empty()) { nothing(ui, app, r); }
    ui.clip(r);
    let first = app.rows.partition_point(|row| row.y + row.h <= scroll.at);
    for at in first..app.rows.len() {
        let row = &app.rows[at];
        if row.y >= scroll.at + r.h { break; }
        let (y, x) = (ui.c.snap(r.y + row.y - scroll.at), r.x + 19.0);
        match &row.what {
            Line::Heading { title, tiles, group } => {
                let words = font(15.0, INK).bold();
                let (h, w) = (row.h - 24.0, ui.c.width(title, words));
                ui.c.label(title, Rect::new(x + 9.0, y + 18.0, w + 1.0, h), words);
                if let Some(group) = group {
                    let any = app.tiles[tiles.clone()].iter().any(|tile| matches!(tile, Tile::Photo(i) if app.photos[*i].selected));
                    let mut x = x + 9.0 + w + 8.0;
                    for (act, label, enabled) in [(Act::Select(at), format!("Select {group}"), true), (Act::Unselect(at), format!("Unselect {group}"), any)] {
                        let w = ui.button_size(&label, Kind::Ghost).0;
                        ui.button(act, Rect::new(x, y + 18.0, w, 28.0), &label, Kind::Ghost, enabled).no_focus();
                        x += w;
                    }
                }
            }
            Line::Tiles(tiles) => {
                let h = row.h;
                for (column, place) in tiles.clone().enumerate() {
                    let r = Rect::new(x + column as f32 * frame, y, frame, h);
                    match app.tiles[place] { Tile::Photo(i) => photo(ui, app, i, r, needs), Tile::Folder(i) => folder(ui, app, i, r, needs), Tile::Person(i) => person(ui, app, i, r, needs) }
                }
            }
        }
    }
    ui.unclip();
    scroll_bar(ui, &scroll, Pane::Sheet);
    ahead(app, &scroll, needs);
}

/// Has the tiles made that are about to come into view, first the ones below.
fn ahead(app: &mut App, scroll: &Scroll, needs: &mut Needs) {
    let w = app.data.tile.width();
    let h = w * 2.0 / 3.0;
    let below = app.rows.partition_point(|row| row.y < scroll.at + scroll.view.h);
    let above = app.rows.partition_point(|row| row.y + row.h <= scroll.at);
    let near = app.rows[below..].iter().take_while(|row| row.y < scroll.at + scroll.view.h * 2.5).chain(app.rows[..above].iter().rev().take_while(|row| row.y + row.h > scroll.at - scroll.view.h));
    for row in near {
        let Line::Tiles(tiles) = &row.what else { continue };
        for tile in &app.tiles[tiles.clone()] {
            match *tile {
                Tile::Photo(i) => { let photo = &mut app.photos[i]; let shape = needs.shape(w, h, photo.turn, false); need(&mut needs.later, needs.frame, SmallKey::Photo(photo.id), &photo.files[0], &mut photo.small, shape); }
                Tile::Folder(i) => { let task = needs.glance(&app.folders[i]); needs.later.extend(task); }
                Tile::Person(i) => { let shape = needs.shape(h, h, 0, true); need_face(&mut needs.later, needs.frame, &mut app.persons[i], shape); }
            }
        }
    }
}

/// Nothing is open. That is so after closing a photo that Windows opened, and leaves it to the user where to go.
fn blank(ui: &mut Pen, app: &mut App, r: Rect) {
    ui.zone(Act::Sheet, r).name("Nothing is open").role(Role::None).arrow();
    app.scrolls[Pane::Sheet as usize] = Scroll { view: r, ..Default::default() };
    let r = if matches!(app.bar, Bar::Choose) { r } else { let bottom = foot(ui, app, r); Rect { h: bottom - r.y, ..r } };
    empty(ui, Icon::Picture, "Choose what you want to see on the left: a folder, your favorites, the people in your photos or an album.", r);
}

fn nothing(ui: &mut Pen, app: &App, r: Rect) {
    if app.scope == Scope::People && app.trouble.is_none() { return nobody(ui, app, r); }
    let hearts = app.scope == Scope::Favorites || app.show == Show::Favorites;
    let album = matches!(app.scope, Scope::Album(_));
    let text = if let Some(trouble) = &app.trouble { trouble.as_str() }
        else if app.search.text().split_whitespace().next().is_some() { "Nothing here has that name." }
        else if album && app.missing > 0 && app.photos.is_empty() { "Nothing in this album can be found right now." }
        else if album && app.photos.is_empty() { "This album is empty. Select photos in any folder or among the favorites, and click Add to album." }
        else if app.scope == Scope::Favorites && app.photos.is_empty() { "No favorites yet. Point at a photo and click its heart, or press F." }
        else if app.scope == Scope::Secure { "Your secure folders can't be found right now." }
        else if matches!(app.scope, Scope::Person(_)) && app.photos.is_empty() { "There are no photos of this person any more." }
        else if app.show == Show::Favorites { "No favorites in here yet. Point at a photo and click its heart, or press F." }
        else if !app.photos.is_empty() { "Nothing of this kind in here." }
        else { "No photos or videos in this folder." };
    empty(ui, if hearts { Icon::Heart } else if album { Icon::Album } else { Icon::Picture }, text, r);
}

/// Before the first search, this says what it would do. Later there may still be nobody.
fn nobody(ui: &mut Pen, app: &App, r: Rect) {
    if app.finding.on {
        let text = if let Some(trouble) = &app.finding.at.trouble { trouble.as_str() }
            else if app.search.text().split_whitespace().next().is_some() { "Nobody here has that name." }
            else if app.finding.stop.is_some() { "Looking for people. Whoever is in at least 3 photos shows up here." }
            else if !app.persons.is_empty() { "All people are hidden. The Folders button above can show them again." }
            else { "Nobody is in at least 3 photos of these folders. With the Folders button above you can add more." };
        empty(ui, Icon::People, text, r);
        return;
    }
    let text = "Gallery+ can find the people in your photos by their faces, and put the photos of each of them together. That happens only on this PC, and nothing is sent anywhere.\n\nIt looks in Pictures, Desktop, Downloads, your pinned folders and the folder that is open. You can change that later.";
    let (w, h) = ui.button_size("Find people", Kind::Primary);
    let bottom = empty(ui, Icon::People, text, r.cut(0.0, 0.0, 0.0, h + 24.0));
    ui.button(Act::FindPeople, Rect::new(r.x + (r.w - w) / 2.0, bottom + 24.0, w, h.max(38.0)), "Find people", Kind::Primary, true);
}

/// A few words in the middle of an empty place. Returns where they end.
fn empty(ui: &mut Pen, icon: Icon, text: &str, r: Rect) -> f32 {
    let (words, w) = (font(14.0, QUIET).wraps().height(21.0).center(), (r.w - 40.0).min(420.0));
    let h = ui.c.measure(text, words, w).1;
    let place = r.middle(w, 56.0 + h);
    ui.c.icon(icon, Rect::new(place.x + (w - 40.0) / 2.0, place.y, 40.0, 40.0), EMPTY, None, 1.4);
    ui.c.text(text, Rect::new(place.x, place.y + 56.0, w, h), words);
    place.bottom()
}

fn need_face(list: &mut Vec<Task>, frame: u64, one: &mut Person, shape: Shape) {
    one.small.used = frame;
    if one.small.shape != Some(shape) { list.push(Task::Face(one.shown.who, one.shown.cover.clone(), shape)); }
}

/// Somebody: their newest or chosen photo in a circle, the name or where to add one, and in how many photos.
fn person(ui: &mut Pen, app: &mut App, i: usize, r: Rect, needs: &mut Needs) {
    let (act, add) = (Act::Tile(Tile::Person(i)), Act::NamePerson(i));
    let (hot, current, w) = (ui.is_hot(&act) || ui.is_hot(&add), app.current == Some(Tile::Person(i)), app.data.tile.width());
    let one = &mut app.persons[i];
    let body = r.inset(3.0);
    let background = if current { HOVER } else if hot { RAISED } else { PAGE };
    if current || hot { ui.c.fill(body, 8.0, background); }
    let h = w * 2.0 / 3.0;
    let face = Rect::new(ui.c.snap(body.x + 6.0 + (w - h) / 2.0), body.y + 6.0, h, h);
    let shape = needs.shape(h, h, 0, true);
    need_face(&mut needs.now, needs.frame, one, shape);
    let strength = if one.shown.hidden { 0.4 } else { 1.0 };
    ui.c.fill(face, h / 2.0, CONTROL);
    if let Some(picture) = &one.small.picture { ui.c.whole(picture, face, 0, strength); ui.c.corners(face, h / 2.0, background); }
    else if one.small.is_none() { ui.c.icon(Icon::Person, face.middle(h * 0.4, h * 0.4), EMPTY, None, 1.4); }
    let (name, small) = (font(13.0, INK).center(), font(12.0, QUIET).center());
    let (first, line, y) = (ui.c.line(name), ui.c.line(small), face.bottom() + 8.0);
    let (x, wide) = (body.x + 7.0, w - 2.0);
    let many = join([one.shown.hidden.then(|| "Hidden".into()), Some(count(one.shown.photos, "photo"))]);
    ui.c.label(&many, Rect::new(x, y + first + 3.0, wide, line), small);
    ui.zone(act.clone(), r).name(one.spoken()).role(Role::Item).on(current).no_focus();
    match &one.shown.name {
        Some(called) => ui.c.label(called, Rect::new(x, y, wide, first), name),
        None => {
            let text = "Add a name";
            let half = (ui.c.width(text, name) + 16.0).min(wide) / 2.0;
            let place = Rect::new(x + wide / 2.0 - half, y - 3.0, half * 2.0, first + 5.0);
            if ui.is_hot(&add) { ui.c.fill(place, 4.0, if current { STRONG_LINE } else { HOVER }); }
            ui.c.label(text, Rect::new(x, y, wide, first), name.color(if ui.is_hot(&add) { INK } else { FAINT }));
            ui.zone(add, place).name(text).no_focus();
        }
    }
}

fn photo(ui: &mut Pen, app: &mut App, i: usize, r: Rect, needs: &mut Needs) {
    let (tile, tick, love) = (Act::Tile(Tile::Photo(i)), Act::Tick(i), Act::Love(i));
    let hot = [&tile, &tick, &love].into_iter().any(|act| ui.is_hot(act));
    let current = app.current == Some(Tile::Photo(i));
    let (tick_size, love_size) = (popped(app, &tick), popped(app, &love));
    let w = app.data.tile.width();
    let one = &mut app.photos[i];
    let body = r.inset(3.0);
    let background = if current { HOVER } else if hot { RAISED } else { PAGE };
    if current || hot { ui.c.fill(body, 8.0, background); }
    let pic = Rect::new(body.x + 6.0, body.y + 6.0, w, w * 2.0 / 3.0);
    let shape = needs.shape(pic.w, pic.h, one.turn, false);
    need(&mut needs.soon, needs.frame, SmallKey::Photo(one.id), &one.files[0], &mut one.small, shape);
    let one = &app.photos[i];
    ui.c.fill(pic, 0.0, BLACK);
    if let Some(picture) = &one.small.picture { ui.c.whole(picture, pic, one.turn, if one.cut { 0.45 } else { 1.0 }); }
    else if one.small.is_none() { ui.c.label(if one.is_video() { "Video" } else { "No preview" }, pic, font(13.0, QUIET).center()); }
    ui.c.corners(pic, 5.0, background);
    if one.is_video() {
        let badge = Rect::new(pic.right() - 30.0, pic.bottom() - 26.0, 24.0, 20.0);
        ui.c.fill(badge, 4.0, 0xC8000000);
        ui.c.icon(Icon::Play, badge.middle(11.0, 11.0), INK, Some(INK), 1.9);
    }
    if one.selected { ui.c.outline(pic, 5.0, WHITE, 2.5); }
    let square = Rect::new(pic.x + 8.0, pic.y + 8.0, 18.0, 18.0);
    ui.c.scaled(tick_size, square.center(), || if one.selected { ui.c.fill(square, 5.0, WHITE); ui.c.icon(Icon::Tick, square, PAGE, None, 2.9); } else { ui.c.fill(square, 5.0, 0x80000000); ui.c.outline(square, 5.0, 0xB3FFFFFF, 1.5); });
    if one.favorite || hot {
        let circle = Rect::new(pic.right() - 32.0, pic.y + 6.0, 26.0, 26.0);
        ui.c.scaled(love_size, circle.center(), || { ui.c.fill(circle, 13.0, HEART_CIRCLE); heart_mark(ui.c, circle.middle(15.0, 15.0), one.favorite); });
    }

    let (name, small) = (font(13.0, INK), font(12.0, QUIET));
    let (first, line) = (ui.c.line(name), ui.c.line(small));
    let (x, wide, mut y) = (pic.x + 1.0, pic.w - 2.0, pic.bottom() + 8.0);
    let pair = |left: &str, how, right: &str, y: f32, h: f32, gap: f32| {
        let w = ui.c.width(right, small);
        ui.c.label(right, Rect::new(x + wide - w, y, w + 1.0, h), small.color(FAINT));
        ui.c.label(left, Rect::new(x, y, wide - w - gap, h), how);
    };
    pair(one.name(), name, &one.taken.time(), y, first, 6.0);
    y += first + 3.0;
    pair(&one.format(), small, &size(one.bytes()), y, line, 6.0);
    if let Some(note) = one.note() { ui.c.label(note, Rect::new(x, y + line + 2.0, wide, line), small); }

    ui.zone(tile, r).name(one.spoken()).role(Role::Item).on(current).no_focus();
    ui.zone(tick, Rect::new(pic.x, pic.y, 34.0, 34.0)).tip("Select").role(Role::Tick).on(one.selected).no_focus();
    ui.zone(love, Rect::new(pic.right() - 38.0, pic.y, 38.0, 38.0)).tip(if one.favorite { "Remove from favorites (F)" } else { "Add to favorites (F)" }).role(Role::Tick).on(one.favorite).no_focus();
}

/// The inside of a folder: up to four of its pictures, with a heart on each favorite. One alone, two side by side, or a large one with two next to it.
fn mosaic(c: &Canvas, folder: &mut Folder, r: Rect, made_for: (f32, f32), needs: &mut Needs) {
    c.fill(r, 0.0, PANEL);
    let places = |r: Rect, count: usize| {
        let (half, low) = ((r.w - 2.0) / 2.0, (r.h - 2.0) / 2.0);
        let (right, below) = (r.x + half + 2.0, r.y + low + 2.0);
        match count {
            0 => vec![],
            1 => vec![r],
            2 => vec![Rect::new(r.x, r.y, half, r.h), Rect::new(right, r.y, half, r.h)],
            3 => vec![Rect::new(r.x, r.y, half, r.h), Rect::new(right, r.y, half, low), Rect::new(right, below, half, low)],
            _ => vec![Rect::new(r.x, r.y, half, low), Rect::new(right, r.y, half, low), Rect::new(r.x, below, half, low), Rect::new(right, below, half, low)],
        }
    };
    if folder.minis.is_empty() { c.icon(Icon::Folder, r.middle(36.0, 36.0), EMPTY, None, 1.4); }
    let (id, count) = (folder.id, folder.minis.len());
    let sizes = places(Rect::new(0.0, 0.0, made_for.0, made_for.1), count);
    for (at, (mini, place)) in folder.minis.iter_mut().zip(places(r, count)).enumerate() {
        c.fill(place, 0.0, RAISED);
        let shape = needs.shape(sizes[at].w, sizes[at].h, mini.turn, true);
        need(&mut needs.soon, needs.frame, SmallKey::Mini(id, at as u8), &mini.file, &mut mini.small, shape);
        if let Some(picture) = &mini.small.picture { c.cover(picture, place, mini.turn); }
        if mini.favorite {
            let mark = Rect::new(place.right() - 24.0, place.y + 4.0, 20.0, 20.0);
            c.fill(mark, 10.0, HEART_CIRCLE);
            heart_mark(c, mark.middle(12.0, 12.0), true);
        }
    }
}

/// Folders are drawn for the larger of the two places they are shown in, so that both are sharp.
fn mini_size(app: &App, i: usize) -> (f32, f32) {
    let w = app.data.tile.width();
    let info = app.widths().1 - 47.0;
    if app.current == Some(Tile::Folder(i)) && w < info { (info, info * 2.0 / 3.0) } else { (w, w * 2.0 / 3.0) }
}

fn folder(ui: &mut Pen, app: &mut App, i: usize, r: Rect, needs: &mut Needs) {
    let act = Act::Tile(Tile::Folder(i));
    let (hot, current, target) = (ui.is_hot(&act), app.current == Some(Tile::Folder(i)), app.target.as_ref() == Some(&act));
    let (w, made_for) = (app.data.tile.width(), mini_size(app, i));
    let one = &mut app.folders[i];
    needs.now.extend(needs.glance(one));
    let body = r.inset(3.0);
    let background = if current { HOVER } else if hot { RAISED } else { PAGE };
    if current || hot { ui.c.fill(body, 8.0, background); }
    let pic = Rect::new(body.x + 6.0, body.y + 6.0, w, w * 2.0 / 3.0);
    mosaic(ui.c, one, pic, made_for, needs);
    ui.c.corners(pic, 5.0, background);
    ui.c.outline(pic, 5.0, if target { WHITE } else { STRONG_LINE }, if target { 2.5 } else { 1.0 });
    let (name, small) = (font(13.0, INK), font(12.0, QUIET));
    let (first, line) = (ui.c.line(name), ui.c.line(small));
    let (y, mut right) = (pic.bottom() + 8.0, pic.right() - 1.0);
    if one.hearts > 0 {
        let hearts = number(one.hearts);
        let w = ui.c.width(&hearts, small);
        ui.c.label(&hearts, Rect::new(right - w, y, w + 1.0, first), small);
        heart_mark(ui.c, Rect::new(right - w - 16.0, y + (first - 12.0) / 2.0, 12.0, 12.0), true);
        right -= w + 24.0;
    }
    ui.c.icon(Icon::Folder, Rect::new(pic.x + 1.0, y + (first - 14.0) / 2.0, 14.0, 14.0), QUIET, None, 1.9);
    ui.c.label(&one.entry.name, Rect::new(pic.x + 22.0, y, right - pic.x - 22.0, first), name);
    let contents = one.contents();
    if let Some(contents) = &contents { ui.c.label(contents, Rect::new(pic.x + 1.0, y + first + 3.0, pic.w - 2.0, line), small); }
    let spoken = format!("Folder {}, {}{}", one.entry.name, contents.unwrap_or_default(), if one.hearts > 0 { format!(", {}", count(one.hearts, "favorite")) } else { String::new() });
    ui.zone(act, r).name(spoken).role(Role::Item).on(current).no_focus();
}

// ---- The chosen photo or folder ----

fn details(ui: &mut Pen, app: &mut App, r: Rect, needs: &mut Needs) {
    ui.c.upright(r.x, r.y, r.h, LINE);
    ui.zone(Act::Pane(Pane::Info), r).role(Role::None).no_focus().arrow();
    let scroll = app.scrolls[Pane::Info as usize];
    let at = scroll.at.min((scroll.content - r.h).max(0.0));
    let (x, w, top) = (r.x + 24.0, r.w - 47.0, ui.c.snap(r.y + 16.0 - at));
    ui.clip(r.cut(1.0, 0.0, 0.0, 0.0));
    let pic = Rect::new(x, top, w, w * 2.0 / 3.0);
    let (quiet, line) = (font(13.0, QUIET), font(13.0, INK));

    let (name, about, exposure, lens, view, lines, note);
    match app.current {
        Some(Tile::Folder(i)) => {
            let made_for = mini_size(app, i);
            let one = &mut app.folders[i];
            needs.now.extend(needs.glance(one));
            mosaic(ui.c, one, pic, made_for, needs);
            ui.c.corners(pic, 6.0, PAGE);
            name = one.entry.name.clone();
            about = join([Some("Folder".into()), one.contents().map(|contents| contents.to_lowercase())]);
            (exposure, lens, note, view) = (String::new(), String::new(), String::new(), "Open");
            lines = vec![("Created", crate::time::local(one.entry.created).date_and_time()), ("Changed", crate::time::local(one.entry.modified).date_and_time()), ("Favorites", if one.hearts > 0 { number(one.hearts) } else { "None".into() }), ("Path", one.entry.path.clone())];
        }
        Some(Tile::Photo(i)) => {
            let turning = [Act::InfoPicture, Act::InfoTurn(1), Act::InfoTurn(3)].iter().any(|act| ui.is_hot(act)) && !app.large.open;
            picture(ui, app, i, pic, needs);
            ui.zone(Act::InfoPicture, pic).role(Role::None).no_focus().arrow();
            let one = &app.photos[i];
            let (heart, size_of_heart) = (Rect::new(pic.right() - 44.0, pic.y + 8.0, 36.0, 36.0), popped(app, &Act::InfoHeart));
            ui.c.scaled(size_of_heart, heart.center(), || {
                ui.c.card(heart, 18.0, if ui.is_hot(&Act::InfoHeart) { HOVER } else { 0xD9141414 }, STRONG_LINE);
                heart_mark(ui.c, heart.middle(18.0, 18.0), one.favorite);
            });
            ui.zone(Act::InfoHeart, heart).tip("Favorite (F)").name("Favorite").role(Role::Tick).on(one.favorite).no_focus();
            if turning {
                for (at, (by, icon, tip)) in [(3, Icon::TurnLeft, "Turn left (Shift+R)"), (1, Icon::TurnRight, "Turn right (R)")].into_iter().enumerate() {
                    ui.round(Act::InfoTurn(by), Rect::new(pic.right() - 88.0 + at as f32 * 44.0, pic.bottom() - 44.0, 36.0, 36.0), icon, 18.0).tip(tip);
                }
            }
            let info = one.info.as_ref();
            name = one.name().to_owned();
            about = join([Some(info.and_then(|info| info.taken).unwrap_or(one.taken).date_and_time()), Some(one.format()), Some(size(one.bytes()).replace(' ', "\u{A0}"))]);
            exposure = info.map(|info| info.exposure().iter().map(|part| part.replace(' ', "\u{A0}")).collect::<Vec<_>>().join("   ")).unwrap_or_default();
            lens = info.map(|info| join([info.model.clone(), info.lens.clone()])).unwrap_or_default();
            view = if app.large.open { "Close preview" } else { "View large" };
            let mut all = Vec::new();
            if let Some((w, h)) = one.size { all.push(("Pixels", format!("{w} × {h}"))); }
            all.push((if one.files.len() == 1 { "File" } else { "Files" }, one.files.iter().map(|file| file.name()).collect::<Vec<_>>().join("\n")));
            all.push(("Folder", one.main().folder().to_owned()));
            let albums: Vec<&str> = app.data.albums.iter().filter(|album| album.photos.contains(&one.files)).map(|album| album.name.as_str()).collect();
            if !albums.is_empty() { all.push((if albums.len() == 1 { "Album" } else { "Albums" }, albums.join("\n"))); }
            let people = app.data.people.names_in(one.path());
            if !people.is_empty() { all.push((if people.len() == 1 { "Person" } else { "People" }, people.join("\n"))); }
            lines = all;
            let missing = app.info_small.1.is_none() && one.small.picture.is_none() && app.large.kept(one.id).is_none();
            note = if one.is_video() { app.video_note().to_owned() } else if !missing { String::new() }
                else if one.main().online { "This photo is only in the cloud. View large to download it.".into() } else { "Windows can't show this file here.".into() };
        }
        Some(Tile::Person(_)) | None => { ui.unclip(); return; }
    }

    let mut y = pic.bottom() + 14.0;
    let (bold, button) = (font(17.0, INK).bold(), ui.button_size(view, Kind::Ghost));
    let high = ui.c.line(bold).max(button.1);
    ui.c.label(&name, Rect::new(x, y, w + 10.0 - button.0, high), bold);
    ui.button(Act::ViewLarge, Rect::new(x + w + 10.0 - button.0, y + (high - button.1) / 2.0, button.0, button.1), view, Kind::Ghost, true);
    y += high + 3.0;
    y += ui.c.text(&about, Rect::new(x, y, w, 0.0), quiet.wraps().height(19.0));
    if !exposure.is_empty() { y += 8.0 + ui.c.text(&exposure, Rect::new(x, y + 8.0, w, 0.0), line.wraps()); }
    if !lens.is_empty() { y += 4.0 + ui.c.text(&lens, Rect::new(x, y + 4.0, w, 0.0), quiet.wraps()); }

    // The recipe, and then the files, each on a card with a button below.
    let recipe = app.chosen().and_then(|i| app.photos[i].info.as_ref()?.recipe.clone());
    if let Some(recipe) = recipe {
        y += 20.0;
        let (small, big) = (font(12.0, QUIET), font(20.0, INK).bold().wraps());
        let h = 14.0 + ui.c.line(small) + 2.0 + ui.c.measure(&recipe.film, big, w - 34.0).1 + 12.0;
        let all = h + lines_height(ui.c, &recipe.lines, w) + 59.0;
        ui.c.card(Rect::new(x, y, w, all), 6.0, PANEL, LINE);
        ui.c.text("Film simulation", Rect::new(x + 17.0, y + 14.0, w - 34.0, 0.0), small);
        ui.c.text(&recipe.film, Rect::new(x + 17.0, y + 16.0 + ui.c.line(small), w - 34.0, 0.0), big);
        let below = rows(ui.c, &recipe.lines, x, y + h, w);
        card_button(ui, Act::CopyRecipe, app.copied.unwrap_or("Copy recipe"), x, below, w);
        y += all;
    }
    y += 20.0;
    let all = lines_height(ui.c, &lines, w) + 60.0;
    ui.c.card(Rect::new(x, y, w, all), 6.0, PANEL, LINE);
    let below = rows(ui.c, &lines, x, y, w);
    card_button(ui, Act::Reveal, "Show in File Explorer", x, below, w);
    y += all;
    if !note.is_empty() { y += 16.0 + ui.c.text(&note, Rect::new(x, y + 16.0, w, 0.0), quiet.wraps().height(19.0)); }
    ui.unclip();

    let scroll = &mut app.scrolls[Pane::Info as usize];
    (scroll.view, scroll.content) = (r, y + 24.0 - top + 16.0);
    let most = scroll.most();
    if scroll.to > most || scroll.at > most { scroll.jump(scroll.to); }
    let scroll = *scroll;
    scroll_bar(ui, &scroll, Pane::Info);
}

/// The chosen photo, in the panel beside the sheet.
fn picture(ui: &Pen, app: &mut App, i: usize, r: Rect, needs: &mut Needs) {
    ui.c.fill(r, 0.0, BLACK);
    let one = &app.photos[i];
    if app.info_small.0 != one.id { app.info_small = (one.id, Small::default()); }
    if !one.known { needs.now.push(Task::About(one.id, one.main().clone())); }
    let shape = needs.shape(r.w, r.h, one.turn, false);
    need(&mut needs.now, needs.frame, SmallKey::Info(one.id), &one.files[0], &mut app.info_small.1, shape);
    let best = app.info_small.1.picture.as_ref().or_else(|| app.large.kept(one.id).map(|kept| &kept.picture)).or(one.small.picture.as_ref());
    if let Some(best) = best { ui.c.whole(best, r, one.turn, 1.0); }
    ui.c.corners(r, 6.0, PAGE);
}

/// A name on the left, and what it is on the right, which may take several lines. Where there is hardly any room beside the name, it goes below.
/// Returns how far from the left and from the top that is, and how high it is in all.
fn values<T: AsRef<str>, V: AsRef<str>>(c: &Canvas, lines: &[(T, V)], w: f32) -> Vec<(f32, f32, f32)> {
    let (words, quiet) = (font(13.0, INK).wraps().right(), font(13.0, QUIET));
    lines.iter().map(|(label, value)| {
        let left = c.width(label.as_ref(), quiet) + 12.0;
        let longest = value.as_ref().lines().map(|line| c.width(line, words)).fold(0.0, f32::max);
        let beside = w - 34.0 - left;
        let (left, top) = if beside < 110.0 && longest > beside { (0.0, c.line(quiet) + 2.0) } else { (left, 0.0) };
        (left, top, top + c.measure(value.as_ref(), words, w - 34.0 - left).1 + 17.0)
    }).collect()
}

fn lines_height<T: AsRef<str>, V: AsRef<str>>(c: &Canvas, lines: &[(T, V)], w: f32) -> f32 { values(c, lines, w).iter().map(|(.., h)| h).sum() }

fn rows<T: AsRef<str>, V: AsRef<str>>(c: &Canvas, lines: &[(T, V)], x: f32, mut y: f32, w: f32) -> f32 {
    for ((label, value), (left, top, h)) in lines.iter().zip(values(c, lines, w)) {
        c.rule(x, y, w, LINE);
        c.text(label.as_ref(), Rect::new(x + 17.0, y + 9.0, w - 34.0, h), font(13.0, QUIET));
        c.text(value.as_ref(), Rect::new(x + 17.0 + left, y + 9.0 + top, w - 34.0 - left, h), font(13.0, INK).wraps().right());
        y += h;
    }
    y
}

fn card_button(ui: &mut Pen, act: Act, label: &str, x: f32, y: f32, w: f32) {
    ui.c.rule(x, y, w, LINE);
    ui.button(act, Rect::new(x + 13.0, y + 13.0, w - 26.0, 34.0), label, Kind::Plain, true);
}

// ---- The large view ----

fn large(ui: &mut Pen, app: &mut App, r: Rect) {
    ui.c.fill(r, 0.0, BLACK);
    let stage = app.large.stage;
    ui.zone(Act::Stage, stage).name("Photo").role(Role::None).arrow();
    ui.clip(stage);
    let offset = app.large.offset();
    let at_side = |ui: &Pen, app: &App, shown: &Option<Shown>, side: f32| if let Some(shown) = shown {
        let place = app.large.place(ui.c, shown);
        ui.c.picture(&shown.picture, place.moved(ui.c.snap(offset + side * stage.w), 0.0), shown.turn, 1.0);
    };
    at_side(ui, app, &app.large.before, -1.0);
    at_side(ui, app, &app.large.after, 1.0);
    if let Some(shown) = app.shown() {
        let (base, (closer, spot)) = (app.large.place(ui.c, &shown), app.large.closer());
        let place = if closer == 1.0 && offset == 0.0 { base } else { Rect::new(ui.c.snap(base.x + spot.0 + offset), ui.c.snap(base.y + spot.1), base.w * closer, base.h * closer) };
        let angle = app.large.spin.now();
        // On the way from lying to standing it also changes its size.
        let other = app.large.place(ui.c, &Shown { turn: shown.turn + 1, ..shown.clone() });
        let ratio = if (angle.abs() as i32) % 180 == 0 { 1.0 } else { let part = (angle.abs() % 180.0) / 90.0; 1.0 + (other.h / base.w.max(1.0) - 1.0) * (1.0 - (1.0 - part).abs()) };
        ui.c.turned(angle, place.center(), || ui.c.scaled(ratio, place.center(), || ui.c.picture(&shown.picture, place, shown.turn, 1.0)));
    } else if let Some(i) = app.chosen() && app.photos[i].small.is_none() {
        ui.c.label(if app.photos[i].is_video() { "Video" } else { "No preview" }, stage, font(14.0, QUIET).center());
    }
    ui.unclip();

    if app.full && app.quiet { return; }
    let middle = stage.y + stage.h / 2.0 - 22.0;
    if app.beside(-1).is_some() { ui.round(Act::Previous, Rect::new(stage.x + 16.0, middle, 44.0, 44.0), Icon::Left, 22.0).name("Previous photo"); }
    if app.beside(1).is_some() { ui.round(Act::Next, Rect::new(stage.right() - 60.0, middle, 44.0, 44.0), Icon::Right, 22.0).name("Next photo"); }
    let Some(i) = app.chosen() else { return };
    let (favorite, corner) = (app.photos[i].favorite, |at: f32| Rect::new(stage.right() - 60.0 - at * 52.0, stage.y + 16.0, 44.0, 44.0));
    ui.round(Act::Slides, corner(5.0), if app.slides { Icon::Pause } else { Icon::Slides }, 22.0).tip(if app.slides { "Stop the slideshow (S)" } else { "Slideshow (S)" }).name("Slideshow");
    ui.round(Act::Full, corner(4.0), if app.full { Icon::Small } else { Icon::Full }, 22.0).tip(if app.full { "Leave full screen (F11)" } else { "Full screen (F11)" }).name("Full screen");
    ui.round(Act::Turn(3), corner(3.0), Icon::TurnLeft, 22.0).tip("Turn left (Shift+R)").name("Turn left");
    ui.round(Act::Turn(1), corner(2.0), Icon::TurnRight, 22.0).tip("Turn right (R)").name("Turn right");
    let heart = corner(1.0);
    let popped = popped(app, &Act::LargeHeart);
    if popped == 1.0 { ui.round_heart(Act::LargeHeart, heart, 22.0, favorite); }
    else { ui.round_heart(Act::LargeHeart, heart.middle(44.0 * popped, 44.0 * popped), 22.0 * popped, favorite); }
    ui.round(Act::CloseLarge, corner(0.0), Icon::Close, 22.0).tip("Close (Esc)").name("Close preview");
    if app.large.film_path.is_some() && !app.large.is_playing() { ui.round(Act::Play, stage.middle(72.0, 72.0), Icon::Play, 26.0).name("Play"); }
    film_bar(ui, app, stage);

    let one = &app.photos[i];
    let (video, exposure) = (app.video_note(), one.info.as_ref().map(|info| info.exposure().join("   ")).unwrap_or_default());
    let parts = if one.is_video() && !video.is_empty() { vec![one.name(), video] } else { vec![one.name(), one.film().unwrap_or(""), &exposure] };
    let text = parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("     ");
    if app.full {
        // On top of the photo, so it needs something dark behind it.
        let w = ui.c.width(&text, font(14.0, INK)).min(corner(5.0).x - 64.0 - stage.x);
        ui.c.fill(Rect::new(stage.x + 16.0, stage.y + 20.0, w + 28.0, 36.0), 6.0, 0xB3101010);
        ui.c.label(&text, Rect::new(stage.x + 30.0, stage.y + 20.0, w + 1.0, 36.0), font(14.0, INK));
        return;
    }
    let below = Rect::new(r.x + 28.0, stage.bottom(), r.w - 52.0, 60.0);
    let label = if one.selected { "Unselect" } else { "Select" };
    let left = ui.button_before(Act::LargeSelect, below.right(), below.y + 30.0, label, Kind::Plain, true, 34.0);
    ui.c.label(&text, Rect::new(below.x, below.y, left - 16.0 - below.x, below.h), font(14.0, QUIET));
}

/// The controls of a video: play, where it is, and how loud it is.
fn film_bar(ui: &mut Pen, app: &App, stage: Rect) {
    let Some(film) = &app.large.film else { return };
    let w = (stage.w - 48.0).min(640.0);
    let bar = Rect::new(stage.x + (stage.w - w) / 2.0, stage.bottom() - 54.0, w, 42.0);
    ui.c.card(bar, 6.0, RAISED, STRONG_LINE);
    ui.zone(Act::FilmBar, bar).role(Role::None).no_focus().arrow();
    let quiet_button = |ui: &mut Pen, act: Act, r: Rect, icon: Icon| {
        let hot = ui.is_hot(&act);
        if hot { ui.c.fill(r, r.h / 2.0, HOVER); }
        ui.c.icon(icon, r.middle(16.0, 16.0), INK, (icon == Icon::Play).then_some(INK), if icon == Icon::Pause { 4.0 } else { 1.9 });
        ui.zone(act, r).no_focus();
    };
    quiet_button(ui, Act::FilmButton, Rect::new(bar.x + 7.0, bar.y + 5.0, 32.0, 32.0), if film.playing { Icon::Pause } else { Icon::Play });
    if let Some(zone) = ui.zones.last_mut() { zone.name(if film.playing { "Pause" } else { "Play" }).tip(if film.playing { "Pause (Space)" } else { "Play (Space)" }); }

    let silent = app.data.muted || app.data.volume == 0.0;
    let loud = Rect::new(bar.right() - 17.0 - 76.0, bar.y + 9.0, 76.0, 24.0);
    slider(ui, Act::Volume, loud, if silent { 0.0 } else { app.data.volume }).name(format!("Volume, {} percent", (app.data.volume * 100.0).round())).tip("Volume (Up and Down)");
    let sound = Rect::new(loud.x - 36.0, bar.y + 5.0, 32.0, 32.0);
    quiet_button(ui, Act::Mute, sound, if silent { Icon::Quiet } else { Icon::Sound });
    if let Some(zone) = ui.zones.last_mut() { zone.name("Mute").tip(if silent { "Sound on (M)" } else { "Mute (M)" }).role(Role::Tick).on(silent); }

    let (length, position, words) = (film.length(), film.position(), font(13.0, QUIET));
    let time = format!("{} / {}", clock(position), clock(length));
    let w = ui.c.width(&time, words).max(76.0);
    let right = sound.x - 10.0;
    ui.c.label(&time, Rect::new(right - w, bar.y, w + 1.0, bar.h), words.right());
    let line = Rect::new(bar.x + 47.0, bar.y + 9.0, right - w - 8.0 - bar.x - 47.0, 24.0);
    slider(ui, Act::Seek, line, if length > 0.0 { (position / length) as f32 } else { 0.0 }).name(format!("Place in the video, {time}"));
}

/// A line that fills up, with a grip to move.
fn slider<'u>(ui: &'u mut Pen, act: Act, r: Rect, part: f32) -> &'u mut kit::ui::Zone<Act> {
    let (y, knob) = (r.y + r.h / 2.0, r.x + (r.w - 12.0).max(0.0) * part.clamp(0.0, 1.0));
    ui.c.fill(Rect::new(r.x, y - 2.0, r.w, 4.0), 2.0, STRONG_LINE);
    ui.c.fill(Rect::new(r.x, y - 2.0, knob + 6.0 - r.x, 4.0), 2.0, WHITE);
    ui.c.fill(Rect::new(knob, y - 6.0, 12.0, 12.0), 6.0, WHITE);
    ui.zone(act, r).role(Role::Slider).no_focus()
}

// ---- On top of everything ----

fn question(ui: &mut Pen, app: &mut App, all: Rect) {
    let Some(ask) = &mut app.ask else { return };
    ui.c.fill(all, 0.0, 0xD90A0A0A);
    ui.zone(Act::AskPage, all).role(Role::None).no_focus().arrow();
    let w = 480.0 - 66.0;
    let (title, detail, wrong) = (font(22.0, INK).bold().wraps(), font(14.0, 0xFFA8A8A8).wraps().height(21.0), font(13.0, INK).wraps());
    let part = |c: &Canvas, text: &str, how, gap: f32| if text.is_empty() { 0.0 } else { c.measure(text, how, w).1 + gap };
    let error = ask.wrong.clone().unwrap_or_default();
    let heights = [part(ui.c, &ask.title, title, 0.0), part(ui.c, &ask.detail, detail, 10.0), if ask.field.is_some() { 56.0 } else if ask.cutting.is_some() { CIRCLE + 24.0 } else if ask.part.is_some() { 24.0 + ui.c.line(wrong) } else { 0.0 }, part(ui.c, &error, wrong, 10.0)];
    let h = heights.iter().sum::<f32>() + 60.0 + 56.0;
    let card = all.middle(480.0, h);
    ui.c.card(card, 6.0, PANEL, STRONG_LINE);
    let (x, mut y) = (card.x + 33.0, card.y + 27.0);
    ui.c.text(&ask.title, Rect::new(x, y, w, 0.0), title);
    y += heights[0];
    ui.c.text(&ask.detail, Rect::new(x, y + 10.0, w, 0.0), detail);
    y += heights[1];
    if let Some(field) = &mut ask.field {
        let r = Rect::new(x, y + 18.0, w, 38.0);
        let focused = app.focus == Focus::Ask;
        ui.c.card(r, 6.0, CONTROL, if focused { QUIET } else { STRONG_LINE });
        field.draw(ui.c, r.cut(13.0, 1.0, 11.0, 1.0), ASK_FONT, focused, app.blink);
        ui.zone(Act::AskField, r).name(&ask.title).role(Role::Field).arrow();
    }
    let mut ready = true;
    if let Some(cutting) = &ask.cutting {
        ready = cutting.frame.is_some();
        cut_out(ui, cutting, Rect::new(x, y + 24.0, w, CIRCLE));
    }
    if let Some(done) = ask.part {
        ui.c.text(&ask.progress(), Rect::new(x, y + 12.0, w, 0.0), wrong.color(QUIET));
        ui.meter(x, y + heights[2] - 4.0, w, done);
    }
    y += heights[2];
    ui.c.text(&error, Rect::new(x, y + 10.0, w, 0.0), wrong);
    y += heights[3] + 22.0;
    let mut left = x;
    if !ask.yes.is_empty() {
        let main = ui.button_size(ask.yes, Kind::Primary).0.max(108.0);
        ui.button(Act::AskMain, Rect::new(x, y, main, 38.0), ask.yes, Kind::Primary, ready);
        left += main + 8.0;
    }
    let side = ui.button_size(ask.no, Kind::Plain).0 + 12.0;
    ui.button(Act::AskSide, Rect::new(left, y, side, 38.0), ask.no, Kind::Plain, true);
}

/// A photo in its circle, where it can be moved, beside it how close it is and how it looks when it is small.
fn cut_out(ui: &mut Pen, cutting: &Cutting, r: Rect) {
    let round = |c: &Canvas, place: Rect| {
        c.fill(place, place.w / 2.0, CONTROL);
        let (Some(picture), Some(frame)) = (&cutting.picture, cutting.frame) else { return };
        let (left, top, side) = frame.square(cutting.size);
        let by = place.w / side;
        c.clip(place);
        c.picture(picture, Rect::new(place.x - left * by, place.y - top * by, cutting.size.0 * by, cutting.size.1 * by), 0, 1.0);
        c.unclip();
        c.corners(place, place.w / 2.0, PANEL);
    };
    let ready = cutting.frame.is_some();
    let circle = Rect::new(ui.c.snap(r.x), ui.c.snap(r.y), CIRCLE, CIRCLE);
    round(ui.c, circle);
    ui.c.outline(circle.inset(-3.0), CIRCLE / 2.0 + 3.0, STRONG_LINE, 1.0);
    ui.zone(Act::Cutout, circle).name("The photo in its circle. The arrow keys move it").role(Role::None).enabled(ready).no_focus().arrow();
    let beside = r.cut(CIRCLE + 28.0, 0.0, 0.0, 0.0);
    let (words, line) = (font(13.0, QUIET), 20.0);
    let zoom = format!("{:.1}\u{d7}", cutting.zoom());
    ui.c.label("Zoom", Rect::new(beside.x, r.y + 14.0, beside.w, line), words);
    ui.c.label(&zoom, Rect::new(beside.x, r.y + 14.0, beside.w, line), words.right());
    slider(ui, Act::CutZoom, Rect::new(beside.x, r.y + 38.0, beside.w, 22.0), cutting.part()).name(format!("Zoom, {zoom}")).enabled(ready);
    ui.c.label("Small", Rect::new(beside.x, r.y + 80.0, 50.0, 40.0), words);
    for (at, wide) in [(54.0, 40.0), (106.0, 24.0)] { round(ui.c, Rect::new(ui.c.snap(beside.x + at), ui.c.snap(r.y + 80.0 + (40.0 - wide) / 2.0), wide, wide)); }
    let w = ui.button_size("Center", Kind::Plain).0;
    ui.button(Act::CutCenter, Rect::new(beside.x, r.bottom() - 42.0, w, 32.0), "Center", Kind::Plain, ready).tip("Put the face in the middle again (0)");
}

fn menu(ui: &mut Pen, app: &mut App, all: Rect) {
    let Some(menu) = &mut app.menu else { return };
    ui.zone(Act::MenuPage, all).role(Role::None).no_focus().arrow();
    let (words, keys) = (font(13.0, INK), font(12.0, FAINT));
    let wide = menu.items.iter().map(|item| ui.c.width(&item.label, words) + if item.keys.is_empty() { 0.0 } else { 24.0 + ui.c.width(item.keys, keys) }).fold(0.0, f32::max) + 30.0;
    let (w, h) = (wide.clamp(232.0, 380.0), menu.height().min(all.h - 8.0));
    menu.most = menu.height() - h;
    menu.from = menu.from.clamp(0.0, menu.most);
    let x = if menu.at.0 + w > all.right() - 4.0 { (menu.at.0 - w).max(4.0) } else { menu.at.0 };
    let r = Rect::new(ui.c.snap(x), ui.c.snap(menu.at.1.min(all.bottom() - h - 4.0).max(4.0)), w, h);
    ui.c.card(r, 6.0, RAISED, STRONG_LINE);
    ui.clip(r.cut(1.0, 5.0, 1.0, 5.0));
    let mut y = r.y + 5.0 - ui.c.snap(menu.from);
    for (at, item) in menu.items.iter().enumerate() {
        if item.command.is_none() { ui.c.rule(r.x + 11.0, y + 4.0, r.w - 22.0, STRONG_LINE); y += 9.0; continue; }
        let row = Rect::new(r.x + 5.0, y, r.w - 10.0, 30.0);
        if menu.chosen == Some(at) && item.enabled { ui.c.fill(row, 4.0, STRONG_LINE); }
        let strength = if item.enabled { 1.0 } else { 0.4 };
        let beside = if item.keys.is_empty() { 10.0 } else { 22.0 + ui.c.width(item.keys, keys) };
        ui.c.label(&item.label, row.cut(10.0, 0.0, beside, 0.0), words.color(faded(INK, strength)));
        ui.c.label(item.keys, row.cut(10.0, 0.0, 10.0, 0.0), keys.right().color(faded(FAINT, strength)));
        ui.zone(Act::Menu(at), row).name(&item.label).role(Role::Menu).enabled(item.enabled).no_focus().arrow();
        y += 30.0;
    }
    ui.unclip();
}

fn tip(ui: &mut Pen, app: &App, all: Rect) {
    let Some((act, at)) = &app.tip else { return };
    let Some(text) = ui.zones.iter().rev().find(|zone| zone.act == *act).map(|zone| zone.tip.clone()).filter(|text| !text.is_empty()) else { return };
    let words = font(12.5, INK);
    let (w, h) = (ui.c.width(&text, words) + 22.0, ui.c.line(words) + 14.0);
    let y = if at.1 + 20.0 + h > all.bottom() { at.1 - h - 6.0 } else { at.1 + 20.0 };
    let r = Rect::new(ui.c.snap(at.0.min(all.right() - w - 4.0).max(4.0)), ui.c.snap(y), w.min(all.w - 8.0), h);
    ui.c.card(r, 6.0, RAISED, STRONG_LINE);
    ui.c.label(&text, r.cut(11.0, 0.0, 10.0, 0.0), words);
}
