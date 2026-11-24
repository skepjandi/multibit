use serde::{Deserialize, Serialize};

/// Larger copies (a pasted log, a file's contents) are not worth keeping or rewriting to disk
/// on every change.
pub const MAX_ENTRY_BYTES: usize = 256 * 1024;
pub const MAX_ITEMS_LIMIT: usize = 5_000;
const DEFAULT_MAX_ITEMS: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    pub text: String,
    pub pinned: bool,
    /// Unix milliseconds of the most recent copy.
    pub copied_at: u64,
    pub copies: u32,
}

/// Newest first. `max_items` bounds the unpinned entries; pinned ones are never evicted.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    entries: Vec<Entry>,
    next_id: u64,
    max_items: usize,
    pub paused: bool,
}

impl Default for History {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            next_id: 1,
            max_items: DEFAULT_MAX_ITEMS,
            paused: false,
        }
    }
}

impl History {
    /// Record a copy. Returns the entry id, or `None` for blank or oversized text. Copying
    /// text that is already in the list moves it to the top instead of duplicating it.
    pub fn push(&mut self, text: &str, now: u64) -> Option<u64> {
        if text.trim().is_empty() || text.len() > MAX_ENTRY_BYTES {
            return None;
        }
        let id = match self.entries.iter().position(|e| e.text == text) {
            Some(pos) => {
                let mut entry = self.entries.remove(pos);
                entry.copied_at = now;
                entry.copies = entry.copies.saturating_add(1);
                let id = entry.id;
                self.entries.insert(0, entry);
                id
            }
            None => {
                let id = self.next_id;
                self.next_id += 1;
                self.entries.insert(
                    0,
                    Entry {
                        id,
                        text: text.to_string(),
                        pinned: false,
                        copied_at: now,
                        copies: 1,
                    },
                );
                id
            }
        };
        self.trim();
        Some(id)
    }

    /// Move an existing entry to the top (it was just put back on the clipboard).
    pub fn bump(&mut self, id: u64, now: u64) -> bool {
        let Some(pos) = self.entries.iter().position(|e| e.id == id) else {
            return false;
        };
        let mut entry = self.entries.remove(pos);
        entry.copied_at = now;
        entry.copies = entry.copies.saturating_add(1);
        self.entries.insert(0, entry);
        true
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn set_pinned(&mut self, id: u64, pinned: bool) -> bool {
        let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) else {
            return false;
        };
        entry.pinned = pinned;
        self.trim();
        true
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() != before
    }

    /// Returns how many entries were removed.
    pub fn clear(&mut self, keep_pinned: bool) -> usize {
        let before = self.entries.len();
        self.entries.retain(|e| keep_pinned && e.pinned);
        before - self.entries.len()
    }

    pub fn max_items(&self) -> usize {
        self.max_items
    }

    pub fn set_max_items(&mut self, max_items: usize) {
        self.max_items = max_items.clamp(1, MAX_ITEMS_LIMIT);
        self.trim();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn pinned_count(&self) -> usize {
        self.entries.iter().filter(|e| e.pinned).count()
    }

    /// Entries whose text contains every whitespace-separated term of `query`
    /// (case-insensitive). Pinned entries first, then newest first.
    pub fn search(&self, query: &str, limit: usize) -> Vec<&Entry> {
        let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let matches = |e: &&Entry| {
            terms.is_empty() || {
                let text = e.text.to_lowercase();
                terms.iter().all(|t| text.contains(t))
            }
        };
        let all = self.entries.iter().filter(matches);
        let pinned = all.clone().filter(|e| e.pinned);
        let rest = all.filter(|e| !e.pinned);
        pinned.chain(rest).take(limit).collect()
    }

    /// Drop the oldest unpinned entries beyond `max_items`.
    fn trim(&mut self) {
        let mut unpinned = 0;
        let max = self.max_items;
        self.entries.retain(|e| {
            if e.pinned {
                return true;
            }
            unpinned += 1;
            unpinned <= max
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(h: &History, q: &str) -> Vec<String> {
        h.search(q, 100).iter().map(|e| e.text.clone()).collect()
    }

    #[test]
    fn repeated_copy_moves_to_top_and_counts() {
        let mut h = History::default();
        let a = h.push("a", 1);
        h.push("b", 2);
        assert_eq!(h.push("a", 3), a);
        assert_eq!(texts(&h, ""), ["a", "b"]);
        assert_eq!(
            h.get(a.unwrap()).map(|e| (e.copies, e.copied_at)),
            Some((2, 3))
        );
    }

    #[test]
    fn blank_and_oversized_text_is_not_recorded() {
        let mut h = History::default();
        assert_eq!(h.push("  \n\t", 1), None);
        assert_eq!(h.push(&"x".repeat(MAX_ENTRY_BYTES + 1), 1), None);
        assert!(h.push(&"x".repeat(MAX_ENTRY_BYTES), 1).is_some());
        assert_eq!(h.len(), 1);
    }

    #[test]
    fn limit_evicts_oldest_unpinned_and_never_pinned() {
        let mut h = History::default();
        h.set_max_items(2);
        let old = h.push("old", 1).unwrap();
        assert!(h.set_pinned(old, true));
        h.push("b", 2);
        h.push("c", 3);
        h.push("d", 4);
        assert_eq!(texts(&h, ""), ["old", "d", "c"]);
        // Unpinning an entry over the limit evicts it.
        assert!(h.set_pinned(old, false));
        assert_eq!(texts(&h, ""), ["d", "c"]);
    }

    #[test]
    fn shrinking_the_limit_trims_immediately() {
        let mut h = History::default();
        for (i, t) in ["a", "b", "c", "d"].iter().enumerate() {
            h.push(t, i as u64);
        }
        h.set_max_items(2);
        assert_eq!(texts(&h, ""), ["d", "c"]);
        h.set_max_items(0);
        assert_eq!(h.max_items(), 1);
    }

    #[test]
    fn search_requires_every_term_case_insensitively_pinned_first() {
        let mut h = History::default();
        let pinned = h.push("Hello World", 1).unwrap();
        h.push("hello there", 2);
        h.push("world only", 3);
        h.set_pinned(pinned, true);
        assert_eq!(texts(&h, "WORLD hello"), ["Hello World"]);
        assert_eq!(texts(&h, "hello"), ["Hello World", "hello there"]);
        assert!(texts(&h, "absent").is_empty());
        assert_eq!(h.search("", 1).len(), 1);
    }

    #[test]
    fn clear_can_keep_pinned() {
        let mut h = History::default();
        let keep = h.push("keep", 1).unwrap();
        h.push("drop", 2);
        h.set_pinned(keep, true);
        assert_eq!(h.clear(true), 1);
        assert_eq!(texts(&h, ""), ["keep"]);
        assert_eq!(h.clear(false), 1);
        assert!(h.is_empty());
    }

    #[test]
    fn ids_are_never_reused() {
        let mut h = History::default();
        let a = h.push("a", 1).unwrap();
        assert!(h.remove(a));
        assert!(!h.remove(a));
        assert_ne!(h.push("b", 2), Some(a));
    }
}
