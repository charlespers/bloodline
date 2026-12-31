#[macro_use]
mod common;
use common::{Home, job, pause};
use serde_json::json;
use std::time::Instant;

#[test]
fn background_jobs_run_side_by_side_share_cookies_and_leave_the_main_tab_alone() {
    let h = Home::new(json!({}));
    h.run("a", "await open('SITE/main'); await page.evaluate(() => { document.cookie = 'in=1' })");
    let start = Instant::now();
    let ids: Vec<_> = [1, 2]
        .iter()
        .map(|n| {
            job(&h.run_with(
                "a",
                &format!("await open('SITE/{n}'); await sleep(1500); return page.url() + await page.evaluate(() => document.cookie)"),
                &["--background"],
            ))
        })
        .collect();
    assert!(start.elapsed().as_millis() < 1000, "they return at once");
    has!(h.cli("a", &["job", "wait"]), "/1in=1", "/2in=1");
    assert!(start.elapsed().as_millis() < 2900, "not one after the other");
    has!(h.run("a", "page.url()"), "/main\n");
    has!(h.cli("a", &["job", "wait", &ids[0]]), "done");
    has!(h.cli("a", &["job", "list"]), ids[0], ids[1]);
}
#[test]
fn more_jobs_than_allowed_wait_their_turn() {
    let h = Home::new(json!({ "maxJobs": 2 }));
    let all: Vec<_> = (0..4).map(|_| h.run_with("a", "await sleep(1500)", &["--background"])).collect();
    // On a busy machine the first may still be on its way when its answer comes.
    while !h.cli("a", &["job", "list"]).contains("running") {
        pause(20)
    }
    has!(all[2], "queued");
    has!(h.cli("a", &["job", "cancel", &job(&all[2])]), "cancelled before it started");
    has!(h.cli("a", &["job", "wait", &job(&all[3])]), "done");
}
#[test]
fn slow_code_goes_on_as_a_job_and_its_tab_says_it_is_busy() {
    let h = Home::new(json!({}));
    let out = h.run_with("a", "console.log('step 1'); await sleep(1500); return 'finished'", &["--wait", "0.5"]);
    has!(out, "is running", "step 1");
    has!(h.run("a", "1"), "Tab \"main\" is busy");
    has!(h.run_with("a", "1", &["--tab", "other"]), "1\n");
    has!(h.cli("a", &["job", "wait", &job(&out)]), "step 1\nfinished");
    has!(h.cli("a", &["job", "wait", &job(&out)]), "step 1\nfinished"); // now from its file
}
#[test]
fn cancelling_stops_the_work() {
    let h = Home::new(json!({}));
    let id = job(&h.run_with(
        "a",
        "await open('SITE'); for (;;) { await sleep(50); await page.evaluate(() => fetch('/tick')) }",
        &["--background"],
    ));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while h.seen("GET /tick") == 0 {
        assert!(std::time::Instant::now() < end, "it never began");
        pause(20)
    }
    has!(h.cli("a", &["job", "cancel", &id]), "cancelled");
    let ticks = h.seen("GET /tick");
    pause(400);
    assert_eq!(h.seen("GET /tick"), ticks);
}
#[test]
fn cancelling_while_a_page_loads_leaves_no_tab_behind() {
    let h = Home::new(json!({}));
    h.run("a", "await open('SITE')");
    has!(h.run_with("a", "await open('SITE/never')", &["--limit", "0.5"]), "cancelled");
    has!(h.run("a", "context.pages().length"), "1\n");
}
#[test]
fn a_page_that_never_yields_is_ended_at_the_limit() {
    let h = Home::new(json!({}));
    has!(h.run_with("a", "await open('SITE'); return page.evaluate(() => { for (;;); })", &["--limit", "1"]), "cancelled", "limit of 1 s");
    has!(h.run("a", "await open('SITE'); return page.title()"), "Shop");
}
#[test]
fn code_that_never_yields_is_ended_and_other_threads_do_not_notice() {
    let h = Home::new(json!({}));
    h.run("b", "await open('SITE/safe'); state.v = 1");
    let id = job(&h.run_with("a", "for (;;);", &["--wait", "0.2", "--limit", "20"]));
    has!(h.run("b", "page.url() + state.v"), "/safe1\n");
    let start = Instant::now();
    has!(h.cli("a", &["job", "cancel", &id]), "cancelled");
    assert!(start.elapsed().as_millis() < 1000);
    has!(h.run_with("a", "const all = []; for (;;) all.push('x'.repeat(1e6) + all.length)", &["--limit", "20"]), "Error: ");
    has!(h.run("b", "page.url() + state.v"), "/safe1\n");
}
#[test]
fn a_cancelled_job_gives_up_its_place_in_the_queue() {
    let h = Home::new(json!({ "maxJobs": 1 }));
    let first = job(&h.run_with("a", "await sleep(20000)", &["--background"]));
    let second = job(&h.run_with("b", "1", &["--background"]));
    h.cli("b", &["job", "cancel", &second]);
    assert_eq!(h.status()["running"], 1);
    assert_eq!(h.cli("b", &["job", "list"]).matches(&second).count(), 1);
    let third = job(&h.run_with("b", "3", &["--background"]));
    h.cli("a", &["job", "cancel", &first]);
    has!(h.cli("b", &["job", "wait", &third]), "done");
}
#[test]
fn a_job_someone_was_told_about_can_be_asked_for_later() {
    let h = Home::new(json!({}));
    h.run("b", "1");
    std::thread::scope(|s| {
        s.spawn(|| h.run("a", "await sleep(2000); return 'made it'"));
        h.until("the first job", |v| v["running"] == 1);
        let id = job(&h.run("a", "1"));
        h.until("its end", |v| v["running"] == 0);
        has!(h.cli("a", &["job", "wait", &id]), "made it");
    });
}
#[test]
fn tabs_that_a_background_job_opened_close_with_it() {
    let h = Home::new(json!({}));
    for engine in ["blood", "chrome"] {
        h.cli(engine, &["session", "--engine", engine]);
        h.run(engine, "await open('SITE')");
        let id = job(&h.run_with(
            engine,
            "await open('SITE/popup'); await page.click('a'); await sleep(300); return pages().length",
            &["--background"],
        ));
        has!(h.cli(engine, &["job", "wait", &id]), "\n3");
        has!(h.run(engine, "pages().length"), "1\n");
    }
}
#[test]
fn endless_output_is_cut_off() {
    let h = Home::new(json!({}));
    let out = h.run_with("a", "const s = 'x'.repeat(1 << 20); for (let i = 0; i < 40; i++) console.log(s); return 'end'", &["--max", "20"]);
    let size = out.split("… ").nth(1).unwrap().split(' ').next().unwrap().parse::<usize>().unwrap();
    assert!((7 << 20..9 << 20).contains(&size), "{size}");
}

#[test]
fn job_progress_and_saved_results_do_not_copy_the_script() {
    let h = Home::new(json!({}));
    let start = h.run_with("a", "const password = 'stand-in-secret'; await sleep(500); return 42", &["--background"]);
    let id = job(&start);
    let list = h.cli("a", &["job", "list"]);
    has!(h.cli("a", &["job", "wait", &id]), "42");
    let file = std::fs::read_to_string(h.dir.join("jobs").join(format!("{id}.json"))).unwrap();
    assert_eq!(serde_json::from_str::<serde_json::Value>(&file).unwrap()["code"], "", "older versions require this field");
    for text in [start, list, file] {
        assert!(!text.contains("stand-in-secret"), "{text}");
    }
}

#[test]
fn a_full_disk_does_not_lose_a_finished_job_or_repeat_its_work() {
    let h = Home::new(json!({}));
    h.run("a", "return 1");
    let jobs = h.dir.join("jobs");
    std::fs::remove_dir(&jobs).unwrap();
    std::fs::write(&jobs, "").unwrap();
    let id = job(&h.run_with("a", "await open('SITE/once'); await sleep(100); return 'saved answer'", &["--background"]));
    common::until("request", || (h.seen("GET /once") == 1).then_some(()));
    pause(1000);
    let waiting = h.cli("a", &["job", "wait", &id, "--wait", "0"]);
    has!(waiting, "waiting to save");
    std::fs::remove_file(&jobs).unwrap();
    std::fs::create_dir(&jobs).unwrap();
    has!(h.cli("a", &["job", "wait", &id, "--wait", "10"]), "saved answer");
    assert_eq!(h.seen("GET /once"), 1);
    h.cli("", &["stop"]);
    has!(h.cli("a", &["job", "wait", &id]), "saved answer");
}

#[test]
fn cancelling_a_hung_chrome_job_finishes_before_the_cancel_reply() {
    let h = Home::new(json!({}));
    has!(h.cli("a", &["session", "--engine", "chrome"]), "Engine: chrome");
    h.run("a", "await open('SITE');await page.evaluate(()=>localStorage.setItem('name','ready'))");
    let id = job(&h.run_with("a", "await open('SITE/never')", &["--background"]));
    common::until("hung navigation", || (h.seen("GET /never") > 0).then_some(()));
    has!(h.cli("a", &["job", "cancel", &id]), "cancelled in");
    h.cli("a", &["session", "stop"]);
    has!(h.run("a", "return page.evaluate(()=>localStorage.name)"), "ready");
}
