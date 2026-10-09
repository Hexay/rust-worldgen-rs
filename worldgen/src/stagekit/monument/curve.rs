//! `AnimationCurve.Evaluate`, for the one curve `PlaceMonuments` reads —
//! `TargetCountWorldSizeMultiplier.Evaluate(World.Size)`, which scales `TargetCount` into the cap
//! `num3`.
//!
//! **Unity's evaluator is not ported.** Every curve in the corpus is a step function: its keyframes
//! carry `+Infinity` tangents, which the native evaluator reads as "hold the left value", or zero
//! tangents between equal values, where interpolation is a no-op. Both reduce to "take the last
//! keyframe at or before `t`", which is what [`evaluate`] does.
//!
//! That reduction is an assumption about the data, so [`is_step`] is the tripwire that says when it
//! stops holding — a keyframe with a finite non-zero tangent means a real Hermite evaluator has to
//! be written, in the Mono precision regime. Callers must report a false rather than ignore it: the
//! multiplier decides how many monuments a stage may place, so a wrong one truncates the whole
//! stage rather than nudging a position.

use crate::formats::json::Value;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Key {
    pub(crate) time: f32,
    pub(crate) value: f32,
    pub(crate) in_tangent: f32,
    pub(crate) out_tangent: f32,
}

/// The probe writes non-finite tangents as the strings `"Infinity"` / `"-Infinity"`, since JSON has
/// no literal for them — and those are exactly the values that make a curve a step function, so
/// dropping them would silently turn the tripwire off.
fn number(value: Option<&Value>) -> f32 {
    match value {
        Some(Value::String(text)) => match text.as_str() {
            "Infinity" => f32::INFINITY,
            "-Infinity" => f32::NEG_INFINITY,
            "NaN" => f32::NAN,
            other => other.parse().unwrap_or(0.0),
        },
        Some(value) => value.f32().unwrap_or(0.0),
        None => 0.0,
    }
}

pub(crate) fn read(curve: Option<&Value>) -> Vec<Key> {
    let Some(curve) = curve else { return Vec::new() };
    curve
        .array()
        .iter()
        .map(|key| Key {
            time: number(key.get("time")),
            value: number(key.get("value")),
            in_tangent: number(key.get("inTangent")),
            out_tangent: number(key.get("outTangent")),
        })
        .collect()
}

/// Whether every segment either holds its left value or spans two equal values — the condition
/// under which [`evaluate`] is exact without a Hermite spline.
///
/// **Either** endpoint tangent being infinite makes the segment constant, not both: Unity's
/// evaluator short-circuits on `IsInfinity(lhs.outTangent) || IsInfinity(rhs.inTangent)`. The
/// corpus relies on it — the step curves carry `outTangent 0` on the keyframe before the step and
/// `inTangent Infinity` on the step itself, so requiring both would misread every one of them as
/// needing interpolation.
pub(crate) fn is_step(keys: &[Key]) -> bool {
    keys.windows(2).all(|pair| {
        let (left, right) = (pair[0], pair[1]);
        !left.out_tangent.is_finite()
            || !right.in_tangent.is_finite()
            || (left.value == right.value && left.out_tangent == 0.0 && right.in_tangent == 0.0)
    })
}

/// The last keyframe at or before `t`, clamped to the first before the curve starts.
///
/// `preWrapMode`/`postWrapMode` are `ClampForever` on every curve in the corpus, which is what makes
/// the clamp at both ends right; a `Loop` or `PingPong` curve would need the wrap applied first.
pub(crate) fn evaluate(keys: &[Key], t: f32) -> f32 {
    match keys.iter().rfind(|key| key.time <= t) {
        Some(key) => key.value,
        None => keys.first().map(|key| key.value).unwrap_or(0.0),
    }
}

#[cfg(test)]
mod tests;
