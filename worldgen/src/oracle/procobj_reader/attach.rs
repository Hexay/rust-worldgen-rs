//! Joining the separately-dumped `procobj-*.bin` records onto their objects.

use super::Hits;
#[cfg(test)]
use super::Scales;
use crate::unity::physx::Object;

/// Fills in [`Object::exact_scale`] from a scale dump, matching on index.
///
/// An empty `scales` leaves every object untouched, which is a capture predating the scale dump
/// and not an error — but a **non-empty** dump that does not cover every object is, because a partial fill
/// would score some objects on the exact scale and the rest on the readback and report the average
/// as one number.
#[cfg(test)]
pub(crate) fn attach_scales(objects: &mut [Object], scales: &[Scales]) -> Result<(), String> {
    if scales.is_empty() {
        return Ok(());
    }
    for object in objects.iter_mut() {
        let found = scales.iter().find(|s| s.index == object.index).ok_or_else(|| {
            format!("procobj-scales.bin covers {} objects but not index {}", scales.len(), object.index)
        })?;
        object.exact_scale = Some(found.world());
    }
    Ok(())
}

/// Pairs the two files by object index, which is the only key they share.
///
/// An unpaired record on either side means the two files came from different runs — the probe
/// writes both from the same prefix of the same loop, so a gap cannot happen within one capture.
pub(crate) fn pair(objects: Vec<Object>, hits: Vec<Hits>) -> Result<Vec<(Object, Hits)>, String> {
    if objects.len() != hits.len() {
        return Err(format!(
            "{} mesh records against {} hit blocks — the two files are from different runs",
            objects.len(),
            hits.len()
        ));
    }
    objects
        .into_iter()
        .zip(hits)
        .map(|(object, hits)| {
            if object.index != hits.index {
                return Err(format!("mesh {} paired with hits {}", object.index, hits.index));
            }
            Ok((object, hits))
        })
        .collect()
}
