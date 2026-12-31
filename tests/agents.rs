mod common;
use common::Home;
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Child, Stdio};
use std::{fs, thread, time::Duration};

fn ws(h: &Home, op: &str, arg: Value) -> Value {
    let out = h.command(&["ws", op, &arg.to_string()]).output().unwrap();
    assert!(out.status.success(), "{op}: {}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}
fn hook(h: &Home, agent: &str, mut event: Value) -> Child {
    event["session_id"] = json!("demo");
    event["cwd"] = json!(h.dir);
    let mut child = h.command(&["hook", agent]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(event.to_string().as_bytes()).unwrap();
    child
}
fn permission() -> Value {
    json!({"hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"pwd","description":"Look here"}})
}
fn wait(h: &Home, n: usize) -> Value {
    for _ in 0..150 {
        let q = ws(h, "ask.list", json!({}));
        if q.as_array().unwrap().len() == n {
            return q;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("expected {n} open questions")
}
fn answer(h: &Home, q: &Value, key: &str) {
    ws(h, "ask.answer", json!({"id":q["id"],"hash":q["hash"],"choice":key}));
}
#[test]
fn permissions_need_a_live_hook_and_an_explicit_answer() {
    let h = Home::new(json!({}));
    wait(&h, 0);
    for (vendor, key, result) in [("claude", "no", "deny"), ("codex", "yes", "allow")] {
        let child = hook(&h, vendor, permission());
        let q = &wait(&h, 1)[0];
        assert_eq!(q["kind"], "act");
        assert_eq!(q["source"], format!("{vendor}:demo"));
        assert!(q["default"].is_null());
        assert!(q["facts"].to_string().contains("pwd"));
        answer(&h, q, key);
        let got: Value = serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap();
        assert_eq!(got, json!({"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":result}}}));
    }
    let mut child = hook(&h, "codex", permission());
    wait(&h, 1);
    child.kill().unwrap();
    child.wait().unwrap();
    wait(&h, 0);
    let child = hook(&h, "claude", permission());
    wait(&h, 1);
    h.cli("", &["stop", "--force"]);
    assert!(child.wait_with_output().unwrap().stdout.is_empty());
    wait(&h, 0);
}
#[test]
fn claude_questions_are_open_together() {
    let h = Home::new(json!({}));
    wait(&h, 0);
    let questions =
        json!([{"question":"Where?","options":[{"label":"Here"},{"label":"There"}]},{"question":"When?","options":[{"label":"Now"}]}]);
    let child =
        hook(&h, "claude", json!({"hook_event_name":"PreToolUse","tool_name":"AskUserQuestion","tool_input":{"questions":questions}}));
    for q in wait(&h, 2).as_array().unwrap().iter().rev() {
        assert_eq!(q["kind"], "question");
        answer(&h, q, q["choices"][0]["key"].as_str().unwrap());
    }
    let got: Value = serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap();
    assert_eq!(got["hookSpecificOutput"]["updatedInput"], json!({"questions":questions,"answers":{"When?":"Now","Where?":"Here"}}));
}
#[test]
fn quiet_without_daemon_or_inside_t3() {
    let h = Home::new(json!({}));
    let out = hook(&h, "codex", permission()).wait_with_output().unwrap();
    assert!(out.status.success() && out.stdout.is_empty());
    assert!(!h.dir.join("bloodline.front").exists());
    wait(&h, 0);
    for (vendor, var, value) in [("claude", "T3CODE_THREAD_ID", "t"), ("codex", "CODEX_INTERNAL_ORIGINATOR_OVERRIDE", "T3 Code")] {
        let mut child = h.command(&["hook", vendor]).env(var, value).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut event = permission();
        event["session_id"] = json!("demo");
        child.stdin.take().unwrap().write_all(event.to_string().as_bytes()).unwrap();
        assert!(child.wait_with_output().unwrap().stdout.is_empty());
    }
    assert_eq!(list(&h), json!([]));
    wait(&h, 0);
}
#[test]
fn preview_and_merge_only_our_entries() {
    let h = Home::new(json!({}));
    let claude = h.dir.join(".claude/settings.json");
    let codex = h.dir.join(".codex/hooks.json");
    fs::create_dir(claude.parent().unwrap()).unwrap();
    fs::create_dir(codex.parent().unwrap()).unwrap();
    let text = r#"{"zoom":1,"hooks":{"Stop":[{"hooks":[{"type":"command","command":"other"}]}]},"keep":true}"#;
    let before: Value = serde_json::from_str(text).unwrap();
    fs::write(&claude, text).unwrap();
    let change = |args: &[&str]| h.command(args).env("HOME", &h.dir).output().unwrap();
    assert!(change(&["hooks", "add"]).status.success());
    assert!(!codex.exists());
    for _ in 0..2 {
        assert!(change(&["hooks", "add", "--yes"]).status.success());
    }
    let read = |path: &std::path::Path| serde_json::from_slice::<Value>(&fs::read(path).unwrap()).unwrap();
    assert_eq!(read(&claude)["hooks"]["Stop"].as_array().unwrap().len(), 3, "his own, ours, and the one that rests");
    assert!(read(&codex)["hooks"]["PermissionRequest"].is_array());
    assert!(fs::read_to_string(&claude).unwrap().starts_with("{\n  \"zoom\""), "the user's own order stays");
    // Another account has a folder of its own. A file that is a link to the first one's is done already.
    let root = h.dir.join(".local/state/omarchy/agents/accounts");
    let mut own = vec![];
    for (tool, file) in [("claude", &claude), ("codex", &codex)] {
        let side = root.join(tool).join("side");
        fs::create_dir_all(&side).unwrap();
        let list = json!([{"id":"main","home":"","primary":true,"accountId":"a"},{"id":"side","home":side,"accountId":"b"}]);
        fs::write(root.join(format!("{tool}.json")), json!({"active":"side","accounts":list}).to_string()).unwrap();
        own.push(side.join(file.file_name().unwrap()));
    }
    std::os::unix::fs::symlink(&claude, &own[0]).unwrap();
    assert!(change(&["hooks", "add", "--yes"]).status.success());
    assert!(own[0].is_symlink());
    assert!(read(&own[1])["hooks"]["PermissionRequest"].is_array());
    assert!(change(&["hooks", "remove", "--yes"]).status.success());
    assert_eq!(read(&claude), before);
    assert_eq!(read(&own[1]), json!({}));
    fs::write(&codex, "not json").unwrap();
    assert!(!change(&["hooks", "add", "--yes"]).status.success());
    assert_eq!(read(&claude), before);
}

#[test]
#[ignore = "waits for the real terminal deadline"]
fn no_answer_means_normal_prompt() {
    let h = Home::new(json!({}));
    wait(&h, 0);
    let child = hook(&h, "codex", permission());
    wait(&h, 1);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success() && out.stdout.is_empty());
    wait(&h, 0);
    assert_eq!(list(&h)[0]["state"], "asking");
}
fn signal(h: &Home, event: Value) {
    let out = hook(h, "claude", event).wait_with_output().unwrap();
    assert!(out.status.success() && out.stdout.is_empty());
}
fn list(h: &Home) -> Value {
    ws(h, "thread.list", json!({}))
}
#[test]
fn status_follows_the_turn_across_restarts() {
    let h = Home::new(json!({}));
    assert_eq!(list(&h), json!([]));
    signal(&h, json!({"hook_event_name":"SessionStart"}));
    assert_eq!(list(&h)[0]["state"], "idle");
    signal(&h, json!({"hook_event_name":"UserPromptSubmit","prompt":"Compare prices\nmore details"}));
    signal(&h, json!({"hook_event_name":"PreToolUse","tool_name":"Read","tool_input":{"file_path":"prices.csv"}}));
    let row = &list(&h)[0];
    assert_eq!(row["title"], "Compare prices");
    assert_eq!(row["state"], "working");
    assert!(row["line"].as_str().unwrap().contains("prices.csv"));
    let child = hook(&h, "claude", permission());
    let q = &wait(&h, 1)[0];
    let row = &list(&h)[0];
    assert_eq!(row["state"], "asking");
    assert_eq!(row["asks"], json!([q["id"]]));
    answer(&h, q, "no");
    child.wait_with_output().unwrap();
    assert_eq!(list(&h)[0]["asks"], json!([]));
    signal(&h, json!({"hook_event_name":"Stop","last_assistant_message":"All done.\nNext."}));
    h.cli("", &["stop", "--force"]);
    let row = &list(&h)[0];
    assert_eq!(row["line"], "All done.");
    assert_eq!(row["state"], "done");
    assert_eq!(row["folder"], h.dir.to_str().unwrap());
    assert!(row["since"].is_number());
}

#[test]
fn t3_answers_the_exact_live_request_and_withdraws_remote_answers() {
    use std::io::Read;
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt;
    use tungstenite::Message;
    let h = Home::new(json!({}));
    let secret = h.dir.join("secret-tool");
    fs::write(&secret, "#!/bin/sh\necho test-only\n").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o700)).unwrap();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let connect = |version: &str| {
        let mut client = h
            .command(&["ws", "t3.connect", &json!({"port":port}).to_string()])
            .env("PATH", format!("{}:{}", h.dir.display(), std::env::var("PATH").unwrap()))
            .spawn()
            .unwrap();
        server.set_nonblocking(true).unwrap();
        for _ in 0..200 {
            if let Ok((mut stream, _)) = server.accept() {
                assert!(stream.read(&mut [0u8; 2048]).unwrap() > 0);
                let body = json!({"serverVersion":version,"orchestrationProtocolVersion":2,"environmentId":"local"}).to_string();
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
                break;
            }
            if client.try_wait().unwrap().is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(client.wait().unwrap().success());
        let mut socket = None;
        for _ in 0..200 {
            if let Ok((stream, _)) = server.accept() {
                stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                socket = Some(tungstenite::accept(stream).unwrap());
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let mut socket = socket.expect("websocket");
        let req: Value = serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(req["tag"], "orchestration.subscribeShell");
        let thread =
            json!({"id":"abc","projectId":"p","title":"Test","status":"waiting","pendingRuntimeRequest":{"id":"a","kind":"command"}});
        let snapshot = json!({"kind":"snapshot","snapshot":{"projects":[{"id":"p","workspaceRoot":"/project"}],"threads":[thread]}});
        socket.send(Message::text(json!({"_tag":"Chunk","requestId":req["id"],"values":[snapshot]}).to_string())).unwrap();
        (socket, req["id"].clone())
    };
    let (mut socket, id) = connect("0.1.18");
    let request = loop {
        let r: Value = serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
        if r["_tag"] == "Request" {
            break r;
        }
    };
    assert_eq!(request["tag"], "orchestration.getThreadProjection");
    let projection = json!({"thread":{"id":"abc"},"runtimeRequests":[
        {"id":"a","kind":"command","status":"pending","responseCapability":{"type":"live"}},
        {"id":"c","kind":"command","status":"pending","responseCapability":{"type":"live"}},
        {"id":"b","kind":"user_input","status":"pending","responseCapability":{"type":"live"}}],
        "turnItems":[{"type":"approval_request","requestId":"a","requestKind":"command","prompt":"Run pwd?"},
        {"type":"approval_request","requestId":"c","requestKind":"command","prompt":"Run ls?"},
        {"type":"user_input_request","requestId":"b","questions":[{"id":"q","question":"Where?","options":[]}]}]});
    socket
        .send(Message::text(json!({"_tag":"Exit","requestId":request["id"],"exit":{"_tag":"Success","value":projection}}).to_string()))
        .unwrap();
    let cards = wait(&h, 3);
    let approve = cards.as_array().unwrap().iter().find(|q| q["kind"] == "act" && q["words"] == "Run pwd?").unwrap();
    assert_eq!(approve["source"], "t3:abc");
    answer(&h, approve, "yes");
    let dispatch: Value = serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
    assert_eq!(dispatch["tag"], "orchestration.dispatchCommand");
    assert_eq!(dispatch["payload"]["requestId"], "a");
    assert_eq!(dispatch["payload"]["decision"], "accept");
    let q = cards.as_array().unwrap().iter().find(|q| q["kind"] == "question").unwrap();
    ws(&h, "ask.answer", json!({"id":q["id"],"hash":q["hash"],"choice":"text","text":"Here"}));
    let dispatch: Value = serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
    assert_eq!(dispatch["payload"]["requestId"], "b");
    assert_eq!(dispatch["payload"]["answers"], json!({"q":"Here"}));
    let change = json!({"kind":"thread.updated","location":"active","thread":{"id":"abc","title":"Done","status":"completed","pendingRuntimeRequest":null}});
    socket.send(Message::text(json!({"_tag":"Chunk","requestId":id,"values":[change]}).to_string())).unwrap();
    wait(&h, 0);
    assert_eq!(list(&h)[0]["state"], "done");
    drop(socket);
    let (_socket, _) = connect("9.0.0");
    thread::sleep(Duration::from_millis(100));
    assert_eq!(ws(&h, "t3.status", json!({}))["state"], "read-only");
    wait(&h, 0);
}

fn tool(c: &mut common::Mcp, t: &str, name: &str, args: Value) -> Value {
    c.ask("tools/call", json!({"name":name,"arguments":args,"_meta":{"threadId":t}}))["result"].take()
}
fn session(c: &mut common::Mcp, t: &str, args: Value) -> Value {
    let result = tool(c, t, "session", args);
    assert_ne!(result["isError"], true, "{result}");
    serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
}
#[test]
fn exec_stop_resume_and_steer() {
    let h = Home::new(json!({}));
    let mut mcp = h.mcp();
    let result = h.cli("demo", &["exec", "state.name='Alice'; return 42"]);
    assert_eq!(result, "42\n[page: about:blank]");
    assert_eq!(session(&mut mcp, "demo", json!({"action":"list"}))["open"], json!(["demo"]));
    assert!(h.cli("demo", &["session", "stop"]).contains("saved"));
    assert_eq!(h.status()["threads"], json!([]));
    let out = tool(&mut mcp, "demo", "session", json!({"action":"resume"}));
    assert_ne!(out["isError"], true, "{out}");
    assert_eq!(h.cli("demo", &["exec", "state.name"]), "Alice\n[page: about:blank]");
    let task = ws(&h, "task.new", json!({"title":"Drill"}));
    let id = task["id"].as_str().unwrap();
    let args = json!({"action":"steer","id":id,"text":"Try again"});
    assert_eq!(tool(&mut mcp, "demo", "session", args.clone())["isError"], true);
    rusqlite::Connection::open(h.dir.join("workspace.db")).unwrap().execute("UPDATE task SET state='working' WHERE id=?", [id]).unwrap();
    let result = session(&mut mcp, "demo", args);
    let task = ws(&h, "task.get", json!({"id":id}));
    assert_eq!(task["messages"][0]["id"], result["message"]);
    assert_eq!(task["messages"][0]["data"]["source"], "thread:demo");
    assert_eq!(tool(&mut mcp, "demo", "session", json!({"action":"ask.answer"}))["isError"], true);
}

#[test]
#[cfg(target_os = "linux")]
fn ports_follow_the_process_and_worktree() {
    use std::io::{BufRead, BufReader};
    use std::process::Command;
    let h = Home::new(json!({}));
    let repo = h.dir.join("project");
    assert!(Command::new("git").args(["init", "-q", "-b", "test"]).arg(&repo).status().unwrap().success());
    let app = repo.join("app");
    fs::create_dir(&app).unwrap();
    let project = ws(&h, "project.put", json!({"folder":repo,"name":"Site"}));
    let mut child = Command::new("python3")
        .args(["-c", "import socket, time; s=socket.create_server(('127.0.0.1',0)); print(s.getsockname()[1],flush=True);time.sleep(8)"])
        .env_clear()
        .env("T3CODE_THREAD_ID", "owner")
        .env("CODEX_THREAD_ID", "native")
        .current_dir(&app)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let port = line.trim().parse::<u16>().unwrap();
    let find = || ws(&h, "port.list", json!({})).as_array().unwrap().iter().find(|r| r["port"] == port).cloned();
    let item = find().unwrap();
    assert_eq!(item["agent"], "t3:owner");
    assert_eq!(item["project"], project["id"]);
    assert_eq!(item["branch"], "test");
    assert_eq!(item["folder"], app.to_str().unwrap());
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(find().is_none());
}

#[test]
fn claims_are_exclusive_scoped_and_expire() {
    let h = Home::new(json!({}));
    let mut m = h.mcp();
    let take = json!({"action":"claim","text":"https://EXAMPLE.org:443/one"});
    assert_eq!(session(&mut m, "one", take.clone())["held"], true);
    let same = json!({"action":"claim","text":"https://example.org/two"});
    let conflict = session(&mut m, "two", same.clone());
    assert_eq!(conflict["held"], false);
    assert_eq!(conflict["owner"], "thread:one");
    assert_eq!(ws(&h, "claim.list", json!({}))[0]["waiting"][0], "thread:two");
    let release = json!({"action":"release","text":"https://example.org"});
    assert_eq!(session(&mut m, "two", release.clone())["released"], false);
    assert_eq!(session(&mut m, "one", release)["released"], true);
    assert_eq!(session(&mut m, "two", same)["held"], true);
    assert_eq!(session(&mut m, "one", json!({"action":"claim","text":h.dir}))["held"], true);
    let nested = json!({"action":"claim","text":h.dir.join("threads")});
    assert_eq!(session(&mut m, "two", nested.clone())["held"], false);
    drop(m);
    h.cli("", &["stop", "--force"]);
    let mut m = h.mcp();
    assert_eq!(session(&mut m, "one", json!({"action":"claims"})).as_array().unwrap().len(), 2);
    rusqlite::Connection::open(h.dir.join("workspace.db")).unwrap().execute("UPDATE agent_claim SET expires=0", []).unwrap();
    assert_eq!(session(&mut m, "two", nested)["held"], true);
}

#[test]
fn three_identical_failures_or_five_minutes_of_silence() {
    let h = Home::new(json!({}));
    list(&h);
    for command in ["pwd", "ls", "false", "false", "false"] {
        signal(&h, json!({"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":command}}));
        assert_eq!(list(&h)[0]["state"], "working");
        signal(&h, json!({"hook_event_name":"PostToolUseFailure","tool_name":"Bash","tool_input":{"command":command}}));
    }
    let item = &list(&h)[0];
    assert_eq!(item["state"], "stuck");
    assert!(item["line"].as_str().unwrap().contains("false"));
    signal(&h, json!({"hook_event_name":"PostToolUse","tool_name":"Bash","tool_input":{"command":"true"}}));
    assert_eq!(list(&h)[0]["state"], "working");
    h.cli("", &["stop", "--force"]);
    rusqlite::Connection::open(h.dir.join("workspace.db")).unwrap().execute("UPDATE agent SET changed=changed-301", []).unwrap();
    for _ in 0..50 {
        if list(&h)[0]["state"] == "stuck" {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("missed silence after restart");
}
#[test]
fn ask_early_and_check_without_holding_a_turn() {
    let h = Home::new(json!({}));
    let mut m = h.mcp();
    let two = json!({"action":"ask","questions":[{"text":"When?","choices":["Now","Later"]},{"text":"Where?","choices":["Here","There"]}]});
    let id = session(&mut m, "one", two)["id"].clone();
    let check = json!({"action":"check","id":id});
    assert_eq!(session(&mut m, "one", check.clone())["state"], "open");
    let card = &wait(&h, 1)[0];
    assert_eq!(card["kind"], "question");
    assert_eq!(card["source"], "thread:one");
    assert!(card["words"].as_str().unwrap().contains("Where?"));
    assert_eq!(h.status()["threads"], json!([]));
    ws(&h, "ask.answer", json!({"id":id,"hash":card["hash"],"choice":"text","text":"Now, here"}));
    assert_eq!(tool(&mut m, "two", "session", check.clone())["isError"], true);
    drop(m);
    h.cli("", &["stop", "--force"]);
    let mut m = h.mcp();
    assert_eq!(session(&mut m, "one", check)["text"], "Now, here");
    let ask = tool(&mut m, "one", "ask", json!({"text":"Color?","choices":["Red","Blue"]}));
    assert_ne!(ask["isError"], true);
    let card = &wait(&h, 1)[0];
    answer(&h, card, "1");
    assert_eq!(session(&mut m, "one", json!({"action":"check","id":card["id"]}))["label"], "Blue");
    let bad = json!({"action":"ask","text":"Approve","kind":"act","choices":["Approve"]});
    assert_eq!(tool(&mut m, "one", "session", bad)["isError"], true);
    wait(&h, 0);
}

#[test]
fn memory_and_history_have_an_agent_only_allowlist() {
    let h = Home::new(json!({}));
    let mut m = h.mcp();
    let tools = m.ask("tools/list", json!({}))["result"]["tools"].take();
    let read = tools.as_array().unwrap().iter().find(|t| t["name"] == "read").unwrap();
    assert_eq!(read["annotations"]["readOnlyHint"], true);
    assert!(read["inputSchema"].to_string().contains("history_search"));
    let bad = tool(&mut m, "one", "read", json!({"action":"memory.put","text":"write me"}));
    assert_eq!(bad["isError"], true);
    let bad = tool(&mut m, "one", "read", json!({"action":"history_search","query":"x","urls":[h.url]}));
    assert_eq!(bad["isError"], true);
    assert_eq!(h.seen("GET"), 0);
    for domain in ["memory", "history"] {
        let result = tool(&mut m, "one", &format!("{domain}_search"), json!({"query":"unique-agt-example"}));
        let words = result["content"][0]["text"].as_str().unwrap();
        if result["isError"] == true {
            assert!(words.contains("not connected") || words.contains("denied"), "{words}");
        } else {
            let reply: Value = serde_json::from_str(words).unwrap();
            assert_eq!(reply["source"], format!("{domain}.search"));
            assert_eq!(reply["data_only"], true);
        }
        let cli = h.cli("one", &[domain, "search", "unique-agt-example"]);
        assert!(cli.contains("not connected") || cli.contains("denied") || cli.contains("data_only"), "{cli}");
    }
    assert!(h.cli("one", &["memory", "drop", "all"]).contains("Usage:"));
}

#[test]
fn thirty_threads_announce_each_question_and_its_end() {
    use std::collections::HashSet;
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixStream;
    let h = Home::new(json!({}));
    list(&h);
    let mut front = BufReader::new(UnixStream::connect(h.dir.join("bloodline.front")).unwrap());
    front.get_ref().set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    writeln!(front.get_mut(), "{}", json!({"id":1,"op":"watch","arg":{"scopes":["threads"]}})).unwrap();
    let mut next = || {
        let mut line = String::new();
        front.read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()
    };
    assert_eq!(next()["ok"]["protocol"], 1);
    let mut m = h.mcp();
    for i in 0..30 {
        session(&mut m, &format!("n{i}"), json!({"action":"ask","text":"Which day?"}));
    }
    let rows = list(&h);
    assert_eq!(rows.as_array().unwrap().len(), 30);
    let mut open = HashSet::new();
    while open.len() < 30 {
        let change = next();
        if change["now"]["state"] == "asking" {
            open.insert(change["id"].clone());
        }
    }
    let q = &wait(&h, 30)[0];
    ws(&h, "ask.answer", json!({"id":q["id"],"hash":q["hash"],"choice":"text","text":"Tuesday"}));
    loop {
        let change = next();
        if change["id"] == q["source"] && change["now"]["asks"] == json!([]) {
            break;
        }
    }
}

#[test]
fn keep_sensitive_actions_in_the_terminal_without_storing_the_input() {
    let h = Home::new(json!({}));
    wait(&h, 0);
    let mut event = permission();
    event["tool_input"]["command"] = json!("example --password PRIVATE_PLACEHOLDER");
    signal(&h, event);
    wait(&h, 0);
    let row = &list(&h)[0];
    assert_eq!(row["state"], "asking");
    assert!(!row.to_string().contains("PRIVATE_PLACEHOLDER"));
    signal(&h, json!({"hook_event_name":"Notification","notification_type":"idle_prompt","message":"Waiting for a prompt"}));
    assert_eq!(list(&h)[0]["state"], "idle");
}
