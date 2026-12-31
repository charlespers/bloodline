use super::*;
use crate::workspace::parts::logins::{bring, vault, who};

pub(super) enum Account {
    Saved(String, String),
    Once(crate::session::Guest),
}

/// The names of the sign-ins he has for this site.
pub(super) fn saved(ws: &Arc<Workspace>, url: &url::Url) -> Result<Vec<String>> {
    let site = url.origin().ascii_serialization();
    let all = ws.call(Caller::Front, "login.list", json!({}))?;
    let serves =
        |item: &&Value| item["site"] == site || item["name"].as_str().is_some_and(|n| crate::login::load(n).is_ok_and(|l| l.serves(&site)));
    Ok(all.as_array().into_iter().flatten().filter(serves).filter_map(|i| i["name"].as_str().map(String::from)).collect())
}
impl Scope {
    // A login page may prompt a question, never select an account. No
    // account names or labels go through the model.
    pub(super) fn sign_in(
        &self,
        ws: &Arc<Workspace>,
        key: &str,
        url: &url::Url,
        requested: Option<&str>,
        named: &Named,
    ) -> Result<Account> {
        crate::login::sign_in_address(url.as_str()).map_err(|e| Fault::new("refused", e))?;
        let site = url.origin().ascii_serialization();
        if vault::enrolled() && !vault::unlocked() {
            let mut q = crate::ask::card(
                asks::Kind::SignIn,
                "Sign-ins are locked.",
                "Unlock them on this computer. Remembered choices still apply.",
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
        let message = if named.exact && Named::site(url, &self.words(ws)?) { self.number } else { 0 };
        let plan = who::plan(ws, &self.task, message, &site, requested, || self.over())?;
        if let Some(i) = plan.known {
            let (name, generation) = plan.select(ws, &self.task, message, &site, i)?;
            return Ok(Account::Saved(name, generation));
        }
        // Full access that he gave to his own request is his yes to the accounts he saved for agents. A routine and an agent's message
        // still ask, and which of two is his to say. What it sends there is asked about as always.
        let one = plan.choices.len() == 1;
        let free = || one && self.free(ws);
        if free() {
            let (name, generation) = plan.once().select(ws, &self.task, message, &site, 0)?;
            return Ok(Account::Saved(name, generation));
        }
        let fresh = plan.choices.is_empty();
        if fresh && !named.exact && !(named.called && self.free(ws)) {
            return Err(Fault::new("refused", "Name or attach the page to open a sign-in window."));
        }
        let once = fresh && !vault::enrolled() && !vault::local(url.as_str());
        let profile = fresh.then(|| bring::offer(url.as_str())).flatten();
        let chrome = profile.is_some();
        let offer = profile.as_ref().map(|p| p.offer());
        let mut q = crate::ask::card(
            asks::Kind::SignIn,
            match (chrome, fresh) {
                (true, _) => "Use your browser account for this task?",
                (_, true) => "Sign in for this task?",
                _ => "Use this sign-in for the task?",
            },
            if let Some(text) = &offer {
                text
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
        plan.question(&mut q);
        for (i, (name, (_, label))) in plan.choices.iter().enumerate() {
            if plan.choices.len() == 1 || label.is_none() {
                q.facts.push(("Sign-in".into(), name.clone()));
            }
            if let Some(label) = label {
                q.facts.push(("Account".into(), label.clone()))
            }
            let label = format!("Use {}", label.as_deref().unwrap_or(name));
            if i == 0 { q.choices[0].label = label } else { q.choices.insert(i, Choice { key: i.to_string(), label, danger: true }) }
        }
        if chrome {
            q.choices[0].label = "Use it".into();
            q.choices.insert(1, Choice { key: "1".into(), label: "Open sign-in window".into(), danger: true });
        }
        q.choices[0].danger = true;
        let id = self.open(ws, key, q)?;
        let answer = self.agreed(ws, key, &id, &free).ok_or("Sign-in cancelled.")?;
        let i = match answer.choice.as_str() {
            "yes" => 0,
            "no" => return Err(self.refused("Sign-in declined.")),
            choice => choice.parse::<usize>().map_err(|_| "Check the sign-in.")?,
        };
        if asks::blocked(url.as_str()) || self.over() {
            return Err("Stopped".into());
        }
        if !fresh {
            let plan = if answer.automatic { plan.once() } else { plan };
            let (name, generation) = plan.select(ws, &self.task, message, &site, i)?;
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
        if let Some(profile) = profile.filter(|_| i == 0) {
            let generation = bring::take(ws, &name, url.as_str(), &profile).map_err(|e| Fault::new("refused", e))?;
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
