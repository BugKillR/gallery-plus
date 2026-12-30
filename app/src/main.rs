//! Gallery+, a photo explorer for Windows.
#![windows_subsystem = "windows"]

mod access;
mod albums;
mod alike;
mod app;
#[cfg(test)]
mod checks;
mod covers;
mod data;
mod desk;
mod draw;
mod faces;
mod files;
mod film;
mod hiding;
mod input;
mod jobs;
mod large;
mod marks;
mod media;
mod meta;
mod people;
mod persons;
mod pictures;
#[cfg(test)]
mod samples;
mod shell;
mod time;
mod tree;
mod update;
mod vault;
mod veil;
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
    // A photo that Windows opens with the app, or a folder dropped on its icon, arrives as the only word that belongs to no option.
    let loose: Vec<&String> = words.iter().enumerate().filter(|(at, word)| !word.starts_with("--") && (*at == 0 || !words[at - 1].starts_with("--"))).map(|(_, word)| word).collect();
    let start = option("--folder").or_else(|| loose.first().filter(|only| loose.len() == 1 && media::exists(only)).map(|only| only.to_string()));
    // Photos open in the window that is there already, one after the other.
    if start.as_deref().is_some_and(|photo| app::is_photo(photo) && window::hand_over(&data.folder, photo)) { return; }
    let folder = data.folder.clone();
    if let Err(error) = window::run(data, start) {
        data::log(&folder, &format!("Starting failed: {} {}", error.code(), error.message()));
        kit::system::say(None, &format!("Gallery+ can't start.\n\n{}", error.message()), "Gallery+");
    }
}
