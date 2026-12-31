//! Every store that has come since the panel: each is filled with one word, he has the word forgotten, and nothing on the disk has it.
mod common;
use common::Home;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::{fs, time::Duration};

const WORD: &str = "zanzibar";
fn ws(h: &Home, op: &str, arg: Value) -> Value {
    let out = h.command(&["ws", op, &arg.to_string()]).output().unwrap();
    assert!(out.status.success(), "{op}: {}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}
fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64()
}
fn fill(h: &Home) {
    ws(h, "margin.put", json!({"id":"m1","url":"https://a.example/1","quote":"The boat to Zanzibar leaves."}));
    ws(h, "margin.put", json!({"id":"m2","url":"https://a.example/2","quote":"It leaves at nine.","before":"To Zanzibar. ","note":"x"}));
    ws(h, "margin.put", json!({"id":"m3","url":"https://zanzibar.example/","title":"A page","quote":"Beaches."}));
    ws(
        h,
        "tide.save",
        json!({"document":"1","seen":now(),"url":"https://a.example/3","title":"Travel","text":"All of Zanzibar","x":0,"y":0,"pages":0}),
    );
    ws(h, "calm.sync", json!({"sites":{"zanzibar.example":{"what":"off","at":now()},"":{"what":"no","at":now()}}}));
    let change = |site: &str, css: &str| json!({"kind":"change of a site","site":site,"name":"Hide it","css":css,"steps":[]}).to_string();
    ws(h, "bend.add", json!({"text":change("zanzibar.example", ".a{display:none}")}));
    ws(h, "bend.add", json!({"text":change("b.example", ".zanzibar{display:none}")}));
    ws(h, "show.save", json!({"name":"trip","url":"https://a.example/trip","steps":[{"kind":"submit","label":"Book Zanzibar"}]}));
    let db = Connection::open(h.dir.join("workspace.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db.execute_batch(
        r#"INSERT INTO sheet(id,record,state,made,changed) VALUES('s1','{"title":"Zanzibar hotels"}','done',unixepoch(),unixepoch());
        INSERT INTO sheet_row VALUES('r1','s1',1,'{"name":"Zanzibar Palace"}');
        INSERT INTO task(id,title,state,line,source,made,changed) VALUES('t1','Video: Zanzibar','done','','page:reel',unixepoch(),unixepoch()),
            ('t2','Hotels','done','Booked','user',unixepoch(),unixepoch());
        INSERT INTO message(task,at,role,state,text,data) VALUES('t1',unixepoch(),'user','done','What about zanzibar?','{"kind":"reel"}');
        INSERT INTO tape(id,task,message,kind,label,value,url,signed) VALUES(unixepoch()*1000000,'t2',1,'fill','To','Zanzibar','https://a.example/',0);
        INSERT INTO tape_picture VALUES('p1','t2',unixepoch(),9,'https://a.example/',0,'{}');
        INSERT INTO tape_rule VALUES('f0','zanzibar.example','click','Book');"#,
    )
    .unwrap();
    fs::create_dir_all(h.dir.join("tape")).unwrap();
    fs::write(h.dir.join("tape/p1"), "zanzibar").unwrap();
}
fn files(dir: &Path, all: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        if e.file_type().unwrap().is_dir() { files(&e.path(), all) } else { all.push(e.path()) }
    }
}
/// The files that still have the word, once the daemon has let go of them.
fn left(h: &Home) -> Vec<PathBuf> {
    h.command(&["stop", "--force"]).output().unwrap();
    let mut all = vec![];
    files(&h.dir, &mut all);
    let has = |p: &PathBuf| fs::read(p).is_ok_and(|b| String::from_utf8_lossy(&b).to_lowercase().contains(WORD));
    all.into_iter().filter(has).collect()
}
fn count(h: &Home, table: &str) -> i64 {
    let db = Connection::open(h.dir.join("workspace.db")).unwrap();
    db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

#[test]
fn a_word_he_had_forgotten_is_nowhere_on_the_disk() {
    let h = Home::new(json!({}));
    fill(&h);
    let shown = ws(&h, "history.forget", json!({"query":WORD,"preview":true}));
    let facts = shown["what"]["facts"].to_string();
    for title in ["A mark", "A change of a site", "A choice for a site"] {
        assert!(facts.contains(title), "he reads before what goes: {title} in {facts}")
    }
    ws(&h, "history.forget", json!({"query":WORD,"review":shown["review"]}));
    assert_eq!(
        ws(&h, "calm.sync", json!({}))["sites"].as_object().unwrap().keys().collect::<Vec<_>>(),
        [""],
        "what holds everywhere stays"
    );
    // Another Chrome was away, and has what it had.
    let late = json!({"id":"m9","url":"https://a.example/4","quote":"Zanzibar's harbour","made":now() - 60.});
    let out = h.command(&["ws", "margin.put", &late.to_string()]).output().unwrap();
    assert!(!out.status.success());
    ws(&h, "calm.sync", json!({"sites":{"zanzibar.example":{"what":"off","at":now() - 60.}}}));
    ws(&h, "margin.put", json!({"id":"m8","url":"https://a.example/4","quote":"Another harbour","made":now() - 60.}));
    assert_eq!(left(&h), Vec::<PathBuf>::new());
    // What is stored packed can't be seen that way.
    assert_eq!(["tide", "sheet", "sheet_page", "show_job", "margin_mark"].map(|t| count(&h, t)), [0, 0, 0, 0, 1]);
}
#[test]
fn all_of_it_is_all_of_it() {
    let h = Home::new(json!({}));
    fill(&h);
    ws(&h, "history.forget", json!({"all":true,"include_chats":true}));
    let late = json!({"id":"m9","url":"https://a.example/4","quote":"Made before","made":now() - 60.});
    assert!(!h.command(&["ws", "margin.put", &late.to_string()]).output().unwrap().status.success());
    h.command(&["stop", "--force"]).output().unwrap();
    // The names of his tasks and his recorded jobs stay: he made those.
    let tables = ["margin_mark", "margin_page", "tide", "bend", "tape", "tape_picture", "sheet", "message"].map(|t| (t, count(&h, t)));
    assert_eq!(tables.iter().filter(|t| t.1 > 0).collect::<Vec<_>>(), Vec::<&(&str, i64)>::new());
    assert_eq!(count(&h, "calm"), 1, "what holds everywhere");
    assert_eq!(count(&h, "event WHERE id LIKE 'http%'"), 0, "no list of addresses");
}
