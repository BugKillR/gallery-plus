//! Puts Gallery+ on the PC. The app is inside this one file.
#![windows_subsystem = "windows"]

use setup::File;

const FILES: &[File] = &[
    ("GalleryPlus.exe", include_bytes!(concat!(env!("GALLERY_FILES"), "/GalleryPlus.exe"))),
    ("Uninstall.exe", include_bytes!(concat!(env!("GALLERY_FILES"), "/Uninstall.exe"))),
    ("LICENSE.txt", include_bytes!(concat!(env!("GALLERY_FILES"), "/LICENSE.txt"))),
    ("THIRD-PARTY.txt", include_bytes!(concat!(env!("GALLERY_FILES"), "/THIRD-PARTY.txt"))),
];

fn main() { setup::run(Some(FILES)); }
