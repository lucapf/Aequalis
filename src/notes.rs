//! Notes: multi-line text entries the user creates, edits, marks done and deletes.
//! Tasks: single-line action items with status (open/in-progress/done/cancelled) and timestamps.
//!
//! Each is stored in its own file in the config folder:
//!   Notes: `notes.txt`  — 4-field TSV, same format as before (backward compatible)
//!   Tasks: `tasks.txt`  — 6-field TSV with created/updated/closed timestamps
//!
//! The `note`/`notes` and `task`/`tasks` keywords are now routed to separate stores.

use crate::{
    files::{dir, write_atomic},
};
use std::path::PathBuf;
use std::sync::Mutex;

// ──────────────────────────────────────────────────────────────────── Notes ──

static NOTE_CACHE: Mutex<Option<NoteStore>> = Mutex::new(None);

#[derive(Debug, Clone)]
pub struct Note {
    pub id: u64,
    pub body: String,
    pub done: bool,
    pub updated_at: i64,
}

struct NoteStore {
    items: Vec<Note>,
    next_id: u64,
}

pub fn path() -> Option<PathBuf> {
    dir().map(|d| d.join("notes.txt"))
}

/// The body flattened for a list: newlines become spaces, truncated at 80 chars with `....`.
pub fn summary(body: &str) -> String {
    const WIDTH: usize = 80;
    let flat: String = body.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    let flat = flat.trim_start();
    if flat.chars().count() <= WIDTH {
        return flat.to_string();
    }
    let truncated: String = flat.chars().take(WIDTH - 4).collect();
    format!("{truncated}....")
}

/// The first line of `body`, truncated at 60 characters. Kept for callers that need a `&str`.
pub fn title(body: &str) -> &str {
    let line = body.lines().next().unwrap_or(body);
    if line.len() > 60 { &line[..60] } else { line }
}

fn load_notes_from_disk() -> Vec<Note> {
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

fn flush_notes(notes: &[Note]) {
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

fn with_notes<T>(f: impl FnOnce(&mut NoteStore) -> T) -> T {
    let mut guard = NOTE_CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.is_none() {
        let items = load_notes_from_disk();
        let next_id = items.iter().map(|n| n.id).max().map_or(0, |m| m + 1);
        *guard = Some(NoteStore { items, next_id });
    }
    f(guard.as_mut().unwrap())
}

pub fn add(body: &str) -> Note {
    with_notes(|s| {
        let id = s.next_id;
        s.next_id += 1;
        let note = Note { id, body: body.to_string(), done: false, updated_at: now() };
        s.items.push(note.clone());
        flush_notes(&s.items);
        note
    })
}

pub fn update(id: u64, body: &str) -> bool {
    with_notes(|s| {
        if let Some(n) = s.items.iter_mut().find(|n| n.id == id) {
            n.body = body.to_string();
            n.updated_at = now();
            flush_notes(&s.items);
            true
        } else {
            false
        }
    })
}

pub fn append(id: u64, text: &str) -> bool {
    with_notes(|s| {
        if let Some(n) = s.items.iter_mut().find(|n| n.id == id) {
            n.body.push(' ');
            n.body.push_str(text);
            n.updated_at = now();
            flush_notes(&s.items);
            true
        } else {
            false
        }
    })
}

pub fn mark_done(id: u64) -> bool {
    with_notes(|s| {
        if let Some(n) = s.items.iter_mut().find(|n| n.id == id) {
            if !n.done {
                n.done = true;
                n.updated_at = now();
                flush_notes(&s.items);
            }
            true
        } else {
            false
        }
    })
}

pub fn remove(id: u64) -> bool {
    with_notes(|s| {
        let before = s.items.len();
        s.items.retain(|n| n.id != id);
        if s.items.len() != before {
            flush_notes(&s.items);
            true
        } else {
            false
        }
    })
}

pub fn remove_many(ids: &[u64]) -> usize {
    with_notes(|s| {
        let before = s.items.len();
        s.items.retain(|n| !ids.contains(&n.id));
        let removed = before - s.items.len();
        if removed > 0 {
            flush_notes(&s.items);
        }
        removed
    })
}

pub fn get(id: u64) -> Option<Note> {
    with_notes(|s| s.items.iter().find(|n| n.id == id).cloned())
}

#[derive(Clone, Copy)]
pub enum Filter {
    Open,
    Done,
    All,
}

pub fn list(filter: Filter) -> Vec<Note> {
    with_notes(|s| {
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

// ──────────────────────────────────────────────────────────────────── Tasks ──

static TASK_CACHE: Mutex<Option<TaskStore>> = Mutex::new(None);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Status {
    Open,
    InProgress,
    Done,
    Cancelled,
}

impl Status {
    fn as_char(self) -> char {
        match self {
            Status::Open => 'o',
            Status::InProgress => 's',
            Status::Done => 'd',
            Status::Cancelled => 'c',
        }
    }

    fn from_char(c: char) -> Option<Self> {
        match c {
            'o' => Some(Status::Open),
            's' => Some(Status::InProgress),
            'd' => Some(Status::Done),
            'c' => Some(Status::Cancelled),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Status::Open => "open",
            Status::InProgress => "in progress",
            Status::Done => "done",
            Status::Cancelled => "cancelled",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Status::Open => "○",
            Status::InProgress => "●",
            Status::Done => "✓",
            Status::Cancelled => "✗",
        }
    }

    fn is_active(self) -> bool {
        matches!(self, Status::Open | Status::InProgress)
    }

    fn is_closed(self) -> bool {
        matches!(self, Status::Done | Status::Cancelled)
    }
}

#[derive(Debug, Clone)]
pub struct Task {
    pub id: u64,
    pub body: String,
    pub status: Status,
    pub created_at: i64,
    pub updated_at: i64,
    pub closed_at: Option<i64>,
}

struct TaskStore {
    items: Vec<Task>,
    next_id: u64,
}

pub fn task_path() -> Option<PathBuf> {
    dir().map(|d| d.join("tasks.txt"))
}

fn load_tasks_from_disk() -> Vec<Task> {
    let path = match task_path() {
        Some(p) => p,
        None => return Vec::new(),
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => return Vec::new(),
    };
    text.lines()
        .filter_map(|line| {
            // Format: {id}\t{status_char}\t{created_at}\t{updated_at}\t{closed_at|-}\t{body}
            let mut parts = line.splitn(6, '\t');
            let id: u64 = parts.next()?.parse().ok()?;
            let status = Status::from_char(parts.next()?.chars().next()?)?;
            let created_at: i64 = parts.next()?.parse().ok()?;
            let updated_at: i64 = parts.next()?.parse().ok()?;
            let closed_str = parts.next()?;
            let closed_at: Option<i64> = if closed_str == "-" { None } else { closed_str.parse().ok() };
            let body = unescape(parts.next()?);
            Some(Task { id, body, status, created_at, updated_at, closed_at })
        })
        .collect()
}

fn flush_tasks(tasks: &[Task]) {
    let Some(path) = task_path() else { return };
    let mut out = String::new();
    for t in tasks {
        let closed = t.closed_at.map_or("-".to_string(), |ts| ts.to_string());
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\n",
            t.id,
            t.status.as_char(),
            t.created_at,
            t.updated_at,
            closed,
            escape(&t.body)
        ));
    }
    let _ = write_atomic(&path, out.as_bytes());
}

fn with_tasks<T>(f: impl FnOnce(&mut TaskStore) -> T) -> T {
    let mut guard = TASK_CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.is_none() {
        let items = load_tasks_from_disk();
        let next_id = items.iter().map(|t| t.id).max().map_or(0, |m| m + 1);
        *guard = Some(TaskStore { items, next_id });
    }
    f(guard.as_mut().unwrap())
}

pub fn add_task(body: &str) -> Task {
    with_tasks(|s| {
        let id = s.next_id;
        s.next_id += 1;
        let ts = now();
        let task = Task { id, body: body.to_string(), status: Status::Open, created_at: ts, updated_at: ts, closed_at: None };
        s.items.push(task.clone());
        flush_tasks(&s.items);
        task
    })
}

pub fn update_task(id: u64, body: &str) -> bool {
    with_tasks(|s| {
        if let Some(t) = s.items.iter_mut().find(|t| t.id == id) {
            t.body = body.to_string();
            t.updated_at = now();
            flush_tasks(&s.items);
            true
        } else {
            false
        }
    })
}

pub fn set_task_status(id: u64, status: Status) -> bool {
    with_tasks(|s| {
        if let Some(t) = s.items.iter_mut().find(|t| t.id == id) {
            let was_closed = t.status.is_closed();
            t.status = status;
            t.updated_at = now();
            if status.is_closed() && !was_closed {
                t.closed_at = Some(now());
            } else if !status.is_closed() {
                t.closed_at = None;
            }
            flush_tasks(&s.items);
            true
        } else {
            false
        }
    })
}

pub fn remove_task(id: u64) -> bool {
    with_tasks(|s| {
        let before = s.items.len();
        s.items.retain(|t| t.id != id);
        if s.items.len() != before {
            flush_tasks(&s.items);
            true
        } else {
            false
        }
    })
}

pub fn remove_many_tasks(ids: &[u64]) -> usize {
    with_tasks(|s| {
        let before = s.items.len();
        s.items.retain(|t| !ids.contains(&t.id));
        let removed = before - s.items.len();
        if removed > 0 {
            flush_tasks(&s.items);
        }
        removed
    })
}

pub fn get_task(id: u64) -> Option<Task> {
    with_tasks(|s| s.items.iter().find(|t| t.id == id).cloned())
}

#[derive(Clone, Copy)]
pub enum TaskFilter {
    /// Open + InProgress.
    Active,
    Done,
    Cancelled,
    All,
}

pub fn list_tasks(filter: TaskFilter) -> Vec<Task> {
    with_tasks(|s| {
        s.items
            .iter()
            .filter(|t| match filter {
                TaskFilter::Active => t.status.is_active(),
                TaskFilter::Done => t.status == Status::Done,
                TaskFilter::Cancelled => t.status == Status::Cancelled,
                TaskFilter::All => true,
            })
            .cloned()
            .collect()
    })
}

// ─────────────────────────────────────────────── shared helpers ──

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
                Some(c) => { out.push('\\'); out.push(c); }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn now() -> i64 {
    crate::time::unix_now()
}

/// The editor binary that will be used (settings → `$EDITOR` → `vi`), and whether it exists in PATH.
pub fn editor_status() -> (String, bool) {
    let editor = crate::settings::current().editor();
    let available = if editor.contains('/') {
        std::path::Path::new(&editor).exists()
    } else {
        std::env::var("PATH").ok()
            .is_some_and(|path| path.split(':').any(|dir| std::path::PathBuf::from(dir).join(&editor).exists()))
    };
    (editor, available)
}

/// Unescape `\n` and `\\` in a CLI body argument (widget protocol).
fn cli_body(s: &str) -> String {
    s.replace("\\\\", "\x00BS\x00").replace("\\n", "\n").replace("\x00BS\x00", "\\")
}

/// Parse `s` as a single id (`5`), comma-separated list (`1,3,5`) or a range (`1-5`).
fn parse_ids(s: &str) -> Option<Vec<u64>> {
    if s.contains(',') {
        let ids: Option<Vec<u64>> = s.split(',').map(|p| p.trim().parse::<u64>().ok()).collect();
        ids.filter(|v| !v.is_empty())
    } else if let Some((a, b)) = s.split_once('-') {
        let lo: u64 = a.trim().parse().ok()?;
        let hi: u64 = b.trim().parse().ok()?;
        if lo > hi { return None; }
        Some((lo..=hi).collect())
    } else if let Ok(n) = s.trim().parse::<u64>() {
        Some(vec![n])
    } else {
        None
    }
}

/// Format a unix timestamp as `YYYY-MM-DD`.
fn fmt_date(ts: i64) -> String {
    // Howard Hinnant's civil_from_days algorithm
    let z = ts.div_euclid(86_400) + 719_468i64;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

// ─────────────────────────────────────────────────────── dispatch ──

/// Handle a `note`/`notes`/`task`/`tasks` request.
/// Returns `Some` when the request is a note/task command, `None` otherwise.
/// `submitted`: Enter was pressed; mutations execute only then, otherwise a preview is returned.
pub fn handle(request: &str, submitted: bool) -> Option<Result<crate::Output, crate::CliError>> {
    let words: Vec<&str> = request.split_whitespace().collect();
    let first = *words.first()?;
    let is_note = first.eq_ignore_ascii_case("note");
    let is_notes = first.eq_ignore_ascii_case("notes");
    let is_task = first.eq_ignore_ascii_case("task");
    let is_tasks = first.eq_ignore_ascii_case("tasks");
    if !is_note && !is_notes && !is_task && !is_tasks {
        return None;
    }

    // Alias normalization: plural forms (`notes`, `tasks`) re-route to singular for all
    // subcommands except the list-only ones (bare, `list`, `all`, `done`).
    if is_notes || is_tasks {
        let second = words.get(1).copied();
        let is_list_word = second.is_none_or(|w| {
            w.eq_ignore_ascii_case("list")
                || w.eq_ignore_ascii_case("all")
                || w.eq_ignore_ascii_case("done")
        });
        if !is_list_word {
            let singular = if is_tasks { "task" } else { "note" };
            let re_routed = std::iter::once(singular)
                .chain(words[1..].iter().copied())
                .collect::<Vec<_>>()
                .join(" ");
            return handle(&re_routed, submitted);
        }
    }

    if is_task || is_tasks {
        handle_task_command(&words, submitted)
    } else {
        handle_note_command(&words, submitted)
    }
}

fn handle_note_command(words: &[&str], submitted: bool) -> Option<Result<crate::Output, crate::CliError>> {
    let first = words[0];
    let is_notes = first.eq_ignore_ascii_case("notes");

    // `notes` / `notes list` / `notes all` / `notes done`
    if is_notes || words.len() == 1 {
        let filter = if is_notes {
            match words.get(1).copied() {
                None | Some("list") => Filter::Open,
                Some(w) if w.eq_ignore_ascii_case("all") => Filter::All,
                Some(w) if w.eq_ignore_ascii_case("done") => Filter::Done,
                Some(w) => return Some(Err(crate::CliError::Usage(format!(
                    "use: notes, notes list, notes all, notes done (got `{w}`)"
                )))),
            }
        } else {
            Filter::Open
        };
        let items = list(filter);
        if items.is_empty() {
            let msg = match filter {
                Filter::Open => "no open notes — type `note <text>` to add one".to_string(),
                Filter::Done => "no done notes yet".to_string(),
                Filter::All => "no notes yet".to_string(),
            };
            return Some(Ok(crate::Output { stdout: msg, formatted: true, ..crate::Output::default() }));
        }
        let lines: Vec<String> = items
            .iter()
            .map(|n| format!("{} #{}: {}", if n.done { "✓" } else { "○" }, n.id, summary(&n.body)))
            .collect();
        return Some(Ok(crate::Output { stdout: lines.join("\n"), formatted: true, ..crate::Output::default() }));
    }

    // `note` with a second word
    let second = words[1];

    // `note edit <id> [<new text>]`
    if second.eq_ignore_ascii_case("edit") {
        let id_str = words.get(2).copied().unwrap_or("");
        let id: u64 = match id_str.parse() {
            Ok(n) => n,
            Err(_) => return Some(Err(crate::CliError::Usage("use: note edit <id> [<new text>]".to_string()))),
        };
        let not_found = || crate::CliError::Usage(format!("Note #{id} not found"));
        let new_body = words.get(3..).map(|s| cli_body(&s.join(" "))).unwrap_or_default();
        if new_body.is_empty() {
            // No new text: show hint (not submitted) or trigger editor (submitted).
            return Some(match get(id) {
                None => Err(not_found()),
                Some(n) if submitted => Err(crate::CliError::Edit { id, body: n.body }),
                Some(n) => Err(crate::CliError::Incomplete(
                    format!("Note #{}: {} — Enter to open editor", id, summary(&n.body)), vec![]
                )),
            });
        }
        // New text provided: preview or save.
        if !submitted {
            return Some(match get(id) {
                Some(n) => Err(crate::CliError::Incomplete(
                    format!("Note #{}: {} → {} · Enter to update", id, summary(&n.body), summary(&new_body)), vec![]
                )),
                None => Err(not_found()),
            });
        }
        return Some(match update(id, &new_body) {
            true => Ok(crate::Output {
                stdout: format!("Note #{} updated: {}", id, summary(&new_body)),
                formatted: true,
                ..crate::Output::default()
            }),
            false => Err(not_found()),
        });
    }

    // `note delete <range/csv>`
    if second.eq_ignore_ascii_case("delete") || second.eq_ignore_ascii_case("del") {
        let spec = words.get(2).copied().unwrap_or("");
        let ids = match parse_ids(spec) {
            Some(v) => v,
            None => return Some(Err(crate::CliError::Usage(
                "use: note delete 1-5  or  note delete 1,2,3,4,5".to_string()
            ))),
        };
        if !submitted {
            let found: Vec<String> = ids.iter().filter_map(|&id| get(id))
                .map(|n| format!("#{}: {}", n.id, summary(&n.body)))
                .collect();
            let preview = if found.is_empty() {
                format!("no notes found for {spec}")
            } else {
                format!("Note · Enter to delete: {}", found.join(", "))
            };
            return Some(Err(crate::CliError::Incomplete(preview, vec![])));
        }
        let count = remove_many(&ids);
        return Some(Ok(crate::Output {
            stdout: format!("{count} note(s) deleted"),
            formatted: true,
            ..crate::Output::default()
        }));
    }

    // `note <id> [<op>]`
    if let Ok(id) = second.parse::<u64>() {
        return Some(handle_note_id(id, words, submitted));
    }

    // `note <text>` → save then open editor (notes are for extensive text)
    let body = cli_body(&words[1..].join(" "));
    if !submitted {
        return Some(Err(crate::CliError::Incomplete(
            format!("Note: {} · Enter to save & open editor", summary(&body)), vec![]
        )));
    }
    let note = add(&body);
    Some(Err(crate::CliError::Edit { id: note.id, body: note.body }))
}

fn handle_note_id(id: u64, words: &[&str], submitted: bool) -> Result<crate::Output, crate::CliError> {
    let not_found = || crate::CliError::Usage(format!("Note #{id} not found"));
    match words.get(2).copied() {
        // `note <id>` alone: hint on preview, open editor on Enter
        None => match get(id) {
            None => Err(not_found()),
            Some(n) if submitted => Err(crate::CliError::Edit { id, body: n.body }),
            Some(n) => {
                let status = if n.done { "done" } else { "open" };
                Err(crate::CliError::Incomplete(
                    format!("Note #{} ({}): {} · Enter to edit", id, status, summary(&n.body)), vec![]
                ))
            }
        },
        Some(op) if op.eq_ignore_ascii_case("done") => {
            if !submitted {
                return match get(id) {
                    Some(n) => Err(crate::CliError::Incomplete(
                        format!("Note #{}: {} · Enter to mark done", id, summary(&n.body)), vec![]
                    )),
                    None => Err(not_found()),
                };
            }
            if mark_done(id) {
                Ok(crate::Output { stdout: format!("Note #{id} marked done"), formatted: true, ..crate::Output::default() })
            } else {
                Err(not_found())
            }
        }
        Some(op) if op.eq_ignore_ascii_case("delete") || op.eq_ignore_ascii_case("del") => {
            if !submitted {
                return match get(id) {
                    Some(n) => Err(crate::CliError::Incomplete(
                        format!("Note #{}: {} · Enter to delete", id, summary(&n.body)), vec![]
                    )),
                    None => Err(not_found()),
                };
            }
            if remove(id) {
                Ok(crate::Output { stdout: format!("Note #{id} deleted"), formatted: true, ..crate::Output::default() })
            } else {
                Err(not_found())
            }
        }
        Some(op) => Err(crate::CliError::Usage(format!(
            "unknown operation `{op}` for note #{id} — use: done, delete, del"
        ))),
    }
}

fn handle_task_command(words: &[&str], submitted: bool) -> Option<Result<crate::Output, crate::CliError>> {
    let first = words[0];
    let is_tasks = first.eq_ignore_ascii_case("tasks");

    // `tasks` / `tasks list` / `tasks all` / `tasks done`
    if is_tasks || words.len() == 1 {
        let filter = if is_tasks {
            match words.get(1).copied() {
                None | Some("list") => TaskFilter::Active,
                Some(w) if w.eq_ignore_ascii_case("all") => TaskFilter::All,
                Some(w) if w.eq_ignore_ascii_case("done") => TaskFilter::Done,
                Some(w) if w.eq_ignore_ascii_case("cancelled") || w.eq_ignore_ascii_case("cancel") => TaskFilter::Cancelled,
                Some(w) => return Some(Err(crate::CliError::Usage(format!(
                    "use: tasks, tasks all, tasks done, tasks cancelled (got `{w}`)"
                )))),
            }
        } else {
            TaskFilter::Active
        };
        let items = list_tasks(filter);
        if items.is_empty() {
            let msg = match filter {
                TaskFilter::Active => "no active tasks — type `task <text>` to add one".to_string(),
                TaskFilter::Done => "no done tasks yet".to_string(),
                TaskFilter::Cancelled => "no cancelled tasks yet".to_string(),
                TaskFilter::All => "no tasks yet".to_string(),
            };
            return Some(Ok(crate::Output { stdout: msg, formatted: true, ..crate::Output::default() }));
        }
        let lines: Vec<String> = items
            .iter()
            .map(|t| format!("{} #{} [{}]: {}", t.status.icon(), t.id, fmt_date(t.created_at), summary(&t.body)))
            .collect();
        return Some(Ok(crate::Output { stdout: lines.join("\n"), formatted: true, ..crate::Output::default() }));
    }

    let second = words[1];

    // `task delete <range/csv>`
    if second.eq_ignore_ascii_case("delete") || second.eq_ignore_ascii_case("del") {
        let spec = words.get(2).copied().unwrap_or("");
        let ids = match parse_ids(spec) {
            Some(v) => v,
            None => return Some(Err(crate::CliError::Usage(
                "use: task delete 1-5  or  task delete 1,2,3,4,5".to_string()
            ))),
        };
        if !submitted {
            let found: Vec<String> = ids.iter().filter_map(|&id| get_task(id))
                .map(|t| format!("#{}: {}", t.id, summary(&t.body)))
                .collect();
            let preview = if found.is_empty() {
                format!("no tasks found for {spec}")
            } else {
                format!("Task · Enter to delete: {}", found.join(", "))
            };
            return Some(Err(crate::CliError::Incomplete(preview, vec![])));
        }
        let count = remove_many_tasks(&ids);
        return Some(Ok(crate::Output {
            stdout: format!("{count} task(s) deleted"),
            formatted: true,
            ..crate::Output::default()
        }));
    }

    // `task <id> [<op>]`
    if let Ok(id) = second.parse::<u64>() {
        return Some(handle_task_id(id, words, submitted));
    }

    // `task <text>` → new task
    let body = words[1..].join(" ");
    if !submitted {
        return Some(Err(crate::CliError::Incomplete(
            format!("Task: {} · Enter to save", summary(&body)), vec![]
        )));
    }
    let task = add_task(&body);
    Some(Ok(crate::Output {
        stdout: format!("Task #{} saved: {}", task.id, summary(&task.body)),
        formatted: true,
        ..crate::Output::default()
    }))
}

fn handle_task_id(id: u64, words: &[&str], submitted: bool) -> Result<crate::Output, crate::CliError> {
    let not_found = || crate::CliError::Usage(format!("Task #{id} not found"));
    match words.get(2).copied() {
        None => match get_task(id) {
            Some(t) => {
                let mut lines = vec![format!("Task #{} ({}): {}", t.id, t.status.label(), t.body)];
                lines.push(format!("  Created: {} · Updated: {}", fmt_date(t.created_at), fmt_date(t.updated_at)));
                if let Some(closed) = t.closed_at {
                    lines.push(format!("  Closed: {}", fmt_date(closed)));
                }
                Ok(crate::Output { stdout: lines.join("\n"), formatted: true, ..crate::Output::default() })
            }
            None => Err(not_found()),
        },
        Some(op) if op.eq_ignore_ascii_case("start") => {
            if !submitted {
                return match get_task(id) {
                    Some(t) => Err(crate::CliError::Incomplete(
                        format!("Task #{}: {} · Enter to mark in progress", id, summary(&t.body)), vec![]
                    )),
                    None => Err(not_found()),
                };
            }
            if set_task_status(id, Status::InProgress) {
                Ok(crate::Output { stdout: format!("Task #{id} in progress"), formatted: true, ..crate::Output::default() })
            } else {
                Err(not_found())
            }
        }
        Some(op) if op.eq_ignore_ascii_case("done") => {
            if !submitted {
                return match get_task(id) {
                    Some(t) => Err(crate::CliError::Incomplete(
                        format!("Task #{}: {} · Enter to mark done", id, summary(&t.body)), vec![]
                    )),
                    None => Err(not_found()),
                };
            }
            if set_task_status(id, Status::Done) {
                Ok(crate::Output { stdout: format!("Task #{id} done"), formatted: true, ..crate::Output::default() })
            } else {
                Err(not_found())
            }
        }
        Some(op) if op.eq_ignore_ascii_case("cancel") || op.eq_ignore_ascii_case("cancelled") => {
            if !submitted {
                return match get_task(id) {
                    Some(t) => Err(crate::CliError::Incomplete(
                        format!("Task #{}: {} · Enter to cancel", id, summary(&t.body)), vec![]
                    )),
                    None => Err(not_found()),
                };
            }
            if set_task_status(id, Status::Cancelled) {
                Ok(crate::Output { stdout: format!("Task #{id} cancelled"), formatted: true, ..crate::Output::default() })
            } else {
                Err(not_found())
            }
        }
        Some(op) if op.eq_ignore_ascii_case("delete") || op.eq_ignore_ascii_case("del") => {
            if !submitted {
                return match get_task(id) {
                    Some(t) => Err(crate::CliError::Incomplete(
                        format!("Task #{}: {} · Enter to delete", id, summary(&t.body)), vec![]
                    )),
                    None => Err(not_found()),
                };
            }
            if remove_task(id) {
                Ok(crate::Output { stdout: format!("Task #{id} deleted"), formatted: true, ..crate::Output::default() })
            } else {
                Err(not_found())
            }
        }
        Some(op) => Err(crate::CliError::Usage(format!(
            "unknown operation `{op}` for task #{id} — use: start, done, cancel, delete"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::MutexGuard;

    static SERIAL: Mutex<()> = Mutex::new(());

    fn fresh() -> MutexGuard<'static, ()> {
        let guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut nc = NOTE_CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *nc = Some(NoteStore { items: Vec::new(), next_id: 0 });
        drop(nc);
        let mut tc = TASK_CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *tc = Some(TaskStore { items: Vec::new(), next_id: 0 });
        drop(tc);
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
        // Preview (not submitted): no mutation, hint shown.
        let hint = handle("note buy milk", false).unwrap().unwrap_err();
        assert!(hint.to_string().contains("Enter to save") && hint.to_string().contains("buy milk"), "{hint}");
        assert!(list(Filter::All).is_empty(), "preview must not save");
        // Create via handle (submitted): saves the note, then returns Edit to open the editor.
        let edit = handle("note buy milk", true).unwrap().unwrap_err();
        let id_a = match &edit {
            crate::CliError::Edit { id, body } => { assert_eq!(body, "buy milk"); *id }
            _ => panic!("expected CliError::Edit on note creation, got {edit}"),
        };
        assert_eq!(get(id_a).unwrap().body, "buy milk", "note must be saved before Edit");
        // List open.
        let r = handle("notes", true).unwrap().unwrap();
        assert!(r.stdout.contains(&format!("#{id_a}")), "{}", r.stdout);
        // `note <id>` not submitted → hint with summary + "Enter to edit"
        let hint = handle(&format!("note {id_a}"), false).unwrap().unwrap_err();
        assert!(hint.to_string().contains("Enter to edit") && hint.to_string().contains("buy milk"), "{hint}");
        // `note <id>` submitted → opens editor (CliError::Edit, no mutation)
        let edit = handle(&format!("note {id_a}"), true).unwrap().unwrap_err();
        assert!(matches!(edit, crate::CliError::Edit { .. }), "note <id> submitted must return Edit");
        assert_eq!(get(id_a).unwrap().body, "buy milk", "view must not mutate");
        // Edit: `note edit <id>` alone → hint (not submitted).
        let hint = handle(&format!("note edit {id_a}"), false).unwrap().unwrap_err();
        assert!(hint.to_string().contains("Enter to open editor") && hint.to_string().contains("buy milk"), "{hint}");
        // Edit: submitted alone → CliError::Edit (triggers external editor).
        let edit = handle(&format!("note edit {id_a}"), true).unwrap().unwrap_err();
        assert!(matches!(edit, crate::CliError::Edit { .. }), "submitted edit alone must return Edit");
        assert_eq!(get(id_a).unwrap().body, "buy milk", "edit must not mutate");
        // Edit preview (new text typed).
        let hint = handle(&format!("note edit {id_a} pick up the kids"), false).unwrap().unwrap_err();
        assert!(hint.to_string().contains("Enter to update"), "{hint}");
        assert_eq!(get(id_a).unwrap().body, "buy milk", "preview must not update");
        // Edit: execute.
        let r = handle(&format!("note edit {id_a} pick up the kids"), true).unwrap().unwrap();
        assert!(r.stdout.contains("updated"), "{}", r.stdout);
        assert_eq!(get(id_a).unwrap().body, "pick up the kids");
        // Mark done.
        handle(&format!("note {id_a} done"), true).unwrap().unwrap();
        assert!(get(id_a).unwrap().done);
        // Delete single.
        let r = handle(&format!("note {id_a} delete"), true).unwrap().unwrap();
        assert!(r.stdout.contains("deleted"), "{}", r.stdout);
        assert!(get(id_a).is_none());
        // Not a note command.
        assert!(handle("10 km mi", true).is_none());
        assert!(handle("", true).is_none());
    }

    #[test]
    fn range_delete() {
        let _g = fresh();
        let a = add("alpha");
        let b = add("beta");
        let c = add("gamma");
        let d = add("delta");
        // Preview: no deletion, hint shown.
        let hint = handle(&format!("note delete {}-{}", a.id, b.id), false).unwrap().unwrap_err();
        assert!(hint.to_string().contains("Enter to delete"), "{hint}");
        assert_eq!(list(Filter::All).len(), 4, "preview must not delete");
        // Range delete.
        let r = handle(&format!("note delete {}-{}", a.id, b.id), true).unwrap().unwrap();
        assert!(r.stdout.contains("2"), "{}", r.stdout);
        assert!(get(a.id).is_none() && get(b.id).is_none());
        assert!(get(c.id).is_some() && get(d.id).is_some());
        // Comma list delete.
        let r = handle(&format!("note delete {},{}", c.id, d.id), true).unwrap().unwrap();
        assert!(r.stdout.contains("2"), "{}", r.stdout);
        assert!(list(Filter::All).is_empty());
    }

    #[test]
    fn ids_never_reused() {
        let _g = fresh();
        let a = add("a");
        let b = add("b");
        remove(a.id);
        let c = add("c");
        assert!(c.id > b.id);
    }

    #[test]
    fn escape_round_trip() {
        let _g = fresh();
        let body = "line one\nline two\ttabbed\\backslash";
        let n = add(body);
        assert_eq!(get(n.id).unwrap().body, body);
    }

    #[test]
    fn summary_truncation() {
        let _g = fresh();
        assert_eq!(summary("buy milk"), "buy milk");
        assert_eq!(summary("line one\nline two"), "line one line two");
        // Exactly 80 chars: no truncation.
        let s80 = "x".repeat(80);
        assert_eq!(summary(&s80), s80);
        // 81 chars: truncated to 76 + "....".
        let s81 = "x".repeat(81);
        let result = summary(&s81);
        assert_eq!(result.len(), 80);
        assert!(result.ends_with("...."), "{result}");
    }

    #[test]
    fn cli_body_unescape() {
        assert_eq!(cli_body("hello\\nworld"), "hello\nworld");
        assert_eq!(cli_body("a\\\\b"), "a\\b");
        assert_eq!(cli_body("no escapes"), "no escapes");
    }

    #[test]
    fn aliases_plural_route_to_subcommands() {
        let _g = fresh();
        // `notes add` → same as `note add` — returns Edit after saving
        let edit = handle("notes buy milk", true).unwrap().unwrap_err();
        let id = match edit { crate::CliError::Edit { id, .. } => id, _ => panic!("expected Edit") };
        assert!(get(id).is_some(), "note must be saved before Edit");
        // `notes edit <id> <text>` → same as `note edit`
        let r = handle(&format!("notes edit {id} new text"), true).unwrap().unwrap();
        assert!(r.stdout.contains("updated"), "{}", r.stdout);
        // `notes delete <id>` → same as `note delete`
        let r = handle(&format!("notes delete {id}"), true).unwrap().unwrap();
        assert!(r.stdout.contains("deleted"), "{}", r.stdout);
    }

    #[test]
    fn task_commands() {
        let _g = fresh();
        // Create task.
        let r = handle("task write tests", true).unwrap().unwrap();
        assert!(r.stdout.contains("saved: write tests"), "{}", r.stdout);
        let id = parse_id(&r.stdout);
        // Show task.
        let r = handle(&format!("task {id}"), true).unwrap().unwrap();
        assert!(r.stdout.contains("open") && r.stdout.contains("write tests"), "{}", r.stdout);
        // Start task.
        handle(&format!("task {id} start"), true).unwrap().unwrap();
        assert_eq!(get_task(id).unwrap().status, Status::InProgress);
        // Done task.
        handle(&format!("task {id} done"), true).unwrap().unwrap();
        let t = get_task(id).unwrap();
        assert_eq!(t.status, Status::Done);
        assert!(t.closed_at.is_some());
        // Delete task.
        let r = handle(&format!("task {id} delete"), true).unwrap().unwrap();
        assert!(r.stdout.contains("deleted"), "{}", r.stdout);
        assert!(get_task(id).is_none());
        // Cancel workflow.
        let r = handle("task finish slides", true).unwrap().unwrap();
        let id2 = parse_id(&r.stdout);
        handle(&format!("task {id2} cancel"), true).unwrap().unwrap();
        assert_eq!(get_task(id2).unwrap().status, Status::Cancelled);
    }

    #[test]
    fn task_timestamps() {
        let _g = fresh();
        let t = add_task("check email");
        assert!(t.created_at > 0);
        assert_eq!(t.updated_at, t.created_at);
        assert!(t.closed_at.is_none());
        set_task_status(t.id, Status::Done);
        let t2 = get_task(t.id).unwrap();
        assert!(t2.closed_at.is_some());
        assert_eq!(t2.status, Status::Done);
    }

    #[test]
    fn task_list_filtering() {
        let _g = fresh();
        let a = add_task("open task");
        let b = add_task("in progress task");
        let c = add_task("done task");
        set_task_status(b.id, Status::InProgress);
        set_task_status(c.id, Status::Done);
        let active = list_tasks(TaskFilter::Active);
        assert_eq!(active.len(), 2);
        assert!(active.iter().any(|t| t.id == a.id));
        assert!(active.iter().any(|t| t.id == b.id));
        let done = list_tasks(TaskFilter::Done);
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].id, c.id);
        assert_eq!(list_tasks(TaskFilter::All).len(), 3);
    }

    #[test]
    fn tasks_plural_alias() {
        let _g = fresh();
        // `tasks <text>` → creates task
        let r = handle("tasks buy groceries", true).unwrap().unwrap();
        assert!(r.stdout.contains("saved: buy groceries"), "{}", r.stdout);
        let id = parse_id(&r.stdout);
        // `tasks done` → list done tasks (list alias, not re-routed)
        let r = handle("tasks done", true).unwrap().unwrap();
        assert!(r.stdout.contains("no done tasks"), "{}", r.stdout);
        // `tasks <id> start` → re-routed to `task <id> start`
        handle(&format!("tasks {id} start"), true).unwrap().unwrap();
        assert_eq!(get_task(id).unwrap().status, Status::InProgress);
    }
}
