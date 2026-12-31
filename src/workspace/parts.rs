//! Every module, in the order they are opened. Adding one touches only this list and its own files.
use super::Module;

pub mod agents;
pub mod apps;
pub mod asks;
mod bend;
pub mod blobs;
mod branches;
pub mod calm;
mod cdp;
pub mod desk;
pub mod engines;
mod eye;
pub use engines::owner;
pub mod far;
pub mod history;
mod home;
pub mod logins;
mod look;
pub mod margin;
pub mod memory;
mod page;
mod proof;
pub mod qa;
pub mod reach;
mod read;
pub mod receipts;
pub mod reel;
mod routines;
pub mod screen;
pub mod sheet;
pub mod show;
pub mod skills;
pub mod tape;
pub mod tasks;
mod tide;
pub mod wall;

pub const ALL: &[&Module] = &[
    &tasks::MODULE,
    &blobs::MODULE,
    &asks::MODULE,
    &agents::MODULE,
    &branches::MODULE,
    &cdp::MODULE,
    &qa::MODULE,
    &receipts::MODULE,
    &memory::MODULE,
    &engines::MODULE,
    &apps::MODULE,
    &history::MODULE,
    &engines::pick::MODULE,
    &skills::MODULE,
    &show::MODULE,
    &routines::MODULE,
    &desk::MODULE,
    &screen::MODULE,
    &sheet::MODULE,
    &page::MODULE,
    &look::MODULE,
    &reach::MODULE,
    &logins::MODULE,
    &proof::MODULE,
    &far::MODULE,
    &home::MODULE,
    &margin::MODULE,
    &tide::MODULE,
    &tape::MODULE,
    &bend::MODULE,
    &calm::MODULE,
    &wall::MODULE,
    &eye::MODULE,
];
