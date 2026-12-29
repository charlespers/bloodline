//! One validator for model output and record.check. Convert the closed
//! JSON Schema subset to the same fields as a saved schema.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
mod store;
pub use store::*;

fn yes() -> bool {
    true
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Field {
    name: String,
    r#type: String,
    #[serde(default = "yes")]
    required: bool,
    #[serde(default)]
    non_empty: bool,
    #[serde(default)]
    unique: bool,
    min: Option<f64>,
    max: Option<f64>,
    values: Option<Vec<Value>>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    name: String,
    #[serde(default = "yes")]
    strict: bool,
    fields: Vec<Field>,
    #[serde(skip)]
    json_schema: bool,
}
impl Spec {
    fn parse(v: &Value) -> Result<Self> {
        let invalid = || Fault::new("arguments", "Use up to 100 named fields with supported types and constraints.");
        let mut spec: Self = if v.get("items").is_some() {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Schema {
                r#type: String,
                items: Row,
            }
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields, rename_all = "camelCase")]
            struct Row {
                r#type: String,
                properties: BTreeMap<String, Property>,
                #[serde(default)]
                required: Vec<String>,
                additional_properties: Option<bool>,
            }
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Property {
                r#type: String,
                r#enum: Option<Vec<Value>>,
            }
            let Schema { r#type, items: r } = serde_json::from_value(v.clone())?;
            if r#type != "array" || r.r#type != "object" || r.required.iter().any(|k| !r.properties.contains_key(k)) {
                return Err(invalid());
            }
            let fields = r
                .properties
                .into_iter()
                .map(|(name, p)| Field {
                    required: r.required.contains(&name),
                    name,
                    r#type: p.r#type,
                    values: p.r#enum,
                    min: None,
                    max: None,
                    unique: false,
                    non_empty: false,
                })
                .collect();
            Self { name: "rows".into(), strict: r.additional_properties == Some(false), fields, json_schema: true }
        } else {
            serde_json::from_value(v.clone())?
        };
        spec.name = spec.name.trim().into();
        if spec.name.is_empty() || !(1..=100).contains(&spec.fields.len()) {
            return Err(invalid());
        }
        let mut seen = HashSet::new();
        for f in &spec.fields {
            let kind = f.r#type.as_str();
            let basic = matches!(kind, "string" | "boolean" | "number" | "integer" | "null");
            if f.name.trim().is_empty()
                || f.name.len() > 96
                || f.name.contains(char::is_control)
                || !seen.insert(&f.name)
                || !(basic || !spec.json_schema && matches!(kind, "url" | "date" | "enum" | "array" | "object"))
                || kind == "enum" && !f.values.as_ref().is_some_and(|a| a.iter().all(Value::is_string))
                || f.values.as_ref().is_some_and(Vec::is_empty)
                || f.min.zip(f.max).is_some_and(|(a, b)| a > b)
                || (f.min.is_some() || f.max.is_some()) && !matches!(kind, "number" | "integer")
                || f.non_empty && kind != "string"
            {
                return Err(invalid());
            }
        }
        Ok(spec)
    }

    fn errors(&self, rows: &Value) -> Vec<Value> {
        let Some(rows) = rows.as_array() else { return vec![error("format", "Expected an array of records.")] };
        let mut seen = HashSet::new();
        let mut errors = vec![];
        for (i, row) in rows.iter().enumerate() {
            let mut bad = |field: &str, code: &str, why: &str| {
                if errors.len() < 100 {
                    errors.push(
                        json!({"row":i,"field":field,"code":code,"message":format!("Row {}: {field} {why}.",i+1),"got":row.get(field)}),
                    )
                }
            };
            let Some(obj) = row.as_object() else {
                bad("", "type", "expected an object");
                continue;
            };
            if self.strict {
                for key in obj.keys().filter(|k| !self.fields.iter().any(|f| f.name == **k)) {
                    bad(key, "unknown", "was not expected")
                }
            }
            for f in &self.fields {
                let Some(v) = obj.get(&f.name).filter(|v| self.json_schema || !v.is_null() || f.r#type == "null") else {
                    if f.required {
                        bad(&f.name, "missing", "is missing")
                    }
                    continue;
                };
                let valid = match f.r#type.as_str() {
                    "integer" => v.is_i64() || v.is_u64(),
                    "number" => v.is_number(),
                    "boolean" => v.is_boolean(),
                    "array" => v.is_array(),
                    "object" => v.is_object(),
                    "null" => v.is_null(),
                    _ => v.is_string(),
                };
                if !valid {
                    bad(&f.name, "type", &format!("must have type {}", f.r#type))
                } else if f.non_empty && v.as_str().is_some_and(|s| s.trim().is_empty()) {
                    bad(&f.name, "empty", "is blank")
                } else if f.r#type == "url"
                    && !v.as_str().is_some_and(|s| {
                        (s.starts_with("https://") || s.starts_with("http://"))
                            && s.split('/').nth(2).is_some_and(|v| !v.is_empty())
                            && !s.contains(char::is_whitespace)
                    })
                {
                    bad(&f.name, "format", "needs a web address")
                } else if f.r#type == "date" && !date(v.as_str().unwrap()) {
                    bad(&f.name, "format", "needs a date like 2026-01-31")
                } else if f.values.as_ref().is_some_and(|a| !a.contains(v)) {
                    bad(&f.name, "enum", "is not an allowed value")
                } else if v.as_f64().is_some_and(|n| f.min.is_some_and(|m| n < m) || f.max.is_some_and(|m| n > m)) {
                    bad(&f.name, "range", "is outside the allowed range")
                } else if f.unique && !seen.insert((&f.name, v.to_string())) {
                    bad(&f.name, "duplicate", "is repeated")
                }
            }
            if errors.len() >= 100 {
                break;
            }
        }
        errors
    }
}

// The date field accepts an ISO date prefix, also in timestamps.
fn date(s: &str) -> bool {
    s.get(..10).is_some_and(|d| d.bytes().zip(b"0000-00-00").all(|(a, b)| if *b == b'-' { a == *b } else { a.is_ascii_digit() }))
        && (s.len() == 10 || matches!(s.as_bytes()[10], b'T' | b' '))
}
fn error(code: &str, message: &str) -> Value {
    json!({"row":null,"field":null,"code":code,"message":message,"got":null})
}

pub fn instruction(schema: &Value) -> Result<String> {
    Spec::parse(schema)?;
    Ok(format!("\n\nReturn only a JSON array matching this schema. No Markdown.\n{schema}"))
}
pub fn checked(schema: &Value, text: &str) -> Reply {
    let rows: Value =
        serde_json::from_str(text).map_err(|e| format!("Expected a JSON array at line {}, column {}.", e.line(), e.column()))?;
    if let Some(e) = Spec::parse(schema)?.errors(&rows).first() {
        return Err(e["message"].as_str().unwrap().into());
    }
    Ok(rows)
}
