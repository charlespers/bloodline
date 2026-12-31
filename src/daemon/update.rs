//! On Linux the old executable changes link count when the installer replaces it.
//! Watch the file, not all the other programs installed beside it.
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::{env, sync::mpsc};

pub(super) enum Nudge {
    Job,
    Update,
}

pub(super) fn replaced() -> bool {
    env::current_exe().is_ok_and(|me| me.to_string_lossy().ends_with(" (deleted)"))
}

pub(super) fn watch(send: mpsc::Sender<Nudge>) -> Option<RecommendedWatcher> {
    let mut watch = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.is_ok_and(|e| !e.kind.is_access()) && replaced() {
            let _ = send.send(Nudge::Update);
        }
    })
    .ok()?;
    watch.watch(&env::current_exe().ok()?, RecursiveMode::NonRecursive).ok()?;
    Some(watch)
}
