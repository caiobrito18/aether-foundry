//! Workbench telemetry: one status badge summarizing a compiled tool.

use super::force::{HitOutcome, MaterialResistance};
use super::frame::{FrameKind, FrameState};
use super::grid::CompiledTool;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusBadge {
    /// Volatile frame: the next pull destroys it.
    DetonationCritical,
    /// Regulated frame: the next pull triggers a thermal lockout.
    LockoutRisk,
    /// Nothing reaches a muzzle.
    NoOutput,
    /// Against the reference target: below its threshold.
    Deflect,
    /// Against the reference target: inside its yield window.
    OptimalYield,
    /// Against the reference target: above its vaporization ceiling.
    OverkillSlag,
}

impl StatusBadge {
    pub fn label(self) -> &'static str {
        match self {
            StatusBadge::DetonationCritical => "DETONATION CRITICAL",
            StatusBadge::LockoutRisk => "LOCKOUT RISK",
            StatusBadge::NoOutput => "NO OUTPUT",
            StatusBadge::Deflect => "DEFLECT",
            StatusBadge::OptimalYield => "OPTIMAL YIELD",
            StatusBadge::OverkillSlag => "OVERKILL SLAG",
        }
    }
}

/// Frame danger outranks target fit: a detonation warning matters more than yield.
/// `target` is the material the player is aiming at or standing near.
pub fn status_badge(
    tool: &CompiledTool,
    frame: &FrameState,
    target: Option<&MaterialResistance>,
) -> StatusBadge {
    let net = tool.net_chassis_damage;
    match frame.kind {
        FrameKind::Volatile if net > 0.0 && net >= frame.hp => {
            return StatusBadge::DetonationCritical;
        }
        FrameKind::Regulated if net > 0.0 => return StatusBadge::LockoutRisk,
        _ => {}
    }
    let Some(peak) = tool.peak_shot() else {
        return StatusBadge::NoOutput;
    };
    let force = peak.force * frame.force_mult();
    match target.map(|t| t.classify(&force)) {
        Some(HitOutcome::Deflected) => StatusBadge::Deflect,
        Some(HitOutcome::OverkillSlag) => StatusBadge::OverkillSlag,
        Some(HitOutcome::PureYield) | None => StatusBadge::OptimalYield,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::economy::NodeKind;
    use crate::core::grid::{CardinalDir::*, ChassisGrid, ModuleKind, MuzzleKind, evaluate_grid};

    const WELD: ModuleKind = ModuleKind::MuzzleEmitter(MuzzleKind::ArcWelder);

    #[test]
    fn badges_by_target() {
        let g = ChassisGrid::new(FrameKind::Regulated)
            .with(0, 1, ModuleKind::PowerCore, East)
            .with(1, 1, ModuleKind::ThermalValve, East)
            .with(2, 1, WELD, East);
        let t = evaluate_grid(&g);
        let f = FrameState::new(FrameKind::Regulated);
        assert_eq!(
            status_badge(&t, &f, Some(&NodeKind::TimberTree.material())),
            StatusBadge::OptimalYield
        );
        assert_eq!(
            status_badge(&t, &f, Some(&NodeKind::LooseBranch.material())),
            StatusBadge::OverkillSlag
        );
        // 85 total vs Iron floor 65 -> inside window. A bare core (50) deflects.
        let bare = evaluate_grid(
            &ChassisGrid::new(FrameKind::Regulated)
                .with(0, 0, ModuleKind::PowerCore, East)
                .with(1, 0, WELD, East),
        );
        assert_eq!(
            status_badge(&bare, &f, Some(&NodeKind::IronVein.material())),
            StatusBadge::Deflect
        );
    }

    #[test]
    fn frame_danger_outranks_target() {
        let g = ChassisGrid::new(FrameKind::Regulated)
            .with(0, 1, ModuleKind::PowerCore, East)
            .with(1, 1, ModuleKind::ChemOverclocker, East)
            .with(2, 1, ModuleKind::ThermalValve, South)
            .with(2, 2, WELD, South);
        let t = evaluate_grid(&g);
        assert!(t.net_chassis_damage > 0.0);
        let f = FrameState::new(FrameKind::Regulated);
        assert_eq!(
            status_badge(&t, &f, Some(&NodeKind::TimberTree.material())),
            StatusBadge::LockoutRisk
        );

        let mut v = FrameState::new(FrameKind::Volatile);
        v.hp = 1.0;
        let vt = crate::core::grid::CompiledTool {
            net_chassis_damage: 1.0,
            ..t
        };
        assert_eq!(status_badge(&vt, &v, None), StatusBadge::DetonationCritical);
    }

    #[test]
    fn no_output_badge() {
        let t = evaluate_grid(&ChassisGrid::new(FrameKind::Regulated));
        assert_eq!(
            status_badge(&t, &FrameState::new(FrameKind::Regulated), None),
            StatusBadge::NoOutput
        );
    }
}
