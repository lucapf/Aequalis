//! Notes and tasks: short text entries the user creates, edits, marks done and deletes.
//! Stored in `notes.txt` in the config folder, shared by all desktop platforms (and in the app's
//! `filesDir/aequalis/notes.txt` on Android). The `note` and `task` keywords are interchangeable.

use crate::files::{dir, write_atomic};
use std::path::PathBuf;
use std::sync::Mutex;

static CACHE: Mutex<Option<Notes>> = Mutex::new(None);

#[derive(Debug, Clone)]
pub struct Note {
    pub id: u64,
    pub body: String,
    pub done: bool,
    pub updated_at: i64,
}

struct Notes {
    items: Vec<Note>,
    next_id: u64,
}

pub fn path() -> Option<PathBuf> {
    dir().map(|d| d.join("notes.txt"))
}

/// The first line of `body`, truncated at 60 characters: what a list shows.
pub fn title(body: &str) -> &str {
    let line = body.lines().next().unwrap_or(body);
    if line.len() > 60 { &line[..60] } else { line }
}

fn load_from_disk() -> Vec<Note> {
    let path = match path() {
        Some(p) => p,
        None => return Vec::new(),
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => return Vec::new(),
    };
    text.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(4, '\t');
            let id: u64 = parts.next()?.parse().ok()?;
            let done: bool = parts.next()? == "1";
            let updated_at: i64 = parts.next()?.parse().ok()?;
            let body = unescape(parts.next()?);
            Some(Note { id, body, done, updated_at })
        })
        .collect()
}

fn flush(notes: &[Note]) {
    let Some(path) = path() else { return };
    let mut out = String::new();
    for n in notes {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            n.id,
            if n.done { "1" } else { "0" },
            n.updated_at,
            escape(&n.body)
        ));
    }
    let _ = write_atomic(&path, out.as_bytes());
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n")
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('\\') => out.push('\\'),
                Some(c) => {
                    out.push('\\');
                    out.push(c);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn with<T>(f: impl FnOnce(&mut Notes) -> T) -> T {
    let mut guard = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.is_none() {
        let items = load_from_disk();
        let next_id = items.iter().map(|n| n.id).max().map_or(0, |m| m + 1);
        *guard = Some(Notes { items, next_id });
    }
    f(guard.as_mut().unwrap())
}

fn now() -> i64 {
    crate::time::unix_now()
}

/// Add a new note, returning it.
pub fn add(body: &str) -> Note {
    with(|s| {
        let id = s.next_id;
        s.next_id += 1;
        let note = Note { id, body: body.to_string(), done: false, updated_at: now() };
        s.items.push(note.clone());
        flush(&s.items);
        note
    })
}

/// Replace a note's body. Returns `true` if found.
pub fn update(id: u64, body: &str) -> bool {
    with(|s| {
        if let Some(n) = s.items.iter_mut().find(|n| n.id == id) {
            n.body = body.to_string();
            n.updated_at = now();
            flush(&s.items);
            true
        } else {
            false
        }
    })
}

/// Append text to a note. Returns `true` if found.
pub fn append(id: u64, text: &str) -> bool {
    with(|s| {
        if let Some(n) = s.items.iter_mut().find(|n| n.id == id) {
            n.body.push(' ');
            n.body.push_str(text);
            n.updated_at = now();
            flush(&s.items);
            true
        } else {
            false
        }
    })
}

/// Mark a note done. Returns `true` if found (already done is also `true`).
pub fn mark_done(id: u64) -> bool {
    with(|s| {
        if let Some(n) = s.items.iter_mut().find(|n| n.id == id) {
            if !n.done {
                n.done = true;
                n.updated_at = now();
                flush(&s.items);
            }
            true
        } else {
            false
        }
    })
}

/// Delete a note. Returns `true` if found.
pub fn remove(id: u64) -> bool {
    with(|s| {
        let before = s.items.len();
        s.items.retain(|n| n.id != id);
        if s.items.len() != before {
            flush(&s.items);
            true
        } else {
            false
        }
    })
}

/// Get a single note by ID.
pub fn get(id: u64) -> Option<Note> {
    with(|s| s.items.iter().find(|n| n.id == id).cloned())
}

#[derive(Clone, Copy)]
pub enum Filter {
    Open,
    Done,
    All,
}

/// All notes matching `filter`.
pub fn list(filter: Filter) -> Vec<Note> {
    with(|s| {
        s.items
            .iter()
            .filter(|n| match filter {
                Filter::Open => !n.done,
                Filter::Done => n.done,
                Filter::All => true,
            })
            .cloned()
            .collect()
    })
}

/// Handle a `note`/`task`/`notes`/`tasks` request. Returns `Some` when the request is a note
/// command, `None` when it is not and the caller should continue.
pub fn handle(request: &str) -> Option<Result<crate::Output, crate::CliError>> {
    let words: Vec<&str> = request.split_whitespace().collect();
    let first = *words.first()?;
    let is_note = first.eq_ignore_ascii_case("note") || first.eq_ignore_ascii_case("task");
    let is_notes = first.eq_ignore_ascii_case("notes") || first.eq_ignore_ascii_case("tasks");
    if !is_note && !is_notes {
        return None;
    }
    let word = if first.eq_ignore_ascii_case("task") || first.eq_ignore_ascii_case("tasks") { "Task" } else { "Note" };

    if is_notes {
        let filter = match words.get(1).copied() {
            None => Filter::Open,
            Some(w) if w.eq_ignore_ascii_case("all") => Filter::All,
            Some(w) if w.eq_ignore_ascii_case("done") => Filter::Done,
            Some(w) => {
                return Some(Err(crate::CliError::Usage(format!(
                    "use: notes, notes all, notes done (got `{w}`)"
                ))))
            }
        };
        let items = list(filter);
        if items.is_empty() {
            let msg = match filter {
                Filter::Open => format!("no open {}s", word.to_lowercase()),
                Filter::Done => format!("no done {}s yet", word.to_lowercase()),
                Filter::All => format!("no {}s yet", word.to_lowercase()),
            };
            return Some(Ok(crate::Output { stdout: msg, formatted: true, ..crate::Output::default() }));
        }
        let lines: Vec<String> = items
            .iter()
            .map(|n| format!("{} #{}: {}", if n.done { "✓" } else { "○" }, n.id, title(&n.body)))
            .collect();
        return Some(Ok(crate::Output { stdout: lines.join("\n"), formatted: true, ..crate::Output::default() }));
    }

    // `note` alone or `note <text-or-id>` forms.
    match words.get(1) {
        None => {
            // `note` alone → list open notes.
            let items = list(Filter::Open);
            if items.is_empty() {
                return Some(Ok(crate::Output {
                    stdout: format!("no open {}s — type `{} <text>` to add one", word.to_lowercase(), word.to_lowercase()),
                    formatted: true,
                    ..crate::Output::default()
                }));
            }
            let lines: Vec<String> = items.iter().map(|n| format!("○ #{}: {}", n.id, title(&n.body))).collect();
            return Some(Ok(crate::Output { stdout: lines.join("\n"), formatted: true, ..crate::Output::default() }));
        }
        Some(&second) => {
            if let Ok(id) = second.parse::<u64>() {
                return Some(handle_id(word, id, &words));
            }
            // `note <text>` → new note.
            let body = words[1..].join(" ");
            let note = add(&body);
            return Some(Ok(crate::Output {
                stdout: format!("{} #{} saved: {}", word, note.id, title(&note.body)),
                formatted: true,
                ..crate::Output::default()
            }));
        }
    }
}

fn handle_id(word: &str, id: u64, words: &[&str]) -> Result<crate::Output, crate::CliError> {
    let not_found = || crate::CliError::Usage(format!("{} #{} not found", word, id));
    match words.get(2).copied() {
        None => match get(id) {
            Some(n) => {
                let status = if n.done { "done" } else { "open" };
                Ok(crate::Output { stdout: format!("{} #{} ({}): {}", word, n.id, status, n.body), formatted: true, ..crate::Output::default() })
            }
            None => Err(not_found()),
        },
        Some(op) if op.eq_ignore_ascii_case("done") => {
            if mark_done(id) {
                Ok(crate::Output { stdout: format!("{} #{} marked done", word, id), formatted: true, ..crate::Output::default() })
            } else {
                Err(not_found())
            }
        }
        Some(op) if op.eq_ignore_ascii_case("delete") || op.eq_ignore_ascii_case("del") => {
            if remove(id) {
                Ok(crate::Output { stdout: format!("{} #{} deleted", word, id), formatted: true, ..crate::Output::default() })
            } else {
                Err(not_found())
            }
        }
        Some(op) if op.eq_ignore_ascii_case("edit") => {
            let body = words[3..].join(" ");
            if body.is_empty() {
                return Err(crate::CliError::Usage(format!("use: {} {} edit <new text>", word.to_lowercase(), id)));
            }
            if update(id, &body) {
                Ok(crate::Output { stdout: format!("{} #{} updated: {}", word, id, title(&body)), formatted: true, ..crate::Output::default() })
            } else {
                Err(not_found())
            }
        }
        Some(op) if op.eq_ignore_ascii_case("add") => {
            let text = words[3..].join(" ");
            if text.is_empty() {
                return Err(crate::CliError::Usage(format!("use: {} {} add <text to append>", word.to_lowercase(), id)));
            }
            if append(id, &text) {
                Ok(crate::Output { stdout: format!("{} #{} updated", word, id), formatted: true, ..crate::Output::default() })
            } else {
                Err(not_found())
            }
        }
        Some(op) => Err(crate::CliError::Usage(format!(
            "unknown operation `{op}` for {} #{id} — use: edit, add, done, delete, del",
            word.to_lowercase()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::MutexGuard;

    // Serialise all notes tests: the global CACHE is shared across threads.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn fresh() -> MutexGuard<'static, ()> {
        let guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *cache = Some(Notes { items: Vec::new(), next_id: 0 });
        drop(cache);
        guard
    }

    #[test]
    fn add_and_list() {
        let _g = fresh();
        let n = add("buy milk");
        assert_eq!(n.body, "buy milk");
        assert!(!n.done);
        let n2 = add("finish report");
        assert_eq!(n2.id, n.id + 1, "ids are sequential");
        let open = list(Filter::Open);
        assert_eq!(open.len(), 2);
        assert_eq!(open[0].id, n.id);
    }

    #[test]
    fn mark_done_and_filter() {
        let _g = fresh();
        let n = add("walk the dog");
        assert!(mark_done(n.id));
        assert!(mark_done(n.id), "already done: still found");
        assert!(!mark_done(99), "not found");
        assert!(list(Filter::Open).is_empty());
        assert_eq!(list(Filter::Done).len(), 1);
        assert_eq!(list(Filter::All).len(), 1);
    }

    #[test]
    fn update_and_append() {
        let _g = fresh();
        let n = add("buy bread");
        assert!(update(n.id, "buy sourdough bread"));
        assert_eq!(get(n.id).unwrap().body, "buy sourdough bread");
        assert!(append(n.id, "and butter"));
        assert_eq!(get(n.id).unwrap().body, "buy sourdough bread and butter");
        assert!(!update(99, "x"));
        assert!(!append(99, "x"));
    }

    #[test]
    fn remove_note() {
        let _g = fresh();
        let n = add("temporary");
        assert!(remove(n.id));
        assert!(!remove(n.id));
        assert!(list(Filter::All).is_empty());
    }

    fn parse_id(s: &str) -> u64 {
        s.split('#').nth(1).and_then(|rest| rest.split_whitespace().next()).and_then(|id| id.parse().ok()).expect("no #id in stdout")
    }

    #[test]
    fn handle_commands() {
        let _g = fresh();
        // Create via handle — IDs are sequential, not necessarily 0.
        let r = handle("note buy milk").unwrap().unwrap();
        assert!(r.stdout.starts_with("Note #") && r.stdout.contains("saved: buy milk"), "{}", r.stdout);
        let id_a = parse_id(&r.stdout);
        // task alias.
        let r = handle("task finish report").unwrap().unwrap();
        assert!(r.stdout.starts_with("Task #") && r.stdout.contains("saved: finish report"), "{}", r.stdout);
        let id_b = parse_id(&r.stdout);
        // List open.
        let r = handle("notes").unwrap().unwrap();
        assert!(r.stdout.contains(&format!("#{id_a}")) && r.stdout.contains(&format!("#{id_b}")), "{}", r.stdout);
        // Show one.
        let r = handle(&format!("note {id_a}")).unwrap().unwrap();
        assert!(r.stdout.contains("buy milk"), "{}", r.stdout);
        // Edit.
        let r = handle(&format!("note {id_a} edit pick up the kids")).unwrap().unwrap();
        assert!(r.stdout.contains("updated"), "{}", r.stdout);
        assert_eq!(get(id_a).unwrap().body, "pick up the kids");
        // Append.
        handle(&format!("note {id_a} add and also bread")).unwrap().unwrap();
        assert!(get(id_a).unwrap().body.contains("also bread"));
        // Mark done.
        handle(&format!("note {id_a} done")).unwrap().unwrap();
        assert!(get(id_a).unwrap().done);
        // Delete.
        let r = handle(&format!("note {id_b} delete")).unwrap().unwrap();
        assert!(r.stdout.contains("deleted"), "{}", r.stdout);
        assert!(get(id_b).is_none());
        // Not a note command.
        assert!(handle("10 km mi").is_none());
        assert!(handle("").is_none());
    }

    #[test]
    fn ids_never_reused() {
        let _g = fresh();
        let a = add("a");
        let b = add("b");
        remove(a.id);
        let c = add("c");
        // c gets a new id, not a's recycled one.
        assert!(c.id > b.id);
    }

    #[test]
    fn escape_round_trip() {
        let _g = fresh();
        let body = "line one\nline two\ttabbed\\backslash";
        let n = add(body);
        // Reload from the in-memory cache.
        assert_eq!(get(n.id).unwrap().body, body);
    }
}
