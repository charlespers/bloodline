//! Preview the actual extraction and prompt. Do not execute user commands,
//! save observations or claim that a model would ignore hostile text.
use super::*;

pub(super) fn run(ws: &Arc<Workspace>, caller: Caller, mut a: Value) -> Reply {
    front(caller)?;
    if a["use_model"] == true {
        return Err(bad("Use routine.run to start a real run."));
    }
    let saved = a["id"].is_string();
    let r = if saved {
        Routine::current(&ws.store.read(), required(&a, "id")?)?
    } else {
        let draft = a.as_object_mut().ok_or_else(|| bad("Send a draft routine."))?;
        draft.remove("use_model");
        draft.entry("name").or_insert(json!("Preview"));
        candidate(ws, caller, &a, false, false)?.0
    };
    let t = &r.trigger_json;
    let mut u = Run::due(&r, "try", "try".into());
    let mut mail = None;
    let mut file = None;
    let mut blockers = vec![];
    let mut matched = false;
    let mut check = (|| -> Reply {
        Ok(match r.trigger() {
            "page" => {
                let p = watch::check(ws, &r)?;
                u.diff_text = p.diff;
                matched = u.diff_text.is_some();
                if let Some(diff) = &mut u.diff_text {
                    clip(diff)
                }
                let end = p.text.floor_char_boundary(65536.min(p.text.len()));
                json!({"url":t["url"],"selector":t["selector"],"extracted":&p.text[..end],"extracted_bytes":p.text.len(),
                    "truncated":end<p.text.len(),"baseline":p.baseline,"changed":matched,"diff":u.diff_text})
            }
            "mail" => {
                if !t["command"].is_null() {
                    return Err(bad("A preview does not run your mail command."));
                }
                let (messages, filtered) = mail::pending(ws, &r)?;
                let count = messages.len();
                mail = messages.into_iter().next();
                matched = mail.is_some() && (saved || t["include_existing"] == true);
                json!({"source":"maildir","matched":count,"filtered_out":filtered.len()})
            }
            "file" => {
                let pending = files::pending(ws, &r, required(t, "folder")?)?;
                let names: Vec<_> = pending.iter().take(10).map(|p| &p.name).collect();
                let result = json!({"folder":t["folder"],"glob":t["glob"],"pending_count":pending.len(),"pending_files":names});
                file = pending.into_iter().next();
                matched = file.is_some() && (saved || t["include_existing"] == true);
                result
            }
            "task" => json!({"watch_task":t.get("watch_task").unwrap_or(&t["task"]),"project":t["project"],"states":t["states"]}),
            "time" => {
                matched = t["digest"] != true;
                let once = t["once"] == true;
                let next_three = r.view()["next_three"].take();
                let next_run = next_three[0]["local"].as_str().map(|l| if once { format!("{l} (once)") } else { l.into() });
                json!({"schedule":r.schedule,"once":once,"digest":!matched,"next_run":next_run,"next_three":next_three})
            }
            _ => {
                let w = waits::check(&r, None)?;
                matched = w.matched;
                if matched {
                    u.diff_text = Some(w.detail.clone())
                }
                json!({"matched":matched,"summary":w.summary,"detail":w.detail})
            }
        })
    })()
    .unwrap_or_else(|e| {
        blockers.push(e.message.clone());
        json!({"code":e.code,"error":e.message})
    });
    check["ok"] = json!(blockers.is_empty());
    check["kind"] = json!(r.trigger());
    if asks::paused() {
        blockers.push("Agents are paused.".into())
    }
    if saved && !r.enabled {
        blockers.push("This routine is off.".into())
    }
    if r.kind != "time" || t["digest"] != true {
        if is_consumer_plan_engine(r.engine.as_deref()) && !r.plan_ok {
            blockers.push("Review this plan and allow unattended work (plan_ok).".into());
        }
        let plans = ws.call(caller, "engine.list", json!({}))?;
        if !plans
            .as_array()
            .is_some_and(|p| p.iter().any(|e| e["id"].as_str() == r.engine.as_deref() && e["enabled"] == true && e["state"] == "ready"))
        {
            blockers.push("Connect this plan first.".into());
        }
        if let Some(why) = r.budget_blocker(&ws.store.read())? {
            blockers.push(why)
        }
    }
    let input = mail.as_ref().map(Input::Mail).or_else(|| file.as_ref().map(Input::File)).unwrap_or(Input::Manual);
    let (text, data) = prompt(ws, &r, &u, &input).unwrap_or_else(|e| {
        blockers.push(e.message);
        (r.instructions.clone(), json!({}))
    });
    Ok(json!({
        "routine":saved.then_some(&r.id),"name":r.name,"kind":r.kind,"trigger":r.trigger(),"saved":saved,"model_called":false,
        "would_wake_model":matched && blockers.is_empty(),"check":check,"prompt":text,"prompt_bytes":text.len(),
        "tokens_estimate":text.len().div_ceil(4),"blockers":blockers,
        "access":{"mode":r.access,"policy":data["policy"],"engine":r.engine,"model":r.model,
            "plan_ok":r.plan_ok,"delivery":r.delivery,"target_task":r.target_task}
    }))
}
