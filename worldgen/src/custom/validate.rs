//! The validator: every member set away from vanilla that this build cannot honour, by JSON pointer.
//! It is the translator's leftover list — see `translate` for why they are one pass.

use super::schema::CustomMapSettings;

#[derive(Clone, Debug, PartialEq)]
pub enum PlanError {
    /// Not a `CustomMapSettings`: bad JSON, a wrong type, an unknown member, an out-of-range value.
    Invalid(String),
    /// Valid, but these members (JSON pointers) are not supported yet.
    Unsupported(Vec<String>),
}

impl std::fmt::Display for PlanError {
    /// The `unsupported custom setting: …` line is the CLI contract — see docs/guides/CUSTOM-GENERATOR.md.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanError::Invalid(message) => write!(f, "invalid custom settings: {message}"),
            PlanError::Unsupported(paths) => write!(f, "unsupported custom setting: {}", paths.join(", ")),
        }
    }
}

pub fn validate(settings: &CustomMapSettings, ctx: &super::Context) -> Result<(), PlanError> {
    let unsupported = super::translate::translate(settings, ctx).unsupported;
    if unsupported.is_empty() {
        Ok(())
    } else {
        Err(PlanError::Unsupported(unsupported))
    }
}
