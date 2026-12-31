//! Revert the one-line installation, never the data. The older program may not know a
//! newer database. Leave it intact so reinstalling brings back even the most recent tasks.
use crate::paths::{self, Result};
use crate::{client, setup};
use serde_json::json;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::process::Command;

pub fn rollback() -> Result<bool> {
    let bin = paths::home().join(".local/bin/bloodline");
    if fs::canonicalize(&bin).ok() != Some(setup::me()?) || bin.is_symlink() {
        return Err("Use the package manager that installed bloodline to go back.".into());
    }
    let previous = bin.with_file_name(".bloodline.previous");
    let safe = fs::symlink_metadata(&previous)
        .is_ok_and(|m| m.is_file() && m.uid() == unsafe { libc::getuid() } && m.mode() & 0o122 == 0o100 && m.len() > 0);
    if !safe {
        return Err("There is no previous installation here. Run install.sh to install a release.".into());
    }
    // 0.2 has no --version and replaces an unreadable session with an empty one.
    if super::super::logins::vault::enrolled()
        && !Command::new(&previous).arg("--version").output().is_ok_and(|o| o.status.success() && o.stdout.starts_with(b"bloodline "))
    {
        return Err("The previous program may overwrite protected sessions. Keep this version.".into());
    }
    if let Ok(link) = client::connect(None, false) {
        client::call(link, "bloodline/stop", json!({})).map_err(|_| "Could not stop safely. Finish the work and try rollback again.")?;
    }
    fs::rename(previous, bin).map_err(|e| format!("Could not put the previous program back: {e}"))?;
    println!("Restored the previous program. Your data did not change.");
    println!("If it cannot open the workspace, reinstall the newer version.");
    Ok(true)
}
