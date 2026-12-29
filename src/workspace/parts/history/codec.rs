// Keep the original R (literal) and L (size-prefixed LZ4 block) tags.
pub fn compress(src: &[u8]) -> Vec<u8> {
    let block = lz4_flex::compress_prepend_size(src);
    if block.len() < src.len() { [b"L", block.as_slice()].concat() } else { [b"R", src].concat() }
}

pub fn decompress(data: &[u8]) -> Result<Vec<u8>, String> {
    match data {
        [b'R', raw @ ..] => Ok(raw.to_vec()),
        [b'L', block @ ..] if block.len() >= 4 => {
            let len = u32::from_le_bytes(block[..4].try_into().unwrap()) as usize;
            if len <= 64 << 20 {
                let bytes = lz4_flex::decompress(&block[4..], len).map_err(|e| e.to_string())?;
                if bytes.len() == len {
                    return Ok(bytes);
                }
            }
            Err("Invalid snapshot size.".into())
        }
        _ => Err("Invalid snapshot.".into()),
    }
}

pub fn line_diff(old: &str, new: &str) -> String {
    similar::TextDiff::configure()
        .timeout(std::time::Duration::from_millis(100))
        .diff_lines(old, new)
        .unified_diff()
        .context_radius(1)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compress_roundtrip_and_shrinks_markdown() {
        let sample = "# Pricing Guide\n\n".repeat(40)
            + "Interactive seat slider for team pricing tiers and enterprise billing.\n".repeat(30).as_str();
        let z = compress(sample.as_bytes());
        assert!(z.len() * 3 < sample.len(), "expected >3x compression: {} -> {}", sample.len(), z.len());
        let back = decompress(&z).unwrap();
        assert_eq!(back, sample.as_bytes());
    }

    #[test]
    fn line_diff_emits_only_changed_lines() {
        let a = "Line 1\nLine 2\nOld price: $10\nLine 4\nLine 5\n";
        let b = "Line 1\nLine 2\nNew price: $15\nLine 4\nLine 5\n";
        let d = line_diff(a, b);
        assert!(d.contains("-Old price: $10"));
        assert!(d.contains("+New price: $15"));
        assert!(!d.contains("Line 1"));
        assert!(!d.contains("Line 5"));
    }
}
