//! How many worker processes to run, and how much of the machine each gets.

/// Peak commit of one size-4500 `generate` (docs/perf/PERF-EROSION.md), and the size-independent
/// floor the bakes and rules add at any size — see docs/guides/SEED-SEARCH.md for the measurement.
const BYTES_4500: f64 = 1.0e9;
const BYTES_FLOOR: f64 = 0.45e9;

/// Seeds a worker walks before it exits. Every per-path memo (rules, bakes, the work directory's
/// world.json) is keyed per candidate somewhere, so a long-lived worker grows; recycling bounds it.
pub const DEFAULT_RECYCLE: usize = 32;

pub fn bytes_per_job(size: u32) -> f64 {
    BYTES_FLOOR + BYTES_4500 * (size as f64 / 4500.0).powi(2)
}

pub fn cores() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}

/// `requested`, or as many as fit in 80% of free physical memory, at most one per core.
pub fn jobs(size: u32, requested: usize) -> usize {
    if requested > 0 {
        return requested;
    }
    let by_memory = available_bytes().map_or(1, |free| (free as f64 * 0.8 / bytes_per_job(size)) as usize);
    by_memory.clamp(1, cores())
}

#[cfg(windows)]
pub fn available_bytes() -> Option<u64> {
    #[repr(C)]
    struct MemoryStatusEx {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }
    extern "system" {
        fn GlobalMemoryStatusEx(status: *mut MemoryStatusEx) -> i32;
    }
    // SAFETY: `length` is set as the API requires and the struct matches MEMORYSTATUSEX.
    unsafe {
        let mut status: MemoryStatusEx = std::mem::zeroed();
        status.length = std::mem::size_of::<MemoryStatusEx>() as u32;
        (GlobalMemoryStatusEx(&mut status) != 0).then_some(status.avail_phys)
    }
}

#[cfg(not(windows))]
pub fn available_bytes() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find(|l| l.starts_with("MemAvailable:"))?;
    line.split_whitespace().nth(1)?.parse::<u64>().ok().map(|kb| kb * 1024)
}
