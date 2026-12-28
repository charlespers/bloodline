//! Pages to Markdown through the blood-browser command, one short-lived process each.
use crate::paths::{self, Result, TempDir};
use serde::Deserialize;
use std::process::Command;
use std::time::{Duration, Instant};

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Page {
    pub url: String,
    pub status: u16,
    pub title: String,
    pub content: String,
    #[serde(skip)]
    pub unsettled: bool,
}

fn run(target: &str, selector: Option<&str>, main: bool, more: &[&str], over: impl Fn() -> bool + Sync) -> Result<Page> {
    let mut command = Command::new(paths::blood()?);
    // Its own limit holds: it stops the page's scripts from another process.
    command.args(["markdown", target, "--json", "--no-images", "--timeout", "12000"]).args(more);
    if let Some(s) = selector {
        command.args(["--selector", s]);
    }
    if main {
        command.arg("--main-only");
    }
    let out = paths::output(&mut command, over).map_err(|e| e.to_string())?;
    let said = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        return Err(said.trim().lines().last().unwrap_or("blood-browser failed").chars().take(300).collect());
    }
    let mut page: Page = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    page.unsettled = said.contains("did not settle");
    page.content = page.content.trim().into();
    Ok(page)
}
pub fn fetch(url: &str, selector: Option<&str>, main: bool) -> Result<Page> {
    let start = Instant::now();
    run(url, selector, main, &[], || start.elapsed() > Duration::from_secs(40))
}
/// HTML a page already has. Its scripts don't run again.
pub fn convert(html: &str, url: &str, selector: Option<&str>, main: bool, over: impl Fn() -> bool + Sync) -> Result<String> {
    let dir = TempDir::new()?; // private: the page may be a signed-in one
    let file = dir.0.join("page.html");
    let base = format!("<base href=\"{}\">", url.replace('&', "&amp;").replace('"', "&quot;"));
    let lower = html.to_ascii_lowercase();
    let at = lower.find("<head").and_then(|i| lower[i..].find('>').map(|j| i + j + 1)).unwrap_or(0);
    let parts = if lower.contains("<base ") { html.to_string() } else { [&html[..at], &base, &html[at..]].concat() };
    paths::write_private(&file, parts.as_bytes())?;
    let page = run(
        &format!("file://{}", file.display()),
        selector,
        main,
        &["--no-js", "--block", "image", "--block", "font", "--block", "media"],
        over,
    )?;
    Ok(page.content)
}
