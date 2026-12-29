#[macro_use]
mod common;
use common::Home;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

struct Front(BufReader<UnixStream>, u64);
impl Front {
    fn new(h: &Home) -> Front {
        h.run("start", "1");
        let link = UnixStream::connect(h.dir.join("bloodline.front")).unwrap();
        link.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
        Front(BufReader::new(link), 0)
    }
    fn ask(&mut self, op: &str, arg: Value) -> Value {
        self.1 += 1;
        let id = self.1;
        self.0.get_mut().write_all((json!({ "id": id, "op": op, "arg": arg }).to_string() + "\n").as_bytes()).unwrap();
        loop {
            let mut line = String::new();
            self.0.read_line(&mut line).unwrap();
            let got: Value = serde_json::from_str(&line).unwrap();
            if got["id"] == id {
                return got;
            }
        }
    }
    fn ok(&mut self, op: &str, arg: Value) -> Value {
        let mut got = self.ask(op, arg);
        assert!(got.get("error").is_none(), "{op}: {got}");
        got["ok"].take()
    }
}

/// Minimal valid 2-page PDF generator with real xref table so `pdftotext` parses it cleanly.
fn sample_pdf(page1: &str, page2: &str) -> Vec<u8> {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
    let s1 = format!("BT /F1 14 Tf 50 720 Td ({}) Tj ET", esc(page1));
    let s2 = format!("BT /F1 14 Tf 50 720 Td ({}) Tj ET", esc(page2));
    let objs = vec![
        "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_string(),
        "2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n".to_string(),
        "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 7 0 R >> >> /Contents 5 0 R >>\nendobj\n"
            .to_string(),
        "4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 7 0 R >> >> /Contents 6 0 R >>\nendobj\n"
            .to_string(),
        format!("5 0 obj\n<< /Length {} >>\nstream\n{s1}\nendstream\nendobj\n", s1.len()),
        format!("6 0 obj\n<< /Length {} >>\nstream\n{s2}\nendstream\nendobj\n", s2.len()),
        "7 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_string(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = vec![0usize];
    for o in &objs {
        offsets.push(out.len());
        out.extend_from_slice(o.as_bytes());
    }
    let xref_pos = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).as_bytes());
    for off in &offsets[1..] {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n", offsets.len()).as_bytes());
    out
}

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in data.chunks(3) {
        let n = c.iter().fold(0u32, |a, b| a << 8 | *b as u32) << (8 * (3 - c.len()));
        for i in 0..4 {
            s.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

#[test]
fn pdf_blob_is_extracted_by_pdftotext() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    let bytes = sample_pdf("Quarterly Statement $4,250,000", "Page Two Appendix");
    let put = f.ok("blob.put", json!({ "type": "application/pdf", "name": "auth.pdf", "data": b64(&bytes), "last": true }));
    let res = f.ok("page.pdf", json!({ "blob": put["id"] }));
    assert_eq!(res["pages"], 2);
    assert_eq!(res["truncated"], false);
    has!(res["text"].as_str().unwrap(), "Quarterly Statement $4,250,000", "Page Two Appendix");
}

#[test]
fn local_pdf_path_works_and_rejects_non_pdf() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    let pdf_path = h.dir.join("invoice.pdf");
    std::fs::write(&pdf_path, sample_pdf("Invoice #9912 Total $840.00", "Paid")).unwrap();
    let res = f.ok("page.pdf", json!({ "path": pdf_path.to_str().unwrap() }));
    has!(res["text"].as_str().unwrap(), "Invoice #9912 Total $840.00");

    let txt_path = h.dir.join("secret.txt");
    std::fs::write(&txt_path, "not a pdf").unwrap();
    let err = f.ask("page.pdf", json!({ "path": txt_path.to_str().unwrap() }));
    assert_eq!(err["error"]["code"], "arguments");
}

#[test]
fn tts_dry_run_wav_and_control_state_machine() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    let wav = h.dir.join("out.wav");
    let dry = f.ok("page.tts.speak", json!({ "sentences": ["Hello world."], "speed": 1.25, "dry_run_wav": wav.to_str().unwrap() }));
    assert_eq!(dry["ok"], true);
    let bytes = std::fs::read(&wav).unwrap();
    assert!(bytes.len() > 44 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE");

    let st = f.ok("page.tts.speak", json!({ "sentences": ["First sentence.", "Second sentence.", "Third."], "speed": 1.0 }));
    assert_eq!(st["total"], 3);
    assert_eq!(st["index"], 0);
    let s2 = f.ok("page.tts.control", json!({ "action": "skip", "delta": 1 }));
    assert_eq!(s2["index"], 1);
    let s3 = f.ok("page.tts.control", json!({ "action": "speed", "speed": 1.5 }));
    assert_eq!(s3["speed"], 1.5);
    let s4 = f.ok("page.tts.control", json!({ "action": "stop" }));
    assert_eq!(s4["state"], "idle");
}
