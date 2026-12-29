//! Gallery+, a photo explorer for Windows.
#![windows_subsystem = "windows"]

mod access;
mod albums;
mod app;
#[cfg(test)]
mod checks;
mod data;
mod desk;
mod draw;
mod files;
mod film;
mod input;
mod jobs;
mod large;
mod marks;
mod media;
mod meta;
mod pictures;
#[cfg(test)]
mod samples;
mod shell;
mod time;
mod tree;
mod update;
mod web;
mod window;
mod words;

fn main() {
    let words: Vec<String> = std::env::args_os().skip(1).map(|word| word.to_string_lossy().into_owned()).collect();
    let option = |name: &str| words.iter().position(|word| word == name).and_then(|at| words.get(at + 1)).cloned();
    let data = match data::Data::open(option("--data")) {
        Ok(data) => data,
        Err(error) => return kit::system::say(None, &format!("Gallery+ can't use its own folder.\n\n{}", kit::system::why(&error)), "Gallery+"),
    };
    let folder = data.folder.clone();
    std::panic::set_hook(Box::new(move |about| data::log(&folder, &format!("{about}\n{}", std::backtrace::Backtrace::force_capture()))));
    // A folder dropped on the program's icon arrives as the only word.
    let start = option("--folder").or_else(|| words.first().filter(|only| words.len() == 1 && media::is_folder(only)).cloned());
    let folder = data.folder.clone();
    if let Err(error) = window::run(data, start) {
        data::log(&folder, &format!("Starting failed: {} {}", error.code(), error.message()));
        kit::system::say(None, &format!("Gallery+ can't start.\n\n{}", error.message()), "Gallery+");
    }
}
