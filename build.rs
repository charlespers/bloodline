//! Puts the panel's files into the program, so that one file is all there is to install.
use std::path::Path;
use std::{env, fs};

fn files(dir: &Path, under: &str, out: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().into_string().expect("file names in the panel are plain");
        if name.starts_with(['.', '_']) || name.ends_with(".md") || name == "make.mjs" {
            continue;
        }
        let (path, name) = (entry.path(), format!("{under}{name}"));
        if path.is_dir() { files(&path, &format!("{name}/"), out) } else { out.push((name, path.display().to_string())) }
    }
}
fn main() {
    let here = env::var("CARGO_MANIFEST_DIR").unwrap();
    let mut all = Vec::new();
    files(&Path::new(&here).join("ext"), "", &mut all);
    all.sort();
    let list: String = all.iter().map(|(name, path)| format!("({name:?}, include_bytes!({path:?})),")).collect();
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("panel.rs"), format!("pub const FILES: &[(&str, &[u8])] = &[{list}];"))
        .unwrap();
    println!("cargo:rerun-if-changed=ext");
}
