mod common;
use common::Home;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::time::Duration;

struct Front(BufReader<UnixStream>, VecDeque<Value>);

impl Front {
    fn open(h: &Home, engine: &str, body: &str) -> Self {
        let path = h.dir.join(engine);
        fs::write(&path, format!("#!/usr/bin/python3\n{body}")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        let other = h.dir.join("other");
        let dir = h.dir.join(".local/state/omarchy/agents/accounts");
        fs::create_dir_all(&dir).unwrap();
        let accounts = json!({"accounts":[{"id":"main","accountId":"one","primary":true},{"id":"side","accountId":"two","home":other}]});
        fs::write(dir.join(format!("{engine}.json")), accounts.to_string()).unwrap();
        assert!(
            h.command(&["ws", "task.list"])
                .env("HOME", &h.dir)
                .env("PATH", format!("{}:/usr/bin:/bin", h.dir.display()))
                .output()
                .unwrap()
                .status
                .success()
        );
        let link = UnixStream::connect(h.dir.join("bloodline.front")).unwrap();
        link.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut f = Self(BufReader::new(link), VecDeque::new());
        for id in [engine.to_string(), format!("{engine}@side")] {
            f.call("engine.enable", json!({"id":id}));
        }
        f.call("watch", json!({"scopes":["task:*"]}));
        f
    }

    fn next(&mut self) -> Value {
        self.1.pop_front().unwrap_or_else(|| self.read())
    }

    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.0.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn call(&mut self, op: &str, arg: Value) -> Value {
        writeln!(self.0.get_mut(), "{}", json!({"id":1,"op":op,"arg":arg})).unwrap();
        loop {
            let v = self.read();
            if v["id"] == 1 {
                assert!(v.get("ok").is_some(), "{op}: {v}");
                return v["ok"].clone();
            }
            // A fast reply can reach the watch before task.new returns.
            self.1.push_back(v);
        }
    }

    fn answer(&mut self, id: &Value) -> Value {
        let mut answer = None;
        loop {
            let v = self.next();
            if v["scope"] != format!("task:{}", id.as_str().unwrap()) {
                continue;
            }
            if v["kind"] == "message" && v["now"]["role"] == "agent" && v["now"]["state"] == "done" {
                answer = Some(v["now"].clone());
            }
            if v["kind"] == "task" && &v["id"] == id {
                let t = &v["now"];
                assert_ne!(t["state"], "failed", "{t}");
                // A routine also publishes a task summary before its final message.
                if t["state"] == "done"
                    && let Some(message) = answer
                {
                    return message;
                }
            }
        }
    }
}

fn fixture(engine: &str) -> &'static str {
    let name = format!("const {}: &str = r#\"", engine.to_uppercase());
    include_str!("engines.rs").split_once(&name).unwrap().1.split_once("\"#;").unwrap().0
}

#[test]
fn keep_the_recent_conversation_of_each_plan_separate() {
    for engine in ["claude", "codex"] {
        let h = Home::new(json!({}));
        let body = fixture(engine).replace("for ch in q:", "q=str(os.getpid())\n        for ch in q:");
        let mut f = Front::open(&h, engine, &body);
        let a = f.call("task.new", json!({"engine":engine,"text":"First"}))["id"].take();
        let first = f.answer(&a);
        let b = f.call("task.new", json!({"engine":format!("{engine}@side"),"text":"Second"}))["id"].take();
        let second = f.answer(&b);
        assert_ne!(first["text"], second["text"]);
        for (id, old) in [(a, first), (b, second)] {
            f.call("task.send", json!({"id":id,"text":"More"}));
            let next = f.answer(&id);
            assert_eq!(next["data"]["session"], old["data"]["session"]);
            assert_eq!(next["text"], old["text"], "{engine} restarted");
        }
    }
}

#[test]
fn a_new_claude_process_cannot_reactivate_the_old_tool_scope() {
    let h = Home::new(json!({}));
    let body = fixture("claude").replace(
        "for ch in q:",
        r#"cfg=json.loads(sys.argv[sys.argv.index('--mcp-config')+1])
        key=cfg['mcpServers']['bloodline']['env']['BLOODLINE_SCOPE']
        path=os.path.expanduser('~/first-scope')
        q='old' if os.path.exists(path) and open(path).read()==key else 'fresh'
        open(path,'w').write(key)
        for ch in q:"#,
    );
    let mut f = Front::open(&h, "claude", &body);
    let id = f.call("task.new", json!({"engine":"claude","access":"read","text":"First"}))["id"].take();
    f.answer(&id);
    f.call("task.set", json!({"id":id,"access":"guard"}));
    f.call("task.send", json!({"id":id,"text":"Next"}));
    assert_eq!(f.answer(&id)["text"], "fresh");
}

#[test]
fn read_only_routine_keeps_the_chosen_model_but_drops_write_tools() {
    for engine in ["claude", "codex"] {
        let h = Home::new(json!({}));
        let body = if engine == "claude" {
            fixture(engine).replace(
                "        for ch in q:",
                r#"        assert sys.argv[sys.argv.index('--model')+1]=='sonnet'
        m=json.loads(sys.argv[sys.argv.index('--mcp-config')+1])['mcpServers']['bloodline']
        for ch in q:"#,
            )
        } else {
            fixture(engine)
                .replace(
                    "        n+=1",
                    r#"        assert p['model']=='other'
        proxy=p['config']['mcp_servers']['bloodline_task']
        n+=1"#,
                )
                .replace("        for ch in q:", "        m=proxy\n        for ch in q:")
        }
        .replace(
            "        for ch in q:",
            r#"        import subprocess
        msg=json.dumps(dict(id=1,method='tools/list'))+'\n'
        r=subprocess.check_output([m['command']]+m['args'],env=m['env'],input=msg,text=True)
        q=','.join(sorted(t['name'] for t in json.loads(r)['result']['tools']))
        for ch in q:"#,
        );
        let mut f = Front::open(&h, engine, &body);
        let model = if engine == "claude" { "sonnet" } else { "other" };
        let routine = f.call(
            "routine.put",
            json!({"engine":engine,"model":model,"plan_ok":true,"access":"read",
            "instructions":"Is eight even?","name":"Small check","enabled":false,"schedule":"every day at 8:00"}),
        );
        for _ in 0..2 {
            let run = f.call("routine.run", json!({"id":routine["id"]}));
            let answer = f.answer(&run["task"]);
            assert_eq!(answer["data"]["requested"], model);
            assert_eq!(answer["text"], "ask,read");
        }
    }
}

#[test]
fn the_first_live_add_has_visible_text() {
    for engine in ["claude", "codex"] {
        let h = Home::new(json!({}));
        let body = fixture(engine).replace("for ch in q:", "for ch in [' \\n', 'Lime']:");
        let mut f = Front::open(&h, engine, &body);
        let id = f.call("task.new", json!({"engine":engine,"text":" \nLime"}))["id"].take();
        loop {
            let v = f.next();
            if let Some(add) = v["live"]["add"].as_str() {
                assert_eq!(add, " \nLime");
                break;
            }
        }
        assert_eq!(f.answer(&id)["text"], " \nLime");
    }
}

#[test]
fn a_reply_before_the_panel_subscribes_is_in_the_first_snapshot() {
    for engine in ["claude", "codex"] {
        let h = Home::new(json!({}));
        let body = fixture(engine)
            .replace("for ch in q:", "for ch in [q]:")
            .replace("if q.startswith('slow'): __import__('time').sleep(1.4)", "continue");
        let mut f = Front::open(&h, engine, &body);
        f.call("watch", json!({"scopes":["tasks"]}));
        let id = f.call("task.new", json!({"engine":engine,"text":"Lime"}))["id"].take();
        while f.next()["now"]["line"] != "Writing" {}
        f.call("watch", json!({"scopes":[format!("task:{}",id.as_str().unwrap())]}));
        let reply = f.call("task.get", json!({"id":id}));
        assert_eq!(reply["messages"][1]["state"], "partial");
        assert_eq!(reply["messages"][1]["text"], "Lime");
        f.call("task.stop", json!({"id":id}));
    }
}

#[test]
fn an_open_stream_does_not_publish_a_claim_after_a_refused_press() {
    let h = Home::new(json!({}));
    let body = fixture("claude").replace(
        "        if q.startswith('slow'): __import__('time').sleep(1.4)",
        r#"        # Wait until the first delta has reached the daemon.
        send(type='control_request', request_id='before',request=dict(subtype='can_use_tool',tool_name='mcp__bloodline__ask',input={}))
        assert json.loads(sys.stdin.readline())['response']['response']['behavior']=='allow'
        import subprocess
        m=json.loads(sys.argv[sys.argv.index('--mcp-config')+1])['mcpServers']['bloodline']
        msg=json.dumps(dict(id=1,method='tools/call',params=dict(name='press',arguments=dict(button='Send'))))+'\n'
        with subprocess.Popen([m['command']]+m['args'],env=m['env'],stdin=-1,stdout=-1,text=True) as p:
            p.stdin.write(msg); p.stdin.flush()
            assert json.loads(p.stdout.readline())['result']['isError']
        q='Sent'"#,
    );
    let mut f = Front::open(&h, "claude", &body);
    f.call("task.new", json!({"engine":"claude","text":"Checking","access":"read"}));
    let mut saw_text = false;
    loop {
        let v = f.next();
        if let Some(add) = v["live"]["add"].as_str() {
            saw_text = true;
            assert!(!add.contains("Sent"));
        }
        let m = &v["now"];
        if m["state"] == "partial" {
            assert_ne!(m["text"], "Sent");
        }
        if m["state"] == "failed" {
            assert!(saw_text);
            assert!(m["line"].as_str().unwrap().contains("Not sent"), "{m}");
            break;
        }
    }
}
