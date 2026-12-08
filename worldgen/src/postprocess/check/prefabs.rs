//! Invariants of the prefab ops.
//!
//! - remove / thin: the output list is the input list with exactly `round(n * percent / 100)` of
//!   the `n` matches deleted, nothing else deleted, order kept; at 100% no match is left (for thin:
//!   none within the distance of any anchor's footprint).
//! - custom: the input list is untouched and followed by one copy of the donor's members per
//!   eligible target, each at the same pose relative to its host as the member had to the anchor.

use crate::formats::mapfile::{PrefabData, WorldData};
use crate::unity::quat::Quat;
use crate::unity::v3;

use super::super::catalog::Catalog;
use super::super::ops::CustomPrefab;
use super::super::{custom, geom, thin, Op};
use super::Findings;

const POSITION_TOLERANCE: f32 = 0.01;
const ANGLE_TOLERANCE: f32 = 0.05;

pub fn same(a: &PrefabData, b: &PrefabData) -> bool {
    a.id == b.id && a.category == b.category && a.position == b.position && a.rotation == b.rotation && a.scale == b.scale
}

pub fn same_list(a: &[PrefabData], b: &[PrefabData]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(x, y))
}

pub(super) fn removal(op: Op, before: &WorldData, after: &WorldData, catalog: &Catalog, findings: &mut Findings) {
    let (candidates, percent) = match op {
        Op::Remove(_, rule) => (thin::remove_candidates(before, catalog, rule), rule.percent),
        Op::Thin(_, rule) => (thin::thin_candidates(before, catalog, rule), rule.percent),
        _ => unreachable!("not a removal op"),
    };
    let expected = thin::removed_count(candidates.len(), percent);
    let mut deleted = Vec::new();
    let mut j = 0;
    for (i, prefab) in before.prefabs.iter().enumerate() {
        if j < after.prefabs.len() && same(prefab, &after.prefabs[j]) {
            j += 1;
        } else {
            deleted.push(i);
        }
    }
    if j != after.prefabs.len() {
        findings.fail(format!("{} output prefabs are not in the input, in order", after.prefabs.len() - j));
    }
    if let Some(stray) = deleted.iter().find(|i| candidates.binary_search(i).is_err()) {
        let p = &before.prefabs[*stray];
        findings.fail(format!("deleted a non-matching prefab: id {} {:?} at ({:.1}, {:.1})",
            p.id, catalog.path(p.id).unwrap_or("?"), p.position.x, p.position.z));
    }
    if deleted.len() != expected {
        findings.fail(format!("deleted {} of {} matches, want {expected}", deleted.len(), candidates.len()));
    }
    let left = match op {
        Op::Remove(_, rule) => thin::remove_candidates(after, catalog, rule).len(),
        Op::Thin(_, rule) => thin::thin_candidates(after, catalog, rule).len(),
        _ => 0,
    };
    if percent == 100 && left != 0 {
        findings.fail(format!("{left} matches remain at 100%"));
    }
    let unnamed = before.prefabs.iter().filter(|p| catalog.path(p.id).is_none()).count();
    findings.notes.push(format!(
        "{} matches, {} deleted, {left} left; {unnamed} prefabs have no catalog name and cannot match",
        candidates.len(), deleted.len()
    ));
}

pub(super) fn custom(rule: &CustomPrefab, before: &WorldData, after: &WorldData, catalog: &Catalog, findings: &mut Findings) {
    let n = before.prefabs.len();
    if after.prefabs.len() < n || !same_list(&before.prefabs, &after.prefabs[..n]) {
        findings.fail("the input prefabs are not kept unchanged ahead of the added ones".into());
        return;
    }
    let donor = match custom::donor(catalog, rule) {
        Ok(donor) => donor,
        Err(e) => return findings.fail(e),
    };
    let hosts: Vec<&PrefabData> = geom::anchors(before, catalog, &rule.target).into_iter()
        .map(|(i, _)| &before.prefabs[i])
        .filter(|p| p.id == donor.anchor.id)
        .collect();
    let m = donor.members.len();
    let added = &after.prefabs[n..];
    if added.len() != hosts.len() * m {
        return findings.fail(format!("{} prefabs added, want {} hosts x {m} members", added.len(), hosts.len()));
    }
    let mut worst = (0.0f32, 0.0f32);
    for (k, placed) in added.iter().enumerate() {
        let (host, member) = (hosts[k / m.max(1)], &donor.members[k % m.max(1)]);
        if placed.id != member.id || placed.category != member.category || placed.scale != member.scale {
            findings.fail(format!("added #{k}: id/category/scale differ from donor member {}", k % m));
            continue;
        }
        let (dp, da) = (frame_error(&donor.anchor, member, host, placed), angle_error(&donor.anchor, member, host, placed));
        worst = (worst.0.max(dp), worst.1.max(da));
        if dp > POSITION_TOLERANCE || da > ANGLE_TOLERANCE {
            findings.fail(format!("added #{k}: off its donor pose by {dp:.4} m / {da:.4} deg"));
        }
    }
    findings.notes.push(format!(
        "{} hosts x {m} members; worst pose error {:.4} m, {:.4} deg", hosts.len(), worst.0, worst.1
    ));
}

fn rotation(p: &PrefabData) -> Quat {
    Quat::euler(p.rotation.x, p.rotation.y, p.rotation.z)
}

/// The member's offset in its anchor's frame against the placed prefab's offset in its host's.
fn frame_error(anchor: &PrefabData, member: &PrefabData, host: &PrefabData, placed: &PrefabData) -> f32 {
    let local = |frame: &PrefabData, p: &PrefabData| rotation(frame).inverse().rotate(v3(
        p.position.x - frame.position.x, p.position.y - frame.position.y, p.position.z - frame.position.z,
    ));
    let (a, b) = (local(anchor, member), local(host, placed));
    v3(a.x - b.x, a.y - b.y, a.z - b.z).magnitude()
}

fn angle_error(anchor: &PrefabData, member: &PrefabData, host: &PrefabData, placed: &PrefabData) -> f32 {
    let a = rotation(anchor).inverse().mul(rotation(member));
    let b = rotation(host).inverse().mul(rotation(placed));
    // atan2 of the relative rotation, not acos of a dot: acos near 1 resolves f32 quaternions only to
    // ~0.05 degrees (and `quat::angle` cuts off below ~0.16).
    let w = |q: Quat| [q.x as f64, q.y as f64, q.z as f64, q.w as f64];
    let ([ax, ay, az, aw], [bx, by, bz, bw]) = (w(a), w(b));
    let (rx, ry, rz) = (aw * bx - ax * bw - ay * bz + az * by, aw * by - ay * bw - az * bx + ax * bz, aw * bz - az * bw - ax * by + ay * bx);
    let rw = aw * bw + ax * bx + ay * by + az * bz;
    (2.0 * (rx * rx + ry * ry + rz * rz).sqrt().atan2(rw.abs())).to_degrees() as f32
}
