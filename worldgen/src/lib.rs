//! Rust's worldgen, outside the game. See README.md.
//!
//! The port is a library so the CLI is one consumer rather than the only one — a generation loop
//! that answers a query without writing a whole map needs the stages callable directly.

// Both lints fire on transcriptions, where the flagged spelling is the load-bearing one: decimal
// literals are copied at full precision from the game and the disassembly, and `!(a > b)` routes
// NaN the way the C# does. See stagekit/monument/checkplacement.rs for the NaN case worked through.
#![allow(clippy::excessive_precision, clippy::neg_cmp_op_on_partial_ord)]
// Transcription shape, kept so a body can be diffed against its ILSpy source: C# signatures and
// out-param tuples, index loops over several arrays in lockstep, boolean chains and branches as
// the game spells them, and hand-written float bounds whose comparison order is the C#'s.
#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::needless_range_loop,
    clippy::nonminimal_bool,
    clippy::if_same_then_else,
    clippy::manual_range_contains
)]

// Only under the feature — see `runtime::mem` for why this is not always on.
#[cfg(feature = "memprofile")]
#[global_allocator]
static ALLOCATOR: runtime::mem::Tracking = runtime::mem::Tracking;

// Layered bottom to top; a group uses only the groups above it in this list.
pub mod math;
pub mod runtime;
pub mod unity;
pub mod formats;
pub mod custom;
pub mod rustmapgen;
pub mod terrain;
pub mod prefab;
pub mod stagekit;
pub mod stages;
pub mod pipeline;
pub mod postprocess;
pub mod search;
#[cfg(feature = "oracle")]
pub mod oracle;

#[cfg(test)]
mod testkit;
