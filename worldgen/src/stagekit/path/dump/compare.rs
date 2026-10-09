//! Diffing a ported layout stage's paths against the dump.

use super::Entry;
use crate::stagekit::path::PathList;
use crate::unity::Vec3;

/// Reports the first node that differs per path, and returns the number of paths that did not
/// match exactly. Node counts are compared first — a length mismatch means the walk itself
/// diverged, which is a different bug from a node being a few ulp out.
pub fn diff(label: &str, ours: &[PathList], truth: &[Entry]) -> usize {
    if ours.len() != truth.len() {
        println!("  {label:9} COUNT  {} paths, expected {}", ours.len(), truth.len());
        for (index, entry) in truth.iter().enumerate() {
            let mine = ours.get(index).map(|p| p.path.points.len().to_string());
            println!(
                "    [{index}] {} {} nodes, ours {}",
                entry.name,
                entry.count,
                mine.unwrap_or_else(|| "-".into())
            );
        }
        return ours.len().max(truth.len());
    }

    let mut failures = 0;
    for (mine, expected) in ours.iter().zip(truth) {
        if let Some(message) = compare(mine, expected) {
            println!("  {label:9} {} {message}", expected.name);
            failures += 1;
        }
    }
    if failures == 0 {
        let nodes: usize = truth.iter().map(|e| e.count).sum();
        println!("  {label:9} EXACT  ({} paths, {nodes} nodes)", truth.len());
    }
    failures
}

fn compare(mine: &PathList, expected: &Entry) -> Option<String> {
    if mine.path.points.len() != expected.count {
        // points[0] survives Smoothen (which starts at index 1) and Resample (which always emits
        // the first point), so it isolates a wrong walk from wrong post-processing.
        let start = match first_difference("start", &mine.path.points[..1], &expected.points[..1]) {
            Some(message) => message,
            None => "start EXACT".into(),
        };
        return Some(format!(
            "NODES  {} nodes, expected {}  [{start}]",
            mine.path.points.len(),
            expected.count
        ));
    }
    if let Some(message) = first_difference("point", &mine.path.points, &expected.points) {
        return Some(message);
    }
    if expected.has_tangents {
        if let Some(message) = first_difference("tangent", &mine.path.tangents, &expected.tangents)
        {
            return Some(message);
        }
    }
    None
}

fn first_difference(what: &str, ours: &[Vec3], truth: &[Vec3]) -> Option<String> {
    for (index, (mine, expected)) in ours.iter().zip(truth).enumerate() {
        if mine == expected {
            continue;
        }
        let delta = (*mine - *expected).magnitude();
        return Some(format!(
            "{what} {index}  ours ({:.6}, {:.6}, {:.6})  game ({:.6}, {:.6}, {:.6})  |d| {delta:.6}",
            mine.x, mine.y, mine.z, expected.x, expected.y, expected.z
        ));
    }
    None
}
