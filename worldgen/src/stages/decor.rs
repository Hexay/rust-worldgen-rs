//! The `PlaceDecor*` stages. Classes deriving from them but named otherwise — `PlaceJungleVines`,
//! `PlaceWaterTreatmentPipes` — stay top-level in `stages/` and call into these.

pub(crate) mod roadside;
pub(crate) mod uniform;
pub(crate) mod valuenoise;
pub(crate) mod whitenoise;
