use super::*;

// An undo runs outside Script but must still take its turn, including the
// final save. Never substitute a fresher login into an old document.
pub fn review<T>(session: &Mutex<Session>, pin: &Option<(String, String)>, work: impl FnOnce() -> T) -> Result<T> {
    let turn = {
        let s = session.lock().unwrap();
        if s.read_only() || !s.is_open() || vault::enrolled() && !vault::unlocked() && s.private() {
            return Err("The session closed, is locked or only allows reading.".into());
        }
        if let Some(l) = &s.saved.login {
            crate::workspace::parts::logins::available(&l.name)?;
            if l.out
                || !pin.as_ref().is_some_and(|(name, generation)| *name == l.name && *generation == l.generation)
                || s.met.is_none()
                || login::changed(&l.name) != s.met
                || !ACTIVE.lock().unwrap().insert(l.name.clone())
            {
                return Err("The sign-in changed or is already in use.".into());
            }
            Some(Turn(l.name.clone()))
        } else if pin.is_none() {
            None
        } else {
            return Err("The sign-in changed.".into());
        }
    };
    let done = work();
    if turn.is_some()
        && let Err(e) = session.lock().unwrap().save()
    {
        eprintln!("Could not save the sign-in after the undo request: {e}");
    }
    Ok(done)
}
