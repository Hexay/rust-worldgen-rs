//! The two `OBB` operations this stage needs that the sibling did not.
//!
//! Everything else — `OBB.Transform`, `ToBounds`, `Intersects`, `GetPoint` — is reused from
//! [`crate::unity::obb`] and [`crate::unity::gjk`] rather than respelled.

use crate::unity::gjk::Obb;
use crate::unity::quat::Quat;
use crate::unity::obb::{intersects, obb_from_size};
use crate::unity::Vec3;

use crate::stagekit::dungeon::grid_dump::Volume;

/// `DungeonVolume.GetBounds(position, rotation)` — the two-argument overload, without the extrude
/// the sibling stage uses.
///
/// ```csharp
/// position += rotation * (transform.localRotation * bounds.center + transform.localPosition);
/// return new OBB(position, bounds.size, rotation * transform.localRotation);
/// ```
///
/// Note the third `OBB` constructor: it takes a **size** and halves it, and takes the position
/// verbatim — the bounds centre has already been folded into `position` above.
pub(crate) fn volume_bounds(volume: &Volume, position: Vec3, rotation: Quat) -> Obb {
    let offset = volume.local_rotation.rotate(volume.center) + volume.local_position;
    obb_from_size(
        position + rotation.rotate(offset),
        volume.size,
        rotation.mul(volume.local_rotation),
    )
}

/// `OBB.Intersects2D(OBB target)`:
///
/// ```csharp
/// target.position.y = position.y;
/// return Intersects(target);
/// ```
///
/// `target` is a **struct passed by value**, so the caller's box is untouched — and only `position.y`
/// moves. The extents, the rotation and the cached axes all keep their 3-D values, which is why this
/// is not the same as projecting both boxes onto the XZ plane: a box tilted about x or z still
/// separates on its own y axis.
pub(crate) fn intersects_2d(a: &Obb, target: &Obb) -> bool {
    let mut flattened = *target;
    flattened.position.y = a.position.y;
    intersects(a, &flattened)
}
