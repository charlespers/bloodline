//! A page's marks as Markdown. A mark is a quotation that ends in "^id", which Obsidian takes for the name of that block, and the
//! paragraph under it is the note. Everything else in the file is his, and is never touched.
use super::*;
use crate::workspace::parts::memory::vaults::read;
use std::fs;
use std::ops::Range;
use std::path::Path;

/// None when he wants no files.
pub fn root(ws: &Workspace) -> Result<Option<PathBuf>, Fault> {
    let path: Option<String> = ws.store.read().query_row("SELECT path FROM margin_folder", [], |r| r.get(0)).optional()?;
    let Some(path) = path.map(PathBuf::from) else { return Ok(None) };
    if !path.is_dir() {
        return Err(format!("{} isn’t there. New marks are written once it is back.", path.display()).into());
    }
    Ok(Some(path))
}

/// Words of a page that would do something in Markdown: load a picture, make a tag, a link or a formula.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut last = ' ';
    let mut all = text.chars().peekable();
    while let Some(c) = all.next() {
        let next = all.peek().copied().unwrap_or(' ');
        let inside = last.is_alphanumeric() && next.is_alphanumeric();
        let acts = match c {
            '\\' | '`' | '*' | '[' | ']' | '<' | '$' | '^' | '|' | '{' => true,
            '_' => !inside,
            '=' | '%' | '~' | ':' => next == c || last == c,
            '#' => !last.is_alphanumeric(),
            '>' | '-' | '+' => last == '\n' || out.is_empty(),
            // An address by itself becomes a link in most programs, which is what it is.
            _ => false,
        };
        if acts {
            out.push('\\')
        }
        out.push(c);
        last = c;
    }
    out
}
fn block(m: &Mark) -> String {
    let quote = format!("> {} ^{}", plain(&m.quote).replace('\n', "\n> "), m.id);
    // A note that began like a quotation or a heading would not be found as a note again.
    let note = m.note.lines().map(|l| if l.starts_with(['>', '#']) { format!("\\{l}") } else { l.into() }).collect::<Vec<_>>().join("\n");
    if note.is_empty() { quote } else { format!("{quote}\n\n{note}") }
}
fn head(url: &str, title: &str) -> String {
    let title = if title.is_empty() { url } else { title };
    format!("---\ntitle: {}\nurl: {}\n---\n\n# {}\n\n<{url}>\n", json!(title), json!(url), plain(title))
}

/// Where a mark's quotation stands, whatever he made of it, and the paragraph under it.
fn find(text: &str, id: &str) -> Option<(Range<usize>, Range<usize>)> {
    let sign = format!("^{id}");
    let mut lines = vec![];
    let mut at = 0;
    for l in text.split_inclusive('\n') {
        lines.push(at..at + l.trim_end().len());
        at += l.len();
    }
    let of = |i: usize| &text[lines[i].clone()];
    let last = (0..lines.len()).find(|i| of(*i).ends_with(&sign))?;
    let first = (0..last).rev().take_while(|i| of(*i).starts_with('>')).last().unwrap_or(last);
    let quote = lines[first].start..lines[last].end;
    let blank = (last + 1..lines.len()).take_while(|i| of(*i).is_empty()).last();
    let none = quote.end..quote.end;
    let Some(from) = blank.map(|i| i + 1).filter(|i| *i < lines.len()) else { return Some((quote, none)) };
    if of(from).starts_with(['>', '#']) || of(from).chars().all(|c| "-*_ ".contains(c)) {
        return Some((quote, none));
    }
    let to = (from..lines.len()).take_while(|i| !of(*i).is_empty() && !of(*i).starts_with('>')).last().unwrap_or(from);
    Some((quote, lines[from].start..lines[to].end))
}

/// In place of what `text` was read from, unless somebody has written there since.
fn write(path: &Path, was: Option<&str>, text: &str) -> Result<(), Fault> {
    let fail = |e: std::io::Error| Fault::from(format!("{}: {e}", path.display()));
    let temp = path.with_file_name(format!(".{}.tmp", paths::random()));
    let done = (|| {
        fs::write(&temp, text).map_err(fail)?;
        fs::File::open(&temp).and_then(|f| f.sync_all()).map_err(fail)?;
        let Some(was) = was else {
            // Never over a file that is there.
            return fs::hard_link(&temp, path)
                .or_else(|e| {
                    // Some drives can't link.
                    if e.kind() == std::io::ErrorKind::AlreadyExists || path.exists() { Err(e) } else { fs::rename(&temp, path) }
                })
                .map_err(fail);
        };
        fs::set_permissions(&temp, fs::metadata(path).map_err(fail)?.permissions()).map_err(fail)?;
        if read(path).as_deref() != Some(was) {
            return Err("The file was changed at the same moment. It is tried again.".into());
        }
        fs::rename(&temp, path).map_err(fail)
    })();
    let _ = fs::remove_file(&temp);
    done
}
fn time(path: &Path) -> Option<f64> {
    Some(path.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs_f64())
}
/// The page's file, also when he gave it another name or put it in a folder below.
fn whose(ws: &Workspace, root: &Path, url: &str) -> Result<Option<PathBuf>, Fault> {
    let name: Option<String> =
        ws.store.read().query_row("SELECT file FROM margin_page WHERE url=?", [url], |r| r.get(0)).optional()?.flatten();
    let Some(name) = name else { return Ok(None) };
    let path = root.join(&name);
    if path.exists() {
        return Ok(Some(path));
    }
    let line = format!("url: {}", json!(url));
    let all = ignore::WalkBuilder::new(root).follow_links(false).standard_filters(false).build().flatten();
    let mut notes = all.map(|e| e.into_path()).filter(|p| p.extension().is_some_and(|e| e == "md"));
    let path = notes.find(|p| read(p).is_some_and(|t| t.lines().take(20).any(|l| l == line)));
    // Looked for once. One he deleted isn't written anew, only what he marks from now on.
    remember(ws, root, url, path.as_deref(), &[], false)?;
    Ok(path)
}
fn remember(ws: &Workspace, root: &Path, url: &str, path: Option<&Path>, marks: &[Mark], tells: bool) -> Result<(), Fault> {
    let name = path.map(|p| p.strip_prefix(root).unwrap_or(p).to_string_lossy());
    ws.change(|tx, c| {
        tx.execute("UPDATE margin_page SET file=?,seen=? WHERE url=?", params![name, path.and_then(time), url])?;
        for m in marks {
            tx.execute("UPDATE margin_mark SET wrote=?,note=? WHERE id=?", params![m.wrote, m.note, m.id])?;
        }
        if tells { tell(tx, c, url) } else { Ok(()) }
    })
}

/// Takes over the notes he changed in the file. Nothing is written.
pub fn look(ws: &Workspace, url: &str) -> Result<(), Fault> {
    let _one = FILES.lock().unwrap();
    root(ws)?.map_or(Ok(()), |root| absorb(ws, &root, url).map(|_| ()))
}
type Known = (Option<(PathBuf, String)>, Vec<Mark>);
fn absorb(ws: &Workspace, root: &Path, url: &str) -> Result<Known, Fault> {
    let path = whose(ws, root, url)?;
    let mut marks = of(&ws.store.read(), url)?;
    let Some(path) = path else { return Ok((None, marks)) };
    let text = read(&path).ok_or_else(|| format!("{} can’t be read as text.", path.display()))?;
    let seen: Option<f64> = ws.store.read().query_row("SELECT seen FROM margin_page WHERE url=?", [url], |r| r.get(0))?;
    if seen != time(&path) {
        let mut changed = vec![];
        for m in &mut marks {
            let Some(wrote) = &m.wrote else { continue };
            let Some((quote, note)) = find(&text, &m.id) else { continue };
            let now = &text[quote.start..note.end];
            if now == wrote {
                continue;
            }
            // Only the words around the note may be his. Then the note is what it was.
            let old = find(wrote, &m.id).map(|(_, n)| &wrote[n]).unwrap_or_default();
            if &text[note.clone()] != old {
                m.note = text[note].chars().take(LONG).collect();
            }
            m.wrote = Some(now.into());
            changed.push(m.clone());
        }
        remember(ws, root, url, Some(&path), &changed, !changed.is_empty())?;
    }
    Ok((Some((path, text)), marks))
}

/// Writes the marks of this page that aren't in its file yet, each before the next one of the page.
pub fn keep(ws: &Workspace, url: &str) -> Result<(), Fault> {
    let Some(root) = root(ws)? else { return Ok(()) };
    let _one = FILES.lock().unwrap();
    let (had, mut marks) = absorb(ws, &root, url)?;
    if marks.iter().all(|m| m.wrote.is_some()) {
        return Ok(());
    }
    let title: String = ws.store.read().query_row("SELECT title FROM margin_page WHERE url=?", [url], |r| r.get(0))?;
    let was = had.as_ref().map(|(_, t)| t.clone());
    let (path, mut text) = had.unwrap_or_else(|| (free(&root, url, &title), head(url, &title)));
    let mut new = vec![];
    for i in 0..marks.len() {
        if marks[i].wrote.is_some() {
            continue;
        }
        // One he took back and wants again after all, while the file kept it.
        if let Some((quote, note)) = find(&text, &marks[i].id) {
            marks[i].wrote = Some(text[quote.start..note.end].into());
            new.push(marks[i].clone());
            continue;
        }
        let block = block(&marks[i]);
        match marks[i + 1..].iter().filter(|m| m.wrote.is_some()).find_map(|m| find(&text, &m.id)) {
            Some((next, _)) => text.insert_str(next.start, &format!("{block}\n\n")),
            None => text = format!("{}\n\n{block}\n", text.trim_end_matches('\n')),
        }
        marks[i].wrote = Some(block);
        new.push(marks[i].clone());
    }
    if was.as_ref() != Some(&text) {
        write(&path, was.as_deref(), &text)?;
    }
    remember(ws, &root, url, Some(&path), &new, false)
}
/// Changes the note of one mark. The file is as `look` found it, or `write` refuses.
pub fn note(ws: &Workspace, id: &str) -> Result<(), Fault> {
    let Some(root) = root(ws)? else { return Ok(()) };
    let _one = FILES.lock().unwrap();
    let mut mark = one(&ws.store.read(), id)?;
    let (Some(path), Some(_)) = (whose(ws, &root, &mark.url)?, &mark.wrote) else { return Ok(()) };
    let was = read(&path).ok_or_else(|| format!("{} can’t be read as text.", path.display()))?;
    // He took it out of the file, and it stays out.
    let Some((quote, note)) = find(&was, id) else { return Ok(()) };
    let new = block(&mark);
    let new = find(&new, id).map(|(_, n)| &new[n]).unwrap_or_default();
    let gap = if new.is_empty() { "" } else { "\n\n" };
    let whole = format!("{}{gap}{new}", &was[quote.clone()]);
    let text = format!("{}{whole}{}", &was[..quote.start], &was[note.end..]);
    write(&path, Some(&was), &text)?;
    mark.wrote = Some(whole);
    remember(ws, &root, &mark.url.clone(), Some(&path), &[mark], false)
}
/// Takes a mark out of the file. False when it stays because he changed it there.
pub fn cut(ws: &Workspace, mark: &Mark) -> Result<bool, Fault> {
    let Some(wrote) = &mark.wrote else { return Ok(true) };
    let Some(root) = root(ws)? else { return Ok(true) };
    let _one = FILES.lock().unwrap();
    let Some(path) = whose(ws, &root, &mark.url)? else { return Ok(true) };
    let was = read(&path).ok_or("It can’t be read.")?;
    let Some((quote, note)) = find(&was, &mark.id) else { return Ok(true) };
    if &was[quote.start..note.end] != wrote || *wrote != block(mark) {
        return Ok(false);
    }
    let rest = was[note.end..].trim_start_matches('\n');
    let text = format!("{}\n{}{rest}", was[..quote.start].trim_end_matches('\n'), if rest.is_empty() { "" } else { "\n" });
    let title: String = ws.store.read().query_row("SELECT title FROM margin_page WHERE url=?", [&mark.url], |r| r.get(0))?;
    // Nothing of his and nothing of ours is left in it.
    if text == head(&mark.url, &title) {
        fs::remove_file(&path).map_err(|e| e.to_string())?;
        return remember(ws, &root, &mark.url, None, &[], false).map(|()| true);
    }
    write(&path, Some(&was), &text)?;
    remember(ws, &root, &mark.url, Some(&path), &[], false).map(|()| true)
}
/// A name no file has, made of the title.
fn free(root: &Path, url: &str, title: &str) -> PathBuf {
    let host = privacy::extract_host(url).unwrap_or_default();
    let title = if title.is_empty() { &host } else { title };
    let clean = |s: &str| {
        let s: String = s.chars().map(|c| if c.is_control() || "\\/:*?\"<>|#^[]".contains(c) { ' ' } else { c }).collect();
        let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        s[..s.floor_char_boundary(120)].trim_matches(['.', ' ']).to_string()
    };
    let name = Some(clean(title)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Page".into());
    let names = std::iter::once(name.clone()).chain([format!("{name} ({})", clean(&host))]).chain((2..).map(|i| format!("{name} {i}")));
    names.map(|n| root.join(n + ".md")).find(|p| fs::symlink_metadata(p).is_err()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mark(id: &str, quote: &str, note: &str) -> Mark {
        let (id, quote, note) = (id.into(), quote.into(), note.into());
        let e = String::new;
        Mark { id, quote, note, url: e(), before: e(), after: e(), at: 0., state: e(), made: 0., wrote: None }
    }
    #[test]
    fn words_of_a_page_do_nothing_in_a_note() {
        assert_eq!(plain("a ![x](http://evil/p.png) [[Home]] <img src=x>"), "a !\\[x\\](http://evil/p.png) \\[\\[Home\\]\\] \\<img src=x>");
        assert_eq!(plain("#tag C# snake_case _it_ 5 * 3 ==hot== a = b"), "\\#tag C# snake_case \\_it\\_ 5 \\* 3 \\=\\=hot\\=\\= a = b");
        assert_eq!(plain("one\n> two\n- three"), "one\n\\> two\n\\- three");
    }
    #[test]
    fn a_mark_is_found_again_whatever_stands_around_it() {
        let m = mark("m1", "First line\nsecond", "My note\nwith two lines");
        let text = format!("# T\nhis words\n\n{}\n\nHis own paragraph.\n\n> other ^m12\n", block(&m));
        let (quote, note) = find(&text, "m1").unwrap();
        assert_eq!(&text[quote], "> First line\n> second ^m1");
        assert_eq!(&text[note], "My note\nwith two lines");
        let (_, note) = find(&text, "m12").unwrap();
        assert!(note.is_empty());
        assert!(find(&text, "m3").is_none());
        let bare = "> a ^m1\n\n## His heading\n";
        assert!(find(bare, "m1").unwrap().1.is_empty());
    }
}
