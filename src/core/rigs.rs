//! Reference wirings for each beat of the 15-minute loop.
//!
//! Used by the loop tests and the scripted smoke run, and handy as examples.
//! Grid coordinates: x to the right, y downward.

use super::frame::FrameKind;
use super::grid::{CardinalDir::*, ChassisGrid, ModuleKind as M, MuzzleKind};

const WELD: M = M::MuzzleEmitter(MuzzleKind::ArcWelder);
const LNCH: M = M::MuzzleEmitter(MuzzleKind::KineticLauncher);

/// Step 2: Core -> Thermal Valve -> Arc Welder. 85 total force (50 thermal),
/// 18 pressure: clean on a regulated frame, pure yield on timber.
pub fn welder() -> ChassisGrid {
    ChassisGrid::new(FrameKind::Regulated)
        .with(0, 1, M::PowerCore, East)
        .with(1, 1, M::ThermalValve, East)
        .with(2, 1, WELD, East)
}

/// Step 2: Core -> Chem Overclocker -> Thermal Valve -> Arc Welder. 135 force
/// vaporizes timber (ceiling 100); 37.5 pressure triggers a lockout after the shot.
pub fn overkill() -> ChassisGrid {
    ChassisGrid::new(FrameKind::Regulated)
        .with(0, 1, M::PowerCore, East)
        .with(1, 1, M::ChemOverclocker, East)
        .with(2, 1, M::ThermalValve, South)
        .with(2, 2, WELD, South)
}

/// Step 3: Core -> Kinetic Amp -> Thermal Valve -> Arc Welder. 125 force mines
/// iron (65-200) and bites golem armor (60); 30.35 pressure stays under 35.
pub fn breaker() -> ChassisGrid {
    ChassisGrid::new(FrameKind::Regulated)
        .with(0, 1, M::PowerCore, East)
        .with(1, 1, M::KineticAmp, East)
        .with(2, 1, M::ThermalValve, South)
        .with(2, 2, WELD, South)
}

/// Step 4: split-and-converge bomb in the 4x4 volatile frame.
///
/// ```text
///   CORE v   KAMP >   COND v   .
///   CHEM >   SPLT     CHEM >   LNCH     <- both branches re-enter CHEM(2,1) from
///   .        THRM >   COND ^   .           opposite sides on the same step, turn
///   .        .        .        .           East together and MERGE into the launcher
/// ```
/// One 410-force shot (>= a golem's 400 HP) and ~180 net chassis damage: detonates.
pub fn convergence_bomb() -> ChassisGrid {
    ChassisGrid::new(FrameKind::Volatile)
        .with(0, 0, M::PowerCore, South)
        .with(0, 1, M::ChemOverclocker, East)
        .with(1, 1, M::TSplitter, East)
        .with(1, 0, M::KineticAmp, East)
        .with(2, 0, M::Conduit, South)
        .with(1, 2, M::ThermalValve, East)
        .with(2, 2, M::Conduit, North)
        .with(2, 1, M::ChemOverclocker, East)
        .with(3, 1, LNCH, East)
}

/// Step 5: regulated Kinetic Amp circuit for an extractor. 90 force sits inside
/// iron's 65-200 window; the regulator keeps pressure at 4.5.
pub fn extractor_circuit() -> ChassisGrid {
    ChassisGrid::new(FrameKind::Regulated)
        .with(1, 0, M::PowerCore, South)
        .with(1, 1, M::KineticAmp, South)
        .with(1, 2, M::RegulatorValve, East)
        .with(2, 2, WELD, South)
}
