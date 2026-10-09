//! Probe fields written as `{"bits": [u32, ...]}` — each float's exact bit pattern, so a value the
//! game computed crosses into the port without a decimal round trip.

use super::Value;
use crate::unity::quat::{quat, Quat};
use crate::unity::{v3, Vec3};

pub(crate) fn floats(record: &Value, key: &str, want: usize) -> Result<Vec<f32>, String> {
    let entry = record.get(key).ok_or_else(|| format!("record has no {key}"))?;
    let raw = entry
        .get("bits")
        .map(Value::array)
        .ok_or_else(|| format!("{key} has no bits array — the dump predates raw-bit output"))?;
    if raw.len() != want {
        return Err(format!("{key}.bits has {} entries, want {want}", raw.len()));
    }
    raw.iter()
        .map(|v| {
            v.i64()
                .ok_or_else(|| format!("{key}.bits holds a non-integer"))
                .map(|b| f32::from_bits(b as u32))
        })
        .collect()
}

pub(crate) fn vec3(record: &Value, key: &str) -> Result<Vec3, String> {
    let b = floats(record, key, 3)?;
    Ok(v3(b[0], b[1], b[2]))
}

pub(crate) fn quaternion(record: &Value, key: &str) -> Result<Quat, String> {
    let b = floats(record, key, 4)?;
    Ok(quat(b[0], b[1], b[2], b[3]))
}
