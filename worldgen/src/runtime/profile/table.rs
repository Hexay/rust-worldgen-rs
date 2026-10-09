//! Rendering for [`super::Profile`]. Split from the accumulation so neither file has to be read to
//! change the other.

use super::{format_seconds, Profile};

/// The cost table, sorted by cost. `baseline` adds a speedup column — greater than 1 means this run
/// is faster than the baseline for that pass.
///
/// The traffic columns appear only when some pass declared its bytes, and `of ceil` only when a
/// bandwidth ceiling was measured. A table with neither is exactly the table this printed before
/// traffic existed.
pub(crate) fn render(profile: &Profile, baseline: Option<&Profile>) -> String {
    let total = profile.total();
    let mut passes = profile.passes().to_vec();
    passes.sort_by(|a, b| b.seconds.total_cmp(&a.seconds));

    let traffic = passes.iter().any(|row| row.bytes > 0);
    let ceiling = profile.ceiling();

    let mut out = format!("\n  {:<22} {:>10} {:>8} {:>10}", "pass", "time", "share", "ns/elem");
    if traffic {
        out.push_str(&format!(" {:>9} {:>9}", "GB moved", "GB/s"));
        if ceiling.is_some() {
            out.push_str(&format!(" {:>8}", "of ceil"));
        }
    }
    if baseline.is_some() {
        out.push_str(&format!(" {:>9}", "vs base"));
    }
    out.push('\n');

    for row in &passes {
        let rate = match row.per_element() {
            Some(ns) => format!("{ns:.2}"),
            None => "-".to_string(),
        };
        out.push_str(&format!(
            "  {:<22} {:>10} {:>7.1}% {:>10}",
            row.name,
            format_seconds(row.seconds),
            100.0 * row.seconds / total,
            rate,
        ));
        if traffic {
            let (moved, rate) = match row.bytes_per_second() {
                Some(bytes) => {
                    (format!("{:.0}", row.bytes as f64 / 1e9), format!("{:.1}", bytes / 1e9))
                }
                None => ("-".to_string(), "-".to_string()),
            };
            out.push_str(&format!(" {moved:>9} {rate:>9}"));
            if let Some(ceiling) = ceiling {
                let cell = match row.bytes_per_second() {
                    Some(bytes) => format!("{:.0}%", 100.0 * bytes / ceiling),
                    None => "-".to_string(),
                };
                out.push_str(&format!(" {cell:>8}"));
            }
        }
        if let Some(base) = baseline {
            let cell = match base.get(&row.name) {
                Some(was) if row.seconds > 0.0 => format!("{:.2}x", was.seconds / row.seconds),
                _ => "-".to_string(),
            };
            out.push_str(&format!(" {cell:>9}"));
        }
        out.push('\n');
    }

    out.push_str(&format!("  {:<22} {:>10}", "total", format_seconds(total)));
    if traffic {
        let moved: u64 = passes.iter().map(|row| row.bytes).sum();
        out.push_str(&format!(
            " {:>8} {:>10} {:>9}",
            "",
            "",
            format!("{:.0}", moved as f64 / 1e9)
        ));
    }
    if baseline.is_some() {
        let was = baseline.map(Profile::total).unwrap_or_default();
        if traffic {
            out.push_str(&format!(" {:>9}", format!("{:.2}x", was / total)));
        } else {
            out.push_str(&format!(" {:>8} {:>10} {:>9}", "", "", format!("{:.2}x", was / total)));
        }
    }
    out.push('\n');

    if let Some(ceiling) = ceiling {
        out.push_str(&format!(
            "\n  streaming ceiling {:.1} GB/s ({} threads, STREAM triad past L3)\n",
            ceiling / 1e9,
            profile.ceiling_threads(),
        ));
        out.push_str(
            "  A pass near 100% is DRAM-bound and only less traffic can help it. Over 100% means\n\
             \x20 it is already being served from cache, so there is nothing there to win.\n\
             \x20 Read it only from a quiet machine: the ceiling is the BEST of its reps while a\n\
             \x20 pass rate is the MEAN over every iteration, so contention drags the ratio down.\n",
        );
    }
    out
}
