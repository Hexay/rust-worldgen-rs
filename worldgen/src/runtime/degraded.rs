//! Notes from sites where the port took a *worse* path because the trace did not carry a field.
//!
//! The problem this exists to stop: a capture-vintage gap and a port bug are indistinguishable in
//! the score: the same binary can be bit-exact against one capture and off by ulps against an older
//! one that lacks a field, because a reader fell back to a lesser spelling. Unless something says
//! so, that residual reads as an open maths bug.
//!
//! So: a site that degrades says so, and the score prints it. A note is not a warning that
//! something is wrong — the fallback is usually the best available answer — it is a statement that
//! **this trace cannot settle this question**, so a residual here is not evidence about the port.
//!
//! Notes dedup on `field`: many monuments taking the same fallback are one line.
//!
//! # Two ways a note goes missing
//!
//! Registering a note is only half of it; the note has to reach the harness.
//!
//! 1. **A site that prints instead of noting.** `println!` is discarded by `verify.ps1`'s detail
//!    filter, so the residual reads as a port defect.
//! 2. **A path that never calls [`report`].** A command that reports on the `Ok` arm only drops
//!    the note of a stage that *refuses because the capture is short* — the clearest case this
//!    module exists for.
//!
//! **Adding a note is not done until a run of the sweep prints it.** Both failures are silent, and
//! both look exactly like the port being wrong.

use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Note {
    /// The absent field, spelled as the probe writes it — `$worldPosition`, not "world position".
    /// This is the string to grep the corpus for.
    pub(crate) field: String,
    /// Where it was looked for, as a path a reader can open: `landmarks.json pathConnects`.
    pub(crate) site: String,
    /// What the port did instead, and what that costs. Concrete: name the bits, not "may differ".
    pub(crate) effect: String,
    /// What produces the field, so the reader knows whether a re-capture would help.
    pub(crate) remedy: String,
}

fn notes() -> &'static Mutex<Vec<Note>> {
    static NOTES: OnceLock<Mutex<Vec<Note>>> = OnceLock::new();
    NOTES.get_or_init(|| Mutex::new(Vec::new()))
}

/// Record that `field` was absent and a lesser spelling was used. Repeat calls for the same field
/// are dropped, so this is safe to call per-element.
pub(crate) fn note(field: &str, site: &str, effect: &str, remedy: &str) {
    let mut notes = notes().lock().unwrap_or_else(|e| e.into_inner());
    if notes.iter().any(|existing| existing.field == field) {
        return;
    }
    notes.push(Note {
        field: field.to_string(),
        site: site.to_string(),
        effect: effect.to_string(),
        remedy: remedy.to_string(),
    });
}

/// Every note recorded so far, clearing the set. Callers that score more than one stage in a
/// process — `chain` — drain between stages so a note lands under the stage that raised it.
pub(crate) fn drain() -> Vec<Note> {
    let mut notes = notes().lock().unwrap_or_else(|e| e.into_inner());
    std::mem::take(&mut *notes)
}

/// Print the drained notes under a score, or nothing at all when the trace answered everything.
pub fn report(indent: &str) {
    for note in drain() {
        println!("{indent}note: this trace has no {} ({})", note.field, note.site);
        println!("{indent}      {}", note.effect);
        println!("{indent}      {}", note.remedy);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dedup is on the field alone: the fallback fires once per monument and must not print one
    /// identical line per monument.
    #[test]
    fn repeats_collapse_and_drain_clears() {
        drain();
        note("$x", "a.json", "effect", "remedy");
        note("$x", "a.json", "effect", "remedy");
        note("$y", "b.json", "effect", "remedy");

        let drained = drain();
        assert_eq!(drained.len(), 2);
        assert_eq!(drained[0].field, "$x");
        assert_eq!(drained[1].field, "$y");
        // Draining clears, or `chain` would attribute stage 1's note to every later stage.
        assert!(drain().is_empty());
    }
}
