//! Spatial delivery behaviours compiled onto each shot: AoE, chain,
//! ricochet, split-on-impact.
//!
//! `evaluate_grid` bakes a flat, copyable [`DeliverySpec`] onto every
//! `CompiledShot`. Firing and hit resolution only *read* it; nothing re-walks
//! the grid. All math here is pure (plain `f32` tuples, no engine types) and is
//! measured on the flat simulation plane. Rendering lifts effects to body height.

/// Children of a split inherit `generation + 1`; past this they never split.
pub const MAX_GENERATION: u8 = 2;
/// Each split child carries this fraction of the parent's force.
pub const CHILD_FORCE_FRACTION: f32 = 0.5;
/// Each chain jump carries this fraction of the previous hit's force.
pub const CHAIN_FORCE_FRACTION: f32 = 0.8;

pub const MAX_RICOCHETS: u8 = 6;
pub const MAX_CHAINS: u8 = 4;
pub const MAX_SPLIT: u8 = 6;
pub const MAX_BLAST_RADIUS_M: f32 = 8.0;

/// Flat behaviour payload carried by a shot (and by everything it spawns).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DeliverySpec {
    /// > 0 triggers an area blast on impact (metres).
    pub blast_radius: f32,
    /// Force multiplier at the blast edge (1.0 at the centre).
    pub aoe_falloff: f32,
    /// Bounces off terrain, and off targets that deflect the hit.
    pub ricochets: u8,
    /// Jumps to the nearest not-yet-hit target in range.
    pub chains: u8,
    pub chain_range: f32,
    /// Child projectiles spawned on impact.
    pub split_on_impact: u8,
    pub split_angle_rad: f32,
    /// Recursion guard: 0 = primary shot.
    pub generation: u8,
}

impl DeliverySpec {
    pub fn is_plain(&self) -> bool {
        self.blast_radius <= 0.0
            && self.ricochets == 0
            && self.chains == 0
            && self.split_on_impact == 0
    }

    /// Enforce the hard caps (applied after every module and every merge).
    pub fn clamped(mut self) -> Self {
        self.ricochets = self.ricochets.min(MAX_RICOCHETS);
        self.chains = self.chains.min(MAX_CHAINS);
        self.split_on_impact = self.split_on_impact.min(MAX_SPLIT);
        self.blast_radius = self.blast_radius.min(MAX_BLAST_RADIUS_M);
        self
    }

    /// Convergence merge: counts add, radii take the max.
    pub fn merge(self, o: Self) -> Self {
        Self {
            blast_radius: self.blast_radius.max(o.blast_radius),
            aoe_falloff: self.aoe_falloff.max(o.aoe_falloff),
            ricochets: self.ricochets.saturating_add(o.ricochets),
            chains: self.chains.saturating_add(o.chains),
            chain_range: self.chain_range.max(o.chain_range),
            split_on_impact: self.split_on_impact.saturating_add(o.split_on_impact),
            split_angle_rad: self.split_angle_rad.max(o.split_angle_rad),
            generation: self.generation.max(o.generation),
        }
        .clamped()
    }

    /// The spec a split child inherits, or `None` once the generation cap is hit.
    /// Children keep blast and ricochet, never chain, and split one fewer.
    pub fn child(&self) -> Option<Self> {
        if self.split_on_impact == 0 || self.generation >= MAX_GENERATION {
            return None;
        }
        Some(Self {
            chains: 0,
            chain_range: 0.0,
            split_on_impact: self.split_on_impact.saturating_sub(1),
            generation: self.generation + 1,
            ..*self
        })
    }

    /// The spec a chain jump carries onward.
    pub fn after_chain(&self) -> Self {
        Self {
            chains: self.chains.saturating_sub(1),
            split_on_impact: 0,
            ..*self
        }
    }

    /// What a splash victim receives: nothing spatial (no recursive blasts/chains).
    pub fn splash() -> Self {
        Self::default()
    }
}

/// Angular offsets (radians) for `n` children fanned across `spread`.
pub fn split_angles(n: u8, spread: f32) -> Vec<f32> {
    match n {
        0 => vec![],
        1 => vec![0.0],
        _ => (0..n)
            .map(|i| -spread / 2.0 + spread * i as f32 / (n - 1) as f32)
            .collect(),
    }
}

/// Blast force multiplier at `distance` (None = outside the radius).
pub fn aoe_scale(radius: f32, falloff: f32, distance: f32) -> Option<f32> {
    if radius <= 0.0 || distance > radius {
        return None;
    }
    Some(1.0 - (1.0 - falloff) * (distance / radius))
}

/// Nearest candidate within `range` of `from` that is not in `exclude`.
pub fn pick_chain_target<T: PartialEq + Copy>(
    from: (f32, f32),
    range: f32,
    candidates: impl IntoIterator<Item = (T, (f32, f32))>,
    exclude: &[T],
) -> Option<T> {
    let mut best: Option<(T, f32)> = None;
    for (id, (x, y)) in candidates {
        if exclude.contains(&id) {
            continue;
        }
        let d = ((x - from.0).powi(2) + (y - from.1).powi(2)).sqrt();
        if d <= range && best.is_none_or(|(_, bd)| d < bd) {
            best = Some((id, d));
        }
    }
    best.map(|(id, _)| id)
}

/// Reflect velocity `v` off a surface with unit normal `n`.
pub fn reflect(v: (f32, f32), n: (f32, f32)) -> (f32, f32) {
    let dot = v.0 * n.0 + v.1 * n.1;
    (v.0 - 2.0 * dot * n.0, v.1 - 2.0 * dot * n.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> DeliverySpec {
        DeliverySpec {
            split_on_impact: 3,
            split_angle_rad: 0.9,
            chains: 2,
            chain_range: 8.0,
            ..Default::default()
        }
    }

    #[test]
    fn split_recursion_is_capped_at_max_generation() {
        let mut total = 0;
        let mut frontier = vec![spec()];
        for _ in 0..10 {
            let mut next = vec![];
            for s in &frontier {
                if let Some(c) = s.child() {
                    for _ in 0..s.split_on_impact {
                        next.push(c);
                    }
                }
            }
            total += next.len();
            frontier = next;
        }
        // 3 children (gen 1, split 2) + 3*2 grandchildren (gen 2, never split) = 9.
        assert_eq!(total, 9);
        assert!(frontier.is_empty(), "recursion terminated");
    }

    #[test]
    fn children_never_chain_and_keep_blast() {
        let s = DeliverySpec {
            blast_radius: 2.0,
            ..spec()
        };
        let c = s.child().unwrap();
        assert_eq!((c.chains, c.generation, c.split_on_impact), (0, 1, 2));
        assert_eq!(c.blast_radius, 2.0);
    }

    #[test]
    fn merge_sums_counts_takes_max_radius_and_caps() {
        let a = DeliverySpec {
            ricochets: 4,
            chains: 3,
            blast_radius: 2.0,
            chain_range: 6.0,
            ..Default::default()
        };
        let b = DeliverySpec {
            ricochets: 4,
            chains: 3,
            blast_radius: 5.0,
            chain_range: 8.0,
            ..Default::default()
        };
        let m = a.merge(b);
        assert_eq!((m.ricochets, m.chains), (MAX_RICOCHETS, MAX_CHAINS));
        assert_eq!((m.blast_radius, m.chain_range), (5.0, 8.0));
    }

    #[test]
    fn aoe_falloff_and_radius() {
        assert_eq!(aoe_scale(4.0, 0.5, 0.0), Some(1.0));
        assert_eq!(aoe_scale(4.0, 0.5, 4.0), Some(0.5));
        assert_eq!(aoe_scale(4.0, 0.5, 4.01), None);
        assert_eq!(aoe_scale(0.0, 0.5, 0.0), None);
    }

    #[test]
    fn chain_picks_nearest_unhit_in_range() {
        let c = [(1u32, (3.0, 0.0)), (2, (1.0, 0.0)), (3, (20.0, 0.0))];
        assert_eq!(pick_chain_target((0.0, 0.0), 8.0, c, &[]), Some(2));
        assert_eq!(pick_chain_target((0.0, 0.0), 8.0, c, &[2]), Some(1));
        assert_eq!(
            pick_chain_target((0.0, 0.0), 8.0, c, &[1, 2]),
            None,
            "3 is out of range"
        );
    }

    #[test]
    fn split_angles_fan_symmetrically() {
        assert_eq!(split_angles(1, 0.9), vec![0.0]);
        let a = split_angles(3, 1.0);
        assert_eq!(a, vec![-0.5, 0.0, 0.5]);
    }

    #[test]
    fn reflect_off_wall() {
        assert_eq!(reflect((1.0, -1.0), (0.0, 1.0)), (1.0, 1.0));
    }
}
