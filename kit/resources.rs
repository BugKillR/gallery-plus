//! Puts the icon, the version and the manifest into the program. They are written as the file that Windows' own tools would make of them,
//! so nothing but Rust is needed to build the app. The build scripts of the app and its setup share this.

use std::path::Path;

struct Resources(Vec<u8>);

impl Resources {
    fn add(&mut self, kind: u16, name: u16, data: &[u8]) {
        let out = &mut self.0;
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(32u32.to_le_bytes());
        for id in [kind, name] { out.extend(0xFFFFu16.to_le_bytes()); out.extend(id.to_le_bytes()); }
        // No version of the data, the usual flags, and English.
        out.extend(0u32.to_le_bytes());
        out.extend(0x1030u16.to_le_bytes());
        out.extend(0x0409u16.to_le_bytes());
        out.extend([0; 8]);
        out.extend(data);
        while !out.len().is_multiple_of(4) { out.push(0); }
    }
}

fn text(words: &str) -> Vec<u8> { words.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect() }

/// One part of the version: its length, the length and kind of its value, its name, the value, and the parts inside.
fn part(name: &str, value: &[u8], words: bool, inside: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0, 0];
    out.extend(((if words { value.len() / 2 } else { value.len() }) as u16).to_le_bytes());
    out.extend((words as u16).to_le_bytes());
    out.extend(text(name));
    let fill = |out: &mut Vec<u8>| while !out.len().is_multiple_of(4) { out.push(0) };
    fill(&mut out);
    out.extend(value);
    for one in inside { fill(&mut out); out.extend(one); }
    let length = out.len() as u16;
    out[..2].copy_from_slice(&length.to_le_bytes());
    out
}

/// Puts them into the program of this name. About is what Windows calls it, for example in the Task Manager.
pub fn put_into(program: &str, about: &str, icon: &str, manifest: &str) {
    for file in [icon, manifest, "../kit/resources.rs", "build.rs"] { println!("cargo:rerun-if-changed={file}"); }
    let version = std::env::var("CARGO_PKG_VERSION").expect("a version");
    let mut resources = Resources(Vec::new());
    resources.add(0, 0, &[]);

    // Every size of the icon on its own, and a list of them.
    let icon = std::fs::read(icon).expect("the icon");
    let short = |at: usize| u16::from_le_bytes([icon[at], icon[at + 1]]);
    let long = |at: usize| u32::from_le_bytes(icon[at..at + 4].try_into().expect("four bytes")) as usize;
    let mut list = icon[..6].to_vec();
    for i in 0..short(4) {
        let at = 6 + 16 * i as usize;
        let (length, start) = (long(at + 8), long(at + 12));
        resources.add(3, i + 1, &icon[start..start + length]);
        list.extend(&icon[at..at + 12]);
        list.extend((i + 1).to_le_bytes());
    }
    resources.add(14, 1, &list);

    let numbers: Vec<u32> = version.split('.').map(|part| part.parse().unwrap_or(0)).chain([0; 4]).take(4).collect();
    let (high, low) = (numbers[0] << 16 | numbers[1], numbers[2] << 16 | numbers[3]);
    let fixed: Vec<u8> = [0xFEEF04BD, 0x10000, high, low, high, low, 0x3F, 0, 0x40004, 1, 0, 0, 0].iter().flat_map(|part: &u32| part.to_le_bytes()).collect();
    let words = |name: &str, value: &str| part(name, &text(value), true, &[]);
    let strings = part("StringFileInfo", &[], true, &[part("040904B0", &[], true, &[
        words("CompanyName", "Gallery+"), words("FileDescription", about), words("FileVersion", &version), words("InternalName", program),
        words("OriginalFilename", &format!("{program}.exe")), words("ProductName", "Gallery+"), words("ProductVersion", &version),
    ])]);
    let languages = part("VarFileInfo", &[], true, &[part("Translation", &[0x09, 0x04, 0xB0, 0x04], false, &[])]);
    resources.add(16, 1, &part("VS_VERSION_INFO", &fixed, false, &[strings, languages]));
    resources.add(24, 1, &std::fs::read(manifest).expect("the manifest"));

    let out = Path::new(&std::env::var("OUT_DIR").expect("a place for the result")).join(format!("{program}.res"));
    std::fs::write(&out, resources.0).expect("a place that can be written to");
    println!("cargo:rustc-link-arg-bin={program}={}", out.display());
    println!("cargo:rustc-link-arg-bin={program}=/MANIFEST:NO");
}
