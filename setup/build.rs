#[path = "../kit/resources.rs"]
mod resources;

fn main() {
    let icon = "../app/src/Gallery.ico";
    resources::put_into("Uninstall", "Uninstall Gallery+", icon, "src/setup.manifest");
    // The setup only exists together with the files it puts on a PC.
    if std::env::var_os("CARGO_FEATURE_PACKAGE").is_none() { return; }
    resources::put_into("GalleryPlusSetup", "Gallery+ Setup", icon, "src/setup.manifest");
    let folder = std::env::var("GALLERY_FILES").expect("GALLERY_FILES has to name the folder with the files to install, see build.ps1");
    println!("cargo:rerun-if-env-changed=GALLERY_FILES");
    println!("cargo:rerun-if-changed={folder}");
    println!("cargo:rustc-env=GALLERY_FILES={folder}");
}
