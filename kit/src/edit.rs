//! A line of text that people type in.

use crate::canvas::{Canvas, Font, Rect};
use crate::system::{Clipboard, copy_text};
use crate::theme;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Did { Nothing, Moved, Changed }

/// Places in the text are counted the way Windows does, in units of UTF-16.
#[derive(Default)]
pub struct Edit {
    text: String,
    units: Vec<u16>,
    caret: usize,
    anchor: usize,
    scroll: f32,
    /// The first half of a letter that arrives in two.
    half: Option<u16>,
    undo: Vec<(Vec<u16>, usize)>,
    /// Whether the last change was plain typing, which is undone as a whole.
    typing: bool,
    most: usize,
    /// For a PIN: takes only digits, shows dots, and hands nothing to the clipboard.
    secret: bool,
    origin: f32,
    /// Where the caret was last drawn, from the window's corner.
    pub caret_at: (f32, f32),
}

impl Edit {
    pub fn new(most: usize) -> Self { Edit { most, ..Default::default() } }

    pub fn secret(most: usize) -> Self { Edit { most, secret: true, ..Default::default() } }

    pub fn text(&self) -> &str { &self.text }
    /// What people may see of it.
    pub fn shown(&self) -> std::borrow::Cow<'_, str> { if self.secret { "\u{2022}".repeat(self.units.len()).into() } else { self.text.as_str().into() } }
    fn may_have(&self, unit: u16) -> bool { !self.secret || (b'0' as u16..=b'9' as u16).contains(&unit) }
    pub fn is_empty(&self) -> bool { self.units.is_empty() }

    /// Starts over with this text, all of it selected.
    pub fn set(&mut self, text: &str) {
        self.units = text.encode_utf16().filter(|&unit| self.may_have(unit)).take(self.most).collect();
        self.undo.clear();
        self.scroll = 0.0;
        self.typing = false;
        self.select_all();
        self.refresh();
    }

    pub fn select_all(&mut self) { (self.anchor, self.caret) = (0, self.units.len()); }

    fn refresh(&mut self) { self.text = String::from_utf16_lossy(&self.units); }

    fn chosen(&self) -> std::ops::Range<usize> { self.caret.min(self.anchor)..self.caret.max(self.anchor) }

    fn chosen_text(&self) -> String { String::from_utf16_lossy(&self.units[self.chosen()]) }

    fn change(&mut self, range: std::ops::Range<usize>, with: &[u16], typing: bool) -> Did {
        if range.is_empty() && with.is_empty() { return Did::Nothing; }
        let room = self.most.saturating_sub(self.units.len() - range.len());
        let mut with = &with[..with.len().min(room)];
        // Never half of a letter.
        if let [rest @ .., last] = with && (0xD800..0xDC00).contains(last) { with = rest; }
        if !(typing && self.typing) { self.undo.push((self.units.clone(), self.caret)); }
        self.typing = typing;
        let start = range.start;
        self.units.splice(range, with.iter().copied());
        self.caret = start + with.len();
        self.anchor = self.caret;
        self.refresh();
        Did::Changed
    }

    pub fn insert(&mut self, text: &str) -> Did {
        let units: Vec<u16> = text.chars().filter(|letter| !letter.is_control()).collect::<String>().encode_utf16().filter(|&unit| self.may_have(unit)).collect();
        self.change(self.chosen(), &units, false)
    }

    /// A letter from the keyboard, in one or two parts.
    pub fn letter(&mut self, unit: u16) -> Did {
        if (0xD800..0xDC00).contains(&unit) { self.half = Some(unit); return Did::Nothing; }
        let units = match self.half.take() { Some(half) if (0xDC00..0xE000).contains(&unit) => vec![half, unit], _ => vec![unit] };
        if units.len() == 1 && (unit < 32 || unit == 127 || (0xDC00..0xE000).contains(&unit)) || !units.iter().all(|&unit| self.may_have(unit)) { return Did::Nothing; }
        self.change(self.chosen(), &units, true)
    }

    fn before(&self, at: usize, word: bool) -> usize {
        if at == 0 { return 0; }
        let mut to = at - 1;
        if word {
            while to > 0 && self.units[to] == b' ' as u16 { to -= 1; }
            while to > 0 && self.units[to - 1] != b' ' as u16 { to -= 1; }
        }
        if to > 0 && (0xDC00..0xE000).contains(&self.units[to]) { to -= 1; }
        to
    }

    fn after(&self, at: usize, word: bool) -> usize {
        let end = self.units.len();
        if at >= end { return end; }
        let mut to = at + 1;
        if word {
            while to < end && self.units[to] != b' ' as u16 { to += 1; }
            while to < end && self.units[to] == b' ' as u16 { to += 1; }
        }
        if to < end && (0xDC00..0xE000).contains(&self.units[to]) { to += 1; }
        to
    }

    pub fn key(&mut self, window: HWND, key: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Did {
        let chosen = self.chosen();
        let to = match key {
            VK_LEFT if !shift && !chosen.is_empty() && !ctrl => chosen.start,
            VK_RIGHT if !shift && !chosen.is_empty() && !ctrl => chosen.end,
            VK_LEFT => self.before(self.caret, ctrl),
            VK_RIGHT => self.after(self.caret, ctrl),
            VK_HOME => 0,
            VK_END => self.units.len(),
            VK_BACK => return if chosen.is_empty() { self.change(self.before(self.caret, ctrl)..self.caret, &[], false) } else { self.change(chosen, &[], false) },
            VK_DELETE if !shift => return if chosen.is_empty() { self.change(self.caret..self.after(self.caret, ctrl), &[], false) } else { self.change(chosen, &[], false) },
            VK_A if ctrl => { self.select_all(); return Did::Moved; }
            VK_C | VK_X | VK_INSERT | VK_DELETE if (ctrl || key == VK_DELETE) && !chosen.is_empty() => {
                if self.secret || !copy_text(window, &self.chosen_text()) { return Did::Nothing; }
                return if matches!(key, VK_X | VK_DELETE) { self.change(chosen, &[], false) } else { Did::Nothing };
            }
            VK_V | VK_INSERT if ctrl || shift => {
                let text = Clipboard::open(window).and_then(|clipboard| clipboard.text());
                return text.map_or(Did::Nothing, |text| self.insert(&text));
            }
            VK_Z if ctrl => {
                let Some((units, caret)) = self.undo.pop() else { return Did::Nothing };
                (self.units, self.caret, self.anchor, self.typing) = (units, caret, caret, false);
                self.refresh();
                return Did::Changed;
            }
            _ => return Did::Nothing,
        };
        self.caret = to;
        if !shift { self.anchor = to; }
        self.typing = false;
        Did::Moved
    }

    /// A click. The second one in a row takes the word, the third everything.
    pub fn press(&mut self, canvas: &Canvas, font: Font, x: f32, clicks: u32, shift: bool) {
        let at = canvas.letter_at(&self.shown(), font, x - self.origin).min(self.units.len());
        self.typing = false;
        match clicks {
            1 => { self.caret = at; if !shift { self.anchor = at; } }
            2 => {
                let space = |unit: &u16| *unit == b' ' as u16;
                self.anchor = self.units[..at].iter().rposition(space).map_or(0, |space| space + 1);
                self.caret = self.units[at..].iter().position(space).map_or(self.units.len(), |space| at + space);
            }
            _ => self.select_all(),
        }
    }

    pub fn drag(&mut self, canvas: &Canvas, font: Font, x: f32) { self.caret = canvas.letter_at(&self.shown(), font, x - self.origin).min(self.units.len()); }

    /// Draws the text in the middle of a place's height, scrolled so that the caret can be seen.
    pub fn draw(&mut self, canvas: &Canvas, r: Rect, font: Font, focused: bool, blink: bool) {
        let text = self.shown().into_owned();
        let caret = canvas.place_of(&text, font, self.caret);
        let all = canvas.width(&text, font);
        self.scroll = self.scroll.min((all + 2.0 - r.w).max(0.0)).min(caret).max(caret + 2.0 - r.w).max(0.0);
        self.origin = r.x - self.scroll;
        let h = canvas.line(font);
        let top = r.y + (r.h - h) / 2.0;
        canvas.clip(Rect::new(r.x - 1.0, r.y, r.w + 2.0, r.h));
        let chosen = self.chosen();
        if focused && !chosen.is_empty() {
            let (from, to) = (canvas.place_of(&text, font, chosen.start), canvas.place_of(&text, font, chosen.end));
            canvas.fill(Rect::new(self.origin + from, top, to - from, h), 0.0, 0xFF4A4A4A);
        }
        canvas.text(&text, Rect::new(self.origin, top, 100_000.0, h), Font { wraps: false, ..font });
        if focused && blink { canvas.fill(Rect::new(canvas.snap(self.origin + caret), top, canvas.thin(), h), 0.0, theme::WHITE); }
        canvas.unclip();
        self.caret_at = (self.origin + caret, top);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(edit: &mut Edit, key: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Did { edit.key(HWND::default(), key, ctrl, shift) }

    #[test]
    fn typing_moving_and_undoing() {
        let mut edit = Edit::new(12);
        edit.set("foto one");
        assert_eq!(edit.chosen(), 0..8);
        press(&mut edit, VK_END, false, false);
        for unit in "\u{1F4F7}".encode_utf16() { edit.letter(unit); }
        assert_eq!(edit.text(), "foto one\u{1F4F7}");
        press(&mut edit, VK_BACK, false, false);
        assert_eq!(edit.text(), "foto one", "both halves of a letter go together");
        press(&mut edit, VK_LEFT, true, true);
        assert_eq!(edit.chosen_text(), "one");
        edit.insert("sekiz\n harf ve fazla");
        assert_eq!(edit.text(), "foto sekiz h", "no more than fits, and no line breaks");
        press(&mut edit, VK_Z, true, false);
        press(&mut edit, VK_Z, true, false);
        assert_eq!(edit.text(), "foto one\u{1F4F7}");
        press(&mut edit, VK_HOME, false, false);
        press(&mut edit, VK_DELETE, true, false);
        assert_eq!(edit.text(), "one\u{1F4F7}");
        assert_eq!(edit.letter(27), Did::Nothing);
    }

    #[test]
    fn a_pin_stays_unseen() {
        let mut edit = Edit::secret(4);
        for letter in "2a5\u{1F4F7}80".encode_utf16() { edit.letter(letter); }
        assert_eq!((edit.text(), &*edit.shown()), ("2580", "\u{2022}\u{2022}\u{2022}\u{2022}"));
        edit.select_all();
        assert_eq!(press(&mut edit, VK_X, true, false), Did::Nothing);
        assert_eq!(edit.text(), "2580", "it can't be cut out");
        edit.insert("1 2-3");
        assert_eq!(edit.text(), "123");
    }
}
