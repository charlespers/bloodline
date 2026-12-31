//! What the first page of his browser asks the daemon for. The page itself is tested in home.mjs, which needs a real Chrome.
mod common;
use common::Home;
use rusqlite::Connection;
use serde_json::{Value, json};

fn ws(h: &Home, op: &str, arg: Value) -> Value {
    serde_json::from_slice(&h.command(&["ws", op, &arg.to_string()]).output().unwrap().stdout).unwrap_or_default()
}
fn names(v: &Value) -> Vec<&str> {
    v.as_array().unwrap().iter().map(|t| t["title"].as_str().unwrap()).collect()
}

#[test]
fn it_tells_what_waits_and_what_ended_and_nothing_twice() {
    let h = Home::new(json!({}));
    ws(&h, "task.list", json!({}));
    let db = Connection::open(h.dir.join("workspace.db")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    db.execute_batch(
        r#"INSERT INTO task(id,title,state,line,source,made,changed,seen) VALUES
            ('new','Ended','done','The result','user',1,unixepoch()-60,0),
            ('read','Read already','done','','user',1,unixepoch()-60,unixepoch()),
            ('old','Ended last month','done','','user',1,unixepoch()-40*86400,0),
            ('agents','For another agent','done','','agent:x',1,unixepoch()-60,0),
            ('asks','Asks him','asking','','user',1,unixepoch()-60,0),
            ('stopped','He stopped it','stopped','Stopped','user',1,unixepoch()-60,0),
            ('no','He said no','failed','You said no. Nothing was sent','user',1,unixepoch()-60,0),
            ('failed','Went wrong','failed','Signed out','user',1,unixepoch()-60,0),
            ('run','The run of a routine','failed','Offline','routine:r',1,unixepoch()-60,0);
        INSERT INTO routine(id,name,instructions,consecutive_failures,last_run,made,changed) VALUES('r','Prices','x',2,unixepoch()-60,1,1);
        INSERT INTO routine_run(id,routine,slot_key,reason,status,error,started) VALUES('x','r','1','time','failed','No answer from the shop',1);
        INSERT INTO ask(id,source,task,made,hash,body) VALUES('q','task:asks','asks',unixepoch(),'h','{"title":"Which one?"}'),
            ('late','thread:77',NULL,unixepoch()-99,'h','{"title":"Can wait","default":{"choice":"a","at":9999999999}}');
        INSERT INTO agent(id,title,folder,state,line,since,changed) VALUES('claude:77','In a terminal','/x','done','Tests pass',1,unixepoch()-30);
        INSERT INTO project(id,name,folder,made) VALUES('p','Shop','/x',1),('gone','Old one',NULL,1);
        UPDATE project SET archived=1 WHERE id='gone';"#,
    )
    .unwrap();
    let all = ws(&h, "home.get", json!({}));
    let mut waits = names(&all["waits"]);
    assert_eq!(waits[..2], ["Which one?", "Can wait"], "what answers itself comes after what holds an agent up");
    waits[2..].sort();
    assert_eq!(waits[2..], ["Prices", "Went wrong"]);
    assert_eq!((&all["waits"][0]["line"], &all["waits"][1]["line"]), (&json!("Asks him"), &json!("In a terminal")));
    assert!(all["waits"].to_string().contains("Failed. No answer from the shop"));
    assert_eq!(names(&all["done"]), ["In a terminal", "Ended"]);
    assert_eq!(all["projects"], json!([{"id":"p","name":"Shop","working":0}]));
    assert_eq!(all["plan"], Value::Null);

    // Read up to what he saw. What ends after that is new.
    let items: Vec<_> = all["done"].as_array().unwrap().iter().map(|t| json!([t["id"], t["at"]])).collect();
    ws(&h, "home.seen", json!({ "items": items }));
    assert_eq!(ws(&h, "home.get", json!({}))["done"], json!([]));
    db.execute_batch("UPDATE agent SET changed=unixepoch()+1").unwrap();
    assert_eq!(names(&ws(&h, "home.get", json!({}))["done"]), ["In a terminal"]);
    ws(&h, "home.seen", json!({ "items": [["new", 0]], "undo": true }));
    assert_eq!(names(&ws(&h, "home.get", json!({}))["done"]), ["In a terminal", "Ended"]);
}
