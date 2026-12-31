//! Packs and signs the panel the way Chrome wants it: a zip behind a signed header (CRX3). openssl keeps and uses the key.
use crate::paths::Result;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn openssl(args: &[&str], given: &[u8]) -> Result<Vec<u8>> {
    let mut child = Command::new("openssl")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("openssl is needed to sign the panel: {e}"))?;
    let mut to = child.stdin.take().unwrap();
    let out = std::thread::scope(|s| {
        s.spawn(move || to.write_all(given));
        child.wait_with_output()
    });
    let out = out.map_err(|e| e.to_string())?;
    if out.status.success() { Ok(out.stdout) } else { Err(format!("openssl: {}", String::from_utf8_lossy(&out.stderr).trim())) }
}
pub fn new_key() -> Result<Vec<u8>> {
    openssl(&["genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048"], b"")
}
fn public(key: &Path) -> Result<Vec<u8>> {
    openssl(&["pkey", "-pubout", "-outform", "DER", "-in", &key.to_string_lossy()], b"")
}
fn raw_id(public: &[u8]) -> Result<Vec<u8>> {
    Ok(openssl(&["dgst", "-sha256", "-binary"], public)?[..16].to_vec())
}
/// Chrome makes the extension's id from the key: 32 letters from a to p.
pub fn id(key: &Path) -> Result<String> {
    Ok(raw_id(&public(key)?)?.iter().flat_map(|b| [b >> 4, b & 15]).map(|n| (b'a' + n) as char).collect())
}

/// One field of a protocol buffer that holds bytes.
fn field(number: u32, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for mut n in [number << 3 | 2, data.len() as u32] {
        while n > 127 {
            out.push(n as u8 | 128);
            n >>= 7
        }
        out.push(n as u8)
    }
    out.extend(data);
    out
}
pub fn pack(files: &[(String, Vec<u8>)], key: &Path) -> Result<Vec<u8>> {
    let (zip, public) = (zip(files), public(key)?);
    let signed = field(1, &raw_id(&public)?);
    let mut what = b"CRX3 SignedData\0".to_vec();
    what.extend((signed.len() as u32).to_le_bytes());
    what.extend(&signed);
    what.extend(&zip);
    let signature = openssl(&["dgst", "-sha256", "-sign", &key.to_string_lossy()], &what)?;
    let header = [field(2, &[field(1, &public), field(2, &signature)].concat()), field(10000, &signed)].concat();
    let mut out = b"Cr24".to_vec();
    out.extend(3u32.to_le_bytes());
    out.extend((header.len() as u32).to_le_bytes());
    out.extend(header);
    out.extend(zip);
    Ok(out)
}

fn crc(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| if c & 1 == 1 { c >> 1 ^ 0xedb88320 } else { c >> 1 }))
}
/// Not compressed: it is read once, from the same disk.
fn zip(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let mut about = Vec::new();
        for n in [10u16, 0, 0, 0, 33] {
            about.extend(n.to_le_bytes()) // version, flags, stored, midnight, 1 January 1980
        }
        for n in [crc(data), data.len() as u32, data.len() as u32, name.len() as u32] {
            about.extend(n.to_le_bytes()) // the name's length and, in the upper half, no extra field
        }
        list.extend(b"PK\x01\x02\x0a\0");
        list.extend(&about);
        list.extend([0; 10]);
        list.extend((out.len() as u32).to_le_bytes());
        list.extend(name.as_bytes());
        out.extend(b"PK\x03\x04");
        out.extend(&about);
        out.extend(name.as_bytes());
        out.extend(data);
    }
    let (at, count) = (out.len() as u32, files.len() as u16);
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend([count.to_le_bytes(), count.to_le_bytes()].concat());
    out.extend((list.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0; 2]);
    out
}
#[test]
fn the_checksum_is_the_one_zip_uses() {
    assert_eq!(crc(b"123456789"), 0xcbf43926);
}
