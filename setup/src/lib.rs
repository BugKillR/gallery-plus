//! The setup of Gallery+. With files to install it installs, moves and updates the app. Without any it is the uninstaller.

mod installation;
mod page;
mod registry;
mod shortcut;
#[cfg(test)]
mod tests;
mod window;

use installation::{Installation, Places, copy_for};
use kit::system::{say, start_com};
use kit::windows::Win32::Foundation::CloseHandle;
use kit::windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use std::path::{Path, PathBuf};
use std::process::exit;

/// A file to install: its name and what is in it.
pub type File = (&'static str, &'static [u8]);

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn run(files: Option<&'static [File]>) {
    let words: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    // "/try <folder>" does everything inside that folder.
    let trial = words.iter().position(|word| word == "/try").and_then(|at| words.get(at + 1)).map(PathBuf::from);
    let quiet = words.iter().any(|word| word.eq_ignore_ascii_case("/quiet"));
    // Windows starts the uninstaller in the app's folder, which couldn't be deleted while a program works in it.
    let _ = std::env::set_current_dir(std::env::temp_dir());
    start_com();
    // The uninstaller belongs to the app in whose folder it is, or was before it had to copy itself.
    let own = if files.is_some() { None } else if let Some(at) = words.iter().position(|word| word == "/from") && words.len() > at + 2 {
        wait_for(&words[at + 2].to_string_lossy());
        Some(PathBuf::from(&words[at + 1]))
    } else {
        let own = std::env::current_exe().ok();
        if own.as_deref().is_some_and(|own| run_copy(own, &words)) { return; }
        own.and_then(|own| own.parent().map(Path::to_owned))
    };
    let Some(places) = trial.as_deref().map(Places::inside).or_else(Places::usual) else { if !quiet { say(None, "Windows doesn't say where this user's folders are.", "Gallery+ Setup"); } exit(1) };
    let installation = Installation::new(places, own.as_deref());
    // For other programs: no window, and 0 means it worked.
    if quiet {
        let done = match files {
            None => installation.remove(false),
            Some(files) => {
                let on_desktop = installation.belongs_on_desktop();
                // As on the page, the app is installed even if Windows protects the desktop.
                installation.install(files, VERSION, &|_| {}).map(|()| if on_desktop { let _ = installation.show_on_desktop(true); })
            }
        };
        exit(done.is_err() as i32);
    }
    // The app starts its own update with "/update <its process>", and closes.
    let page = match words.iter().position(|word| word == "/update").and_then(|at| words.get(at + 1)) {
        Some(app) if files.is_some() => page::Page::update(installation, files, VERSION, app.to_string_lossy().into_owned()),
        _ => page::Page::new(installation, files, VERSION),
    };
    if let Err(error) = window::run(page) {
        say(None, &format!("The setup can't start.\n\n{}", error.message()), "Gallery+ Setup");
        exit(1);
    }
}

/// From another drive, the uninstaller can't step aside. A copy among the temporary files goes on instead.
fn run_copy(own: &Path, words: &[std::ffi::OsString]) -> bool {
    let (Some(copy), Some(folder)) = (copy_for(own, &std::env::temp_dir()), own.parent()) else { return false };
    // If that doesn't work, this one does it, and at worst leaves itself behind.
    std::fs::copy(own, &copy).is_ok() && std::process::Command::new(copy).args(words).arg("/from").arg(folder).arg(std::process::id().to_string()).spawn().is_ok()
}

/// A program can't be deleted or replaced until it has ended.
pub(crate) fn wait_for(id: &str) {
    // SAFETY: the handle is only used while it is open.
    unsafe { if let Ok(id) = id.parse() && let Ok(first) = OpenProcess(PROCESS_SYNCHRONIZE, false, id) { WaitForSingleObject(first, 20_000); let _ = CloseHandle(first); } }
}
