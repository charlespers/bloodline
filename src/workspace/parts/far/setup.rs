//! One press in place of three rounds in a terminal: puts this program there, lets it use the plan, and keeps it running after a logout.
//! It goes over the SSH connection he has already, with a host key he has checked. A sign-in stays his to do.
use super::{field, plan};
use crate::paths;
use crate::workspace::Fault;
use serde_json::Value;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Where a program of his own is found, also in a shell that isn't one he works in.
pub const THERE: &str = "PATH=\"$HOME/.local/bin:$HOME/.cargo/bin:$PATH\" bloodline";
pub fn ssh(name: &str) -> Command {
    let mut c = Command::new("ssh");
    c.args([
        "-Tx",
        "-oBatchMode=yes",
        "-oStrictHostKeyChecking=yes",
        "-oControlPath=none",
        "-oForwardAgent=no",
        "-oClearAllForwardings=yes",
    ]);
    c.args(["-oConnectTimeout=6", "-oServerAliveInterval=10", "-oServerAliveCountMax=2", "--", name]);
    c
}
/// What a command there says, or None when it fails. ssh itself ends with 255.
fn there(name: &str, words: &str, limit: u64, input: Stdio) -> Result<Option<String>, Fault> {
    let start = Instant::now();
    let mut command = ssh(name);
    command.arg(words);
    let out = paths::fed(&mut command, input, || start.elapsed() > Duration::from_secs(limit)).map_err(|_| "Install ssh first.")?;
    if out.status.code() == Some(255) {
        return Err(Fault::new(
            "offline",
            format!("ssh doesn’t reach {name} without asking something. Run this once in a terminal: ssh {name}"),
        ));
    }
    Ok(out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned()))
}
const VERSION: &str = concat!("bloodline ", env!("CARGO_PKG_VERSION"));

/// Whether the program is there. Tells that apart from a machine that can't be reached.
pub fn missing(name: &str) -> Result<bool, Fault> {
    Ok(there(name, &format!("{THERE} --version"), 20, Stdio::null())?.as_deref() != Some(VERSION))
}
pub fn run(a: &Value) -> Result<(), Fault> {
    let (name, id) = (field(a, "name")?, plan(a)?);
    if missing(name)? {
        let (here, far) = (std::env::consts::ARCH, there(name, "uname -sm", 20, Stdio::null())?.unwrap_or_default());
        if far != format!("Linux {here}") {
            return Err(format!("This program runs on Linux {here}, and {name} is {far}. Build it there: cargo install --path .").into());
        }
        let exe = std::env::current_exe().and_then(std::fs::File::open).map_err(|_| "This program can’t be read. Restart bloodline.")?;
        let new = ".local/bin/.bloodline-new";
        // It has to run there before it takes the place of what may be there already.
        let put = format!("mkdir -p .local/bin && cat > {new} && chmod 755 {new} && {new} --version && mv -f {new} .local/bin/bloodline");
        if there(name, &put, 300, exe.into())?.as_deref() != Some(VERSION) {
            return Err(format!("The copy doesn’t run on {name}. Build it there: cargo install --path .").into());
        }
    }
    // Refused when nobody is signed in there. The check says so next.
    there(
        name,
        &format!("{THERE} ws engine.check '{{\"id\":\"{id}\"}}' && {THERE} ws engine.enable '{{\"id\":\"{id}\"}}'"),
        60,
        Stdio::null(),
    )?;
    there(name, "loginctl enable-linger", 20, Stdio::null())?;
    Ok(())
}
