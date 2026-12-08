//! [`super::PostOps`] → [`postprocess::PostOps`]: the one place that knows which RustMaps sub-options
//! the post-ops honour. The translator calls each converter to decide support, and [`ops`] calls the
//! same converters to build the run's ops, so validation and conversion cannot disagree.

use std::path::{Path, PathBuf};

use crate::postprocess::{self, ops::CUSTOM_DEFAULT_MARGIN, Strength};

use super::post::{BlockedPrefab, CustomPrefabSwap, Flatten, PostOps, Resolution, Thinning};
use super::Context;

/// Why a member cannot be applied.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unsupported {
    /// This member of the op's own object.
    Member(&'static str),
    /// The monument entry's `type`, which names no single known prefab.
    Type,
}

pub type Converted<T> = Result<T, Unsupported>;

/// The prefab path substring a monument type anchors on. Types sharing a display name, or with no
/// captured prefab, have none — see `prefabs`.
pub fn target(monument: &str) -> Converted<String> {
    match super::prefabs::blocking(monument) {
        [entry] => Ok(entry.to_string()),
        _ => Err(Unsupported::Type),
    }
}

/// `percent` null is 100. 0 removes only `children`, pieces inside a prefab that a `.map` cannot
/// address — the same refusal `postprocess::parse` makes.
fn share(percent: Option<i32>, children: bool) -> Converted<u8> {
    if children {
        return Err(Unsupported::Member("children"));
    }
    match percent {
        None => Ok(100),
        Some(p @ 1..=100) => Ok(p as u8),
        Some(_) => Err(Unsupported::Member("percent")),
    }
}

pub fn remove(b: &BlockedPrefab) -> Converted<postprocess::Remove> {
    Ok(postprocess::Remove { name: b.name.to_lowercase(), percent: share(b.percent, !b.children.is_empty())? })
}

pub fn thin(t: &Thinning) -> Converted<postprocess::Thin> {
    // An empty name is a substring of every prefab.
    if t.name.is_empty() {
        return Err(Unsupported::Member("name"));
    }
    Ok(postprocess::Thin {
        around: target(&t.monument)?,
        name: t.name.to_lowercase(),
        percent: share(t.percent, !t.children.is_empty())?,
        distance: t.distance,
    })
}

pub fn flatten(f: &Flatten) -> Converted<postprocess::Flatten> {
    if f.scope != "FromMonument" {
        return Err(Unsupported::Member("scope"));
    }
    Ok(postprocess::Flatten {
        target: target(&f.monument)?,
        distance: f.distance,
        strength: Strength::parse(&f.strength).ok_or(Unsupported::Member("strength"))?,
    })
}

/// `id` names `<MAPX_CUSTOM_PREFABS>/<id>.map`, a RustEdit map holding the stock monument. A plain
/// file stem only, since the id arrives over the API.
pub fn custom_prefab(c: &CustomPrefabSwap, dir: Option<&Path>) -> Converted<postprocess::CustomPrefab> {
    let stem_ok = !c.id.is_empty()
        && !c.id.starts_with('.')
        && c.id.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'));
    let map = dir.filter(|_| stem_ok).map(|d| d.join(format!("{}.map", c.id)));
    let map: PathBuf = map.filter(|m| m.is_file()).ok_or(Unsupported::Member("id"))?;
    Ok(postprocess::CustomPrefab { target: target(&c.monument)?, map, margin: CUSTOM_DEFAULT_MARGIN })
}

pub fn resolution(r: Resolution) -> postprocess::Resolution {
    match r {
        Resolution::Full => postprocess::Resolution::Full,
        Resolution::Half => postprocess::Resolution::Half,
        Resolution::Quarter => postprocess::Resolution::Quarter,
        Resolution::Eighth => postprocess::Resolution::Eighth,
    }
}

/// The run's ops. `seed` drives every percent selection. Errors only for a plan the translator did
/// not accept, which `plan` never returns.
pub fn ops(post: &PostOps, seed: u32, ctx: &Context) -> Result<postprocess::PostOps, String> {
    fn all<A, B>(items: &[A], f: impl Fn(&A) -> Converted<B>) -> Result<Vec<B>, String> {
        items.iter().map(|i| f(i).map_err(|e| format!("unsupported post-op slipped past the translator: {e:?}"))).collect()
    }
    Ok(postprocess::PostOps {
        seed,
        remove: all(&post.blocklist, remove)?,
        thin: all(&post.thinning, thin)?,
        custom: all(&post.custom_prefabs, |c| custom_prefab(c, ctx.custom_prefabs.as_deref()))?,
        flatten: all(&post.flatten, flatten)?,
        heightmap: resolution(post.heightmap_resolution),
        splatmap: resolution(post.splatmap_resolution),
    })
}
