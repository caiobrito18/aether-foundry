//! Engine-agnostic simulation core for Aether-Foundry.
//!
//! Everything here is pure, deterministic Rust with no Bevy dependency so the
//! rules from the design doc can be unit-tested in isolation:
//! * [`force`] — unified force channels, materials, overkill yield (GDD §3)
//! * [`grid`]  — chassis grid, tiles, compile-on-edit packet routing (GDD §4)
//! * [`frame`] — frame archetypes, pressure, lockout/detonation, telemetry (GDD §4–6)

pub mod force;
pub mod frame;
pub mod grid;
