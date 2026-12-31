//! The shared package is signed once. Each browser needs its own policy and native host.
use super::*;
use kin::{ALL, App};

impl Place {
    pub fn has_policy(&self, app: App) -> bool {
        self.id().is_some_and(|id| fs::read(app.policy(&self.root)).ok() == Some(policy(self, &id)))
    }
    pub fn primary(&self) -> App {
        self.browsers.first().copied().unwrap_or(&ALL[0])
    }
    pub(super) fn names(&self) -> String {
        kin::ids(self.browsers.iter().copied())
    }
    pub(super) fn policies(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.browsers.iter().map(|b| b.policy(&self.root))
    }
    pub(super) fn panel_plan(&self) -> String {
        let files = self.policies().map(|p| show(&p)).collect::<Vec<_>>().join(", ");
        let shared = if self.policies().any(|p| p == ALL[1].policy(&self.root)) {
            " Chromium, Helium and ungoogled-chromium can share this policy."
        } else {
            ""
        };
        format!("Puts the panel in {} and tells {} to install it with {files}.{shared}", show(&self.share), self.names())
    }
    pub(super) fn link_plan(&self) -> String {
        let files = self.browsers.iter().map(|b| show(&kin::host(&b.host_dir()))).collect::<Vec<_>>().join(", ");
        format!("Lets only this panel talk to bloodline: {files}. Saves the choice in {}.", show(&kin::saved()))
    }
    pub(super) fn links_check(&self) -> Is {
        let Some(id) = self.id() else { return Todo("It needs the panel first.".into()) };
        for b in &self.browsers {
            if fs::read(kin::host(&b.host_dir())).ok() != Some(host(&id)) {
                return Todo(format!("{} can't start bloodline for the panel.", b.name));
            }
        }
        if kin::selected() == self.browsers { Done } else { Todo("Save the browser choice.".into()) }
    }
    pub(super) fn link_all(&self) -> Result<()> {
        for b in &self.browsers {
            own_host(self, &b.host_dir())?;
        }
        paths::private_dir(&paths::state())?;
        paths::write_private(&kin::saved(), self.names().as_bytes())
    }
    pub(super) fn unlink_all(&self) -> Result<()> {
        if let Some(id) = self.id() {
            for b in ALL {
                let path = kin::host(&b.host_dir());
                if fs::read(&path).ok() == Some(host(&id)) {
                    gone(&path)?;
                }
            }
        }
        gone(&kin::saved())
    }
    pub(super) fn remove_policies(&self) -> Result<()> {
        if let Some(id) = self.id() {
            for b in ALL {
                let path = b.policy(&self.root);
                if fs::read(&path).ok() == Some(policy(self, &id)) {
                    gone(&path)?;
                }
            }
        }
        Ok(())
    }
}
