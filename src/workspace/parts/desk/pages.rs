//! One switch that keeps every page of his Chrome from the workspace. Each time it is used it gets a new number, and what was read
//! under an old one is refused. So a read that was under way when he pressed it brings nothing, also when he has allowed pages again.
use crate::workspace::{Fault, Reply, Workspace};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Pages {
    pub off: bool,
    pub number: i64,
}
impl Pages {
    pub fn show(self) -> Value {
        json!({ "off": self.off, "number": self.number })
    }
}
pub(crate) fn read(db: &Connection) -> rusqlite::Result<Pages> {
    let one = |name: &str| db.query_row("SELECT value FROM desk WHERE name = ?", [name], |r| r.get::<_, i64>(0)).optional();
    Ok(Pages { off: one("pages-off")?.unwrap_or(0) != 0, number: one("pages-number")?.unwrap_or(0) })
}
pub fn now(ws: &Workspace) -> Result<Pages, Fault> {
    Ok(read(&ws.store.read())?)
}
/// The panel may have been used while no daemon ran, and says its number then. The higher one counts, and for the same one "off".
pub fn set(ws: &Workspace, off: bool, number: Option<i64>) -> Reply {
    ws.change(|tx, _| {
        let is = read(tx)?;
        let next = Pages { off, number: number.unwrap_or(is.number + 1) };
        if next.number > is.number || next.number == is.number && off {
            for (name, value) in [("pages-off", next.off as i64), ("pages-number", next.number)] {
                tx.execute("INSERT OR REPLACE INTO desk VALUES (?, ?)", rusqlite::params![name, value])?;
            }
        }
        Ok(read(tx)?.show())
    })
}
/// `number` came with a request that carries something read from a page.
pub fn check(ws: &Workspace, number: &Value) -> Result<(), Fault> {
    let is = now(ws)?;
    if !is.off && *number == is.number {
        return Ok(());
    }
    Err(Fault::new("detached", "You disconnected your pages, so nothing was taken from this one."))
}
