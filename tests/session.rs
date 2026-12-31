#[macro_use]
mod common;
use common::{Home, pause};
use serde_json::json;
use std::fs;
use std::os::unix::fs::PermissionsExt;

#[test]
fn threads_have_their_own_cookies_tabs_and_state() {
    let h = Home::new(json!({}));
    for t in ["a", "b"] {
        h.run(
            t,
            &format!(
                "await open('SITE'); await page.evaluate(() => {{ document.cookie = 'who={t}'; localStorage.x = '{t}' }}); state.n = '{t}'"
            ),
        );
    }
    for t in ["a", "b"] {
        has!(
            h.run(t, "[await page.evaluate(() => document.cookie + localStorage.x), state.n, context.pages().length].join()"),
            format!("who={t}{t},{t},1\n")
        );
    }
}
#[test]
fn the_page_works_like_playwrights() {
    let h = Home::new(json!({}));
    let out = h.run("a", r#"await open('SITE');
        await page.getByLabel('Name').fill('Ada');
        await page.getByRole('combobox', { name: /size/i }).selectOption('M');
        await page.getByLabel('Agree').check();
        await page.locator('#add').click();
        await page.getByText('Add', { exact: true }).dblclick();
        const read = [await page.inputValue('[name=n]'), await page.getByLabel('Agree').isChecked(), await page.textContent('#count'), await page.locator('label').count(), await page.getByRole('button').allInnerTexts()];
        await page.getByLabel('Name').press('Enter');
        await page.waitForURL('**/done**');
        return JSON.stringify(read) + page.url();"#);
    has!(out, r#"["Ada",true,"3",5,["Send","Add"]]"#, "/done?n=Ada&p=&w=&s=M&c=on");
    // Waits for what isn't there or can't be used yet.
    has!(h.run("a", "await open('SITE/late'); await page.getByRole('button', { name: 'Go' }).click(); return page.title()"), "went\n");
    has!(h.run("a", "await page.getByText('nowhere').click({ timeout: 300 })"), "getByText(nowhere): gave up after 0.3 s, nothing matches");
    // The step after a click sees the page it leads to.
    has!(
        h.run(
            "a",
            "await open('SITE/links'); await page.getByText('Go').click(); return [page.url(), await page.title(), await snap()].join()"
        ),
        "/slow,Slow,heading \"Here\""
    );
    has!(h.run("a", "await open('SITE/links'); await page.locator('input').fill('x'); await page.keyboard.press('Enter'); return page.url() + await page.title()"), "/slow?q=xSlow");
    has!(h.run("a", "await open('SITE'); await page.locator('label').click()"), "matches 5 elements");
    assert_eq!(h.run("a", "return page").lines().count(), 1);
    has!(h.run("a", "await page.route('x')"), "page.route doesn't exist here. It has: ");
}
#[test]
fn refs_from_a_snapshot_work_and_the_next_one_shows_only_changes() {
    let h = Home::new(json!({}));
    let first = h.run("a", "await open('SITE'); return snap()");
    let after = first.split("button \"Add\" [").nth(1).unwrap();
    let next = h.run("a", &format!("await ref('{}').click(); return snap()", after.split(']').next().unwrap()));
    has!(next, "Changes since", "+ ");
    assert!(!next.contains("heading"), "{next}");
    has!(h.run("a", "await open('SITE/frame'); return snap()"), "Outer", "frame http", " heading \"Shop\"");
}
#[test]
fn decimals_typed_into_a_number_field_arrive_whole() {
    let h = Home::new(json!({}));
    for how in
        ["page.getByLabel('Price').pressSequentially('12.99')", "page.getByLabel('Price').fill('12.99')", "page.type('[name=p]', '12.99')"]
    {
        has!(h.run("a", &format!("await open('SITE'); await {how}; await page.getByRole('button', {{ name: 'Send' }}).click(); await page.waitForURL('**/done**'); return page.url()")), "p=12.99&");
    }
    has!(h.run("a", "await open('SITE'); await page.getByLabel('Price').focus(); await page.keyboard.type('12.99'); return page.inputValue('[name=p]')"), "12.99\n");
}
#[test]
fn a_secret_goes_only_to_its_own_site_and_never_into_output() {
    let h = Home::new(json!({}));
    let secret = |origin: &str| {
        h.configure(json!({ "ask":["echo","yes"],"secrets": { "PW": { "origin": origin, "command": ["echo", "hunter2-value"] } } }))
    };
    secret("http://127.0.0.1:1");
    has!(h.run("a", "await open('SITE/test/login'); await fillSecret('[name=w]', 'PW')"), "It was not filled in");
    secret(&h.url);
    let out = h.run(
        "a",
        "await fillSecret('[name=w]', 'PW'); const v = await page.inputValue('[name=w]'); console.log(v); throw new Error(v + v.length)",
    );
    has!(out, "Error: 0");
    assert_eq!(h.seen("POST /test/session"), 1);
    assert!(!out.contains("hunter2"));
    h.configure(json!({ "ask":["echo","yes"],"secrets": { "PW": { "origin": h.url, "command": ["sleep", "50"] } } }));
    has!(h.run_with("b", "await open('SITE/test/login');await fillSecret('[name=w]', 'PW')", &["--limit", "1.5"]), "cancelled");
}
#[test]
fn read_only_blocks_what_changes_things() {
    let h = Home::new(json!({}));
    has!(h.cli("a", &["session", "--read-only"]), "Engine: blood, read-only");
    has!(
        h.run("a", "await open('SITE'); return page.evaluate(() => fetch('/buy', { method: 'POST' }).then(() => 'sent', () => 'blocked'))"),
        "blocked\nNote: Read-only: blocked POST"
    );
    assert_eq!(h.seen("POST"), 0);
}
#[test]
fn a_signed_out_page_works_as_in_any_browser_until_it_acts_in_your_name() {
    let h = Home::new(json!({"ask":["sh","-c","echo yes"]}));
    h.configure(
        json!({ "ask":["sh","-c","echo yes"], "secrets": { "PW": { "origin": h.url, "command": ["sh", "-c", "echo hunter2hunter"] } } }),
    );
    let post =
        |path: &str| format!("page.evaluate(() => fetch('{path}', {{ method: 'POST', body: 'q' }}).then(() => 'sent', () => 'blocked'))");
    for engine in ["blood", "chrome"] {
        h.cli(engine, &["session", "--engine", engine]);
        let search = format!("await open('SITE'); return {}", post(&format!("/search-{engine}")));
        assert!(h.run(engine, &search).starts_with("sent"), "{engine}");
        assert_eq!(h.seen(&format!("POST /search-{engine}")), 1);
        // A tab of its own, and the page after that.
        let out = h.run(engine, &format!("const p = await context.newPage(); await p.goto('SITE/two'); return p.{}", &post("/tab")[5..]));
        assert!(out.starts_with("sent"), "{engine}: {out}");
        // Once a secret is in it, it could be signed in as him. That lasts, also over another page and a restart.
        let typed = format!("await open('SITE/test/login'); await fillSecret('[name=w]', 'PW'); return {}", post("/after"));
        has!(h.run(engine, &typed), "blocked");
        let later = format!("await open('SITE/x'); return {}", post("/after"));
        has!(h.run(engine, &later), "blocked");
        h.cli(engine, &["stop"]);
        has!(h.run(engine, &later), "blocked");
        assert_eq!(h.seen("POST /after"), 0, "{engine}");
    }
    // Tasks and routines never send without a yes.
    has!(h.run("task-1", &format!("await open('SITE'); return {}", post("/task"))), "blocked");
    assert_eq!(h.seen("POST /task"), 0);
}
#[test]
fn what_agents_know_from_playwright_works_and_the_rest_says_what_to_do() {
    let h = Home::new(json!({}));
    for engine in ["blood", "chrome"] {
        h.cli(engine, &["session", "--engine", engine]);
        let code = r#"await open('SITE');
await page.evaluate(() => {
  document.body.insertAdjacentHTML('beforeend', '<i class=t>1</i><i class=t>2</i><p style="height:3000px"></p><input type=file id=f><b id=low>low</b>');
  const f = document.querySelector('#f'); f.onchange = async () => { document.title = f.files[0].name + ':' + await f.files[0].text() } });
await page.setInputFiles('#f', { name: 'a.txt', mimeType: 'text/plain', buffer: 'made up' });
await page.waitForFunction(() => document.title.includes(':'));
await page.locator('#low').scrollIntoViewIfNeeded();
return [await page.title(), await page.$$eval('.t', e => e.length), await page.$eval('.t', e => e.textContent), (await page.$$('.t')).length,
  await page.$('.none'), await page.evaluate(() => scrollY > 100)].join()"#;
        has!(h.run(engine, code), "a.txt:made up,2,1,2,,true");
        let his =
            "await page.evaluate(() => { document.body.innerHTML = '<input type=file>' }); await page.setInputFiles('input', '/etc/hosts')";
        has!(h.run(engine, his), "Only the user can choose");
        has!(h.run(engine, "return document.title"), "use page.evaluate");
    }
    has!(h.run("blood", "await open('SITE/moody'); return 'x'"), "refused Blood Browser (status 403)", "chrome");
}
#[test]
fn switching_to_chrome_keeps_cookies_storage_tabs_and_state() {
    let h = Home::new(json!({}));
    h.run("a", "await open('SITE/x'); await page.evaluate(() => { document.cookie = 'k=1'; localStorage.y = '2' }); state.kept = [1]");
    has!(h.cli("a", &["session", "--engine", "chrome"]), "Engine: chrome\nTab main: http", "/x");
    has!(
        h.run(
            "a",
            "[await page.evaluate(() => document.cookie + localStorage.y + navigator.userAgent), page.url(), state.kept.length].join()"
        ),
        "k=12Mozilla",
        "Chrome",
        "/x,1\n"
    );
    has!(h.run("a", "await open('SITE/undrawn'); return snap()"), "Top", "Far below");
    has!(h.cli("a", &["session", "--engine", "blood"]), "Engine: blood\nTab main: http");
    has!(h.run("a", "page.evaluate(() => document.cookie + localStorage.y)"), "k=12\n");
}
#[test]
fn without_a_key_cookies_of_a_site_stay_in_memory_and_the_rest_is_saved() {
    let h = Home::new(json!({ "idleMinutes": 0.01 }));
    let site = h.url.replace("127.0.0.1", "localhost");
    h.run("a", &format!("await open('{site}/x'); await page.evaluate(() => {{ document.cookie = 'k=secret1; path=/' }}); state.kept = 1"));
    has!(h.cli("a", &["session", "--engine", "chrome"]), "Engine: chrome\nTab main: http", "/x");
    let file = || fs::read_dir(h.dir.join("threads")).unwrap().map(|f| fs::read_to_string(f.unwrap().path()).unwrap()).collect::<String>();
    assert!(file().contains("kept") && !file().contains("secret1"), "{}", file());
    // Put away and brought back.
    std::thread::sleep(std::time::Duration::from_secs(4));
    assert_eq!(h.cli("a", &["status"]).matches("\"a\"").count(), 0, "still open");
    has!(h.run("a", "[await page.evaluate(() => document.cookie), state.kept].join()"), "k=secret1,1\n");
    assert!(!file().contains("secret1"));
}
#[test]
fn stopping_saves_sessions_privately_and_the_next_call_brings_them_back() {
    let h = Home::new(json!({}));
    h.run(
        "a",
        "await open('SITE/back'); await page.evaluate(() => { document.cookie = 'z=9'; localStorage.l = 'é\"' }); state.deep = { v: 1 }",
    );
    has!(h.cli("a", &["stop"]), "Stopped");
    for f in fs::read_dir(h.dir.join("threads")).unwrap() {
        assert_eq!(f.unwrap().metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }
    has!(
        h.run("a", "[page.url(), await page.evaluate(() => document.cookie + localStorage.l), state.deep.v].join()"),
        "/back,z=9é\",1\nNote: This tab was reopened"
    );
}
#[test]
fn a_saved_login_starts_a_thread_signed_in() {
    let h = Home::new(json!({}));
    fs::create_dir(h.dir.join("logins")).unwrap();
    let login = json!({ "cookies": [{ "name": "sid", "value": "7", "domain": "127.0.0.1", "path": "/" }], "storage": { h.url.as_str(): { "t": "8" } } });
    fs::write(h.dir.join("logins/shop.json"), login.to_string()).unwrap();
    has!(h.cli("a", &["session", "--login", "shop"]), "Saved logins: shop");
    has!(h.run("a", "await open('SITE'); return page.evaluate(() => document.cookie + localStorage.t)"), "sid=78\n");
    has!(h.cli("a", &["session", "--login", "../x"]), "Names use letters");
}
#[test]
fn closing_forgets_everything() {
    let h = Home::new(json!({}));
    h.run("a", "await open('SITE'); state.v = 1");
    h.cli("a", &["session", "--close"]);
    assert_eq!(fs::read_dir(h.dir.join("threads")).unwrap().count(), 0);
    has!(h.run("a", "[page.url(), state.v === undefined].join()"), "about:blank,true");
}
#[test]
fn errors_name_the_line_and_keep_what_was_logged() {
    let h = Home::new(json!({}));
    has!(h.run("a", "console.log('before');\nnull.x"), "before\nError: ", "line 2");
    has!(h.run("a", "const = 1"), "Error: ");
    has!(h.run("a", "await open('SITE'); return page.evaluate(() => nothing.here)"), "nothing is not defined");
}
#[test]
fn a_long_result_is_cut_and_the_rest_is_in_a_file() {
    let h = Home::new(json!({}));
    let out = h.run_with("a", "'é'.repeat(500)", &["--max", "100"]);
    has!(out, "… 400 more characters in ");
    let file = out.split("characters in ").nth(1).unwrap().lines().next().unwrap();
    assert_eq!(fs::read_to_string(file).unwrap().chars().count(), 500);
}
#[test]
fn what_people_cannot_use_or_see_is_treated_like_playwright_does() {
    let h = Home::new(json!({}));
    for engine in ["blood", "chrome"] {
        h.cli("a", &["session", "--engine", engine]);
        let out = h.run("a", r#"const r = await page.goto('SITE/tricky');
            const seen = [await page.locator('button').count(), await page.getByRole('button').allTextContents(), await page.isDisabled('#f'), await page.isDisabled('#b')];
            await page.goto('SITE/x');
            return JSON.stringify(seen) + r.url();"#);
        has!(out, r#"[4,["Plain","Off","Shadow"],true,true]http"#, "/tricky\n");
        has!(
            h.run("a", "await page.waitForFunction(() => new Promise(r => setTimeout(() => r(1), 600)), null, { timeout: 50 })"),
            "Gave up after 0.05 s"
        );
        // A ref is a locator like any other, and a part's own line is in its outline.
        let out = h.run("a", r#"await open('SITE'); const id = /form.*\n|button "Add" \[(e\d+)/.exec(await snap({ full: true }))[1]; const b = ref(id);
            return JSON.stringify([await b.isVisible(), await b.count(), await b.textContent(), await b.locator('i').count()]) + await snap({ selector: '#add' })"#);
        has!(out, r#"[true,1,"Add",0]button "Add" [e"#);
        let out = h.run("a", "await page.evaluate(() => { document.body.innerHTML = '<button>A</button><button>B</button>' }); await snap(); await page.evaluate(() => document.body.prepend(document.body.lastChild)); return snap()");
        assert!(out.find("\"B\"") < out.find("\"A\"") && out.contains("\"B\""), "{out}");
    }
}
#[test]
fn storage_a_background_job_wrote_is_kept_and_what_was_cleared_stays_cleared() {
    let h = Home::new(json!({}));
    for engine in ["blood", "chrome"] {
        h.cli(engine, &["session", "--engine", engine]);
        h.run_with(engine, "await open('SITE/s'); await page.evaluate(() => { localStorage.x = '10' })", &["--background"]);
        h.cli(engine, &["job", "wait"]);
        h.cli(engine, &["stop"]);
        has!(h.run(engine, "await open('SITE/s'); return page.evaluate(() => localStorage.x)"), "10\n");
        has!(
            h.run(
                engine,
                "await page.evaluate(() => localStorage.clear()); await page.reload(); return page.evaluate(() => localStorage.length)"
            ),
            "0\n"
        );
        has!(h.run(engine, "await open('SITE/y'); return page.evaluate(() => localStorage.length)"), "0\n");
    }
    assert_eq!(h.seen_exactly("GET /"), 0, "restoring storage never reaches the site");
}
#[test]
fn every_kind_of_element_is_found_by_its_role() {
    let h = Home::new(json!({}));
    let out = h.run("a", r#"await open('SITE'); await page.evaluate(() => { document.body.innerHTML = `<a href=x>a</a><h3>a</h3><select><option>a</select><select multiple></select>
        <input type=submit><input type=radio><input list=l><textarea></textarea><ul><li>a</ul><table><tr><td>a</table><span role="button tab">a</span><main>a</main><p>a</p><summary>a</summary>` });
        const roles = ['link', 'heading', 'combobox', 'listbox', 'button', 'radio', 'textbox', 'list', 'listitem', 'table', 'row', 'cell', 'main', 'paragraph', 'tab'];
        return (await Promise.all(roles.map(r => page.getByRole(r, { includeHidden: true }).count()))).join('')"#);
    has!(out, "112131111111110\n");
}
#[test]
fn a_daemon_that_starts_slowly_is_waited_for() {
    let h = Home::new(json!({}));
    // As on a machine where everything takes long: one has the lock and doesn't listen yet, for longer than the usual six seconds.
    let lock = std::fs::File::create(h.dir.join("daemon.lock")).unwrap();
    lock.lock().unwrap();
    std::thread::scope(|s| {
        s.spawn(|| {
            pause(8000);
            drop(lock)
        });
        has!(h.cli("a", &["status"]), "running");
        has!(h.run("a", "return 'here'"), "here");
    });
}

#[test]
fn a_configured_secret_is_not_visible_to_page_code_either() {
    let h = Home::new(json!({}));
    h.configure(json!({"ask":["sh","-c","echo no"],"secrets":{"PW":{"origin":h.url,"command":["echo","stand-in"]}}}));
    let out = h.run("private", "await open('SITE/test/login');try { await fillSecret('[name=w]', 'PW') } catch {} return page.evaluate(()=>document.querySelector('[name=w]').value ? 'exposed' : 'safe')");
    has!(out, "safe");
    assert_eq!(h.seen("POST"), 0);
}

#[test]
fn an_unreadable_config_does_not_turn_off_read_only() {
    let h = Home::new(json!({"access":"read"}));
    has!(h.cli("a", &["session", "--engine", "chrome"]), "read-only");
    let file = h.dir.join("config.json");
    fs::remove_file(&file).unwrap();
    fs::create_dir(file).unwrap();
    let out = h.command(&["session", "--thread", "b", "--engine", "chrome"]).output().unwrap();
    assert!(!out.status.success() || String::from_utf8_lossy(&out.stdout).contains("read-only"));
}

#[test]
fn save_and_forget_are_not_the_same_command() {
    let h = Home::new(json!({}));
    let out = h.command(&["session", "stop", "--close"]).output().unwrap();
    assert!(!out.status.success());
    has!(String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr), "stop", "close");
}
