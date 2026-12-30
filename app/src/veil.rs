//! Folders that are kept out of sight: hidden ones, and those that only a PIN opens.

use crate::media::key;

/// Which folders are out of sight, as Windows compares their paths. A copy goes to whoever looks for photos.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Veil { pub hidden: Vec<String>, pub secure: Vec<String> }

/// Whether a path is this folder, or in it. Both as `key` makes them.
fn is_in(path: &str, folder: &str) -> bool { path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\')) }

impl Veil {
    pub fn is_empty(&self) -> bool { self.hidden.is_empty() && self.secure.is_empty() }

    /// Whether something isn't to be seen, because it is such a folder or in one.
    pub fn covers(&self, path: &str) -> bool { !self.is_empty() && self.covers_key(&key(path)) }
    pub fn covers_key(&self, key: &str) -> bool { self.hidden.iter().chain(&self.secure).any(|folder| is_in(key, folder)) }

    /// Whether something is behind the PIN.
    pub fn secures(&self, path: &str) -> bool { !self.secure.is_empty() && { let path = key(path); self.secure.iter().any(|folder| is_in(&path, folder)) } }

    /// Whether this very folder is hidden.
    pub fn hides(&self, folder: &str) -> bool { !self.hidden.is_empty() && self.hidden.contains(&key(folder)) }

    /// What is still out of sight for somebody who is in this place already.
    pub fn from(&self, place: &str) -> Veil {
        let place = key(place);
        let beyond = |folders: &[String]| folders.iter().filter(|folder| !is_in(&place, folder)).cloned().collect();
        Veil { hidden: beyond(&self.hidden), secure: beyond(&self.secure) }
    }

    /// Without what is behind the PIN. What is only hidden can be seen.
    pub fn only_secure(&self) -> Veil { Veil { hidden: Vec::new(), secure: self.secure.clone() } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_out_of_sight() {
        let veil = Veil { hidden: vec![key(r"C:\Games\Textures"), key(r"E:\")], secure: vec![key(r"C:\Photos\Ours\")] };
        for path in [r"C:\Games\textures", r"c:\games\Textures\a.png", r"C:\Games\Textures\wood\b.png", r"E:\", r"E:\x.jpg", r"C:\Photos\Ours\2026\c.jpg"] { assert!(veil.covers(path), "{path}"); }
        for path in [r"C:\Games", r"C:\Games\Textures 2\a.png", r"C:\Photos", r"C:\Photos\Our.jpg", r"D:\"] { assert!(!veil.covers(path), "{path}"); }
        assert!(veil.hides(r"C:\Games\Textures\") && !veil.hides(r"C:\Games\Textures\wood") && !veil.hides(r"C:\Photos\Ours"));
        assert!(veil.secures(r"C:\Photos\Ours\c.jpg") && !veil.secures(r"E:\x.jpg"));
        let inside = veil.from(r"C:\Photos\Ours\2026");
        assert!(!inside.covers(r"C:\Photos\Ours\2026\c.jpg") && inside.covers(r"E:\x.jpg"), "who is in there sees what is in there");
        assert!(veil.from(r"C:\Photos").covers(r"C:\Photos\Ours"));
        assert!(!veil.only_secure().covers(r"E:\x.jpg") && veil.only_secure().covers(r"C:\Photos\Ours"));
        assert!(!Veil::default().covers(r"C:\"));
    }
}
