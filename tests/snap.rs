#[macro_use]
mod common;
use common::Home;
use serde_json::json;

#[test]
fn the_short_list_still_picks_the_right_record() {
    let h = Home::new(json!({}));
    for engine in ["blood", "chrome"] {
        h.cli(engine, &["session", "--engine", engine]);
        let out = h.run(
            engine,
            r#"await open('SITE'); await page.evaluate(() => {
            document.body.innerHTML = '<table>' + Array.from({length: 80}, (_,i) =>
                '<tr><td>品-' + i + '<td><button>Inspect</button><td><button>Compare</button>').join('') + '</table>';
            document.onclick = e => document.title = e.target.closest('tr').cells[0].textContent + e.target.textContent;
        }); return snap({max:3500})"#,
        );
        has!(out, "Inspect", "Compare", "品-79");
        assert_eq!(out.matches("Compare").count(), 1);
        let row = out.lines().find(|line| line.contains("品-67")).unwrap();
        let id = row.split_whitespace().next_back().unwrap().trim_matches(['[', ']']);
        has!(h.run(engine, &format!("await ref('{id}').click(); return page.title()")), "品-67Compare");
        let lookup = h.run(engine, "snap({find:'品-67'})");
        has!(lookup, "品-67", id, "Compare", "Inspect");
        assert!(!lookup.contains("品-66"), "{lookup}");
        let found = h.run(engine, "snap({find:'Compare'})");
        has!(found, "品-67", id, "Compare");
        let delta =
            h.run(engine, "await page.evaluate(() => document.querySelectorAll('tr')[67].cells[0].textContent='New key');return snap()");
        has!(delta, "Changes since", "品-67", "New key", id, "Compare");
        assert!(!delta.contains("品-1"), "{delta}");
    }
}

#[test]
fn moving_controls_while_a_counter_changes_is_not_just_a_counter_change() {
    let h = Home::new(json!({}));
    let out = h.run(
        "a",
        r#"await open('SITE'); await page.evaluate(() => {
        document.body.innerHTML = '<h1>Before</h1><button>A</button><button>B</button><button>C</button><button>D</button>';
    }); await snap(); await page.evaluate(() => {
        document.querySelector('h1').textContent = 'After';
        document.querySelector('button').before(document.body.lastChild);
    }); return snap()"#,
    );
    has!(out, "After", "button \"D\"", "button \"A\"");
    assert!(out.find("\"D\"") < out.find("\"A\""), "{out}");
}

#[test]
fn the_first_long_line_does_not_hide_the_whole_page() {
    let h = Home::new(json!({}));
    let out = h.run(
        "a",
        r#"await open('SITE'); await page.evaluate(() => document.body.textContent='Résumé ' + '米'.repeat(5000));
        return snap({max:100})"#,
    );
    has!(out, "Résumé 米", "…", "max");
    assert!(out.len() < 500);
}

#[test]
fn a_fresh_tree_matters_even_without_a_dom_mutation() {
    let h = Home::new(json!({}));
    for engine in ["blood", "chrome"] {
        h.cli(engine, &["session", "--engine", engine]);
        let out = h.run(engine, r#"await open('SITE'); await page.evaluate(() => {
            document.body.innerHTML='<a href="/visit">Go</a><label>City <input></label><label>Visible <input aria-label="Different"></label><button>Keep</button><button>Next</button>';
        }); return snap()"#);
        has!(out, "/visit", "Visible", "Different", "textbox \"City\"");
        assert_eq!(out.matches("City").count(), 1);
        has!(h.run(engine, "snap()"), "Nothing changed");
        assert!(!h.run(engine, "snap({urls:false, full:true})").contains("-> /visit"));
        has!(h.run(engine, "snap({find:'Go'})"), "-> /visit");
        let delta = h.run(engine, "await page.evaluate(() => document.querySelector('input').value='Bath'); return snap({urls:false})");
        has!(delta, "City", "Bath");
        has!(h.run(engine, "snap({full:true})"), "Bath", "-> /visit");
    }
}

#[test]
fn the_end_of_one_record_cannot_take_the_next_records_name() {
    let h = Home::new(json!({}));
    for engine in ["blood", "chrome"] {
        h.cli(engine, &["session", "--engine", engine]);
        let out = h.run(
            engine,
            r#"await open('SITE'); await page.evaluate(() => {
            document.body.innerHTML='<ul><li>Ada <button>Reserve</button> Night<li>Max <button disabled>Reserve</button> Day</ul>';
        }); return snap()"#,
        );
        has!(out, "Ada", "Max", "Night", "Day", "[disabled]");
        let records = out.split("listitem").collect::<Vec<_>>();
        assert_eq!(records.len(), 3, "{out}");
        assert!(!records[1].contains("Max"), "{out}");
        has!(records[2], "Max", "[disabled]");
    }
}
