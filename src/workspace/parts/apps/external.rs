use super::super::asks;
use super::*;
use crate::{daemon::Answer, mcp::Hello};

// Explicit opt-in on a dedicated MCP process. Never infer access from
// _meta.threadId, a tool argument or a shared Codex connection.
pub struct Link(Option<Arc<()>>);
impl Link {
    pub fn new(hello: &Hello) -> Self {
        Self((hello.fixed && hello.thread.starts_with("app:")).then(|| Arc::new(())))
    }
    pub fn live(&self) -> Option<std::sync::Weak<()>> {
        self.0.as_ref().map(Arc::downgrade)
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        if self.0.take().is_some() {
            asks::moved();
        }
    }
}

pub fn external(ws: &Arc<Workspace>, hello: &Hello, tools: &mut Value) {
    if !hello.fixed {
        return;
    }
    let Some(task) = hello.thread.strip_prefix("app:") else { return };
    let db = ws.store.read();
    if let Ok(services) = permitted(&db, task, None)
        && !services.is_empty()
        && dedicated(&db, task)
    {
        let mut tool = crate::task_mcp::app();
        tool["inputSchema"]["properties"]["service"]["enum"] = json!(services);
        tools["tools"].as_array_mut().unwrap().push(tool);
    }
}
fn dedicated(db: &Connection, task: &str) -> bool {
    tasks::one(db, task).is_ok_and(|t| t["source"] == "agent:app" && t["state"] == "idle" && t["archived"] == false)
}
pub fn invoke(ws: &Arc<Workspace>, thread: &str, arg: Value, link: std::sync::Weak<()>) -> crate::paths::Result<Answer> {
    let _hold = ws.hold("app");
    let task = thread.strip_prefix("app:").ok_or("No app task.")?;
    let stopped = || link.upgrade().is_none() || !dedicated(&ws.store.read(), task);
    let text = tool(ws, task, None, true, arg, stopped, |mut ask, ended| {
        ask.task = Some(task.into());
        ask.source = format!("thread:{thread}");
        let id = asks::open(ws, ask)?;
        if asks::wait(ws, &id, ended).is_some_and(|a| a.choice == "yes") { Ok(id) } else { Err("Not allowed.".into()) }
    })
    .map_err(|_| "App unavailable or declined. Do not retry. Check receipts first.")?;
    Ok(Answer { text: text.as_str().unwrap_or_default().into(), ..Default::default() })
}
