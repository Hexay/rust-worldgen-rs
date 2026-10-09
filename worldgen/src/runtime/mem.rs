//! Where the memory goes, the counterpart to [`crate::runtime::profile`]'s where-the-time-goes.
//!
//! Two instruments, deliberately, because neither alone is trustworthy:
//!
//! - **A declared footprint.** Every large array is a known element type over a known cell count,
//!   so [`Footprint`] states each one by name without running anything — `worldgen-lab mem --size 4500`
//!   answers "what would this cost" for a size no machine here can run.
//! - **A tracking allocator**, behind the `memprofile` feature. It measures live and peak bytes for
//!   real, which is what stops the declared table from quietly drifting away from the code it
//!   describes.
//!
//! The point of having both is the **unattributed** row: measured peak minus declared total. A
//! declared table on its own cannot tell "I listed everything" from "I forgot an array", and the
//! forgotten array is exactly the one worth finding. See the `self-validating-oracles` note — the
//! control has to be able to fail.
//!
//! What the allocator does NOT see: the transient inside `realloc`, where the old and new buffers
//! are both live. Steady-state live is subtracted then added, so a `Vec` doubling shows up as its
//! new size, not as old + new. `scripts/perf/mem.ps1` reads the OS commit high-water mark and does
//! include those, so the two disagreeing by a large margin means a doubling transient — which is a
//! finding, not an error.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// One named allocation, with what it would take to remove it.
///
/// `note` is the column that makes the table actionable: without it a reader learns that `flux` is
/// large but not that it is 4 floats per cell by construction and therefore not a target.
pub struct Alloc {
    pub(crate) name: &'static str,
    pub(crate) bytes: usize,
    pub(crate) note: &'static str,
}

#[derive(Default)]
pub struct Footprint {
    pub(crate) groups: Vec<(&'static str, Vec<Alloc>)>,
}

impl Footprint {
    pub fn group(mut self, name: &'static str, allocs: Vec<Alloc>) -> Self {
        self.groups.push((name, allocs));
        self
    }

    pub fn total(&self) -> usize {
        self.groups.iter().flat_map(|(_, a)| a).map(|a| a.bytes).sum()
    }

    /// Every allocation, largest first — the order a reader should attack them in.
    pub fn table(&self) -> String {
        let total = self.total().max(1);
        let mut rows: Vec<(&str, &Alloc)> = self
            .groups
            .iter()
            .flat_map(|(group, allocs)| allocs.iter().map(move |a| (*group, a)))
            .collect();
        rows.sort_by_key(|(_, a)| std::cmp::Reverse(a.bytes));

        let mut out = format!(
            "\n  {:<16} {:<14} {:>10} {:>7}   {}\n",
            "group", "allocation", "size", "share", "note"
        );
        for (group, alloc) in &rows {
            out.push_str(&format!(
                "  {:<16} {:<14} {:>10} {:>6.1}%   {}\n",
                group,
                alloc.name,
                format_bytes(alloc.bytes),
                100.0 * alloc.bytes as f64 / total as f64,
                alloc.note
            ));
        }

        for (group, allocs) in &self.groups {
            let sum: usize = allocs.iter().map(|a| a.bytes).sum();
            out.push_str(&format!(
                "\n  {:<16} {:<14} {:>10} {:>6.1}%",
                group,
                "subtotal",
                format_bytes(sum),
                100.0 * sum as f64 / total as f64
            ));
        }
        out.push_str(&format!(
            "\n\n  {:<16} {:<14} {:>10}\n",
            "declared",
            "total",
            format_bytes(self.total())
        ));
        out
    }
}

pub fn format_bytes(bytes: usize) -> String {
    match bytes {
        b if b < 1 << 20 => format!("{:.1} KB", b as f64 / 1024.0),
        b if b < 1 << 30 => format!("{:.1} MB", b as f64 / (1 << 20) as f64),
        b => format!("{:.2} GB", b as f64 / (1 << 30) as f64),
    }
}

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static SPAN_PEAK: AtomicUsize = AtomicUsize::new(0);
static CHURN: AtomicUsize = AtomicUsize::new(0);
static CALLS: AtomicUsize = AtomicUsize::new(0);

/// Bytes currently allocated, or `None` without the `memprofile` feature.
pub fn live() -> Option<usize> {
    tracking().then(|| LIVE.load(Relaxed))
}

/// High-water mark of [`live`] since process start.
pub fn peak() -> Option<usize> {
    tracking().then(|| PEAK.load(Relaxed))
}

/// Begin a span whose own high-water mark [`span_peak`] will report, without disturbing [`peak`].
///
/// The pair exists to answer *which* stage held the process peak. `peak` alone cannot: it is one
/// number for the whole run, so a walk that ends at 8 GB looks the same whether one stage spiked or
/// ninety each carried a share. Reading `(live at open, span_peak at close)` splits a stage's cost
/// into what it inherited and what it added, and only the second is the stage's to fix.
pub fn open_span() {
    SPAN_PEAK.store(LIVE.load(Relaxed), Relaxed);
}

pub fn span_peak() -> Option<usize> {
    tracking().then(|| SPAN_PEAK.load(Relaxed))
}

/// Bytes ever handed out and how many calls it took, or `None` without the `memprofile` feature.
///
/// [`peak`] is what the machine must hold; this is what it had to *write*. The two are unrelated
/// enough to disagree completely: a stage that allocates one 64 MB array scores 64 MB on both, and
/// one that allocates a 4 KB `Vec` per candidate site over two million candidates scores ~0 on peak
/// and gigabytes here. Only the second is a bandwidth problem, and only this counter can see it.
/// Monotonic and never reset — take a delta across the span you care about.
pub fn churn() -> Option<(usize, usize)> {
    tracking().then(|| (CHURN.load(Relaxed), CALLS.load(Relaxed)))
}

pub const fn tracking() -> bool {
    cfg!(feature = "memprofile")
}

/// Reconciles a declared [`Footprint`] against what the allocator actually saw.
///
/// The unattributed row is the product: a large positive number names an array nobody declared, and
/// a negative one means the declaration claims memory that is never simultaneously live.
pub fn reconcile(declared: usize) -> String {
    let Some(measured) = peak() else {
        return "\n  measured        (build with --features memprofile to reconcile this table)\n"
            .to_string();
    };
    let unattributed = measured as i64 - declared as i64;
    format!(
        "\n  {:<16} {:<14} {:>10}\n  {:<16} {:<14} {:>10}\n",
        "measured",
        "peak live",
        format_bytes(measured),
        "unattributed",
        if unattributed >= 0 { "missing" } else { "never co-live" },
        format_bytes(unattributed.unsigned_abs() as usize),
    )
}

/// A `System` allocator that counts. Installed as the global allocator only under the `memprofile`
/// feature — two relaxed atomics per allocation is nothing against a stage that allocates fifteen
/// times, but the placers allocate per candidate site and the bit-exact path should carry no
/// instrumentation it does not need.
#[cfg(feature = "memprofile")]
pub(crate) struct Tracking;

// SAFETY: every method forwards its arguments unchanged to `System`, so `System`'s contract is this
// one's; the counters are atomics, which neither allocate nor unwind.
#[cfg(feature = "memprofile")]
unsafe impl std::alloc::GlobalAlloc for Tracking {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        let ptr = std::alloc::System.alloc(layout);
        if !ptr.is_null() {
            record(layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
        let ptr = std::alloc::System.alloc_zeroed(layout);
        if !ptr.is_null() {
            record(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        std::alloc::System.dealloc(ptr, layout);
    }

    unsafe fn realloc(
        &self,
        ptr: *mut u8,
        layout: std::alloc::Layout,
        new_size: usize,
    ) -> *mut u8 {
        let new = std::alloc::System.realloc(ptr, layout, new_size);
        if !new.is_null() {
            LIVE.fetch_sub(layout.size(), Relaxed);
            record(new_size);
        }
        new
    }
}

#[cfg(feature = "memprofile")]
fn record(bytes: usize) {
    let live = LIVE.fetch_add(bytes, Relaxed) + bytes;
    PEAK.fetch_max(live, Relaxed);
    SPAN_PEAK.fetch_max(live, Relaxed);
    CHURN.fetch_add(bytes, Relaxed);
    CALLS.fetch_add(1, Relaxed);
}

#[cfg(test)]
mod tests;
