use super::*;

// Only declarations about the new resource. In particular, never forward Set-Cookie.
pub(super) fn headers(p: &Value, status: u16) -> Value {
    let h = &p["response"]["headers"];
    let mut out = json!({"created":status==201,"document":p["type"]=="Document"});
    for (k, v) in h.as_object().into_iter().flatten() {
        let name = k.to_ascii_lowercase();
        if matches!(name.as_str(), "location" | "allow" | "link" | "undo") && v.as_str().is_some_and(|s| s.len() <= 2048) {
            out[name] = v.clone()
        }
    }
    out
}

impl Browser {
    pub fn release_object(&self, s: &str, id: &Value) {
        self.tell(Some(s), "Runtime.releaseObject", json!({"objectId":id}));
    }
    // An Undo button is page code. No read exceptions (even GraphQL), no second
    // request, no workers riding on its yes. Stay fenced until a fresh navigation.
    pub fn reverse(&self, target: &str, act: impl FnOnce() -> bool) -> Result<Held> {
        if self.has_socket(target) || asks::paused() {
            return Err("This page cannot hold a request.".into());
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let context = {
            let mut g = self.gates.lock().unwrap();
            let context = g.targets.values().find(|p| p.target == target).ok_or("The page closed.")?.context.clone();
            if g.active.contains_key(&context)
                || g.undo.contains_key(&context)
                || g.targets.values().any(|p| p.context == context && (g.by_hand(&p.tab) || g.is_stopped(p)))
            {
                return Err("This page is busy or stopped.".into());
            }
            self.fence(&mut g, &context, true);
            g.undo.insert(context.clone(), target.into());
            g.active.insert(context.clone(), Some(tx));
            context
        };
        if !act() {
            // A removed control or lost document cannot authorize an unrelated
            // background request that happened to arrive while checking it.
            let mut g = self.gates.lock().unwrap();
            g.active.remove(&context);
            g.stop(target);
            drop(g);
            if let Ok(h) = rx.try_recv() {
                self.finish(&Held { tab: target.into(), ..h }, None)?;
            }
            return Err("The page changed. Check on the site.".into());
        }
        let held = self.receive(context, target, rx, false, false);
        self.gates.lock().unwrap().stop(target);
        held?.ok_or("No undo request was held.".into())
    }
}
