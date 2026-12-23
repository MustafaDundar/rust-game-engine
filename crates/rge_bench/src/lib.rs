//! Scenes and measuring for RGE's benchmarks. `docs/benchmarks.md` explains how
//! to run them; `tools/godot_bench` holds the same scenes for Godot.
//!
//! Tests can build the scenes at any size and hold [`rge_core::Counters`] to a
//! limit: unlike timings, counters are the same on every machine.

mod measure;
pub mod scenes;

pub use measure::{Bench, Options, Row, Samples, table};
