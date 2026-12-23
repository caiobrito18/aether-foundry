//! Deterministic chunked world beyond the hand-placed clearing.
//!
//! The world is a grid of `CHUNK_M` chunks. Chunks whose centre lies within
//! `AUTHORED_RADIUS_M` of the origin are the hand-placed MVP clearing
//! ([`origin`]): procedural generation never touches them, so the bootstrap
//! and the scripted verification run never change. Further out, chunk
//! contents come from [`chunk_plan`], a pure function of `(seed, coord)`:
//!
//! * **Mid ring:** timber groves, iron veins, golem patrols, mite packs.
//! * **Outer ring:** high-floor Aether Crystal, Shield Wardens, mites, sappers.
//!
//! The game streams a window of chunks around the player *and around every
//! deployed machine* ([`active_chunks`]), so an extractor's chunk never unloads.

use std::collections::BTreeSet;

use super::bestiary::EnemyKind;
use super::economy::NodeKind;

pub const CHUNK_M: f32 = 64.0;
/// Half-size of the whole world (it is walled at +/- this).
pub const WORLD_HALF_M: f32 = 1024.0;
/// Chunks whose centre is within this radius are the hand-placed clearing.
pub const AUTHORED_RADIUS_M: f32 = 160.0;
/// Beyond this radius: the outer ring.
pub const OUTER_RING_M: f32 = 520.0;
/// Streaming window half-width, in chunks (2 = 5x5).
pub const STREAM_RADIUS: i32 = 2;
/// Spawned things keep this far from chunk edges and from each other.
const EDGE_INSET_M: f32 = 4.0;
const MIN_SPACING_M: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChunkCoord {
    pub x: i32,
    pub y: i32,
}

impl ChunkCoord {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub fn of(pos_m: (f32, f32)) -> Self {
        Self::new(
            (pos_m.0 / CHUNK_M).floor() as i32,
            (pos_m.1 / CHUNK_M).floor() as i32,
        )
    }

    pub fn min_m(self) -> (f32, f32) {
        (self.x as f32 * CHUNK_M, self.y as f32 * CHUNK_M)
    }

    pub fn center_m(self) -> (f32, f32) {
        let (x, y) = self.min_m();
        (x + CHUNK_M / 2.0, y + CHUNK_M / 2.0)
    }

    pub fn distance_from_origin_m(self) -> f32 {
        let (x, y) = self.center_m();
        (x * x + y * y).sqrt()
    }

    /// Inside the walled world?
    pub fn in_world(self) -> bool {
        let max = (WORLD_HALF_M / CHUNK_M) as i32;
        (-max..max).contains(&self.x) && (-max..max).contains(&self.y)
    }

    pub fn chebyshev(self, o: Self) -> i32 {
        (self.x - o.x).abs().max((self.y - o.y).abs())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Biome {
    /// The hand-placed clearing: never generated.
    Origin,
    MidRing,
    OuterRing,
}

pub fn biome_of(c: ChunkCoord) -> Biome {
    let d = c.distance_from_origin_m();
    if d < AUTHORED_RADIUS_M {
        Biome::Origin
    } else if d < OUTER_RING_M {
        Biome::MidRing
    } else {
        Biome::OuterRing
    }
}

/// Everything a chunk spawns (positions in world metres).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChunkPlan {
    pub nodes: Vec<(NodeKind, (f32, f32))>,
    pub boulders: Vec<((f32, f32), f32)>,
    pub enemies: Vec<(EnemyKind, (f32, f32))>,
}

/// splitmix64: tiny, fast, good enough for placement.
struct Rng(u64);

impl Rng {
    fn new(seed: u64, c: ChunkCoord) -> Self {
        let h = seed
            ^ (c.x as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (c.y as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
        Self(h)
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn f(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f()
    }
    fn count(&mut self, lo: u32, hi: u32) -> u32 {
        lo + (self.next() % (hi - lo + 1) as u64) as u32
    }
    fn chance(&mut self, p: f32) -> bool {
        self.f() < p
    }
}

struct Placer {
    min: (f32, f32),
    taken: Vec<(f32, f32)>,
}

impl Placer {
    /// A free spot in the chunk, or None after a few tries.
    fn spot(&mut self, rng: &mut Rng, near: Option<((f32, f32), f32)>) -> Option<(f32, f32)> {
        for _ in 0..24 {
            let p = match near {
                Some((c, r)) => (c.0 + rng.range(-r, r), c.1 + rng.range(-r, r)),
                None => (
                    self.min.0 + rng.range(EDGE_INSET_M, CHUNK_M - EDGE_INSET_M),
                    self.min.1 + rng.range(EDGE_INSET_M, CHUNK_M - EDGE_INSET_M),
                ),
            };
            let inside = p.0 >= self.min.0 + EDGE_INSET_M
                && p.0 <= self.min.0 + CHUNK_M - EDGE_INSET_M
                && p.1 >= self.min.1 + EDGE_INSET_M
                && p.1 <= self.min.1 + CHUNK_M - EDGE_INSET_M;
            let clear = self
                .taken
                .iter()
                .all(|t| ((t.0 - p.0).powi(2) + (t.1 - p.1).powi(2)).sqrt() >= MIN_SPACING_M);
            if inside && clear {
                self.taken.push(p);
                return Some(p);
            }
        }
        None
    }
}

/// Deterministic contents of one chunk. Origin chunks are authored: empty plan.
pub fn chunk_plan(seed: u64, c: ChunkCoord) -> ChunkPlan {
    let biome = biome_of(c);
    let mut plan = ChunkPlan::default();
    if biome == Biome::Origin || !c.in_world() {
        return plan;
    }
    let mut rng = Rng::new(seed, c);
    let mut place = Placer {
        min: c.min_m(),
        taken: vec![],
    };

    let nodes = |plan: &mut ChunkPlan,
                 rng: &mut Rng,
                 place: &mut Placer,
                 kind: NodeKind,
                 n: u32,
                 cluster: bool| {
        let centre = if cluster { place.spot(rng, None) } else { None };
        for _ in 0..n {
            if let Some(p) = place.spot(rng, centre.map(|c| (c, 9.0))) {
                plan.nodes.push((kind, p));
            }
        }
    };
    match biome {
        Biome::MidRing => {
            if rng.chance(0.45) {
                let n = rng.count(4, 8);
                nodes(
                    &mut plan,
                    &mut rng,
                    &mut place,
                    NodeKind::TimberTree,
                    n,
                    true,
                );
            }
            let n = rng.count(0, 3);
            nodes(
                &mut plan,
                &mut rng,
                &mut place,
                NodeKind::IronVein,
                n,
                false,
            );
            let n = rng.count(0, 3);
            nodes(
                &mut plan,
                &mut rng,
                &mut place,
                NodeKind::LooseBranch,
                n,
                false,
            );
        }
        _ => {
            let n = rng.count(1, 3);
            nodes(
                &mut plan,
                &mut rng,
                &mut place,
                NodeKind::AetherCrystal,
                n,
                true,
            );
            let n = rng.count(0, 2);
            nodes(
                &mut plan,
                &mut rng,
                &mut place,
                NodeKind::IronVein,
                n,
                false,
            );
        }
    }
    for _ in 0..rng.count(if biome == Biome::OuterRing { 1 } else { 0 }, 3) {
        let r = rng.range(1.8, 4.0);
        if let Some(p) = place.spot(&mut rng, None) {
            plan.boulders.push((p, r));
        }
    }

    let group =
        |plan: &mut ChunkPlan, rng: &mut Rng, place: &mut Placer, kind: EnemyKind, n: u32| {
            if let Some(c) = place.spot(rng, None) {
                for i in 0..n {
                    let a = i as f32 * 2.399;
                    plan.enemies.push((
                        kind,
                        (
                            c.0 + a.cos() * 1.5 * (i as f32).sqrt(),
                            c.1 + a.sin() * 1.5 * (i as f32).sqrt(),
                        ),
                    ));
                }
            }
        };
    match biome {
        Biome::MidRing => {
            if rng.chance(0.3) {
                let n = rng.count(1, 2);
                group(&mut plan, &mut rng, &mut place, EnemyKind::ScrapGolem, n);
            }
            if rng.chance(0.25) {
                let n = rng.count(5, 8);
                group(&mut plan, &mut rng, &mut place, EnemyKind::SwarmMite, n);
            }
        }
        _ => {
            if rng.chance(0.25) {
                group(&mut plan, &mut rng, &mut place, EnemyKind::ShieldWarden, 1);
            }
            if rng.chance(0.3) {
                let n = rng.count(6, 9);
                group(&mut plan, &mut rng, &mut place, EnemyKind::SwarmMite, n);
            }
            if rng.chance(0.2) {
                let n = rng.count(1, 3);
                group(
                    &mut plan,
                    &mut rng,
                    &mut place,
                    EnemyKind::VolatileSapper,
                    n,
                );
            }
        }
    }
    plan
}

/// Chunks to keep loaded: a window around the player plus each anchor's
/// (deployed machine's) own chunk and its neighbours. Clamped to the world.
pub fn active_chunks(
    player_m: (f32, f32),
    anchors_m: &[(f32, f32)],
    radius: i32,
) -> BTreeSet<ChunkCoord> {
    let mut out = BTreeSet::new();
    let mut window = |c: ChunkCoord, r: i32| {
        for dy in -r..=r {
            for dx in -r..=r {
                let k = ChunkCoord::new(c.x + dx, c.y + dy);
                if k.in_world() {
                    out.insert(k);
                }
            }
        }
    };
    window(ChunkCoord::of(player_m), radius);
    for &a in anchors_m {
        window(ChunkCoord::of(a), 1);
    }
    out
}

/// The hand-placed MVP clearing (metres). Spawned once; never streamed out.
pub mod origin {
    pub const BEACON: (f32, f32) = (0.0, 0.0);
    pub const PLAYER_SPAWN: (f32, f32) = (0.0, -4.0);
    pub const BRANCHES: [(f32, f32); 12] = [
        (9.0, 3.0),
        (7.0, -8.0),
        (-6.0, 9.0),
        (-10.0, -4.0),
        (12.0, 10.0),
        (3.0, 13.0),
        (-13.0, 7.0),
        (-4.0, -12.0),
        (14.0, -3.0),
        (10.0, -12.0),
        (-12.0, -11.0),
        (0.0, -15.0),
    ];
    pub const TREES: [(f32, f32); 14] = [
        (-34.0, 8.0),
        (-38.0, 16.0),
        (-42.0, 2.0),
        (-46.0, 12.0),
        (-30.0, 20.0),
        (-50.0, 22.0),
        (-36.0, -6.0),
        (-54.0, 4.0),
        (-44.0, -10.0),
        (-58.0, 14.0),
        (-28.0, -2.0),
        (-40.0, 28.0),
        (-62.0, -2.0),
        (-52.0, -16.0),
    ];
    pub const VEINS: [(f32, f32); 8] = [
        (40.0, -4.0),
        (46.0, 6.0),
        (52.0, -10.0),
        (44.0, -18.0),
        (58.0, 2.0),
        (62.0, -16.0),
        (50.0, 16.0),
        (66.0, 8.0),
    ];
    pub const BOULDERS: [(f32, f32, f32); 9] = [
        (20.0, 22.0, 3.0),
        (24.0, -26.0, 2.5),
        (-22.0, -30.0, 3.5),
        (-20.0, 34.0, 2.0),
        (34.0, 30.0, 4.0),
        (78.0, -32.0, 3.0),
        (-70.0, 40.0, 4.5),
        (0.0, 48.0, 3.0),
        (88.0, 22.0, 2.5),
    ];
    pub const ROAMING_GOLEMS: [(f32, f32); 3] = [(95.0, 30.0), (70.0, -60.0), (-90.0, -70.0)];
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::economy::destruction_yield;

    const SEED: u64 = 0xAE7E_F0D2;

    fn ring(lo: f32, hi: f32) -> Vec<ChunkCoord> {
        let n = (WORLD_HALF_M / CHUNK_M) as i32;
        (-n..n)
            .flat_map(|x| (-n..n).map(move |y| ChunkCoord::new(x, y)))
            .filter(|c| (lo..hi).contains(&c.distance_from_origin_m()))
            .collect()
    }

    #[test]
    fn origin_guarantees_ten_wood_of_branches_within_reach() {
        let (sx, sy) = origin::PLAYER_SPAWN;
        let near = origin::BRANCHES
            .iter()
            .filter(|(x, y)| ((x - sx).powi(2) + (y - sy).powi(2)).sqrt() <= 16.0)
            .count();
        let wood: u32 = (0..near)
            .map(|_| destruction_yield(NodeKind::LooseBranch.yield_spec(), false).1)
            .sum();
        assert!(wood >= 10, "{wood} wood within 16 m of spawn");
    }

    #[test]
    fn authored_chunks_are_never_generated() {
        for c in ring(0.0, AUTHORED_RADIUS_M) {
            assert_eq!(chunk_plan(SEED, c), ChunkPlan::default(), "{c:?}");
        }
        // Every hand-placed thing lies inside an authored chunk.
        let all = origin::BRANCHES
            .iter()
            .chain(&origin::TREES)
            .chain(&origin::VEINS)
            .chain(&origin::ROAMING_GOLEMS);
        for &p in all {
            assert_eq!(biome_of(ChunkCoord::of(p)), Biome::Origin, "{p:?}");
        }
    }

    #[test]
    fn plans_are_deterministic_and_vary_by_chunk() {
        let a = ChunkCoord::new(4, 1);
        assert_eq!(chunk_plan(SEED, a), chunk_plan(SEED, a));
        assert_ne!(chunk_plan(SEED, a), chunk_plan(SEED, ChunkCoord::new(4, 2)));
        assert_ne!(chunk_plan(SEED, a), chunk_plan(SEED ^ 1, a));
    }

    #[test]
    fn placements_stay_inside_their_chunk_and_apart() {
        for c in ring(AUTHORED_RADIUS_M, WORLD_HALF_M).into_iter().step_by(7) {
            let plan = chunk_plan(SEED, c);
            let (x0, y0) = c.min_m();
            let pts: Vec<(f32, f32)> = plan
                .nodes
                .iter()
                .map(|n| n.1)
                .chain(plan.boulders.iter().map(|b| b.0))
                .collect();
            for (i, p) in pts.iter().enumerate() {
                assert!(
                    p.0 >= x0 && p.0 <= x0 + CHUNK_M && p.1 >= y0 && p.1 <= y0 + CHUNK_M,
                    "{c:?} {p:?}"
                );
                for q in &pts[i + 1..] {
                    assert!(
                        ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt() >= MIN_SPACING_M - 1e-3
                    );
                }
            }
        }
    }

    #[test]
    fn rings_have_their_signature_content() {
        let mid: Vec<ChunkPlan> = ring(AUTHORED_RADIUS_M, OUTER_RING_M)
            .into_iter()
            .map(|c| chunk_plan(SEED, c))
            .collect();
        let outer: Vec<ChunkPlan> = ring(OUTER_RING_M, WORLD_HALF_M)
            .into_iter()
            .map(|c| chunk_plan(SEED, c))
            .collect();
        let has = |plans: &[ChunkPlan], k: NodeKind| {
            plans.iter().any(|p| p.nodes.iter().any(|n| n.0 == k))
        };
        let foe = |plans: &[ChunkPlan], k: EnemyKind| {
            plans.iter().any(|p| p.enemies.iter().any(|e| e.0 == k))
        };
        assert!(has(&mid, NodeKind::TimberTree) && has(&mid, NodeKind::IronVein));
        assert!(
            !has(&mid, NodeKind::AetherCrystal),
            "crystal is an outer-ring reward"
        );
        assert!(has(&outer, NodeKind::AetherCrystal));
        assert!(foe(&mid, EnemyKind::ScrapGolem) && foe(&mid, EnemyKind::SwarmMite));
        assert!(foe(&outer, EnemyKind::ShieldWarden) && foe(&outer, EnemyKind::VolatileSapper));
        assert!(
            !foe(&mid, EnemyKind::ResonanceStalker) && !foe(&outer, EnemyKind::ResonanceStalker),
            "stalkers come with raids only"
        );
    }

    #[test]
    fn active_window_keeps_machine_chunks_loaded() {
        let far_machine = (600.0, -600.0);
        let set = active_chunks((0.0, 0.0), &[far_machine], STREAM_RADIUS);
        assert_eq!(
            set.iter()
                .filter(|c| c.chebyshev(ChunkCoord::of((0.0, 0.0))) <= STREAM_RADIUS)
                .count(),
            25
        );
        assert!(
            set.contains(&ChunkCoord::of(far_machine)),
            "a deployed extractor's chunk never unloads"
        );
        // Clamped at the world edge.
        let edge = active_chunks((WORLD_HALF_M - 1.0, 0.0), &[], STREAM_RADIUS);
        assert!(edge.iter().all(|c| c.in_world()));
        assert_eq!(edge.len(), 15);
    }

    #[test]
    fn biome_boundaries() {
        assert_eq!(biome_of(ChunkCoord::of((0.0, 0.0))), Biome::Origin);
        assert_eq!(biome_of(ChunkCoord::of((300.0, 0.0))), Biome::MidRing);
        assert_eq!(biome_of(ChunkCoord::of((700.0, 0.0))), Biome::OuterRing);
    }
}
