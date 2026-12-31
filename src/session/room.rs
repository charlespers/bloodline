//! Admission is before Job::begin: waiting uses neither a renderer nor the run's time limit.
use crate::jobs::Job;
use crate::paths;
use crate::script::Outcome;
use serde_json::{Value, json};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
mod linux;

#[derive(Default)]
pub struct Room {
    line: Mutex<Line>,
}

struct Waiter {
    job: Arc<Job>,
    ready: Arc<Condvar>,
}

#[derive(Default)]
struct Line {
    waiting: VecDeque<Waiter>,
    running: Vec<Arc<Job>>,
    #[cfg(target_os = "linux")]
    sample: Option<(Instant, usize)>,
    blocked: Option<Instant>,
    limit: usize,
}

impl Line {
    fn places(&mut self) -> usize {
        #[cfg(target_os = "linux")]
        {
            if self.sample.is_none_or(|(at, _)| at.elapsed() >= Duration::from_millis(100)) {
                self.sample = Some((Instant::now(), linux::places()));
            }
            self.sample.unwrap().1.min(self.limit)
        }
        #[cfg(not(target_os = "linux"))]
        self.limit
    }

    // Oldest eligible first. With three or more places, reserve the last for another thread.
    fn next(&self, places: usize) -> Option<&Waiter> {
        self.waiting.iter().find(|w| self.running.iter().filter(|j| j.thread == w.job.thread).count() < places.saturating_sub(1).max(2))
    }

    // Wake one, not fifty. The head watches capacity and can pass its turn on.
    fn wake(&self) {
        if let Some(head) = self.waiting.front() {
            head.ready.notify_one();
        }
    }
}

pub struct Place<'a>(&'a Room, &'a Arc<Job>);

impl Drop for Place<'_> {
    fn drop(&mut self) {
        let mut line = self.0.line.lock().unwrap();
        line.running.retain(|j| !Arc::ptr_eq(j, self.1));
        line.wake();
    }
}

impl Room {
    pub fn take<'a>(&'a self, job: &'a Arc<Job>) -> Option<Place<'a>> {
        static CPUS: std::sync::LazyLock<usize> = std::sync::LazyLock::new(|| std::thread::available_parallelism().map_or(2, usize::from));
        let config = paths::config().unwrap_or_default();
        let ready = Arc::new(Condvar::new());
        let mine = |w: &Waiter| Arc::ptr_eq(&w.job, job);
        let mut line = self.line.lock().unwrap();
        // Each live script alone may take 256 MiB. Even a tiny idle budget allows one turn.
        line.limit = (2 * *CPUS).clamp(4, 16).min((config.memory_mb / 256).max(1) as usize);
        line.waiting.push_back(Waiter { job: job.clone(), ready: ready.clone() });
        let failed = loop {
            let places = line.places();
            if places > 0 {
                line.blocked = None;
            }
            if job.ended() {
                break false;
            }
            if line.running.len() < places
                && let Some(next) = line.next(places)
            {
                if mine(next) {
                    line.waiting.retain(|w| !mine(w));
                    line.running.push(job.clone());
                    line.wake();
                    drop(line);
                    #[cfg(target_os = "linux")]
                    linux::yield_cpu();
                    return Some(Place(self, job));
                }
                next.ready.notify_one();
            }
            if places < line.limit && line.waiting.front().is_some_and(mine) {
                if places == 0 && line.blocked.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(180) {
                    break true;
                }
                line = ready.wait_timeout(line, Duration::from_millis(250)).unwrap().0;
            } else {
                line = ready.wait(line).unwrap();
            }
        };
        line.waiting.retain(|w| !mine(w));
        if line.waiting.is_empty() {
            line.blocked = None;
        }
        line.wake();
        drop(line);
        if failed {
            job.end(Outcome { error: Some("Not enough room for a browser. Close some pages and try again.".into()), ..Default::default() });
        }
        None
    }

    pub fn cancelled(&self, job: &Job) {
        if let Some(w) = self.line.lock().unwrap().waiting.iter().find(|w| w.job.id == job.id) {
            w.ready.notify_one();
        }
    }
}

pub fn tight() -> bool {
    #[cfg(target_os = "linux")]
    return linux::places() == 0;
    #[cfg(not(target_os = "linux"))]
    false
}

pub fn headless(command: &mut std::process::Command) {
    #[cfg(target_os = "linux")]
    linux::headless(command);
    #[cfg(not(target_os = "linux"))]
    let _ = command;
}

// A first run waiting for room has no session yet. Show it without waking one.
pub fn queued<'a>(all: &mut Vec<Value>, jobs: impl Iterator<Item = &'a Arc<Job>>) {
    let mut waiting: BTreeSet<_> = jobs.filter(|j| !j.runs() && !j.ended()).map(|j| j.thread.as_str()).collect();
    if waiting.is_empty() {
        return;
    }
    for session in &mut *all {
        if session["thread"].as_str().is_some_and(|key| waiting.remove(key)) {
            session["queued"] = true.into();
        }
    }
    all.extend(waiting.into_iter().map(|key| json!({"thread":key,"open":false,"queued":true})));
}
