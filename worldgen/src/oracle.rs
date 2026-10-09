//! Scoring the port against what the game recorded. Nothing in generation depends on this.

pub mod bits;
pub mod freshness;
pub(crate) mod procobj_reader;
pub mod rays;
pub mod spawndump;
pub mod traceaudit;
pub mod verify;
