//! For desktops where a process has to keep the panel's place: it stays while the panel is shown.
use super::{Desktop, How, kept, runtime};
use super::{kde, niri, strip, sway};
use crate::paths::{self, Result};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, thread};

fn widths() -> Vec<(i32, String)> {
    let text = fs::read_to_string(kept()).unwrap_or_default();
    text.lines().filter_map(|line| line.split_once(' ').and_then(|(wide, name)| Some((wide.parse().ok()?, name.into())))).collect()
}
fn keep(screen: &str, wide: i32) {
    let mut all = widths();
    all.retain(|(_, name)| name != screen);
    all.push((wide, screen.into()));
    let text: String = all.iter().map(|(wide, name)| format!("{wide} {name}\n")).collect();
    let _ = paths::private_dir(&paths::state()).and_then(|_| fs::write(kept(), text).map_err(|e| e.to_string()));
}
/// A small screen gets a narrower one, and his windows always keep more than half.
fn wide(kept: Option<i32>, screen: i32) -> i32 {
    kept.unwrap_or((screen * 28 / 100).min(480)).min(screen * 45 / 100).max(360)
}

/// The screen he works on.
#[derive(Clone, PartialEq, Debug)]
pub struct Screen {
    /// For the desktop, such as DP-1.
    pub name: String,
    /// The same whichever port it is in, where the desktop knows it.
    pub label: String,
    pub width: i32,
}
/// What happened that matters here.
#[derive(PartialEq, Debug)]
pub enum Heard {
    /// The panel's window is there now, or another one of it.
    Came,
    /// He closed it.
    Gone,
    /// He made it this wide.
    Wide(i32),
    /// The screens or the workspace in front are others now.
    Moved,
}
pub trait Desk {
    fn screen(&mut self) -> Result<Screen>;
    /// Puts the panel into the strip, which is `strip` wide by now, 0 when there is none. False when the panel isn't open. `called`:
    /// he pressed the key, so it also gets the cursor.
    fn show(&mut self, on: &Screen, wide: i32, strip: i32, called: bool) -> Result<bool>;
    fn hide(&mut self) -> Result<()>;
    /// Whether the panel still is as `show` put it.
    fn stands(&mut self) -> Result<bool>;
    /// To wait for. `heard` reads it.
    fn fd(&self) -> RawFd;
    fn heard(&mut self) -> Result<Vec<Heard>>;
    /// One that can keep room free itself does it here. The others get a strip.
    fn room(&mut self, _: &Screen, _: i32) -> Option<Result<()>> {
        None
    }
    /// Between the strip and his windows.
    fn gap(&self) -> i32 {
        0
    }
}

pub fn go(desktop: Desktop, how: How) -> Result<()> {
    // Only one is there at a time. A second call is for the first.
    let lock = File::create(runtime("bloodline-dock.lock")).map_err(|e| e.to_string())?;
    let door = runtime("bloodline-dock");
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        if how != How::Key {
            return Ok(());
        }
        return UnixStream::connect(door).map(|_| ()).map_err(|e| format!("The panel is still opening: {e}"));
    }
    let _ = fs::remove_file(&door);
    let calls = UnixListener::bind(&door).map_err(|e| format!("{}: {e}", door.display()))?;
    calls.set_nonblocking(true).map_err(|e| e.to_string())?;
    let mut desk: Box<dyn Desk> = match desktop {
        Desktop::Sway => Box::new(sway::Sway::new()?),
        Desktop::Niri => Box::new(niri::Niri::new()?),
        _ => Box::new(kde::Kde::new()?),
    };
    let done = hold(desk.as_mut(), &calls, how);
    let _ = fs::remove_file(door);
    done
}
fn hold(desk: &mut dyn Desk, calls: &UnixListener, how: How) -> Result<()> {
    let mut strip = None;
    let mut on = desk.screen()?;
    // Makes room, and puts the panel there.
    let place = |desk: &mut dyn Desk, on: &Screen, strip: &mut Option<strip::Strip>, called: bool| -> Result<(bool, i32)> {
        let kept = widths().into_iter().find(|(_, name)| *name == on.label).map(|(wide, _)| wide);
        let wide = wide(kept, on.width);
        let room = match desk.room(on, wide) {
            Some(done) => done.map(|_| 0)?,
            None => {
                let room = wide + desk.gap();
                if strip.as_ref().is_none_or(|s| s.screen != on.name) {
                    // The old one goes first, or two screens would have one.
                    *strip = None;
                    *strip = Some(strip::Strip::new(&on.name, room)?);
                }
                strip.as_mut().unwrap().widen(room)?;
                room
            }
        };
        Ok((desk.show(on, wide, room, called)?, wide))
    };
    let (mut shown, mut set) = place(desk, &on, &mut strip, true)?;
    if !shown && how != How::Wait {
        // Not `open` itself: that becomes Chrome when none is running.
        let me = env::current_exe().map_err(|e| e.to_string())?;
        let mut open = Command::new(me).arg("open").stdin(Stdio::null()).stdout(Stdio::null()).spawn().map_err(|e| e.to_string())?;
        thread::spawn(move || open.wait());
    }
    let since = Instant::now();
    // While its window opens, Chrome may take its own size back. That is not his doing, so for a second it is put right.
    let mut young = Instant::now();
    loop {
        let opening = shown && young.elapsed() < Duration::from_secs(1);
        if !shown && since.elapsed() > Duration::from_secs(20) {
            return Err("Chrome didn't open the panel in 20 seconds.".into());
        }
        let mut fds = vec![calls.as_raw_fd(), desk.fd()];
        fds.extend(strip.as_ref().map(|s| s.fd()));
        let mut fds: Vec<_> = fds.into_iter().map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
        unsafe {
            libc::poll(
                fds.as_mut_ptr(),
                fds.len() as _,
                if opening {
                    100
                } else if shown {
                    -1
                } else {
                    1000
                },
            )
        };
        let (mut again, mut called) = (opening && !desk.stands()?, !shown);
        if fds.get(2).is_some_and(|f| f.revents != 0) && !strip.as_mut().unwrap().hear()? {
            // The screen it was on is gone.
            strip = None;
            on = desk.screen()?;
            again = true
        }
        if fds[1].revents != 0 {
            for heard in desk.heard()? {
                match heard {
                    Heard::Came => {
                        again = true;
                        young = Instant::now()
                    }
                    Heard::Gone if shown => return Ok(()),
                    Heard::Gone => {}
                    Heard::Moved => again |= shown,
                    Heard::Wide(now) if shown && (now - set).abs() > 1 => {
                        if !opening {
                            keep(&on.label, now)
                        }
                        again = true
                    }
                    Heard::Wide(_) => {}
                }
            }
        }
        while calls.accept().is_ok() {
            let now = desk.screen()?;
            if now.name == on.name && shown {
                return desk.hide();
            }
            // He pressed it on another screen, so that is where he wants it.
            on = now;
            (again, called) = (true, true)
        }
        if again {
            (shown, set) = place(desk, &on, &mut strip, called)?
        }
    }
}

/// What a socket holds now, without waiting for more.
pub fn drain(from: &UnixStream, into: &mut Vec<u8>) -> Result<()> {
    from.set_nonblocking(true).map_err(|e| e.to_string())?;
    let mut part = [0; 16 * 1024];
    let read = loop {
        match (&*from).read(&mut part) {
            Ok(0) => break Err("The desktop ended.".to_string()),
            Ok(n) => into.extend_from_slice(&part[..n]),
            Err(e) if e.kind() == ErrorKind::WouldBlock => break Ok(()),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => break Err(e.to_string()),
        }
    };
    let _ = from.set_nonblocking(false);
    read
}

#[test]
fn a_small_screen_keeps_room_for_his_windows() {
    assert_eq!([3840, 1920, 1536, 1280].map(|screen| wide(None, screen)), [480, 480, 430, 360]);
    assert_eq!(wide(Some(900), 1280), 576);
    assert_eq!(wide(Some(200), 1920), 360);
}
