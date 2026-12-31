//! Fill the form on an inert copy of the page. A live one could copy the
//! password on input, reveal it later, record it in storage or start a download.
//! No scripts, subresources, frames, redirects, agent browser, tape or pictures.
use super::{Result, Url, cli::Secret, paths};
use crate::workspace::parts::asks;
use scraper::{Html, Selector};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::process::Command;
use zeroize::Zeroizing;

const MANUAL: &str = "Use the browser for this page. Only a simple sign-in form can be filled here.";
const FAILED: &str = "Could not confirm sign-in. Check the site in your browser before trying again.";
const CHANGED: &str = "The sign-in form changed. Nothing was filled. Check the site in your browser.";

struct Page {
    body: String,
    status: u16,
    location: Option<Url>,
    cookies: Vec<Value>,
}

fn request(url: &Url, post: Option<(&str, &[Value])>) -> Result<Page> {
    let mut cmd = Command::new("curl");
    cmd.args(["-q", "-gsSi", "--http1.1", "--noproxy", "*", "--max-filesize", "1048576", "--max-time", "15", "--config", "-"])
        .arg("--url")
        .arg(url.as_str())
        .env_remove("SSLKEYLOGFILE");
    // Only the reviewed address is on the command line. The config has a
    // fixed syntax: form-urlencoded bytes and cookie octets, no quoting.
    let mut config = Zeroizing::new(String::new());
    if let Some((body, jar)) = post {
        let line =
            jar.iter().map(|c| format!("{}={}", c["name"].as_str().unwrap(), c["value"].as_str().unwrap())).collect::<Vec<_>>().join("; ");
        *config = format!("header = \"Origin: {}\"\nheader = \"Cookie: {line}\"\ndata = \"{body}\"\n", url.origin().ascii_serialization());
    }
    let (reader, mut writer) = std::io::pipe().map_err(|_| FAILED)?;
    let out = std::thread::scope(|s| {
        s.spawn(move || writer.write_all(config.as_bytes()));
        let result = paths::fed(&mut cmd, reader.into(), || false);
        drop(cmd);
        result
    })
    .map_err(|_| FAILED)?;
    if !out.status.success() {
        return Err(FAILED.into());
    }
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut response = httparse::Response::new(&mut headers);
    let at = response.parse(&out.stdout).ok().filter(|s| s.is_complete()).ok_or(FAILED)?.unwrap();
    let mut page = Page {
        status: response.code.ok_or(FAILED)?,
        body: String::from_utf8_lossy(&out.stdout[at..]).into_owned(),
        location: None,
        cookies: vec![],
    };
    for h in response.headers {
        let value = std::str::from_utf8(h.value).map_err(|_| FAILED)?;
        if h.name.eq_ignore_ascii_case("location") {
            if page.location.is_some() {
                return Err(FAILED.into());
            }
            page.location = Some(destination(url, value)?);
        }
        if !h.name.eq_ignore_ascii_case("set-cookie") {
            continue;
        }
        let mut parts = value.split(';').map(str::trim);
        let (name, value) = parts.next().and_then(|s| s.split_once('=')).ok_or(FAILED)?;
        if name.is_empty()
            || value.is_empty()
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            || !value.bytes().all(|b| b.is_ascii_graphic() && !b"\"\\,;".contains(&b))
        {
            continue;
        }
        // Never widen the result to sibling domains or copy arbitrary attributes.
        let has = |attr: &str| parts.clone().any(|s| s.eq_ignore_ascii_case(attr));
        if has("max-age=0") || parts.clone().any(|s| s.to_ascii_lowercase().starts_with("path=") && s != "Path=/" && s != "path=/") {
            continue;
        }
        page.cookies.push(
            json!({"name":name,"value":value,"path":"/","domain":url.host_str(),"httpOnly":has("httponly"),"secure":url.scheme()=="https"}),
        );
    }
    Ok(page)
}
fn destination(from: &Url, action: &str) -> Result<Url> {
    let u = from.join(action).map_err(|_| MANUAL)?;
    if from.origin() != u.origin() || u.query().is_some() || u.fragment().is_some() || crate::login::sign_in_address(u.as_str()).is_err() {
        return Err(MANUAL.into());
    }
    Ok(u)
}

pub(super) struct Form {
    pub action: Url,
    pub stamp: String,
    pub code: Option<String>,
    login: String,
    password: String,
    fields: Vec<(String, String)>,
    cookies: Vec<Value>,
}

pub(super) fn get(url: &Url) -> Result<Form> {
    parse(url, request(url, None)?, false)
}

fn reset(text: &str) -> bool {
    let words: String = text.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    [
        "newpassword",
        "changepassword",
        "resetpassword",
        "passwordreset",
        "passwordchange",
        "createpassword",
        "confirmpassword",
        "changeyourpassword",
        "updatepassword",
        "passwordnew",
        "signup",
        "registeraccount",
    ]
    .iter()
    .any(|w| words.contains(w))
}

fn parse(url: &Url, page: Page, second: bool) -> Result<Form> {
    if page.status != 200 || page.location.is_some() {
        return Err(MANUAL.into());
    }
    let html = Html::parse_document(&page.body);
    let has = |sel| html.select(&Selector::parse(sel).unwrap()).next().is_some();
    let mut shape = html.html();
    let lower = shape.to_ascii_lowercase();
    if lower.contains("passkey") || lower.contains("webauthn") {
        return Err("Use your browser. Check the site in the passkey prompt and touch your security key or confirm on your device.".into());
    }
    if reset(&lower)
        || reset(url.path())
        || has(
            "iframe, frame, base, object, embed, [form], [formaction], [formmethod], [target], [http-equiv], [disabled], [readonly], select, textarea",
        )
        || ["captcha", "turnstile"].iter().any(|s| lower.contains(s))
    {
        return Err(MANUAL.into());
    }
    let sel = Selector::parse("form").unwrap();
    let mut forms = html.select(&sel);
    let form = forms.next().ok_or(MANUAL)?;
    if forms.next().is_some() || !form.attr("method").is_some_and(|s| s.eq_ignore_ascii_case("post")) {
        return Err(MANUAL.into());
    }
    let action = destination(url, form.attr("action").unwrap_or(""))?;
    let (mut login, mut password, mut fields) = (None, None, vec![]);
    let mut code = None;
    if reset(action.path())
        || has("form[hidden], form [hidden], template, [inert], [formenctype]")
        || form.attr("enctype").is_some_and(|s| !s.eq_ignore_ascii_case("application/x-www-form-urlencoded"))
    {
        return Err(MANUAL.into());
    }
    for input in form.select(&Selector::parse("input").unwrap()) {
        let kind = input.attr("type").unwrap_or("text").to_ascii_lowercase();
        if kind == "submit" && input.attr("name").is_none() {
            continue;
        }
        let name = input.attr("name").filter(|s| !s.is_empty()).ok_or(MANUAL)?;
        if input.attr("autocomplete") == Some("one-time-code") || matches!(name, "otp" | "totp" | "otp_code" | "verification_code") {
            if code.is_some() || !matches!(kind.as_str(), "text" | "tel" | "number") {
                return Err(MANUAL.into());
            }
            code = Some(name.to_string());
            continue;
        }
        match kind.as_str() {
            "text" | "email" if login.is_none() => login = Some(name.to_string()),
            "password" if password.is_none() && !name.to_ascii_lowercase().contains("new") => password = Some(name.to_string()),
            "hidden"
                if fields.len() < 4
                    && matches!(
                        name.to_ascii_lowercase().as_str(),
                        "csrf" | "csrf_token" | "_csrf" | "csrfmiddlewaretoken" | "authenticity_token" | "_token"
                    ) =>
            {
                let value = input.attr("value").ok_or(MANUAL)?;
                shape = shape.replace(&input.html(), name);
                fields.push((name.to_string(), value.to_string()));
            }
            _ => return Err(MANUAL.into()),
        }
    }
    let (login, password) = if second {
        if code.is_none()
            || login.is_some()
            || password.is_some()
            || (action != *url && !matches!(action.path(), "/otp" | "/2fa" | "/mfa" | "/verify"))
        {
            return Err(FAILED.into());
        }
        (String::new(), String::new())
    } else {
        (login.ok_or(MANUAL)?, password.ok_or(MANUAL)?)
    };
    if !second && login == password
        || code.as_ref().is_some_and(|k| k == &login || k == &password)
        || fields.iter().any(|(k, _)| k == &login || k == &password || Some(k) == code.as_ref())
    {
        return Err(MANUAL.into());
    }
    let stamp = format!("{:x}", Sha256::digest(shape));
    Ok(Form { action, stamp, login, password, code, fields, cookies: page.cookies })
}

impl Form {
    fn post(&self, account: &str, password: &str, code: Option<&Secret>) -> Result<Page> {
        if asks::blocked(self.action.as_str()) || asks::paused() {
            return Err(CHANGED.into());
        }
        let mut data = url::form_urlencoded::Serializer::new(String::new());
        data.extend_pairs(&self.fields);
        if !self.password.is_empty() {
            data.append_pair(&self.login, account).append_pair(&self.password, password);
        }
        if let Some(field) = &self.code {
            data.append_pair(field, code.ok_or(FAILED)?);
        }
        let data = Zeroizing::new(data.finish());
        request(&self.action, Some((&data, &self.cookies)))
    }

    pub fn submit(
        self,
        account: &str,
        password: &str,
        mut code: Option<Secret>,
        digits: impl FnOnce() -> Result<Secret>,
    ) -> Result<Vec<Value>> {
        let encoded: String = url::form_urlencoded::byte_serialize(password.as_bytes()).collect();
        let copied = |page: &Page| {
            let text = json!(page.cookies).to_string();
            [&text, &page.body].iter().any(|s| s.contains(password) || s.contains(&encoded))
        };
        let mut reply = self.post(account, password, code.as_ref())?;
        if copied(&reply) || reset(&reply.body) {
            return Err(FAILED.into());
        }
        if code.is_none() && reply.status == 200 && ["one-time-code", "otp", "verification_code"].iter().any(|s| reply.body.contains(s)) {
            let second = parse(&self.action, reply, true)?;
            code = Some(digits()?);
            reply = second.post("", "", code.as_ref())?;
            if copied(&reply) || reset(&reply.body) {
                return Err(FAILED.into());
            }
        }
        let body = reply.body.to_ascii_lowercase();
        let ok = match reply.status {
            302 | 303 => reply.location.as_ref().is_some_and(|u| {
                !paths::sign_in(u.as_str())
                    && !reset(u.path())
                    && !["error", "fail", "wrong", "denied", "invalid"].iter().any(|w| u.path().to_ascii_lowercase().contains(w))
                    && u != &self.action
            }),
            200 => ["sign out", "logout", "log out"].iter().any(|s| body.contains(s)) && !body.contains("password"),
            _ => false,
        };
        let jar: Vec<_> = reply.cookies.into_iter().filter(|c| c["httpOnly"] == true && !self.cookies.contains(c)).collect();
        if !ok || jar.is_empty() || code.is_some_and(|s| json!(jar).to_string().contains(s.as_str())) {
            return Err(FAILED.into());
        }
        Ok(jar)
    }
}
