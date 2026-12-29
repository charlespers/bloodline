//! The Chrome extension. What needs a real Chrome is in panel.mjs, which this starts.
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

fn files(dir: &Path, end: &str) -> Vec<PathBuf> {
    let all = fs::read_dir(dir).unwrap().map(|f| f.unwrap().path());
    all.flat_map(|p| if p.is_dir() { files(&p, end) } else { vec![p] }).filter(|p| p.to_string_lossy().ends_with(end)).collect()
}
/// Chrome loads nothing of a page whose module is missing, and says so only in a console nobody sees.
#[test]
fn every_file_the_extension_names_is_there_and_none_takes_html_as_text() {
    let ext = Path::new(env!("CARGO_MANIFEST_DIR")).join("ext");
    let manifest: Value = serde_json::from_str(&fs::read_to_string(ext.join("manifest.json")).unwrap()).unwrap();
    assert!(manifest["key"].is_string(), "the id is fixed");
    assert!(ext.join(manifest["background"]["service_worker"].as_str().unwrap()).exists());
    for file in files(&ext, ".js") {
        let text = fs::read_to_string(&file).unwrap();
        for part in text.split(" from '").chain(text.split("import '")).skip(1).filter(|p| p.starts_with('.')) {
            let name = part.split('\'').next().unwrap();
            assert!(file.parent().unwrap().join(name).exists(), "{} imports {name}", file.display());
        }
        if !file.starts_with(ext.join("page")) {
            for html in ["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "DOMParser"] {
                assert!(!text.contains(html), "{} uses {html}", file.display());
            }
        }
    }
    let page = fs::read_to_string(ext.join("task.html")).unwrap();
    for part in page.split("href=\"").chain(page.split("src=\"")).filter(|p| p.contains(".")).skip(1) {
        let name = part.split('"').next().unwrap();
        assert!(!name.ends_with(".js") || ext.join(name).exists(), "task.html names {name}");
    }
}
#[test]
#[ignore = "opens windows of Chrome for some minutes, and needs node and xdotool: cargo test --test panel -- --ignored"]
fn the_panel_in_a_real_chrome() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/panel.mjs");
    let done =
        Command::new("node").arg(script).env("BLOODLINE", env::var("BLOODLINE").unwrap_or(env!("CARGO_BIN_EXE_bloodline").into())).status();
    assert!(done.expect("node is needed").success());
}
