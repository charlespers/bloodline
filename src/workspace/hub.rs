//! Tells front ends what changed.
use serde_json::{Value, json};
use std::io::Write;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;

/// One that is this far behind is cut off. It connects again and asks for what is there now, which is less than what it missed.
const BEHIND: usize = 2000;

/// The way back to one front end. Sending never waits.
pub struct Line {
    queue: SyncSender<Arc<String>>,
    pub(super) link: Arc<UnixStream>,
}
impl Line {
    pub fn new(link: UnixStream) -> Arc<Line> {
        let (queue, lines) = sync_channel::<Arc<String>>(BEHIND);
        let own = Arc::new(link);
        let link = own.clone();
        thread::spawn(move || {
            for line in lines {
                if link.as_ref().write_all(line.as_bytes()).is_err() {
                    break;
                }
            }
            let _ = link.shutdown(Shutdown::Both);
        });
        Arc::new(Line { queue, link: own })
    }
    pub fn send(&self, message: Value) {
        self.put(Arc::new(message.to_string() + "\n"))
    }
    /// Ends it from here. A front end connects again.
    pub fn cut(&self) {
        let _ = self.link.shutdown(Shutdown::Both);
    }
    fn put(&self, line: Arc<String>) {
        if let Err(TrySendError::Full(_)) = self.queue.try_send(line) {
            let _ = self.link.shutdown(Shutdown::Both);
        }
    }
}

#[derive(Default)]
pub struct Hub(Mutex<Vec<(Arc<Line>, Vec<String>)>>);
impl Hub {
    pub fn watch(&self, line: &Arc<Line>, scopes: Vec<String>) {
        let mut all = self.0.lock().unwrap();
        all.retain(|(l, _)| !Arc::ptr_eq(l, line));
        all.push((line.clone(), scopes));
    }
    pub fn forget(&self, line: &Arc<Line>) {
        self.0.lock().unwrap().retain(|(l, _)| !Arc::ptr_eq(l, line))
    }
    /// Whether someone asked for exactly this.
    pub fn watched(&self, scope: &str) -> bool {
        self.watching(scope) > 0
    }
    /// How many did.
    pub fn watching(&self, scope: &str) -> usize {
        self.0.lock().unwrap().iter().filter(|(_, scopes)| scopes.iter().any(|s| s == scope)).count()
    }
    fn wants(scopes: &[String], scope: &str) -> bool {
        scopes.iter().any(|s| s == scope || s.strip_suffix('*').is_some_and(|start| scope.starts_with(start)))
    }
    pub fn listening(&self, scope: &str) -> bool {
        self.0.lock().unwrap().iter().any(|(_, scopes)| Self::wants(scopes, scope))
    }
    /// "*" sees every scope, "task:*" every task's.
    fn tell(&self, scope: &str, message: impl FnOnce() -> Value) {
        // One copy across all queues, none for a scope no one is watching.
        let line = LazyLock::new(|| Arc::new(message().to_string() + "\n"));
        for (to, _) in self.0.lock().unwrap().iter().filter(|(_, scopes)| Self::wants(scopes, scope)) {
            to.put(line.clone())
        }
    }
    /// A change that is in the store.
    pub fn changed(&self, seq: i64, scope: &str, kind: &str, id: &str, now: &Value) {
        self.tell(scope, || json!({ "seq": seq, "scope": scope, "kind": kind, "id": id, "now": now }))
    }
    /// Something passing that isn't kept, such as text as a model writes it. Whoever comes late gets it from the store instead, so
    /// what is sent here must end up there. Send at most about 30 a second for one scope.
    pub fn live(&self, scope: &str, what: Value) {
        self.tell(scope, || json!({ "live": what, "scope": scope }))
    }
}
