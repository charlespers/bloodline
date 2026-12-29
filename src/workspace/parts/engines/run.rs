//! Recheck at dispatch, not just at scheduling: append and resume can
//! land on a task with a different plan or wider access.
use super::super::routines;
use super::*;
// The daemon itself asks here. An agent may not report on a run or read how far it may go.
use crate::workspace::Caller::Front;

#[derive(Default)]
pub struct Run {
    id: Option<String>,
    pub thread: String,
    pub deadline: Option<Instant>,
    pub limit: Option<u64>,
    checkpoint: Value,
}

impl Run {
    pub fn load(ws: &Arc<Workspace>, task: &str, engine: &str, access: &mut String, data: &Value, previous: Option<&str>) -> Result<Self> {
        let mut run = Self { thread: format!("task-{task}"), ..Self::default() };
        let consumer = routines::is_consumer_plan_engine(Some(engine));
        if data["wake"] == true {
            let wait = ws.call(Front, "routine.get", json!({"id":data["wait"]}))?;
            if wait["target_task"] != task || (consumer && wait["plan_ok"] != true) {
                return Err("The wait ended. Send a message to continue on this plan.".into());
            }
            *access = "read".into();
            return Ok(run);
        }
        if data.get("routine").is_none() && data.get("run").is_none() {
            return Ok(run);
        }
        let record = ws.call(Front, "run.get", json!({"id":data["run"]}))?;
        let r = ws.call(Front, "routine.get", json!({"id":data["routine"]}))?;
        if consumer && r["plan_ok"] != true {
            return Err("Allow this routine to use a plan first.".into());
        }
        if record["status"] != "running"
            || record["routine"] != r["id"]
            || record["task"].as_str().is_some_and(|id| id != task)
            || r["engine"].as_str().is_some_and(|id| id != engine)
        {
            return Err("The run or its plan changed. Check the routine.".into());
        }
        run.thread = format!("routine:{}", r["id"].as_str().ok_or("Missing routine.")?);
        let policy = &data["policy"];
        if data["thread"] != run.thread || policy["thread"] != run.thread || policy["access"] != r["access"] {
            return Err("The routine's access changed. Start a new run.".into());
        }
        if policy["read_only"] == true || policy["allow_writes"] != true || r["access"] == "read" {
            *access = "read".into()
        } else if *access == "full" && r["access"] != "full" {
            *access = "guard".into()
        }
        run.checkpoint = record["checkpoint"].clone();
        if !run.checkpoint.is_object() {
            return Err("Check the earlier session.".into());
        }
        if let Some(checkpoint) = data.get("checkpoint") {
            // A checkpoint cannot redirect us to another conversation.
            if checkpoint != &run.checkpoint
                || checkpoint["cli_tool"].as_str().is_some_and(|id| id != engine)
                || checkpoint["cli_session_id"].as_str().is_some_and(|id| Some(id) != previous)
            {
                return Err("Could not confirm the earlier session. Check the run.".into());
            }
        }
        run.id = record["id"].as_str().map(String::from);
        // Resume omits the budget. An edit while queued may only tighten it.
        for b in [&r["budget"], &data["budget"]] {
            if let Some(n) = b["tokens_run"].as_u64() {
                run.limit = Some(run.limit.unwrap_or(n).min(n))
            }
            if let Some(min) = b["minutes_run"].as_f64() {
                let elapsed = (routines::now_secs() - record["started"].as_f64().unwrap_or_default()).max(0.);
                let end = Instant::now() + Duration::from_secs_f64((min * 60. - elapsed).clamp(0., 31_536_000.));
                run.deadline = Some(run.deadline.unwrap_or(end).min(end))
            }
        }
        Ok(run)
    }
    pub fn check(&self, tokens: &Value) -> Result<()> {
        if self.deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(Fault::new("budget", "The run reached its time limit."));
        }
        let count = tokens["input"].as_u64().unwrap_or(0).saturating_add(tokens["output"].as_u64().unwrap_or(0));
        if self.limit.is_some_and(|cap| count >= cap) {
            return Err(Fault::new("budget", "The run reached its token limit."));
        }
        Ok(())
    }
}

impl Turn {
    pub fn report(&self, status: &str, error: Option<&str>) -> Result<()> {
        let Some(id) = &self.run.id else { return Ok(()) };
        let mut checkpoint = self.run.checkpoint.clone();
        if self.data["session"].is_string() {
            checkpoint["thread"] = json!(self.run.thread);
            checkpoint["cli_tool"] = json!(self.engine);
            checkpoint["cli_session_id"] = self.data["session"].clone();
        }
        let t = &self.data["tokens"];
        self.ws.call(
            Front,
            "run.report",
            json!({"id":id,"status":status,"summary":(status == "done").then(|| self.stream.text.chars().take(2000).collect::<String>()),"tokens_in":t["input"],"tokens_out":t["output"],
            "error":error,"checkpoint":checkpoint}),
        )?;
        Ok(())
    }
}
