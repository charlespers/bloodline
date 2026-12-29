//! What the pages for memory, history, skills and permissions rest on. The pages themselves are in panel-know.mjs.
#[macro_use]
mod common;
use common::Home;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

struct Front(BufReader<UnixStream>, u64);
impl Front {
    /// With a HOME of its own, so that nobody's Chrome, skills or notes are read.
    fn new(h: &Home) -> Front {
        assert!(h.command(&["ws", "task.list"]).env("HOME", &h.dir).output().unwrap().status.success());
        let link = UnixStream::connect(h.dir.join("bloodline.front")).unwrap();
        link.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        Front(BufReader::new(link), 0)
    }
    fn ask(&mut self, op: &str, arg: Value) -> Value {
        self.1 += 1;
        let id = self.1;
        writeln!(self.0.get_mut(), "{}", json!({ "id": id, "op": op, "arg": arg })).unwrap();
        loop {
            let mut line = String::new();
            self.0.read_line(&mut line).unwrap();
            let got: Value = serde_json::from_str(&line).unwrap();
            if got["id"] == id {
                return got;
            }
        }
    }
    fn ok(&mut self, op: &str, arg: Value) -> Value {
        let mut got = self.ask(op, arg);
        assert!(got.get("error").is_none(), "{op}: {got}");
        got["ok"].take()
    }
    fn code(&mut self, op: &str, arg: Value) -> String {
        let got = self.ask(op, arg);
        got["error"]["code"].as_str().unwrap_or_else(|| panic!("{op}: {got}")).into()
    }
    fn bodies(&mut self) -> Vec<String> {
        let all = self.ok("memory.list", json!({}));
        let mut all: Vec<_> = all.as_array().unwrap().iter().map(|f| f["body"].as_str().unwrap().to_string()).collect();
        all.sort();
        all
    }
}
fn notes(h: &Home) -> std::path::PathBuf {
    h.dir.join("memory/global.md")
}
fn add(file: &Path, text: &str) {
    fs::write(file, fs::read_to_string(file).unwrap() + text).unwrap()
}

#[test]
fn mem04_pausing_or_blocking_a_site_never_costs_him_a_fact() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    f.ok("memory.put", json!({"id":"web","body":"Refunds take 5 days","source":"https://shop.example/help"}));
    f.ok("memory.accept", json!({"id":"web"}));
    f.ok("memory.put", json!({"id":"link","body":"Docs are at https://docs.example/start"}));
    f.ok("memory.put", json!({"id":"site","body":"Use test mode","site":"pay.example"}));
    f.ok("memory.privacy.set", json!({"paused":true}));
    // Pausing is about what is recorded. It is no reason to refuse or hide what he wrote.
    f.ok("memory.put", json!({"id":"web","body":"Refunds take 6 days"}));
    f.ok("memory.put", json!({"id":"site","body":"Always use test mode"}));
    assert_eq!(f.ok("memory.pack", json!({"site":"pay.example"}))["facts"].as_array().unwrap().len(), 3);
    add(&notes(&h), "- Likes short answers\n");
    let all = ["Always use test mode", "Docs are at https://docs.example/start", "Likes short answers", "Refunds take 6 days"];
    assert_eq!(f.bodies(), all);
    assert_eq!(f.ok("history.put", json!({"url":"https://a.example/"}))["reason"], "paused");
    f.ok("memory.privacy.set", json!({"paused":false,"block":"docs.example"}));
    // What agents may not have any more stays in his file, through his edits and ours.
    add(&notes(&h), "- Uses Helix\n");
    f.bodies();
    f.ok("memory.put", json!({"body":"Lives in Lisbon"}));
    let text = fs::read_to_string(notes(&h)).unwrap();
    has!(text, "docs.example/start", "Refunds take 6 days", "Uses Helix", "Lives in Lisbon");
    assert_eq!(text.matches("docs.example/start").count(), 1);
    assert_eq!(f.ok("memory.doctor", json!({}))["private"], 1);
    // Only forgetting takes it out.
    f.ok("history.forget", json!({"domain":"docs.example"}));
    assert!(!fs::read_to_string(notes(&h)).unwrap().contains("docs.example/start"));
    f.ok("memory.drop", json!({"id":"web"}));
    assert!(!fs::read_to_string(notes(&h)).unwrap().contains("Refunds"));
}
#[test]
fn mem04_a_fact_an_agent_proposed_never_says_he_wrote_it() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    f.ok("memory.put", json!({"id":"a","body":"Likes blue","propose":true}));
    assert_eq!(f.ok("memory.accept", json!({"id":"a"}))["source"], "agent");
    f.ok("memory.put", json!({"id":"a","body":"Likes green"}));
    assert_eq!(f.ok("memory.get", json!({"id":"a"}))["source"], "agent");
}
#[test]
fn mem04_lines_he_writes_by_hand_are_kept_whole() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    f.ok("memory.put", json!({"body":"One"}));
    add(&notes(&h), "- Answers in Portuguese\n  when the mail is\n  in Portuguese\n\nA plain paragraph\nover two lines\n");
    assert_eq!(f.bodies(), ["A plain paragraph over two lines", "Answers in Portuguese when the mail is in Portuguese", "One"]);
}
#[test]
fn mem04_more_facts_than_chrome_takes_come_in_parts() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    for i in 0..30 {
        f.ok("memory.put", json!({"id":format!("m{i:03}"),"body":format!("{i} {}", "word ".repeat(12_000))}));
    }
    let mut seen = std::collections::BTreeSet::new();
    loop {
        let part = f.ok("memory.list", json!({"limit":1000,"offset":seen.len()}));
        assert!(part.to_string().len() < 1024 * 1024);
        let part = part.as_array().unwrap().clone();
        if part.is_empty() {
            break;
        }
        seen.extend(part.iter().map(|f| f["id"].to_string()));
    }
    assert_eq!(seen.len(), 30);
}

#[test]
fn mem03_a_look_before_forgetting_changes_nothing_and_is_exact() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    for (url, title) in [
        ("https://ny.example/trip", "New York trip"),
        ("https://rust.example/new", "New release of Rust"),
        ("https://york.example/", "York Minster"),
    ] {
        f.ok("history.put", json!({"url":url,"title":title,"text":format!("{title}. A page.")}));
    }
    f.ok("memory.put", json!({"id":"trip","body":"The new york trip is in May"}));
    f.ok("task.new", json!({"title":"Flights","text":"Book the New York trip","engine":"none"}));
    let folder = h.dir.join("his-notes");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("plan.md"), "# Plan\nThe New York trip").unwrap();
    f.ok("memory.vault.add", json!({"path":folder}));
    fs::create_dir(h.dir.join("backups")).unwrap();
    fs::write(h.dir.join("backups/1700000000.bloodline"), "x").unwrap();
    let before = fs::read(notes(&h)).unwrap();

    let look = f.ok("history.forget", json!({"query":"new york trip","preview":true}));
    assert_eq!(look["forgotten"], false);
    // All of the words, not any of them.
    assert_eq!([&look["history"], &look["memory"], &look["messages"]], [1, 1, 1]);
    assert_eq!(look["what"]["pages"][0]["url"], "https://ny.example/trip");
    assert_eq!(look["what"]["facts"][0]["body"], "The new york trip is in May");
    assert_eq!(look["what"]["chats"][0]["text"], "Book the New York trip");
    assert_eq!(look["stays"]["notes"], 1);
    assert_eq!(look["stays"]["backups"], json!(["1700000000.bloodline"]));
    assert_eq!(fs::read(notes(&h)).unwrap(), before);
    assert_eq!(f.ok("history.stats", json!({}))["total_history"], 3);
    assert_eq!(f.bodies().len(), 1);

    // Something new that matches: he hasn't seen it, so it isn't taken along.
    f.ok("history.put", json!({"url":"https://ny.example/more","title":"More for the New York trip"}));
    let arg = json!({"query":"new york trip","review":look["review"]});
    assert_eq!(f.code("history.forget", arg), "stale");
    let look = f.ok("history.forget", json!({"query":"new york trip","preview":true}));
    let done = f.ok("history.forget", json!({"query":"new york trip","review":look["review"]}));
    assert_eq!(done["forgotten"], true);
    assert_eq!([&done["history"], &done["memory"], &done["messages"]], [&look["history"], &look["memory"], &look["messages"]]);
    assert_eq!(f.ok("history.stats", json!({}))["total_history"], 2);
    assert!(folder.join("plan.md").exists());
}
#[test]
fn mem03_capitals_with_accents_are_forgotten_too() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    let t = f.ok("task.new", json!({"title":"Letter","text":"Write to ÉMILE ØRSTED","engine":"none"}));
    f.ok("history.forget", json!({"query":"émile ørsted"}));
    assert_eq!(f.ok("task.get", json!({"id":t["id"]}))["messages"], json!([]));
}
fn receipt(db: &Connection, id: &str, made: f64, request: Value, state: &str) {
    let row = rusqlite::params![id, made, request.to_string(), state];
    db.execute("INSERT INTO receipt(id,answer,source,made,request,state) VALUES(?1,'a','thread:x',?2,?3,?4)", row).unwrap();
}
#[test]
fn safe20_forgetting_a_site_does_not_open_the_way_to_send_twice() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    let db = Connection::open(h.dir.join("workspace.db")).unwrap();
    receipt(&db, "r1", 5.0, json!([["Address", "https://shop.example/pay"], ["Request.to", "ana@shop.example"]]), "unknown");
    drop(db);
    let look = f.ok("history.forget", json!({"domain":"shop.example","preview":true}));
    assert_eq!([&look["receipts"], &look["unsettled"]], [1, 1]);
    f.ok("history.forget", json!({"domain":"shop.example"}));
    let left = f.ok("receipt.list", json!({"state":"unknown"}));
    assert!(!left.to_string().contains("shop.example"));
    // What the guard before every send looks for: the address, now only as a hash of it.
    assert_eq!(left[0]["request"], json!([["Address", hash("https://shop.example/pay")]]));
}
fn hash(text: &str) -> String {
    let all =
        text.bytes().fold(0x6c62272e07bb014262b821756295c58d_u128, |h, b| (h ^ b as u128).wrapping_mul(0x0000000001000000000000000000013b));
    format!("{all:032x}")
}
#[test]
fn ask15_receipts_are_found_by_what_was_sent() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    let db = Connection::open(h.dir.join("workspace.db")).unwrap();
    for i in 0..240 {
        let to = if i == 7 { "Émile@example.com" } else { "ana@example.com" };
        receipt(&db, &format!("r{i}"), i as f64, json!([["Address", "https://mail.example/send"], ["Request.to", to]]), "sent");
    }
    drop(db);
    let found = f.ok("receipt.list", json!({"query":"émile"}));
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["id"], "r7");
}

#[test]
fn mem05_his_chrome_profiles_are_found_with_their_names_and_import_says_how_far_it_is() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    assert_eq!(f.ok("history.chrome", json!({})), json!([]));
    let chrome = h.dir.join(".config/google-chrome");
    for (dir, name) in [("Default", "Charles"), ("Profile 2", "Work")] {
        fs::create_dir_all(chrome.join(dir)).unwrap();
        let db = Connection::open(chrome.join(dir).join("History")).unwrap();
        db.execute_batch("CREATE TABLE urls(id INTEGER PRIMARY KEY,url TEXT,title TEXT,visit_count INTEGER,last_visit_time INTEGER,hidden INTEGER);CREATE TABLE visits(id INTEGER,url INTEGER);").unwrap();
        for i in 0..600 {
            db.execute(
                "INSERT INTO urls VALUES(?,?,?,1,13350000000000000,0)",
                rusqlite::params![i, format!("https://{}.example/{i}", name.to_lowercase()), name],
            )
            .unwrap();
        }
    }
    fs::create_dir(chrome.join("System Profile")).unwrap();
    let state = json!({"profile":{"info_cache":{"Default":{"name":"Charles","user_name":"x@example.com"},"Profile 2":{"name":"Work"},"Gone":{"name":"Gone"}}}});
    fs::write(chrome.join("Local State"), state.to_string()).unwrap();
    let mut found = f.ok("history.chrome", json!({}));
    found.as_array_mut().unwrap().sort_by_key(|p| p["name"].to_string());
    assert_eq!(found.as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect::<Vec<_>>(), ["Charles", "Work"]);
    assert!(!found.to_string().contains("x@example.com"));

    let watch = h.command(&["ws", "watch", "history"]).stdout(std::process::Stdio::piped()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let r = f.ok("history.import_chrome", json!({"profile":found[0]["path"]}));
    assert_eq!(r["imported_history"], 600);
    let mut watch = watch;
    let first = BufReader::new(watch.stdout.take().unwrap()).lines().next().unwrap().unwrap();
    let _ = watch.kill();
    let _ = watch.wait();
    let first: Value = serde_json::from_str(&first).unwrap();
    assert_eq!([&first["now"]["done"], &first["now"]["of"]], [600, 600]);
    assert!(f.ok("history.stats", json!({}))["imported_at"].as_f64().unwrap() > 1.0);
}

#[test]
fn kit01_skills_with_a_description_over_several_lines_are_there() {
    let h = Home::new(json!({}));
    let dir = h.dir.join(".claude/skills");
    for (name, head) in
        [("folded", ">-\n  Reads a page and\n  sums it up: short."), ("literal", "|\n  First line\n  second line\nlicense: MIT")]
    {
        fs::create_dir_all(dir.join(name)).unwrap();
        fs::write(dir.join(name).join("SKILL.md"), format!("---\nname: {name}\ndescription: {head}\n---\nDo it.\n")).unwrap();
    }
    let mut f = Front::new(&h);
    assert_eq!(f.ok("skill.get", json!({"name":"folded"}))["description"], "Reads a page and sums it up: short.");
    assert_eq!(f.ok("skill.get", json!({"name":"literal"}))["description"], "First line second line");
}
#[test]
fn kit19_he_sees_a_skill_before_it_is_installed_and_gets_the_one_he_saw() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    let src = h.dir.join("download/tidy-inbox");
    fs::create_dir_all(src.join("scripts")).unwrap();
    let text = "---\nname: tidy-inbox\ndescription: Sorts mail\nsites: ['*']\n---\nSort it.\n";
    fs::write(src.join("SKILL.md"), text).unwrap();
    fs::write(src.join("scripts/run.sh"), "echo one").unwrap();
    let look = f.ok("skill.install", json!({"source":src,"look":true}));
    assert_eq!(look["installed"], false);
    assert_eq!(look["skill"]["raw"], text);
    assert_eq!(look["files"], json!(["scripts/run.sh"]));
    assert_eq!(look["warnings"][0], "Matches every site.");
    assert_eq!(f.ok("skill.list", json!({"source":"bloodline"})), json!([]));
    // Not only the text: a script beside it counts as well.
    fs::write(src.join("scripts/run.sh"), "echo two").unwrap();
    assert_eq!(f.code("skill.install", json!({"source":src,"review":look["review"]})), "stale");
    let look = f.ok("skill.install", json!({"source":src,"look":true}));
    assert_eq!(f.ok("skill.install", json!({"source":src,"review":look["review"]}))["installed"], true);
    assert_eq!(fs::read_to_string(h.dir.join("skills/tidy-inbox/scripts/run.sh")).unwrap(), "echo two");
    // The next version: what would change.
    fs::write(src.join("SKILL.md"), text.replace("Sort it.", "Sort it well.")).unwrap();
    let look = f.ok("skill.install", json!({"source":src,"look":true}));
    has!(look["diff"], "-Sort it.", "+Sort it well.");
    // The same for one he edits.
    let v = f.ok("skill.validate", json!({"slug":"tidy-inbox","raw":text.replace("Sorts mail", "Sorts letters")}));
    has!(v["diff"], "-description: Sorts mail", "+description: Sorts letters");
}
#[test]
fn kit19_several_skills_in_one_place_are_named() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    let repo = h.dir.join("many");
    for name in ["alpha", "beta"] {
        fs::create_dir_all(repo.join("skills").join(name)).unwrap();
        fs::write(repo.join("skills").join(name).join("SKILL.md"), format!("---\nname: {name}\ndescription: D\n---\nDo it.\n")).unwrap();
    }
    let got = f.ask("skill.install", json!({"source":repo,"look":true}));
    has!(got["error"]["message"], "alpha, beta");
    assert_eq!(f.ok("skill.install", json!({"source":repo,"slug":"beta","look":true}))["slug"], "beta");
}
#[test]
fn plan05_the_preview_has_the_very_words_that_go_out() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    let blob = f.ok("blob.put", json!({"type":"text/plain","data":"VGhlIHBhZ2UncyB0ZXh0","last":true}));
    let data = json!({"attach":[{"kind":"tab","title":"Shop","url":"https://shop.example/","text":blob["id"]}]});
    let p = f.ok("engine.preview", json!({"engine":"claude","text":"What does it cost?","data":data}));
    has!(p["input"], "What does it cost?", "The page's text", "https://shop.example/");
}

#[test]
#[ignore = "opens windows of Chrome for some minutes, and needs node and git: cargo test --test know -- --ignored"]
fn the_pages_in_a_real_chrome() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/panel-know.mjs");
    let bin = std::env::var("BLOODLINE").unwrap_or(env!("CARGO_BIN_EXE_bloodline").into());
    assert!(std::process::Command::new("node").arg(script).env("BLOODLINE", bin).status().expect("node is needed").success());
}
