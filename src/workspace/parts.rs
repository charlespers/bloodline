//! Every module, in the order they are opened. Adding one touches only this list and its own files.
use super::Module;

pub mod agents;
pub mod apps;
pub mod asks;
pub mod blobs;
mod branches;
pub mod desk;
pub mod engines;
pub use engines::owner;
pub mod far;
pub mod history;
pub mod logins;
mod look;
pub mod memory;
mod page;
mod proof;
pub mod reach;
pub mod receipts;
mod routines;
pub mod screen;
pub mod skills;
pub mod tasks;

pub const ALL: &[&Module] = &[
    &tasks::MODULE,
    &blobs::MODULE,
    &asks::MODULE,
    &agents::MODULE,
    &branches::MODULE,
    &receipts::MODULE,
    &memory::MODULE,
    &engines::MODULE,
    &apps::MODULE,
    &history::MODULE,
    &skills::MODULE,
    &routines::MODULE,
    &desk::MODULE,
    &screen::MODULE,
    &page::MODULE,
    &look::MODULE,
    &reach::MODULE,
    &logins::MODULE,
    &proof::MODULE,
    &far::MODULE,
];
