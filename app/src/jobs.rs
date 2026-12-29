//! Copies, moves and renames. Nothing here ever writes over a file, and the files of one shot always keep the same name.

use crate::data::Move;
use crate::media::{exists, is_folder, is_inside, is_same, join, name_of, parent, same_drive, split_name};
use kit::system::why;
use kit::system::wide;
use kit::windows::Win32::Foundation::{ERROR_REQUEST_ABORTED, HANDLE};
use kit::windows::Win32::Storage::FileSystem::*;
use std::ffi::c_void;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

#[derive(Default, Debug)]
pub struct JobResult { pub done: Vec<Move>, pub failed: Vec<(String, String)>, pub shots: usize, pub stopped: bool }

/// Each part of `shots` is the files that belong together, or a single folder.
pub fn transfer(shots: &[Vec<String>], target: &str, moving: bool, progress: &dyn Fn(usize, &str), cancel: &AtomicBool) -> JobResult {
    let mut result = JobResult::default();
    for (i, shot) in shots.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) { result.stopped = true; break; }
        progress(i, name_of(&shot[0]));
        // Moving something to where it already is changes nothing.
        if moving && parent(&shot[0]).is_some_and(|folder| is_same(folder, target)) { continue; }
        let mut all = || -> io::Result<()> {
            for (from, to) in free_names(shot, target) {
                if is_folder(&from) {
                    if is_same(&from, target) || is_inside(target, &from) { return Err(io::Error::other("A folder can't be put into itself.")); }
                    transfer_folder(&from, &to, moving, cancel)?;
                } else if moving { move_file(&from, &to, cancel)?; } else { copy_file(&from, &to, cancel)?; }
                result.done.push((from, to));
            }
            Ok(())
        };
        match all() {
            Ok(()) => result.shots += 1,
            Err(_) if cancel.load(Ordering::Relaxed) => { result.stopped = true; break; }
            Err(error) => result.failed.push((shot[0].clone(), why(&error))),
        }
    }
    result
}

/// Gives all files of a shot the same new name. Returns the moves that made, or what is wrong.
pub fn rename(files: &[String], name: &str) -> Result<Vec<Move>, String> {
    let name = name.trim().trim_end_matches('.').trim_end();
    if name.is_empty() { return Err("Type a name first.".into()); }
    if name.chars().any(|letter| letter.is_control() || "\\/:*?\"<>|".contains(letter)) { return Err("A name can't contain \\ / : * ? \" < > |".into()); }
    let moves: Vec<Move> = files.iter().map(|from| {
        let extension = if is_folder(from) { "" } else { split_name(name_of(from)).1 };
        (from.clone(), join(parent(from).unwrap_or_default(), &if extension.is_empty() { name.to_owned() } else { format!("{name}.{extension}") }))
    }).collect();
    // Only changing capital letters leads to the same file, which is fine.
    if moves.iter().any(|(from, to)| !is_same(from, to) && exists(to)) { return Err("Something with this name is already there.".into()); }
    let mut done: Vec<Move> = Vec::new();
    for (from, to) in moves {
        if from == to { continue; }
        if let Err(error) = move_any(&from, &to) {
            // The files of a shot stay together: either all are renamed or none.
            for (from, to) in done.iter().rev() { let _ = move_any(to, from); }
            return Err(why(&error));
        }
        done.push((from, to));
    }
    Ok(done)
}

/// Puts moved files back where they were. Returns the moves this made.
pub fn undo(moves: &[Move]) -> Vec<Move> {
    moves.iter().rev().filter(|(from, to)| exists(to) && (!exists(from) || is_same(from, to)) && move_any(to, from).is_ok()).map(|(from, to)| (to.clone(), from.clone())).collect()
}

/// Names that are free in the target folder. If one is taken, all files of the shot get the same number.
fn free_names(shot: &[String], target: &str) -> Vec<Move> {
    (1..).map(|number| shot.iter().map(|from| (from.clone(), join(target, &numbered(from, number)))).collect::<Vec<_>>())
        .find(|names| !names.iter().any(|(_, to)| exists(to))).expect("a free number")
}

fn numbered(path: &str, number: usize) -> String {
    let name = name_of(path);
    if number == 1 { return name.to_owned(); }
    match split_name(name) {
        (stem, extension) if !extension.is_empty() && !is_folder(path) => format!("{stem} ({number}).{extension}"),
        _ => format!("{name} ({number})"),
    }
}

unsafe extern "system" fn watch_stop(_: i64, _: i64, _: i64, _: i64, _: u32, _: LPPROGRESS_ROUTINE_CALLBACK_REASON, _: HANDLE, _: HANDLE, cancel: *const c_void) -> COPYPROGRESSROUTINE_PROGRESS {
    // SAFETY: the callers below hand over a flag that outlives their call.
    if unsafe { &*cancel.cast::<AtomicBool>() }.load(Ordering::Relaxed) { PROGRESS_CANCEL } else { PROGRESS_CONTINUE }
}

fn copy_file(from: &str, to: &str, cancel: &AtomicBool) -> io::Result<()> {
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    // A copy that breaks off must not look like a finished photo.
    let partial = join(parent(to).unwrap_or_default(), &format!(".{:x}-{:x}-{:x}.part", std::process::id(), crate::time::now(), NUMBER.fetch_add(1, Ordering::Relaxed)));
    // SAFETY: the texts and the flag outlive the call.
    let copied = unsafe { CopyFileExW(&wide(from), &wide(&partial), Some(watch_stop), Some((&raw const *cancel).cast()), None, COPY_FILE_FAIL_IF_EXISTS) };
    let result = match copied { Ok(()) => move_any(&partial, to), Err(error) => Err(plain(error)) };
    if result.is_err() { let _ = std::fs::remove_file(&partial); }
    result
}

/// Windows' error, as the standard library would tell it.
fn plain(error: kit::windows::core::Error) -> io::Error {
    if error.code() == ERROR_REQUEST_ABORTED.to_hresult() { return io::ErrorKind::Interrupted.into(); }
    io::Error::from_raw_os_error(error.code().0 & 0xFFFF)
}

fn move_file(from: &str, to: &str, cancel: &AtomicBool) -> io::Result<()> {
    // SAFETY: as above. Fails if there is already something with that name.
    unsafe { MoveFileWithProgressW(&wide(from), &wide(to), Some(watch_stop), Some((&raw const *cancel).cast()), MOVEFILE_COPY_ALLOWED) }.map_err(plain)
}

/// Another name on the same drive, for a file or a folder. Fails if there is already something with that name.
fn move_any(from: &str, to: &str) -> io::Result<()> {
    let flags = if is_folder(from) { MOVE_FILE_FLAGS(0) } else { MOVEFILE_COPY_ALLOWED };
    // SAFETY: both texts outlive the call.
    unsafe { MoveFileExW(&wide(from), &wide(to), flags) }.map_err(plain)
}

fn transfer_folder(from: &str, to: &str, moving: bool, cancel: &AtomicBool) -> io::Result<()> {
    if moving { return if same_drive(from, to) { move_any(from, to) } else { Err(io::Error::other("Folders can only be moved on the same drive. Copy it instead.")) }; }
    std::fs::create_dir_all(to)?;
    let mut inner = Vec::new();
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        if cancel.load(Ordering::Relaxed) { return Err(io::ErrorKind::Interrupted.into()); }
        let (name, kind) = (entry.file_name().to_string_lossy().into_owned(), entry.file_type()?);
        if kind.is_file() { copy_file(&join(from, &name), &join(to, &name), cancel)?; } else if kind.is_dir() { inner.push(name); }
    }
    for name in inner { transfer_folder(&join(from, &name), &join(to, &name), false, cancel)?; }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::is_file;
    use crate::samples::{put, scratch};
    use std::fs;

    #[test]
    fn nothing_is_written_over() {
        let work = scratch("jobs");
        let (from, to) = (join(&work, "from"), join(&work, "to"));
        let (jpeg, raf) = (put(&from, "x.jpg", None, crate::time::read("2025-05-05T05:05:05Z")), put(&from, "x.raf", None, None));
        put(&to, "x.raf", Some(&[1, 2, 3]), None);
        let (go, quiet) = (AtomicBool::new(false), |_: usize, _: &str| {});
        let pair = [vec![jpeg.clone(), raf.clone()]];
        let copied = transfer(&pair, &to, false, &quiet, &go);
        assert!(is_file(&join(&to, "x (2).jpg")) && is_file(&join(&to, "x (2).raf")) && copied.shots == 1, "a taken name gives both files of a shot the same number");
        assert_eq!(fs::metadata(join(&to, "x.raf")).unwrap().len(), 3, "nothing is written over");
        assert_eq!(fs::metadata(&jpeg).unwrap().modified().unwrap(), fs::metadata(join(&to, "x (2).jpg")).unwrap().modified().unwrap(), "a copy keeps its date");
        assert!(!fs::read_dir(&to).unwrap().flatten().any(|file| file.file_name().to_string_lossy().ends_with(".part")), "no unfinished files are left");

        let moved = transfer(&pair, &to, true, &quiet, &go);
        assert!(!exists(&jpeg) && is_file(&join(&to, "x (3).jpg")), "moving");
        assert_eq!(undo(&moved.done).len(), 2, "undo brings both files back");
        assert!(is_file(&jpeg) && is_file(&raf) && !exists(&join(&to, "x (3).jpg")), "to where they were");
        assert_eq!(transfer(&pair, &from, true, &quiet, &go).shots, 0, "moving to the same folder does nothing");
        assert_eq!(transfer(&[vec![from.clone()]], &from, false, &quiet, &go).failed.len(), 1, "a folder can't be put into itself");
        let gone = transfer(&[vec![join(&from, "gone.jpg")]], &to, false, &quiet, &go);
        assert_eq!(gone.failed, [(join(&from, "gone.jpg"), "It is no longer there.".to_owned())]);

        put(&from, "in\\er\\deep.jpg", None, None);
        assert_eq!(transfer(&[vec![join(&from, "in")]], &to, false, &quiet, &go).done, [(join(&from, "in"), join(&to, "in"))]);
        assert!(is_file(&join(&to, "in\\er\\deep.jpg")), "folders are copied with all that is in them");

        assert!(rename(&pair[0], "a/b").is_err() && rename(&pair[0], " .. ").is_err(), "a name with a slash is refused");
        put(&from, "taken.raf", None, None);
        assert!(rename(&pair[0], "taken").is_err() && is_file(&jpeg), "a name one of the files can't have is refused for both");
        let done = rename(&pair[0], "X").unwrap();
        assert!(done.len() == 2 && fs::read_dir(&from).unwrap().flatten().any(|file| file.file_name() == "X.jpg"), "only capital letters change");
        assert_eq!(rename(&[join(&from, "X.jpg"), join(&from, "X.raf")], "best").unwrap().len(), 2);
        assert!(is_file(&join(&from, "best.jpg")) && is_file(&join(&from, "best.raf")), "both files get the new name");
        let stopped = transfer(&[vec![join(&from, "best.jpg")]], &to, true, &quiet, &AtomicBool::new(true));
        assert!(stopped.stopped && stopped.done.is_empty(), "stopping");

        let long = join(&work, &["n".repeat(100), "o".repeat(100), "p".repeat(100)].join("\\"));
        put(&long, "far.jpg", None, None);
        assert_eq!(transfer(&[vec![join(&long, "far.jpg")]], &join(&work, "n".repeat(100).as_str()), true, &quiet, &go).shots, 1, "long paths work");
    }
}
