//! `cargo bench` measures what an agent waits for and what a machine pays, on pages served from here.
//! `BLOODLINE=/path/to/another/bloodline cargo bench` measures that one the same way.
#[path = "../tests/common/mod.rs"]
mod common;
use common::Home;
use serde_json::{Value, json};
use std::process::Command;
use std::time::Instant;
use std::{env, thread};

fn ms(f: impl FnOnce()) -> f64 {
    let start = Instant::now();
    f();
    start.elapsed().as_secs_f64() * 1000.0
}
fn times(name: &str, count: usize, mut f: impl FnMut() -> Result<(), String>) {
    let mut all = Vec::new();
    for _ in 0..count {
        let start = Instant::now();
        if let Err(e) = f() {
            return println!("{name:<44}  failed: {}", e.chars().take(70).collect::<String>());
        }
        all.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    all.sort_by(f64::total_cmp);
    println!("{name:<44}{:>9.2} ms {:>9.2} ms p95", all[count / 2], all[count * 95 / 100]);
}
/// Of a process, and of all it started, in MB. Shared pages count once.
fn memory(pid: u64) -> (f64, f64) {
    let out = Command::new("ps").args(["-A", "-o", "pid=,ppid="]).output().unwrap();
    let rows: Vec<(u64, u64)> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| {
            let mut n = l.split_whitespace().map(|n| n.parse().unwrap());
            (n.next().unwrap(), n.next().unwrap())
        })
        .collect();
    let pss = |pid: u64| {
        std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup"))
            .ok()
            .and_then(|t| t.lines().find_map(|l| l.strip_prefix("Pss:")?.split_whitespace().next()?.parse::<f64>().ok()))
            .unwrap_or(0.0)
            / 1024.0
    };
    let mut tree = vec![pid];
    let mut i = 0;
    while i < tree.len() {
        let parent = tree[i];
        tree.extend(rows.iter().filter(|r| r.1 == parent).map(|r| r.0));
        i += 1;
    }
    (pss(pid), tree.iter().map(|p| pss(*p)).sum())
}
/// About as long as a busy news page.
fn page() -> String {
    let rows: String = (0..400).map(|i| format!("<tr><td>{i}.</td><td><a href='/i/{i}'>Story number {i} &amp; what came of it</a> <span>by someone{i}</span></td><td><button>Hide</button></td></tr>")).collect();
    format!("document.body.innerHTML = `<h1>News</h1><input aria-label='Search'><table>{rows}</table>`")
}

fn main() {
    let h = Home::new(json!({}));
    let main = |h: &Home| h.status()["pid"].as_u64().unwrap();
    println!("{}\n", env::var("BLOODLINE").unwrap_or_else(|_| env!("CARGO_BIN_EXE_bloodline").into()));
    println!(
        "{:<44}{:>9.2} ms",
        "first ever call, starts daemon and browser",
        ms(|| {
            h.run("cold", "1");
        })
    );
    times("agent start: MCP server up, tools listed", 20, || {
        let mut c = h.mcp();
        c.ask("initialize", json!({}));
        c.ask("tools/list", json!({}));
        Ok(())
    });
    times("command line: run 1", 30, || {
        h.run("a", "1");
        Ok(())
    });

    let mut c = h.mcp();
    let mut run = |code: &str| {
        let r = c.run(code, "a");
        if r["isError"] == true { Err(r["content"][0]["text"].to_string()) } else { Ok(()) }
    };
    run(&format!("await open('{}'); await page.evaluate({}); return snap()", h.url, json!(page()))).unwrap();
    times("run 1", 300, || run("1"));
    times("run page.title()", 300, || run("page.title()"));
    times("run click", 100, || run("page.getByRole('button').first().click()"));
    times("run snap(), 400 rows", 50, || run("snap({ full: true })"));
    times("run snap(), nothing changed", 50, || run("snap()"));
    times("run open(), small page", 30, || run(&format!("await open('{}/x')", h.url)));

    let (agent, _) = memory(c.pid());
    println!("\n{:<44}{agent:>9.1} MB", "each agent's MCP server");
    println!("{:<44}{:>9.1} MB", "daemon itself, after the runs above", memory(main(&h)).0);
    drop(c);

    let h = Home::new(json!({ "maxJobs": 20 }));
    let mut agents: Vec<_> = (0..20).map(|_| h.mcp()).collect();
    let work = format!(
        "await open('{}'); await page.evaluate({}); const s = await snap(); await page.getByRole('button').first().click(); return s.length",
        h.url,
        json!(page())
    );
    let all = ms(|| {
        thread::scope(|s| {
            for (i, c) in agents.iter_mut().enumerate() {
                let work = &work;
                s.spawn(move || {
                    let r: Value = c.run(work, &format!("t{i}"));
                    assert!(r["isError"] != true, "{r}");
                });
            }
        })
    });
    println!("\n{:<44}{all:>9.2} ms", "20 new threads: open, change, snap, click");
    let (daemon, total) = memory(main(&h));
    println!("{:<44}{daemon:>9.1} MB\n{:<44}{total:>9.1} MB", "daemon itself, 20 threads open", "with its browsers and hosts");
    common::pause(3000);
    println!("{:<44}{:>9.1} MB", "daemon itself, 3 seconds later", memory(main(&h)).0);
}
