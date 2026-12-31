#![cfg(target_os = "linux")]
mod common;

use common::Home;
use serde_json::json;
use std::{env, fs, os::unix::fs::PermissionsExt};

fn run(h: &Home, args: &[&str], success: bool) -> String {
    let output = h
        .command(args)
        .env("HOME", &h.dir)
        .env("XDG_CONFIG_HOME", h.dir.join("config"))
        .env("BLOODLINE_ROOT", h.dir.join("root"))
        .env("PATH", format!("{}:{}", h.dir.display(), env::var("PATH").unwrap()))
        .output()
        .unwrap();
    let said = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
    assert_eq!(output.status.success(), success, "{args:?} {said}");
    said
}
fn script(h: &Home, name: &str, body: &str) {
    let path = h.dir.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}
#[test]
fn desktop_then_explicit_choice_survives_sudo_and_restart() {
    let h = Home::new(json!({}));
    script(&h, "omarchy-cmd-default-browser", "exit 1");
    script(&h, "xdg-settings", "echo brave-browser.desktop");
    script(&h, "brave", r#"echo "$@""#);
    script(&h, "microsoft-edge-stable", "exit 1");
    let plan = run(&h, &["setup", "--plan"], true);
    assert!(plan.contains("etc/brave/policies/managed") && !plan.contains("etc/opt/chrome"), "{plan}");
    assert!(!h.dir.join("root").exists());
    let args = ["setup", "--browser", "brave,edge", "--yes"];
    let edge = h.dir.join("root/etc/opt/edge/policies/managed");
    fs::create_dir_all(&edge).unwrap();
    fs::write(edge.join("company.json"), r#"{"ExtensionInstallForcelist":["x;y"]}"#).unwrap();
    let brave = h.dir.join("root/etc/brave/policies/managed/bloodline.json");
    run(&h, &args, false);
    assert!(!brave.exists());
    fs::remove_file(edge.join("company.json")).unwrap();
    run(&h, &args, true);
    let common = fs::read(&brave).unwrap();
    assert_eq!(common, fs::read(edge.join("bloodline.json")).unwrap());
    assert!(run(&h, &["setup", "--plan"], true).contains("brave,edge"));
    assert!(run(&h, &["open"], true).contains("--app=chrome-extension://"));
    let hosts = ["BraveSoftware/Brave-Browser", "microsoft-edge"]
        .map(|dir| h.dir.join("config").join(dir).join("NativeMessagingHosts/io.bloodline.json"));
    assert_eq!(fs::read(&hosts[0]).unwrap(), fs::read(&hosts[1]).unwrap());
    run(&h, &["setup", "--remove"], true);
    assert!(!brave.exists() && !edge.join("bloodline.json").exists() && hosts.iter().all(|p| !p.exists()));
}
#[test]
fn never_pass_a_path_to_root_or_silently_change_browser() {
    let h = Home::new(json!({}));
    script(&h, "omarchy-cmd-default-browser", "echo com.brave.Browser.desktop");
    assert!(run(&h, &["setup", "--plan"], false).contains("Flatpak"));
    run(&h, &["setup", "--root-part", "install:../../bad"], false);
    assert!(!h.dir.join("root").exists());
}

fn profile(h: &Home, folder: &str, host: &str) -> std::path::PathBuf {
    let path = h.dir.join(folder);
    fs::create_dir_all(&path).unwrap();
    let db = rusqlite::Connection::open(path.join("History")).unwrap();
    db.execute_batch("CREATE TABLE urls(url TEXT,visit_count INTEGER,hidden INTEGER)").unwrap();
    db.execute("INSERT INTO urls VALUES(?,3,0)", [format!("https://{host}/")]).unwrap();
    let db = rusqlite::Connection::open(path.join("Cookies")).unwrap();
    db.execute_batch(
        "CREATE TABLE cookies(host_key TEXT,is_httponly INTEGER,is_secure INTEGER,last_access_utc INTEGER,top_frame_site_key DEFAULT '',has_expires DEFAULT 0,expires_utc DEFAULT 0);
        INSERT INTO cookies(host_key,is_httponly,is_secure,last_access_utc) VALUES('.openai.com',1,1,1)",
    )
    .unwrap();
    db.execute("INSERT INTO cookies(host_key,is_httponly,is_secure,last_access_utc) VALUES(?,1,1,1)", [host]).unwrap();
    path
}

#[test]
fn choose_profile_by_name_folder_or_path_without_falling_back() {
    let h = Home::new(json!({}));
    let first = profile(&h, "config/BraveSoftware/Brave-Browser/Default", "home.example");
    let second = profile(&h, "config/BraveSoftware/Brave-Browser/Profile 1", "work.example");
    fs::write(
        first.parent().unwrap().join("Local State"),
        r#"{"profile":{"info_cache":{"Profile 1":{"name":"Work"},"../../external":{"name":"Outside"}}}}"#,
    )
    .unwrap();
    profile(&h, ".var/app/com.microsoft.Edge/config/microsoft-edge/Default", "flat.example");
    profile(&h, "snap/chromium/common/chromium/Default", "snap.example");
    profile(&h, "config/opera", "opera.example");
    let all = run(&h, &["ws", "history.chrome"], true);
    assert!(all.contains("Snap") && all.contains("Flatpak") && !all.contains("Outside"));
    for label in ["Work", "Profile 1", second.to_str().unwrap()] {
        let work = run(&h, &["login", "--from", "brave", "--profile", label], true);
        assert!(work.contains("work.example") && !work.contains("home.example"));
    }
    for (app, site) in [("edge", "flat.example"), ("chromium", "snap.example"), ("opera", "opera.example")] {
        assert!(run(&h, &["login", "--from", app], true).contains(site));
    }
    run(&h, &["login", "--from", "brave", "--profile", "missing"], false);
    run(&h, &["login", "--from", "brave", "--profile", "../external"], false);
    run(&h, &["login", "--from-chrome", "--profile", "Default"], false);
}

#[test]
fn replacing_a_browser_is_confirmed_whole_and_leaves_plan_accounts_out() {
    let h = Home::new(json!({}));
    script(&h, "brave", r#"echo "$@""#);
    run(&h, &["setup", "--browser", "brave", "--yes"], true);
    let home = profile(&h, "config/BraveSoftware/Brave-Browser/Default", "home.example");
    let other = profile(&h, "config/BraveSoftware/Brave-Browser/Profile 1", "work.example");
    let db = rusqlite::Connection::open(home.join("Login Data")).unwrap();
    db.execute_batch(
        "CREATE TABLE logins(origin_url TEXT, blacklisted_by_user INTEGER,signon_realm DEFAULT '');
        INSERT INTO logins(origin_url,blacklisted_by_user) VALUES('https://home.example/',0),('https://chatgpt.com/',0)",
    )
    .unwrap();
    drop(db);
    let path = h.dir.join(".local/share/bloodline/browser");
    // Two command invocations must not preview one profile and confirm another.
    assert!(run(&h, &["browser", "--import"], false).contains("More than one profile"));
    let preview = run(&h, &["browser", "--import", "--from", "brave", "--profile", "Default"], true);
    assert!(preview.contains("Default") && !path.exists());
    let result = run(&h, &["browser", "--import", "--from", "brave", "--profile", "Default", "--yes"], true);
    assert!(result.contains(r#""Saved passwords": 1"#) && result.contains(r#""Sites with cookies": 1"#), "{result}");
    assert_eq!(fs::read_to_string(path.join("engine")).unwrap(), "brave");
    let arg = json!({"profile":other,"confirm":home}).to_string();
    run(&h, &["ws", "desk.browser", &arg], false);
    let switch = ["browser", "--import", "--from", "brave", "--profile", "Profile 1", "--yes"];
    run(&h, &switch, false);
    assert!(path.join("Default/Login Data").exists());
    let aside = run(&h, &["ws", "desk.move", r#"{"action":"undo"}"#], true);
    let aside = serde_json::from_str::<serde_json::Value>(&aside).unwrap();
    fs::write(other.join("History"), "not a database").unwrap();
    run(&h, &switch, false);
    assert!(std::path::Path::new(aside["aside"].as_str().unwrap()).join("Default/Login Data").exists());
    fs::remove_file(other.join("History")).unwrap();
    run(&h, &switch, true);
    assert!(!path.join("Default/Login Data").exists());
    assert_eq!(fs::read_to_string(path.join("came-from")).unwrap(), other.to_str().unwrap());
}

#[test]
fn doctor_distinguishes_the_agent_and_imported_browser_even_after_restart() {
    let h = Home::new(json!({}));
    script(&h, "brave", "exit 1");
    script(&h, "microsoft-edge-stable", r#"echo "$@""#);
    run(&h, &["setup", "--browser", "brave,edge", "--yes"], true);
    profile(&h, "config/microsoft-edge/Default", "shop.example");
    run(&h, &["browser", "--import", "--from", "edge", "--yes"], true);
    run(&h, &["stop", "--force"], true);
    let doctor = run(&h, &["doctor"], true);
    assert!(doctor.contains(&format!("ok   chrome: {}/brave", h.dir.display())), "{doctor}");
    assert!(doctor.contains(&format!("Bloodline browser uses {}/microsoft-edge-stable", h.dir.display())), "{doctor}");
    assert!(run(&h, &["browser"], true).contains("--class=bloodline-browser"));
}

#[test]
fn shared_folders_and_policy_are_shown_before_install() {
    let h = Home::new(json!({}));
    let plan = run(&h, &["setup", "--browser", "opera,helium,ungoogled-chromium,vivaldi", "--plan"], true);
    for expected in
        ["etc/opt/opera/", "google-chrome/NativeMessagingHosts", "net.imput.helium/NativeMessagingHosts", "etc/chromium/", "etc/vivaldi/"]
    {
        assert!(plan.contains(expected), "{plan}");
    }
}
