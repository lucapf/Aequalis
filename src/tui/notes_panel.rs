//! The Notes panel (F7, or Notes in the toolbar): open notes, filtered by what is typed.
//! Enter puts `note <id> ` in the bar for further editing; Del removes the note; Esc closes.

use aequalis::notes::Note;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct View {
    pub query: String,
    pub selected: usize,
}

/// The indexes (into `notes`) of the notes whose body contains `query`, case aside; open notes
/// first (sorted by id), then done ones.
pub fn matches(notes: &[Note], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    let mut open: Vec<usize> = (0..notes.len())
        .filter(|&i| !notes[i].done && (q.is_empty() || notes[i].body.to_lowercase().contains(&q)))
        .collect();
    let mut done: Vec<usize> = (0..notes.len())
        .filter(|&i| notes[i].done && (q.is_empty() || notes[i].body.to_lowercase().contains(&q)))
        .collect();
    open.append(&mut done);
    open
}

#[cfg(test)]
mod tests {
    use super::*;
    use aequalis::notes::Note;

    fn note(id: u64, body: &str, done: bool) -> Note {
        Note { id, body: body.to_string(), done, updated_at: 0 }
    }

    #[test]
    fn open_before_done_filtered_by_query() {
        let notes = vec![note(0, "buy milk", false), note(1, "finish report", true), note(2, "call dentist", false)];
        assert_eq!(matches(&notes, ""), [0, 2, 1]);
        assert_eq!(matches(&notes, "milk"), [0]);
        assert_eq!(matches(&notes, "FINISH"), [1]);
        assert!(matches(&notes, "zzz").is_empty());
    }
}
