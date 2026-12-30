//! The folders that only a PIN opens in this app. They stay where they are on the disk and aren't changed: whoever knows the place can still open
//! them in File Explorer. Of the PIN itself only something is kept that can't be turned back into it.

use crate::data::{Move, followed, load, log, save};
use crate::media::{exists, is_inside, is_same, join};
use crate::time::{Ticks, now};
use kit::json::Json;
use kit::windows::Win32::Security::Cryptography::{BCRYPT_HMAC_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptDeriveKeyPBKDF2, BCryptGenRandom};
use std::io;

pub const SHORTEST: usize = 4;
pub const LONGEST: usize = 12;
/// So many that trying out one PIN takes a tenth of a second or two, and trying out many takes long.
const ROUNDS: u64 = 200_000;
/// After this many wrong ones there is a pause, which gets longer with every further one.
const TRIES: i64 = 5;
const SECOND: Ticks = 10_000_000;
const MILLISECOND: Ticks = SECOND / 1000;

#[derive(Clone, PartialEq)]
struct Lock { salt: Vec<u8>, sum: Vec<u8>, rounds: u64 }

#[derive(Default)]
pub struct Vault { data: String, pub folders: Vec<String>, lock: Option<Lock>, wrong: i64, until: Ticks, open: Ticks }

const FILE: &str = "secure.json";

fn sum(pin: &str, salt: &[u8], rounds: u64) -> io::Result<Vec<u8>> {
    let mut sum = vec![0u8; 32];
    // SAFETY: Windows gets places of the lengths it is told.
    unsafe { BCryptDeriveKeyPBKDF2(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(pin.as_bytes()), Some(salt), rounds, &mut sum, 0) }.ok().map_err(|error| io::Error::other(error.message()))?;
    Ok(sum)
}

fn hex(data: &[u8]) -> Json { Json::Text(data.iter().map(|part| format!("{part:02x}")).collect()) }
fn from_hex(text: &str) -> Option<Vec<u8>> { if !text.is_ascii() || text.len() % 2 == 1 { return None; } (0..text.len() / 2).map(|at| u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).ok()).collect() }

impl Vault {
    pub fn open(data: &str) -> Vault { let mut vault = Vault { data: data.to_owned(), ..Default::default() }; vault.look_again(); vault }

    /// Another window may have changed something.
    pub fn look_again(&mut self) {
        let path = join(&self.data, FILE);
        if !exists(&path) { (self.folders, self.lock, self.wrong, self.until, self.open) = Default::default(); return; }
        // One that can't be read is kept, and so is what is known already.
        let Some(all) = load(&path) else {
            let _ = std::fs::copy(&path, format!("{path}.damaged"));
            return log(&self.data, "The list of secure folders can't be read.");
        };
        self.folders = all.get("Folders").list().unwrap_or_default().iter().filter_map(|folder| folder.text().map(str::to_owned)).collect();
        self.lock = (|| Some(Lock { salt: from_hex(all.get("Salt").text()?)?, sum: from_hex(all.get("Pin").text()?)?, rounds: all.get("Rounds").whole()?.max(1) as u64 }))();
        (self.wrong, self.until, self.open) = (all.get("Wrong").whole().unwrap_or(0), all.get("Until").whole().unwrap_or(0), all.get("Open").whole().unwrap_or(0));
    }

    fn save(&self) -> io::Result<()> {
        let mut all = vec![("Folders".into(), Json::List(self.folders.iter().cloned().map(Json::Text).collect()))];
        if let Some(lock) = &self.lock { all.extend([("Salt".into(), hex(&lock.salt)), ("Pin".into(), hex(&lock.sum)), ("Rounds".into(), Json::Whole(lock.rounds as i64)), ("Wrong".into(), Json::Whole(self.wrong)), ("Until".into(), Json::Whole(self.until)), ("Open".into(), Json::Whole(self.open))]); }
        save(&join(&self.data, FILE), &Json::Object(all))
    }

    pub fn has_pin(&self) -> bool { self.lock.is_some() }

    pub fn set_pin(&mut self, pin: &str) -> io::Result<()> {
        let mut salt = vec![0u8; 16];
        // SAFETY: a plain call that fills the place it is given.
        unsafe { BCryptGenRandom(None, &mut salt, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok().map_err(|error| io::Error::other(error.message()))?;
        let lock = Lock { sum: sum(pin, &salt, ROUNDS)?, salt, rounds: ROUNDS };
        self.look_again();
        (self.lock, self.wrong, self.until, self.open) = (Some(lock), 0, 0, 0);
        self.save()
    }

    /// Tries a PIN. Says what is wrong if it isn't the right one.
    pub fn try_pin(&mut self, pin: &str) -> Result<(), String> {
        self.look_again();
        let Some(lock) = &self.lock else { return Ok(()) };
        let wait = (self.until - now()) / SECOND;
        // A clock that was set back must not lock anybody out for years.
        if wait > 0 && wait <= 3600 { return Err(format!("Too many wrong tries. Try again in {}.", spell(wait + 1))); }
        let right = sum(pin, &lock.salt, lock.rounds).map_err(|error| kit::system::why(&error))? == lock.sum;
        let before = (self.wrong, self.until);
        (self.wrong, self.until) = if right { (0, 0) } else { (self.wrong + 1, 0) };
        let pause = if self.wrong < TRIES { 0 } else { (30i64 << (self.wrong - TRIES).min(10)).min(3600) };
        if pause > 0 { self.until = now() + pause * SECOND; }
        if before != (self.wrong, self.until) && let Err(error) = self.save() { log(&self.data, &format!("Saving a wrong PIN failed: {error}")); }
        if right { Ok(()) } else if pause > 0 { Err(format!("That isn't the PIN. Try again in {}.", spell(pause))) } else { Err("That isn't the PIN.".into()) }
    }

    /// The PIN was entered not long ago, so that whoever opens the app within so many milliseconds isn't asked again.
    pub fn leave_open(&mut self, milliseconds: u64) -> io::Result<()> {
        self.look_again();
        if self.lock.is_none() { return Ok(()); }
        self.open = now() + milliseconds as i64 * MILLISECOND;
        self.save()
    }

    /// How many milliseconds of that are left. Counts only once.
    pub fn take_open(&mut self) -> Option<u64> {
        self.look_again();
        if self.open == 0 { return None; }
        let left = (std::mem::take(&mut self.open) - now()) / MILLISECOND;
        // If it can't be written down that it is over, then it doesn't count.
        self.save().ok().filter(|_| left > 0).map(|()| left as u64)
    }

    pub fn put(&mut self, folder: &str) -> io::Result<()> {
        self.look_again();
        if !self.folders.iter().any(|known| is_same(known, folder)) { self.folders.push(folder.to_owned()); }
        self.save()
    }

    /// With the last folder, the PIN goes, too.
    pub fn take(&mut self, folder: &str) -> io::Result<()> { self.change(|folders| folders.retain(|known| !is_same(known, folder))) }

    fn change(&mut self, change: impl FnOnce(&mut Vec<String>)) -> io::Result<()> {
        self.look_again();
        change(&mut self.folders);
        if self.folders.is_empty() { (self.lock, self.wrong, self.until, self.open) = Default::default(); }
        self.save()
    }

    /// True if one of them has another path now.
    pub fn moved(&mut self, moves: &[Move]) -> io::Result<bool> {
        if !self.folders.iter().any(|folder| moves.iter().any(|one| followed(folder, one).is_some())) { return Ok(false); }
        self.change(|folders| for one in moves { for folder in folders.iter_mut() { if let Some(now) = followed(folder, one) { *folder = now; } } }).map(|()| true)
    }

    pub fn removed(&mut self, paths: &[String]) -> io::Result<bool> {
        let gone = |folder: &String| paths.iter().any(|path| is_same(folder, path) || is_inside(folder, path));
        if !self.folders.iter().any(gone) { return Ok(false); }
        self.change(|folders| folders.retain(|folder| !gone(folder))).map(|()| true)
    }
}

fn spell(seconds: i64) -> String { if seconds <= 90 { format!("{seconds} seconds") } else { format!("{} minutes", (seconds + 59) / 60) } }

/// What is wrong with a new PIN.
pub fn wrong_pin(pin: &str) -> Option<String> { (pin.len() < SHORTEST).then(|| format!("Use at least {SHORTEST} digits.")) }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::scratch;

    #[test]
    fn only_the_right_pin_opens_it() {
        let work = scratch("vault");
        let mut vault = Vault::open(&work);
        assert!(!vault.has_pin());
        vault.set_pin("2580").unwrap();
        vault.put(r"C:\Photos\Ours").unwrap();
        vault.put(r"c:\photos\ours\").unwrap();
        let kept = std::fs::read_to_string(join(&work, FILE)).unwrap();
        assert!(!kept.contains("2580"), "the PIN itself isn't written down");
        let mut other = Vault::open(&work);
        assert_eq!((other.folders.len(), other.try_pin("2580")), (1, Ok(())));
        for _ in 0..TRIES - 1 { assert_eq!(other.try_pin("0000"), Err("That isn't the PIN.".into())); }
        assert_eq!(vault.try_pin("1111"), Err("That isn't the PIN. Try again in 30 seconds.".into()), "two windows count together");
        assert!(Vault::open(&work).try_pin("2580").is_err_and(|wrong| wrong.starts_with("Too many")), "starting again doesn't help");
        vault.until = now() - 1;
        vault.save().unwrap();
        assert_eq!(vault.try_pin("0000"), Err("That isn't the PIN. Try again in 60 seconds.".into()));
        vault.until = now() + 9000 * SECOND;
        vault.save().unwrap();
        assert_eq!((vault.try_pin("2580"), vault.wrong), (Ok(()), 0), "nor does a wrong clock lock anybody out");
        vault.leave_open(60_000).unwrap();
        assert!(other.take_open().is_some_and(|left| (50_000..=60_000).contains(&left)) && vault.take_open().is_none(), "it stays open for a while, but only once");
        vault.leave_open(0).unwrap();
        assert_eq!(vault.take_open(), None, "and not for longer");
        vault.leave_open(60_000).unwrap();
        vault.set_pin("13579").unwrap();
        assert_eq!(vault.take_open(), None, "nor with another PIN");
        assert!(vault.try_pin("2580").is_err() && vault.try_pin("13579").is_ok());

        assert_eq!(vault.moved(&[(r"C:\Else".into(), r"C:\Other".into())]).unwrap(), false);
        assert!(vault.moved(&[(r"C:\Photos".into(), r"D:\Pictures".into())]).unwrap());
        assert_eq!(Vault::open(&work).folders, [r"D:\Pictures\Ours"]);
        std::fs::write(join(&work, FILE), "{rubbish").unwrap();
        vault.look_again();
        assert_eq!(vault.folders, [r"D:\Pictures\Ours"], "a damaged file doesn't bring anything to light");
        vault.save().unwrap();
        assert!(vault.removed(&[r"D:\Pictures".into()]).unwrap() && vault.folders.is_empty() && !Vault::open(&work).has_pin(), "with the last folder, the PIN goes, too");
        assert_eq!((wrong_pin("123").is_some(), wrong_pin("1234").is_none()), (true, true));
        assert_eq!((spell(30), spell(61 * 60)), ("30 seconds".into(), "61 minutes".into()));
    }
}
