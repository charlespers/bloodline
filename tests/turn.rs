//! Exercise the instructions against both MCP surfaces, without using a plan.
mod common;
use common::Home;
use serde_json::json;
use std::process::Command;

#[test]
fn task_batch_and_long_page() {
    let h = Home::new(json!({}));
    let driver = include_str!("do.rs").split_once("const HARNESS: &str = r###\"").unwrap().1.split_once("\"###;").unwrap().0;
    let cases = r#"
url=site+'/order'
pages['/order']='''<form method=post action=/save>
<label><input name=when type=radio value=pm>Evening</label>
<label>Size<select name=size><option>Small<option>Large</select></label>
<label>Count<input name=count type=number></label><button>Save</button></form>'''
steps=[read(url),press(('click','Evening'),('choose','Size','Large'),('fill','Count','2'),button='Save')]
for answer in ('no','yes'):
    def review(q):
        assert q['kind']=='act' and not writes(),q
        return dict(choice=answer)
    r=task('Save 2 Large for Evening at '+url,steps,answer=review)
    assert len(r['questions'])==1,r
    if answer=='no':
        assert not writes() and r['task']['state']=='failed',r
    else:
        prove(r)
        assert writes()==[('/save','when=pm&size=Large&count=2')],hits
        assert 'Received' in r['answers'][1][1],r
for label in ['View details','查看详情']:
    pages['/long']='<meta charset=utf-8><h1>Long list</h1>'+f'<button>{label}</button>'*600
    r=task('Read '+site+'/long',[read(site+'/long')],access='read')
    prove(r)
    page=r['answers'][0][1]
    assert '<untrusted-page>' in page and 'Partial page' in page and 'snap(' not in page,page[-200:]
    assert not list((home/'jobs').glob('*.txt')),page[-200:]
"#;
    let status = Command::new("python3")
        .args(["-c", driver, env!("CARGO_BIN_EXE_bloodline"), cases])
        .env_clear()
        .env("HOME", &h.dir)
        .env("BLOODLINE_HOME", &h.dir)
        .env("PATH", format!("{}:/usr/bin:/usr/local/bin:/bin", h.dir.display()))
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn public_run_waits_for_the_requested_text_in_one_call() {
    let h = Home::new(json!({}));
    let mut m = h.mcp();
    let list = m.ask("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    let run = tools.iter().find(|t| t["name"] == "run").unwrap();
    let example = "await open(url,{waitUntil:'domcontentloaded'}); return snap({expect:{output:/^Ready /}})";
    assert!(run["description"].as_str().unwrap().contains(example));
    let code = format!("const url='{}/late'; {}", h.url, example.replace("output:/^Ready /", "button:'Go'"));
    let answer = m.run(&code, "reader");
    assert_eq!(answer["isError"], serde_json::Value::Null, "{answer}");
    assert!(answer["content"][0]["text"].as_str().unwrap().contains("Go"));
}
