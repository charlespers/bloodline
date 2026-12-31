use super::*;
use crate::paths;
use wire::{Inbox, Wire};

pub(super) struct Server {
    pub wire: Wire,
    pub dir: paths::TempDir,
    path: String,
    pub disabled: Value,
    used: Mutex<Instant>,
}
static SERVERS: Mutex<Vec<Arc<Server>>> = Mutex::new(Vec::new());
const LOCKED: &str = "Could not turn off extra tools in Codex. Check its settings.";
pub(super) fn server(path: &str) -> Result<Arc<Server>> {
    let mut slots = SERVERS.lock().unwrap();
    slots.retain(|s| !s.wire.closed());
    let s = match slots.iter().position(|s| s.path == path) {
        Some(i) => slots.remove(i),
        None => Arc::new(open(path, false)?),
    };
    *s.used.lock().unwrap() = Instant::now();
    slots.insert(0, s.clone());
    slots.truncate(WARM_PLANS);
    warm();
    Ok(s)
}

// A separate process for hosted connectors. It never receives a model turn.
fn open(path: &str, apps: bool) -> Result<Server> {
    let dir = paths::TempDir::new()?;
    let mut c = plans::command(path);
    c.current_dir(&dir.0).args([
        "app-server",
        "--stdio",
        "--forced-login-method",
        "chatgpt",
        "-c",
        "web_search=\"disabled\"",
        "-c",
        "project_doc_max_bytes=0",
        "-c",
        "thread_unload_delay_secs=0",
        "--enable",
        "skip_host_skill_discovery",
        "--disable",
        "skill_mcp_dependency_install",
    ]);
    for feature in [
        "shell_tool",
        "unified_exec",
        "view_image",
        "image_generation",
        "plugins",
        "hooks",
        "multi_agent",
        "code_mode",
        "computer_use",
        "shell_snapshot",
        "memories",
    ] {
        c.args(["--disable", feature]);
    }
    if !apps {
        c.args(["--disable", "apps"]);
    }
    let wire = Wire::open(c)?;
    wire.rpc("initialize", json!({"clientInfo":{"name":"bloodline","version":env!("CARGO_PKG_VERSION")}}))
        .map_err(|_| plans::startup("codex"))?;
    wire.send(json!({"method":"initialized"}))?;
    let config = &wire.rpc("config/read", json!({}))?["config"];
    if ["shell_tool", "unified_exec", "view_image", "hooks", "plugins"].iter().any(|k| config["features"][*k] != false)
        || (!apps && config["features"]["apps"] != false)
        || (apps && config["features"]["apps"] == false)
        || !config["notify"].is_null()
        || !config["openai_base_url"].is_null()
        || config["chatgpt_base_url"].as_str().is_some_and(|url| !url.starts_with("https://chatgpt.com/"))
    {
        return Err(LOCKED.into());
    }
    // An empty table merges with user settings. Disable each ambient server.
    let mut disabled = json!({});
    if let Some(all) = config["mcp_servers"].as_object() {
        for name in all.keys() {
            disabled[name] = json!({"enabled":false})
        }
    }
    Ok(Server { wire, dir, path: path.into(), used: Mutex::new(Instant::now()), disabled })
}

pub struct Connectors {
    server: Server,
    thread: String,
    pub tools: Value,
    pub account: String,
}
impl Connectors {
    pub fn open(path: &str, expected: &str) -> Result<Self> {
        let server = open(path, true)?;
        let w = &server.wire;
        let info = &w.rpc("account/read", json!({"refreshToken":false}))?["account"];
        if info["type"] != "chatgpt" || plans::identity(info).as_deref() != Some(expected) || server.disabled.get("codex_apps").is_some() {
            return Err(LOCKED.into());
        }
        let account = info["email"].as_str().unwrap_or(expected).to_owned();
        let start = w.rpc(
            "thread/start",
            json!({"ephemeral":true,"cwd":server.dir.0,"sandbox":"read-only","approvalPolicy":"on-request",
            "modelProvider":"openai","config":{"mcp_servers":server.disabled}}),
        )?;
        let thread = start["thread"]["id"].as_str().ok_or(wire::LOST)?.to_owned();
        let mut catalog = w.rpc("mcpServerStatus/list", json!({"threadId":thread,"serverName":"codex_apps"}))?;
        if !catalog["nextCursor"].is_null()
            || catalog["data"].as_array().is_none_or(|d| d.len() != 1)
            || catalog["data"][0]["name"] != "codex_apps"
            || catalog["data"][0]["httpOrigin"] != "https://chatgpt.com"
        {
            return Err("Codex did not list its hosted apps.".into());
        }
        // The MCP catalog alone isn't a grant: an installed connector can
        // be present but disabled by user or workspace policy.
        let installed = w.rpc("app/installed", json!({"threadId":thread}))?;
        let apps = installed["apps"].as_array().ok_or(LOCKED)?;
        let mut tools = catalog["data"][0]["tools"].take();
        tools.as_object_mut().ok_or(LOCKED)?.retain(|_, t| {
            apps.iter()
                .any(|a| a["enabled"] == true && a["callable"] == true && a["id"].is_string() && a["id"] == t["_meta"]["connector_id"])
        });
        Ok(Self { server, thread, tools, account })
    }
    pub fn call(&self, name: &str, arguments: Value, permit: impl Fn() -> bool) -> Reply {
        self.server.wire.call(
            "mcpServer/tool/call",
            json!({"threadId":self.thread,"server":"codex_apps","tool":name,"arguments":arguments}),
            false,
            Some(&permit),
        )
    }
    pub fn connected(&self) -> bool {
        !self.server.wire.closed() && !self.thread.is_empty()
    }
}

pub(super) fn account(w: &Wire) -> Result<Option<String>> {
    let account = &w.rpc("account/read", json!({"refreshToken":false}))?["account"];
    if account.is_null() {
        return Err(plans::expired());
    }
    if account["type"] != "chatgpt" {
        return Err(Fault::new("blocked", "Codex is not using your ChatGPT plan. Run codex login in a terminal and choose ChatGPT."));
    }
    Ok(plans::identity(account))
}
pub fn models(record: &mut Value) -> Reply {
    let s = server(record["path"].as_str().unwrap())?;
    record["account"] = json!(account(&s.wire)?);
    if let Ok(limits) = s.wire.rpc("account/rateLimits/read", json!({})) {
        record["usage"] = plans::windows("codex", &limits["rateLimits"]);
    }
    let list = s.wire.rpc("model/list", json!({"modelProvider":"openai","limit":100}))?;
    Ok(list["data"].as_array().ok_or(wire::LOST)?.iter().filter(|m| m["hidden"] != true).filter_map(|m| m["model"].as_str()).collect())
}

pub fn run(turn: &mut Turn) -> Result<()> {
    let s = plans::connect(turn, |turn| {
        let s = server(&turn.path)?;
        turn.verify(account(&s.wire).map_err(|e| if e.message == wire::LOST { plans::offline() } else { e })?)?;
        Ok(s)
    })?;
    let w = &s.wire;
    turn.check()?;
    let mut args = json!({"model":turn.model,"cwd":s.dir.0,"sandbox":"read-only","approvalPolicy":"on-request","approvalsReviewer":"user",
        "modelProvider":"openai","baseInstructions":"You are a workspace assistant. Use only bloodline_task tools. No shell, file edits or other tools. Answer concisely.","developerInstructions":turn.instructions,"config":{"mcp_servers":s.disabled}});
    if !s.disabled["bloodline_task"].is_null() {
        return Err("Remove the inherited bloodline_task MCP entry before using tasks.".into());
    }
    args["config"]["mcp_servers"]["bloodline_task"] = turn.scope.config(&turn.ws)?;
    args["config"]["mcp_servers"]["bloodline_task"]["tool_timeout_sec"] = json!(43300);
    let method = if let Some(id) = &turn.previous {
        args["threadId"] = json!(id);
        args["excludeTurns"] = json!(true);
        "thread/resume"
    } else {
        "thread/start"
    };
    // Unsubscribe acknowledges before the old MCP scope is unloaded. Listen
    // before resuming so thread/closed can't race the refusal. Only repeat
    // the refused resume, never turn/start or a tool call.
    let start = if let Some(id) = &turn.previous {
        let rx = w.listen(id)?;
        let result = w.rpc(method, args.clone()).or_else(|e| {
            if e.code != "closing" {
                return Err(e);
            }
            let end = Instant::now() + Duration::from_secs(5);
            while Instant::now() < end {
                turn.check()?;
                match rx.events.recv_timeout(end.saturating_duration_since(Instant::now())) {
                    Ok(v) if v["method"] == "thread/closed" => return w.rpc(method, args),
                    Ok(_) => (),
                    Err(_) => break,
                }
            }
            Err(e)
        });
        w.forget(id);
        result?
    } else {
        w.rpc(method, args)?
    };
    if start["sandbox"]["type"] != "readOnly"
        || start["sandbox"]["networkAccess"] == true
        || start["modelProvider"] != "openai"
        || start["approvalsReviewer"] != "user"
        || start["approvalPolicy"] != "on-request"
    {
        return Err(LOCKED.into());
    }
    let id = start["thread"]["id"].as_str().ok_or(wire::LOST)?;
    let tools = w.rpc("mcpServerStatus/list", json!({"threadId":id}))?;
    if !tools["nextCursor"].is_null()
        || tools["data"].as_array().ok_or(LOCKED)?.iter().any(|m| {
            m["tools"] != json!({})
                && (m["name"] != "bloodline_task"
                    || !m["tools"]
                        .as_object()
                        .is_some_and(|t| t.keys().all(|k| matches!(k.as_str(), "read" | "propose" | "press" | "ask" | "app" | "run"))))
        })
    {
        return Err(LOCKED.into());
    }
    if turn.model.as_ref().is_some_and(|m| start["model"] != m.as_str()) {
        return Err("Codex selected a different model.".into());
    }
    turn.session(id)?;
    turn.answered_by(&start["model"]);
    let rx = w.listen(id)?;
    let result = answer(turn, w, id, &rx);
    if result.is_err() && !turn.data["turn"].is_null() {
        let interrupt = json!({"threadId":id,"turnId":turn.data["turn"]});
        let budget = result.as_ref().is_err_and(|e| e.code == "budget");
        if budget || turn.stopped().is_err() {
            turn.scope.close(&turn.ws);
            // Do not send the next message to a wedged server. A refusal
            // can simply mean the turn ended before the interrupt arrived.
            if let Err(e) = w.rpc("turn/interrupt", interrupt)
                && (budget || e.message == wire::LOST)
            {
                w.terminate()
            }
        } else {
            let _ = w.send(json!({"id":paths::random(),"method":"turn/interrupt","params":interrupt}));
        }
    }
    w.forget(id);
    let _ = w.send(json!({"id":paths::random(),"method":"thread/unsubscribe","params":{"threadId":id}}));
    *s.used.lock().unwrap() = Instant::now();
    warm();
    result
}

fn answer(turn: &mut Turn, w: &Wire, id: &str, rx: &Inbox) -> Result<()> {
    turn.check()?;
    let started =
        w.rpc("turn/start", json!({"threadId":id,"model":turn.model,"effort":"low","input":[{"type":"text","text":turn.input}]}))?;
    let current = started["turn"]["id"].as_str().ok_or(wire::LOST)?;
    turn.data["turn"] = json!(current);
    turn.delivered()?;
    loop {
        let v = wire::receive(turn, rx, |turn, n, text| {
            match w.rpc("turn/steer", json!({"threadId":id,"expectedTurnId":current,"input":[{"type":"text","text":text}]})) {
                Ok(r) if r["turnId"] == current => turn.joined(n),
                Err(e) if e.code == "stale" => Ok(()),
                _ => Err("Could not confirm the correction. Check before sending again.".into()),
            }
        })?;
        let p = &v["params"];
        if !v["id"].is_null() {
            if v["method"] == "mcpServer/elicitation/request" && p["turnId"].as_str().is_none_or(|t| t == current) {
                tools::request(turn, w, &v)?;
            } else {
                w.send(json!({"id":v["id"],"error":{"code":-32601,"message":"Not allowed"}}))?;
            }
            continue;
        }
        if p["turnId"].as_str().is_some_and(|t| t != current) {
            continue;
        }
        match v["method"].as_str().unwrap_or_default() {
            "serverRequest/resolved" => turn.scope.cancel(&turn.ws, &p["requestId"]),
            "account/rateLimits/updated" => turn.usage(&p["rateLimits"])?,
            "thread/tokenUsage/updated" => {
                let t = &p["tokenUsage"]["total"];
                turn.tokens(&t["inputTokens"], &t["outputTokens"], true)?;
            }
            "model/rerouted" => turn.answered_by(&p["toModel"]),
            "item/agentMessage/delta" => turn.text(p["delta"].as_str().unwrap_or_default(), false)?,
            "item/started" if p["item"]["type"] == "mcpToolCall" => turn.status("Using the browser")?,
            "item/completed" if p["item"]["type"] == "agentMessage" => turn.text(p["item"]["text"].as_str().unwrap_or_default(), true)?,

            "turn/completed" if p["turn"]["id"] == current => {
                if p["turn"]["status"] == "completed" {
                    return Ok(());
                }
                if p["turn"]["error"]["codexErrorInfo"] == "unauthorized" {
                    return Err(plans::expired());
                }
                let info = &p["turn"]["error"]["codexErrorInfo"];
                if info == "usageLimitExceeded" || info == "rateLimitExceeded" {
                    return Err(plans::limited());
                }
                if info.is_object() || info == "serverOverloaded" {
                    return Err(wire::LOST.into());
                }
                return Err("Codex did not finish. Check the conversation before trying again.".into());
            }
            _ => (),
        }
    }
}

pub fn sweep(pressure: bool) {
    let Ok(mut slots) = SERVERS.try_lock() else { return };
    slots.retain(|s| {
        Arc::strong_count(s) > 1 || (!pressure && s.used.lock().unwrap().elapsed() < Duration::from_secs(60) && !s.wire.closed())
    });
}
