//! Lend the actual thread, under the same exclusion as a handover. Never
//! put a second DevTools client on a process that hosts other threads.
use super::*;
use crate::{browser::cdp::Bridge, session};

struct Loan(Arc<Daemon>, String, Engines);
impl Drop for Loan {
    fn drop(&mut self) {
        self.2.stop();
        self.0.hands.lock().unwrap().remove(&self.1);
    }
}

impl Daemon {
    pub fn cdp(self: &Arc<Self>, key: String, login: Option<String>) -> Result<String> {
        if !self.hands.lock().unwrap().insert(key.clone()) {
            return Err("This thread is already in use.".into());
        }
        let loan = Loan(self.clone(), key.clone(), Engines::default());
        let t = self.thread(&key);
        let mut s = t.session.lock().unwrap();
        if crate::workspace::parts::asks::paused() {
            return Err("Agents are paused.".into());
        }
        if self.jobs_of(&key).iter().any(|j| j.runs()) || self.leaving() {
            return Err("Wait for this thread to finish.".into());
        }
        s.ready()?;
        if s.sealed || s.temporary || s.approved.is_some() {
            return Err("Choose a browser thread, not a task.".into());
        }
        let current = s.saved.login.as_ref().map(|l| l.name.clone());
        let turn = login.as_ref().or(current.as_ref()).map(|n| session::reserve(n)).transpose()?;
        t.park(&mut s)?;
        // A public read must not become a writer simply by moving to Chrome.
        s.saved.read_only |= s.engine() == crate::browser::light::NAME;
        s.saved.engine = "chrome".into();
        if let Some(name) = login
            && Some(&name) != current.as_ref()
        {
            s.use_login(&name)?;
            s.save()?;
        }
        if s.saved.login.as_ref().is_some_and(|l| l.out) {
            return Err("Refresh this sign-in first.".into());
        }
        let mut launch = || -> Result<_> {
            let (browser, context, _) = s.open(&loan.2)?;
            s.hide_cookies();
            let (address, endpoint) = Bridge::listen(&browser, &context, &s, &self.workspace)?;
            let mut tabs = s.saved.tabs.clone();
            tabs.entry("main".into()).or_default();
            for (name, url) in tabs {
                let (tab, _) = s.tab(&name, &loan.2)?;
                if !url.is_empty() {
                    browser.call(Some(&tab.session), "Page.navigate", json!({"url":url}), session::SOON)?;
                }
            }
            Ok((browser, address, endpoint))
        };
        let (browser, address, endpoint) = launch().inspect_err(|_| s.close())?;
        drop(s);
        let hold = self.workspace.hold("cdp");
        thread::spawn(move || {
            Bridge::serve(&browser, endpoint, || *t.used.lock().unwrap() = Instant::now());
            let mut s = t.session.lock().unwrap();
            if s.browser().is_some_and(|b| Arc::ptr_eq(&browser, &b)) {
                if let Err(e) = s.save() {
                    eprintln!("Could not save CDP session: {e}");
                }
                s.close();
            }
            drop((turn, loan, hold));
        });
        Ok(address)
    }
    pub(super) fn stop_cdp(&self) {
        for (_, t) in self.idle_for(0.) {
            let mut s = t.session.lock().unwrap();
            if s.lent() {
                s.close();
            }
        }
    }
}
