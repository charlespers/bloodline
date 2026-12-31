// Chrome's postData is text, even for binary data. Accept only the native
// three-part representation: framing and fields, the chosen bytes, the rest.
// Never reconstruct or replace a request. Missing bytes mean no send.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub struct File {
    action: String,
    field: String,
    name: String,
    hash: [u8; 32],
}

impl File {
    pub fn new(before: &Value, name: &str, data: &[u8]) -> Self {
        Self {
            action: before[1].as_str().unwrap_or_default().into(),
            field: before[2].as_str().unwrap_or_default().into(),
            name: name.into(),
            hash: Sha256::digest(data).into(),
        }
    }

    pub fn manifest(&self, url: &str, mime: &str, entries: &Value) -> Option<String> {
        let boundary = mime.strip_prefix("multipart/form-data; boundary=")?;
        if self.action != url
            || !(16..=70).contains(&boundary.len())
            || !boundary.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            || self.name.contains(['"', '\\', '\r', '\n'])
        {
            return None;
        }
        let [first, file, last] = entries.as_array()?.as_slice() else { return None };
        let bytes = |v: &Value, n| crate::script::decode(v["bytes"].as_str().filter(|s| s.len() <= n)?).ok();
        let data = bytes(file, 23 << 20)?;
        let hash = Sha256::digest(&data);
        if hash[..] != self.hash || data.windows(boundary.len()).any(|w| w == boundary.as_bytes()) {
            return None;
        }
        let first = String::from_utf8(bytes(first, 65536)?).ok()?;
        let last = String::from_utf8(bytes(last, 65536)?).ok()?;
        let frame = format!("--{boundary}");
        let mut fields = json!({});
        let (before, header) = first.rsplit_once(&frame)?;
        let after = last.strip_prefix("\r\n")?.strip_suffix(&format!("{frame}--\r\n"))?;
        let parts = |s: &str| if s.is_empty() || s.starts_with(&frame) { Some(()) } else { None };
        parts(before)?;
        parts(after)?;
        for (part, is_file) in
            before.split(&frame).skip(1).map(|p| (p, false)).chain([(header, true)]).chain(after.split(&frame).skip(1).map(|p| (p, false)))
        {
            let (field, value) = part.strip_prefix("\r\nContent-Disposition: form-data; name=\"")?.split_once('"')?;
            if field.is_empty() || !field.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-[]".contains(&b)) || fields.get(field).is_some()
            {
                return None;
            }
            fields[field] = if is_file {
                if field != self.field || value != format!("; filename=\"{}\"\r\nContent-Type: application/octet-stream\r\n\r\n", self.name)
                {
                    return None;
                }
                json!(format!("File: {} ({} bytes, SHA-256 {hash:x})", self.name, data.len()))
            } else {
                json!(value.strip_prefix("\r\n\r\n")?.strip_suffix("\r\n")?)
            };
        }
        Some(fields.to_string())
    }
}

// A PDF can put lone UTF-16 surrogates in Chrome's deprecated postData
// string. serde_json rejects that string, losing even the interception id.
// Skip just that field; leave the real base64 entries intact for verification.
pub fn binary(raw: &str) -> Option<Value> {
    #[derive(serde::Deserialize)]
    struct Pause {
        request: Body,
        #[serde(flatten)]
        fields: Value,
    }
    #[derive(serde::Deserialize)]
    struct Body {
        #[serde(rename = "postData")]
        _text: serde::de::IgnoredAny,
        #[serde(flatten)]
        fields: Value,
    }
    let mut pause: Pause = serde_json::from_str(raw).ok()?;
    pause.request.fields["hasPostData"] = true.into();
    pause.fields["request"] = pause.request.fields;
    Some(pause.fields)
}
