//! Tabs that were put away: what is kept of them, what isn't, and how it goes. What Chrome does is in tide.mjs.
mod common;
use common::Home;
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

const URL: &str = "https://read.example/story";
fn ws(h: &Home, op: &str, arg: Value) -> Option<Value> {
    let out = h.command(&["ws", op, &arg.to_string()]).output().unwrap();
    out.status.success().then(|| serde_json::from_slice(&out.stdout).unwrap())
}
/// One tab, as the worker sends it, with some of it changed.
fn tab(change: Value) -> Value {
    let seen = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64();
    let mut copy = json!({"document":"1","seen":seen,"url":URL,"title":"The sea","text":"Deep water","x":1,"y":1200,"pages":0});
    copy.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
    copy
}
fn found(h: &Home, words: &str) -> Vec<String> {
    let all = ws(h, "memory.search", json!({"query":words,"only":"shelf"})).unwrap();
    all["hits"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap().into()).collect()
}

#[test]
fn a_tab_is_kept_once_found_by_its_words_and_forgotten() {
    let h = Home::new(json!({}));
    for change in [
        json!({"url":format!("{URL}?token=x")}),
        json!({"url":"javascript:alert()"}),
        json!({"text":"password: sample"}),
        json!({"pages":1}),
    ] {
        assert!(ws(&h, "tide.save", tab(change.clone())).is_none(), "{change}");
    }
    ws(&h, "memory.privacy.set", json!({"paused":true}));
    assert!(ws(&h, "tide.save", tab(json!({}))).is_none(), "he paused all recording");
    ws(&h, "memory.privacy.set", json!({"paused":false}));
    // Sent again after a lost answer, it is there once.
    let copy = tab(json!({}));
    let one = ws(&h, "tide.save", copy.clone()).unwrap();
    assert_eq!(ws(&h, "tide.save", copy.clone()).unwrap(), one);
    assert_eq!(found(&h, "deep").len(), 1);
    assert_eq!(ws(&h, "tide.get", one.clone()).unwrap(), json!({"url":URL,"text":"Deep water","x":1.0,"y":1200.0}));
    ws(&h, "memory.rebuild", json!({}));
    assert_eq!(found(&h, "deep").len(), 1, "also when the index is made anew");
    // It is no page of his history that an agent may search.
    ws(&h, "history.put", json!({"url":URL,"text":"Today"}));
    assert!(!ws(&h, "history.search", json!({"query":"deep"})).unwrap().to_string().contains("shelf"));
    ws(&h, "history.forget", json!({"query":"deep"}));
    assert!(ws(&h, "tide.get", one).is_none() && ws(&h, "tide.save", copy).is_none(), "and it doesn't come back");
}
#[test]
fn a_page_he_leaves_every_day_does_not_fill_the_disk() {
    let h = Home::new(json!({}));
    let save = |day: usize, text: &str| ws(&h, "tide.save", tab(json!({"document":day.to_string(),"text":text,"y":day}))).unwrap();
    for day in 0..4 {
        save(day, "The same words");
    }
    let [last] = &found(&h, "words")[..] else { panic!("once") };
    assert_eq!(ws(&h, "tide.get", json!({"id":last})).unwrap()["y"], 3.0, "at the newest place");
    for day in 4..9 {
        save(day, &format!("Other words {day}"));
    }
    assert_eq!(found(&h, "words").len(), 3);
    ws(&h, "tide.save", tab(json!({"url":"https://read.example/other"})));
    assert_eq!(found(&h, "").len(), 4);
}
