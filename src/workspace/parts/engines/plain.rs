//! One question to a plan, outside any task: no memory, no files, no browser. The answer comes line by line. The only tool it can have
//! is the plan's own web search, which runs at the vendor and can send nothing for him.
use super::*;
use crate::paths;

pub struct Question<'a> {
    pub engine: &'a str,
    pub model: &'a str,
    pub rules: &'a str,
    pub input: &'a str,
    pub search: bool,
}
#[derive(Default, Clone, Copy)]
pub struct Used {
    pub input: u64,
    pub output: u64,
    pub searches: u64,
}

/// Whether this plan can answer such a question.
pub fn able(id: &str) -> bool {
    matches!(accounts::kind(id), "claude" | "codex")
}
/// The plan he used last if it can do this, and its smallest model.
pub fn pick(db: &Connection) -> Result<(String, String)> {
    let (mut engine, mut model) = (None, None);
    choose(db, &mut engine, &mut model)?;
    let resting = |p: &Value| p["retryAt"].as_f64().is_some_and(|t| t > crate::jobs::now());
    let plan = match engine.filter(|id| able(id)) {
        Some(id) => plans::get(db, &id)?,
        None => ["claude", "codex"].iter().filter_map(|tool| plans::first(db, tool)).find(|p| !resting(p)).ok_or_else(|| {
            match ["claude", "codex"].iter().find_map(|tool| plans::first(db, tool)) {
                Some(p) => plans::until(&p["retryAt"]),
                None => Fault::new("plan", "This needs Claude Code or Codex. Connect one of them in the panel first."),
            }
        })?,
    };
    let names: Vec<&str> = plan["models"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    // The vendors list the newest first.
    let small = ["haiku", "mini", "luna"].iter().find_map(|k| names.iter().find(|n| n.contains(k)));
    Ok((plan["id"].as_str().unwrap_or_default().into(), small.copied().unwrap_or_default().into()))
}

pub fn ask(ws: &Workspace, q: &Question, over: &dyn Fn() -> bool, line: &mut dyn FnMut(&str)) -> Result<Used> {
    let plan = plans::get(&ws.store.read(), q.engine)?;
    if plan["enabled"] != true {
        return Err("Connect this plan first.".into());
    }
    if plan["retryAt"].as_f64().is_some_and(|t| t > crate::jobs::now()) {
        return Err(plans::until(&plan["retryAt"]));
    }
    let mut out = Lines { line, text: String::new(), at: 0 };
    let done = match accounts::kind(q.engine) {
        "claude" => claude(ws, q, &plan, over, &mut out),
        "codex" => codex(ws, q, &plan, over, &mut out),
        _ => Err("This needs Claude Code or Codex.".into()),
    };
    if done.is_ok() {
        out.end()
    }
    done
}

/// He is writing a question: what takes a second or two to start is there when he presses Enter. It ends by itself after a minute, and
/// costs nothing of the plan.
pub fn ready(ws: &Workspace, q: &Question) -> Result<()> {
    let plan = plans::get(&ws.store.read(), q.engine)?;
    let path = plan["path"].as_str().unwrap_or_default();
    if plan["enabled"] != true || plan["retryAt"].as_f64().is_some_and(|t| t > crate::jobs::now()) {
        return Ok(());
    }
    match accounts::kind(q.engine) {
        "claude" => claude::ready(q.engine, path, Some(q.model).filter(|m| !m.is_empty()), q.rules),
        "codex" => codex::server(path).map(drop),
        _ => Ok(()),
    }
}

/// Gives on each line once it is whole.
struct Lines<'a> {
    line: &'a mut dyn FnMut(&str),
    text: String,
    at: usize,
}
impl Lines<'_> {
    fn add(&mut self, text: &str) {
        self.text.push_str(text);
        while let Some(n) = self.text[self.at..].find('\n') {
            let end = self.at + n;
            (self.line)(self.text[self.at..end].trim());
            self.at = end + 1;
        }
    }
    fn end(&mut self) {
        self.add("\n")
    }
}

/// The next event. It looks up every now and then whether it is still wanted.
fn next(rx: &wire::Inbox, over: &dyn Fn() -> bool) -> Reply {
    let start = Instant::now();
    loop {
        if over() {
            return Err(Fault::new("stopped", "Stopped"));
        }
        match rx.events.recv_timeout(Duration::from_millis(250)) {
            Ok(v) => return Ok(v),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) if start.elapsed() < Duration::from_secs(120) => (),
            Err(_) => return Err(Fault::new("network", wire::LOST)),
        }
    }
}
/// Keeps what the plan says of its limit, as a task does, so that everything else rests too.
fn limit(ws: &Workspace, engine: &str, info: &Value) -> Result<Fault> {
    ws.change(|tx, c| {
        let mut plan = plans::get(tx, engine)?;
        let usage = plans::windows(engine, info);
        let reset = ["primary", "secondary"].iter().filter_map(|k| usage[*k]["resetsAt"].as_u64()).max();
        if !usage.is_null() {
            plan["usage"] = usage;
        }
        plan["retryAt"] = json!(reset);
        tx.execute("UPDATE engine SET record=? WHERE id=?", params![plan.to_string(), engine])?;
        c.add("engines", "engine", engine, plan);
        Ok(plans::until(&json!(reset)))
    })
}

fn claude(ws: &Workspace, q: &Question, plan: &Value, over: &dyn Fn() -> bool, out: &mut Lines) -> Result<Used> {
    let path = plan["path"].as_str().unwrap_or_default();
    let model = Some(q.model).filter(|m| !m.is_empty());
    let had = if q.search { None } else { claude::take(q.engine, path, model, q.rules) };
    let (w, rx) = match had {
        Some(r) => r,
        None => claude::open(path, model, None, q.rules, json!({}), if q.search { "WebSearch" } else { "" }).map(|(w, rx, _)| (w, rx))?,
    };
    claude::user(&w, q.input)?;
    let mut used = Used::default();
    loop {
        let v = next(&rx, over)?;
        match v["type"].as_str().unwrap_or_default() {
            "control_request" => {
                let r = &v["request"];
                let yes = q.search && r["subtype"] == "can_use_tool" && r["tool_name"] == "WebSearch";
                used.searches += u64::from(yes);
                let answer = if yes {
                    json!({"behavior":"allow","updatedInput":r["input"]})
                } else {
                    json!({"behavior":"deny","message":"Not allowed."})
                };
                w.send(json!({"type":"control_response","response":{"subtype":"success","request_id":v["request_id"],"response":answer}}))?;
            }
            "stream_event" if v["event"]["delta"]["type"] == "text_delta" => {
                out.add(v["event"]["delta"]["text"].as_str().unwrap_or_default())
            }
            // A line that ends with a call of a tool is whole too.
            "stream_event" if v["event"]["type"] == "content_block_stop" => out.end(),
            "rate_limit_event" if v["rate_limit_info"]["status"] == "rejected" => return Err(limit(ws, q.engine, &v["rate_limit_info"])?),
            "assistant" if v["error"] == "rate_limit" => return Err(plans::limited()),
            "assistant" if v["error"] == "authentication_failed" => return Err(plans::expired()),
            "result" => {
                if v["subtype"] != "success" || v["is_error"] == true {
                    return Err(Fault::new("network", "Claude Code did not finish."));
                }
                // With a search a second model answers inside it. Only the sum over the models has both.
                for m in v["modelUsage"].as_object().into_iter().flat_map(|m| m.values()) {
                    let n = |k: &str| m[k].as_u64().unwrap_or_default();
                    used.input += n("inputTokens") + n("cacheReadInputTokens") + n("cacheCreationInputTokens");
                    used.output += n("outputTokens");
                }
                if used.input == 0 {
                    used.input = claude::inputs(&v["usage"]);
                    used.output = v["usage"]["output_tokens"].as_u64().unwrap_or_default();
                }
                if out.text.is_empty() {
                    out.add(v["result"].as_str().unwrap_or_default())
                }
                return Ok(used);
            }
            _ => (),
        }
    }
}

fn codex(ws: &Workspace, q: &Question, plan: &Value, over: &dyn Fn() -> bool, out: &mut Lines) -> Result<Used> {
    let s = codex::server(plan["path"].as_str().unwrap_or_default())?;
    let w = &s.wire;
    if json!(codex::account(w)?) != plan["account"] {
        return Err("The connected account changed. Check the plan first.".into());
    }
    let mut config = json!({"mcp_servers":s.disabled});
    config["web_search"] = json!(if q.search { "live" } else { "disabled" });
    let model = Some(q.model).filter(|m| !m.is_empty());
    let start = w.rpc(
        "thread/start",
        json!({"ephemeral":true,"model":model,"cwd":s.dir.0,"sandbox":"read-only","approvalPolicy":"on-request","approvalsReviewer":"user",
        "modelProvider":"openai","baseInstructions":q.rules,"config":config}),
    )?;
    if start["sandbox"]["type"] != "readOnly" || start["sandbox"]["networkAccess"] == true || start["modelProvider"] != "openai" {
        return Err("Could not turn off extra tools in Codex. Check its settings.".into());
    }
    let id = start["thread"]["id"].as_str().ok_or(wire::LOST)?;
    let rx = w.listen(id)?;
    let done = (|| {
        let turn = w.rpc("turn/start", json!({"threadId":id,"model":model,"effort":"low","input":[{"type":"text","text":q.input}]}))?;
        let mut used = Used::default();
        loop {
            let v = next(&rx, over).inspect_err(|_| {
                let _ =
                    w.send(json!({"id":paths::random(),"method":"turn/interrupt","params":{"threadId":id,"turnId":turn["turn"]["id"]}}));
            })?;
            let p = &v["params"];
            if !v["id"].is_null() {
                w.send(json!({"id":v["id"],"error":{"code":-32601,"message":"Not allowed"}}))?;
                continue;
            }
            match v["method"].as_str().unwrap_or_default() {
                "item/agentMessage/delta" => out.add(p["delta"].as_str().unwrap_or_default()),
                "item/completed" if p["item"]["type"] == "agentMessage" => out.end(),
                "item/completed" if p["item"]["type"] == "webSearch" => used.searches += 1,
                "thread/tokenUsage/updated" => {
                    let t = &p["tokenUsage"]["total"];
                    used.input = t["inputTokens"].as_u64().unwrap_or_default();
                    used.output = t["outputTokens"].as_u64().unwrap_or_default();
                }
                "turn/completed" if p["turn"]["status"] == "completed" => return Ok(used),
                "turn/completed" => {
                    let info = &p["turn"]["error"]["codexErrorInfo"];
                    return Err(if info == "unauthorized" {
                        plans::expired()
                    } else if info == "usageLimitExceeded" || info == "rateLimitExceeded" {
                        let limits = w.rpc("account/rateLimits/read", json!({})).unwrap_or_default();
                        limit(ws, q.engine, &limits["rateLimits"])?
                    } else {
                        Fault::new("network", "Codex did not finish.")
                    });
                }
                _ => (),
            }
        }
    })();
    w.forget(id);
    let _ = w.send(json!({"id":paths::random(),"method":"thread/unsubscribe","params":{"threadId":id}}));
    warm();
    done
}
