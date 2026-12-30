use super::*;
use crate::workspace::parts::logins::{bring, vault};

pub(super) enum Account {
    Saved(String, String),
    Once(crate::session::Guest),
}

impl Scope {
    // A login page may prompt a question, never select an account. No
    // account names or labels go through the model.
    pub(super) fn sign_in(&self, ws: &Arc<Workspace>, key: &str, url: &url::Url, requested: Option<&str>, exact: bool) -> Result<Account> {
        crate::login::sign_in_address(url.as_str()).map_err(|e| Fault::new("refused", e))?;
        let site = url.origin().ascii_serialization();
        if vault::enrolled() && !vault::unlocked() {
            let mut q = crate::ask::card(
                asks::Kind::SignIn,
                "Sign-ins are locked.",
                "Unlock them on this computer. You still choose whether this task may use an account.",
                "Unlock sign-ins",
            );
            q.facts.push(("Site".into(), site.clone()));
            let id = self.open(ws, key, q)?;
            let said = self.wait_until(ws, key, &id, &vault::unlocked);
            if said.as_ref().is_some_and(|a| a.choice != "yes") || self.over() {
                return Err(self.refused("Sign-in declined."));
            }
            if !vault::unlocked() {
                if said.is_none() {
                    return Err(self.refused("Sign-in declined."));
                }
                if let Err(e) = ws.call(Caller::Front, "login.unlock", json!({})) {
                    return Err(self.refused(&e.message));
                }
            }
        }
        let mut choices = vec![];
        if let Some(name) = requested {
            choices.push((name.to_owned(), lost::review(name, &site)?));
        } else {
            for item in ws.call(Caller::Front, "login.list", json!({}))?.as_array().into_iter().flatten() {
                if let Some(name) = item["name"].as_str()
                    && (item["site"] == site || crate::login::load(name).is_ok_and(|l| l.serves(&site)))
                {
                    choices.push((name.into(), lost::review(name, &site)?));
                }
            }
        }
        let fresh = choices.is_empty();
        if fresh && !exact {
            return Err(Fault::new("refused", "Name or attach the page to open a sign-in window."));
        }
        let once = fresh && !vault::enrolled() && !vault::local(url.as_str());
        let chrome = fresh && bring::has(ws, url.as_str());
        let mut q = crate::ask::card(
            asks::Kind::SignIn,
            match (chrome, fresh) {
                (true, _) => "Use your account from Chrome for this task?",
                (_, true) => "Sign in for this task?",
                _ => "Use this sign-in for the task?",
            },
            if chrome {
                "You are signed in there in your Chrome. Agents get a copy of that sign-in, and no window opens."
            } else if once {
                "Only for this task, until this read and its steps end. To keep sign-ins, run bloodline ws login.protect first."
            } else if fresh {
                "A separate window opens without extensions. Save only if agents may use the account."
            } else {
                "The task will be able to read this account."
            },
            "Open sign-in window",
        );
        q.facts = vec![("Site".into(), site.clone()), ("Page".into(), url.to_string())];
        for (i, (name, (_, label))) in choices.iter().enumerate() {
            q.facts.push(("Sign-in".into(), name.clone()));
            if let Some(label) = label {
                q.facts.push(("Account".into(), label.clone()))
            }
            let label = format!("Use {name}");
            if i == 0 { q.choices[0].label = label } else { q.choices.insert(i, Choice { key: i.to_string(), label, danger: true }) }
        }
        if chrome {
            q.choices[0].label = "Use it".into();
            q.choices.insert(1, Choice { key: "1".into(), label: "Open sign-in window".into(), danger: true });
        }
        q.choices[0].danger = true;
        let id = self.open(ws, key, q)?;
        let answer = self.wait(ws, key, &id).ok_or("Sign-in cancelled.")?;
        let i = match answer.choice.as_str() {
            "yes" => 0,
            "no" => return Err(self.refused("Sign-in declined.")),
            choice => choice.parse::<usize>().map_err(|_| "Check the sign-in.")?,
        };
        if asks::blocked(url.as_str()) || self.over() {
            return Err("Stopped".into());
        }
        if !fresh {
            let (name, (generation, _)) = choices.swap_remove(i);
            if lost::review(&name, &site)?.0 != generation {
                return Err("The sign-in changed. Review it again.".into());
            }
            return Ok(Account::Saved(name, generation));
        }
        vault::present(ws)?;
        let host = url
            .host_str()
            .unwrap_or("site")
            .trim_start_matches("www.")
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
            .take(45)
            .collect::<String>();
        let name = format!("{host}-{}", &paths::random()[..8]);
        if chrome && i == 0 {
            let generation = bring::take(ws, &name, url.as_str()).map_err(|e| Fault::new("refused", e))?;
            return Ok(Account::Saved(name, generation));
        }
        if once {
            let window = crate::session::Guest::open(url.as_str()).map_err(|e| Fault::new("refused", e))?;
            let mut q = crate::ask::card(
                asks::Kind::SignIn,
                "Use this sign-in just for this task?",
                "Check the account and leave the window open. The sign-in will not be saved.",
                "Use once",
            );
            q.facts = vec![("Site".into(), site)];
            let id = self.open(ws, key, q)?;
            let ended = || !window.browser.alive() || asks::blocked(url.as_str()) || asks::paused();
            if !self.wait_until(ws, key, &id, &ended).is_some_and(|a| a.choice == "yes") || ended() || self.over() {
                return Err(self.refused("Sign-in declined."));
            }
            vault::present(ws)?;
            return Ok(Account::Once(window));
        }
        // Use the address he gave, not a redirect or a link chosen by the page.
        let window = crate::login::Window::open(&name, url.as_str()).map_err(|e| Fault::new("refused", e))?;
        let mut q = crate::ask::card(
            asks::Kind::SignIn,
            "Save this sign-in and continue?",
            "Check the account and leave the window open. Agents can use this saved sign-in.",
            "Save and continue",
        );
        q.facts = vec![("Site".into(), site), ("Sign-in".into(), name.clone())];
        let id = self.open(ws, key, q)?;
        let live = || window.browser.alive() && !asks::blocked(url.as_str()) && !asks::paused();
        if !self.wait_until(ws, key, &id, &|| !live()).is_some_and(|a| a.choice == "yes") || !live() || self.over() {
            return Err(self.refused("Sign-in declined."));
        }
        vault::present(ws)?;
        let generation = paths::random();
        let cookies = window.save_as(generation.clone()).map_err(|e| Fault::new("refused", e))?;
        ws.change(|_, c| {
            c.add("logins", "login", &name, json!({"saved":true,"cookies":cookies}));
            Ok(())
        })?;
        Ok(Account::Saved(name, generation))
    }
}
