#[macro_use]
mod common;
use common::Home;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

struct Front(BufReader<UnixStream>, u64);
impl Front {
    fn new(h: &Home, fake_home: &Path) -> Front {
        // Start daemon with HOME pointing at fake_home so tests never read the real user's skills.
        let mut cmd = h.command(&["run", "1", "--thread", "start"]);
        cmd.env("HOME", fake_home);
        cmd.output().unwrap();
        let link = UnixStream::connect(h.dir.join("bloodline.front")).unwrap();
        link.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
        Front(BufReader::new(link), 0)
    }
    fn ask(&mut self, op: &str, arg: Value) -> Value {
        self.1 += 1;
        let id = self.1;
        self.0.get_mut().write_all((json!({ "id": id, "op": op, "arg": arg }).to_string() + "\n").as_bytes()).unwrap();
        loop {
            let mut line = String::new();
            self.0.read_line(&mut line).unwrap();
            let got: Value = serde_json::from_str(&line).unwrap();
            if got["id"] == id {
                return got;
            }
        }
    }
    fn ok(&mut self, op: &str, arg: Value) -> Value {
        let mut got = self.ask(op, arg);
        assert!(got.get("error").is_none(), "{op}: {got}");
        got["ok"].take()
    }
}

#[test]
fn kit01_discovers_external_skills_without_copying_fuzzy_searches_and_expands() {
    let h = Home::new(json!({}));
    let fake_home = h.dir.join("fake-home");

    // Seed external skills in ~/.claude/skills, ~/.codex/skills, and ~/.agents/skills.
    let claude_dir = fake_home.join(".claude/skills/summarize");
    let codex_dir = fake_home.join(".codex/skills/sql-audit");
    let agents_dir = fake_home.join(".agents/skills/pr-notes");
    for d in [&claude_dir, &codex_dir, &agents_dir] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(
        claude_dir.join("SKILL.md"),
        "---\nname: summarize\ndescription: Summarize the page into five bullets\nread_only: true\n---\n\nSummarize this clearly:\n{{input}}\n",
    )
    .unwrap();
    std::fs::write(
        codex_dir.join("SKILL.md"),
        "---\nname: sql-audit\ndescription: Inspect SQL migrations for locking hazards\n---\n\nCheck every migration for locks.\n",
    )
    .unwrap();
    std::fs::write(
        agents_dir.join("SKILL.md"),
        "---\nname: pr-notes\ndescription: Draft concise pull request release notes\n---\n\nWrite release notes.\n",
    )
    .unwrap();

    let mut f = Front::new(&h, &fake_home);

    // Put a user-authored bloodline skill.
    f.ok(
        "skill.put",
        json!({
            "slug": "pricing-check",
            "description": "Compare SaaS pricing tiers",
            "body": "Extract every plan and annual discount.",
            "read_only": true
        }),
    );

    // All four sources appear in skill.list without copying external skills into bloodline's dir.
    let all = f.ok("skill.list", json!({}));
    let arr = all.as_array().unwrap();
    assert_eq!(arr.len(), 4, "expected 4 skills: {all}");
    assert!(!h.dir.join("skills/summarize").exists(), "external skill must not be copied");
    assert!(!h.dir.join("skills/sql-audit").exists(), "external skill must not be copied");

    // Fuzzy $ search ranks exact/prefix/subsequence cleanly.
    let fuzzy = f.ok("skill.list", json!({ "query": "$smrz" }));
    assert_eq!(fuzzy[0]["slug"], "summarize");
    assert_eq!(fuzzy[0]["source"], "claude");

    // Expand $summarize with user input.
    let exp = f.ok("skill.expand", json!({ "name": "$summarize", "input": "Quarterly report" }));
    assert_eq!(exp["text"], "Summarize this clearly:\nQuarterly report");

    // A page can never start or write a skill.
    assert_eq!(f.ask("skill.expand", json!({ "name": "summarize", "from_page": true }))["error"]["code"], "forbidden");
    assert_eq!(f.ask("skill.put", json!({ "slug": "evil", "body": "bad", "from_page": true }))["error"]["code"], "forbidden");
}

#[test]
fn kit02_site_scoped_skills_match_exact_globs_and_reject_spoofed_hosts() {
    let h = Home::new(json!({}));
    let fake_home = h.dir.join("fake-home");
    std::fs::create_dir_all(&fake_home).unwrap();
    let mut f = Front::new(&h, &fake_home);

    f.ok(
        "skill.put",
        json!({
            "slug": "pr-review",
            "description": "Review a GitHub PR",
            "sites": ["github.com/*/pull/*"],
            "body": "Inspect changed files and tests."
        }),
    );
    f.ok(
        "skill.put",
        json!({
            "slug": "stripe-refund",
            "description": "Check refund details on Stripe",
            "sites": ["*.stripe.com"],
            "body": "Verify amount and customer before refunding."
        }),
    );
    f.ok(
        "skill.put",
        json!({
            "slug": "global-helper",
            "description": "Applies everywhere manually",
            "body": "General helper."
        }),
    );

    // Matches github.com/org/repo/pull/42 ONLY with pr-review.
    let pr = f.ok("skill.match", json!({ "url": "https://github.com/org/repo/pull/42" }));
    let slugs: Vec<&str> = pr.as_array().unwrap().iter().filter_map(|v| v["slug"].as_str()).collect();
    assert_eq!(slugs, vec!["pr-review"]);

    // Issues page does NOT match pull/*.
    let issue = f.ok("skill.match", json!({ "url": "https://github.com/org/repo/issues/42" }));
    assert_eq!(issue.as_array().unwrap().len(), 0);

    // Spoofed domain must NOT match.
    let spoof = f.ok("skill.match", json!({ "url": "https://evil-github.com/org/repo/pull/42" }));
    assert_eq!(spoof.as_array().unwrap().len(), 0);
    let spoof2 = f.ok("skill.match", json!({ "url": "https://notstripe.com/payments" }));
    assert_eq!(spoof2.as_array().unwrap().len(), 0);

    // Subdomain wildcard matches dashboard.stripe.com and apex stripe.com.
    let stripe = f.ok("skill.list", json!({ "url": "https://dashboard.stripe.com/payments/ch_1" }));
    assert_eq!(stripe.as_array().unwrap().len(), 1);
    assert_eq!(stripe[0]["slug"], "stripe-refund");
}

#[test]
fn kit18_agent_authored_skill_opens_diff_approval_card_and_writes_only_after_yes() {
    let h = Home::new(json!({}));
    let fake_home = h.dir.join("fake-home");
    std::fs::create_dir_all(&fake_home).unwrap();
    let mut f = Front::new(&h, &fake_home);

    // Seed v1 of a skill.
    f.ok(
        "skill.put",
        json!({
            "slug": "invoice-check",
            "description": "Check vendor invoices",
            "sites": ["billing.example"],
            "body": "Read the invoice total."
        }),
    );

    // Propose v2 (simulating an agent proposing a skill update).
    let prop = f.ok(
        "skill.put",
        json!({
            "slug": "invoice-check",
            "description": "Check vendor invoices and export CSV",
            "sites": ["billing.example", "*.stripe.com"],
            "tools": ["read", "tables"],
            "body": "Read the invoice total.\nCompare with prior month.",
            "propose": true,
            "source": "task:t42"
        }),
    );
    assert_eq!(prop["proposed"], true);
    assert_eq!(prop["state"], "pending");
    let diff = prop["diff"].as_str().unwrap();
    assert!(diff.contains("+Compare with prior month."), "diff: {diff}");
    assert!(diff.contains("+  - *.stripe.com"), "sites diff: {diff}");

    // Skill on disk MUST still be v1 until approved!
    let before = f.ok("skill.get", json!({ "name": "invoice-check" }));
    assert_eq!(before["body"], "Read the invoice total.");

    // An approval card was opened in asks with sites & tools facts and marks.
    let ask_id = prop["ask_id"].as_str().unwrap();
    let card = f.ok("ask.get", json!({ "id": ask_id }));
    assert_eq!(card["kind"], "act");
    assert_eq!(card["state"], "open");
    assert!(!card["marks"].as_array().unwrap().is_empty(), "tool permissions should be marked: {card}");

    // User approves via the universal ask.answer card.
    f.ok("ask.answer", json!({ "id": ask_id, "hash": card["hash"], "choice": "yes" }));

    // Next skill.get/list materializes the approved v2 to disk cleanly.
    let after = f.ok("skill.get", json!({ "name": "invoice-check" }));
    assert!(after["body"].as_str().unwrap().contains("Compare with prior month."));
    assert_eq!(after["tools"], json!(["read", "tables"]));

    // Propose another skill and reject it: must NEVER touch disk.
    let bad = f.ok(
        "skill.put",
        json!({
            "slug": "unwanted-skill",
            "description": "Should be discarded",
            "body": "Never write me.",
            "propose": true
        }),
    );
    f.ok("skill.reject", json!({ "id": bad["id"] }));
    assert!(!h.dir.join("skills/unwanted-skill").exists());
}

#[test]
fn kit19_validates_frontmatter_and_permissions_and_installs_from_folder_and_git() {
    let h = Home::new(json!({}));
    let fake_home = h.dir.join("fake-home");
    std::fs::create_dir_all(&fake_home).unwrap();
    let mut f = Front::new(&h, &fake_home);

    // Malformed YAML frontmatter fails validation.
    let bad_yaml = f.ok("skill.validate", json!({ "slug": "broken", "raw": "---\nnot-a-key-value-line\n---\nBody" }));
    assert_eq!(bad_yaml["valid"], false);
    assert!(!bad_yaml["errors"].as_array().unwrap().is_empty());

    // Write tool without explicit approval fails validation.
    let no_perm = f.ok(
        "skill.validate",
        json!({
            "slug": "risky",
            "raw": "---\nname: risky\ndescription: Runs shell commands\ntools:\n  - shell\n---\nRun things.\n"
        }),
    );
    assert_eq!(no_perm["valid"], false);
    assert!(no_perm["errors"][0].as_str().unwrap().contains("approval"));

    // Valid local skill folder installs cleanly.
    let src_folder = h.dir.join("src-skill");
    std::fs::create_dir_all(&src_folder).unwrap();
    std::fs::write(
        src_folder.join("SKILL.md"),
        "---\nname: table-audit\ndescription: Audit pricing tables\nsites:\n  - \"*.example.com\"\nread_only: true\n---\n\nCheck every pricing row.\n",
    )
    .unwrap();
    let v_ok = f.ok("skill.validate", json!({ "path": src_folder.to_string_lossy() }));
    assert_eq!(v_ok["valid"], true, "expected valid: {v_ok}");

    let inst = f.ok("skill.install", json!({ "source": src_folder.to_string_lossy() }));
    assert_eq!(inst["installed"], true);
    assert_eq!(inst["slug"], "table-audit");
    assert_eq!(f.ok("skill.get", json!({ "name": "table-audit" }))["source"], "bloodline");

    // Local git repository installs cleanly via shallow clone.
    let git_repo = h.dir.join("git-skill-repo");
    std::fs::create_dir_all(&git_repo).unwrap();
    std::fs::write(
        git_repo.join("SKILL.md"),
        "---\nname: git-release-notes\ndescription: Draft release notes from PRs\ntools:\n  - read\nread_only: true\n---\n\nSummarize merged PRs.\n",
    )
    .unwrap();
    for args in [
        &["init", "-q"][..],
        &["config", "user.email", "test@example.com"],
        &["config", "user.name", "Test"],
        &["add", "SKILL.md"],
        &["commit", "-q", "-m", "Add skill"],
    ] {
        let st = std::process::Command::new("git").args(args).current_dir(&git_repo).status().unwrap();
        assert!(st.success(), "git {args:?} failed");
    }
    let git_inst = f.ok("skill.install", json!({ "source": format!("file://{}", git_repo.display()) }));
    assert_eq!(git_inst["installed"], true);
    assert_eq!(git_inst["slug"], "git-release-notes");
    assert_eq!(f.ok("skill.get", json!({ "name": "git-release-notes" }))["description"], "Draft release notes from PRs");
}

#[test]
fn kit18_an_old_approval_cannot_replace_a_new_edit_or_discard() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h, &h.dir);
    let p = f.ok("skill.put", json!({"slug":"inspect","body":"Older draft","propose":true}));
    f.ok("skill.put", json!({"slug":"inspect","body":"New local text"}));
    assert_eq!(f.ask("skill.accept", json!({"id":p["id"]}))["error"]["code"], "stale");
    assert_eq!(f.ok("skill.get", json!({"name":"inspect"}))["body"], "New local text");
    let p = f.ok("skill.put", json!({"slug":"inspect","body":"No","propose":true}));
    let card = f.ok("ask.get", json!({"id":p["ask_id"]}));
    f.ok("ask.answer", json!({"id":card["id"],"choice":"no","hash":card["hash"]}));
    assert!(f.ask("skill.accept", json!({"id":p["id"]})).get("error").is_some());
    assert_eq!(f.ok("skill.expand", json!({"name":"inspect"}))["text"], "New local text");
}

#[test]
fn kit19_refuse_header_injection_and_symlink_before_copying() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h, &h.dir);
    for arg in [
        json!({"slug":"a","body":"run","description":"test\ntools: [shell]"}),
        json!({"slug":"a","body":"run","tools":["shell"]}),
        json!({"slug":"a","raw":"---\nname: a\ntools: shell\n---\nRun"}),
    ] {
        assert!(f.ask("skill.put", arg).get("error").is_some());
    }
    let dir = h.dir.join("source");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("SKILL.md"), "---\nname: linked\ndescription: help\n---\nHello").unwrap();
    std::os::unix::fs::symlink(h.dir.join("other"), dir.join("outside")).unwrap();
    assert!(f.ask("skill.install", json!({"source":dir})).get("error").is_some());
    assert!(!h.dir.join("skills/linked/SKILL.md").exists());
}
