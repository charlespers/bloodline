// Look once, before any interaction. Never let the model select a subset,
// build a URL, or turn a link into permission to visit another site.
use super::*;

pub(super) fn wanted(words: &str, page: &url::Url) -> bool {
    static FILES: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?i)\b(pdfs?|invoices?|bills?|statements?|receipts?|rechnungen|vat|mwst|netto)\b").unwrap());
    words.lines().filter(|line| FILES.is_match(line)).any(|line| {
        let mut named = Named::default();
        named.add(page, line, &Value::Null, false);
        named.exact || !line.contains("://")
    })
}

const LINKS: &str = r#"(()=>{
    const files=new Set(), other=new Set();
    for(const a of document.links){
        if(!(a instanceof HTMLAnchorElement) || a.origin!==location.origin || a.username || a.password ||
            !a.checkVisibility({opacityProperty:true,visibilityProperty:true}) || bl.acts(a))continue;
        const url=a.href.split('#')[0];
        if(url===location.href.split('#')[0])continue;
        const file=a.type==='application/pdf' || a.hasAttribute('download') || /\.pdf$/i.test(a.pathname)
            || /\b(pdf|download|invoice|bill|statement|rechnung)\b/i.test(a.innerText);
        if(file)files.add(url);
        else if(other.size<11)other.add(url);
        if(files.size>10)break;
    }
    return [[...files],other.size<=10?[...other]:[]];
})()"#;

const FETCH: &str = r#"async (urls,known)=>Promise.all(urls.map(async (url,i)=>{
    try {
        const get=method=>fetch(url,{method,mode:'same-origin',credentials:'omit',redirect:'error',
            referrerPolicy:'no-referrer',signal:AbortSignal.timeout(5000)});
        const pdf=r=>r.status===200 && /^application\/pdf\s*(;|$)/i.test(r.headers.get('Content-Type'));
        if(i>=known && !pdf(await get('HEAD')))return false;
        const r=await get('GET');
        if(!pdf(r))return null;
        const reader=r.body.getReader(), chunks=[];
        let size=0;
        for(;;){
            const {done,value}=await reader.read();
            if(done)break;
            if((size+=value.length)>2097152){reader.cancel();return null}
            chunks.push(value);
        }
        return new Uint8Array(await new Blob(chunks).arrayBuffer()).toBase64();
    } catch {return null}
}))"#;

fn text_of(ws: &Arc<Workspace>, path: &std::path::Path, url: &str, data: &[u8]) -> Result<String> {
    if !data.starts_with(b"%PDF-") {
        return Err("Not a PDF.".into());
    }
    paths::write_private(path, data)?;
    let v = ws.call(Caller::Front, "page.pdf", json!({"path":path}))?;
    let text = v["text"].as_str().filter(|s| !s.is_empty() && s.len() <= 16384).ok_or("No short text.")?;
    Ok(marked("untrusted-pdf", url, text))
}

impl Scope {
    /// Chrome doesn't open an address that sends its PDF as a file. It is fetched once more, alone: no cookies, no redirects.
    pub(super) fn sent_pdf(&self, ws: &Arc<Workspace>, url: &str) -> Reply {
        let dir = paths::TempDir::new()?;
        let path = dir.0.join("page.pdf");
        let mut cmd = std::process::Command::new("curl");
        // -q must come first: never load a user's curlrc, credentials or output paths.
        cmd.args([
            "-q",
            "-gsSf",
            "--proto",
            "=http,https",
            "--max-time",
            "15",
            "--max-filesize",
            "10485760",
            "-w",
            "%{http_code} %{content_type}",
        ]);
        let out = cmd.arg("-o").arg(&path).arg("--").arg(url).output().map_err(|e| e.to_string())?;
        let kind = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
        if self.over() || !out.status.success() || !kind.starts_with("200 application/pdf") {
            return Err(Fault::new("refused", "This address sends a file, and no PDF. To save it, press its link with download."));
        }
        let data = std::fs::read(&path).map_err(|e| e.to_string())?;
        let text = text_of(ws, &path, url, &data);
        Ok(text.map_err(|_| Fault::new("refused", "This PDF has no text that can be read."))?.into())
    }
    pub(super) fn linked_pdfs(&self, ws: &Arc<Workspace>, key: &str, at: &str, mut answer: String, review: bool) -> Reply {
        let (browser, tab) = ws.daemon()?.page_of(&self.browser).ok_or("The page closed.")?;
        let over = || self.over() || asks::blocked(at) || self.asks.lock().unwrap().contains_key(key);
        let world = browser.call(
            Some(&tab.session),
            "Page.createIsolatedWorld",
            json!({"frameId":tab.target,"worldName":"bloodline"}),
            crate::session::SOON,
        )?;
        let eval = |expression: String| -> Reply {
            let args = json!({"contextId":world["executionContextId"],"expression":expression,"returnByValue":true,"awaitPromise":true});
            let raw = browser.call_until(Some(&tab.session), "Runtime.evaluate", args, Duration::from_secs(12), over)?;
            let mut r: Value = serde_json::from_str(raw.get())?;
            if !r["result"]["value"].is_array() {
                return Err("The PDF page changed.".into());
            }
            Ok(r["result"]["value"].take())
        };
        let (mut urls, other): (Vec<String>, Vec<String>) = if answer.is_empty() {
            (vec![at.into()], vec![])
        } else {
            serde_json::from_value(eval(format!("location.href==={} && {LINKS}", json!(at)))?)?
        };
        let known = urls.len();
        if known + other.len() <= 10 {
            urls.extend(other);
        }
        if urls.is_empty() {
            return Ok(answer.into());
        }
        if urls.len() > 10 {
            return Err(Fault::new("refused", "More than ten PDFs. Choose a smaller list."));
        }
        for url in &urls {
            if url.len() > 2048 || crate::session::origin(url) != crate::session::origin(at) || asks::blocked(url) {
                return Err("Check the PDF address.".into());
            }
            // Respect a prior site refusal and a read-only task's exact URL list.
            if !self.permission(ws, &url::Url::parse(url).map_err(|_| "Check the PDF address.")?, false)?.1 && self.access(ws) == "read" {
                return Err("Use an address from the task.".into());
            }
        }
        if review {
            let mut ask = crate::ask::card(
                asks::Kind::Question,
                "Read these PDFs once?",
                "Check these addresses for PDFs. No sign-in. Text goes to this task’s plan.",
                "Read PDFs",
            );
            ask.choices[0].danger = true;
            ask.facts = urls.iter().map(|u| ("Link".into(), u.clone())).collect();
            let id = self.open(ws, key, ask)?;
            if !self.wait(ws, key, &id).is_some_and(|a| a.choice == "yes") || over() {
                return Err(self.refused("The PDFs were not opened."));
            }
        }
        if over() {
            return Err("Stopped".into());
        }
        let files = eval(format!("({FETCH})({},{known})", json!(urls)))?;
        let dir = paths::TempDir::new()?;
        let path = dir.0.join("page.pdf");
        let mut missing = 0;
        for (i, url) in urls.iter().enumerate() {
            if over() {
                return Err("Stopped".into());
            }
            if files[i] == false {
                continue;
            }
            let extract = || text_of(ws, &path, url, &crate::script::decode(files[i].as_str().ok_or("No PDF.")?)?);
            if !answer.is_empty() {
                answer.push('\n');
            }
            answer.push_str(&extract().unwrap_or_else(|_| {
                missing += 1;
                marked("untrusted-pdf", url, "No text available.")
            }));
        }
        if missing > 0 {
            let found = files.as_array().unwrap().iter().filter(|v| **v != false).count();
            let why = format!("Could not read {missing} of {found} PDFs. Check the files in Chrome.");
            if missing == found {
                return Err(Fault::new("refused", why));
            }
            self.web.lock().unwrap().failure = Some(why);
        }
        Ok(answer.into())
    }
}
