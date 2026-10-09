use crate::formats::json::Value;
use crate::unity::quat::{quat, Quat};
use crate::unity::{v3, Vec3};

pub(super) fn vec3(entry: &Value, key: &str) -> Result<Vec3, String> {
    let value = entry.get(key).ok_or_else(|| format!("missing {key}"))?;
    let parts = value.vec3().ok_or_else(|| format!("{key} is not a vector"))?;
    Ok(v3(parts[0], parts[1], parts[2]))
}

/// `{"x":..,"y":..,"z":..,"w":..}` from the env-volume dump, `[x, y, z, w]` from `FieldWalker` in
/// `decor.json`. Both spellings reach this module, so both are read.
pub(super) fn quaternion(entry: &Value, key: &str) -> Result<Quat, String> {
    let value = entry.get(key).ok_or_else(|| format!("missing {key}"))?;
    if let Value::Array(items) = value {
        if items.len() < 4 {
            return Err(format!("{key} has {} components, not 4", items.len()));
        }
        let at = |i: usize| items[i].f32().ok_or_else(|| format!("{key}[{i}] is not a float"));
        return Ok(quat(at(0)?, at(1)?, at(2)?, at(3)?));
    }
    let component = |name: &str| {
        value.get(name).and_then(Value::f32).ok_or_else(|| format!("{key}.{name} is not a float"))
    };
    Ok(quat(component("x")?, component("y")?, component("z")?, component("w")?))
}
