#[macro_use]
mod common;
use common::Home;
use serde_json::json;

#[test]
fn a_hover_cannot_replace_the_reviewed_button_or_send_on_its_behalf() {
    let h = Home::new(json!({"ask":["sh","-c","echo yes"]}));
    h.cli("a", &["session", "--engine", "chrome"]);
    for change in [
        "b.style.marginLeft='400px'",
        "b.replaceWith(b.cloneNode(true))",
        "b.textContent='Other'",
        "b.style.pointerEvents='none'",
        "document.body.insertAdjacentHTML('beforeend','<div style=\"position:fixed;inset:0\"></div>')",
    ] {
        let out = h.run(
            "a",
            &r#"await open('SITE'); await page.evaluate(()=>{
                const b=document.querySelector('#add')
                b.onmousemove=()=>{fetch('/hover',{method:'POST'}).catch(()=>{}); CHANGE}
                document.onmousedown=()=>document.title='pressed'
                document.onclick=()=>fetch('/wrong',{method:'POST'})
            }); try {await approve('#add','Try it')} catch(e) {return [e.message,await page.title()]}"#
                .replace("CHANGE", change),
        );
        has!(out, "Nothing was pressed", "Shop");
    }
    assert_eq!(h.seen("POST"), 0);
    has!(h.run("a",r#"await open('SITE'); await page.evaluate(()=>document.querySelector('#add').onclick=()=>fetch('/right',{method:'POST'})); return approve('#add','Try it')"#),"HTTP 200");
    assert_eq!(h.seen("POST /right"), 1);
}

#[test]
fn retry_aim_not_a_press_or_a_replacement() {
    let h = Home::new(json!({}));
    h.cli("a", &["session", "--engine", "chrome"]);
    for change in [
        "b.style.marginLeft='100px'",
        "const d=document.createElement('div'); d.style='position:fixed;inset:0';document.body.append(d);setTimeout(()=>d.remove(),120)",
        "b.disabled=true;setTimeout(()=>b.disabled=false,60)",
        "b.replaceWith(b.cloneNode(true))",
    ] {
        let out = h.run(
            "a",
            &r#"await open('SITE'); await page.evaluate(()=>{
                const b=document.querySelector('#add')
                b.onmousemove=()=>{b.onmousemove=null; CHANGE}
                document.onmousedown=e=>document.title+=e.target===b?'+':'-'
            }); try {await page.click('#add')} catch(e){return [e.message,await page.title()]}
            return page.title()"#
                .replace("CHANGE", change),
        );
        if change.contains("replaceWith") {
            has!(out, "target changed", "\"Shop\"");
        } else {
            assert_eq!(out.lines().next(), Some("Shop+"), "{out}");
        }
    }
}

#[test]
fn check_again_before_the_second_press_and_after_a_label_changes() {
    let h = Home::new(json!({}));
    h.cli("a", &["session", "--engine", "chrome"]);
    has!(
        h.run(
            "a",
            r#"await open('SITE');await page.evaluate(()=>{
        const b=document.querySelector('#add');
        b.onmousemove=()=>b.textContent='Send'
    });await page.click('#add')"#
        ),
        "needs their yes"
    );
    has!(
        h.run(
            "a",
            r#"await open('SITE');await page.evaluate(()=>{
        const b=document.querySelector('#add');
        b.onclick=()=>b.replaceWith(b.cloneNode(true))
        document.onmousedown=()=>document.title+='+'
    });await page.locator('#add').dblclick()"#
        ),
        "changed"
    );
    assert_eq!(h.run("a", "page.title()").lines().next(), Some("Shop+"));
}

#[test]
fn the_next_step_sees_the_rest_of_a_streamed_document() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::time::Duration;

    let h = Home::new(json!({}));
    h.cli("a", &["session", "--engine", "chrome"]);
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    // Send the rest only once the renderer has run the first script.
    let server = std::thread::spawn(move || {
        let mut stream = None;
        for mut socket in server.incoming().flatten() {
            socket.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            let mut reader = BufReader::new(&socket).lines().map_while(Result::ok);
            let Some(request) = reader.next() else { continue };
            reader.take_while(|line| !line.is_empty()).for_each(drop);
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n").unwrap();
            if request.starts_with("GET /start ") {
                write!(socket, "<body><script>requestAnimationFrame(()=>fetch('/rest'))</script>").unwrap();
                stream = Some(socket);
            } else if request.starts_with("GET /rest ") {
                write!(stream.unwrap(), "<script>document.title='All here'</script>").unwrap();
                break;
            }
        }
    });
    let out = h.run(
        "a",
        &format!("await open('SITE/links'); await page.evaluate(()=>document.querySelector('a').href='http://{address}/start'); await page.click('a'); return page.title()"),
    );
    has!(out, "All here");
    server.join().unwrap();
}

#[test]
fn a_link_that_opens_another_tab_does_not_strand_the_opener() {
    let h = Home::new(json!({}));
    h.cli("a", &["session", "--engine", "chrome"]);
    let out = h.run(
        "a",
        r#"
        await open('SITE')
        await page.evaluate(()=>{window.open('/links')})
        await page.waitForFunction(()=>document.hidden)
        await page.click('#add')
        return [await page.textContent('#count'),await page.evaluate(()=>document.hidden)]
    "#,
    );
    has!(out, r#"["1",true]"#);
}
