#![cfg(target_os = "linux")]
mod common;
use common::Home;
use serde_json::{Value, json};

#[test]
fn the_picture_stays_only_in_the_task_that_was_picked() {
    let h = Home::new(json!({}));
    let ws = |op: &str, arg: Value| -> Value {
        let out = h.command(&["ws", op, &arg.to_string()]).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let task = ws("task.new", json!({"title":"Look"}));
    let put = || ws("blob.put", json!({"type":"image/png","name":"Screen","data":"iVBORw0KGgo=","last":true}))["id"].clone();
    let blob = put();
    let path = |blob: &Value| h.dir.join("blobs").join(blob.as_str().unwrap());
    let discard = |blob: &Value| ws("screen.attach", json!({"blob":blob,"discard":true}));
    let args = json!({"task":task["id"],"blob":blob,"key":"once"});
    let note = ws("screen.attach", args.clone());
    assert_eq!(ws("screen.attach", args), note);
    discard(&blob);
    let cancel = put();
    discard(&cancel);
    assert!(!path(&cancel).exists());
    h.cli("", &["stop"]);
    assert!(path(&blob).exists());
    let got = ws("task.get", json!({"id":task["id"]}));
    assert_eq!(got["task"]["state"], "idle");
    assert_eq!(got["messages"].as_array().unwrap().len(), 1);
    let m = &got["messages"][0];
    assert_eq!(m["role"], "note");
    assert_eq!(m["data"]["pictures"][0]["blob"], blob);
    assert_eq!(ws("blob.get", json!({"id":blob}))["data"], "iVBORw0KGgo=");
}
