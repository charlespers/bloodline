use super::*;

// BiDi has no accessibility tree. Use the same names, roles and visibility
// as locators. References are per document; replacing a node loses its ref.
const MARK: &str = r#"e=>{
 const ids=bl.ids??=new WeakMap(), refs=bl.refs??=new Map();
 if(!ids.has(e)) {
   const id=Math.floor(Math.random()*2**48);
   ids.set(e,id);refs.set(id,new WeakRef(e));
 }
 return ids.get(e);
}"#;
const OUTLINE: &str = r#"(root,mark)=>{
 const nodes=[];
 function visit(e,depth) {
   if(!e || depth>180 || nodes.length>=20000) return;
   const nodeId=String(nodes.length);
   if(e.nodeType===3) {
     if(!e.data.trim())return;
     nodes.push({nodeId,role:{value:"StaticText"},name:{value:e.data}});
     return nodeId;
   }
   if(e.nodeType!==1 || /^(SCRIPT|STYLE|NOSCRIPT|HEAD|TEMPLATE)$/.test(e.tagName) ||
      e.hidden || e.getAttribute('aria-hidden')==='true' || getComputedStyle(e).display==='none' || getComputedStyle(e).visibility!=='visible')return;
   const role=bl.visible(e)?bl.role(e):'';
   const node={nodeId,role:{value:role}};
   nodes.push(node);
   if(role && !/^(paragraph|row|table|list|listitem|article|cell|columnheader|main|form|navigation|region)$/.test(role)){
     node.backendDOMNodeId=mark(e);
     node.name={value:bl.name(e).slice(0,2000)};
     if(e.type!=='password' && /^(textbox|searchbox|spinbutton|combobox)$/.test(role))node.value={value:e.value??''};
     node.properties=[];
     for(const [name,value] of Object.entries({checked:e.checked,disabled:e.disabled,selected:e.selected,expanded:e.getAttribute('aria-expanded'),url:e.href,level:role==='heading'?e.tagName[1]:null}))
       if(value!=null)node.properties.push({name,value:{value:String(value)}});
   }
   node.childIds=Array.from((e.shadowRoot??e).childNodes,c=>visit(c,depth+1)).filter(Boolean);
   return nodeId;
 }
 visit(root,0);return JSON.stringify({nodes});
}"#;

pub(super) fn post(b: &Browser, id: u64, s: &str, method: &str, p: Value) {
    let target = json!({"context":s,"sandbox":"bloodline"});
    let eval = |expression: String| json!({"expression":expression,"target":target,"awaitPromise":true});
    let arg = match method {
        "Page.captureScreenshot" => {
            let mut opts = json!({"context":s,"format":{"type":if p["format"]=="jpeg" {"image/jpeg"} else {"image/png"}}});
            if let Some(q) = p["quality"].as_f64() {
                opts["format"]["quality"] = (q / 100.).into()
            }
            if p["captureBeyondViewport"] == true {
                opts["origin"] = "document".into()
            }
            if p["clip"].is_object() {
                opts["clip"] = p["clip"].clone();
                opts["clip"]["type"] = "box".into()
            }
            return b.send_bidi("browsingContext.captureScreenshot", opts, move |b, r| b.reply(id, r));
        }
        // One editor transaction. Synthesizing keys would also interpret
        // literal WebDriver key codes in text as commands.
        "Input.insertText" => {
            eval(format!("if(!document.execCommand('insertText',false,{}))throw Error('The field did not take the text.')", p["text"]))
        }
        "Input.dispatchMouseEvent" | "Input.dispatchKeyEvent" => return input(b, id, s, method, p),
        "Runtime.releaseObjectGroup" => eval("globalThis.objects?.forEach((_,k,m)=>{if(!k.startsWith('keep'))m.delete(k)})".into()),
        "Runtime.releaseObject" => eval(format!("globalThis.objects?.delete({})", p["objectId"])),
        "Runtime.evaluate" => {
            if p["contextId"].is_null() {
                json!({"expression":p["expression"],"target":{"context":s},"awaitPromise":p["awaitPromise"]==true,"userActivation":p["userGesture"]==true})
            } else {
                eval(p["expression"].as_str().unwrap_or("").into())
            }
        }
        "Runtime.callFunctionOn" => {
            let args: Vec<_> = p["arguments"].as_array().into_iter().flatten().map(|a| &a["value"]).collect();
            let f = p["functionDeclaration"].as_str().unwrap_or("");
            let object = &p["objectId"];
            eval(format!(
                "(()=>{{if(!globalThis.objects?.has({object})) throw Error('Could not find object');return ({f}).apply(objects.get({object}),{})}})()",
                json!(args)
            ))
        }
        "DOM.describeNode" => eval(format!("({MARK})(objects.get({}))", p["objectId"])),
        "DOM.resolveNode" => eval(format!("bl.refs?.get({})?.deref()", p["backendNodeId"])),
        "Accessibility.getFullAXTree" | "Accessibility.queryAXTree" => {
            let root =
                if let Some(n) = p["backendNodeId"].as_u64() { format!("bl.refs?.get({n})?.deref()") } else { "document.body".into() };
            eval(format!("({OUTLINE})({root},{MARK})"))
        }
        "DOMStorage.getDOMStorageItems" | "DOMStorage.setDOMStorageItem" | "DOMStorage.clear" => {
            let action = match method {
                "DOMStorage.clear" => "localStorage.clear()".into(),
                "DOMStorage.setDOMStorageItem" => format!("localStorage.setItem({},{})", p["key"], p["value"]),
                _ => "Object.entries(localStorage)".into(),
            };
            eval(format!("if(location.origin!=={}) throw Error('Wrong origin');{action}", p["storageId"]["securityOrigin"]))
        }
        _ => return b.reply(id, Err(format!("{method} is not available in Firefox."))),
    };
    let mut arg = arg;
    let keep = method == "Runtime.evaluate" && p["contextId"].is_string() && p.get("returnByValue").is_none();
    let pinned = keep || method == "DOM.resolveNode" || p["returnByValue"] == false;
    if pinned {
        let id = if keep { format!("keep{id}") } else { id.to_string() };
        arg["expression"] = format!(
            "(o=>{{if(!o||typeof o!=='object')return o;globalThis.objects??=new Map();objects.set('{id}',o);return '{id}'}})({})",
            arg["expression"].as_str().unwrap_or("")
        )
        .into()
    }
    let kind = method.to_string();
    b.send_bidi("script.evaluate", arg, move |b, r| {
        b.reply(
            id,
            r.and_then(|v| {
                if v["type"] == "exception" {
                    return Err(v["exceptionDetails"]["text"].as_str().unwrap_or("Firefox script failed.").into());
                }
                let x = plain(&v["result"]);
                Ok(match kind.as_str() {
                    "Accessibility.getFullAXTree" | "Accessibility.queryAXTree" => {
                        serde_json::from_str(x.as_str().unwrap_or("")).map_err(|e| e.to_string())?
                    }
                    "DOM.resolveNode" if x.is_null() => return Err("No node for this reference. Use snap again.".into()),
                    "DOM.resolveNode" => json!({"object":{"objectId":x}}),
                    "DOM.describeNode" => json!({"node":{"backendNodeId":x}}),
                    "DOMStorage.getDOMStorageItems" => json!({"entries":x}),
                    _ if pinned && x.is_string() => json!({"result":{"objectId":x}}),
                    _ if v["result"]["type"] == "undefined" => json!({"result":{}}),
                    _ => json!({"result":{"value":x}}),
                })
            }),
        )
    })
}
fn plain(v: &Value) -> Value {
    let values = || v["value"].as_array().into_iter().flatten();
    match v["type"].as_str() {
        Some("object" | "map") => Value::Object(values().filter_map(|pair| Some((pair[0].as_str()?.into(), plain(&pair[1])))).collect()),
        Some("array" | "set") => Value::Array(values().map(plain).collect()),
        _ => v["value"].clone(),
    }
}

fn input(b: &Browser, id: u64, s: &str, method: &str, p: Value) {
    let n = |k: &str| p[k].as_f64().unwrap_or_default().round() as i32;
    let (x, y) = (n("x"), n("y"));
    let button = match p["button"].as_str() {
        Some("right") => 2,
        Some("middle") => 1,
        _ => 0,
    };
    let movement = json!({"type":"pointerMove","x":x,"y":y,"duration":0});
    let kind = p["type"].as_str().unwrap_or("");
    let (source, actions) = if method == "Input.dispatchMouseEvent" {
        match kind {
            "mousePressed" => ("pointer", vec![movement, json!({"type":"pointerDown","button":button})]),
            "mouseReleased" => ("pointer", vec![json!({"type":"pointerUp","button":button})]),
            "mouseWheel" => ("wheel", vec![json!({"type":"scroll","x":x,"y":y,"deltaX":n("deltaX"),"deltaY":n("deltaY")})]),
            _ => ("pointer", vec![movement]),
        }
    } else {
        let mut keys = vec![];
        let mut press = |value: char| {
            keys.push(json!({"type":"keyDown","value":value}));
            keys.push(json!({"type":"keyUp","value":value}));
        };
        if kind != "keyUp" {
            let key = p["key"].as_str().unwrap_or("");
            let value = match key {
                "Enter" => '\u{e007}',
                "Backspace" => '\u{e003}',
                "Tab" => '\u{e004}',
                "Escape" => '\u{e00c}',
                "Delete" => '\u{e017}',
                "ArrowLeft" => '\u{e012}',
                "ArrowUp" => '\u{e013}',
                "ArrowRight" => '\u{e014}',
                "ArrowDown" => '\u{e015}',
                "Home" => '\u{e011}',
                "End" => '\u{e010}',
                "PageUp" => '\u{e00e}',
                "PageDown" => '\u{e00f}',
                _ if key.chars().count() == 1 => key.chars().next().unwrap(),
                _ => return b.reply(id, Err("Unknown Firefox key.".into())),
            };
            press(value);
        }
        if keys.is_empty() {
            return b.reply(id, Ok(json!({})));
        }
        ("key", keys)
    };
    let mut actions = actions;
    if source == "key" {
        for (mask, value) in [(1, '\u{e00a}'), (2, '\u{e009}'), (4, '\u{e03d}'), (8, '\u{e008}')] {
            if n("modifiers") & mask != 0 {
                actions.insert(0, json!({"type":"keyDown","value":value}));
                actions.push(json!({"type":"keyUp","value":value}));
            }
        }
    }
    b.send_bidi("input.performActions", json!({"context":s,"actions":[{"type":source,"id":source,"actions":actions}]}), move |b, r| {
        b.reply(id, r)
    })
}
