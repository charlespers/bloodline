//! Daemon-side helpers for browser page tools: PDF text extraction (`pdftotext`) and local read-aloud TTS.
use super::blobs;
use crate::paths;
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, args};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const MAX_INLINE_TEXT: usize = 400_000;

pub const MODULE: Module = Module {
    name: "page",
    migrations: &[],
    ops: &[
        ("page.pdf", Op::Slow(pdf)),
        ("page.tts.speak", Op::Write(tts_speak)),
        ("page.tts.control", Op::Write(tts_control)),
        ("page.tts.state", Op::Read(tts_state)),
    ],
    start: |_| {},
};

// ---- KIT-11: PDF extraction via pdftotext ----
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PdfArgs {
    blob: Option<String>,
    path: Option<String>,
    #[serde(default)]
    attachment: bool,
}

fn resolve_pdf(ws: &Workspace, caller: Caller, a: &PdfArgs) -> Result<PathBuf, Fault> {
    match (&a.blob, &a.path) {
        (Some(id), None) => {
            let whole: bool = ws
                .store
                .read()
                .query_row(
                    "SELECT whole FROM blob WHERE id=? AND (NOT ? OR (NOT kept AND type='application/pdf'))",
                    rusqlite::params![id, a.attachment],
                    |r| r.get(0),
                )
                .map_err(|_| Fault::missing("blob"))?;
            if !whole {
                return Err(Fault::new("incomplete", "The PDF upload is not complete yet."));
            }
            blobs::path(id).map_err(Fault::from)
        }
        (None, Some(raw)) => {
            if caller != Caller::Front {
                return Err(Fault::new("forbidden", "Only the user can read a local PDF by path."));
            }
            let p = Path::new(raw);
            if !p.is_absolute() || !p.is_file() {
                return Err(Fault::new("arguments", "The PDF path must be an existing absolute file."));
            }
            let is_pdf = p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
            if !is_pdf {
                return Err(Fault::new("arguments", "Only .pdf files can be read by path."));
            }
            p.canonicalize().map_err(|e| Fault::new("failed", e.to_string()))
        }
        _ => Err(Fault::new("arguments", "Provide either \"blob\" or \"path\".")),
    }
}

fn pdf(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let a: PdfArgs = args(arg)?;
    if a.attachment && (caller != Caller::Front || a.blob.is_none()) {
        return Err(Fault::new("forbidden", "Only the user can attach a PDF upload."));
    }
    let file = resolve_pdf(ws, caller, &a)?;
    let start = Instant::now();
    let mut cmd = Command::new("pdftotext");
    cmd.args(["-enc", "UTF-8"]).arg(&file).arg("-");
    let output = paths::output(&mut cmd, || start.elapsed() > Duration::from_secs(15));
    if a.attachment {
        // Stay in the expiry list until the original is gone, even after a crash.
        std::fs::remove_file(file).map_err(|e| e.to_string())?;
        ws.change(|tx, _| Ok(tx.execute("DELETE FROM blob WHERE id=? AND NOT kept", [a.blob])?))?;
    }
    let out = output.map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            Fault::new("missing", "pdftotext is not installed. Install poppler to read PDFs.")
        } else {
            Fault::new("failed", e.to_string())
        }
    })?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let msg = err.trim().lines().last().unwrap_or("pdftotext failed");
        return Err(Fault::new("failed", format!("Could not read PDF: {msg}")));
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    let mut raw_pages: Vec<&str> = raw.split('\x0c').collect();
    if raw_pages.last().is_some_and(|s| s.trim().is_empty()) && raw_pages.len() > 1 {
        raw_pages.pop();
    }
    let pages = raw_pages.len().max(1);
    let full = raw_pages
        .into_iter()
        .enumerate()
        .filter(|(_, p)| !p.trim().is_empty())
        .map(|(i, p)| format!("Page {}\n{}", i + 1, p.trim()))
        .collect::<Vec<_>>()
        .join("\n\n---\n\n");

    let chars = full.len();
    if a.attachment {
        if full.is_empty() {
            return Err("No text was found in the PDF. Attach a copy with selectable text.".into());
        }
        // Keep up to 1 MiB of PDF text so long attachments get an outline and on-demand reads.
        let end = full.floor_char_boundary(1024 * 1024);
        let id = blobs::keep(ws, "text/plain", "pdf.txt", &full.as_bytes()[..end], false)?;
        return Ok(json!({"text_blob":id,"pages":pages}));
    }
    if chars > MAX_INLINE_TEXT {
        let text_blob = blobs::keep(ws, "text/plain", "pdf.txt", full.as_bytes(), false)?;
        let cut = full.floor_char_boundary(MAX_INLINE_TEXT);
        return Ok(json!({
            "text": &full[..cut],
            "pages": pages,
            "chars": chars,
            "truncated": true,
            "text_blob": text_blob,
            "ms": start.elapsed().as_millis() as u64,
        }));
    }
    Ok(json!({
        "text": full,
        "pages": pages,
        "chars": chars,
        "truncated": false,
        "ms": start.elapsed().as_millis() as u64,
    }))
}

// ---- KIT-17: Local Read Aloud TTS (Piper ONNX -> PipeWire pw-play, espeak-ng fallback) ----
struct TtsState {
    status: &'static str, // "idle" | "playing" | "paused" | "unavailable"
    sentences: Vec<String>,
    index: usize,
    speed: f64,
    backend: String,
    message: String,
    epoch: u64,
    child: Option<Child>,
}

impl Default for TtsState {
    fn default() -> Self {
        TtsState {
            status: "idle",
            sentences: Vec::new(),
            index: 0,
            speed: 1.0,
            backend: String::new(),
            message: String::new(),
            epoch: 0,
            child: None,
        }
    }
}

impl TtsState {
    fn kill_child(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
    fn snapshot(&self) -> Value {
        json!({
            "state": self.status,
            "index": self.index,
            "total": self.sentences.len(),
            "speed": self.speed,
            "backend": self.backend,
            "sentence": self.sentences.get(self.index).cloned().unwrap_or_default(),
            "message": self.message,
        })
    }
}

fn tts_lock() -> &'static Mutex<TtsState> {
    static TTS: OnceLock<Mutex<TtsState>> = OnceLock::new();
    TTS.get_or_init(|| Mutex::new(TtsState::default()))
}

fn find_piper_model() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("BLOODLINE_PIPER_MODEL") {
        let path = PathBuf::from(p);
        if path.is_file() {
            return Some(path);
        }
    }
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    for dir in [home.join(".local/share/piper"), home.join(".local/share/bloodline/piper"), PathBuf::from("/usr/share/piper")] {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for ent in entries.flatten() {
                let p = ent.path();
                if p.extension().and_then(|e| e.to_str()) == Some("onnx") {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn has_bin(name: &str) -> bool {
    Command::new("which").arg(name).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

fn detect_tts_backend() -> Option<(&'static str, Option<PathBuf>)> {
    if has_bin("piper")
        && let Some(model) = find_piper_model()
    {
        return Some(("piper", Some(model)));
    }
    if has_bin("espeak-ng") {
        return Some(("espeak-ng", None));
    }
    if has_bin("spd-say") {
        return Some(("spd-say", None));
    }
    None
}

/// Synthesize a single sentence to a WAV file (or dry-run PCM WAV when no voice binary is installed).
fn synthesize_wav(sentence: &str, speed: f64, out_wav: &Path, allow_dry_pcm: bool) -> Result<String, String> {
    if let Some((backend, model)) = detect_tts_backend() {
        if backend == "piper"
            && let Some(m) = model
        {
            let scale = format!("{:.2}", (1.0 / speed.clamp(0.5, 2.5)));
            let mut child = Command::new("piper")
                .args(["--model"])
                .arg(&m)
                .args(["--length_scale", &scale, "--output_file"])
                .arg(out_wav)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| e.to_string())?;
            if let Some(mut stdin) = child.stdin.take() {
                use std::io::Write;
                let _ = stdin.write_all(sentence.as_bytes());
            }
            let status = child.wait().map_err(|e| e.to_string())?;
            if status.success() {
                return Ok("piper".into());
            }
        } else if backend == "espeak-ng" {
            let wpm = (175.0 * speed.clamp(0.5, 2.5)).round() as u32;
            let status = Command::new("espeak-ng")
                .args(["-s", &wpm.to_string(), "-w"])
                .arg(out_wav)
                .arg(sentence)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map_err(|e| e.to_string())?;
            if status.success() {
                return Ok("espeak-ng".into());
            }
        }
    }
    if !allow_dry_pcm {
        return Err("No local voice installed. Install piper and an ONNX voice model, or espeak-ng.".into());
    }
    // Valid 16 kHz 16-bit mono PCM WAV for offline pipeline verification
    let sample_rate: u32 = 16000;
    let num_samples: u32 = (sample_rate / 4).max(1600);
    let data_bytes = num_samples * 2;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for i in 0..num_samples {
        let t = i as f32 / sample_rate as f32;
        let sample = ((t * 440.0 * std::f32::consts::TAU).sin() * 4000.0) as i16;
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    paths::write_private(out_wav, &wav)?;
    Ok("dry-pcm".into())
}

fn spawn_tts_loop(epoch: u64) {
    std::thread::spawn(move || {
        loop {
            let (sentence, speed) = {
                let st = tts_lock().lock().unwrap();
                if st.epoch != epoch || st.status != "playing" || st.index >= st.sentences.len() {
                    break;
                }
                (st.sentences[st.index].clone(), st.speed)
            };
            let Ok(tmp) = paths::TempDir::new() else { break };
            let wav = tmp.0.join("line.wav");
            if synthesize_wav(&sentence, speed, &wav, false).is_err() {
                let mut st = tts_lock().lock().unwrap();
                if st.epoch == epoch {
                    st.status = "unavailable";
                    st.message = "No local voice installed. Install piper or espeak-ng.".into();
                }
                break;
            }
            let play = Command::new("pw-play").arg(&wav).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
            let Ok(child) = play else { break };
            {
                let mut st = tts_lock().lock().unwrap();
                if st.epoch != epoch || st.status != "playing" {
                    let mut c = child;
                    let _ = c.kill();
                    let _ = c.wait();
                    break;
                }
                st.child = Some(child);
            }
            // Wait for sentence playback to finish
            loop {
                std::thread::sleep(Duration::from_millis(50));
                let mut st = tts_lock().lock().unwrap();
                if st.epoch != epoch || st.status != "playing" {
                    st.kill_child();
                    return;
                }
                if let Some(c) = st.child.as_mut() {
                    match c.try_wait() {
                        Ok(Some(_)) => {
                            st.child = None;
                            st.index += 1;
                            if st.index >= st.sentences.len() {
                                st.status = "idle";
                            }
                            break;
                        }
                        Ok(None) => continue,
                        Err(_) => {
                            st.kill_child();
                            return;
                        }
                    }
                } else {
                    break;
                }
            }
        }
    });
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TtsSpeakArgs {
    sentences: Vec<String>,
    #[serde(default)]
    index: usize,
    #[serde(default = "one_f64")]
    speed: f64,
    #[serde(default)]
    dry_run_wav: Option<String>,
}
fn one_f64() -> f64 {
    1.0
}

fn tts_speak(_ws: &Arc<Workspace>, _caller: Caller, arg: Value) -> Reply {
    let a: TtsSpeakArgs = args(arg)?;
    if a.sentences.is_empty() {
        return Err(Fault::new("arguments", "No sentences provided."));
    }
    if let Some(wav_path) = &a.dry_run_wav {
        let p = Path::new(wav_path);
        if !p.is_absolute() {
            return Err(Fault::new("arguments", "dry_run_wav must be an absolute path."));
        }
        let backend = synthesize_wav(&a.sentences[0], a.speed, p, true).map_err(Fault::from)?;
        let bytes = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        return Ok(json!({ "ok": true, "backend": backend, "wav": wav_path, "bytes": bytes }));
    }

    let mut st = tts_lock().lock().unwrap();
    st.kill_child();
    st.epoch += 1;
    let epoch = st.epoch;
    st.sentences = a.sentences;
    st.index = a.index.min(st.sentences.len().saturating_sub(1));
    st.speed = a.speed.clamp(0.5, 2.5);
    if let Some((backend, _)) = detect_tts_backend() {
        st.backend = backend.into();
        st.status = "playing";
        st.message.clear();
        let snap = st.snapshot();
        drop(st);
        spawn_tts_loop(epoch);
        Ok(snap)
    } else {
        st.backend = "none".into();
        st.status = "paused";
        st.message = "No local TTS voice installed (install piper + ONNX model or espeak-ng).".into();
        Ok(st.snapshot())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TtsControlArgs {
    action: String, // "pause" | "resume" | "stop" | "skip" | "speed"
    #[serde(default)]
    delta: i32,
    #[serde(default)]
    speed: Option<f64>,
}

fn tts_control(_ws: &Arc<Workspace>, _caller: Caller, arg: Value) -> Reply {
    let a: TtsControlArgs = args(arg)?;
    let mut st = tts_lock().lock().unwrap();
    let mut restart_gen = None;
    match a.action.as_str() {
        "pause" => {
            st.kill_child();
            st.epoch += 1;
            if st.status == "playing" {
                st.status = "paused";
            }
        }
        "resume" => {
            if !st.sentences.is_empty() && detect_tts_backend().is_some() {
                st.epoch += 1;
                st.status = "playing";
                restart_gen = Some(st.epoch);
            }
        }
        "stop" => {
            st.kill_child();
            st.epoch += 1;
            st.status = "idle";
            st.index = 0;
        }
        "skip" => {
            let was_playing = st.status == "playing";
            st.kill_child();
            let total = st.sentences.len();
            if total > 0 {
                let next = (st.index as i64 + a.delta as i64).clamp(0, (total - 1) as i64) as usize;
                st.index = next;
            }
            if was_playing && detect_tts_backend().is_some() {
                st.epoch += 1;
                restart_gen = Some(st.epoch);
            }
        }
        "speed" => {
            if let Some(s) = a.speed {
                st.speed = s.clamp(0.5, 2.5);
            }
            if st.status == "playing" && detect_tts_backend().is_some() {
                st.kill_child();
                st.epoch += 1;
                restart_gen = Some(st.epoch);
            }
        }
        _ => return Err(Fault::new("arguments", "Unknown TTS action.")),
    }
    let snap = st.snapshot();
    drop(st);
    if let Some(g) = restart_gen {
        spawn_tts_loop(g);
    }
    Ok(snap)
}

fn tts_state(_ws: &Arc<Workspace>, _caller: Caller, _arg: Value) -> Reply {
    Ok(tts_lock().lock().unwrap().snapshot())
}
