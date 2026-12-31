#![cfg(target_os = "linux")]
mod common;

use common::Home;
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

struct Desk(Home);
impl Desk {
    fn new(tools: &str) -> Self {
        let d = Self(Home::new(json!({})));
        fs::create_dir_all(d.file("bin")).unwrap();
        for tool in tools.split_whitespace() {
            std::os::unix::fs::symlink("/bin/false", d.file("bin").join(tool)).unwrap();
        }
        d
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.dir.join("home").join(name)
    }
    fn put(&self, name: &str, text: &str) {
        let path = self.file(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fn get(&self, name: &str) -> String {
        fs::read_to_string(self.file(name)).unwrap()
    }
    fn setup(&self) -> Command {
        let mut c = self.0.command(&["setup", "agents"]);
        c.env("HOME", self.file("")).env("PATH", self.file("bin"));
        c
    }
    fn run(&self, args: &str, success: bool) -> String {
        let out = self.setup().args(args.split_whitespace()).output().unwrap();
        let text = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        assert_eq!(out.status.success(), success, "{text}");
        text
    }
}
const ALL: &str = "claude codex cursor-agent opencode gemini agy copilot grok kimi vibe amp zed code windsurf goose crush t3";
#[test]
fn every_format_and_one_confirmation() {
    let d = Desk::new(ALL);
    d.put(".config/Code/User/mcp.json", "{}");
    let plan = d.run("--plan --yes", true);
    assert_eq!(plan, d.run("", true).replace("Apply these changes? [y/N] ", ""));
    assert!(!d.file(".claude.json").exists());
    assert!(!d.0.dir.join("copies").exists());
    let applied = d.run("--yes", true);
    assert!(applied.contains("Restart"));
    for (name, key) in [
        (".claude.json", "/mcpServers"),
        (".cursor/mcp.json", "/mcpServers"),
        (".config/opencode/opencode.json", "/mcp/servers"),
        (".gemini/settings.json", "/mcpServers"),
        (".gemini/config/mcp_config.json", "/mcpServers"),
        (".copilot/mcp-config.json", "/mcpServers"),
        (".kimi-code/mcp.json", "/mcpServers"),
        (".config/amp/settings.json", "/amp.mcpServers"),
        (".config/zed/settings.json", "/context_servers"),
        (".config/Code/User/mcp.json", "/servers"),
        (".config/devin/mcp_config.json", "/mcpServers"),
        (".config/crush/crush.json", "/mcp"),
        (".t3/userdata/settings.json", "/mcpServers"),
    ] {
        let raw = d.get(name);
        let doc: Value = serde_json::from_str(&raw).unwrap();
        let server = &doc.pointer(key).unwrap()["bloodline"];
        if key == "/mcp/servers" {
            assert_eq!(server["command"][1], "mcp")
        } else {
            assert_eq!(server["args"], json!(["mcp"]), "{raw}")
        }
        assert!(plan.contains(name));
    }
    for path in [".codex/config.toml", ".grok/config.toml", ".vibe/config.toml"] {
        let doc: Value = toml::from_str(&d.get(path)).unwrap();
        let servers = &doc["mcp_servers"];
        let server = if path.contains("vibe") { &servers[0] } else { &servers["bloodline"] };
        assert_eq!(server["args"], json!(["mcp"]));
    }
    assert!(d.get(".config/goose/config.yaml").contains("bloodline"));
    assert!(d.run("--yes", true).contains("Nothing was changed."));
    d.run("--remove --yes", true);
    assert_eq!(d.get(".config/Code/User/mcp.json"), "{}");
    assert!(!d.file(".codex/config.toml").exists());
    assert!(d.run("--remove --yes", true).contains("Nothing was changed."));
}

#[test]
fn keep_other_settings_before_and_after_our_edit() {
    let d = Desk::new("");
    let files = [
        (".cursor/mcp.json", r#"{/* personal */"mcpServers":{"one": {}, "two": {},}, "note":"mine"}"#),
        (".config/opencode/opencode.jsonc", "{ // personal\n \"mcp\":{\"servers\":{\"one\":{}, \"two\":{}}}, \"note\":\"mine\"}"),
        (".codex/config.toml", "# personal\nnote='mine'\n[mcp_servers.one]\ncommand='first'\n[mcp_servers.two]\ncommand='second'\n"),
        (".vibe/config.toml", "# personal\nnote='mine'\n[[mcp_servers]]\nname='one'\n[[mcp_servers]]\nname='two'\n"),
        (".config/goose/config.yaml", "# personal\nnote: mine\nextensions:\n  one:\n    enabled: false\n  two:\n    enabled: true\n"),
    ];
    for (path, text) in files {
        d.put(path, text);
    }
    let out = d.run("--yes", true);
    assert!(!out.contains("personal"));
    assert_eq!(out.matches("Backup:").count(), files.len());
    for (path, _) in files {
        let added = d.get(path);
        assert!(added.contains("bloodline"), "{added}");
        d.put(path, &added.replace("mine", "later"));
    }
    d.run("--remove --yes", true);
    for (path, _) in files {
        let after = d.get(path);
        assert!(after.contains("personal") && after.contains("later") && !after.contains("bloodline"), "{path} {after}");
        assert!(after.find("one").unwrap() < after.find("two").unwrap());
    }
}

#[test]
fn refuse_a_second_writer_links_and_collisions() {
    let d = Desk::new("cursor");
    let path = ".cursor/mcp.json";
    let mut child = d.setup().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut preview = String::new();
    out.read_line(&mut preview).unwrap();
    out.read_line(&mut preview).unwrap();
    assert!(preview.contains("/bloodline"));
    d.put(path, "{}");
    child.stdin.take().unwrap().write_all(b"yes\n").unwrap();
    assert!(!child.wait().unwrap().success());
    assert_eq!(d.get(path), "{}");
    d.put(".grok/config.toml", "bad = ((private");
    let conflict = r#"{"mcpServers":{"bloodline":{"command":"private"}}}"#;
    d.put(path, conflict);
    std::os::unix::fs::symlink(d.file(path), d.file(".claude.json")).unwrap();
    let plan = d.run("--yes", false);
    assert!(!plan.contains("private"));
    assert_eq!(plan.matches("Skipped").count(), 3);
    assert_eq!(d.get(path), conflict);
    assert!(d.file(".claude.json").is_symlink());
}

#[test]
fn undo_only_what_we_own() {
    let d = Desk::new("cursor codex");
    d.put(".t3/userdata/settings.json", r#"{"mcpServers":{"bloodline":{"command":"bloodline","args":["mcp"]}}}"#);
    d.run("--yes", true);
    let path = ".codex/config.toml";
    let edited = d.get(path) + "\n[mcp_servers.bloodline.env]\nX='mine'\n";
    d.put(path, &edited);
    let cursor = d.get(".cursor/mcp.json").replace("\"mcp\"", "\"mine\"");
    d.put(".cursor/mcp.json", &cursor);
    let out = d.run("--yes --remove", false);
    assert_eq!(out.matches("Skipped").count(), 2);
    assert_eq!(d.get(path), edited);
    assert_eq!(d.get(".cursor/mcp.json"), cursor);
    assert!(d.get(".t3/userdata/settings.json").contains("bloodline"));
}

#[test]
fn reconnect_by_conversation_never_by_folder_or_trace() {
    let d = Desk::new("grok cursor");
    d.run("--yes", true);
    let doc: Value = toml::from_str(&d.get(".grok/config.toml")).unwrap();
    let server = &doc["mcp_servers"]["bloodline"];
    let mut mcp = Command::new(server["command"].as_str().unwrap());
    mcp.arg(server["args"][0].as_str().unwrap())
        .env_clear()
        .env("BLOODLINE_HOME", &d.0.dir)
        .env("HOME", d.file(""))
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("GROK_SESSION_ID", "grok-one");
    let mut child = mcp.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let code = format!("await open('{}'); state.title=await page.title(); return state.title", d.0.url);
    let call = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"run","arguments":{"code":code}}});
    writeln!(child.stdin.as_mut().unwrap(), "{call}").unwrap();
    let mut reply = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut reply).unwrap();
    assert!(reply.contains("Shop"), "{reply}");
    drop(child.stdin.take());
    child.wait().unwrap();
    let read = |key: &str, value: &str| {
        let out = d.0.command(&["run", "return state.title || 'empty'"]).env(key, value).output().unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    };
    assert!(read("GROK_SESSION_ID", "grok-one").contains("Shop"));
    assert!(read("GROK_SESSION_ID", "grok-two").contains("empty"));
    d.0.run("cursor-one", "state.title='Cursor'");
    assert!(read("CURSOR_CONVERSATION_ID", "cursor-one").contains("Cursor"));
    assert!(read("CURSOR_TRACE_ID", "cursor-one").contains("empty"));
}

#[test]
fn shared_instruction_shown_once_and_edited_skill_kept() {
    let d = Desk::new(ALL);
    let shown = d.run("--yes", true);
    assert_eq!(shown.matches("Use bloodline instead of curl").count(), 1);
    let skill = "skills/bloodline/SKILL.md";
    for root in [".agents", ".claude", ".copilot", ".gemini/config"] {
        let file = format!("{root}/{skill}");
        let body = d.get(&file);
        assert!(shown.contains(&file) && shown.contains(&body));
        for part in ["read", "run", "session", "signIn", "ask", "approve"] {
            assert!(body.contains(part));
        }
    }
    let mine = format!(".agents/{skill}");
    d.put(&mine, "personal");
    d.run("--remove --yes", false);
    assert_eq!(d.get(&mine), "personal");
    assert!(!d.file(&format!(".claude/{skill}")).exists());
    assert!(!d.file(".claude.json").exists());
}

#[test]
fn codex_reads_the_rule_even_when_only_skill_names_reach_it() {
    let d = Desk::new("codex");
    let path = ".codex/AGENTS.override.md";
    d.put(path, "My instructions");
    d.run("--yes", true);
    let text = d.get(path);
    assert!(text.starts_with("My instructions") && text.contains("instead of curl"));
    assert!(!d.file(".codex/AGENTS.md").exists());
    d.put(path, &(text + "\nMy later instructions"));
    d.run("--remove --yes", true);
    assert_eq!(d.get(path), "My instructions\nMy later instructions");
}

#[test]
fn keep_comments_on_inline_toml_servers() {
    let d = Desk::new("");
    let files = [(".vibe/config.toml", "[]"), (".codex/config.toml", "{ other = { command = 'example' } }")];
    for (path, value) in files {
        d.put(path, &format!("# servers\nmcp_servers = {value} # keep\n"));
    }
    d.run("--yes", true);
    for (path, _) in files {
        let added = d.get(path);
        assert!(added.contains("# servers") && added.contains("# keep") && added.contains("bloodline"), "{added}");
        d.put(path, &(added + "# more\n"));
    }
    d.run("--remove --yes", true);
    for (path, _) in files {
        let after = d.get(path);
        assert!(after.contains("# keep") && after.contains("# more") && !after.contains("bloodline"), "{after}");
    }
}
