//! One run of an agent's code: its progress, its limit and its result.
use crate::browser::Event;
use crate::paths::{self, Result};
use crate::script::{Outcome, Picture};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub fn dir() -> PathBuf {
    paths::state().join("jobs")
}
pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64()
}
/// Waits people and agents ask for, in seconds.
pub fn seconds(s: f64) -> Duration {
    Duration::from_secs_f64(s.clamp(0.0, 1e6))
}

#[derive(Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub thread: String,
    #[serde(skip_deserializing)]
    code: String, // Older versions require the field, not the script.
    pub background: bool,
    status: String,
    seconds: f64,
    pub ended: f64,
    text: String,
    pub error: Option<String>,
    pub images: Vec<Picture>,
    notes: Vec<String>,
    place: String,
    /// Its result was given to whoever asked for it.
    #[serde(default = "yes")]
    pub told: bool,
}
fn yes() -> bool {
    true
}
impl Record {
    pub fn load(id: &str) -> Option<Record> {
        serde_json::from_slice(&std::fs::read(dir().join(paths::safe_name(id).ok()?).with_extension("json")).ok()?).ok()
    }
    pub fn status(&self) -> &str {
        &self.status
    }
    fn text_file(&self) -> PathBuf {
        dir().join(&self.id).with_extension("txt")
    }
    /// Notes on disk that this result was given out.
    pub fn told(&self) {
        if let Some(mut kept) = Record::load(&self.id).filter(|r| !r.told) {
            kept.told = true;
            let _ = kept.keep();
        }
    }
    fn keep(&self) -> Result<()> {
        paths::write_private(&dir().join(&self.id).with_extension("json"), &serde_json::to_vec(self).map_err(|e| e.to_string())?)
    }
    /// What an agent reads. The rest of a long result goes to a file it can open.
    pub fn show(&self, max: usize) -> Result<String> {
        let mut out = Vec::new();
        if self.background {
            out.push(format!("Job {} {} in {:.1} s", self.id, self.status, self.seconds))
        }
        match self.text.char_indices().nth(max) {
            // The restricted task tools cannot open local files.
            Some((cut, _)) if crate::workspace::parts::owner(&self.thread) != self.thread => {
                out.push(format!("{}\n… Partial page. Use visible filters if allowed.", &self.text[..cut]));
            }
            Some((cut, _)) => {
                paths::write_private(&self.text_file(), self.text.as_bytes())?;
                out.push(self.text[..cut].into());
                out.push(format!("… {} more characters in {}", self.text[cut..].chars().count(), self.text_file().display()));
            }
            None => out.push(self.text.clone()),
        }
        out.extend(self.error.iter().map(|e| format!("Error: {e}")));
        out.extend(self.notes.iter().map(|n| format!("Note: {n}")));
        if !self.place.is_empty() {
            out.push(format!("[page: {}]", self.place))
        }
        out.retain(|line| !line.is_empty());
        Ok(if out.is_empty() { "Done.".into() } else { out.join("\n") })
    }
}

#[derive(PartialEq)]
enum Stage {
    Queued,
    Running,
    Saving,
    Ended,
}
struct Progress {
    stage: Stage,
    record: Option<Arc<Record>>,
    /// Someone was told its id, so its result has to outlive it.
    shown: bool,
}
pub struct Job {
    pub id: String,
    pub thread: String,
    /// None for a background job, which has a tab of its own.
    pub tab: Option<String>,
    started: Instant,
    pub limit: f64,
    pub cancelled: Arc<AtomicBool>,
    pub log: Arc<Mutex<Vec<String>>>,
    /// It waits for the user to answer.
    pub asking: Arc<AtomicBool>,
    wake: mpsc::Sender<Event>,
    progress: Mutex<Progress>,
    change: Condvar,
}
impl Job {
    pub fn new(thread: &str, tab: Option<String>, limit: f64, wake: mpsc::Sender<Event>) -> Job {
        let progress = Mutex::new(Progress { stage: Stage::Queued, record: None, shown: tab.is_none() });
        Job {
            id: format!("j{}", &paths::random()[..8]),
            thread: thread.into(),
            tab,
            started: Instant::now(),
            limit,
            cancelled: Arc::default(),
            log: Arc::default(),
            asking: Arc::default(),
            wake,
            progress,
            change: Condvar::new(),
        }
    }
    /// Its id was handed out, so its result has to outlive it.
    pub fn show(&self) -> &str {
        self.progress.lock().unwrap().shown = true;
        &self.id
    }
    pub fn runs(&self) -> bool {
        matches!(self.progress.lock().unwrap().stage, Stage::Running | Stage::Saving)
    }
    pub fn ended(&self) -> bool {
        self.progress.lock().unwrap().stage == Stage::Ended
    }
    /// False when it was cancelled while it waited for its turn.
    pub fn begin(&self) -> bool {
        let mut p = self.progress.lock().unwrap();
        if p.stage == Stage::Queued {
            p.stage = Stage::Running
        }
        p.stage == Stage::Running
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Relaxed);
        let _ = self.wake.send(Event::Cancel);
        if self.progress.lock().unwrap().stage == Stage::Queued {
            self.end(Outcome { error: Some("This job was cancelled before it started.".into()), ..Default::default() });
        }
    }
    pub fn end(&self, out: Outcome) {
        let status = if out.error.is_none() {
            "done"
        } else if out.stopped || self.cancelled.load(Relaxed) {
            "cancelled"
        } else {
            "failed"
        };
        let record = Record {
            id: self.id.clone(),
            thread: self.thread.clone(),
            code: String::new(),
            background: self.tab.is_none(),
            status: status.into(),
            seconds: self.started.elapsed().as_secs_f64(),
            ended: now(),
            text: out.text,
            error: out.error,
            images: out.images,
            notes: out.notes,
            place: out.place,
            told: false,
        };
        let mut p = self.progress.lock().unwrap();
        if p.stage == Stage::Ended {
            return;
        }
        // Hold this run's place while the disk is full, not an unbounded backlog of results.
        while p.shown
            && let Err(e) = record.keep()
        {
            if p.stage == Stage::Queued || self.cancelled.load(Relaxed) {
                eprintln!("The result of {} was not kept: {e}", self.id);
                break;
            }
            p.stage = Stage::Saving;
            p = self.change.wait_timeout(p, Duration::from_secs(1)).unwrap().0;
        }
        p.stage = Stage::Ended;
        p.record = Some(Arc::new(record));
        self.change.notify_all();
    }
    /// The result, or how it is going if that takes longer.
    pub fn wait(&self, limit: Duration) -> std::result::Result<Arc<Record>, String> {
        let p = self.progress.lock().unwrap();
        let (mut p, _) = self.change.wait_timeout_while(p, limit, |p| p.record.is_none()).unwrap();
        if let Some(record) = &p.record {
            return Ok(record.clone());
        }
        p.shown = true;
        let stage = if self.cancelled.load(Relaxed) {
            "being cancelled"
        } else if p.stage == Stage::Queued {
            "queued"
        } else if p.stage == Stage::Saving {
            "finished and waiting to save. Check disk space; do not run it again"
        } else if self.asking.load(Relaxed) {
            "waiting for the user, who can answer on their desktop, in this chat if it shows the question, or with \"bloodline approve\" in a terminal"
        } else {
            "running"
        };
        let log = self.log.lock().unwrap();
        let last = log[log.len().saturating_sub(5)..].iter().map(|l| format!("\n  {}", l.chars().take(200).collect::<String>()));
        Err(format!("Job {} is {stage} ({} s){}", self.id, self.started.elapsed().as_secs(), last.collect::<String>()))
    }
}

/// Lets so many through at once, in the order they came.
#[derive(Default)]
pub struct Slots {
    line: Mutex<Line>,
    change: Condvar,
}
#[derive(Default)]
struct Line {
    used: usize,
    last: u64,
    waiting: VecDeque<u64>,
}
impl Slots {
    /// None when `gone` came true before its turn. Whoever makes it true calls `look`.
    pub fn with<T>(&self, max: usize, gone: impl Fn() -> bool, work: impl FnOnce() -> T) -> Option<T> {
        let mut line = self.line.lock().unwrap();
        let mine = line.last;
        line.last += 1;
        line.waiting.push_back(mine);
        line = self.change.wait_while(line, |l| !gone() && (l.waiting[0] != mine || l.used >= max.max(1))).unwrap();
        line.waiting.retain(|w| *w != mine);
        let on = !gone();
        line.used += on as usize;
        drop(line);
        self.change.notify_all();
        let out = on.then(work);
        self.line.lock().unwrap().used -= on as usize;
        self.change.notify_all();
        out
    }
    pub fn look(&self) {
        drop(self.line.lock().unwrap());
        self.change.notify_all();
    }
}
