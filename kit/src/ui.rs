//! Buttons and the like. The window is drawn anew whenever something changes, and everything that can be clicked
//! leaves a zone behind, which says what is under the mouse and what a screen reader can read.

use crate::canvas::{Canvas, Rect, font};
use crate::icons::Icon;
use crate::theme::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role { Button, Choice, Tick, Item, Field, Slider, Text, Menu, None }

/// A place that does something when it is clicked.
#[derive(Clone, Debug)]
pub struct Zone<A> {
    pub act: A,
    pub rect: Rect,
    pub name: String,
    pub tip: String,
    pub role: Role,
    pub on: Option<bool>,
    pub enabled: bool,
    /// Can be reached with the Tab key.
    pub focus: bool,
    pub hand: bool,
}

impl<A> Zone<A> {
    pub fn name(&mut self, name: impl Into<String>) -> &mut Self { self.name = name.into(); self }
    pub fn tip(&mut self, tip: impl Into<String>) -> &mut Self { self.tip = tip.into(); if self.name.is_empty() { self.name = self.tip.clone(); } self }
    pub fn role(&mut self, role: Role) -> &mut Self { self.role = role; self }
    pub fn on(&mut self, on: bool) -> &mut Self { self.on = Some(on); self }
    pub fn enabled(&mut self, enabled: bool) -> &mut Self { self.enabled = enabled; self.hand &= enabled; self }
    /// Only for the mouse.
    pub fn no_focus(&mut self) -> &mut Self { self.focus = false; self }
    pub fn arrow(&mut self) -> &mut Self { self.hand = false; self }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Plain,
    /// The one main action on a page: white on black.
    Primary,
    /// Quiet actions: words only until the pointer is on them.
    Ghost,
}

/// The pointer and the keyboard, as they were when the drawing began.
pub struct Touch<A> { pub hot: Option<A>, pub down: Option<A>, pub focus: Option<A> }

pub struct Ui<'c, A> { pub c: &'c mut Canvas, pub zones: Vec<Zone<A>>, pub touch: Touch<A>, clips: Vec<Rect> }

impl<'c, A: Clone + PartialEq> Ui<'c, A> {
    pub fn new(c: &'c mut Canvas, touch: Touch<A>) -> Self { let all = c.area(); Ui { c, zones: Vec::with_capacity(160), touch, clips: vec![all] } }

    pub fn is_hot(&self, act: &A) -> bool { self.touch.hot.as_ref() == Some(act) }
    pub fn is_down(&self, act: &A) -> bool { self.touch.down.as_ref() == Some(act) && self.is_hot(act) }
    pub fn is_focused(&self, act: &A) -> bool { self.touch.focus.as_ref() == Some(act) }

    pub fn zone(&mut self, act: A, rect: Rect) -> &mut Zone<A> {
        let rect = rect.common(self.clips.last().expect("the window itself"));
        self.zones.push(Zone { act, rect, name: String::new(), tip: String::new(), role: Role::Button, on: None, enabled: true, focus: true, hand: true });
        self.zones.last_mut().expect("the one just added")
    }

    pub fn clip(&mut self, r: Rect) { self.c.clip(r); let now = r.common(self.clips.last().expect("the window itself")); self.clips.push(now); }
    pub fn unclip(&mut self) { self.clips.pop(); self.c.unclip(); }

    /// The part of the window that can be drawn on now.
    pub fn view(&self) -> Rect { *self.clips.last().expect("the window itself") }

    pub fn ring(&self, act: &A, r: Rect) { if self.is_focused(act) { self.c.outline(r.inset(-3.0), 8.0, WHITE, 2.0); } }

    pub fn button_size(&self, label: &str, kind: Kind) -> (f32, f32) {
        match kind {
            Kind::Plain => (self.c.width(label, font(13.0, INK).bold()) + 30.0, 34.0),
            Kind::Primary => (self.c.width(label, font(14.0, INK).bold()) + 40.0, 38.0),
            Kind::Ghost => (self.c.width(label, font(13.0, INK)) + 20.0, 28.0),
        }
    }

    pub fn button(&mut self, act: A, r: Rect, label: &str, kind: Kind, enabled: bool) -> &mut Zone<A> {
        let (hot, down) = (enabled && self.is_hot(&act), enabled && self.is_down(&act));
        let c = &*self.c;
        match kind {
            // Buttons give a little when pressed.
            Kind::Plain => c.scaled(if down { 0.97 } else { 1.0 }, r.center(), || {
                let strength = if enabled { 1.0 } else { 0.4 };
                c.card(r, 6.0, faded(if hot { HOVER } else { CONTROL }, strength), faded(STRONG_LINE, strength));
                c.label(label, r, font(13.0, faded(INK, strength)).bold().center());
            }),
            Kind::Primary => c.scaled(if down { 0.97 } else { 1.0 }, r.center(), || {
                c.fill(r, 6.0, if !enabled { CONTROL } else if hot { 0xFFD6D6D6 } else { WHITE });
                c.label(label, r, font(14.0, if enabled { PAGE } else { FAINT }).bold().center());
            }),
            Kind::Ghost => {
                if hot { c.fill(r, 6.0, CONTROL); }
                c.label(label, r, font(13.0, if !enabled { faded(QUIET, 0.4) } else if hot { INK } else { QUIET }).center());
            }
        }
        self.ring(&act, r);
        self.zone(act, r).name(label).enabled(enabled)
    }

    /// Lays buttons out from the right. Returns where the next one to the left may end.
    pub fn button_before(&mut self, act: A, right: f32, middle: f32, label: &str, kind: Kind, enabled: bool, height: f32) -> f32 {
        let (w, h) = self.button_size(label, kind);
        let h = h.max(height);
        let r = Rect::new(right - w, middle - h / 2.0, w, h);
        self.button(act, r, label, kind, enabled);
        r.x
    }

    /// A small button with only an icon.
    pub fn icon_button(&mut self, act: A, r: Rect, icon: Icon, size: f32, enabled: bool) -> &mut Zone<A> {
        let hot = enabled && self.is_hot(&act);
        if hot { self.c.fill(r, 6.0, CONTROL); }
        self.c.icon(icon, r.middle(size, size), if !enabled { faded(QUIET, 0.35) } else if hot { INK } else { QUIET }, None, 1.9);
        self.ring(&act, r);
        self.zone(act, r).enabled(enabled)
    }

    /// A round button on top of a picture. It leaves the keyboard to the photos.
    pub fn round(&mut self, act: A, r: Rect, icon: Icon, size: f32) -> &mut Zone<A> {
        let hot = self.is_hot(&act);
        let radius = r.h / 2.0;
        self.c.card(r, radius, if hot { HOVER } else { 0xD9141414 }, STRONG_LINE);
        self.c.icon(icon, r.middle(size, size), INK, (icon == Icon::Play).then_some(INK), if icon == Icon::Pause { 4.0 } else { 1.9 });
        self.zone(act, r).no_focus()
    }

    pub fn round_heart(&mut self, act: A, r: Rect, size: f32, on: bool) -> &mut Zone<A> {
        let hot = self.is_hot(&act);
        self.c.card(r, r.h / 2.0, if hot { HOVER } else { 0xD9141414 }, STRONG_LINE);
        self.c.icon(Icon::Heart, r.middle(size, size), if on { HEART } else { INK }, on.then_some(HEART), 1.9);
        self.zone(act, r).no_focus().name("Favorite").tip("Favorite (F)").role(Role::Tick).on(on)
    }

    pub fn tick(&mut self, act: A, x: f32, y: f32, label: &str, on: bool) -> &mut Zone<A> {
        let words = font(14.0, INK);
        let r = Rect::new(x, y, 28.0 + self.c.width(label, words), self.c.line(words).max(18.0));
        let square = Rect::new(x, y + (r.h - 18.0) / 2.0, 18.0, 18.0);
        let hot = self.is_hot(&act);
        if on { self.c.fill(square, 4.0, WHITE); self.c.icon(Icon::Tick, square, PAGE, None, 2.7); } else { self.c.outline(square, 4.0, if hot { INK } else { QUIET }, 1.5); }
        self.c.label(label, Rect::new(x + 28.0, y, r.w, r.h), words);
        self.ring(&act, r);
        self.zone(act, r).name(label).role(Role::Tick).on(on)
    }

    pub fn meter(&self, x: f32, y: f32, w: f32, part: f32) {
        self.c.fill(Rect::new(x, y, w, 4.0), 2.0, HOVER);
        if part > 0.0 { self.c.fill(Rect::new(x, y, (w * part.min(1.0)).max(4.0), 4.0), 2.0, WHITE); }
    }
}
