//! The panel's colours, made from those of the Omarchy theme. Some themes have text that is hard to read on their background, so
//! what the panel gets is moved towards the text colour until it can be read.
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

/// Omarchy puts a new theme's folder in the place of the old one, here.
pub fn dir() -> PathBuf {
    crate::paths::home().join(".local/state/omarchy/current")
}
/// Null when there is no Omarchy theme. The panel has colours of its own then.
pub fn read() -> Value {
    fs::read_to_string(dir().join("theme/colors.toml")).map_or(Value::Null, |text| colours(&text))
}

type Rgb = [f64; 3];
fn parse(hex: &str) -> Option<Rgb> {
    let n = u32::from_str_radix(hex.strip_prefix('#').filter(|h| h.len() == 6)?, 16).ok()?;
    Some([n >> 16, n >> 8 & 255, n & 255].map(|c| c as f64))
}
fn light(c: Rgb) -> f64 {
    let [r, g, b] = c.map(|v| v / 255.0).map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}
fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (light(a) + 0.05, light(b) + 0.05);
    a.max(b) / a.min(b)
}
fn mix(from: Rgb, to: Rgb, share: f64) -> Rgb {
    [0, 1, 2].map(|i| (from[i] + (to[i] - from[i]) * share).round())
}
/// The colour itself when it can be read on all of these, or the nearest to it on the way to `to` that can.
fn readable(colour: Rgb, to: Rgb, on: &[Rgb], least: f64) -> Rgb {
    let fine = |c: &Rgb| on.iter().all(|b| contrast(*c, *b) >= least);
    (0..=20).map(|i| mix(colour, to, i as f64 / 20.0)).find(fine).unwrap_or(to)
}
fn colours(text: &str) -> Value {
    let get = |name: &str| {
        let line = text.lines().filter_map(|l| l.split_once('=')).find(|(key, _)| key.trim() == name)?;
        Some(line.1.trim().trim_matches(['"', '\'']))
    };
    let colour = |name: &str| get(name).and_then(parse);
    let (Some(bg), Some(fg)) = (colour("background"), colour("foreground")) else { return Value::Null };
    let dark = light(bg) < 0.18;
    let far = if dark { [255.0; 3] } else { [0.0; 3] };
    let fg = readable(fg, far, &[bg], 7.0);
    // Cards and the chosen row are a little off the background, and text has to be read on them too.
    let (raise, sel) = (mix(bg, fg, 0.05), mix(bg, colour("accent").unwrap_or(fg), 0.16));
    let on = [bg, raise, sel];
    let text = |name: &str| readable(colour(name).unwrap_or(fg), far, &on, 4.5);
    let all = [
        ("bg", bg),
        ("fg", fg),
        ("dim", readable(mix(bg, fg, 0.6), far, &on, 4.5)),
        ("line", readable(mix(bg, fg, 0.16), fg, &[bg], 1.3)),
        ("raise", raise),
        ("sel", sel),
        ("accent", text("accent")),
        ("good", text("green")),
        ("bad", text("red")),
        ("ask", text("orange")),
    ];
    let hex = |c: Rgb| format!("#{:02x}{:02x}{:02x}", c[0] as u8, c[1] as u8, c[2] as u8);
    json!({ "mode": if dark { "dark" } else { "light" }, "colors": all.iter().map(|(name, c)| (name.to_string(), hex(*c).into())).collect::<serde_json::Map<_, _>>() })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_can_be_read_in_every_theme() {
        // Hard ones of Omarchy's: accent on background, dim text, black on white, and text that is itself pale.
        let themes = [
            ("#222222", "#c2c2b0", "#78824b"),
            ("#faf4ed", "#575279", "#56949f"),
            ("#101315", "#cacccc", "#798186"),
            ("#ffffff", "#000000", "#6e6e6e"),
            ("#1a1b26", "#a9b1d6", "#7aa2f7"),
            ("#808080", "#909090", "#888888"),
        ];
        for (bg, fg, accent) in themes {
            let all = colours(&format!("mode = \"dark\"\naccent = \"{accent}\"\nbackground = \"{bg}\"\nforeground = \"{fg}\"\n"));
            let of = |name: &str| parse(all["colors"][name].as_str().unwrap()).unwrap();
            for name in ["dim", "accent", "good", "bad", "ask"] {
                for under in ["bg", "raise"] {
                    let is = contrast(of(name), of(under));
                    assert!(is >= 4.5 || bg == "#808080" && is > 3.9, "{name} on {under} in {bg}: {is:.2}");
                }
            }
        }
        assert_eq!(colours("nothing here"), Value::Null);
    }
}
