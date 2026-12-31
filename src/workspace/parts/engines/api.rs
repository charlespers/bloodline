//! Paid inference is never a fallback or a routine. Each task reserves one
//! worst-case call in its receipt before release. No retries or tool calls.
use super::super::{
    asks::{self, Ask, Choice, Kind},
    receipts,
};
use super::*;
use crate::paths;
use serde::Deserialize;

pub const IDS: [&str; 3] = ["openai-api", "anthropic-api", "openrouter"];
const OPENAI: &str = "gpt-5-nano-2025-08-07";
const CLAUDE: &str = "claude-haiku-4-5-20251001";
const OUTPUT: u64 = 2048;
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Settings {
    id: String,
    enabled: Option<bool>,
    reference: Option<String>,
    cap_cents: Option<u64>,
    base: Option<String>,
    model: Option<String>,
    upstreams: Option<Vec<String>>,
}

pub fn enable(ws: &Arc<Workspace>, arg: Value) -> Reply {
    let a: Settings = crate::workspace::args(arg)?;
    let on = a.enabled != Some(false);
    let (name, base, model) = match a.id.as_str() {
        "openai-api" => ("OpenAI API", "https://api.openai.com", OPENAI),
        "anthropic-api" => ("Anthropic API", "https://api.anthropic.com", CLAUDE),
        "openrouter" => {
            if on && a.base.as_deref() != Some("https://openrouter.ai/api/v1") {
                return Err("Only https://openrouter.ai/api/v1 has verified price controls.".into());
            }
            let model = a.model.as_deref().unwrap_or("");
            if on
                && (!matches!(model, "openai/gpt-5-nano" | "anthropic/claude-haiku-4.5")
                    || !a
                        .upstreams
                        .as_ref()
                        .is_some_and(|u| !u.is_empty() && u.iter().all(|n| n == "azure" || n == model.split('/').next().unwrap())))
            {
                return Err("Choose a priced model and its permitted upstreams.".into());
            }
            ("OpenRouter", "https://openrouter.ai", model)
        }
        _ => return Err(Fault::missing("provider")),
    };

    let mut record = json!({"id":a.id,"name":name,"enabled":on,"models":[model],"usage":null,"login":null,"state":"blocked","why":"Set a keyring reference and a cap in cents."});
    if on {
        let reference = paths::safe_name(a.reference.as_deref().ok_or("Choose a keyring reference.")?)?;
        let cap = a.cap_cents.filter(|n| (1..=10000).contains(n)).ok_or("Set a cap of 1 to 10000 cents.")?;
        record["base"] = json!(base);
        if a.id == "openrouter" {
            record["upstreams"] = json!(a.upstreams);
        } else if a.base.is_some() || a.upstreams.is_some() || a.model.is_some() {
            return Err("Only OpenRouter accepts routing settings.".into());
        }
        record["reference"] = json!(reference);
        record["capCents"] = json!(cap);
        record["state"] = json!("ready");
        record["why"] = json!("One paid turn. The keyring is checked only after approval.");
    }
    let _guard = asks::DISPATCH.lock().unwrap();
    ws.change(|tx, c| {
        tx.execute("INSERT OR REPLACE INTO engine VALUES(?,?)", params![a.id, record.to_string()])?;
        c.add("engines", "engine", &a.id, record.clone());
        Ok(record)
    })
}

fn lookup(plan: &Value, turn: &Turn) -> Result<Vec<u8>> {
    const LOCKED: &str = "Unlock the keyring and check the API key reference.";
    let start = Instant::now();
    let mut key = paths::output(
        plans::command("/usr/bin/secret-tool").args([
            "lookup",
            "service",
            "bloodline-api",
            "origin",
            plan["base"].as_str().ok_or(LOCKED)?,
            "account",
            plan["reference"].as_str().ok_or(LOCKED)?,
        ]),
        || start.elapsed() > Duration::from_secs(30) || turn.check().is_err(),
    )
    .map_err(|_| LOCKED)?;
    if key.stdout.last() == Some(&b'\n') {
        key.stdout.pop();
    }
    if !key.status.success()
        || !(12..=1024).contains(&key.stdout.len())
        || !key.stdout.iter().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(b))
    {
        return Err(LOCKED.into());
    }
    Ok(key.stdout)
}

// Standard text rates in microdollars per million tokens, Dec 2026.
// Bound the entire model context, not a local guess at tokenization.
fn cents(claude: bool) -> u64 {
    let (context, input, output) = if claude { (200_000, 1_000_000, 5_000_000) } else { (400_000, 50_000, 400_000) };
    (context * input + OUTPUT * output).div_ceil(10_000_000_000)
}

pub fn run(turn: &mut Turn) -> Result<()> {
    let db = turn.ws.store.read();
    let plan = plans::get(&db, &turn.engine)?;
    let personal: bool = db.query_row("SELECT source='user' FROM task WHERE id=?", [&turn.task], |r| r.get(0))?;
    drop(db);
    if !personal || turn.previous.is_some() || turn.scope.access(&turn.ws) == "draft" {
        return Err("Start a separate personal task for each paid request.".into());
    }
    let model = plan["models"][0].as_str().ok_or("Configure an API model first.")?;
    let router = turn.engine == "openrouter";
    let claude = model == CLAUDE;
    if turn.model.as_deref().is_some_and(|m| m != model) {
        return Err("The API model changed.".into());
    }
    let base = plan["base"].as_str().ok_or("Check the API destination.")?;
    let cost = cents(claude || model.starts_with("anthropic/"));
    if plan["capCents"].as_u64().unwrap_or_default() < cost {
        return Err(Fault::new("budget", format!("This call needs a cap of at least {cost} cents.")));
    }
    let (url, body) = if router {
        let (input, output) = if model.starts_with("anthropic/") { (1.0, 5.0) } else { (0.05, 0.40) };
        (
            format!("{base}/api/v1/chat/completions"),
            json!({"model":model,"max_tokens":OUTPUT,
         "provider":{"only":plan["upstreams"],"allow_fallbacks":false,"require_parameters":true,
         "max_price":{"prompt":input,"completion":output,"request":0}},
         "messages":[{"role":"system","content":turn.instructions},{"role":"user","content":turn.input}]}),
        )
    } else if claude {
        (
            format!("{base}/v1/messages"),
            json!({"model":model,"max_tokens":OUTPUT,"system":turn.instructions,"messages":[{"role":"user","content":turn.input}]}),
        )
    } else {
        (
            format!("{base}/v1/chat/completions"),
            json!({"model":model,"max_completion_tokens":OUTPUT,"store":false,"messages":[{"role":"system","content":turn.instructions},{"role":"user","content":turn.input}]}),
        )
    };
    let facts = vec![
        ("Address".into(), url.clone()),
        ("Account".into(), plan["reference"].as_str().ok_or("Missing keyring reference.")?.into()),
        ("Amount".into(), format!("Up to ${:.2}", cost as f64 / 100.)),
        ("Request".into(), body.to_string()),
    ];
    receipts::check(&turn.ws.store.read(), &facts)?;
    let ask = Ask {
        kind: Kind::Act,
        title: format!("Pay for one {model} request?"),
        words: "This bound uses published token prices. Check the rates first. It cannot change your provider’s billing limits.".into(),
        facts: facts.clone(),
        choices: [("yes", "Pay once"), ("no", "No")]
            .into_iter()
            .map(|(key, label)| Choice { key: key.into(), label: label.into(), danger: key == "yes" })
            .collect(),
        ..Default::default()
    };
    let answer = turn.scope.confirm(&turn.ws, ask)?;
    let key = lookup(&plan, turn)?;
    turn.session(&format!("api-{}", turn.task))?;
    turn.data["model"] = json!(model);
    turn.data["reservedCents"] = json!(cost);
    let pending = receipts::record(&turn.ws, &answer, &facts, false)?;
    turn.delivered()?;
    let response = http::paid(&url, body, turn, &plan, key)?;
    let _ = pending.send(200);
    let u = &response["usage"];
    let text = if claude {
        turn.tokens(&u["input_tokens"], &u["output_tokens"], false)?;
        &response["content"][0]["text"]
    } else {
        turn.tokens(&u["prompt_tokens"], &u["completion_tokens"], false)?;
        &response["choices"][0]["message"]["content"]
    };
    turn.text(text.as_str().ok_or("No text returned. Check the provider before trying again.")?, true)
}
