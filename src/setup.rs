//! `bloodline setup`: from one command to a panel that works, and back. Every step can say whether it is done, do it, and undo it,
//! so that running it twice changes nothing, `--plan` can show it, and `doctor` can test it.
mod crx;
mod import;

use crate::paths::{self, Result};
use crate::workspace::parts::desk::open::read_policy;
use serde_json::{Value, json};
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, thread, time::Duration};

include!(concat!(env!("OUT_DIR"), "/panel.rs"));

const HOST: &str = "io.bloodline";
const PLUGIN: &str = "bloodline.tasks";
/// The one line in a file of the user's. It can't break the rest of that file, whatever happens to ours.
const LINE: &str = "pcall(require, \"hypr.bloodline\") -- bloodline setup";
/// Free in Omarchy 4.6.3. The first that is also free on this machine is taken.
const KEYS: [&str; 6] = ["B", "Y", "U", "Z", "N", "D"];

/// Where things go. Tests have a root and a home of their own.
pub struct Place {
    pub share: PathBuf,
    key: PathBuf,
    policy: PathBuf,
    config: PathBuf,
    test: bool,
}
impl Place {
    pub fn here() -> Place {
        let test = env::var_os("BLOODLINE_ROOT").map(PathBuf::from);
        let root = test.clone().unwrap_or_else(|| "/".into());
        let config = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| paths::home().join(".config"));
        Place {
            share: root.join("usr/share/bloodline"),
            key: root.join("etc/bloodline/panel.pem"),
            policy: root.join("etc/opt/chrome/policies/managed/bloodline.json"),
            config,
            test: test.is_some(),
        }
    }
    /// The panel's id in Chrome, once it is installed.
    pub fn id(&self) -> Option<String> {
        fs::read_to_string(self.share.join("id")).ok().map(|id| id.trim().into())
    }
    /// The version of the panel that is on the disk.
    pub fn panel(&self) -> Option<String> {
        let manifest: Value = serde_json::from_slice(&fs::read(self.share.join("panel/manifest.json")).ok()?).ok()?;
        manifest["version"].as_str().map(String::from)
    }
    /// Whether the panel that is on the disk has this page.
    pub fn has(&self, page: &str) -> bool {
        self.share.join("panel").join(page).exists()
    }
    /// The folder of his Chrome.
    pub fn chrome(&self) -> PathBuf {
        self.config.join("google-chrome")
    }
    fn links(&self) -> PathBuf {
        self.data().join("applications/omarchy-browser.desktop")
    }
    fn data(&self) -> PathBuf {
        env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| paths::home().join(".local/share"))
    }
    /// The browser in the launcher, and its picture.
    fn launcher(&self) -> [PathBuf; 2] {
        ["applications/bloodline.desktop", "icons/hicolor/128x128/apps/bloodline.png"].map(|f| self.data().join(f))
    }
    fn updates(&self) -> String {
        // Chrome reads it where it will be, also in a test.
        format!("file://{}", self.share.join("updates.xml").display())
    }
    pub fn host(&self) -> PathBuf {
        self.chrome().join(format!("NativeMessagingHosts/{HOST}.json"))
    }
    fn hyprland(&self) -> PathBuf {
        self.config.join("hypr/hyprland.lua")
    }
    fn keys(&self) -> PathBuf {
        self.config.join("hypr/bloodline.lua")
    }
    fn plugin(&self) -> PathBuf {
        self.config.join("omarchy/plugins").join(PLUGIN)
    }
    fn shell(&self) -> PathBuf {
        self.config.join("omarchy/shell.json")
    }
}

#[derive(PartialEq, Debug)]
pub enum Is {
    Done,
    /// And what is missing or wrong.
    Todo(String),
    /// Nothing to do here, and why.
    Not(String),
}
use Is::{Done, Not, Todo};
pub struct Step {
    pub name: &'static str,
    /// What it does, as the user reads it before it happens.
    pub says: fn(&Place) -> String,
    pub check: fn(&Place) -> Is,
    apply: fn(&Place) -> Result<()>,
    remove: fn(&Place) -> Result<()>,
    /// Needs the password.
    pub root: bool,
}
impl Step {
    pub fn repair(&self, p: &Place) -> Result<()> {
        (self.apply)(p)?;
        if let Todo(why) = (self.check)(p) { Err(why) } else { Ok(()) }
    }
}
pub const STEPS: &[Step] = &[
    Step {
        name: "panel",
        says: |p| {
            format!(
                "Puts the panel's files into {}, where only root can change them, and tells Chrome to install it with {}. Chrome can stay open.",
                show(&p.share),
                show(&p.policy)
            )
        },
        check: check_panel,
        apply: |p| as_root(p, "install"),
        remove: |p| as_root(p, "remove"),
        root: true,
    },
    Step {
        name: "link",
        says: |p| format!("Lets the panel, and no other extension, talk to bloodline: {}.", show(&p.host())),
        check: |p| {
            let Some(id) = p.id() else { return Todo("It needs the panel first.".into()) };
            if fs::read(p.host()).is_ok_and(|had| had == host(&id)) {
                Done
            } else {
                Todo("Chrome can't start bloodline for the panel.".into())
            }
        },
        apply: |p| put(&p.host(), &host(&p.id().ok_or("The panel isn't installed.")?)),
        remove: |p| {
            if p.id().is_some_and(|id| fs::read(p.host()).is_ok_and(|bytes| bytes == host(&id))) { gone(&p.host()) } else { Ok(()) }
        },
        root: false,
    },
    Step {
        name: "key",
        says: |p| {
            format!(
                "Shows the panel at the side of the screen with Super+{} and captures an area with Super+Alt+{}: a file of ours, {}, and one line at the end of {}. A copy of yours is kept first.",
                key(p),
                key(p),
                show(&p.keys()),
                show(&p.hyprland())
            )
        },
        check: check_key,
        apply: apply_key,
        remove: remove_key,
        root: false,
    },
    Step {
        name: "bar",
        says: |p| format!("Shows in the bar how many agents work and how many wait for you: {}.", show(&p.plugin())),
        check: check_bar,
        apply: apply_bar,
        remove: remove_bar,
        root: false,
    },
    Step {
        name: "browser",
        says: |p| {
            format!(
                "Puts Bloodline into the launcher, a browser of its own with the panel in it: {}. It starts with a copy of your Chrome's sign-ins, bookmarks, history and passwords.",
                show(&p.launcher()[0])
            )
        },
        check: check_browser,
        apply: apply_browser,
        remove: remove_browser,
        root: false,
    },
    Step {
        name: "links",
        says: |p| {
            format!(
                "Opens links from other apps in a small window beside your others: {}, which goes before Omarchy's own. Ctrl+Enter keeps the page as a tab, Escape closes it.",
                show(&p.links())
            )
        },
        check: check_links,
        apply: apply_links,
        remove: remove_links,
        root: false,
    },
];

/// A path the way people write it.
fn show(path: &Path) -> String {
    match path.strip_prefix(paths::home()) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}
fn fail(path: &Path) -> impl Fn(io::Error) -> String {
    move |e| format!("{}: {e}", path.display())
}
/// Writes it whole or not at all. A link stays a link, and what it points to changes.
fn put(path: &Path, data: &[u8]) -> Result<()> {
    let path = &path.canonicalize().unwrap_or_else(|_| path.into());
    let dir = path.parent().unwrap();
    fs::DirBuilder::new().recursive(true).mode(0o755).create(dir).map_err(fail(dir))?;
    let next = dir.join(format!(".bloodline-{}", paths::random()));
    let mode = path.metadata().map_or(0o644, |m| m.mode() & 0o777);
    let write = || {
        fs::OpenOptions::new().write(true).create_new(true).open(&next)?.write_all(data)?;
        fs::set_permissions(&next, fs::Permissions::from_mode(mode))?; // whatever the umask
        fs::rename(&next, path)
    };
    write().inspect_err(|_| drop(fs::remove_file(&next))).map_err(fail(path))
}
fn gone(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(fail(path)(e)),
        _ => Ok(()),
    }
}
/// Before a file of the user's is changed, once. The first copy is the one from before us.
fn keep_copy(path: &Path) -> Result<()> {
    let dir = paths::state().join("copies");
    paths::private_dir(&dir)?;
    let copy = dir.join(path.file_name().unwrap());
    if copy.exists() || !path.exists() {
        return Ok(());
    }
    fs::copy(path, &copy).map(|_| ()).map_err(fail(path))
}
fn run(program: &str, args: &[&str]) -> Option<String> {
    let path = paths::which(program)?;
    let out = Command::new("timeout").arg("5").arg(path).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

// ---- the panel, which root owns so that no agent can change its code
fn policy(place: &Place, id: &str) -> Vec<u8> {
    // Never "ExtensionSettings": Omarchy sets that one, and Chrome keeps only one of the two.
    (json!({ "ExtensionInstallForcelist": [format!("{id};{}", place.updates())] }).to_string() + "\n").into_bytes()
}
/// The panel's files as they are installed. The key is Chrome's to find out, from the signature.
fn files(place: &Place, version: &str) -> Vec<(String, Vec<u8>)> {
    let one = |(name, data): &(&str, &[u8])| {
        let mut data = data.to_vec();
        if *name == "manifest.json" {
            let mut manifest: Value = serde_json::from_slice(&data).expect("the panel's manifest is JSON");
            manifest.as_object_mut().unwrap().remove("key");
            manifest["version"] = version.into();
            // Chrome 159 keeps Ctrl+E and Ctrl+K for its own search. Alt+B
            // and Alt+K are available on a stock Omarchy profile.
            for (name, key) in [("_execute_action", "Alt+B"), ("find", "Alt+K")] {
                manifest["commands"][name]["suggested_key"]["default"] = key.into();
            }
            // Without it Chrome never looks for a new version.
            manifest["update_url"] = place.updates().into();
            data = manifest.to_string().into_bytes()
        }
        (name.to_string(), data)
    };
    let mut files: Vec<_> = FILES.iter().map(one).collect();
    // The installed panel also handles the desktop shortcut and task pictures.
    for (name, data) in &mut files {
        if name == "task.js" {
            data.extend_from_slice(b"\nimport './desktop.js'\n");
        }
    }
    files.push(("passwords.html".into(), include_bytes!("../setup/passwords.html").to_vec()));
    files.push(("passwords.js".into(), include_bytes!("../setup/passwords.js").to_vec()));
    files.push(("desktop.js".into(), include_bytes!("../setup/desktop.js").to_vec()));
    files
}
fn updates(p: &Place, id: &str, version: &str) -> String {
    format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<gupdate xmlns='http://www.google.com/update2/response' protocol='2.0'><app appid='{id}'><updatecheck codebase='file://{}' version='{version}'/></app></gupdate>\n",
        p.share.join(format!("panel-{version}.crx")).display()
    )
}
fn check_panel(p: &Place) -> Is {
    let (Some(id), Some(version)) = (p.id(), p.panel()) else { return Todo("The panel isn't installed.".into()) };
    let dir = p.share.join("panel");
    if files(p, &version).iter().any(|(name, data)| fs::read(dir.join(name)).ok().as_ref() != Some(data)) {
        return Todo("The panel is from another version of bloodline.".into());
    }
    if !p.share.join(format!("panel-{version}.crx")).exists()
        || fs::read_to_string(p.share.join("updates.xml")).ok() != Some(updates(p, &id, &version))
    {
        return Todo("The panel's package is missing.".into());
    }
    if fs::read(&p.policy).ok() != Some(policy(p, &id)) {
        return Todo("Chrome isn't told to install the panel.".into());
    }
    let open = |path: &Path| path.metadata().is_ok_and(|m| m.uid() != 0 || m.mode() & 0o022 != 0);
    if !p.test && [&p.share, &dir, &p.policy].into_iter().any(|path| open(path)) {
        return Todo("Others than root can change the panel.".into());
    }
    if let Some(other) = other_policy(p) {
        return Todo(format!(
            "{} lists extensions too, and Chrome reads only one of the two lists. Move its entries into {}.",
            show(&other),
            show(&p.policy)
        ));
    }
    Done
}
/// Chrome keeps one file's list and says nothing about the other.
fn other_policy(p: &Place) -> Option<PathBuf> {
    fs::read_dir(p.policy.parent()?).ok()?.flatten().map(|f| f.path()).find(|path| {
        let has = |text: Vec<u8>| serde_json::from_slice::<Value>(&text).is_ok_and(|v| v.get("ExtensionInstallForcelist").is_some());
        *path != p.policy && fs::read(path).is_ok_and(has)
    })
}
/// Chrome takes only a higher version, also when the panel goes back to an older one. So the last number counts what was installed.
fn next_version(p: &Place) -> String {
    let manifest = FILES.iter().find(|(name, _)| *name == "manifest.json").expect("the panel has a manifest").1;
    let own: Value = serde_json::from_slice(manifest).expect("the panel's manifest is JSON");
    let numbers = |text: &str| {
        let mut all: Vec<u32> = text.split('.').map(|n| n.parse().unwrap_or(0)).collect();
        all.resize(4, 0);
        all
    };
    let mut next = numbers(own["version"].as_str().unwrap_or("0"));
    // A previous setup may have stopped between replacing the package and writing the manifest.
    let had = fs::read_dir(&p.share)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| Some(numbers(f.file_name().to_str()?.strip_prefix("panel-")?.strip_suffix(".crx")?)))
        .chain(p.panel().map(|v| numbers(&v)))
        .max()
        .unwrap_or_default();
    if had >= next {
        next = had;
        next[3] += 1
    }
    next.iter().map(u32::to_string).collect::<Vec<_>>().join(".")
}
/// All that runs as root. It takes nothing from the user but the word, and everything it writes is in the program.
pub fn root_part(what: &str) -> Result<()> {
    let p = Place::here();
    if !p.test && unsafe { libc::geteuid() } != 0 {
        return Err("This part is run by \"bloodline setup\", which asks for the password.".into());
    }
    // His may be stricter, and Chrome has to read what is written here.
    unsafe { libc::umask(0o022) };
    if what == "policy" {
        let dir = Path::new("/usr/share/polkit-1/actions");
        let policy = include_bytes!("workspace/parts/logins/io.bloodline.policy");
        return fs::create_dir_all(dir).and_then(|_| fs::write(dir.join("io.bloodline.policy"), policy)).map_err(|e| e.to_string());
    }
    if !["install", "remove"].contains(&what) {
        return Err("This part is run by \"bloodline setup\".".into());
    }
    if what == "remove" {
        // First the policy, so that Chrome takes the panel out and doesn't look for files that are gone.
        gone(&p.policy)?;
        gone(&p.key)?;
        let _ = fs::remove_dir(p.key.parent().unwrap());
        for file in ["updates.xml", "id"] {
            gone(&p.share.join(file))?;
        }
        for entry in fs::read_dir(&p.share).into_iter().flatten().flatten() {
            if entry.file_name().to_str().is_some_and(|f| f.starts_with("panel-") && f.ends_with(".crx")) {
                gone(&entry.path())?;
            }
        }
        let dir = p.share.join("panel");
        if dir.exists() {
            fs::remove_dir_all(&dir).map_err(fail(&dir))?;
        }
        let _ = fs::remove_dir(&p.share);
        return Ok(());
    }
    if let Some(other) = other_policy(&p) {
        return Err(format!("{} lists extensions too. Chrome would ignore one list.", show(&other)));
    }
    if !p.key.exists() {
        // Made here, once for this machine, and read by nobody but root. So there is none to keep secret anywhere else.
        let dir = p.key.parent().unwrap();
        fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(fail(dir))?;
        paths::write_private(&p.key, &crx::new_key()?)?
    }
    let (id, version) = (crx::id(&p.key)?, next_version(&p));
    let files = files(&p, &version);
    let crx = format!("panel-{version}.crx");
    put(&p.share.join(&crx), &crx::pack(&files, &p.key)?)?;
    let dir = p.share.join("panel");
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(fail(&dir))?
    }
    for (name, data) in &files {
        put(&dir.join(name), data)?
    }
    put(&p.share.join("id"), id.as_bytes())?;
    // A new name each time, so that Chrome never finds a package other than the one the list promises.
    put(&p.share.join("updates.xml"), updates(&p, &id, &version).as_bytes())?;
    put(&p.policy, &policy(&p, &id))?;
    for old in fs::read_dir(&p.share).map_err(fail(&p.share))?.flatten() {
        if old.file_name().to_str().is_some_and(|f| f.starts_with("panel-") && f.ends_with(".crx") && f != crx) {
            gone(&old.path())?
        }
    }
    Ok(())
}
fn me() -> Result<PathBuf> {
    let me = env::current_exe().map_err(|e| e.to_string())?;
    // After an update Linux adds this to the name of the file we were started from.
    Ok(me.to_str().and_then(|m| m.strip_suffix(" (deleted)")).map(Into::into).unwrap_or(me))
}
pub fn program() -> String {
    me().map(|m| m.display().to_string()).unwrap_or_default()
}
fn as_root(p: &Place, what: &str) -> Result<()> {
    if p.test || unsafe { libc::geteuid() } == 0 {
        return root_part(what);
    }
    let sudo = paths::which("sudo").ok_or("sudo is needed for the step that root does.")?;
    let done = Command::new(sudo)
        .args(["-p", "Your password, for this one step: ", "--"])
        .arg(me()?)
        .args(["setup", "--root-part", what])
        .status()
        .map_err(|e| e.to_string())?;
    if done.success() { Ok(()) } else { Err("The step that needs your password was not done. Nothing after it was changed.".into()) }
}

// ---- the panel's way to bloodline
fn host(id: &str) -> Vec<u8> {
    // In the profile folder of his Chrome, so that no other Chrome on the machine finds it, such as those agents use.
    let host = json!({ "name": HOST, "description": "bloodline", "path": program(), "type": "stdio", "allowed_origins": [format!("chrome-extension://{id}/")] });
    (serde_json::to_string_pretty(&host).unwrap() + "\n").into_bytes()
}

/// The same for the browser of our own, which has its folders elsewhere.
pub fn own_host(p: &Place, dir: &Path) -> Result<()> {
    let id = p.id().ok_or("The panel isn't set up. Do it with: bloodline setup")?;
    put(&dir.join(format!("NativeMessagingHosts/{HOST}.json")), &host(&id))
}

// ---- the browser of our own
const ICON: &[u8] = include_bytes!("../ext/icons/128.png");
fn launcher_text() -> String {
    ours("#", &include_str!("../desktop/omarchy/browser.desktop").replace("PROGRAM", &program()))
}
fn check_browser(p: &Place) -> Is {
    let [entry, icon] = p.launcher();
    if stands(&entry, &launcher_text()) && fs::read(icon).is_ok_and(|had| had == ICON) {
        Done
    } else {
        Todo("Bloodline isn't in the launcher.".into())
    }
}
fn apply_browser(p: &Place) -> Result<()> {
    let [entry, icon] = p.launcher();
    if !stands(&entry, &launcher_text()) {
        put(&entry, launcher_text().as_bytes())?
    }
    put(&icon, ICON)
}
fn remove_browser(p: &Place) -> Result<()> {
    let [entry, icon] = p.launcher();
    if unedited(&entry, "#") {
        gone(&entry)?;
    }
    if fs::read(&icon).is_ok_and(|had| had == ICON) { gone(&icon) } else { Ok(()) }
}

// ---- files of ours that he may want to change
/// Its first line says whose it is and what it was, so that a change of his is seen and left alone.
fn ours(comment: &str, body: &str) -> String {
    format!("{comment} bloodline {}. Written by \"bloodline setup\". Change it and it is yours: setup leaves it alone.\n{body}", sum(body))
}
fn sum(body: &str) -> String {
    paths::key(body)[..12].into()
}
fn changed_by_him(text: &str) -> bool {
    let first = text.lines().next().unwrap_or_default();
    let body = text.split_once('\n').map_or("", |(_, b)| b);
    !first.split([' ', '.']).any(|word| word == sum(body))
}
/// Done when it is there as we write it, or as he changed it.
fn stands(path: &Path, text: &str) -> bool {
    fs::read_to_string(path).is_ok_and(|had| had == text || changed_by_him(&had))
}

// ---- the key
/// The one we have, or the first that nothing else uses.
fn key(p: &Place) -> String {
    let had = fs::read_to_string(p.keys()).ok();
    if let Some(key) = had.as_deref().and_then(|t| t.split("o.bind(\"SUPER + ").nth(1)).and_then(|t| t.split('"').next()) {
        return key.into();
    }
    let binds: Vec<Value> = run("hyprctl", &["-j", "binds"]).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    const SUPER: i64 = 64;
    let taken = |key: &str| {
        binds
            .iter()
            .any(|b| (b["modmask"] == SUPER || b["modmask"] == SUPER + 8) && b["key"].as_str().is_some_and(|k| k.eq_ignore_ascii_case(key)))
    };
    KEYS.iter().find(|key| !taken(key)).unwrap_or(&KEYS[0]).to_string()
}
fn keys_text(p: &Place, id: &str) -> String {
    ours("--", &include_str!("../setup/bloodline.lua").replace("ID", id).replace("KEY", &key(p)).replace("PROGRAM", &program()))
}
fn check_key(p: &Place) -> Is {
    let Ok(main) = fs::read_to_string(p.hyprland()) else { return Not("There is no Hyprland configuration in Lua here.".into()) };
    let Some(id) = p.id() else { return Todo("It needs the panel first.".into()) };
    if !stands(&p.keys(), &keys_text(p, &id)) {
        return Todo("The key and the window's rules are missing.".into());
    }
    if !main.lines().any(|l| l.trim() == LINE) {
        return Todo(format!("{} doesn't load them.", show(&p.hyprland())));
    }
    Done
}
fn apply_key(p: &Place) -> Result<()> {
    let id = p.id().ok_or("The panel isn't installed.")?;
    let text = keys_text(p, &id);
    if !stands(&p.keys(), &text) {
        put(&p.keys(), text.as_bytes())?
    }
    let path = p.hyprland();
    let main = fs::read_to_string(&path).map_err(fail(&path))?;
    if !main.lines().any(|l| l.trim() == LINE) {
        keep_copy(&path)?;
        put(&path, with_line(&main).as_bytes())?
    }
    // It loads a changed main file by itself, but not a changed file of ours.
    run("hyprctl", &["reload"]);
    Ok(())
}
fn with_line(text: &str) -> String {
    if text.is_empty() || text.ends_with('\n') { format!("{text}{LINE}\n") } else { format!("{text}\n{LINE}") }
}
fn without_line(text: &str) -> String {
    match text.strip_suffix(&format!("\n{LINE}")) {
        Some(before) => before.into(),
        None => text.split_inclusive('\n').filter(|l| l.trim() != LINE).collect(),
    }
}
fn remove_key(p: &Place) -> Result<()> {
    let path = p.hyprland();
    if let Ok(main) = fs::read_to_string(&path)
        && main != without_line(&main)
    {
        put(&path, without_line(&main).as_bytes())?
    }
    if unedited(&p.keys(), "--") {
        gone(&p.keys())?;
    }
    run("hyprctl", &["reload"]);
    Ok(())
}

// ---- the bar
const BAR: &[(&str, &str)] = &[
    ("manifest.json", include_str!("../desktop/omarchy/bloodline.tasks/manifest.json")),
    ("Service.qml", include_str!("../setup/Service.qml")),
    ("BarWidget.qml", include_str!("../desktop/omarchy/bloodline.tasks/BarWidget.qml")),
];
fn bar_text(name: &str, body: &str) -> String {
    let body = body.replace("PROGRAM", &program());
    if name.ends_with(".qml") { ours("//", &body) } else { body }
}
/// Whether his bar has it. He may have moved it, and it stays where he put it.
fn in_bar(p: &Place) -> bool {
    let shell: Value = fs::read(p.shell()).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
    let sections = shell["bar"]["layout"].as_object().map(|s| s.values().cloned().collect::<Vec<_>>()).unwrap_or_default();
    sections.iter().flat_map(|s| s.as_array().cloned().unwrap_or_default()).any(|w| w["id"] == PLUGIN || w == PLUGIN)
}
fn check_bar(p: &Place) -> Is {
    if !p.config.join("omarchy").is_dir() {
        return Not("This isn't Omarchy.".into());
    }
    let there = |(name, body): &(&str, &str)| {
        let (path, text) = (p.plugin().join(name), bar_text(name, body));
        if name.ends_with(".qml") { stands(&path, &text) } else { fs::read_to_string(path).is_ok_and(|had| had == text) }
    };
    if !BAR.iter().all(there) {
        return Todo("The bar's plugin is missing or old.".into());
    }
    if in_bar(p) { Done } else { Todo("The plugin isn't in the bar.".into()) }
}
fn apply_bar(p: &Place) -> Result<()> {
    for (name, body) in BAR {
        let (path, text) = (p.plugin().join(name), bar_text(name, body));
        if !name.ends_with(".qml") || !stands(&path, &text) {
            put(&path, text.as_bytes())?
        }
    }
    run("omarchy-shell", &["shell", "rescanPlugins"]);
    if in_bar(p) {
        return Ok(());
    }
    keep_copy(&p.shell())?;
    // The shell writes its own file. It may need a moment to find the plugin.
    let start = std::time::Instant::now();
    let mut enabled = false;
    while start.elapsed() < Duration::from_secs(2) {
        enabled = enabled || run("omarchy-plugin-enable", &[PLUGIN]).is_some();
        if in_bar(p) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(format!("Omarchy didn't take the plugin into the bar. Try: omarchy plugin enable {PLUGIN}"))
}
fn remove_bar(p: &Place) -> Result<()> {
    if in_bar(p) && run("omarchy-plugin-disable", &[PLUGIN]).is_none() {
        return Err(format!("Omarchy didn't take the plugin out of the bar. Try: omarchy plugin disable {PLUGIN}"));
    }
    // 4.6.3 materializes a missing tray even when the last plugin is removed.
    // Restore the original bytes only if that's the sole difference.
    let shell = p.shell();
    if let Ok(bytes) = fs::read(paths::state().join("copies/shell.json"))
        && let Ok(mut before) = serde_json::from_slice::<Value>(&bytes)
        && before.pointer("/bar/layout").is_some_and(Value::is_object)
        && before.pointer("/bar/layout/tray").is_none()
    {
        before["bar"]["layout"]["tray"] = json!([]);
        if fs::read(&shell).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) == Some(before) {
            put(&shell, &bytes)?;
        }
    }
    if p.plugin().is_dir() && !p.plugin().is_symlink() {
        for (name, body) in BAR {
            let path = p.plugin().join(name);
            if unedited(&path, "//") || fs::read_to_string(&path).is_ok_and(|s| s == *body) {
                gone(&path)?;
            }
        }
        let _ = fs::remove_dir(p.plugin());
        run("omarchy-shell", &["shell", "rescanPlugins"]);
    }
    Ok(())
}

// ---- links from other apps
fn links_text() -> String {
    ours("#", &include_str!("../desktop/omarchy/links.desktop").replace("PROGRAM", &program()))
}
fn unedited(path: &Path, comment: &str) -> bool {
    !path.is_symlink() && fs::read_to_string(path).is_ok_and(|t| t.starts_with(&format!("{comment} bloodline ")) && !changed_by_him(&t))
}
// Omarchy copies this launcher to the user's data directory at first login.
fn stock(p: &Place) -> bool {
    let dir = env::var_os("OMARCHY_PATH").map(PathBuf::from).unwrap_or_else(|| "/usr/share/omarchy".into());
    !p.links().is_symlink()
        && fs::read(dir.join("applications/omarchy-browser.desktop")).is_ok_and(|original| fs::read(p.links()).ok() == Some(original))
}
fn apply_links(p: &Place) -> Result<()> {
    let path = p.links();
    if stock(p) {
        keep_copy(&path)?;
    } else if path.exists() && !unedited(&path, "#") {
        return Ok(());
    }
    put(&path, links_text().as_bytes())
}
fn remove_links(p: &Place) -> Result<()> {
    let path = p.links();
    if !unedited(&path, "#") {
        return Ok(());
    }
    let copy = paths::state().join("copies/omarchy-browser.desktop");
    if copy.exists() {
        put(&path, &fs::read(&copy).map_err(fail(&copy))?)?;
        gone(&copy)
    } else {
        gone(&path)
    }
}
fn check_links(p: &Place) -> Is {
    if paths::which("omarchy-launch-browser").is_none() {
        return Not("This isn't Omarchy.".into());
    }
    if run("omarchy-cmd-default-browser", &[]).is_none_or(|b| !b.starts_with("google-chrome")) {
        return Not("Chrome isn't your browser, so links stay as they are.".into());
    }
    if !FILES.iter().any(|(name, _)| *name == "little.html") {
        return Not("The panel can't do it yet.".into());
    }
    if stock(p) {
        return Todo("Links open as before.".into());
    }
    if p.links().exists() && !unedited(&p.links(), "#") {
        return Not(format!("{} is yours, and stays.", show(&p.links())));
    }
    if stands(&p.links(), &links_text()) { Done } else { Todo("Links open as before.".into()) }
}

// ---- the command
pub fn command(args: &[String]) -> Result<bool> {
    let (mut plan, mut remove, mut yes) = (false, false, false);
    let mut export = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--import" => export = Some(args.next().ok_or("Give the export folder after --import.")?),
            "--plan" => plan = true,
            "--remove" => remove = true,
            "--yes" => yes = true,
            // So that a yes can ask for his password or fingerprint as well: see logins/check.rs.
            "--system-check" => return as_root(&Place::here(), "policy").map(|_| true),
            "--root-part" => return root_part(args.next().map_or("", |s| s)).map(|_| true),
            _ => return Err("Usage: bloodline setup [--plan | --remove] [--yes]".into()),
        }
    }
    if cfg!(not(target_os = "linux")) {
        return Err("The panel is for Linux.".into());
    }
    let p = Place::here();
    if !p.test && unsafe { libc::geteuid() } == 0 {
        return Err("Run it as yourself, without sudo. It asks for your password when it needs it.".into());
    }
    if let Some(dir) = export {
        if remove {
            return Err("Use --import without --remove.".into());
        }
        return import::run(Path::new(dir), yes && !plan);
    }
    if remove { take_back(&p) } else { put_in(&p, plan, yes) }
}
fn put_in(p: &Place, plan: bool, yes: bool) -> Result<bool> {
    let mut todo = Vec::new();
    for step in STEPS {
        let (mark, text) = match (step.check)(p) {
            Done => ("done   ", (step.says)(p)),
            Not(why) => ("skipped", why),
            Todo(_) => {
                todo.push(step);
                ("to do  ", (step.says)(p) + if step.root { " Needs your password." } else { "" })
            }
        };
        println!("{mark} {:<6} {text}", step.name);
    }
    let beside = crate::doctor::beside();
    let name = || {
        if !beside.is_empty() {
            println!("\nNot part of this, and one press each under Set up in the panel:");
        }
        for (name, says, command) in &beside {
            println!("        {name:<8} {says} Or here: {command}");
        }
    };
    if plan {
        name();
        println!("\nNothing was changed. Do it with: bloodline setup");
        return Ok(true);
    }
    if todo.is_empty() {
        println!("\nEverything is in place.");
        name();
        opening(p);
        return Ok(true);
    }
    println!();
    let mut fine = true;
    for step in todo {
        match step.repair(p) {
            Ok(()) => println!("Did {}.", step.name),
            // The others need the panel, and don't need each other.
            Err(e) if step.root => return Err(format!("{}: {e}", step.name)),
            Err(e) => {
                fine = false;
                println!("Could not do {}: {}", step.name, crate::workspace::parts::desk::explain(e))
            }
        }
    }
    name();
    // Only now, so that the panel finds its way to bloodline at the first try.
    read_policy(p);
    // A daemon from before may not know this. The next one reads it when it starts.
    let _ = crate::workspace::bridge::once("desk.look", json!({}));
    test_question(p, yes || unsafe { libc::isatty(0) } == 0).map(|_| fine)
}
fn take_back(p: &Place) -> Result<bool> {
    // The last first: the panel's id is needed until the end.
    for step in STEPS.iter().rev() {
        let there = match step.name {
            "links" => unedited(&p.links(), "#"),
            "panel" => p.share.exists() || p.policy.exists() || p.key.exists(),
            _ => !matches!((step.check)(p), Not(_)),
        };
        if there {
            (step.remove)(p).map_err(|e| format!("{}: {e}", step.name))?;
            println!("Took back {}.", step.name)
        }
    }
    read_policy(p);
    println!("Chrome removes the panel by itself. Your tasks are still in {}.", show(&paths::state()));
    Ok(true)
}
// A line in a Lua file does not mean Hyprland took the binding.
fn opening(p: &Place) {
    let binds: Vec<Value> = run("hyprctl", &["-j", "binds"]).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    if let Some(key) = binds.iter().find(|b| b["description"] == "Bloodline" && b["modmask"] == 64).and_then(|b| b["key"].as_str()) {
        println!("Press Super+{key} to show the panel at the side, and again to put it away.");
    } else if p.hyprland().exists() {
        println!("Hyprland did not confirm the key. Run bloodline doctor.");
    }
    println!("In Chrome, try Alt+B for the panel and Alt+K for Find. Chrome normally uses Ctrl+E and Ctrl+K for search.");
    println!("If a key is taken, run bloodline open. The first line shows your keys. Choose Change keys to set them.");
}

/// Proves the whole way, from the daemon through Chrome and his eyes back to the daemon.
fn test_question(p: &Place, yes: bool) -> Result<()> {
    opening(p);
    if yes {
        return Ok(());
    }
    println!("Answer the question in the panel. Enter here ends the test.");
    match crate::doctor::test_question()? {
        Some(true) => println!("Your answer came back."),
        Some(false) => println!("You didn't see it as it should be. See what is wrong with: bloodline doctor"),
        None => println!("No answer came. See what is wrong with: bloodline doctor"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn taking_the_line_out_gives_the_file_back_as_it_was() {
        for text in ["", "a\n", "a\nb", "a\r\nb\r\n", "\n\n"] {
            assert_eq!(without_line(&with_line(text)), text);
        }
    }
    #[test]
    fn a_file_he_changed_is_seen() {
        let text = ours("--", "a\nb\n");
        assert!(!changed_by_him(&text));
        assert!(changed_by_him(&text.replace("b\n", "c\n")));
        assert!(changed_by_him("his own\n"));
    }
}
