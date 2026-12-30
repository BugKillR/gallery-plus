//! Puts Gallery+ on the PC. The app is inside this one file.
#![windows_subsystem = "windows"]

use setup::File;

const FILES: &[File] = &[
    ("GalleryPlus.exe", include_bytes!(concat!(env!("GALLERY_FILES"), "/GalleryPlus.exe"))),
    ("Uninstall.exe", include_bytes!(concat!(env!("GALLERY_FILES"), "/Uninstall.exe"))),
    ("face_detection_yunet_2023mar.onnx", include_bytes!(concat!(env!("GALLERY_FILES"), "/face_detection_yunet_2023mar.onnx"))),
    ("face_recognition_sface_2021dec.onnx", include_bytes!(concat!(env!("GALLERY_FILES"), "/face_recognition_sface_2021dec.onnx"))),
    ("LICENSE.txt", include_bytes!(concat!(env!("GALLERY_FILES"), "/LICENSE.txt"))),
    ("THIRD-PARTY.txt", include_bytes!(concat!(env!("GALLERY_FILES"), "/THIRD-PARTY.txt"))),
];

fn main() { setup::run(Some(FILES)); }
