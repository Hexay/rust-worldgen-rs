/// Counts why each scan point was rejected, so a walk that produces no river says which gate
/// stopped it rather than only that it failed.
pub static TALLY: [std::sync::atomic::AtomicUsize; 12] =
    [const { std::sync::atomic::AtomicUsize::new(0) }; 12];

const TALLY_NAMES: [&str; 12] = [
    "low-height", "normal-gate", "walk-started", "self-intersect", "height-rise",
    "blocked-topology", "river", "too-few-nodes", "ocean-steps", "left-ocean", "-", "-",
];

pub(super) fn tally(slot: usize) {
    TALLY[slot].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

pub fn tally_snapshot() -> Vec<usize> {
    TALLY.iter().map(|c| c.load(std::sync::atomic::Ordering::Relaxed)).collect()
}

pub fn tally_delta(before: &[usize]) -> String {
    let changed: Vec<&str> = tally_snapshot()
        .iter()
        .zip(before)
        .enumerate()
        .filter(|(slot, (now, was))| now > was && *slot != 2)
        .map(|(slot, _)| TALLY_NAMES[slot])
        .collect();
    if changed.is_empty() { "exhausted 5000 steps".into() } else { changed.join(",") }
}
