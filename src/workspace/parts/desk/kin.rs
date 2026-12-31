//! Browser identities. Only these ids cross sudo; never a program or a path from the desktop.
pub mod source;
use crate::paths::{self, Result};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::{env, fs};

#[derive(PartialEq)]
pub struct Browser {
    pub id: &'static str,
    pub name: &'static str,
    programs: &'static [&'static str],
    folder: &'static str,
    hosts: Option<&'static str>,
    policy: &'static str,
    storage: &'static str,
    flatpak: &'static str,
    snap: &'static str,
}
pub type App = &'static Browser;
pub const ALL: &[Browser] = &[
    Browser {
        id: "chrome",
        name: "Chrome",
        programs: &["google-chrome-stable", "google-chrome"],
        folder: "google-chrome",
        hosts: None,
        policy: "opt/chrome",
        storage: "Chrome",
        flatpak: "com.google.Chrome",
        snap: "google-chrome",
    },
    Browser {
        id: "chromium",
        name: "Chromium",
        programs: &["chromium", "chromium-browser"],
        folder: "chromium",
        hosts: None,
        policy: "chromium",
        storage: "Chromium",
        flatpak: "org.chromium.Chromium",
        snap: "chromium",
    },
    Browser {
        id: "brave",
        name: "Brave",
        programs: &["brave", "brave-browser", "brave-browser-stable", "brave-bin"],
        folder: "BraveSoftware/Brave-Browser",
        hosts: None,
        policy: "brave",
        storage: "Brave",
        flatpak: "com.brave.Browser",
        snap: "brave",
    },
    Browser {
        id: "edge",
        name: "Edge",
        programs: &["microsoft-edge-stable", "microsoft-edge", "msedge"],
        folder: "microsoft-edge",
        hosts: None,
        policy: "opt/edge",
        storage: "Chromium",
        flatpak: "com.microsoft.Edge",
        snap: "microsoft-edge",
    },
    Browser {
        id: "vivaldi",
        name: "Vivaldi",
        programs: &["vivaldi-stable", "vivaldi"],
        folder: "vivaldi",
        hosts: None,
        policy: "vivaldi",
        storage: "Chrome",
        flatpak: "com.vivaldi.Vivaldi",
        snap: "vivaldi",
    },
    Browser {
        id: "opera",
        name: "Opera",
        programs: &["opera", "opera-stable"],
        folder: "opera",
        hosts: Some("google-chrome"),
        policy: "opt/opera",
        storage: "Chromium",
        flatpak: "com.opera.Opera",
        snap: "opera",
    },
    Browser {
        id: "helium",
        name: "Helium",
        programs: &["helium", "helium-browser", "net.imput.helium"],
        folder: "net.imput.helium",
        hosts: None,
        policy: "chromium",
        storage: "Chromium",
        flatpak: "net.imput.helium",
        snap: "helium",
    },
    Browser {
        id: "ungoogled-chromium",
        name: "Ungoogled Chromium",
        programs: &["ungoogled-chromium", "chromium"],
        folder: "chromium",
        hosts: None,
        policy: "chromium",
        storage: "Chromium",
        flatpak: "com.github.Eloston.UngoogledChromium",
        snap: "ungoogled-chromium",
    },
];

pub fn config() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| paths::home().join(".config"))
}

impl Browser {
    pub fn dir(&self) -> PathBuf {
        config().join(self.folder)
    }
    pub fn host_dir(&self) -> PathBuf {
        config().join(self.hosts.unwrap_or(self.folder))
    }
    pub fn policy(&self, root: &Path) -> PathBuf {
        root.join("etc").join(self.policy).join("policies/managed/bloodline.json")
    }
    pub fn program(&self) -> Option<PathBuf> {
        self.programs
            .iter()
            .filter_map(|name| paths::which(name))
            .find(|path| {
                path.metadata().is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
                    && !path.starts_with("/snap")
                    && !path.to_string_lossy().contains("/flatpak/exports/bin/")
                    && !path.canonicalize().is_ok_and(|p| p.ends_with("bin/snap"))
                    && !(path.ends_with("chromium-browser")
                        && path.metadata().is_ok_and(|m| m.len() < 65536)
                        && fs::read_to_string(path).is_ok_and(|s| s.contains("/snap/bin/")))
            })
            .map(|path| {
                // The official Brave launcher forks instead of execing. Our parent-death signal must
                // reach the actual browser holding requests, not a shell that can leave it running.
                if self.id == "brave"
                    && let Ok(wrapper) = path.canonicalize()
                    && wrapper.ends_with("brave-browser")
                    && wrapper.with_file_name("brave").is_file()
                {
                    return wrapper.with_file_name("brave");
                }
                path
            })
    }
    pub fn required(&self) -> Result<PathBuf> {
        self.program().ok_or_else(|| format!("Install the native {} package. Its browser reads {} Safe Storage.", self.name, self.storage))
    }
    fn matches(&self, name: &str) -> bool {
        self.id.eq_ignore_ascii_case(name) || self.programs.iter().any(|p| p.eq_ignore_ascii_case(name))
    }
}
pub fn window(class: &str) -> bool {
    class == super::own::CLASS || ALL.iter().any(|b| b.matches(class) || class.eq_ignore_ascii_case(b.flatpak))
}
pub fn host(dir: &Path) -> PathBuf {
    dir.join("NativeMessagingHosts/io.bloodline.json")
}
pub fn named(name: &str) -> Result<App> {
    ALL.iter().find(|app| app.matches(name)).ok_or_else(|| format!("Unknown browser. Choose {}.", ids(ALL.iter())))
}
pub fn ids(apps: impl Iterator<Item = App>) -> String {
    apps.map(|app| app.id).collect::<Vec<_>>().join(",")
}
pub fn parse(names: &str) -> Result<Vec<App>> {
    names.split(',').map(named).collect()
}
pub fn saved() -> PathBuf {
    paths::state().join("browsers")
}
pub fn selected() -> Vec<App> {
    fs::read_to_string(saved()).ok().and_then(|s| parse(&s).ok()).unwrap_or_default()
}

const BOXED: &str = "Flatpak and Snap can’t use this setup. Their sandbox can hide the policy or prevent the panel from starting bloodline. Install a native package and use setup --browser NAME.";
pub fn desktop() -> Result<Option<App>> {
    let get = |cmd, args: &[&str]| crate::setup::run(cmd, args).filter(|s| !s.trim().is_empty());
    let Some(answer) = get("omarchy-cmd-default-browser", &[])
        .or_else(|| get("xdg-settings", &["get", "default-web-browser"]))
        .or_else(|| get("xdg-mime", &["query", "default", "x-scheme-handler/https"]))
    else {
        return Ok(None);
    };
    let name = answer.trim().trim_end_matches(".desktop");
    if ALL.iter().any(|b| name == b.flatpak && !b.matches(name) || name.starts_with(&format!("{}_", b.snap))) || name.starts_with("/snap/")
    {
        return Err(BOXED.into());
    }
    named(name.rsplit('/').next().unwrap_or(name))
        .map(Some)
        .map_err(|_| "Your default browser isn't supported. Choose one with bloodline setup --browser NAME.".into())
}
pub fn choose(names: &[String], plan: bool) -> Result<Vec<App>> {
    let mut apps = selected();
    if !names.is_empty() {
        apps = parse(&names.join(","))?;
    }
    if apps.is_empty() {
        let first = desktop()?.or_else(|| ALL.iter().find(|b| b.program().is_some()));
        if first.is_none() && !plan {
            return Err(format!("No native browser found. {BOXED}"));
        }
        apps.push(first.unwrap_or(&ALL[0]));
    }
    for app in &apps {
        if app.program().is_none() {
            if paths::home().join(".var/app").join(app.flatpak).exists() || paths::home().join("snap").join(app.snap).exists() {
                return Err(BOXED.into());
            }
            if !plan {
                app.required()?;
            }
            println!("Preview only. Install the native {} package first.", app.name);
        }
    }
    Ok(apps)
}
pub fn remembered() -> Vec<App> {
    let mut apps = selected();
    if apps.is_empty() {
        apps.push(&ALL[0]);
    }
    apps
}
