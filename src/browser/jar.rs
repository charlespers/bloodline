//! The cookies a request may carry once a task has typed something private: those of the site.
//! Scripts that count visits rewrite theirs all day, so a change is no attack. It just doesn't travel.
use serde_json::{Value, json};
use url::Url;

fn text<'a>(c: &'a Value, k: &str) -> &'a str {
    c[k].as_str().unwrap_or_default()
}
fn covers(domain: &str, host: &str) -> bool {
    match domain.strip_prefix('.') {
        Some(d) => host == d || host.strip_suffix(d).is_some_and(|h| h.ends_with('.')),
        None => host == domain,
    }
}

/// The headers of a held request, with the cookies that belong to its address.
pub fn headers(own: &Value, jar: &[Value], origin: &str, url: &str) -> Value {
    let mut all: Vec<Value> = own
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| !k.eq_ignore_ascii_case("cookie"))
        .map(|(k, v)| json!({"name":k,"value":v}))
        .collect();
    let (Ok(from), Ok(to)) = (Url::parse(origin), Url::parse(url)) else { return json!(all) };
    let (home, host) = (from.host_str().unwrap_or_default(), to.host_str().unwrap_or_default());
    let safe = to.scheme() == "https" || matches!(host, "localhost" | "127.0.0.1");
    let mut mine: Vec<&Value> = jar
        .iter()
        .filter(|c| {
            let path = text(c, "path");
            let below = to.path().strip_prefix(path).is_some_and(|rest| path.ends_with('/') || rest.is_empty() || rest.starts_with('/'));
            // Another site gets only what it would have got from this page.
            let near = from.origin() == to.origin() || covers(text(c, "domain"), home) || text(c, "sameSite") == "None";
            covers(text(c, "domain"), host) && below && near && (safe || c["secure"] != true)
        })
        .collect();
    mine.sort_by_key(|c| std::cmp::Reverse(text(c, "path").len()));
    if !mine.is_empty() {
        let line: Vec<_> = mine.iter().map(|c| format!("{}={}", text(c, "name"), text(c, "value"))).collect();
        all.push(json!({"name":"Cookie","value":line.join("; ")}));
    } else {
        all.push(json!({"name":"Cookie","value":""}));
    }
    json!(all)
}

/// Keeps one Set-Cookie line of the site's answer.
pub fn take(jar: &mut Vec<Value>, origin: &str, line: &str) {
    let host = Url::parse(origin).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default();
    let mut parts = line.split(';').map(str::trim);
    let Some((name, value)) = parts.next().and_then(|p| p.split_once('=')) else { return };
    let mut c = json!({"name":name,"value":value,"domain":host,"path":"/","secure":false,"sameSite":""});
    let mut gone = false;
    let year = 1970 + (crate::jobs::now() / 31_556_952.0) as i32;
    for part in parts {
        let (k, v) = part.split_once('=').unwrap_or((part, ""));
        match k.to_ascii_lowercase().as_str() {
            "domain" if !v.is_empty() => c["domain"] = json!(format!(".{}", v.trim_start_matches('.').to_ascii_lowercase())),
            "path" if v.starts_with('/') => c["path"] = json!(v),
            "secure" => c["secure"] = json!(true),
            "samesite" => c["sameSite"] = json!(v),
            "max-age" => gone |= v.parse::<i64>().is_ok_and(|s| s <= 0),
            "expires" => gone |= v.split([' ', '-']).filter_map(|w| w.parse::<i32>().ok()).any(|y| (1900..year).contains(&y)),
            _ => {}
        }
    }
    if !covers(text(&c, "domain"), &host) {
        return;
    }
    let bare = |c: &Value| text(c, "domain").trim_start_matches('.').to_owned();
    jar.retain(|o| !(o["name"] == c["name"] && o["path"] == c["path"] && bare(o) == bare(&c)));
    if !gone {
        jar.push(c);
    }
}

#[test]
fn the_sites_cookies_and_no_others() {
    let c = |n: &str, d: &str, p: &str, secure| json!({"name":n,"value":"1","domain":d,"path":p,"secure":secure});
    let mut jar = vec![
        c("sid", "shop.test", "/", true),
        c("wide", ".shop.test", "/", false),
        c("admin", "shop.test", "/admin", false),
        c("other", "evil.test", "/", false),
    ];
    let cookies = |jar: &[Value], url: &str| {
        let all = headers(&json!({"Accept":"*/*","Cookie":"leak=2"}), jar, "https://shop.test", url);
        assert_eq!(all[0]["name"], "Accept");
        assert_eq!(all.as_array().unwrap().len(), 2);
        all[1]["value"].as_str().unwrap().to_owned()
    };
    assert_eq!(cookies(&jar, "https://shop.test/pay"), "sid=1; wide=1");
    assert_eq!(cookies(&jar, "http://shop.test/pay"), "wide=1");
    assert_eq!(cookies(&jar, "https://shop.test/admin/x"), "admin=1; sid=1; wide=1");
    assert_eq!(cookies(&jar, "https://shop.test/administrators"), "sid=1; wide=1");
    assert_eq!(cookies(&jar, "https://api.shop.test/"), "wide=1");
    assert_eq!(cookies(&jar, "https://notshop.test/"), "");
    // Third-party cookies go only when they are marked for that.
    assert_eq!(cookies(&jar, "https://evil.test/"), "");
    take(&mut jar, "https://shop.test", "sid=2=; Path=/; HttpOnly; Secure");
    take(&mut jar, "https://shop.test", "wide=; Domain=shop.test; Path=/; Expires=Thu, 01 Jan 1970 00:00:00 GMT");
    take(&mut jar, "https://shop.test", "x=1; Domain=evil.test");
    assert_eq!(cookies(&jar, "https://shop.test/pay"), "sid=2=");
}
