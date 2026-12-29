#[path = "../kit/resources.rs"]
mod resources;

fn main() { resources::put_into("GalleryPlus", "Gallery+", "src/Gallery.ico", "src/app.manifest"); }
