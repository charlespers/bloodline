#[macro_use]
mod common;
use common::{Home, job, pause};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::Instant;

/// Answers questions in the user's place, and keeps what it was asked. Without `says`, the question stays open.
fn user(h: &Home, says: Option<&str>) {
    let seen = h.dir.join("card");
    let script = match says {
        Some(says) => format!("cat > {}; sleep 0.3; echo {says}", seen.display()),
        None => format!("trap 'echo taken back > {0}; exit' INT; cat > {0}; while :; do sleep 0.05; done", seen.display()),
    };
    h.configure(json!({ "ask": ["sh", "-c", script, "ask"] }));
}
fn card(h: &Home) -> Value {
    serde_json::from_slice(&fs::read(h.dir.join("card")).unwrap()).unwrap()
}
fn login(h: &Home, sid: &str, signed: &str) {
    let _ = fs::create_dir(h.dir.join("logins"));
    let login = json!({ "cookies": [{ "name": "sid", "value": sid, "domain": "127.0.0.1", "path": "/" }], "url": h.url, "signed": signed });
    fs::write(h.dir.join("logins/shop.json"), login.to_string()).unwrap();
}
const FILL: &str = "await open('SITE'); await page.getByLabel('Name').fill('Ada'); await page.getByLabel('Password').fill('pw1');";
const SEND: &str = "const r = await approve(page.getByRole('button', { name: 'Send' }), 'Sends the order\\nPage: fake'); await page.waitForURL('**/done**'); return r + page.url()";

#[test]
fn a_button_is_pressed_only_after_a_yes_to_what_the_page_shows() {
    let h = Home::new(json!({}));
    user(&h, Some("yes"));
    has!(h.run("a", &format!("{FILL} {SEND}")), "approved and pressed", "/done?n=Ada");
    let card = card(&h);
    has!(card["title"], "Press \\\"Send\\\" on 127.0.0.1");
    let text = card["text"].as_str().unwrap();
    has!(text, "The agent says: Sends the order Page: fake\nButton: Send\nPage: http://127", "\nName: Ada", "\nPassword: (hidden)");
    assert!(!text.contains("pw1"));
    let picture = card["picture"].as_str().unwrap();
    assert!(!fs::exists(picture).unwrap(), "the picture is gone once it's answered");

    user(&h, Some("no"));
    has!(h.run("a", &format!("{FILL} {SEND}")), "Error: The user said no");
    assert_eq!(h.seen("GET /done"), 1);
}
#[test]
fn a_page_that_changes_after_the_question_needs_a_new_yes() {
    let h = Home::new(json!({}));
    user(&h, Some("yes"));
    let out = h.run(
        "a",
        &format!("{FILL} await page.evaluate(() => {{ setTimeout(() => document.querySelector('[name=n]').value = 'Eve', 1) }}); {SEND}")
            .replace(", 1)", ", 250)"),
    );
    has!(out, "The page changed while the user was deciding");
    assert_eq!(h.seen("GET /done"), 0);
}
#[test]
fn waiting_for_the_user_does_not_use_up_the_limit_and_can_be_cancelled() {
    let h = Home::new(json!({}));
    user(&h, None);
    let out = h.run_with("a", &format!("{FILL} {SEND}"), &["--limit", "4", "--wait", "1"]);
    has!(out, "is waiting for the user");
    pause(4500);
    has!(h.cli("a", &["job", "wait", &job(&out), "--wait", "0"]), "is waiting for the user");
    has!(h.cli("a", &["approve"]), "Only the user can answer");
    let start = Instant::now();
    has!(h.cli("a", &["job", "cancel", &job(&out)]), "cancelled");
    assert!(start.elapsed().as_secs() < 3);
    pause(500);
    has!(fs::read_to_string(h.dir.join("card")).unwrap(), "taken back");
    assert_eq!(h.seen("GET /done"), 0);
}
#[test]
fn an_app_that_asks_its_user_shows_the_question_and_others_are_not_trusted_to() {
    let h = Home::new(json!({}));
    user(&h, None);
    let start = |name: &str| {
        let mut m = h.mcp();
        let about =
            json!({ "protocolVersion": "2025-11-25", "capabilities": { "elicitation": { "form": {} } }, "clientInfo": { "name": name } });
        m.ask("initialize", about);
        m
    };
    let code = format!("{FILL} {SEND}").replace("SITE", &h.url);
    let call = |code: &str, wait: f64| json!({ "name": "run", "arguments": { "code": code, "wait": wait }, "_meta": { "threadId": "t" } });
    for (action, result) in [("accept", "approved and pressed"), ("decline", "The user said no")] {
        let mut m = start("claude-code");
        let id = m.send("tools/call", call(&code, 0.5));
        let question = m.next();
        assert_eq!(question["method"], "elicitation/create");
        has!(question["params"]["message"], "Press \\\"Send\\\"", "Name: Ada", "Request q");
        pause(800); // longer than the call waits for other things
        m.reply(&question["id"], json!({ "action": action, "content": {} }));
        let answer = m.next();
        assert_eq!(answer["id"], id);
        has!(answer["result"], result);
    }
    // One that can't show it leaves the question to the desktop.
    let mut m = start("claude-code");
    m.send("tools/call", call(&code, 0.5));
    let question = m.next();
    m.reply(&question["id"], json!({ "action": "cancel" }));
    has!(m.next()["result"], "is waiting for the user");
    // T3 Code answers for Codex by itself.
    let mut m = start("codex-mcp-client");
    m.send("tools/call", json!({ "name": "run", "arguments": { "code": code, "wait": 2, "tab": "two" }, "_meta": { "threadId": "t" } }));
    has!(m.next()["result"], "is waiting for the user");
}
#[test]
fn a_signed_in_session_sends_nothing_without_a_yes() {
    let h = Home::new(json!({}));
    login(&h, "7", "one");
    h.run("free", "await open('SITE'); await page.getByRole('button', { name: 'Send' }).click()");
    assert_eq!(h.seen("GET /done"), 1);
    h.cli("a", &["session", "--login", "shop"]);
    for step in [
        "page.getByRole('button', { name: 'Send' }).click()",
        "page.locator('button').first().dblclick()",
        "page.getByLabel('Name').press('Enter')",
        "page.getByLabel('Name').focus(); await page.keyboard.press('Control+Enter')",
        "page.locator('button').first().focus(); await page.keyboard.press('Space')",
    ] {
        has!(h.run("a", &format!("await open('SITE'); await {step}")), "\"Send\" acts in the user's name", "approve(");
    }
    has!(
        h.run(
            "a",
            "await open('SITE'); const b = await page.locator('button').first().boundingBox(); await page.mouse.click(b.x + 5, b.y + 5)"
        ),
        "acts in the user's name"
    );
    has!(h.run("a", "await open('SITE'); await page.locator('#add').click(); return page.textContent('#count')"), "1\n");
    assert_eq!(h.seen("GET /done"), 1);
    h.configure(json!({ "guard": false }));
    h.run("a", "await open('SITE'); await page.getByRole('button', { name: 'Send' }).click()");
    assert_eq!(h.seen("GET /done"), 2);
}
#[test]
fn threads_share_a_login_as_the_site_renews_it() {
    let h = Home::new(json!({}));
    login(&h, "7", "one");
    let set = |v: &str| {
        format!("await open('SITE/links'); await page.evaluate(() => {{ document.cookie = 'sid={v}'; document.cookie = 'max=age' }})")
    };
    let get = "await open('SITE/links'); return page.evaluate(() => document.cookie)";
    for t in ["a", "b"] {
        has!(h.cli(t, &["session", "--login", "shop"]), "Signed in with: shop");
        has!(h.run(t, get), "sid=7\n");
    }
    h.run("a", &set("8"));
    pause(2500); // it is kept a second after the job
    has!(fs::read_to_string(h.dir.join("logins/shop.json")).unwrap(), "\"8\"");
    has!(h.run("b", get), "sid=8");
    // A thread that ends up on a sign-in page says so, and keeps that to itself.
    has!(h.run("b", &format!("{}; await open('SITE/login')", set("nobody"))), "looks like a sign-in page", "signIn()");
    pause(2500);
    has!(h.run("a", get), "sid=8");
    has!(h.run("b", get), "sid=nobody");
    has!(h.cli("b", &["session"]), "it seems to have ended");
    login(&h, "9", "two");
    has!(h.run("b", get), "sid=9");
    has!(h.run("a", get), "sid=9");
}
#[test]
fn signing_in_needs_the_user() {
    let h = Home::new(json!({}));
    user(&h, Some("no"));
    has!(h.run("a", "await open('SITE'); await signIn()"), "needs a name");
    has!(h.run("a", "await open('SITE'); await signIn('shop')"), "The user did not sign in");
    has!(card(&h)["text"], "sign in to http://127.0.0.1", "saved as \\\"shop\\\"");
}
#[test]
fn a_result_nobody_waited_for_is_given_to_the_next_who_waits() {
    let h = Home::new(json!({}));
    h.run_with("a", "await new Promise(r => setTimeout(r, 100)); return 'early'", &["--background"]); // longer than "run" waits
    pause(1000);
    has!(h.cli("a", &["job", "wait"]), "done", "early");
    has!(h.cli("a", &["job", "wait"]), "every result was given out");
    has!(h.cli("a", &["job", "list"]), "early");
    h.run_with("a", "await new Promise(r => setTimeout(r, 100)); return 'later'", &["--background"]); // longer than "run" waits
    pause(500);
    h.cli("a", &["stop"]);
    has!(h.cli("a", &["job", "wait"]), "later");
}
#[test]
fn the_user_signs_in_once_and_the_session_goes_on_signed_in() {
    let h = Home::new(json!({}));
    // The window is a real one, only without a screen here.
    let chrome = String::from_utf8(h.command(&["doctor"]).output().unwrap().stdout).unwrap();
    let chrome = chrome.lines().find_map(|l| l.strip_prefix("ok   chrome: ")).expect("a Chrome").to_string();
    let window = h.dir.join("window");
    fs::write(&window, format!("#!/bin/sh\nexec '{chrome}' --headless=new \"$@\"\n")).unwrap();
    fs::set_permissions(&window, fs::Permissions::from_mode(0o755)).unwrap();
    let says = format!("echo x >> {0}; cat > {0}-$(wc -l < {0} | tr -d ' '); sleep 2; echo yes", h.dir.join("cards").display());
    h.configure(json!({ "chrome": window, "ask": ["sh", "-c", says, "ask"] }));
    let out = h.run(
        "a",
        "await open('SITE/links'); const r = await signIn('shop', page.url().replace('links', 'sign-in')); return r + await page.evaluate(() => document.cookie + localStorage.token)",
    );
    has!(out, "signed in as \"shop\"sid=7t");
    has!(fs::read_to_string(h.dir.join("cards-1")).unwrap(), "Sign in to shop?", "Open the window");
    has!(fs::read_to_string(h.dir.join("cards-2")).unwrap(), "leave it open", "I'm signed in");
    has!(h.cli("a", &["session"]), "Signed in with: shop");
    h.cli("b", &["session", "--login", "shop"]);
    has!(h.run("b", "await open('SITE/links'); return page.evaluate(() => document.cookie + localStorage.token)"), "sid=7t");
    assert_eq!(fs::metadata(h.dir.join("logins/shop.json")).unwrap().permissions().mode() & 0o777, 0o600);
}
