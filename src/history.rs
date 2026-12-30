//! The undo history of a text document.
//!
//! Every edit is recorded as a [`Change`]: the bytes it replaced, where, and
//! what it put there. That is enough to take the edit back or to make it
//! again, and it costs memory in proportion to the edit, not the document.
//!
//! # Steps
//!
//! One undo takes back one *step*. A step is one edit, except that keys
//! pressed one after the other in the same place share a step:
//!
//! - Typing ([`Kind::Typing`]) shares a step until a new word starts: a
//!   step is a word and the white space typed after it (spaces, tabs, line
//!   breaks). Typing over a selection starts a step that the typing after
//!   it joins.
//! - Backspace presses ([`Kind::Backspace`]) share a step, and so do Delete
//!   presses ([`Kind::Delete`]), while each continues where the one before
//!   stopped.
//! - Everything else ([`Kind::Other`]: paste, cut, deleting a selection or
//!   a word, indenting) is a step of its own.
//!
//! A step is closed ([`History::seal`]) when the caret is moved, when the
//! document is saved (so undo can always stop exactly at the saved text),
//! and by undo and redo themselves.
//!
//! # Redo
//!
//! Steps that were undone can be redone until the next edit, which drops
//! them.
//!
//! # Limits
//!
//! The history keeps at most [`MAX_STEPS`] steps and [`MAX_BYTES`] bytes of
//! replaced and inserted text. Past either, the oldest steps are forgotten.
//! The newest step is always kept, even when it alone is larger than
//! [`MAX_BYTES`] (replacing a whole large document), so the last edit can
//! always be undone; the history is then at most twice the size of the
//! document.

use std::collections::VecDeque;

/// The most steps a history keeps.
pub const MAX_STEPS: usize = 1000;

/// The most bytes of replaced and inserted text a history keeps, apart from
/// its newest step.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;

/// An edit: at byte `offset`, `removed` was replaced by `inserted`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Where the edit starts, in bytes from the start of the text.
    pub offset: usize,
    /// The text the edit took out.
    pub removed: String,
    /// The text the edit put in.
    pub inserted: String,
}

impl Change {
    /// The edit that turns `old` into `new`: what lies between the longest
    /// common start and the longest common end of the two. `None` if they
    /// are the same.
    ///
    /// When the same edit could be placed in more than one way (typing an
    /// `a` next to an `a`), this is the last of them. Offsets are always
    /// between characters.
    #[must_use]
    pub fn between(old: &str, new: &str) -> Option<Self> {
        if old == new {
            return None;
        }
        let (old_bytes, new_bytes) = (old.as_bytes(), new.as_bytes());

        let mut start = old_bytes
            .iter()
            .zip(new_bytes)
            .take_while(|(a, b)| a == b)
            .count();
        // Two characters can start with the same bytes: back to the start
        // of the one that differs.
        while !old.is_char_boundary(start) {
            start -= 1;
        }

        let mut end = old_bytes[start..]
            .iter()
            .rev()
            .zip(new_bytes[start..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        // And two characters can end with the same bytes.
        while !old.is_char_boundary(old.len() - end) {
            end -= 1;
        }

        Some(Self {
            offset: start,
            removed: old[start..old.len() - end].to_owned(),
            inserted: new[start..new.len() - end].to_owned(),
        })
    }

    /// The bytes of text this change keeps.
    fn weight(&self) -> usize {
        self.removed.len() + self.inserted.len()
    }
}

/// What kind of edit a change came from, which decides whether it joins the
/// step before it (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A typed character or line break.
    Typing,
    /// Backspace with nothing selected.
    Backspace,
    /// Delete with nothing selected.
    Delete,
    /// Anything else. Never joins another step.
    Other,
}

/// One undo step: a change, and where the caret was before and after it.
///
/// `C` is the caret (with its selection), which the history only stores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step<C> {
    /// What the step changed.
    pub change: Change,
    /// The caret before the step: where undo puts it back.
    pub before: C,
    /// The caret after the step: where redo puts it back.
    pub after: C,
    kind: Kind,
}

impl<C> Step<C> {
    /// Adds `change` to this step if it continues it. Returns whether it
    /// did.
    fn absorb(&mut self, change: &Change, kind: Kind) -> bool {
        if kind != self.kind {
            return false;
        }
        let own = &mut self.change;
        match kind {
            Kind::Typing => {
                let continues =
                    change.removed.is_empty() && change.offset == own.offset + own.inserted.len();
                let starts_a_word = own.inserted.ends_with(char::is_whitespace)
                    && !change.inserted.starts_with(char::is_whitespace);
                if !continues || starts_a_word {
                    return false;
                }
                own.inserted.push_str(&change.inserted);
            }
            Kind::Backspace => {
                let continues = change.inserted.is_empty()
                    && own.inserted.is_empty()
                    && change.offset + change.removed.len() == own.offset;
                if !continues {
                    return false;
                }
                own.offset = change.offset;
                own.removed.insert_str(0, &change.removed);
            }
            Kind::Delete => {
                let continues = change.inserted.is_empty()
                    && own.inserted.is_empty()
                    && change.offset == own.offset;
                if !continues {
                    return false;
                }
                own.removed.push_str(&change.removed);
            }
            Kind::Other => return false,
        }
        true
    }
}

/// The undo and redo steps of a document (see the module documentation).
#[derive(Debug, Clone)]
pub struct History<C> {
    /// The steps, oldest first. The first `done` are applied and can be
    /// undone; the rest were undone and can be redone.
    steps: VecDeque<Step<C>>,
    done: usize,
    /// Whether the newest step can still take another change.
    open: bool,
    /// The weight of all steps.
    bytes: usize,
    max_steps: usize,
    max_bytes: usize,
}

impl<C> Default for History<C> {
    fn default() -> Self {
        Self::with_limits(MAX_STEPS, MAX_BYTES)
    }
}

impl<C> History<C> {
    /// An empty history that keeps at most `max_steps` steps and
    /// `max_bytes` bytes of text (and always its newest step).
    #[must_use]
    pub fn with_limits(max_steps: usize, max_bytes: usize) -> Self {
        Self {
            steps: VecDeque::new(),
            done: 0,
            open: false,
            bytes: 0,
            max_steps: max_steps.max(1),
            max_bytes,
        }
    }

    /// Whether there is a step to undo.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.done > 0
    }

    /// Whether there is an undone step to redo.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.done < self.steps.len()
    }

    /// How many steps can be undone.
    #[must_use]
    pub fn undo_len(&self) -> usize {
        self.done
    }

    /// The bytes of replaced and inserted text the history keeps.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Records an edit that was just made: `change`, of the given `kind`,
    /// with the caret `before` and `after` it. Drops what could be redone,
    /// and the oldest steps if the history is over its limits.
    pub fn record(&mut self, change: Change, kind: Kind, before: C, after: C) {
        for dropped in self.steps.drain(self.done..) {
            self.bytes -= dropped.change.weight();
        }

        let weight = change.weight();
        let last = self.steps.back_mut().filter(|_| self.open);
        if let Some(last) = last
            && last.absorb(&change, kind)
        {
            last.after = after;
        } else {
            self.steps.push_back(Step {
                change,
                before,
                after,
                kind,
            });
            self.done += 1;
        }
        self.bytes += weight;
        self.open = true;

        while self.steps.len() > self.max_steps
            || (self.bytes > self.max_bytes && self.steps.len() > 1)
        {
            if let Some(oldest) = self.steps.pop_front() {
                self.bytes -= oldest.change.weight();
                self.done -= 1;
            }
        }
    }

    /// Closes the newest step: the next edit starts a new one.
    pub fn seal(&mut self) {
        self.open = false;
    }

    /// Takes the newest applied step back: returns it for the caller to
    /// revert (put `removed` back in place of `inserted`), or `None` if
    /// there is nothing to undo.
    pub fn undo(&mut self) -> Option<&Step<C>> {
        self.open = false;
        self.done = self.done.checked_sub(1)?;
        self.steps.get(self.done)
    }

    /// Brings the last undone step back: returns it for the caller to apply
    /// again, or `None` if there is nothing to redo.
    pub fn redo(&mut self) -> Option<&Step<C>> {
        self.open = false;
        let step = self.steps.get(self.done)?;
        self.done += 1;
        Some(step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A history whose carets are the lengths of the text before and after.
    type Lengths = History<usize>;

    /// Records the edit from `old` to `new`.
    fn edit(history: &mut Lengths, kind: Kind, old: &str, new: &str) {
        let change = Change::between(old, new).expect("a change");
        history.record(change, kind, old.len(), new.len());
    }

    /// Types `typed` at the end of `text`, one character at a time.
    fn type_at_end(history: &mut Lengths, text: &mut String, typed: &str) {
        for c in typed.chars() {
            let old = text.clone();
            text.push(c);
            edit(history, Kind::Typing, &old, text);
        }
    }

    /// Reverts `step` in `text`.
    fn revert(text: &mut String, step: &Step<usize>) {
        let change = &step.change;
        let end = change.offset + change.inserted.len();
        assert_eq!(&text[change.offset..end], change.inserted);
        text.replace_range(change.offset..end, &change.removed);
        assert_eq!(text.len(), step.before);
    }

    /// Applies `step` to `text` again.
    fn apply(text: &mut String, step: &Step<usize>) {
        let change = &step.change;
        let end = change.offset + change.removed.len();
        assert_eq!(&text[change.offset..end], change.removed);
        text.replace_range(change.offset..end, &change.inserted);
        assert_eq!(text.len(), step.after);
    }

    fn undo(history: &mut Lengths, text: &mut String) -> bool {
        history.undo().map(|step| revert(text, step)).is_some()
    }

    fn redo(history: &mut Lengths, text: &mut String) -> bool {
        history.redo().map(|step| apply(text, step)).is_some()
    }

    fn change(offset: usize, removed: &str, inserted: &str) -> Change {
        Change {
            offset,
            removed: removed.to_owned(),
            inserted: inserted.to_owned(),
        }
    }

    /// The edit from `old` to `new`, which are not the same.
    fn between(old: &str, new: &str) -> Change {
        Change::between(old, new).expect("a change")
    }

    #[test]
    fn a_change_is_what_lies_between_the_common_ends() {
        assert_eq!(Change::between("same", "same"), None);
        assert_eq!(Change::between("", ""), None);
        assert_eq!(between("", "abc"), change(0, "", "abc"));
        assert_eq!(between("abc", ""), change(0, "abc", ""));
        assert_eq!(between("abc", "abXc"), change(2, "", "X"));
        assert_eq!(between("abXc", "abc"), change(2, "X", ""));
        assert_eq!(between("abc", "aXYc"), change(1, "b", "XY"));
        assert_eq!(between("abc", "abcd"), change(3, "", "d"));
        assert_eq!(between("abc", "xabc"), change(0, "", "x"));
        assert_eq!(between("a\nb", "a\n\nb"), change(2, "", "\n"));
        // The same edit could be anywhere in the run: the last place.
        assert_eq!(between("aa", "aaa"), change(2, "", "a"));
        assert_eq!(between("aaa", "aa"), change(2, "a", ""));
        // The common end never reaches back over the common start.
        assert_eq!(between("abab", "ab"), change(2, "ab", ""));
    }

    #[test]
    fn a_change_never_splits_a_character() {
        // é is C3 A9, è is C3 A8: the same first byte.
        assert_eq!(between("é", "è"), change(0, "é", "è"));
        assert_eq!(between("xéy", "xèy"), change(1, "é", "è"));
        // é is C3 A9, © is C2 A9: the same last byte.
        assert_eq!(between("é", "©"), change(0, "é", "©"));
        assert_eq!(between("xéy", "x©y"), change(1, "é", "©"));
        // € is E2 82 AC, ₭ is E2 82 AD, ₀ is E2 82 80.
        assert_eq!(between("a€", "a₭"), change(1, "€", "₭"));
        assert_eq!(between("€", "€₀"), change(3, "", "₀"));
        assert_eq!(between("₀€", "€"), change(0, "₀", ""));
    }

    #[test]
    fn an_empty_history_has_nothing_to_undo_or_redo() {
        let mut history = Lengths::default();
        assert!(!history.can_undo());
        assert!(!history.can_redo());
        assert!(history.undo().is_none());
        assert!(history.redo().is_none());
        assert_eq!((history.undo_len(), history.bytes()), (0, 0));
    }

    #[test]
    fn typing_is_undone_a_word_at_a_time() {
        let mut history = Lengths::default();
        let mut text = String::new();
        type_at_end(&mut history, &mut text, "one two  three\n\nfour");
        assert_eq!(history.undo_len(), 4);
        assert_eq!(history.bytes(), text.len());

        for expected in ["one two  three\n\n", "one two  ", "one ", ""] {
            assert!(undo(&mut history, &mut text));
            assert_eq!(text, expected);
        }
        assert!(!undo(&mut history, &mut text));
        assert!(history.can_redo());

        for expected in ["one ", "one two  ", "one two  three\n\n"] {
            assert!(redo(&mut history, &mut text));
            assert_eq!(text, expected);
        }
        assert!(redo(&mut history, &mut text));
        assert_eq!(text, "one two  three\n\nfour");
        assert!(!redo(&mut history, &mut text));
    }

    #[test]
    fn typing_elsewhere_or_after_a_seal_starts_a_new_step() {
        let mut history = Lengths::default();
        edit(&mut history, Kind::Typing, "", "a");
        edit(&mut history, Kind::Typing, "a", "ab");
        assert_eq!(history.undo_len(), 1);

        // Not where the last character went.
        edit(&mut history, Kind::Typing, "ab", "xab");
        assert_eq!(history.undo_len(), 2);
        edit(&mut history, Kind::Typing, "xab", "xyab");
        assert_eq!(history.undo_len(), 2);

        // The caret moved away and back.
        history.seal();
        edit(&mut history, Kind::Typing, "xyab", "xyzab");
        assert_eq!(history.undo_len(), 3);
    }

    #[test]
    fn typing_over_a_selection_starts_a_step_that_typing_joins() {
        let mut history = Lengths::default();
        edit(&mut history, Kind::Typing, "kee old", "keep old");
        edit(&mut history, Kind::Typing, "keep old", "keep n");
        assert_eq!(history.undo_len(), 2, "replacing is not typing on");
        edit(&mut history, Kind::Typing, "keep n", "keep ne");
        edit(&mut history, Kind::Typing, "keep ne", "keep new");
        assert_eq!(history.undo_len(), 2);

        let mut text = "keep new".to_owned();
        let step = history.undo().unwrap();
        assert_eq!(step.change, change(5, "old", "new"));
        revert(&mut text, step);
        assert_eq!(text, "keep old");
        assert!(undo(&mut history, &mut text));
        assert_eq!(text, "kee old");
    }

    #[test]
    fn backspaces_share_a_step_and_so_do_deletes() {
        let mut history = Lengths::default();
        let mut text = "abcdef".to_owned();

        // Backspace from the end, three times.
        for shorter in ["abcde", "abcd", "abc"] {
            edit(&mut history, Kind::Backspace, &text, shorter);
            shorter.clone_into(&mut text);
        }
        assert_eq!(history.undo_len(), 1);
        // Delete at the start, twice.
        for shorter in ["bc", "c"] {
            edit(&mut history, Kind::Delete, &text, shorter);
            shorter.clone_into(&mut text);
        }
        assert_eq!(history.undo_len(), 2, "another key: another step");

        assert!(undo(&mut history, &mut text));
        assert_eq!(text, "abc");
        assert!(undo(&mut history, &mut text));
        assert_eq!(text, "abcdef");
        assert!(redo(&mut history, &mut text));
        assert_eq!(text, "abc");
    }

    #[test]
    fn deleting_somewhere_else_starts_a_new_step() {
        let mut history = Lengths::default();
        edit(&mut history, Kind::Backspace, "abcdef", "abcde");
        edit(&mut history, Kind::Backspace, "abcde", "acde");
        assert_eq!(history.undo_len(), 2);

        edit(&mut history, Kind::Delete, "acde", "cde");
        edit(&mut history, Kind::Delete, "cde", "cd");
        assert_eq!(history.undo_len(), 4);

        // A deleting key that also put something in does not continue a
        // step, and its own step is not continued.
        for kind in [Kind::Backspace, Kind::Delete] {
            let mut history = Lengths::default();
            let at = |offset: usize, inserted: &str| Change {
                offset,
                removed: "x".to_owned(),
                inserted: inserted.to_owned(),
            };
            // Each would continue the one before, were it only a deletion.
            let offsets = match kind {
                Kind::Backspace => [5, 4, 3],
                _ => [5, 5, 5],
            };
            history.record(at(offsets[0], ""), kind, 0, 0);
            history.record(at(offsets[1], "y"), kind, 0, 0);
            assert_eq!(history.undo_len(), 2, "{kind:?}");
            history.record(at(offsets[2], ""), kind, 0, 0);
            assert_eq!(history.undo_len(), 3, "{kind:?}");
        }
    }

    #[test]
    fn other_edits_are_each_a_step() {
        let mut history = Lengths::default();
        let mut text = String::new();
        for longer in ["a", "ab", "abc"] {
            edit(&mut history, Kind::Other, &text, longer);
            longer.clone_into(&mut text);
        }
        assert_eq!(history.undo_len(), 3);
        // Typing right after a paste does not join it.
        type_at_end(&mut history, &mut text, "d");
        assert_eq!(history.undo_len(), 4);
    }

    #[test]
    fn a_new_edit_drops_what_could_be_redone() {
        let mut history = Lengths::default();
        let mut text = String::new();
        type_at_end(&mut history, &mut text, "one two three");
        assert!(undo(&mut history, &mut text));
        assert!(undo(&mut history, &mut text));
        assert_eq!(text, "one ");
        assert!(history.can_redo());

        type_at_end(&mut history, &mut text, "2");
        assert!(!history.can_redo());
        assert!(!redo(&mut history, &mut text));
        assert_eq!(history.bytes(), "one 2".len());
        // The typing did not join the step undo stopped at.
        assert!(undo(&mut history, &mut text));
        assert_eq!(text, "one ");
        assert!(undo(&mut history, &mut text));
        assert_eq!(text, "");
    }

    #[test]
    fn undo_and_redo_close_the_step() {
        let mut history = Lengths::default();
        let mut text = String::new();
        type_at_end(&mut history, &mut text, "ab");
        assert!(undo(&mut history, &mut text));
        assert!(redo(&mut history, &mut text));
        type_at_end(&mut history, &mut text, "c");
        assert_eq!(history.undo_len(), 2);
        assert!(undo(&mut history, &mut text));
        assert_eq!(text, "ab");
    }

    #[test]
    fn the_oldest_steps_are_forgotten_past_the_step_limit() {
        let mut history = Lengths::with_limits(3, usize::MAX);
        let mut text = String::new();
        type_at_end(&mut history, &mut text, "a b c d e");
        assert_eq!(history.undo_len(), 3);
        assert_eq!(history.bytes(), "c d e".len());

        for expected in ["a b c d ", "a b c ", "a b "] {
            assert!(undo(&mut history, &mut text));
            assert_eq!(text, expected);
        }
        assert!(!undo(&mut history, &mut text), "the rest is forgotten");
        assert!(redo(&mut history, &mut text));
        assert_eq!(text, "a b c ");
    }

    #[test]
    fn the_oldest_steps_are_forgotten_past_the_byte_limit() {
        let mut history = Lengths::with_limits(usize::MAX, 10);
        let mut text = String::new();
        for pasted in ["aaaa", "bbbb", "cccc"] {
            let old = text.clone();
            text.push_str(pasted);
            edit(&mut history, Kind::Other, &old, &text);
        }
        assert_eq!((history.undo_len(), history.bytes()), (2, 8));

        // A step larger than the limit is kept, alone.
        let old = text.clone();
        text.push_str("dddddddddddddddd");
        edit(&mut history, Kind::Other, &old, &text);
        assert_eq!((history.undo_len(), history.bytes()), (1, 16));
        assert!(undo(&mut history, &mut text));
        assert_eq!(text, "aaaabbbbcccc");
        assert!(!undo(&mut history, &mut text));

        // A step that grows past the limit pushes the older ones out.
        let mut history = Lengths::with_limits(usize::MAX, 10);
        let mut text = String::new();
        type_at_end(&mut history, &mut text, "one two three_and_more");
        assert_eq!(history.undo_len(), 1);
        assert!(undo(&mut history, &mut text));
        assert_eq!(text, "one two ");
    }

    #[test]
    fn a_history_keeps_at_least_one_step() {
        let mut history = Lengths::with_limits(0, 0);
        let mut text = String::new();
        type_at_end(&mut history, &mut text, "a b");
        assert_eq!(history.undo_len(), 1);
        assert!(undo(&mut history, &mut text));
        assert_eq!(text, "a ");
    }

    #[test]
    fn the_default_limits_are_the_documented_ones() {
        let mut history = Lengths::default();
        let mut text = String::new();
        for _ in 0..MAX_STEPS + 5 {
            let old = text.clone();
            text.push('x');
            edit(&mut history, Kind::Other, &old, &text);
        }
        assert_eq!(history.undo_len(), MAX_STEPS);
        assert_eq!(history.bytes(), MAX_STEPS);
    }
}
