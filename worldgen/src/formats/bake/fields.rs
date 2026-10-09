//! The bakes' `[x, y, z]` and `[x, y, z, w]` arrays, shared by every reader in [`crate::formats::bake`].

use crate::formats::json::Value;
use crate::unity::quat::{quat, Quat};
use crate::unity::{v3, Vec3};

fn component(v: Option<&Value>, i: usize, missing: f32) -> f32 {
    v.map(Value::array).unwrap_or_default().get(i).and_then(Value::f32).unwrap_or(missing)
}

/// A missing component reads as 0.
pub fn vec3(v: Option<&Value>) -> Vec3 {
    v3(component(v, 0, 0.0), component(v, 1, 0.0), component(v, 2, 0.0))
}

/// Unity's `m_LocalRotation` order. A missing `w` is the identity's 1, never a zero quaternion.
pub(crate) fn rotation(v: Option<&Value>) -> Quat {
    quat(component(v, 0, 0.0), component(v, 1, 0.0), component(v, 2, 0.0), component(v, 3, 1.0))
}
